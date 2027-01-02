//! AI 提案・下書き・分岐案・骨格・項目案・履歴復元のワークスペース採用（T8-14 / D107）。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use super::bible::{is_entry_or_concept_path, safe_markdown_fence, snapshot_plain_value};
use super::io::{
    create_new_file_atomic, error, not_open, safe_rollback_remove, safe_rollback_write,
};
use super::story::{more_errors, scene_separator};
use super::*;
use crate::scaffold::CONCEPT_TEMPLATE;
use scn_lang::bible::{
    FORESHADOW_PAYOFF, FORESHADOW_TYPE, FieldType, body_of, check_value, front_fields, has_front,
    has_unterminated_front, remove_field, set_body, set_field,
};
use scn_lang::concept::CONCEPT_FILE;
use scn_lang::ideas::{ADOPTED, UNSORTED, is_idea_path};
use scn_lang::internal::sema::{Resolution, resolve_character_in};
use scn_lang::line_id::LineIdGenerator;
use scn_lang::project::{Project, ProjectError, write_source};
use scn_lang::project_buffers::{DiskRead as Disk, read_disk};
use scn_lang::provenance::{
    AI, AI_EDITED, HUMAN, PROVENANCE_FILE, Record, append_provenance, edited_ai_fields,
    is_field_file, now as provenance_now, read_provenance, reset_field_records,
};
use scn_lang::synopsis::is_plot_path;

impl Workspace {
    /// 提案を採用する（T3-8、D069）：今の本文に当て（採用できる行だけを、字下げと行IDを残して置き換える）、保存し、
    /// 置き換えた行の出自を `ai`（タスクとモデル）として書き足す。人の行を直接書き換えないために、採用は人の操作
    /// （アプリのボタン）からだけ呼ぶ。外部の変更と競合していれば、本文を戻して採用しない。
    ///
    /// Wave 1（T6-06、D103）：採用前にプロジェクト全体の意味検証（新規 `E*`・`W602`・`W202`・意図しない辺変更の拒否）と
    /// fail-closed な出自読み込みを行い、出自追記に失敗した場合は本文ファイルとバッファを元へロールバックする。
    pub fn adopt_proposals(
        &mut self,
        file: &str,
        proposals: &[crate::proposal::Proposal],
        task: &str,
        model: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<Adopted, ProjectError> {
        let path = self.buffers.root().join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let base_ir = scn_lang::analyze(self.buffers.project());
        // 本文全体で見て採用できない行ID（ほかの章との行IDの重なり、複数行の台詞）。
        let ids: Vec<&str> = proposals.iter().map(|p| p.line.as_str()).collect();
        let blocked = crate::proposal::project_blocks(self.buffers.project(), &base_ir, &ids);
        let options = self.buffers.project().parse_options();
        let mut applied = crate::proposal::apply_proposals(&current, proposals, &blocked, &options);
        if applied.applied.is_empty() {
            return Ok(Adopted {
                saved: None,
                conflict: None,
                applied: Vec::new(),
                skipped: applied.skipped,
                prior_provenance: Vec::new(),
            });
        }
        // 採用前にプロジェクト全体を再解析し、新規エラー・未宣言変数・話者不能・意図しない辺変化を拒否する（T6-06、D103）。
        if let Some(reason) =
            proposal_semantic_problem(self.buffers.project(), &base_ir, file, &applied.text)
        {
            for line_id in applied.applied {
                applied.skipped.push((line_id, reason.clone()));
            }
            return Ok(Adopted {
                saved: None,
                conflict: None,
                applied: Vec::new(),
                skipped: applied.skipped,
                prior_provenance: Vec::new(),
            });
        }
        // 保存・出自追記の前に、各行の現在の出自を fail-closed でスナップショットしておく（Undo 時の正確な復元用）。
        let prov_path = self.buffers.root().join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため採用できません",
            ));
        }
        let prov = read_provenance(self.buffers.root())?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に採用できません",
            ));
        }
        let latest = prov.latest();
        let prior_provenance: Vec<PriorLineProvenance> = applied
            .applied
            .iter()
            .map(|line| match latest.get(line.as_str()) {
                Some(rec) => PriorLineProvenance {
                    line: line.clone(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                },
                None => PriorLineProvenance {
                    line: line.clone(),
                    origin: None,
                    task: String::new(),
                    model: String::new(),
                },
            })
            .collect();

        let disk_before = self.disk_text(file).map(str::to_owned);
        self.set_buffer(file, &applied.text);
        // 書けなかったときも、採用した本文をワークスペースに残さない（エディタは元のまま）。
        let outcome = match self.save(file, seen, generator) {
            Ok(outcome) => outcome,
            Err(e) => {
                self.set_buffer(file, &current);
                return Err(e);
            }
        };
        match outcome {
            SaveOutcome::Conflict { deleted } => {
                self.set_buffer(file, &current);
                Ok(Adopted {
                    saved: None,
                    conflict: Some(deleted),
                    applied: Vec::new(),
                    skipped: applied.skipped,
                    prior_provenance: Vec::new(),
                })
            }
            SaveOutcome::Saved(saved) => {
                let at = provenance_now();
                let records: Vec<Record> = applied
                    .applied
                    .iter()
                    .map(|line| Record {
                        line: line.clone(),
                        origin: AI.to_owned(),
                        task: task.to_owned(),
                        model: model.to_owned(),
                        at: at.clone(),
                        ..Record::default()
                    })
                    .collect();
                if let Err(e) = append_provenance(self.buffers.root(), &records) {
                    let rollback_disk = disk_before.as_deref().unwrap_or(&current);
                    if let Err(rb_err) =
                        safe_rollback_write(self.buffers.root(), file, &saved.text, rollback_disk)
                    {
                        return Err(ProjectError::Refused(format!(
                            "出自の記録に失敗しました（{e}）。さらに本文の巻き戻しにも失敗しました：{rb_err}"
                        )));
                    }
                    self.synced(file, rollback_disk);
                    self.set_buffer(file, &current);
                    return Err(e);
                }
                Ok(Adopted {
                    saved: Some(saved),
                    conflict: None,
                    applied: applied.applied,
                    skipped: applied.skipped,
                    prior_provenance,
                })
            }
        }
    }

    /// スタブ下書きリファインの置換（T6-05、D103）：初回書き込み時のスタブ原文 `stub_before_text` を基準に
    /// 新しい下書き本文を差し込み、`expected_current_text`・`expected_written_ids` の完全一致・未保存編集なし・
    /// 辺構造無変更・新規エラーなしを検証したうえで原子的に置き換える。直前のバージョン復元用の `FileChange` と
    /// 削除・新規双方の `PriorLineProvenance` を返す。
    #[allow(clippy::too_many_arguments)]
    pub fn replace_ai_draft(
        &mut self,
        file: &str,
        scene: &str,
        stub_before_text: &str,
        expected_current_text: &str,
        expected_written_ids: &[String],
        body: &[String],
        task: &str,
        model: &str,
        generator: &mut LineIdGenerator,
    ) -> Result<DraftReplaced, ProjectError> {
        use crate::draft_edit::{
            draft_into_scene, is_stub, line_ids_in, scene_range, with_line_ids,
        };
        let path = self.buffers.root().join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let refuse = |reason: String| DraftReplaced {
            saved: None,
            conflict: None,
            refused: Some(reason),
            ids: Vec::new(),
            changes: Vec::new(),
            prior_provenance: Vec::new(),
        };
        if self.is_dirty(file) || self.buffers.pending_map().contains_key(file) {
            return Ok(refuse(
                "この章には保存していない変更があります。保存してから置き換えてください（またはコピーして反映してください）"
                    .to_owned(),
            ));
        }
        match read_disk(&path) {
            Disk::Missing => {
                return Ok(DraftReplaced {
                    saved: None,
                    conflict: Some(true),
                    refused: None,
                    ids: Vec::new(),
                    changes: Vec::new(),
                    prior_provenance: Vec::new(),
                });
            }
            Disk::Text(on_disk) if self.disk_text(file) == Some(on_disk.as_str()) => {}
            _ => {
                return Ok(DraftReplaced {
                    saved: None,
                    conflict: Some(false),
                    refused: None,
                    ids: Vec::new(),
                    changes: Vec::new(),
                    prior_provenance: Vec::new(),
                });
            }
        }
        if current != expected_current_text {
            return Ok(refuse(
                "直前の下書きから本文が編集されているため上書きしません（コピーして反映してください）"
                    .to_owned(),
            ));
        }
        if self.buffers.project().has_reading_errors() {
            return Ok(refuse(
                "project.toml の本文の読み方の設定を読めないので、行IDを付けられず、置き換えません"
                    .to_owned(),
            ));
        }
        if expected_written_ids.is_empty() {
            return Ok(refuse(
                "直前の下書きの行ID情報が無いため安全に置き換えられません".to_owned(),
            ));
        }
        let mut unique_expected = BTreeSet::new();
        for id in expected_written_ids {
            if id.is_empty() || !unique_expected.insert(id.as_str()) {
                return Ok(refuse(
                    "直前の下書きの行ID一覧が不正なため置き換えません".to_owned(),
                ));
            }
        }

        let cur_ir = scn_lang::analyze(self.buffers.project());
        let cur_scene_count = cur_ir.scenes.iter().filter(|s| s.id == scene).count();
        if cur_scene_count != 1 {
            return Ok(refuse(format!(
                "シーン {scene} が一意に定まらないため置き換えません"
            )));
        }
        let Some((cur_scene_file, cur_start, cur_end)) =
            scene_range(self.buffers.project(), &cur_ir, scene)
        else {
            return Ok(refuse(format!("シーン {scene} がありません")));
        };
        if cur_scene_file != file {
            return Ok(refuse(format!("シーン {scene} は {file} にありません")));
        }

        // 元の下書き行IDがすべて対象シーンに一意に存在することを検証する。
        let cur_index = scn_lang::index::build_index(self.buffers.project(), &cur_ir);
        for id in expected_written_ids {
            let matches: Vec<_> = cur_index
                .line_ids
                .iter()
                .filter(|entry| entry.id == *id)
                .collect();
            if matches.len() != 1
                || matches
                    .first()
                    .is_none_or(|m| m.location.file != file || m.location.scene != scene)
            {
                return Ok(refuse(format!(
                    "直前の下書きの行ID ^{id} がシーン {scene} で一致しないため置き換えません（コピーして反映してください）"
                )));
            }
        }

        // `stub_before_text` から対象シーンのスタブ原文を取り出し、スタブ適合性を検証する。
        let mut stub_project = self.buffers.project().clone();
        if let Some(f) = stub_project.files.iter_mut().find(|f| f.path == file) {
            f.text = stub_before_text.to_owned();
        }
        let stub_ir = scn_lang::analyze(&stub_project);
        let stub_scene_count = stub_ir.scenes.iter().filter(|s| s.id == scene).count();
        if stub_scene_count != 1 {
            return Ok(refuse(format!(
                "元のスタブにシーン {scene} が一意に存在しないため置き換えません"
            )));
        }
        let Some((stub_scene_file, stub_start, stub_end)) =
            scene_range(&stub_project, &stub_ir, scene)
        else {
            return Ok(refuse(format!(
                "元のスタブからシーン {scene} の範囲を読めません"
            )));
        };
        if stub_scene_file != file || !is_stub(&stub_ir, scene) {
            return Ok(refuse(format!(
                "元のスナップショットのシーン {scene} がスタブ状態ではないため置き換えません"
            )));
        }
        let Some(stub_scene_text) = stub_before_text.get(stub_start..stub_end) else {
            return Ok(refuse("元のスタブの範囲を読めません".to_owned()));
        };
        let Some(cur_scene_text) = current.get(cur_start..cur_end) else {
            return Ok(refuse("現在のシーンの範囲を読めません".to_owned()));
        };
        // 対象シーン内の現行行ID集合が「元のスタブの行ID ∪ 直前下書きの行ID」と完全一致することを検証する
        // （人手で書き足された行や未把握の行を巻き込んで消さないため）。
        let stub_scene_ids: BTreeSet<String> = line_ids_in(stub_scene_text).into_iter().collect();
        if expected_written_ids
            .iter()
            .any(|id| stub_scene_ids.contains(id))
        {
            return Ok(refuse(
                "元のスタブに含まれていた行IDは下書き置換の対象にできません".to_owned(),
            ));
        }
        let mut expected_scene_ids = stub_scene_ids;
        expected_scene_ids.extend(expected_written_ids.iter().cloned());
        let cur_scene_ids: BTreeSet<String> = line_ids_in(cur_scene_text).into_iter().collect();
        if cur_scene_ids != expected_scene_ids {
            return Ok(refuse(
                "対象シーンの行構成が直前の下書きと一致しないため上書きしません（コピーして反映してください）"
                    .to_owned(),
            ));
        }
        let drafted = match draft_into_scene(stub_scene_text, body) {
            Ok(d) => d,
            Err(reason) => return Ok(refuse(reason)),
        };
        if line_ids_in(&drafted.text) != line_ids_in(stub_scene_text) {
            return Ok(refuse("下書きに既存の行IDが入っています".to_owned()));
        }
        let new_text = format!(
            "{}{}{}",
            current.get(..cur_start).unwrap_or_default(),
            drafted.text,
            current.get(cur_end..).unwrap_or_default()
        );
        let range = (
            cur_start + drafted.inserted.0,
            cur_start + drafted.inserted.1,
        );

        // 差し込み後もシーンの流れ（辺）とエラー数が悪化しないことを検証する。
        let scene_edges = |ir: &scn_lang::Ir| {
            ir.edges
                .iter()
                .filter(|e| e.from == scene)
                .map(|e| {
                    (
                        e.to.clone(),
                        e.kind,
                        e.via,
                        e.label.clone(),
                        e.cond_text.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let mut trial = self.buffers.project().clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text = new_text.clone();
        }
        let trial_ir = scn_lang::analyze(&trial);
        if scene_edges(&trial_ir) != scene_edges(&cur_ir) {
            return Ok(refuse(
                "置き換えるとシーンの流れ（ジャンプ・選択肢・条件）が変わるため置き換えません"
                    .to_owned(),
            ));
        }
        if let Some(reason) = more_errors(self.buffers.project(), file, &new_text) {
            return Ok(refuse(reason));
        }

        // 出自を fail-closed で読み取り、Undo 復元用スナップショットを構築する。
        let prov_path = self.buffers.root().join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため置き換えられません",
            ));
        }
        let prov = read_provenance(self.buffers.root())?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に置き換えられません",
            ));
        }

        // `self.project` には `expected_written_ids` が含まれているため、新しい行IDは旧IDと重複しない。
        let latest = prov.latest();
        // 直前下書きの行がすべて未編集の AI 出自であることを検証する（人手編集済みの行を消さないため）。
        for id in expected_written_ids {
            if !latest.get(id.as_str()).is_some_and(|rec| rec.origin == AI) {
                return Ok(refuse(format!(
                    "行 ^{id} は直前の AI 下書きのままではないため上書きしません（コピーして反映してください）"
                )));
            }
        }
        let (with_ids, new_ids) =
            with_line_ids(self.buffers.project(), file, &new_text, range, generator);
        let mut prior_provenance: Vec<PriorLineProvenance> = expected_written_ids
            .iter()
            .map(|line| match latest.get(line.as_str()) {
                Some(rec) => PriorLineProvenance {
                    line: line.clone(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                },
                None => PriorLineProvenance {
                    line: line.clone(),
                    origin: None,
                    task: String::new(),
                    model: String::new(),
                },
            })
            .collect();
        for line in &new_ids {
            prior_provenance.push(PriorLineProvenance {
                line: line.clone(),
                origin: None,
                task: String::new(),
                model: String::new(),
            });
        }

        self.set_buffer(file, &with_ids);
        let outcome = match self.save(file, Some(&current), generator) {
            Ok(outcome) => outcome,
            Err(e) => {
                self.set_buffer(file, &current);
                return Err(e);
            }
        };
        match outcome {
            SaveOutcome::Conflict { deleted } => {
                self.set_buffer(file, &current);
                Ok(DraftReplaced {
                    saved: None,
                    conflict: Some(deleted),
                    refused: None,
                    ids: Vec::new(),
                    changes: Vec::new(),
                    prior_provenance: Vec::new(),
                })
            }
            SaveOutcome::Saved(saved) => {
                let at = provenance_now();
                let records: Vec<Record> = new_ids
                    .iter()
                    .map(|line| Record {
                        line: line.clone(),
                        origin: AI.to_owned(),
                        task: task.to_owned(),
                        model: model.to_owned(),
                        at: at.clone(),
                        ..Record::default()
                    })
                    .collect();
                if !records.is_empty()
                    && let Err(e) = append_provenance(self.buffers.root(), &records)
                {
                    if let Err(rb_err) =
                        safe_rollback_write(self.buffers.root(), file, &saved.text, &current)
                    {
                        return Err(ProjectError::Refused(format!(
                            "出自の記録に失敗しました（{e}）。さらに本文の巻き戻しにも失敗しました：{rb_err}"
                        )));
                    }
                    self.synced(file, &current);
                    self.set_buffer(file, &current);
                    return Err(e);
                }
                let changes = vec![FileChange {
                    path: file.to_owned(),
                    before: Some(current),
                    after: Some(saved.text.clone()),
                }];
                Ok(DraftReplaced {
                    saved: Some(saved),
                    conflict: None,
                    refused: None,
                    ids: new_ids,
                    changes,
                    prior_provenance,
                })
            }
        }
    }

    /// 生成の下書きをスタブのシーンに書き込む（T3-9、D070）：本文の行を差し込み（今ある行は変えない）、メタ情報の
    /// `status` を `ai-draft` にし、差し込んだ行にだけ行IDを付けて保存し、その行の出自を `ai` として書き足す。
    /// スタブでない（台詞か地の文がある）シーン、差し込むとシーンの流れ（ジャンプ・選択肢・条件）が変わる下書きは
    /// 書き込まない。外部の変更と競合したとき・書けなかったときは本文を戻す。
    #[allow(clippy::too_many_arguments)]
    pub fn write_draft(
        &mut self,
        file: &str,
        scene: &str,
        body: &[String],
        task: &str,
        model: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<DraftWritten, ProjectError> {
        use crate::draft_edit::{
            draft_into_scene, is_stub, line_ids_in, scene_range, with_line_ids,
        };
        let path = self.buffers.root().join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let refuse = |reason: String| DraftWritten {
            saved: None,
            conflict: None,
            refused: Some(reason),
            ids: Vec::new(),
        };
        let ir = scn_lang::analyze(self.buffers.project());
        let Some((scene_file, start, end)) = scene_range(self.buffers.project(), &ir, scene) else {
            return Ok(refuse(format!("シーン {scene} がありません")));
        };
        if scene_file != file {
            return Ok(refuse(format!("シーン {scene} は {file} にありません")));
        }
        if !is_stub(&ir, scene) {
            return Ok(refuse(format!(
                "シーン {scene} には台詞か地の文があるので、書き込みません（スタブにだけ書き込みます）"
            )));
        }
        if self.buffers.project().has_reading_errors() {
            // 本文の読み方の設定を読めないときは行IDを付けない（D042、D045）。下書きの出自を記録できないので書かない。
            return Ok(refuse(
                "project.toml の本文の読み方の設定を読めないので、行IDを付けられず、書き込みません"
                    .to_owned(),
            ));
        }
        let drafted = match current
            .get(start..end)
            .ok_or_else(|| "シーンの範囲を読めません".to_owned())
            .and_then(|scene_text| draft_into_scene(scene_text, body))
        {
            Ok(drafted) => drafted,
            Err(reason) => return Ok(refuse(reason)),
        };
        let new_text = format!(
            "{}{}{}",
            current.get(..start).unwrap_or_default(),
            drafted.text,
            current.get(end..).unwrap_or_default()
        );
        let range = (start + drafted.inserted.0, start + drafted.inserted.1);
        if line_ids_in(&new_text) != line_ids_in(&current) {
            return Ok(refuse("下書きに今ある行IDが入っています".to_owned()));
        }
        // 差し込んでもシーンの流れ（辺）が変わらないことを確認する（閉じていない括弧が後ろの行を飲み込むなど）。
        let edges = |ir: &scn_lang::Ir| {
            ir.edges
                .iter()
                .filter(|e| e.from == scene)
                .map(|e| {
                    (
                        e.to.clone(),
                        e.kind,
                        e.via,
                        e.label.clone(),
                        e.cond_text.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let mut trial = self.buffers.project().clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text = new_text.clone();
        }
        if edges(&scn_lang::analyze(&trial)) != edges(&ir) {
            return Ok(refuse(
                "下書きを差し込むとシーンの流れ（ジャンプ・選択肢・条件）が変わるので、書き込みません".to_owned(),
            ));
        }
        let (with_ids, ids) =
            with_line_ids(self.buffers.project(), file, &new_text, range, generator);
        self.set_buffer(file, &with_ids);
        let outcome = match self.save(file, seen, generator) {
            Ok(outcome) => outcome,
            Err(e) => {
                self.set_buffer(file, &current);
                return Err(e);
            }
        };
        match outcome {
            SaveOutcome::Conflict { deleted } => {
                self.set_buffer(file, &current);
                Ok(DraftWritten {
                    saved: None,
                    conflict: Some(deleted),
                    refused: None,
                    ids: Vec::new(),
                })
            }
            SaveOutcome::Saved(mut saved) => {
                let at = provenance_now();
                let records: Vec<Record> = ids
                    .iter()
                    .map(|line| Record {
                        line: line.clone(),
                        origin: AI.to_owned(),
                        task: task.to_owned(),
                        model: model.to_owned(),
                        at: at.clone(),
                        ..Record::default()
                    })
                    .collect();
                if let Err(e) = append_provenance(self.buffers.root(), &records) {
                    saved.provenance_problem = Some(format!(
                        "{e}（下書きの {}行を記録できませんでした）",
                        ids.len()
                    ));
                }
                Ok(DraftWritten {
                    saved: Some(saved),
                    conflict: None,
                    refused: None,
                    ids,
                })
            }
        }
    }

    /// 書き足した本文を保存し、AI が書いた行（`ids`）の出自を `ai` と記録する（T3-10）。外部の変更と競合した
    /// とき・書けなかったとき・出自追記に失敗したときは本文を戻す（T6-06、D103）。
    #[allow(clippy::too_many_arguments)]
    fn save_ai_text(
        &mut self,
        file: &str,
        current: &str,
        text: &str,
        ids: Vec<String>,
        task: &str,
        model: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<DraftWritten, ProjectError> {
        if !ids.is_empty() {
            let prov_path = self.buffers.root().join(PROVENANCE_FILE);
            self.ensure_inside_root(&prov_path)?;
            if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::PermissionDenied,
                    "出自の記録（ai/provenance.jsonl）が読み取り専用のため保存できません",
                ));
            }
            let prov = read_provenance(self.buffers.root())?;
            if !prov.problems.is_empty() {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::InvalidData,
                    "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に保存できません",
                ));
            }
        }
        let disk_before = self.disk_text(file).map(str::to_owned);
        self.set_buffer(file, text);
        let outcome = match self.save(file, seen, generator) {
            Ok(outcome) => outcome,
            Err(e) => {
                self.set_buffer(file, current);
                return Err(e);
            }
        };
        match outcome {
            SaveOutcome::Conflict { deleted } => {
                self.set_buffer(file, current);
                Ok(DraftWritten {
                    saved: None,
                    conflict: Some(deleted),
                    refused: None,
                    ids: Vec::new(),
                })
            }
            SaveOutcome::Saved(saved) => {
                let at = provenance_now();
                let records: Vec<Record> = ids
                    .iter()
                    .map(|line| Record {
                        line: line.clone(),
                        origin: AI.to_owned(),
                        task: task.to_owned(),
                        model: model.to_owned(),
                        at: at.clone(),
                        ..Record::default()
                    })
                    .collect();
                if !records.is_empty()
                    && let Err(e) = append_provenance(self.buffers.root(), &records)
                {
                    let rollback_disk = disk_before.as_deref().unwrap_or(current);
                    if let Err(rb_err) =
                        safe_rollback_write(self.buffers.root(), file, &saved.text, rollback_disk)
                    {
                        return Err(ProjectError::Refused(format!(
                            "出自の記録に失敗しました（{e}）。さらに本文の巻き戻しにも失敗しました：{rb_err}"
                        )));
                    }
                    self.synced(file, rollback_disk);
                    self.set_buffer(file, current);
                    return Err(e);
                }
                Ok(DraftWritten {
                    saved: Some(saved),
                    conflict: None,
                    refused: None,
                    ids,
                })
            }
        }
    }

    /// 既に追記範囲へ行IDを割り当て済みの AI 本文を、既存の先頭領域を 1 バイトも変えずに保存して出自を記録する。
    #[allow(clippy::too_many_arguments)]
    fn save_ai_text_preserving_prefix(
        &mut self,
        file: &str,
        current: &str,
        text: &str,
        ids: Vec<String>,
        task: &str,
        model: &str,
        seen: Option<&str>,
    ) -> Result<DraftWritten, ProjectError> {
        if !ids.is_empty() {
            let prov_path = self.buffers.root().join(PROVENANCE_FILE);
            self.ensure_inside_root(&prov_path)?;
            if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::PermissionDenied,
                    "出自の記録（ai/provenance.jsonl）が読み取り専用のため保存できません",
                ));
            }
            let prov = read_provenance(self.buffers.root())?;
            if !prov.problems.is_empty() {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::InvalidData,
                    "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に保存できません",
                ));
            }
        }
        let disk_before = self.disk_text(file).map(str::to_owned);
        let full = self.buffers.root().join(file);
        match read_disk(&full) {
            Disk::Text(on_disk) if seen == Some(on_disk.as_str()) => {}
            Disk::Missing => {
                return Ok(DraftWritten {
                    saved: None,
                    conflict: Some(true),
                    refused: None,
                    ids: Vec::new(),
                });
            }
            _ => {
                return Ok(DraftWritten {
                    saved: None,
                    conflict: Some(false),
                    refused: None,
                    ids: Vec::new(),
                });
            }
        }
        write_source(self.buffers.root(), file, text)?;
        self.set_buffer(file, text);
        self.synced(file, text);
        let at = provenance_now();
        let records: Vec<Record> = ids
            .iter()
            .map(|line| Record {
                line: line.clone(),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                ..Record::default()
            })
            .collect();
        if !records.is_empty()
            && let Err(e) = append_provenance(self.buffers.root(), &records)
        {
            let rollback_disk = disk_before.as_deref().unwrap_or(current);
            if let Err(rb_err) = safe_rollback_write(self.buffers.root(), file, text, rollback_disk)
            {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらに本文の巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            self.synced(file, rollback_disk);
            self.set_buffer(file, current);
            return Err(e);
        }
        Ok(DraftWritten {
            saved: Some(Saved {
                text: text.to_owned(),
                assigned: Vec::new(),
                provenance: Vec::new(),
                provenance_problem: None,
            }),
            conflict: None,
            refused: None,
            ids,
        })
    }

    /// AI がシーンを書き足す章を確認する（T3-10）：開いている、保存していない変更もまだ取り込んでいない外部の
    /// 変更も無い。今の本文を返す。だめならその理由。
    fn plot_target(&self, file: &str) -> Result<String, String> {
        let path = self.buffers.root().join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(format!("作品フォルダに無い章です：{file}"));
        };
        if self.is_dirty(file) || self.buffers.pending_map().contains_key(file) {
            return Err(
                "この章には保存していない変更があります。保存してから書き足します".to_owned(),
            );
        }
        if self.buffers.project().has_reading_errors() {
            return Err(
                "project.toml の本文の読み方の設定を読めないので、行IDを付けられず、書き足しません"
                    .to_owned(),
            );
        }
        match read_disk(&path) {
            Disk::Text(on_disk) if self.disk_text(file) == Some(on_disk.as_str()) => Ok(current),
            _ => Err("章が外部で変わっています。取り込んでから書き足します".to_owned()),
        }
    }

    /// 提案ノードを採用する（人の操作。T3-10、D071）：スタブのシーン（`status: ai-draft`）を選択肢を足すシーンの
    /// 章の末尾に足し、そのシーンに選択肢を書き足して（フロー図からの編集と同じ規則）保存する。足した選択肢の行の
    /// 出自を `ai` と記録し、足したシーンと選択肢を足したシーンを検証する。人が書いた行は変えない。
    pub fn adopt_branch(
        &mut self,
        proposal: &crate::draft_edit::BranchProposal,
        task: &str,
        model: &str,
        generator: &mut LineIdGenerator,
    ) -> Result<PlotWritten, ProjectError> {
        let refuse = |file: &str, reason: String| PlotWritten {
            file: file.to_owned(),
            written: DraftWritten {
                saved: None,
                conflict: None,
                refused: Some(reason),
                ids: Vec::new(),
            },
            checks: Vec::new(),
            before_text: None,
            prior_provenance: Vec::new(),
        };
        if !proposal.problems.is_empty() {
            return Ok(refuse("", proposal.problems.join("。")));
        }
        let ir = scn_lang::analyze(self.buffers.project());
        let Some(file) = ir
            .scenes
            .iter()
            .find(|s| s.id == proposal.from)
            .map(|s| s.file.clone())
        else {
            return Ok(refuse("", format!("シーン {} がありません", proposal.from)));
        };
        let current = match self.plot_target(&file) {
            Ok(text) => text,
            Err(reason) => return Ok(refuse(&file, reason)),
        };
        let mut ids_seen = BTreeSet::new();
        for stub in &proposal.stubs {
            if let Err(e) = self.check_new_scene(&file, &stub.id, &stub.title) {
                return Ok(refuse(&file, e.to_string()));
            }
            if !ids_seen.insert(stub.id.as_str()) {
                return Ok(refuse(&file, format!("シーンID {} が2つあります", stub.id)));
            }
        }
        let nl = if current.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut with_stubs = current.clone();
        for stub in &proposal.stubs {
            with_stubs.push_str(&scene_separator(&with_stubs, nl));
            with_stubs.push_str(&crate::draft_edit::skeleton_scene_text(
                &crate::draft_edit::SkeletonScene {
                    id: stub.id.clone(),
                    title: stub.title.trim().to_owned(),
                    summary: stub.summary.clone(),
                    route: None,
                    lines: Vec::new(),
                },
                None,
                nl,
            ));
        }
        let mut trial = self.buffers.project().clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text = with_stubs.clone();
        }
        let insert = match scn_lang::flowedit::insert_choice(
            &trial,
            &proposal.from,
            &proposal.target,
            &proposal.label,
            &proposal.effects,
        ) {
            Ok(insert) => insert,
            Err(reason) => return Ok(refuse(&file, reason)),
        };
        let (text, ids) = crate::draft_edit::with_line_ids(
            &trial,
            &file,
            &insert.text,
            insert.inserted,
            generator,
        );
        if let Some(reason) = more_errors(self.buffers.project(), &file, &text) {
            return Ok(refuse(&file, reason));
        }
        let seen = self.disk_text(&file).map(str::to_owned);
        let written = self.save_ai_text(
            &file,
            &current,
            &text,
            ids,
            task,
            model,
            seen.as_deref(),
            generator,
        )?;
        let mut scenes = vec![proposal.from.clone()];
        scenes.extend(proposal.stubs.iter().map(|s| s.id.clone()));
        let (checks, before_text, prior_provenance) = if written.saved.is_some() {
            let ir = scn_lang::analyze(self.buffers.project());
            let prior = written
                .ids
                .iter()
                .map(|line| PriorLineProvenance {
                    line: line.clone(),
                    origin: None,
                    task: String::new(),
                    model: String::new(),
                })
                .collect();
            (
                crate::draft_edit::scene_checks(self.buffers.project(), &ir, &scenes),
                Some(current),
                prior,
            )
        } else {
            (Vec::new(), None, Vec::new())
        };
        Ok(PlotWritten {
            file,
            written,
            checks,
            before_text,
            prior_provenance,
        })
    }

    /// ルートの骨格を書く（T3-10、D071）：スタブのシーン（見出し、`summary`・`route`・`status: ai-draft`、流れの
    /// 行）を章の末尾に足して保存し、足した行のうち行IDの付く行（選択肢）の出自を `ai` と記録する。今あるシーンは
    /// 変えない。シーンIDが重なる、行き先が無い、足した範囲に誤り（E）が出るなら書かない。
    pub fn write_skeleton(
        &mut self,
        file: &str,
        scenes: &[crate::draft_edit::SkeletonScene],
        route: Option<&str>,
        task: &str,
        model: &str,
        generator: &mut LineIdGenerator,
    ) -> Result<PlotWritten, ProjectError> {
        let refuse = |reason: String| PlotWritten {
            file: file.to_owned(),
            written: DraftWritten {
                saved: None,
                conflict: None,
                refused: Some(reason),
                ids: Vec::new(),
            },
            checks: Vec::new(),
            before_text: None,
            prior_provenance: Vec::new(),
        };
        if scenes.is_empty() {
            return Ok(refuse("足すシーンがありません".to_owned()));
        }
        let current = match self.plot_target(file) {
            Ok(text) => text,
            Err(reason) => return Ok(refuse(reason)),
        };
        let ir = scn_lang::analyze(self.buffers.project());
        let mut problems = Vec::new();
        let mut ids = BTreeSet::new();
        for scene in scenes {
            if !crate::draft_edit::is_scene_id(&scene.id) {
                problems.push(format!("シーンID {} は英数字と _ で書きます", scene.id));
            } else if ir.scenes.iter().any(|s| s.id == scene.id) {
                problems.push(format!("シーンID {} はもう使われています", scene.id));
            } else if !ids.insert(scene.id.as_str()) {
                problems.push(format!("シーンID {} が2つあります", scene.id));
            }
            if scene.title.trim().is_empty()
                || scene.title.contains(['\n', '\r'])
                || scene.title.chars().any(char::is_control)
            {
                problems.push(format!(
                    "シーン {} の題名が空か、改行・制御文字を含んでいます",
                    scene.id
                ));
            }
            if let Some(r) = scene.route.as_deref().or(route)
                && scn_lang::flowedit::meta_value(r).is_err()
            {
                problems.push(format!(
                    "シーン {} のルート名に改行や記号形式の誤りがあります",
                    scene.id
                ));
            }
        }
        for scene in scenes {
            for to in crate::draft_edit::skeleton_targets(scene) {
                if !ids.contains(to.as_str()) && !ir.scenes.iter().any(|s| s.id == to) {
                    problems.push(format!("シーン {} の行き先 {to} がありません", scene.id));
                }
            }
        }
        if !problems.is_empty() {
            return Ok(refuse(problems.join("。")));
        }
        let nl = if current.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut text = current.clone();
        let start = text.len() + scene_separator(&text, nl).len();
        for scene in scenes {
            text.push_str(&scene_separator(&text, nl));
            text.push_str(&crate::draft_edit::skeleton_scene_text(scene, route, nl));
        }
        let mut trial = self.buffers.project().clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text = text.clone();
        }
        let errors: Vec<String> = scn_lang::analyze(&trial)
            .diagnostics
            .iter()
            .filter(|d| d.file == file && d.span.start >= start && d.code.starts_with('E'))
            .map(|d| format!("{} {}", d.code, d.message))
            .collect();
        if !errors.is_empty() {
            return Ok(refuse(format!(
                "足すシーンに誤りがあるので、書きません：{}",
                errors.join("、")
            )));
        }
        let (text, line_ids) =
            crate::draft_edit::with_line_ids(&trial, file, &text, (start, text.len()), generator);
        let seen = self.disk_text(file).map(str::to_owned);
        // 既存の人が書いた範囲（0..start）へ未採番行IDを書き足して変更しないよう、プレフィックス保持で保存する。
        let written = self.save_ai_text_preserving_prefix(
            file,
            &current,
            &text,
            line_ids,
            task,
            model,
            seen.as_deref(),
        )?;
        let (checks, before_text, prior_provenance) = if written.saved.is_some() {
            let ir = scn_lang::analyze(self.buffers.project());
            let added: Vec<String> = scenes.iter().map(|s| s.id.clone()).collect();
            let prior = written
                .ids
                .iter()
                .map(|line| PriorLineProvenance {
                    line: line.clone(),
                    origin: None,
                    task: String::new(),
                    model: String::new(),
                })
                .collect();
            (
                crate::draft_edit::scene_checks(self.buffers.project(), &ir, &added),
                Some(current),
                prior,
            )
        } else {
            (Vec::new(), None, Vec::new())
        };
        Ok(PlotWritten {
            file: file.to_owned(),
            written,
            checks,
            before_text,
            prior_provenance,
        })
    }

    /// シーンのメタ情報の `summary` を書く（同期のずれを採用する人の操作。T3-10、D071）：その1行だけを書き換え
    /// （無ければ足し、メタ情報が無ければ作る）、章を保存する（保存していない変更も一緒に）。`seen` はフロントが
    /// 知っているディスクの内容。
    pub fn set_scene_summary(
        &mut self,
        file: &str,
        scene: &str,
        summary: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<DraftWritten, ProjectError> {
        let refuse = |reason: String| DraftWritten {
            saved: None,
            conflict: None,
            refused: Some(reason),
            ids: Vec::new(),
        };
        let path = self.buffers.root().join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let Some(summary) = scn_lang::ideas::summary_line(summary) else {
            return Ok(refuse("要約が空か、メタ情報に書けない形です".to_owned()));
        };
        let ir = scn_lang::analyze(self.buffers.project());
        let Some((scene_file, start, end)) =
            crate::draft_edit::scene_range(self.buffers.project(), &ir, scene)
        else {
            return Ok(refuse(format!("シーン {scene} がありません")));
        };
        if scene_file != file {
            return Ok(refuse(format!("シーン {scene} は {file} にありません")));
        }
        let scene_text = current.get(start..end).unwrap_or_default();
        let replaced = match crate::draft_edit::set_meta_line(scene_text, "summary", &summary) {
            Ok(text) => text,
            Err(reason) => return Ok(refuse(reason)),
        };
        let text = format!(
            "{}{replaced}{}",
            current.get(..start).unwrap_or_default(),
            current.get(end..).unwrap_or_default()
        );
        self.save_ai_text(file, &current, &text, Vec::new(), "", "", seen, generator)
    }

    /// 企画書の下書きを書き込まず、全項目を人が確認・採用する案（`proposals`）として組み立てる（T6-04、D102）。
    pub fn preview_concept_draft(
        &self,
        draft: &crate::field_edit::ConceptDraft,
    ) -> Result<FieldsWritten, ProjectError> {
        let path = self.buffers.root().join(CONCEPT_FILE);
        let current = match read_disk(&path) {
            Disk::Text(text) => Some(text),
            Disk::Missing => None,
            Disk::Unreadable => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "企画書をUTF-8で読めません",
                ));
            }
        };
        let plan =
            crate::field_edit::plan_concept_proposals(CONCEPT_FILE, current.as_deref(), draft)
                .map_err(|message| error(&path, io::ErrorKind::InvalidData, &message))?;
        Ok(FieldsWritten {
            file: CONCEPT_FILE.to_owned(),
            text: current.unwrap_or_default(),
            written: Vec::new(),
            proposals: plan.proposals,
            notes: plan.notes,
            provenance_problem: None,
        })
    }

    /// 設定の下書きを書き込まず、既存エントリは全項目を案（`proposals`）に、新規エントリは作成候補リストとして返す（T6-04、D102）。
    pub fn preview_entries_draft(
        &self,
        draft: &crate::field_edit::EntriesDraft,
        only: Option<&str>,
    ) -> Result<(EntriesWritten, Vec<crate::field_edit::EntryDraft>), ProjectError> {
        let mut out = EntriesWritten::default();
        let mut pending_new = Vec::new();
        for entry in &draft.entries {
            let label = format!("{}（{}）", entry.id, entry.type_id);
            let existing = self
                .project()
                .bible
                .entries
                .iter()
                .find(|e| e.type_id == entry.type_id && e.id == entry.id)
                .map(|e| e.path.clone());
            let target = existing
                .clone()
                .unwrap_or_else(|| format!("bible/entries/{}/{}.md", entry.type_id, entry.id));
            if only.is_some_and(|only| only != target) {
                out.notes.push(format!(
                    "{label} は対象のエントリではないので、案に含めませんでした"
                ));
                continue;
            }
            if let Some(path) = existing {
                let current = match self
                    .entry_path(&path)
                    .and_then(|abs| self.read_settings_file(&abs))
                {
                    Ok(text) => text,
                    Err(e) => {
                        out.notes.push(format!("{label} を読めません：{e}"));
                        continue;
                    }
                };
                let plan = match crate::field_edit::plan_entry_proposals(
                    self.buffers.project(),
                    &path,
                    &current,
                    entry,
                ) {
                    Ok(plan) => plan,
                    Err(message) => {
                        out.notes.push(message);
                        continue;
                    }
                };
                out.files.push(FieldsWritten {
                    file: path,
                    text: current,
                    written: Vec::new(),
                    proposals: plan.proposals,
                    notes: plan.notes,
                    provenance_problem: None,
                });
                continue;
            }
            if let Some(name) = crate::field_edit::character_overlap(self.buffers.project(), entry)
            {
                out.notes.push(format!(
                    "{label}「{}」は、今あるキャラクターと「{name}」が重なるので作成候補から省きました",
                    entry.name
                ));
                continue;
            }
            if let Err(e) = self.check_new_entry(&entry.type_id, &entry.id, &entry.name, false) {
                out.notes.push(format!("{label} を作れません：{e}"));
                continue;
            }
            pending_new.push(entry.clone());
        }
        Ok((out, pending_new))
    }

    /// 企画書の下書き（T4-4）を書く：空いている項目と、ひな形のままの本文にだけ書き、値のある項目は提案にする
    /// （[`crate::field_edit::plan_concept_write`]）。企画書が無ければ、ひな形で作ってから書く。書いた項目の出自を `ai` と
    /// 記録する。読めない企画書（フロントマターが YAML として読めない）には書かない。
    pub fn write_concept_draft(
        &mut self,
        draft: &crate::field_edit::ConceptDraft,
        task: &str,
        model: &str,
    ) -> Result<FieldsWritten, ProjectError> {
        let path = self.buffers.root().join(CONCEPT_FILE);
        let current = match read_disk(&path) {
            Disk::Text(text) => Some(text),
            Disk::Missing => None,
            Disk::Unreadable => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "企画書をUTF-8で読めません",
                ));
            }
        };
        let plan = crate::field_edit::plan_concept_write(CONCEPT_FILE, current.as_deref(), draft)
            .map_err(|message| error(&path, io::ErrorKind::InvalidData, &message))?;
        let mut provenance_problem = None;
        let text = if plan.written.is_empty() {
            current.unwrap_or_default()
        } else {
            self.write_settings_file(CONCEPT_FILE, &plan.text)?;
            if current.is_none() {
                self.reset_stale_fields(CONCEPT_FILE);
            }
            provenance_problem = self
                .record_ai_fields(CONCEPT_FILE, &plan.written, task, model)
                .err();
            plan.text
        };
        Ok(FieldsWritten {
            file: CONCEPT_FILE.to_owned(),
            text,
            written: plan.written,
            proposals: plan.proposals,
            notes: plan.notes,
            provenance_problem,
        })
    }

    /// 設定の下書き（T4-5）を書く：足りないエントリを `status: ai-draft` で作り、今あるエントリは空いている項目と
    /// 空の本文にだけ書き、値のある項目は案にする。書いた項目の出自を `ai` と記録する。`only` があれば、その
    /// エントリにだけ書く（新しいエントリは作らない）。
    pub fn write_entries_draft(
        &mut self,
        draft: &crate::field_edit::EntriesDraft,
        task: &str,
        model: &str,
        only: Option<&str>,
    ) -> Result<EntriesWritten, ProjectError> {
        let mut out = EntriesWritten::default();
        let mut problems: Vec<String> = Vec::new();
        for entry in &draft.entries {
            let label = format!("{}（{}）", entry.id, entry.type_id);
            let existing = self
                .project()
                .bible
                .entries
                .iter()
                .find(|e| e.type_id == entry.type_id && e.id == entry.id)
                .map(|e| e.path.clone());
            let target = existing
                .clone()
                .unwrap_or_else(|| format!("bible/entries/{}/{}.md", entry.type_id, entry.id));
            if only.is_some_and(|only| only != target) {
                out.notes.push(format!(
                    "{label} は対象のエントリではないので、書きませんでした"
                ));
                continue;
            }
            if let Some(path) = existing {
                let current = match self
                    .entry_path(&path)
                    .and_then(|abs| self.read_settings_file(&abs))
                {
                    Ok(text) => text,
                    Err(e) => {
                        out.notes.push(format!("{label} を読めません：{e}"));
                        continue;
                    }
                };
                let plan = match crate::field_edit::plan_entry_write(
                    self.buffers.project(),
                    &path,
                    &current,
                    entry,
                ) {
                    Ok(plan) => plan,
                    Err(message) => {
                        out.notes.push(message);
                        continue;
                    }
                };
                let text = if plan.written.is_empty() {
                    current
                } else {
                    // 書けなければ、そのエントリだけ飛ばして続ける（作ったエントリを失わない）。
                    if let Err(e) = self.write_settings_file(&path, &plan.text) {
                        out.notes.push(format!("{label} に書けませんでした：{e}"));
                        continue;
                    }
                    if let Err(e) = self.record_ai_fields(&path, &plan.written, task, model) {
                        problems.push(e);
                    }
                    plan.text
                };
                out.files.push(FieldsWritten {
                    file: path,
                    text,
                    written: plan.written,
                    proposals: plan.proposals,
                    notes: plan.notes,
                    provenance_problem: None,
                });
                continue;
            }
            if let Some(name) = crate::field_edit::character_overlap(self.buffers.project(), entry)
            {
                out.notes.push(format!(
                    "{label}「{}」は、今あるキャラクターと「{name}」が重なるので作りませんでした（人が書いた台詞の話者が決まらなくなるため）",
                    entry.name
                ));
                continue;
            }
            let file = match self.check_new_entry(&entry.type_id, &entry.id, &entry.name, false) {
                Ok(file) => file,
                Err(e) => {
                    out.notes.push(format!("{label} を作れません：{e}"));
                    continue;
                }
            };
            let (text, written) =
                match crate::field_edit::new_entry_text(self.buffers.project(), entry) {
                    Ok(made) => made,
                    Err(message) => {
                        out.notes.push(format!("{label} を作れません：{message}"));
                        continue;
                    }
                };
            let folder = self
                .buffers
                .root()
                .join(format!("bible/entries/{}", entry.type_id));
            let made = fs::create_dir_all(&folder)
                .map_err(|e| format!("{}：{e}", folder.display()))
                .and_then(|()| {
                    self.write_settings_file(&file, &text)
                        .map_err(|e| e.to_string())
                });
            if let Err(e) = made {
                out.notes.push(format!("{label} を作れませんでした：{e}"));
                continue;
            }
            self.reset_stale_fields(&file);
            if let Some(problem) = self.field_provenance_problem.take() {
                problems.push(problem);
            }
            if let Err(e) = self.record_ai_fields(&file, &written, task, model) {
                problems.push(e);
            }
            out.created.push(file.clone());
            out.files.push(FieldsWritten {
                file,
                text,
                written,
                proposals: Vec::new(),
                notes: Vec::new(),
                provenance_problem: None,
            });
        }
        out.provenance_problem = problems.first().cloned();
        Ok(out)
    }

    /// AI の下書きの項目の案を採用し、Undo 用の `FileChange` と直前出自も返す（T6-06、D103）。
    /// 出自の読み込みは fail-closed、出自追記に失敗した場合はファイルをロールバックしてエラーを返す。
    pub fn adopt_field_proposal_with_undo(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
        task: &str,
        model: &str,
    ) -> Result<AdoptEdit, ProjectError> {
        if !is_field_file(file) {
            return Err(error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        let path = self.entry_path(file)?;
        self.ensure_inside_root(&path)?;
        let mut created_concept = false;
        let current = match self.read_settings_file(&path) {
            Ok(text) => text,
            Err(ProjectError::Io { source, .. } | ProjectError::Write { source, .. })
                if file == CONCEPT_FILE
                    && source.kind() == io::ErrorKind::NotFound
                    && seen.is_empty() =>
            {
                created_concept = true;
                crate::scaffold::CONCEPT_TEMPLATE.to_owned()
            }
            Err(e) => return Err(e),
        };
        if !created_concept && seen.is_empty() {
            return Ok(AdoptEdit::Conflict { text: current });
        }
        if !created_concept && has_unterminated_front(&current) {
            return Ok(AdoptEdit::Unsupported {
                message: "フロントマターに閉じの `---` が無いため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }
        let body = key == scn_lang::provenance::BODY_KEY;
        if !created_concept && current != seen {
            let changed = if body {
                body_of(&current) != body_of(seen)
            } else {
                let at = |text: &str| front_fields(text).ok().and_then(|f| f.get(key).cloned());
                at(&current) != at(seen)
            };
            if changed {
                return Ok(AdoptEdit::Conflict { text: current });
            }
        }
        let text = if body {
            let Some(body) = value.as_str() else {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidInput,
                    "本文の案が文字列ではありません",
                ));
            };
            set_body(&current, body)
        } else {
            match set_field(&current, key, value) {
                Ok(text) => text,
                Err(e) => {
                    return Ok(AdoptEdit::Unsupported {
                        message: e.to_string(),
                    });
                }
            }
        };

        let prov_path = self.buffers.root().join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため採用できません",
            ));
        }
        let prov = read_provenance(self.buffers.root())?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に採用できません",
            ));
        }
        let latest = prov.latest_fields();
        let prior_provenance = vec![if created_concept {
            PriorFieldProvenance {
                file: file.to_owned(),
                key: key.to_owned(),
                ..PriorFieldProvenance::default()
            }
        } else {
            match latest.get(&(file, key)) {
                Some(rec) => PriorFieldProvenance {
                    file: file.to_owned(),
                    key: key.to_owned(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                    value_hash: rec.value_hash.clone(),
                },
                None => PriorFieldProvenance {
                    file: file.to_owned(),
                    key: key.to_owned(),
                    ..PriorFieldProvenance::default()
                },
            }
        }];
        let before_val = if body {
            let b = body_of(&current).replace("\r\n", "\n");
            (!b.trim().is_empty()).then(|| serde_json::Value::String(b.trim().to_owned()))
        } else {
            front_fields(&current)
                .ok()
                .and_then(|m| m.get(key).cloned())
        };
        let after_val = if body {
            let a = body_of(&text).replace("\r\n", "\n");
            (!a.trim().is_empty()).then(|| serde_json::Value::String(a.trim().to_owned()))
        } else {
            front_fields(&text).ok().and_then(|m| m.get(key).cloned())
        };
        if !created_concept && before_val == after_val {
            return Ok(AdoptEdit::Saved {
                text: current,
                changes: Vec::new(),
                diffs: Vec::new(),
                prior_provenance: Vec::new(),
            });
        }
        let diffs = vec![crate::impact_scope::FieldDiffItem {
            key: key.to_owned(),
            before: before_val,
            after: after_val,
        }];
        let changes = vec![FileChange {
            path: file.to_owned(),
            before: (!created_concept).then_some(current.clone()),
            after: Some(text.clone()),
        }];

        self.field_provenance_problem = None;
        if created_concept {
            if !create_new_file_atomic(&path, &text)? {
                let latest_disk = self.read_settings_file(&path).unwrap_or_default();
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: latest_disk });
            }
        } else {
            let latest_disk = self.read_settings_file(&path)?;
            if latest_disk != current {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: latest_disk });
            }
            write_source(self.buffers.root(), file, &text)?;
        }
        let at = provenance_now();
        let mut records = Vec::new();
        if created_concept {
            records.extend(reset_field_records(&prov, file, &at));
        }
        records.push(Record {
            file: Some(file.to_owned()),
            key: Some(key.to_owned()),
            origin: AI.to_owned(),
            task: task.to_owned(),
            model: model.to_owned(),
            at,
            ..Record::default()
        });
        if let Err(e) = append_provenance(self.buffers.root(), &records) {
            let rb_res = if created_concept {
                safe_rollback_remove(self.buffers.root(), file, &text)
            } else {
                safe_rollback_write(self.buffers.root(), file, &text, &current)
            };
            if let Err(rb_err) = rb_res {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらにファイルの巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(e);
        }
        self.buffers
            .settings_written_mut()
            .insert(file.to_owned(), text.clone());
        if !is_idea_path(file) && !is_plot_path(file) {
            self.reload_settings()?;
        }
        Ok(AdoptEdit::Saved {
            text,
            changes,
            diffs,
            prior_provenance,
        })
    }

    /// 企画書（`concept.md`）の `endings` 配列末尾へ 1 件だけ安全追記する（W702 用。T6-06、D103）。
    /// 既存の `endings` 配列要素を 1 つも破壊せず、同一 ID の重複や外部編集競合を拒否し、Undo 情報を返す。
    pub fn append_concept_ending(
        &mut self,
        ending_id: &str,
        name: &str,
        intent: &str,
        seen: &str,
        task: &str,
        model: &str,
    ) -> Result<AdoptEdit, ProjectError> {
        let ending_id = ending_id.trim();
        let name = name.trim();
        let intent_norm = intent.replace("\r\n", "\n").replace('\r', "\n");
        let intent_trimmed = intent_norm.trim();
        if ending_id.is_empty()
            || ending_id
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(ProjectError::Refused(
                "エンディングIDの形式が正しくありません".to_owned(),
            ));
        }
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err(ProjectError::Refused(
                "エンディング名が空か制御文字を含んでいます".to_owned(),
            ));
        }
        if crate::draft_edit::has_disallowed_control(intent_trimmed, true) {
            return Err(ProjectError::Refused(
                "エンディングの狙いに使用できない制御文字が含まれています".to_owned(),
            ));
        }
        let path = self.entry_path(CONCEPT_FILE)?;
        self.ensure_inside_root(&path)?;
        let mut created_concept = false;
        let current = match self.read_settings_file(&path) {
            Ok(text) => text,
            Err(ProjectError::Io { source, .. } | ProjectError::Write { source, .. })
                if source.kind() == io::ErrorKind::NotFound && seen.is_empty() =>
            {
                created_concept = true;
                CONCEPT_TEMPLATE.to_owned()
            }
            Err(e) => return Err(e),
        };
        if !created_concept && seen.is_empty() {
            return Ok(AdoptEdit::Conflict { text: current });
        }
        if !created_concept && has_unterminated_front(&current) {
            return Ok(AdoptEdit::Unsupported {
                message: "企画書のフロントマターに閉じの `---` が無いため追記しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }
        let cur_front = front_fields(&current).map_err(|e| {
            error(
                &path,
                io::ErrorKind::InvalidData,
                &format!("企画書のフロントマターを YAML として読めません：{e}"),
            )
        })?;
        if !created_concept && current != seen {
            let Ok(seen_front) = front_fields(seen) else {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            };
            if cur_front.get("endings") != seen_front.get("endings") {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            }
        }
        let mut merged = match cur_front.get("endings") {
            None | Some(serde_json::Value::Null) => Vec::new(),
            Some(serde_json::Value::Array(items)) => items.clone(),
            Some(_) => {
                return Ok(AdoptEdit::Unsupported {
                    message:
                        "企画書の endings が配列ではないため追記できません（ソース表示で直します）"
                            .to_owned(),
                });
            }
        };
        let already_exists = merged.iter().any(|item| match item {
            serde_json::Value::Object(map) => {
                map.get("id").and_then(serde_json::Value::as_str) == Some(ending_id)
            }
            serde_json::Value::String(s) => s.trim() == ending_id,
            _ => false,
        });
        if already_exists {
            return Err(ProjectError::Refused(format!(
                "エンディング {ending_id} はすでに企画書に登録されています"
            )));
        }
        let mut obj = serde_json::Map::new();
        obj.insert(
            "id".to_owned(),
            serde_json::Value::String(ending_id.to_owned()),
        );
        obj.insert(
            "name".to_owned(),
            serde_json::Value::String(name.to_owned()),
        );
        obj.insert(
            "intent".to_owned(),
            serde_json::Value::String(intent_trimmed.to_owned()),
        );
        merged.push(serde_json::Value::Object(obj));
        let next_val = serde_json::Value::Array(merged);
        let text = match set_field(&current, "endings", &next_val) {
            Ok(t) => t,
            Err(e) => {
                return Ok(AdoptEdit::Unsupported {
                    message: e.to_string(),
                });
            }
        };

        let prov_path = self.buffers.root().join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため追記できません",
            ));
        }
        let prov = read_provenance(self.buffers.root())?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に追記できません",
            ));
        }
        let latest = prov.latest_fields();
        let prior_provenance = vec![if created_concept {
            PriorFieldProvenance {
                file: CONCEPT_FILE.to_owned(),
                key: "endings".to_owned(),
                ..PriorFieldProvenance::default()
            }
        } else {
            match latest.get(&(CONCEPT_FILE, "endings")) {
                Some(rec) => PriorFieldProvenance {
                    file: CONCEPT_FILE.to_owned(),
                    key: "endings".to_owned(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                    value_hash: rec.value_hash.clone(),
                },
                None => PriorFieldProvenance {
                    file: CONCEPT_FILE.to_owned(),
                    key: "endings".to_owned(),
                    ..PriorFieldProvenance::default()
                },
            }
        }];
        let diffs = vec![crate::impact_scope::FieldDiffItem {
            key: "endings".to_owned(),
            before: cur_front.get("endings").cloned(),
            after: Some(next_val),
        }];
        let changes = vec![FileChange {
            path: CONCEPT_FILE.to_owned(),
            before: (!created_concept).then_some(current.clone()),
            after: Some(text.clone()),
        }];

        self.field_provenance_problem = None;
        if created_concept {
            if !create_new_file_atomic(&path, &text)? {
                let latest_disk = self.read_settings_file(&path).unwrap_or_default();
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: latest_disk });
            }
        } else {
            let latest_disk = self.read_settings_file(&path)?;
            if latest_disk != current {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: latest_disk });
            }
            write_source(self.buffers.root(), CONCEPT_FILE, &text)?;
        }
        let at = provenance_now();
        let mut records = Vec::new();
        if created_concept {
            records.extend(reset_field_records(&prov, CONCEPT_FILE, &at));
        }
        records.push(Record {
            file: Some(CONCEPT_FILE.to_owned()),
            key: Some("endings".to_owned()),
            origin: AI.to_owned(),
            task: task.to_owned(),
            model: model.to_owned(),
            at,
            ..Record::default()
        });
        if let Err(e) = append_provenance(self.buffers.root(), &records) {
            let rb_res = if created_concept {
                safe_rollback_remove(self.buffers.root(), CONCEPT_FILE, &text)
            } else {
                safe_rollback_write(self.buffers.root(), CONCEPT_FILE, &text, &current)
            };
            if let Err(rb_err) = rb_res {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらに企画書の巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(e);
        }
        self.buffers
            .settings_written_mut()
            .insert(CONCEPT_FILE.to_owned(), text.clone());
        self.reload_settings()?;
        Ok(AdoptEdit::Saved {
            text,
            changes,
            diffs,
            prior_provenance,
        })
    }

    /// AI が提案した新規設定DBエントリを 1 件だけ安全に新規作成する（T6-05・T6-06、D103）。
    /// 既存エントリや同名ファイルが既に存在する場合は必ず拒否する（`create_new(true)` で TOCTOU 上書きも防止）。
    pub fn create_ai_entry_only(
        &mut self,
        draft: &crate::field_edit::EntryDraft,
        task: &str,
        model: &str,
    ) -> Result<EntryCreated, ProjectError> {
        if draft.type_id == "scene" {
            return Err(ProjectError::Refused(
                "scene は設定DBのエントリ型ではないため作成できません".to_owned(),
            ));
        }
        if !self
            .project()
            .bible
            .types
            .iter()
            .any(|t| t.id == draft.type_id)
        {
            return Err(ProjectError::Refused(format!(
                "設定DBに型 {} が無いため作成できません",
                draft.type_id
            )));
        }
        if self
            .project()
            .bible
            .entries
            .iter()
            .any(|e| e.type_id == draft.type_id && e.id == draft.id)
        {
            return Err(ProjectError::Refused(format!(
                "すでに {}（{}）が存在するため作成しません（既存エントリは上書きしません）",
                draft.id, draft.type_id
            )));
        }
        if let Some(name) = crate::field_edit::character_overlap(self.buffers.project(), draft) {
            return Err(ProjectError::Refused(format!(
                "{}「{}」は今あるキャラクターと「{name}」が重なるため作成しません",
                draft.id, draft.name
            )));
        }
        let file = self.check_new_entry(&draft.type_id, &draft.id, &draft.name, false)?;
        if !file.starts_with("bible/entries/") || !is_entry_or_concept_path(&file) {
            return Err(ProjectError::Refused(format!(
                "不正なエントリ作成先パスです：{file}"
            )));
        }
        let full = self.buffers.root().join(&file);
        self.ensure_inside_root(&full)?;
        let (text, written) = crate::field_edit::new_entry_text(self.buffers.project(), draft)
            .map_err(ProjectError::Refused)?;

        let prov_path = self.buffers.root().join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため作成できません",
            ));
        }
        let prov = read_provenance(self.buffers.root())?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に作成できません",
            ));
        }
        let prior_provenance: Vec<PriorFieldProvenance> = written
            .iter()
            .map(|key| PriorFieldProvenance {
                file: file.clone(),
                key: key.clone(),
                ..PriorFieldProvenance::default()
            })
            .collect();

        let folder = self
            .buffers
            .root()
            .join(format!("bible/entries/{}", draft.type_id));
        fs::create_dir_all(&folder).map_err(|source| ProjectError::Write {
            path: folder.clone(),
            source,
        })?;
        self.ensure_inside_root(&folder)?;
        self.ensure_inside_root(&full)?;
        // `create_new(true)` で既存ファイルへの上書きを OS レベルで拒否する。
        let mut handle = match OpenOptions::new().write(true).create_new(true).open(&full) {
            Ok(h) => h,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return Err(ProjectError::Refused(format!(
                    "{file} はすでに存在するため作成しません（既存エントリは上書きしません）"
                )));
            }
            Err(source) => {
                return Err(ProjectError::Write {
                    path: full.clone(),
                    source,
                });
            }
        };
        if let Err(source) = handle
            .write_all(text.as_bytes())
            .and_then(|()| handle.flush())
        {
            drop(handle);
            let _ = fs::remove_file(&full);
            return Err(ProjectError::Write {
                path: full.clone(),
                source,
            });
        }
        drop(handle);

        let at = provenance_now();
        let mut records = reset_field_records(&prov, &file, &at);
        for key in &written {
            records.push(Record {
                file: Some(file.clone()),
                key: Some(key.clone()),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                ..Record::default()
            });
        }
        if !records.is_empty()
            && let Err(e) = append_provenance(self.buffers.root(), &records)
        {
            if let Err(rb_err) = safe_rollback_remove(self.buffers.root(), &file, &text) {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらに作成ファイルの巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(e);
        }

        self.field_provenance_problem = None;
        self.buffers
            .settings_written_mut()
            .insert(file.clone(), text.clone());
        self.reload_settings()?;
        Ok(EntryCreated {
            path: file,
            text,
            written,
            prior_provenance,
        })
    }

    /// [`Workspace::create_ai_entry_only`] で新規作成した設定DBエントリを 1 手で取り消す（T6-05・T6-06、D103）。
    /// 作成後に変更されていないことをディスク一致で検証してからファイルを削除し、出自も巻き戻す。
    pub fn undo_created_entry(
        &mut self,
        path: &str,
        expected_text: &str,
        prior_provenance: &[PriorFieldProvenance],
    ) -> Result<(), ProjectError> {
        let refused = ProjectError::Refused;
        if !path.starts_with("bible/entries/") || !is_entry_or_concept_path(path) {
            return Err(refused(format!(
                "{path} は設定DBのエントリではないため作成を取り消せません"
            )));
        }
        let full = self.buffers.root().join(path);
        self.ensure_inside_root(&full)?;
        match read_disk(&full) {
            Disk::Text(on_disk) if on_disk == expected_text => {}
            Disk::Missing => {
                return Err(refused(format!("{path} はすでに無いため取り消せません")));
            }
            Disk::Unreadable => {
                return Err(refused(format!("{path} を読めないため取り消せません")));
            }
            Disk::Text(_) => {
                return Err(refused(format!(
                    "{path} は作成した後に編集されているため取り消せません"
                )));
            }
        }
        if fs::metadata(&full).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &full,
                io::ErrorKind::PermissionDenied,
                "読み取り専用のファイルのため取り消せません",
            ));
        }

        let prov_path = self.buffers.root().join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため取り消せません",
            ));
        }

        let at = provenance_now();
        let mut records = Vec::new();
        let mut covered = BTreeSet::new();
        for prior in prior_provenance {
            if prior.file != path {
                return Err(refused(format!(
                    "取り消し対象外のファイル {} の出自は復元できません",
                    prior.file
                )));
            }
            if prior.key.is_empty() || prior.key.chars().any(char::is_control) {
                return Err(refused("出自の項目名が不正です".to_owned()));
            }
            if let Some(origin) = prior.origin.as_deref()
                && !matches!(origin, HUMAN | AI | AI_EDITED)
            {
                return Err(refused(format!("知らない出自「{origin}」は復元できません")));
            }
            if !covered.insert(prior.key.as_str()) {
                continue;
            }
            let (origin, task, model) = match prior.origin.as_deref() {
                None | Some(HUMAN) => (HUMAN.to_owned(), String::new(), String::new()),
                Some(AI) => (AI.to_owned(), prior.task.clone(), prior.model.clone()),
                Some(AI_EDITED) => (
                    AI_EDITED.to_owned(),
                    prior.task.clone(),
                    prior.model.clone(),
                ),
                Some(_) => unreachable!(),
            };
            records.push(Record {
                file: Some(prior.file.clone()),
                key: Some(prior.key.clone()),
                origin,
                task,
                model,
                at: at.clone(),
                ..Record::default()
            });
        }

        fs::remove_file(&full).map_err(|source| ProjectError::Write {
            path: full.clone(),
            source,
        })?;
        if !records.is_empty()
            && let Err(e) = append_provenance(self.buffers.root(), &records)
        {
            if let Err(rb_err) = write_source(self.buffers.root(), path, expected_text) {
                return Err(refused(format!(
                    "出自の復元に失敗しました（{e}）。さらに削除の巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            let _ = self.reload_settings();
            return Err(e);
        }
        self.buffers.settings_written_mut().remove(path);
        self.reload_settings()?;
        Ok(())
    }

    /// AI の下書きの項目の案を採用する（人の操作。T4-4）：企画書かエントリの、その項目の値を案で置き換え（本文は
    /// [`scn_lang::provenance::BODY_KEY`]）、出自を `ai` と記録する。`seen` は画面が案を見せたときの内容で、外部でその
    /// 項目が変わっていれば書かずに [`EntryEdit::Conflict`] を返す。出自を書けなければ
    /// [`Self::take_field_provenance_problem`] で受け取れる。
    pub fn adopt_field_proposal(
        &mut self,
        file: &str,
        key: &str,
        value: &serde_json::Value,
        seen: &str,
        task: &str,
        model: &str,
    ) -> Result<EntryEdit, ProjectError> {
        if !is_field_file(file) {
            return Err(error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        let path = self.entry_path(file)?;
        let mut created_concept = false;
        let current = match self.read_settings_file(&path) {
            Ok(text) => text,
            Err(ProjectError::Io { source, .. } | ProjectError::Write { source, .. })
                if file == CONCEPT_FILE
                    && source.kind() == io::ErrorKind::NotFound
                    && seen.is_empty() =>
            {
                created_concept = true;
                crate::scaffold::CONCEPT_TEMPLATE.to_owned()
            }
            Err(e) => return Err(e),
        };
        let body = key == scn_lang::provenance::BODY_KEY;
        if !created_concept && current != seen {
            let changed = if body {
                body_of(&current) != body_of(seen)
            } else {
                let at = |text: &str| front_fields(text).ok().and_then(|f| f.get(key).cloned());
                at(&current) != at(seen)
            };
            if changed {
                return Ok(EntryEdit::Conflict { text: current });
            }
        }
        let text = if body {
            let Some(body) = value.as_str() else {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidInput,
                    "本文の案が文字列ではありません",
                ));
            };
            set_body(&current, body)
        } else {
            match set_field(&current, key, value) {
                Ok(text) => text,
                Err(e) => {
                    return Ok(EntryEdit::Unsupported {
                        message: e.to_string(),
                    });
                }
            }
        };
        self.write_settings_file(file, &text)?;
        if created_concept {
            self.reset_stale_fields(CONCEPT_FILE);
        }
        self.field_provenance_problem = self
            .record_ai_fields(file, &[key.to_owned()], task, model)
            .err();
        Ok(EntryEdit::Saved { text })
    }

    /// AI の項目案を1件または複数件まとめて採用する（T4-39、D095）。
    ///
    /// すべての対象項目について型・モード・別名衝突・`seen` との衝突・フロントマター整合を先に確認し、
    /// 1つでも衝突・失敗すればファイルを書き換えずに返す（原子的な一括採用）。値が変わった項目だけ
    /// 出自を `ai` と記録する。
    pub fn adopt_field_proposals(
        &mut self,
        file: &str,
        items: &[FieldAdoptItem],
        seen: &str,
        task: &str,
        model: &str,
    ) -> Result<AdoptEdit, ProjectError> {
        if !is_field_file(file) {
            return Err(error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        if items.is_empty() {
            return Err(error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                "採用する項目がありません",
            ));
        }
        let mut seen_keys = BTreeSet::new();
        for item in items {
            let k = item.key.as_str();
            if k.is_empty()
                || k != k.trim()
                || k.chars().any(char::is_control)
                || matches!(k, "id" | "name" | "status")
            {
                return Err(error(
                    &self.buffers.root().join(file),
                    io::ErrorKind::InvalidInput,
                    &format!("項目 {k:?} は採用で書き換えられません"),
                ));
            }
            if !seen_keys.insert(k) {
                return Err(error(
                    &self.buffers.root().join(file),
                    io::ErrorKind::InvalidInput,
                    &format!("項目 {k} が重複しています"),
                ));
            }
        }
        let path = self.entry_path(file)?;
        self.ensure_inside_root(&path)?;
        let current = self.read_settings_file(&path)?;

        // 未終端の `---` フロントマターを持つファイルに本文置換等を適用するとフロントマターごと消えるため拒否する。
        if has_unterminated_front(&current) {
            return Ok(AdoptEdit::Unsupported {
                message: "フロントマターに閉じの `---` が無いため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }

        let orig_has_front = has_front(&current);
        let orig_front = front_fields(&current);
        if current != seen {
            if has_unterminated_front(seen) {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            }
            let seen_has_front = has_front(seen);
            let seen_front = front_fields(seen);
            let (Ok(cur_map), Ok(seen_map)) = (&orig_front, &seen_front) else {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            };
            if orig_has_front != seen_has_front
                || cur_map.get("id") != seen_map.get("id")
                || cur_map.get("name") != seen_map.get("name")
            {
                let _ = self.reload_settings();
                return Ok(AdoptEdit::Conflict { text: current });
            }
            for item in items {
                let changed = if item.key == scn_lang::provenance::BODY_KEY {
                    body_of(&current).replace("\r\n", "\n") != body_of(seen).replace("\r\n", "\n")
                } else {
                    cur_map.get(&item.key) != seen_map.get(&item.key)
                };
                if changed {
                    let _ = self.reload_settings();
                    return Ok(AdoptEdit::Conflict { text: current });
                }
            }
        }

        // 設定DBのエントリなら現在の型定義を突き合わせて、削除済み項目や型不一致の書き込みを防ぐ。
        let bible_entry = if file.starts_with("bible/entries/") {
            let Some(e) = self
                .buffers
                .project()
                .bible
                .entries
                .iter()
                .find(|e| e.path == file)
            else {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidInput,
                    "設定DBのエントリが見つかりません",
                ));
            };
            Some((e.id.clone(), e.type_id.clone()))
        } else {
            None
        };
        let type_fields = bible_entry.as_ref().and_then(|(_, type_id)| {
            self.buffers
                .project()
                .bible
                .types
                .iter()
                .find(|t| &t.id == type_id)
                .map(|t| t.fields.clone())
        });
        let other_characters: Vec<_> = match &bible_entry {
            Some((id, type_id)) if type_id == self.buffers.project().bible.character_type() => self
                .project()
                .characters
                .iter()
                .filter(|c| &c.id != id)
                .cloned()
                .collect(),
            _ => Vec::new(),
        };

        let mut text = current.clone();
        let mut written_keys = Vec::with_capacity(items.len());
        for item in items {
            if item.key == scn_lang::provenance::BODY_KEY {
                let Some(prop) = item.value.as_str() else {
                    return Err(error(
                        &path,
                        io::ErrorKind::InvalidInput,
                        "本文の案が文字列ではありません",
                    ));
                };
                let cur_norm = body_of(&text).replace("\r\n", "\n");
                let prop_norm = prop.replace("\r\n", "\n");
                let next_body = match item.mode {
                    FieldAdoptMode::Replace => {
                        if prop_norm.trim().is_empty() {
                            String::new()
                        } else if prop_norm.ends_with('\n') {
                            prop_norm
                        } else {
                            format!("{prop_norm}\n")
                        }
                    }
                    FieldAdoptMode::Append => {
                        let prop_body = prop_norm.trim_matches(['\r', '\n']);
                        if cur_norm.trim().is_empty() {
                            if prop_body.is_empty() {
                                cur_norm.clone()
                            } else {
                                format!("{prop_body}\n")
                            }
                        } else if prop_body.is_empty() {
                            cur_norm.clone()
                        } else {
                            format!("{}\n\n{prop_body}\n", cur_norm.trim_end_matches('\n'))
                        }
                    }
                    FieldAdoptMode::AddUnique => {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            "本文にリスト追加は使えません",
                        ));
                    }
                };
                if next_body.trim() == cur_norm.trim() {
                    continue;
                }
                text = set_body(&text, &next_body);
                written_keys.push(item.key.clone());
                continue;
            }

            let field_def = if let Some(ref defs) = type_fields {
                let Some(def) = defs.iter().find(|f| f.key == item.key) else {
                    return Err(error(
                        &path,
                        io::ErrorKind::InvalidInput,
                        &format!("項目 {} は現在の型定義にありません", item.key),
                    ));
                };
                Some(def)
            } else {
                None
            };
            if let Some(def) = field_def {
                match item.mode {
                    FieldAdoptMode::Append if def.kind != FieldType::Longtext => {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!("項目 {} は複数行ではないため追記できません", item.key),
                        ));
                    }
                    FieldAdoptMode::AddUnique
                        if !matches!(def.kind, FieldType::List { .. } | FieldType::Multiselect) =>
                    {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!("項目 {} はリストではないため追加できません", item.key),
                        ));
                    }
                    _ => {}
                }
            }

            let cur_val = front_fields(&text)
                .ok()
                .and_then(|f| f.get(&item.key).cloned());
            let final_val = match item.mode {
                FieldAdoptMode::Replace => item.value.clone(),
                FieldAdoptMode::Append => {
                    let Some(prop) = item.value.as_str() else {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!("{} の追記の案が文字列ではありません", item.key),
                        ));
                    };
                    let prop_norm = prop.replace("\r\n", "\n");
                    let prop_body = prop_norm.trim_matches(['\r', '\n']);
                    match &cur_val {
                        None | Some(serde_json::Value::Null) => {
                            serde_json::Value::String(prop_body.to_owned())
                        }
                        Some(serde_json::Value::String(cur)) => {
                            let cur_norm = cur.replace("\r\n", "\n");
                            if cur_norm.trim().is_empty() {
                                serde_json::Value::String(prop_body.to_owned())
                            } else if prop_body.is_empty() {
                                serde_json::Value::String(cur_norm)
                            } else {
                                serde_json::Value::String(format!(
                                    "{}\n{prop_body}",
                                    cur_norm.trim_end_matches('\n')
                                ))
                            }
                        }
                        Some(_) => {
                            return Err(error(
                                &path,
                                io::ErrorKind::InvalidInput,
                                &format!("{} は文字列ではないため追記できません", item.key),
                            ));
                        }
                    }
                }
                FieldAdoptMode::AddUnique => {
                    let Some(prop_arr) = item.value.as_array() else {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!("{} のリスト追加の案がリストではありません", item.key),
                        ));
                    };
                    let mut merged: Vec<serde_json::Value> = match &cur_val {
                        None | Some(serde_json::Value::Null) => Vec::new(),
                        Some(serde_json::Value::Array(existing)) => existing.clone(),
                        Some(serde_json::Value::String(s)) if s.trim().is_empty() => Vec::new(),
                        Some(serde_json::Value::Object(_)) => {
                            return Err(error(
                                &path,
                                io::ErrorKind::InvalidInput,
                                &format!("{} は対応表のためリスト追加できません", item.key),
                            ));
                        }
                        Some(scalar) => vec![scalar.clone()],
                    };
                    for v in prop_arr {
                        if !merged.contains(v) {
                            merged.push(v.clone());
                        }
                    }
                    serde_json::Value::Array(merged)
                }
            };

            // 型定義に照らして最終値を検証する（伏線の payoff リスト特例を含む）。
            if let (Some((_, type_id)), Some(def)) = (&bible_entry, field_def) {
                let payoff = type_id == FORESHADOW_TYPE && def.key == FORESHADOW_PAYOFF;
                if !payoff && let Some(problem) = check_value(&def.kind, &def.options, &final_val) {
                    return Err(error(
                        &path,
                        io::ErrorKind::InvalidInput,
                        &format!("{} は{problem}", item.key),
                    ));
                }
            }
            // キャラクターの呼び名が他キャラのID・名前・呼び名と重なると話者解決が壊れるため防ぐ。
            if item.key == "aliases"
                && !other_characters.is_empty()
                && let Some(arr) = final_val.as_array()
            {
                for alias in arr.iter().filter_map(serde_json::Value::as_str) {
                    let trimmed = alias.trim();
                    if !trimmed.is_empty()
                        && !matches!(
                            resolve_character_in(&other_characters, trimmed),
                            Resolution::NotFound
                        )
                    {
                        return Err(error(
                            &path,
                            io::ErrorKind::InvalidInput,
                            &format!(
                                "呼び名「{trimmed}」はほかのキャラクターの名前・呼び名と重なるため採用できません"
                            ),
                        ));
                    }
                }
            }

            // 値が実質変わっていなければ書き込み・出自記録ともスキップする（人手入力への誤った AI 出自付与を防ぐ）。
            let unchanged = match (&cur_val, &final_val) {
                (Some(serde_json::Value::String(a)), serde_json::Value::String(b)) => {
                    a.replace("\r\n", "\n") == b.replace("\r\n", "\n")
                }
                (Some(a), b) => a == b,
                (None, _) => false,
            };
            if unchanged {
                continue;
            }
            match set_field(&text, &item.key, &final_val) {
                Ok(next) => {
                    text = next;
                    written_keys.push(item.key.clone());
                }
                Err(e) => {
                    return Ok(AdoptEdit::Unsupported {
                        message: e.to_string(),
                    });
                }
            }
        }

        if written_keys.is_empty() {
            return Ok(AdoptEdit::Saved {
                text: current,
                changes: Vec::new(),
                diffs: Vec::new(),
                prior_provenance: Vec::new(),
            });
        }

        // 本文経由の偽フロントマター注入や未終端 `---` 破損が無いことを書く前に検証する。
        if has_unterminated_front(&text) {
            return Ok(AdoptEdit::Unsupported {
                message: "書き換え後に未終端のフロントマターになるため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }
        let after_has_front = has_front(&text);
        let Ok(after_front) = front_fields(&text) else {
            return Ok(AdoptEdit::Unsupported {
                message: "書き換え後のフロントマターを読めないため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        };
        if let Ok(before_front) = &orig_front
            && (after_has_front != orig_has_front
                || after_front.get("id") != before_front.get("id")
                || after_front.get("name") != before_front.get("name")
                || after_front.get("status") != before_front.get("status"))
        {
            return Ok(AdoptEdit::Unsupported {
                message: "書き換えでフロントマターの構造や識別子が変わるため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }

        // 出自の読込と差分計算は、最終ディスク一致検証の「前」に済ませて TOCTOU ウィンドウを最小化する。
        // 出自記録が読めない・壊れているときは元の出自を human と偽造せず採用を中止する（fail-closed）。
        let prov_path = self.buffers.root().join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        let prov = read_provenance(self.buffers.root())?;
        if !prov.problems.is_empty() {
            return Err(error(
                &prov_path,
                io::ErrorKind::InvalidData,
                "出自の記録（ai/provenance.jsonl）に壊れた行があるため、安全に一括採用できません",
            ));
        }
        let latest = prov.latest_fields();
        let prior_provenance: Vec<PriorFieldProvenance> = written_keys
            .iter()
            .map(|key| match latest.get(&(file, key.as_str())) {
                Some(rec) => PriorFieldProvenance {
                    file: file.to_owned(),
                    key: key.clone(),
                    origin: Some(rec.origin.clone()),
                    task: rec.task.clone(),
                    model: rec.model.clone(),
                    value_hash: rec.value_hash.clone(),
                },
                None => PriorFieldProvenance {
                    file: file.to_owned(),
                    key: key.clone(),
                    ..PriorFieldProvenance::default()
                },
            })
            .collect();

        // 変更前→変更後の項目差分を組み立てる（第3段の影響範囲スキャンへ渡せる形。T4-41）。
        let diffs: Vec<crate::impact_scope::FieldDiffItem> = if let Ok(d) =
            crate::impact_scope::diff_entry_texts(self.buffers.project(), file, &current, &text)
        {
            d
        } else {
            written_keys
                .iter()
                .map(|key| {
                    let (before, after) = if key == scn_lang::provenance::BODY_KEY {
                        let b = body_of(&current).replace("\r\n", "\n");
                        let a = body_of(&text).replace("\r\n", "\n");
                        (
                            (!b.trim().is_empty())
                                .then(|| serde_json::Value::String(b.trim().to_owned())),
                            (!a.trim().is_empty())
                                .then(|| serde_json::Value::String(a.trim().to_owned())),
                        )
                    } else {
                        (
                            orig_front.as_ref().ok().and_then(|m| m.get(key).cloned()),
                            after_front.get(key).cloned(),
                        )
                    };
                    crate::impact_scope::FieldDiffItem {
                        key: key.clone(),
                        before,
                        after,
                    }
                })
                .collect()
        };

        let changes = vec![FileChange {
            path: file.to_owned(),
            before: Some(current.clone()),
            after: Some(text.clone()),
        }];

        // 書き込み直前にシンボリックリンクと外部変更・出自記録の書込権限を最終確認する。
        self.ensure_inside_root(&path)?;
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため採用できません",
            ));
        }
        let latest_disk = self.read_settings_file(&path)?;
        if latest_disk != current {
            let _ = self.reload_settings();
            return Ok(AdoptEdit::Conflict { text: latest_disk });
        }

        self.field_provenance_problem = None;
        write_source(self.buffers.root(), file, &text)?;
        let at = provenance_now();
        let prov_records: Vec<Record> = written_keys
            .iter()
            .map(|key| Record {
                file: Some(file.to_owned()),
                key: Some(key.clone()),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                ..Record::default()
            })
            .collect();
        if !prov_records.is_empty()
            && let Err(e) = append_provenance(self.buffers.root(), &prov_records)
        {
            if let Err(rb_err) = safe_rollback_write(self.buffers.root(), file, &text, &current) {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{e}）。さらにファイルの巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(e);
        }
        self.buffers
            .settings_written_mut()
            .insert(file.to_owned(), text.clone());
        if !is_idea_path(file) && !is_plot_path(file) {
            self.reload_settings()?;
        }
        Ok(AdoptEdit::Saved {
            text,
            changes,
            diffs,
            prior_provenance,
        })
    }

    /// 設定DBエントリ・企画書の現在内容をアイデアメモ（`ideas/idea-NNN.md`、`status: 保留`、人手出自）へ
    /// 可読かつ無損失に退避する（大幅見直し前のスナップショット。T4-40、D096）。
    pub fn snapshot_entry(
        &mut self,
        file: &str,
        reason: Option<&str>,
    ) -> Result<(String, String), ProjectError> {
        if !is_entry_or_concept_path(file) {
            return Err(error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        let path = self.entry_path(file)?;
        self.ensure_inside_root(&path)?;
        let raw = self.read_settings_file(&path)?;

        // 要約と全文退避でリビジョンが食い違わないよう、いま読んだディスク本文（`raw`）から要約を作る。
        let parsed_front = (!has_unterminated_front(&raw))
            .then(|| front_fields(&raw).ok())
            .flatten();
        let raw_body = body_of(&raw).trim();
        let (display_name, mut summary_lines) = if file == CONCEPT_FILE {
            ("企画書".to_owned(), Vec::new())
        } else {
            let entry_meta = self
                .buffers
                .project()
                .bible
                .entries
                .iter()
                .find(|e| e.path == file);
            let type_id_owned = entry_meta
                .map(|e| e.type_id.clone())
                .or_else(|| file.split('/').nth(2).map(str::to_owned));
            let fallback_id = entry_meta.map(|e| e.id.clone()).unwrap_or_else(|| {
                Path::new(file)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file.to_owned())
            });
            let name = parsed_front
                .as_ref()
                .and_then(|m| m.get("name"))
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or(fallback_id);
            let mut lines = Vec::new();
            if let Some(ref map) = parsed_front {
                let defs = type_id_owned
                    .as_deref()
                    .and_then(|tid| {
                        self.buffers
                            .project()
                            .bible
                            .types
                            .iter()
                            .find(|t| t.id == tid)
                    })
                    .map(|t| t.fields.as_slice())
                    .unwrap_or_default();
                let mut seen_keys = BTreeSet::new();
                for def in defs {
                    if matches!(def.key.as_str(), "id" | "name" | "status") {
                        continue;
                    }
                    seen_keys.insert(def.key.as_str());
                    if let Some(val) = map.get(&def.key)
                        && let Some(rendered) = snapshot_plain_value(val)
                    {
                        lines.push(format!("- {}：{rendered}", def.label));
                    }
                }
                for (k, val) in map {
                    if !matches!(k.as_str(), "id" | "name" | "status")
                        && !seen_keys.contains(k.as_str())
                        && let Some(rendered) = snapshot_plain_value(val)
                    {
                        lines.push(format!("- {k}：{rendered}"));
                    }
                }
            }
            if !raw_body.is_empty() {
                lines.push(format!("- 本文：{raw_body}"));
            }
            (name, lines)
        };

        let mut body_parts = vec![format!("【設定スナップショット】{display_name}（{file}）")];
        if let Some(reason) = reason.map(str::trim).filter(|s| !s.is_empty()) {
            body_parts.push(format!("見直し前の退避：{reason}"));
        }
        if !summary_lines.is_empty() {
            let mut section = vec!["### 退避時点の主な設定".to_owned()];
            section.append(&mut summary_lines);
            body_parts.push(section.join("\n"));
        }
        let fence = safe_markdown_fence(&raw);
        let raw_block = if raw.ends_with('\n') {
            format!("### 元のファイル全文\n{fence}markdown\n{raw}{fence}")
        } else {
            format!("### 元のファイル全文（末尾改行なし）\n{fence}markdown\n{raw}\n{fence}")
        };
        body_parts.push(raw_block);
        let body = body_parts.join("\n\n");
        let tags = vec!["設定スナップショット".to_owned(), display_name];
        let created = provenance_now();
        self.create_idea_with_created(&body, &tags, "保留", Some(&created))
    }

    /// 設定DBエントリ・企画書への一括採用（`FileChange` ベース）を原子的に取り消し、
    /// `ai/provenance.jsonl` の項目出自も変更前の状態へ追記式で巻き戻す（T4-40、D096）。
    /// 途中のファイル書込または出自追記に失敗した場合は、書き終えたファイルを `after` へロールバックしてエラーを返す。
    pub fn restore_entry_files(
        &mut self,
        changes: &[FileChange],
        prior_provenance: &[PriorFieldProvenance],
    ) -> Result<(), ProjectError> {
        let refused = ProjectError::Refused;
        if changes.is_empty() {
            return Err(refused("取り消す変更がありません".to_owned()));
        }
        let mut seen_paths = BTreeSet::new();
        let mut changed_keys: BTreeSet<(&str, String)> = BTreeSet::new();

        // 1. 全件のパス・YAML 整合・シンボリックリンク・現在内容・書込権限を先に検証する。
        for change in changes {
            let path_str = change.path.as_str();
            if !is_entry_or_concept_path(path_str) {
                return Err(refused(format!(
                    "{path_str} は設定DBエントリでも企画書でもないので、戻せません"
                )));
            }
            if !seen_paths.insert(path_str) {
                return Err(refused(format!(
                    "{path_str} が取り消し対象に重複しています"
                )));
            }
            let Some(after) = &change.after else {
                return Err(refused(format!(
                    "{path_str} の変更後の内容が無いため戻せません"
                )));
            };
            if let Some(before) = &change.before {
                if has_unterminated_front(before) {
                    return Err(refused(format!(
                        "{path_str} の戻し先に未終端のフロントマターがあるため戻せません"
                    )));
                }
                let before_map = front_fields(before).map_err(|e| {
                    refused(format!(
                        "{path_str} の戻し先のフロントマターを YAML として読めないため戻せません：{e}"
                    ))
                })?;
                let after_map = front_fields(after).unwrap_or_default();
                for key in before_map.keys().chain(after_map.keys()) {
                    if before_map.get(key) != after_map.get(key) {
                        changed_keys.insert((path_str, key.clone()));
                    }
                }
                let b_body = body_of(before).replace("\r\n", "\n");
                let a_body = body_of(after).replace("\r\n", "\n");
                if b_body.trim() != a_body.trim() {
                    changed_keys.insert((path_str, scn_lang::provenance::BODY_KEY.to_owned()));
                }
            } else if path_str == CONCEPT_FILE {
                // 新規作成した企画書（`concept.md`）の Undo 時は全項目（空本文含む）を変更対象として削除を許可する（T6-06）。
                let after_map = front_fields(after).unwrap_or_default();
                for key in after_map.keys() {
                    changed_keys.insert((path_str, key.clone()));
                }
                changed_keys.insert((path_str, scn_lang::provenance::BODY_KEY.to_owned()));
            } else {
                return Err(refused(format!(
                    "{path_str} は設定ファイルなので、作ったり消したりして戻せません"
                )));
            }

            let full = self.buffers.root().join(path_str);
            self.ensure_inside_root(&full)?;
            match read_disk(&full) {
                Disk::Text(on_disk) if on_disk == *after => {}
                Disk::Unreadable => {
                    return Err(refused(format!("{path_str} を読めないので、戻せません")));
                }
                _ => {
                    return Err(refused(format!(
                        "{path_str} が書いた後に変わっているので、戻せません"
                    )));
                }
            }
            if fs::metadata(&full).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &full,
                    io::ErrorKind::PermissionDenied,
                    "読み取り専用のファイルのため戻せません",
                ));
            }
        }

        let prov_path = self.buffers.root().join(PROVENANCE_FILE);
        self.ensure_inside_root(&prov_path)?;
        if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
            return Err(error(
                &prov_path,
                io::ErrorKind::PermissionDenied,
                "出自の記録（ai/provenance.jsonl）が読み取り専用のため戻せません",
            ));
        }

        // 2. 出自復元レコードを検証・事前構築する（未変更キーへの出自偽造や不正な出自値を拒否する）。
        let at = provenance_now();
        let mut records = Vec::new();
        let mut covered: BTreeSet<(&str, &str)> = BTreeSet::new();
        for prior in prior_provenance {
            if !seen_paths.contains(prior.file.as_str()) {
                return Err(refused(format!(
                    "取り消し対象外のファイル {} の出自は復元できません",
                    prior.file
                )));
            }
            if prior.key.is_empty() || prior.key.chars().any(char::is_control) {
                return Err(refused("出自の項目名が不正です".to_owned()));
            }
            if let Some(origin) = prior.origin.as_deref()
                && !matches!(origin, HUMAN | AI | AI_EDITED)
            {
                return Err(refused(format!("知らない出自「{origin}」は復元できません")));
            }
            if !changed_keys.contains(&(prior.file.as_str(), prior.key.clone())) {
                return Err(refused(format!(
                    "{} の項目 {} は変更されていないため出自を復元できません",
                    prior.file, prior.key
                )));
            }
            if !covered.insert((prior.file.as_str(), prior.key.as_str())) {
                continue;
            }
            let (origin, task, model) = match prior.origin.as_deref() {
                None | Some(HUMAN) => (HUMAN.to_owned(), String::new(), String::new()),
                Some(AI) => (AI.to_owned(), prior.task.clone(), prior.model.clone()),
                Some(AI_EDITED) => (
                    AI_EDITED.to_owned(),
                    prior.task.clone(),
                    prior.model.clone(),
                ),
                Some(_) => unreachable!(),
            };
            records.push(Record {
                file: Some(prior.file.clone()),
                key: Some(prior.key.clone()),
                origin,
                task,
                model,
                at: at.clone(),
                ..Record::default()
            });
        }
        if let Ok(prov) = read_provenance(self.buffers.root()) {
            for change in changes {
                if let (Some(after), Some(before)) = (&change.after, &change.before) {
                    for rec in edited_ai_fields(&change.path, after, before, &prov, &at) {
                        if let Some(key) = rec.key.as_deref()
                            && !covered.contains(&(change.path.as_str(), key))
                        {
                            records.push(rec);
                        }
                    }
                }
            }
        }

        // 3. 逆順にファイルを復元し、途中で失敗したら既に書き換えたファイルを `after` へロールバックする。
        let mut committed: Vec<(&str, Option<&str>, &str)> = Vec::new();
        let rollback_committed =
            |root: &Path, written: &[(&str, Option<&str>, &str)]| -> Vec<String> {
                let mut failed = Vec::new();
                for (p, _, after_text) in written.iter().rev() {
                    if let Err(e) = write_source(root, p, after_text) {
                        failed.push(format!("{p}: {e}"));
                    }
                }
                failed
            };

        for change in changes.iter().rev() {
            let path_str = change.path.as_str();
            let Some(after) = change.after.as_deref() else {
                continue;
            };
            let full = self.buffers.root().join(path_str);
            let step_err = self
                .ensure_inside_root(&full)
                .and_then(|()| match read_disk(&full) {
                    Disk::Text(on_disk) if on_disk == after => Ok(()),
                    _ => Err(refused(format!(
                        "{path_str} が戻す直前に変わったため取り消しませんでした"
                    ))),
                })
                .and_then(|()| match change.before.as_deref() {
                    Some(before) => write_source(self.buffers.root(), path_str, before),
                    None => fs::remove_file(&full).map_err(|source| ProjectError::Write {
                        path: full.clone(),
                        source,
                    }),
                });
            if let Err(err) = step_err {
                let rb_errs = rollback_committed(self.buffers.root(), &committed);
                if rb_errs.is_empty() {
                    return Err(err);
                }
                return Err(refused(format!(
                    "{err}（さらに巻き戻しにも失敗しました：{}）",
                    rb_errs.join("、")
                )));
            }
            committed.push((path_str, change.before.as_deref(), after));
        }

        // 4. 出自を追記する。失敗したら全ファイルを `after` へロールバックしてエラーを返し、
        //    出自不整合のまま成功扱いにしない（T4-40）。
        self.field_provenance_problem = None;
        if !records.is_empty()
            && let Err(err) = append_provenance(self.buffers.root(), &records)
        {
            let rb_errs = rollback_committed(self.buffers.root(), &committed);
            let _ = self.reload_settings();
            if rb_errs.is_empty() {
                return Err(err);
            }
            return Err(refused(format!(
                "出自の復元に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{}",
                rb_errs.join("、")
            )));
        }

        for (path_str, before, _) in &committed {
            match before {
                Some(b) => {
                    self.buffers
                        .settings_written_mut()
                        .insert((*path_str).to_owned(), (*b).to_owned());
                }
                None => {
                    self.buffers.settings_written_mut().remove(*path_str);
                }
            }
        }
        self.reload_settings()?;
        Ok(())
    }

    /// AI が書いた項目の出自を記録する（T4-4）。
    pub(super) fn record_ai_fields(
        &self,
        file: &str,
        keys: &[String],
        task: &str,
        model: &str,
    ) -> Result<(), String> {
        let at = provenance_now();
        let records: Vec<Record> = keys
            .iter()
            .map(|key| Record {
                file: Some(file.to_owned()),
                key: Some(key.clone()),
                origin: AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                ..Record::default()
            })
            .collect();
        append_provenance(self.buffers.root(), &records).map_err(|e| e.to_string())
    }

    /// 企画書かエントリを作り直したパスに残っている AI の項目の記録を打ち消す（T4-3）。
    pub(super) fn reset_stale_fields(&mut self, file: &str) {
        let result = read_provenance(self.buffers.root()).and_then(|provenance| {
            append_provenance(
                self.buffers.root(),
                &reset_field_records(&provenance, file, &provenance_now()),
            )
        });
        self.field_provenance_problem = result.err().map(|e| e.to_string());
    }

    /// 履歴・退避スナップショットから選んだ複数項目を一括復元する（T5-11、D099）。
    /// `seen` で fail-closed に衝突検知し、重複ターゲット・`id` 改変・型不一致・フロントマター破損を拒否したうえで
    /// 1 回の書込で反映し（再読込失敗時は自動ロールバック）、人手編集として出自を更新する。
    pub fn restore_entry_fields_from_history(
        &mut self,
        file: &str,
        items: &[crate::history::FieldRestoreItem],
        seen: &str,
    ) -> Result<EntryEdit, ProjectError> {
        if !is_entry_or_concept_path(file) {
            return Err(error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        if items.is_empty() {
            return Ok(EntryEdit::Unsupported {
                message: "復元する項目が選ばれていません".to_owned(),
            });
        }
        let mut target_seen: BTreeSet<(bool, &str)> = BTreeSet::new();
        for item in items {
            if !target_seen.insert((item.is_body, item.key.as_str())) {
                return Ok(EntryEdit::Unsupported {
                    message: format!("復元対象の項目 {} が重複しています", item.key),
                });
            }
            if item.is_body {
                if !item.present || !item.value.is_string() {
                    return Ok(EntryEdit::Unsupported {
                        message: "本文の復元値が文字列ではありません".to_owned(),
                    });
                }
            } else {
                let k = item.key.as_str();
                if k == "id" {
                    return Ok(EntryEdit::Unsupported {
                        message:
                            "id は部分復元できません（ID の変更は「IDを変える」を使ってください）"
                                .to_owned(),
                    });
                }
                if k.is_empty() || k != k.trim() || k.chars().any(char::is_control) {
                    return Ok(EntryEdit::Unsupported {
                        message: format!("項目名 {k:?} は復元できません"),
                    });
                }
            }
        }
        let path = self.entry_path(file)?;
        self.ensure_inside_root(&path)?;
        let current = self.read_settings_file(&path)?;
        if has_unterminated_front(&current) {
            return Ok(EntryEdit::Unsupported {
                message: "フロントマター（---）が閉じていないため復元できません".to_owned(),
            });
        }
        let orig_has_front = has_front(&current);
        let orig_front = front_fields(&current);
        // fail-closed な衝突検知：構文破損・フロントマター構造変化・id 変化・対象項目の変化があれば拒否する。
        if current != seen {
            if has_unterminated_front(seen) {
                let _ = self.reload_settings();
                return Ok(EntryEdit::Conflict { text: current });
            }
            let seen_has_front = has_front(seen);
            let seen_front = front_fields(seen);
            let (Ok(cur_map), Ok(seen_map)) = (&orig_front, &seen_front) else {
                let _ = self.reload_settings();
                return Ok(EntryEdit::Conflict { text: current });
            };
            if orig_has_front != seen_has_front || cur_map.get("id") != seen_map.get("id") {
                let _ = self.reload_settings();
                return Ok(EntryEdit::Conflict { text: current });
            }
            for item in items {
                let changed = if item.is_body {
                    body_of(seen).replace("\r\n", "\n") != body_of(&current).replace("\r\n", "\n")
                } else {
                    seen_map.contains_key(&item.key) != cur_map.contains_key(&item.key)
                        || seen_map.get(&item.key) != cur_map.get(&item.key)
                };
                if changed {
                    let _ = self.reload_settings();
                    return Ok(EntryEdit::Conflict { text: current });
                }
            }
        }

        // 型定義または企画書の既知スキーマに対して復元値の妥当性を事前検証する。
        let type_id = (file != CONCEPT_FILE).then(|| {
            self.buffers
                .project()
                .bible
                .entries
                .iter()
                .find(|e| e.path == file)
                .map(|e| e.type_id.clone())
                .or_else(|| file.split('/').nth(2).map(str::to_owned))
        });
        let type_id = type_id.flatten();
        let type_fields = type_id.as_deref().and_then(|tid| {
            self.buffers
                .project()
                .bible
                .types
                .iter()
                .find(|t| t.id == tid)
                .map(|t| t.fields.clone())
        });

        for item in items {
            if item.is_body || !item.present {
                continue;
            }
            if file == CONCEPT_FILE {
                let valid = match item.key.as_str() {
                    "logline" | "theme" | "tone" => item.value.is_null() || item.value.is_string(),
                    "volume" => item.value.is_null() || item.value.is_object(),
                    "main_characters" | "endings" => item.value.is_null() || item.value.is_array(),
                    _ => true,
                };
                if !valid {
                    return Ok(EntryEdit::Unsupported {
                        message: format!(
                            "企画書の項目 {} の型が一致しないため復元できません",
                            item.key
                        ),
                    });
                }
            } else {
                if item.key == "name" {
                    let ok = item
                        .value
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty() && !s.contains(['\r', '\n']));
                    if !ok {
                        return Ok(EntryEdit::Unsupported {
                            message: "name は空でない1行の文字列である必要があります".to_owned(),
                        });
                    }
                }
                if let (Some(tid), Some(defs)) = (type_id.as_deref(), type_fields.as_ref())
                    && let Some(def) = defs.iter().find(|f| f.key == item.key)
                {
                    let payoff = tid == FORESHADOW_TYPE && def.key == FORESHADOW_PAYOFF;
                    if !payoff
                        && let Some(problem) = check_value(&def.kind, &def.options, &item.value)
                    {
                        return Ok(EntryEdit::Unsupported {
                            message: format!("{} は{problem}", item.key),
                        });
                    }
                }
            }
        }

        let mut next = current.clone();
        for item in items {
            if item.is_body {
                let Some(body) = item.value.as_str() else {
                    return Ok(EntryEdit::Unsupported {
                        message: "本文の復元値が文字列ではありません".to_owned(),
                    });
                };
                next = set_body(&next, body);
            } else if !item.present {
                match remove_field(&next, &item.key) {
                    Ok(updated) => next = updated,
                    Err(e) => {
                        return Ok(EntryEdit::Unsupported {
                            message: e.to_string(),
                        });
                    }
                }
            } else {
                match set_field(&next, &item.key, &item.value) {
                    Ok(updated) => next = updated,
                    Err(e) => {
                        return Ok(EntryEdit::Unsupported {
                            message: e.to_string(),
                        });
                    }
                }
            }
        }

        // 書込前にフロントマター整合性・id 不変性を検証する（本文による偽フロントマター注入等を遮断）。
        if has_unterminated_front(&next) {
            return Ok(EntryEdit::Unsupported {
                message: "復元後に未終端のフロントマターになるため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }
        let after_has_front = has_front(&next);
        let Ok(after_front) = front_fields(&next) else {
            return Ok(EntryEdit::Unsupported {
                message:
                    "復元後のフロントマターを読めないため反映しませんでした（ソース表示で直します）"
                        .to_owned(),
            });
        };
        let touched_front = items.iter().any(|i| !i.is_body);
        if let Ok(before_front) = &orig_front
            && ((!touched_front && after_has_front != orig_has_front)
                || (orig_has_front && !after_has_front)
                || after_front.get("id") != before_front.get("id"))
        {
            return Ok(EntryEdit::Unsupported {
                message: "復元でフロントマターの構造や id が変わるため反映しませんでした（ソース表示で直します）"
                    .to_owned(),
            });
        }

        if next != current {
            self.ensure_inside_root(&path)?;
            write_source(self.buffers.root(), file, &next)?;
            if let Err(err) = self.reload_settings() {
                let _ = write_source(self.buffers.root(), file, &current);
                let _ = self.reload_settings();
                return Err(err);
            }
            self.buffers
                .settings_written_mut()
                .insert(file.to_owned(), next.clone());
            self.record_edited_ai_fields(file, &current, &next);
        }
        Ok(EntryEdit::Saved { text: next })
    }

    /// 組み込みのタスクの定義（`ai/<タスク>.yaml`）を、ひな形から作品フォルダに足す（T4-29。前に作った作品で、
    /// 新しく足したタスクを使えるように）。もうあるときと、ひな形の無いタスクは拒否する。足したパス。
    pub fn add_task_template(&mut self, task: &str) -> Result<String, ProjectError> {
        let file = format!("ai/{task}.yaml");
        let path = self.buffers.root().join(&file);
        let Some(text) = crate::scaffold::task_template(task) else {
            return Err(error(
                &path,
                io::ErrorKind::NotFound,
                "組み込みのタスクではありません",
            ));
        };
        if path.exists() {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "タスクの定義はもうあります",
            ));
        }
        fs::create_dir_all(self.buffers.root().join("ai")).map_err(|source| {
            ProjectError::Write {
                path: self.buffers.root().join("ai"),
                source,
            }
        })?;
        self.write_settings_file(&file, text)?;
        Ok(file)
    }

    /// ネタ出しの候補のうち人が選んだものを、順にアイデアメモ（未整理。プロット表示から足すときは `adopted` で
    /// 採用にし、未配置に出す。T4-38）として足し、本文の出自を `ai` と記録する（T4-29、D088）。足したメモのパスと内容と、途中で足せなかった理由（足せなかったところで止める。追加した項目は
    /// 残すので、画面に出して二重に足さないようにする）。出自を書けなかった理由は
    /// [`Self::take_field_provenance_problem`] で受け取れる。
    pub fn add_ai_ideas(
        &mut self,
        candidates: &[crate::draft_edit::IdeaCandidate],
        task: &str,
        model: &str,
        adopted: bool,
    ) -> (Vec<(String, String)>, Option<String>) {
        let status = if adopted { ADOPTED } else { UNSORTED };
        let mut added = Vec::new();
        let mut problem = None;
        for candidate in candidates {
            let made = self.create_idea_as(&candidate.memo_body(), &candidate.tags, status);
            let (file, text) = match made {
                Ok(made) => made,
                Err(e) => {
                    let failed = Some(format!(
                        "{}件目のメモを足せませんでした（それより前の{}件は足しました）：{e}",
                        added.len() + 1,
                        added.len()
                    ));
                    if problem.is_some() {
                        self.field_provenance_problem = problem;
                    }
                    return (added, failed);
                }
            };
            if let Err(e) = self.record_ai_fields(
                &file,
                &[scn_lang::provenance::BODY_KEY.to_owned()],
                task,
                model,
            ) {
                problem.get_or_insert(e);
            }
            added.push((file, text));
        }
        if problem.is_some() {
            self.field_provenance_problem = problem;
        }
        (added, None)
    }

    /// あらすじの下書き（AI の応答。T4-37）：そのルートのあらすじが無いか本文が空なら書き（`propose_only` なら
    /// 書かない）、出自を `ai` と記録する。本文があれば書かずに、今の本文と案を返す（人が採用する）。
    pub fn write_plot_draft(
        &mut self,
        route: Option<&str>,
        body: &str,
        propose_only: bool,
        task: &str,
        model: &str,
    ) -> Result<PlotDraft, ProjectError> {
        let existing = self.synopses().for_route(route).cloned();
        let empty = existing.as_ref().is_none_or(|s| s.body.trim().is_empty());
        if propose_only || !empty {
            return Ok(PlotDraft::Proposed {
                file: existing.as_ref().map(|s| s.file.clone()),
                route: route.map(str::to_owned),
                current: existing
                    .as_ref()
                    .map(|s| s.body.clone())
                    .unwrap_or_default(),
                proposed: body.to_owned(),
                seen: existing.map(|s| s.text),
            });
        }
        let written = match &existing {
            Some(s) => self.write_synopsis_as(
                Some(&s.file),
                None,
                Some(&s.text),
                body,
                Some((task, model)),
            )?,
            None => self.write_synopsis_as(None, route, None, body, Some((task, model)))?,
        };
        match written {
            SynopsisWritten::Saved {
                file,
                before,
                text,
                prior_provenance,
            } => Ok(PlotDraft::Written {
                file,
                before,
                text,
                prior_provenance,
            }),
            SynopsisWritten::Conflict { file, .. } => Err(ProjectError::Refused(format!(
                "{file} が外部で変わったので、書きませんでした。もう一度実行してください"
            ))),
        }
    }

    /// あらすじの案を採用する（人の操作。T4-37）：あらすじの本文を案で置き換え（無ければ作り）、出自を `ai` と
    /// 記録する。`seen` は案を見せたときの内容で、今のディスクの内容と違えば書かずに今の内容を返す。
    pub fn adopt_plot_draft(
        &mut self,
        route: Option<&str>,
        file: Option<&str>,
        seen: Option<&str>,
        body: &str,
        task: &str,
        model: &str,
    ) -> Result<SynopsisWritten, ProjectError> {
        self.write_synopsis_as(file, route, seen, body, Some((task, model)))
    }

    // ---- 動かす・消す・取り消す（プロット表示。T4-35、D092） ----
}

/// 行差分提案を採用した本文をプロジェクト全体で再解析し、新規エラー（`E*`）・未宣言変数（`W602`）・
/// 話者解決不能（`W202`）・意図しないフロー辺変化を持ち込む場合は拒否理由を返す（T6-06、D103）。
fn proposal_semantic_problem(
    project: &Project,
    base_ir: &scn_lang::Ir,
    file: &str,
    new_text: &str,
) -> Option<String> {
    let mut trial = project.clone();
    if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
        f.text = new_text.to_owned();
    }
    let trial_ir = scn_lang::analyze(&trial);
    // 既存の 1 件を別の新規エラー／警告へすり替えるケースも見逃さないよう、(code, file, message) の多重集合で比較する。
    let has_new = |pred: fn(&str) -> bool| {
        let mut base_counts: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
        for d in &base_ir.diagnostics {
            if pred(d.code) {
                *base_counts
                    .entry((d.code, d.file.as_str(), d.message.as_str()))
                    .or_insert(0) += 1;
            }
        }
        let mut trial_counts: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
        for d in &trial_ir.diagnostics {
            if pred(d.code) {
                *trial_counts
                    .entry((d.code, d.file.as_str(), d.message.as_str()))
                    .or_insert(0) += 1;
            }
        }
        trial_counts
            .iter()
            .any(|(k, &count)| count > base_counts.get(k).copied().unwrap_or(0))
    };
    if has_new(|c| c.starts_with('E')) {
        return Some("採用すると構文や参照のエラー（E）が増えるため採用しません".to_owned());
    }
    if has_new(|c| c == "W602") {
        return Some("採用すると未宣言の変数の警告（W602）が増えるため採用しません".to_owned());
    }
    if has_new(|c| c == "W202") {
        return Some("採用すると話者を解決できない台詞（W202）が増えるため採用しません".to_owned());
    }
    // 選択肢の条件（`cond_text`）や表示文（`label`）の修正は許容しつつ、飛び先・種別・文脈の変化は拒否する。
    fn edge_shape(ir: &scn_lang::Ir) -> Vec<(&str, &str, &str, &str)> {
        ir.edges
            .iter()
            .map(|e| (e.from.as_str(), e.to.as_str(), e.kind, e.via))
            .collect()
    }
    if edge_shape(&trial_ir) != edge_shape(base_ir) {
        return Some(
            "採用するとシーンの流れ（行き先や分岐の構造）が変わるため採用しません".to_owned(),
        );
    }
    None
}
