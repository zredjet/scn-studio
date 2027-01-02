//! 本文の保存・章管理・フロー図編集・一括リネーム・プロット移動／削除（T8-14 / D107）。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self};
use std::io;
use std::path::Path;

use super::io::{create_new_file_atomic, error, not_open, safe_rollback_remove};
use super::*;
use scn_lang::bible::set_field;
use scn_lang::flowedit::{
    FlowEdge, StubMeta, StubPlace, chapter_newline, insert_edge, meta_value, moved_block,
    placed_block, remove_meta_line, set_heading_title, stub_text, without_block,
};
use scn_lang::ideas::{IDEAS_DIR, new_idea_file, new_idea_text, summary_line};
use scn_lang::layout::{LayoutError, Point, remove_layout_key, rename_layout_key, update_layout};
use scn_lang::line_id::{LineIdGenerator, assign_line_ids};
use scn_lang::project::{Project, ProjectError, write_source};
use scn_lang::project_buffers::{DiskRead as Disk, read_disk};
use scn_lang::provenance::{
    append_provenance, edited_ai_lines, is_field_file, moved_field_records, now as provenance_now,
    read_provenance, reset_field_records,
};
use scn_lang::rename::{RenameTarget, plan_rename};

impl Workspace {
    /// 本文のファイルを保存する。行IDの無い行に行IDを付けてから書く（D045）。本文の読み方に関わる設定を
    /// 読めないとき（[`Project::has_reading_errors`]）は付けない。足した ` ^ID` のほかは、今の内容のまま書く。
    ///
    /// ディスクの内容が、知っている内容と違えば（まだ取り込んでいない外部の変更があれば）、上に書かずに
    /// 衝突を返す。選ぶ前の外部の内容（`pending`）が残っているときも同じ。「自分の変更を残す」の後なら書ける。
    /// `seen` は、呼び手（アプリの画面）が知っているディスクの内容（消されていれば `None`）。コアが取り込んだ
    /// 外部の変更を、呼び手がまだ受け取っていなければ（通知の途中）、それとも違うので衝突を返す。
    pub fn save(
        &mut self,
        file: &str,
        seen: Option<&str>,
        generator: &mut LineIdGenerator,
    ) -> Result<SaveOutcome, ProjectError> {
        let path = self.buffers.root().join(file);
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        if let Some(known) = self.buffers.disk_map().get(file)
            && known.as_deref() != seen
        {
            return Ok(SaveOutcome::Conflict {
                deleted: known.is_none(),
            });
        }
        if let Some(on_disk) = self.buffers.pending_map().get(file) {
            return Ok(SaveOutcome::Conflict {
                deleted: on_disk.is_none(),
            });
        }
        let on_disk = match read_disk(&path) {
            Disk::Text(text) => Some(text),
            Disk::Missing => None,
            Disk::Unreadable => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "ディスクの内容がUTF-8で読めない内容に変わっているので、保存していません",
                ));
            }
        };
        if self.buffers.disk_map().get(file) != Some(&on_disk) {
            let deleted = on_disk.is_none();
            self.buffers
                .pending_map_mut()
                .insert(file.to_owned(), on_disk);
            return Ok(SaveOutcome::Conflict { deleted });
        }
        let (text, assigned) = if self.buffers.project().has_reading_errors() {
            (current, Vec::new())
        } else {
            match assign_line_ids(self.buffers.project(), generator)
                .into_iter()
                .find(|r| r.path == file)
            {
                Some(result) => (result.text, result.assigned),
                None => (current, Vec::new()),
            }
        };
        write_source(self.buffers.root(), file, &text)?;
        self.set_buffer(file, &text);
        // アプリで直して保存した AI の行は、人が直した（`ai-edited`）と記録する（T3-4、D065）。比べるのは、
        // 人が直し始めた元の内容と、外部の内容（自分の変更を残したとき）。
        let before = self
            .buffers
            .base_map()
            .get(file)
            .cloned()
            .or_else(|| on_disk.clone());
        let (provenance, provenance_problem) = match &before {
            Some(before) => self.record_edited_ai_lines(before, on_disk.as_deref(), &text),
            None => (Vec::new(), None),
        };
        self.synced(file, &text);
        Ok(SaveOutcome::Saved(Saved {
            text,
            assigned,
            provenance,
            provenance_problem,
        }))
    }

    /// 人が直した AI の行（今の出自が `ai`。行をつないだときは残った行）を、`ai-edited` として出自の記録に
    /// 書き足す。`before` は人が直し始めた元、`external` は今のディスクの内容、`after` は書く本文。
    pub(super) fn record_edited_ai_lines(
        &self,
        before: &str,
        external: Option<&str>,
        after: &str,
    ) -> (Vec<String>, Option<String>) {
        let provenance = match read_provenance(self.buffers.root()) {
            Ok(p) => p,
            Err(e) => return (Vec::new(), Some(e.to_string())),
        };
        if provenance.records.is_empty() {
            return (Vec::new(), None);
        }
        let records = edited_ai_lines(
            before,
            external,
            after,
            &self.buffers.project().parse_options(),
            &provenance,
            &provenance_now(),
        );
        let ids: Vec<String> = records.iter().map(|r| r.line.clone()).collect();
        match append_provenance(self.buffers.root(), &records) {
            Ok(()) => (ids, None),
            Err(e) => (
                Vec::new(),
                Some(format!("{e}（記録できなかった行ID：{}）", ids.join("、"))),
            ),
        }
    }

    /// W406（全角記号誤入力）を確定的に 1 クリック修正する（LLM 不要。T6-06、D103）。
    pub fn apply_w406_quickfix(
        &mut self,
        file: &str,
        span: scn_lang::Span,
        mode: W406QuickfixMode,
        expected_text: &str,
    ) -> Result<QuickfixApplied, ProjectError> {
        let path = self.buffers.root().join(file);
        self.check_clean_chapter(file)?;
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        if current != expected_text {
            return Err(ProjectError::Refused(
                "本文が変わっているため W406 修正を適用しませんでした".to_owned(),
            ));
        }
        let ir = scn_lang::analyze(self.buffers.project());
        let has_w406 = ir
            .diagnostics
            .iter()
            .any(|d| d.file == file && d.code == "W406" && d.span == span);
        if !has_w406 {
            return Err(ProjectError::Refused(
                "指定位置に W406（全角記号誤入力）の診断が見つかりません".to_owned(),
            ));
        }
        let Some(symbol) = current.get(span.start..span.end) else {
            return Err(ProjectError::Refused(
                "W406 の対象範囲を本文から読めません".to_owned(),
            ));
        };
        let after = current.get(span.end..).unwrap_or_default();
        let next = match mode {
            W406QuickfixMode::Halfwidth => {
                let next_char = after.chars().next();
                let Some((insert, consume)) =
                    crate::draft_edit::w406_halfwidth_replacement(symbol, next_char)
                else {
                    return Err(ProjectError::Refused(
                        "半角へ変換できない記号です".to_owned(),
                    ));
                };
                format!(
                    "{}{insert}{}",
                    current.get(..span.start).unwrap_or_default(),
                    after.get(consume..).unwrap_or_default()
                )
            }
            W406QuickfixMode::Escape => format!(
                "{}\\{symbol}{after}",
                current.get(..span.start).unwrap_or_default()
            ),
        };
        self.write_chapter(file, &next)?;
        Ok(QuickfixApplied {
            file: file.to_owned(),
            text: next.clone(),
            changes: vec![FileChange {
                path: file.to_owned(),
                before: Some(current),
                after: Some(next),
            }],
        })
    }

    /// フロー図の配置を保存する（[`update_layout`]）。書いた内容を覚え、その監視の通知を無視する
    /// （自分で書いた配置を読み直して、動かしている途中のノードを戻さないため。D048）。
    pub fn update_layout(
        &mut self,
        level: &str,
        positions: &BTreeMap<String, Point>,
        replace: bool,
    ) -> Result<(), LayoutError> {
        let text = update_layout(self.buffers.root(), level, positions, replace)?;
        *self.buffers.layout_written_mut() = Some(text);
        Ok(())
    }

    /// `story/` に章（空の `.scn`）を足す。`name` に `.scn` が無ければ補う。`part1/ch01` のように `/` で区切れば、
    /// `story/` の下のフォルダに足す（無ければ作る。T2-10、D061）。足したファイルのパスを返す。
    pub fn add_chapter(&mut self, name: &str) -> Result<String, ProjectError> {
        let name = chapter_name(name).ok_or_else(|| {
            error(
                &self.buffers.root().join("story"),
                io::ErrorKind::InvalidInput,
                "章のファイル名は、`.` で始まらない名前を `/` で区切って書きます（`..` は使えません）",
            )
        })?;
        let file = format!("story/{name}");
        let path = self.buffers.root().join(&file);
        if self.file(&file).is_some() || path.exists() {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "同じ名前の章があります",
            ));
        }
        scn_lang::comments::ensure_no_symlink_parents(self.buffers.root(), &file)?;
        if let Some(dir) = path.parent() {
            self.ensure_inside_root(dir)?;
            fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
                path: dir.to_owned(),
                source,
            })?;
        }
        scn_lang::comments::ensure_no_symlink_components(self.buffers.root(), &file)?;
        if !create_new_file_atomic(&path, "")? {
            return Err(error(
                &path,
                io::ErrorKind::AlreadyExists,
                "同じ名前の章があります",
            ));
        }
        self.insert_file(&file, "");
        Ok(file)
    }

    /// 新規作成した空の章が直前の内容のままであるときだけ安全に削除する（外部書込を誤削除しない）。
    pub fn delete_chapter_if_unchanged(
        &mut self,
        file: &str,
        expected_disk: &str,
    ) -> Result<(), ProjectError> {
        let path = self.buffers.root().join(file);
        if self.file(file).is_none() {
            return Err(not_open(&path));
        }
        safe_rollback_remove(self.buffers.root(), file, expected_disk)
            .map_err(ProjectError::Refused)?;
        self.remove_file(file);
        self.buffers.removed_set_mut().remove(file);
        Ok(())
    }

    // ---- フロー図からの編集（T2-9、D060） ----

    /// スタブのシーン（見出しと、要約とルートのメタ情報）を、章の `place`（章の末尾・あるシーンの直前・直後。
    /// プロット表示の挿入位置。T4-34）に足す。保存していない変更のある章、まだ取り込んでいない外部の変更のある章には
    /// 足さない。要約はメタ情報の値として読み違えない1行だけ（`ideas::summary_line`）。ルートは1行の値
    /// （`flowedit::meta_value`）で、そうでなければ拒否する。前後の内容は1バイトも変えない。
    pub fn add_stub(
        &mut self,
        file: &str,
        id: &str,
        title: &str,
        summary: Option<&str>,
        route: Option<&str>,
        place: &StubPlace,
    ) -> Result<StoryWritten, ProjectError> {
        let meta = StubMeta {
            summary,
            route,
            ai_draft: false,
        };
        self.add_stub_with(file, id, title, &meta, place)
    }

    /// [`Self::add_stub`] の、メタ情報をまとめて渡す形（AI のカード案から足すときは `status: ai-draft` も。T4-38）。
    pub fn add_stub_with(
        &mut self,
        file: &str,
        id: &str,
        title: &str,
        meta: &StubMeta<'_>,
        place: &StubPlace,
    ) -> Result<StoryWritten, ProjectError> {
        let (at, added) = self.checked_stub(file, id, title, meta, place)?;
        let text = self.insert_scene(file, at, &added)?;
        Ok(StoryWritten {
            file: file.to_owned(),
            text,
        })
    }

    /// スタブを足すときに書き込む行（書かない。足せなければ、足すときと同じ誤り。T4-20、T4-34）。
    pub fn stub_preview(
        &self,
        file: &str,
        id: &str,
        title: &str,
        summary: Option<&str>,
        route: Option<&str>,
        place: &StubPlace,
    ) -> Result<WritePreview, ProjectError> {
        let meta = StubMeta {
            summary,
            route,
            ai_draft: false,
        };
        self.stub_preview_with(file, id, title, &meta, place)
    }

    /// [`Self::stub_preview`] の、メタ情報をまとめて渡す形（T4-38）。
    pub fn stub_preview_with(
        &self,
        file: &str,
        id: &str,
        title: &str,
        meta: &StubMeta<'_>,
        place: &StubPlace,
    ) -> Result<WritePreview, ProjectError> {
        let (at, added) = self.checked_stub(file, id, title, meta, place)?;
        let current = self.text(file).unwrap_or_default();
        Ok(write_preview(file, current, at, &added))
    }

    /// スタブを足せるかを確認し、書き込む位置（バイト位置）と書き込む内容を返す。
    pub(super) fn checked_stub(
        &self,
        file: &str,
        id: &str,
        title: &str,
        meta: &StubMeta<'_>,
        place: &StubPlace,
    ) -> Result<(usize, String), ProjectError> {
        let StubMeta {
            summary,
            route,
            ai_draft,
        } = *meta;
        let title = self.check_new_scene(file, id, title)?;
        let summary = summary.and_then(summary_line);
        let refused = |message: String| {
            error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                &message,
            )
        };
        let route = route
            .map(|r| meta_value(r).map_err(|e| refused(format!("ルート：{e}"))))
            .transpose()?;
        let current = self.text(file).unwrap_or_default();
        let ir = scn_lang::analyze(self.buffers.project());
        let at = match place {
            StubPlace::End => current.len(),
            StubPlace::Before { scene } | StubPlace::After { scene } => {
                let Some((at_file, start, end)) =
                    crate::draft_edit::scene_range(self.buffers.project(), &ir, scene)
                else {
                    return Err(refused(format!("シーン {scene} がありません")));
                };
                if at_file != file {
                    return Err(refused(format!(
                        "シーン {scene} は別の章（{at_file}）にあります"
                    )));
                }
                if matches!(place, StubPlace::Before { .. }) {
                    start
                } else {
                    end
                }
            }
        };
        // 開始シーンが変わるなら足さない（動かすのと同じ。R241）：`start_scene` が無い（か、無いシーンを指す）作品では、
        // 本文の最初のシーンが開始シーンなので、それより前に足すと変わる。
        let configured = ir
            .start_scene
            .as_ref()
            .is_some_and(|s| ir.scenes.iter().any(|x| &x.id == s));
        if !configured && let Some(first) = ir.scenes.first() {
            let index = |path: &str| {
                self.buffers
                    .project()
                    .files
                    .iter()
                    .position(|f| f.path == path)
            };
            let earlier = match (index(file), index(&first.file)) {
                (Some(a), Some(b)) => a < b || (a == b && at <= first.span.start),
                _ => false,
            };
            if earlier {
                return Err(refused(format!(
                    "ここに足すと開始シーン（project.toml に start_scene が無いので、最初のシーン {}）が変わるので、足しません。start_scene を書いてから足してください",
                    first.id
                )));
            }
        }
        let added = stub_text(
            current,
            at,
            &title,
            id,
            summary.as_deref(),
            route.as_deref(),
            ai_draft.then_some("ai-draft"),
        );
        Ok((at, added))
    }

    /// シーンのカードの題名と要約を直す（プロット表示。T4-34）。見出しの題名（最後の ` #` の手前まで）と
    /// メタ情報の `summary` の行だけを差し替え、ほかの行は1バイトも変えない。要約が空なら `summary` の行を消す
    /// （メタ情報が空になれば `---` も）。保存していない変更のある章、まだ取り込んでいない外部の変更のある章、
    /// 閉じていないメタ情報（E102）、書いた後に読み直して題名か要約が書いたとおりに読めない（行IDと読み違える
    /// など）か、章の誤り（E）が増えるときは書かない。
    pub fn edit_scene_card(
        &mut self,
        file: &str,
        id: &str,
        title: Option<&str>,
        summary: Option<&str>,
    ) -> Result<StoryWritten, ProjectError> {
        let path = self.buffers.root().join(file);
        let refused = |message: &str| error(&path, io::ErrorKind::InvalidInput, message);
        self.check_clean_chapter(file)?;
        let current = self.text(file).unwrap_or_default().to_owned();
        let ir = scn_lang::analyze(self.buffers.project());
        let Some((at_file, start, end)) =
            crate::draft_edit::scene_range(self.buffers.project(), &ir, id)
        else {
            return Err(refused(&format!("シーン {id} がありません")));
        };
        if at_file != file {
            return Err(refused(&format!(
                "シーン {id} は別の章（{at_file}）にあります"
            )));
        }
        let mut scene = current.get(start..end).unwrap_or_default().to_owned();
        let title = title
            .map(|t| {
                let t = t.trim_matches([' ', '\t']);
                if t.trim_matches('\u{3000}').is_empty() || t.contains(['\n', '\r']) {
                    Err(refused("題名が空か、改行を含んでいます"))
                } else {
                    Ok(t.to_owned())
                }
            })
            .transpose()?;
        if let Some(title) = &title {
            scene = set_heading_title(&scene, title).map_err(|e| refused(&e))?;
        }
        let summary = match summary {
            Some(s) if s.trim_matches([' ', '\t']).is_empty() => {
                scene = remove_meta_line(&scene, "summary").map_err(|e| refused(&e))?;
                Some(None)
            }
            Some(s) => {
                let value = meta_value(s).map_err(|e| refused(&format!("要約：{e}")))?;
                scene = crate::draft_edit::set_meta_line(&scene, "summary", &value)
                    .map_err(|e| refused(&e))?;
                Some(Some(value))
            }
            None => None,
        };
        let text = format!(
            "{}{scene}{}",
            current.get(..start).unwrap_or_default(),
            current.get(end..).unwrap_or_default()
        );
        // 読み直して、書いたとおりに読めることを確認する。
        let mut trial = self.buffers.project().clone();
        if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
            f.text.clone_from(&text);
        }
        let trial_ir = scn_lang::analyze(&trial);
        let read = trial_ir.scenes.iter().find(|s| s.id == id);
        let same_title = title
            .as_ref()
            .is_none_or(|t| read.is_some_and(|s| &s.title == t));
        let same_summary = summary
            .as_ref()
            .is_none_or(|v| read.is_some_and(|s| s.meta.summary.as_ref() == v.as_ref()));
        if !same_title || !same_summary {
            return Err(refused(
                "書いたとおりに読めない（行IDやメタ情報の書き方と読み違える）ので、書きません",
            ));
        }
        if let Some(reason) = more_errors(self.buffers.project(), file, &text) {
            return Err(refused(&reason));
        }
        self.write_chapter(file, &text)?;
        Ok(StoryWritten {
            file: file.to_owned(),
            text,
        })
    }

    /// 辺を足すときに書き込む行（書かない。足せなければ、足すときと同じ誤り。T4-20）。
    pub fn edge_preview(&self, edge: &FlowEdge) -> Result<WritePreview, ProjectError> {
        let insert = self.checked_edge(edge)?;
        let (start, end) = insert.inserted;
        let added = insert.text.get(start..end).unwrap_or_default();
        Ok(write_preview(&insert.file, &insert.text, start, added))
    }

    /// 辺を書き足した後の章。書き足す章に保存していない変更か、まだ取り込んでいない外部の変更があれば拒否する。
    fn checked_edge(
        &self,
        edge: &FlowEdge,
    ) -> Result<scn_lang::flowedit::FlowInsert, ProjectError> {
        let insert = insert_edge(self.buffers.project(), edge).map_err(ProjectError::Refused)?;
        let path = self.buffers.root().join(&insert.file);
        if self.is_dirty(&insert.file) || self.buffers.pending_map().contains_key(&insert.file) {
            return Err(error(
                &path,
                io::ErrorKind::InvalidInput,
                "この章には保存していない変更があります。保存してから書き足してください",
            ));
        }
        Ok(insert)
    }

    /// フロー図で引いた辺を、本文に書き足す（ジャンプか選択肢。[`scn_lang::flowedit`]）。書き足す章に保存していない
    /// 変更か、まだ取り込んでいない外部の変更があれば拒否する。
    pub fn add_edge(&mut self, edge: &FlowEdge) -> Result<StoryWritten, ProjectError> {
        let insert = self.checked_edge(edge)?;
        let path = self.buffers.root().join(&insert.file);
        match read_disk(&path) {
            Disk::Text(on_disk) if self.disk_text(&insert.file) == Some(on_disk.as_str()) => {}
            _ => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "章が外部で変わっています。取り込んでから書き足してください",
                ));
            }
        }
        write_source(self.buffers.root(), &insert.file, &insert.text)?;
        self.set_buffer(&insert.file, &insert.text);
        self.synced(&insert.file, &insert.text);
        Ok(StoryWritten {
            file: insert.file,
            text: insert.text,
        })
    }

    // ---- 名前の変更と章の名前の変更・削除（T2-8、D059） ----

    /// 名前を変える（[`scn_lang::rename`]）。置き換える本文のファイルは、保存していない変更ごと書く（変わるファイルを
    /// すべてそろえて書くため）。まだ取り込んでいない外部の変更のある章があれば、何も変えずに拒否する。
    pub fn rename(&mut self, target: &RenameTarget, new: &str) -> Result<Renamed, ProjectError> {
        let plan = plan_rename(self.buffers.project(), self.buffers.root(), target, new)
            .map_err(ProjectError::Refused)?;
        // 書く前に、すべてを確認する（途中で拒否して、一部だけ書かないため）。
        let read_only = |path: &Path| fs::metadata(path).is_ok_and(|m| m.permissions().readonly());
        for change in &plan.story {
            let path = self.buffers.root().join(&change.file);
            let same = match read_disk(&path) {
                Disk::Text(text) => self.disk_text(&change.file) == Some(text.as_str()),
                Disk::Missing | Disk::Unreadable => false,
            };
            if self.buffers.pending_map().contains_key(&change.file) || !same {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "外部で変わっています。取り込んでから名前を変えてください",
                ));
            }
            if read_only(&path) {
                return Err(error(
                    &path,
                    io::ErrorKind::PermissionDenied,
                    "読み取り専用のファイルです",
                ));
            }
        }
        let moved_to: BTreeSet<&str> = plan.moves.iter().map(|m| m.to.as_str()).collect();
        for m in &plan.moves {
            let (from, to) = (
                self.buffers.root().join(&m.from),
                self.buffers.root().join(&m.to),
            );
            if !from.exists() || to.exists() {
                return Err(error(
                    &to,
                    io::ErrorKind::AlreadyExists,
                    "ファイルの名前を変えられません",
                ));
            }
            if read_only(&from) {
                return Err(error(
                    &from,
                    io::ErrorKind::PermissionDenied,
                    "読み取り専用のファイルです",
                ));
            }
        }
        for change in &plan.settings {
            let path = self.buffers.root().join(&change.file);
            if !moved_to.contains(change.file.as_str()) && read_only(&path) {
                return Err(error(
                    &path,
                    io::ErrorKind::PermissionDenied,
                    "読み取り専用のファイルです",
                ));
            }
        }
        let mut done = Renamed {
            story: Vec::new(),
            settings: Vec::new(),
            story_edits: plan.story_edits,
            notes: plan.notes.clone(),
            problem: None,
            provenance: Vec::new(),
        };
        let result = self.write_rename(&plan, &mut done);
        if !plan.settings.is_empty() || !plan.moves.is_empty() {
            let _ = self.reload_settings();
        }
        if let Err(e) = result {
            done.problem = Some(e.to_string());
        }
        Ok(done)
    }

    /// 名前の変更を書く（本文、ファイル名、設定、フロー図の位置の順）。書いたものを `done` に入れる。
    fn write_rename(
        &mut self,
        plan: &scn_lang::rename::RenamePlan,
        done: &mut Renamed,
    ) -> Result<(), ProjectError> {
        for change in &plan.story {
            // 保存していない変更ごと書くので、名前を置き換える前の本文で、人が直した AI の行を記録する
            // （名前の置き換えそのものは数えない。本文を書けてから記録する。T3-4、D065）。
            let before = self.buffers.base_map().get(&change.file).cloned();
            let current = self.text(&change.file).map(str::to_owned);
            let external = self.buffers.disk_map().get(&change.file).cloned().flatten();
            write_source(self.buffers.root(), &change.file, &change.text)?;
            if let (Some(before), Some(current)) = (before, current)
                && before != current
            {
                let (ids, problem) =
                    self.record_edited_ai_lines(&before, external.as_deref(), &current);
                done.provenance.extend(ids);
                if let Some(problem) = problem {
                    done.notes
                        .push(format!("出自の記録を書けませんでした：{problem}"));
                }
            }
            self.set_buffer(&change.file, &change.text);
            self.synced(&change.file, &change.text);
            done.story.push(StoryWritten {
                file: change.file.clone(),
                text: change.text.clone(),
            });
        }
        for m in &plan.moves {
            let (from, to) = (
                self.buffers.root().join(&m.from),
                self.buffers.root().join(&m.to),
            );
            fs::rename(&from, &to).map_err(|source| ProjectError::Write { path: to, source })?;
            self.buffers.moved_away_mut().insert(m.from.clone());
            // 項目の出自を新しいパスへコピーする（移り先に残っていた古い記録は打ち消す。T4-3）。
            if is_field_file(&m.from) {
                let moved = read_provenance(self.buffers.root()).and_then(|provenance| {
                    let mut records = reset_field_records(&provenance, &m.to, &provenance_now());
                    records.extend(moved_field_records(&provenance, &m.from, &m.to));
                    append_provenance(self.buffers.root(), &records)
                });
                if let Err(e) = moved {
                    done.notes
                        .push(format!("出自の記録を書けませんでした：{e}"));
                }
            }
        }
        for change in &plan.settings {
            write_source(self.buffers.root(), &change.file, &change.text)?;
            self.buffers
                .settings_written_mut()
                .insert(change.file.clone(), change.text.clone());
            done.settings.push(change.file.clone());
        }
        if let Some(layout) = &plan.layout
            && let Ok(Some(text)) =
                rename_layout_key(self.buffers.root(), &layout.level, &layout.from, &layout.to)
        {
            *self.buffers.layout_written_mut() = Some(text);
        }
        Ok(())
    }

    /// 章のファイル名を変える（`story/` の中で）。保存していない変更はそのまま持ち越す。`layout.json` の章の
    /// 位置も移す。変えた後のパスを返す。
    pub fn rename_chapter(&mut self, file: &str, name: &str) -> Result<String, ProjectError> {
        let path = self.buffers.root().join(file);
        if self.file(file).is_none() {
            return Err(not_open(&path));
        }
        if self.buffers.pending_map().contains_key(file) {
            return Err(error(
                &path,
                io::ErrorKind::InvalidData,
                "外部で変わっています。取り込んでから名前を変えてください",
            ));
        }
        // 同じフォルダの中で名前を変える。
        let name = chapter_name(name)
            .filter(|n| !n.contains('/'))
            .ok_or_else(|| {
                error(
                    &path,
                    io::ErrorKind::InvalidInput,
                    "章のファイル名は、フォルダを含まない名前で書きます",
                )
            })?;
        let dir = file.rsplit_once('/').map_or("story", |(dir, _)| dir);
        let to = format!("{dir}/{name}");
        if to == file {
            return Ok(to);
        }
        let to_path = self.buffers.root().join(&to);
        if self.file(&to).is_some() || to_path.exists() {
            return Err(error(
                &to_path,
                io::ErrorKind::AlreadyExists,
                "同じ名前の章があります",
            ));
        }
        fs::rename(&path, &to_path).map_err(|source| ProjectError::Write {
            path: to_path.clone(),
            source,
        })?;
        if let Some(source) = self
            .buffers
            .project_mut()
            .files
            .iter_mut()
            .find(|f| f.path == file)
        {
            to.clone_into(&mut source.path);
        }
        self.buffers
            .project_mut()
            .files
            .sort_by(|a, b| a.path.cmp(&b.path));
        if let Some(disk) = self.buffers.disk_map_mut().remove(file) {
            self.buffers.disk_map_mut().insert(to.clone(), disk);
        }
        if let Some(base) = self.buffers.base_map_mut().remove(file) {
            self.buffers.base_map_mut().insert(to.clone(), base);
        }
        if let Ok(Some(text)) = rename_layout_key(self.buffers.root(), "chapter", file, &to) {
            *self.buffers.layout_written_mut() = Some(text);
        }
        Ok(to)
    }

    /// 章を消す（ファイルを消し、閉じる）。開いている章だけ。
    pub fn delete_chapter(&mut self, file: &str) -> Result<(), ProjectError> {
        let path = self.buffers.root().join(file);
        if self.file(file).is_none() {
            return Err(not_open(&path));
        }
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(source) => return Err(ProjectError::Write { path, source }),
        }
        self.remove_file(file);
        self.buffers.removed_set_mut().remove(file);
        Ok(())
    }

    // ---- 外部の変更とのマージ（T2-7、D058） ----

    /// 1つだけあるシーンの範囲（章、見出しの始まり、次の見出しの手前）。無い・IDが重なっているなら拒否する。
    fn single_scene(
        &self,
        ir: &scn_lang::ir::Ir,
        id: &str,
    ) -> Result<(String, usize, usize), ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        match ir.scenes.iter().filter(|s| s.id == id).count() {
            0 => return Err(refused(format!("シーン {id} がありません"))),
            1 => {}
            _ => {
                return Err(refused(format!(
                    "シーンID {id} が重なっています（E108）。本文で直してから動かしてください"
                )));
            }
        }
        crate::draft_edit::scene_range(self.buffers.project(), ir, id)
            .ok_or_else(|| refused(format!("シーン {id} がありません")))
    }

    /// シーン `id` のブロックを、章 `file` の `place` へ動かす内容（書かない）。`route` が `Some` ならルートの行も直す
    /// （`Some(None)` は消す）。前後の行は1バイトも変えず、ブロックの後ろの空行と改行だけを行き先にそろえる。動かした
    /// 後に読み直して、辺が変わらないこと、章の誤りが増えないことを確認する。
    fn planned_move(
        &self,
        id: &str,
        file: &str,
        place: &StubPlace,
        route: Option<Option<&str>>,
    ) -> Result<PlannedMove, ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        let ir = scn_lang::analyze(self.buffers.project());
        let (source, start, end) = self.single_scene(&ir, id)?;
        self.check_clean_chapter(&source)?;
        self.check_clean_chapter(file)?;
        let at = match place {
            StubPlace::End => self.text(file).unwrap_or_default().len(),
            StubPlace::Before { scene } | StubPlace::After { scene } => {
                if scene == id {
                    return Err(refused("動かすシーンの前後には置けません".to_owned()));
                }
                let Some((at_file, s, e)) =
                    crate::draft_edit::scene_range(self.buffers.project(), &ir, scene)
                else {
                    return Err(refused(format!("シーン {scene} がありません")));
                };
                if at_file != file {
                    return Err(refused(format!(
                        "シーン {scene} は別の章（{at_file}）にあります"
                    )));
                }
                if matches!(place, StubPlace::Before { .. }) {
                    s
                } else {
                    e
                }
            }
        };
        if source == file && (at == start || at == end) {
            return Err(refused("同じ位置です".to_owned()));
        }
        let source_text = self.text(&source).unwrap_or_default().to_owned();
        let block = source_text.get(start..end).unwrap_or_default();
        let removed_text = without_block(&source_text, start, end);
        let (target_text, at) = if source == file {
            let at = if at >= end { at - (end - start) } else { at };
            (removed_text.clone(), at.min(removed_text.len()))
        } else {
            (self.text(file).unwrap_or_default().to_owned(), at)
        };
        let mut moved = moved_block(block, chapter_newline(&target_text));
        let current_route = ir
            .scenes
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.meta.route.clone());
        let mut route_change = None;
        if let Some(to) = route {
            let to = to
                .map(|r| meta_value(r).map_err(|e| refused(format!("ルート：{e}"))))
                .transpose()?;
            if to != current_route {
                moved = match &to {
                    Some(r) => crate::draft_edit::set_meta_line(&moved, "route", r),
                    None => remove_meta_line(&moved, "route"),
                }
                .map_err(refused)?;
                route_change = Some(RouteChange {
                    from: current_route.clone(),
                    to: to.clone(),
                });
            }
        }
        let added = placed_block(&target_text, at, &moved);
        let new_target = format!(
            "{}{added}{}",
            target_text.get(..at).unwrap_or_default(),
            target_text.get(at..).unwrap_or_default()
        );
        let removed_preview = write_preview(&source, &source_text, start, block);
        let inserted_preview = write_preview(file, &target_text, at, &added);
        let mut texts = vec![(file.to_owned(), new_target)];
        if source != file {
            texts.push((source.clone(), removed_text));
        }
        // 読み直して確認する：辺が変わらない、シーンが行き先に1つ、ルート、章の誤りが増えない。
        let mut trial = self.buffers.project().clone();
        for (path, text) in &texts {
            if let Some(f) = trial.files.iter_mut().find(|f| &f.path == path) {
                f.text.clone_from(text);
            }
        }
        let trial_ir = scn_lang::analyze(&trial);
        let edge_list = |ir: &scn_lang::ir::Ir| {
            let mut list: Vec<_> = ir
                .edges
                .iter()
                .map(|e| {
                    (
                        e.from.clone(),
                        e.to.clone(),
                        e.kind,
                        e.via,
                        e.label.clone(),
                        e.cond_text.clone(),
                    )
                })
                .collect();
            list.sort();
            list
        };
        if effective_start(&trial_ir) != effective_start(&ir) {
            return Err(refused(
                "動かすと開始シーン（project.toml に start_scene が無いので、最初のシーン）が変わるので、動かしません。start_scene を書いてから動かしてください"
                    .to_owned(),
            ));
        }
        let moved_scene: Vec<_> = trial_ir.scenes.iter().filter(|s| s.id == id).collect();
        let route_ok = route_change
            .as_ref()
            .is_none_or(|c| moved_scene.first().is_some_and(|s| s.meta.route == c.to));
        if edge_list(&trial_ir) != edge_list(&ir)
            || moved_scene.len() != 1
            || moved_scene.first().is_none_or(|s| s.file != file)
            || !route_ok
        {
            return Err(refused(
                "動かすと本文の読み方が変わるので、動かしません（本文で直してください）".to_owned(),
            ));
        }
        // 誤り（E）が増えないこと（動かす章をどちらも差し替えた後の、それらの章の合計で数える。ブロックの誤りはブロックと
        // 一緒に移るだけなので、章ごとには比べない）。
        let errors = |ir: &scn_lang::ir::Ir| {
            ir.diagnostics
                .iter()
                .filter(|d| texts.iter().any(|(p, _)| *p == d.file) && d.code.starts_with('E'))
                .count()
        };
        if errors(&trial_ir) > errors(&ir) {
            return Err(refused(
                "動かすと章の誤り（E）が増えるので、動かしません".to_owned(),
            ));
        }
        Ok(PlannedMove {
            texts,
            preview: MovePreview {
                removed: removed_preview,
                inserted: inserted_preview,
                route: route_change,
            },
        })
    }

    /// シーンを動かすときに見せるもの（書かない。動かせなければ、動かすときと同じ誤り。T4-35）。
    pub fn move_scene_preview(
        &self,
        id: &str,
        file: &str,
        place: &StubPlace,
        route: Option<Option<&str>>,
    ) -> Result<MovePreview, ProjectError> {
        Ok(self.planned_move(id, file, place, route)?.preview)
    }

    /// シーンのブロック（見出しから次の見出しの手前まで）を、章 `file` の `place` へ動かす（プロット表示。T4-35）。章を
    /// またいでもよく、`route` が `Some` ならルートの行も直す。暗黙に次へ進まない（D017）ので、辺は変わらない。
    /// 別のルートへ動かしたら、フロー図の位置を除く（自動の配置に任せる。R235）。
    pub fn move_scene(
        &mut self,
        id: &str,
        file: &str,
        place: &StubPlace,
        route: Option<Option<&str>>,
    ) -> Result<PlotEdited, ProjectError> {
        let plan = self.planned_move(id, file, place, route)?;
        let rerouted = plan.preview.route.is_some();
        let changes = self.write_chapters(&plan.texts)?;
        let layout_removed = if rerouted {
            self.remove_layout_position("scene", id)
        } else {
            None
        };
        Ok(PlotEdited {
            written: plan
                .texts
                .into_iter()
                .map(|(file, text)| StoryWritten { file, text })
                .collect(),
            changes,
            layout_removed,
            memo: None,
        })
    }

    /// 章をまとめて書く：先にすべての章のディスクの内容が知っている内容と同じかを確認してから書く。前と後を返す。
    fn write_chapters(
        &mut self,
        texts: &[(String, String)],
    ) -> Result<Vec<FileChange>, ProjectError> {
        self.check_chapters_on_disk(texts.iter().map(|(f, _)| f.as_str()))?;
        let mut changes = Vec::new();
        for (file, text) in texts {
            let before = self.text(file).map(str::to_owned);
            self.write_chapter(file, text)?;
            changes.push(FileChange {
                path: file.clone(),
                before,
                after: Some(text.clone()),
            });
        }
        Ok(changes)
    }

    /// 章が開いていて、保存していない変更も、まだ取り込んでいない外部の変更も無く、ディスクの内容が知っている
    /// 内容と同じこと。
    fn check_chapters_on_disk<'a>(
        &self,
        files: impl Iterator<Item = &'a str>,
    ) -> Result<(), ProjectError> {
        for file in files {
            self.check_clean_chapter(file)?;
            let path = self.buffers.root().join(file);
            match read_disk(&path) {
                Disk::Text(on_disk) if self.disk_text(file) == Some(on_disk.as_str()) => {}
                _ => {
                    return Err(error(
                        &path,
                        io::ErrorKind::InvalidData,
                        "章が外部で変わっています。取り込んでから書き換えてください",
                    ));
                }
            }
        }
        Ok(())
    }

    /// フロー図の位置を除く（読めない・無ければ何もしない）。除いた位置。
    fn remove_layout_position(&mut self, level: &str, key: &str) -> Option<Point> {
        match remove_layout_key(self.buffers.root(), level, key) {
            Ok(Some((point, text))) => {
                *self.buffers.layout_written_mut() = Some(text);
                Some(point)
            }
            _ => None,
        }
    }

    /// スタブを消す内容：消した後の章、抜き出す行、入ってくるジャンプ、残すメモ（ファイルと内容）。
    fn planned_delete(&self, id: &str, keep_memo: bool) -> Result<PlannedDelete, ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        let ir = scn_lang::analyze(self.buffers.project());
        let (file, start, end) = self.single_scene(&ir, id)?;
        let scene = ir.scenes.iter().find(|s| s.id == id);
        if !scene.is_some_and(|s| s.is_stub) {
            return Err(refused(
                "本文のあるシーンはプロット表示から消せません。本文の画面で消してください"
                    .to_owned(),
            ));
        }
        self.check_clean_chapter(&file)?;
        let text = self.text(&file).unwrap_or_default().to_owned();
        let block = text.get(start..end).unwrap_or_default();
        let new_text = without_block(&text, start, end);
        let incoming = ir
            .edges
            .iter()
            .filter(|e| e.to == id && e.from != id)
            .filter_map(|e| {
                let from = ir.scenes.iter().find(|s| s.id == e.from)?;
                let source = self
                    .buffers
                    .project()
                    .files
                    .iter()
                    .find(|f| f.path == from.file)?;
                let line = source
                    .text
                    .get(..e.span.start)
                    .map_or(1, |h| h.bytes().filter(|&b| b == b'\n').count() + 1);
                Some(Incoming {
                    from: e.from.clone(),
                    file: from.file.clone(),
                    line,
                })
            })
            .collect();
        let memo = if keep_memo {
            let title = scene.map(|s| s.title.clone()).unwrap_or_default();
            let summary = scene.and_then(|s| s.meta.summary.clone());
            let mut body = if title.trim().is_empty() {
                id.to_owned()
            } else {
                title
            };
            if let Some(summary) = summary {
                body.push_str(&format!("\n\n{summary}"));
            }
            body.push_str(&format!(
                "\n\nプロット表示から消したスタブ（{file} の {id}）の元の行：\n\n```\n{}```\n",
                moved_block(block, "\n")
            ));
            let dir = self.buffers.root().join(IDEAS_DIR);
            let memo_text = new_idea_text(&body, &[])
                .and_then(|t| {
                    set_field(&t, "status", &serde_json::Value::String("保留".to_owned()))
                })
                .map_err(|e| error(&dir, io::ErrorKind::InvalidInput, &e.to_string()))?;
            Some((new_idea_file(self.buffers.root()), memo_text))
        } else {
            None
        };
        let preview = DeletePreview {
            removed: write_preview(&file, &text, start, block),
            incoming,
            memo: memo.as_ref().map(|(f, _)| f.clone()),
            start: effective_start(&ir).as_deref() == Some(id),
        };
        Ok(PlannedDelete {
            file,
            text: new_text,
            preview,
            memo,
        })
    }

    /// スタブを消すときに見せるもの（書かない。消せなければ、消すときと同じ誤り。T4-35）。
    pub fn delete_stub_preview(
        &self,
        id: &str,
        keep_memo: bool,
    ) -> Result<DeletePreview, ProjectError> {
        Ok(self.planned_delete(id, keep_memo)?.preview)
    }

    /// スタブを消す（プロット表示。T4-35）。本文のあるシーンは消さない。`keep_memo` なら、題名と要約と元の行を
    /// アイデアメモ（保留）に残す。入ってくるジャンプは消さない（行き先の無いジャンプ E501 になる）。フロー図の
    /// 位置を除く。
    pub fn delete_stub(&mut self, id: &str, keep_memo: bool) -> Result<PlotEdited, ProjectError> {
        let PlannedDelete {
            file,
            text: new_text,
            memo,
            ..
        } = self.planned_delete(id, keep_memo)?;
        // 章を書けることを先に確認する（メモだけが残らないように）。
        self.check_chapters_on_disk(std::iter::once(file.as_str()))?;
        let mut changes = Vec::new();
        if let Some((memo_file, memo_text)) = &memo {
            let dir = self.buffers.root().join(IDEAS_DIR);
            fs::create_dir_all(&dir).map_err(|source| ProjectError::Write {
                path: dir.clone(),
                source,
            })?;
            self.write_settings_file(memo_file, memo_text)?;
            self.reset_stale_fields(memo_file);
            changes.push(FileChange {
                path: memo_file.clone(),
                before: None,
                after: Some(memo_text.clone()),
            });
        }
        match self.write_chapters(&[(file.clone(), new_text.clone())]) {
            Ok(written) => changes.extend(written),
            Err(e) => {
                // 章を書けなかったら、作ったメモも消す。
                if let Some((memo_file, _)) = &memo {
                    let _ = fs::remove_file(self.buffers.root().join(memo_file));
                    self.buffers.settings_written_mut().remove(memo_file);
                }
                return Err(e);
            }
        }
        let layout_removed = self.remove_layout_position("scene", id);
        Ok(PlotEdited {
            written: vec![StoryWritten {
                file,
                text: new_text,
            }],
            changes,
            layout_removed,
            memo: memo.map(|(f, _)| f),
        })
    }

    /// 章が開いている本文のファイルで、保存していない変更も、まだ取り込んでいない外部の変更も無いこと。
    pub(super) fn check_clean_chapter(&self, file: &str) -> Result<(), ProjectError> {
        let path = self.buffers.root().join(file);
        if self.file(file).is_none() {
            return Err(not_open(&path));
        }
        if self.is_dirty(file) || self.buffers.pending_map().contains_key(file) {
            return Err(error(
                &path,
                io::ErrorKind::InvalidInput,
                "この章には保存していない変更があります。保存してから書き足してください",
            ));
        }
        Ok(())
    }

    /// 章の `at`（バイト位置）に `added` を入れて書く（前後の内容は1バイトも変えない）。書いた内容を返す。
    pub(super) fn insert_scene(
        &mut self,
        file: &str,
        at: usize,
        added: &str,
    ) -> Result<String, ProjectError> {
        let Some(current) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&self.buffers.root().join(file)));
        };
        let (Some(head), Some(tail)) = (current.get(..at), current.get(at..)) else {
            return Err(error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                "書き込む位置が章の中にありません",
            ));
        };
        let text = format!("{head}{added}{tail}");
        self.write_chapter(file, &text)?;
        Ok(text)
    }

    /// 章をまるごと `text` にして書く。ディスクの内容が知っている内容と違えば（まだ取り込んでいない外部の変更）、
    /// 書かない。
    pub(super) fn write_chapter(&mut self, file: &str, text: &str) -> Result<(), ProjectError> {
        let path = self.buffers.root().join(file);
        match read_disk(&path) {
            Disk::Text(on_disk) if self.disk_text(file) == Some(on_disk.as_str()) => {}
            _ => {
                return Err(error(
                    &path,
                    io::ErrorKind::InvalidData,
                    "章が外部で変わっています。取り込んでから書き足してください",
                ));
            }
        }
        write_source(self.buffers.root(), file, text)?;
        self.set_buffer(file, text);
        self.synced(file, text);
        Ok(())
    }
}

/// 章の末尾にシーンを足すときの区切り（前の行と空行で分ける。もう空行で終わっていれば足さない）。
pub(super) fn scene_separator(text: &str, nl: &str) -> String {
    let mut out = String::new();
    if !text.is_empty() && !text.ends_with('\n') {
        out.push_str(nl);
    }
    let blank_end =
        text.trim_end_matches(['\r', '\n']).is_empty() || text.ends_with(&format!("{nl}{nl}"));
    if !blank_end {
        out.push_str(nl);
    }
    out
}

/// 開始シーン：`start_scene` がシーンの一覧にあればそれ、無ければ最初のシーン（仕様書16節の到達性と同じ）。
pub(super) fn effective_start(ir: &scn_lang::ir::Ir) -> Option<String> {
    ir.start_scene
        .clone()
        .filter(|s| ir.scenes.iter().any(|x| &x.id == s))
        .or_else(|| ir.scenes.first().map(|s| s.id.clone()))
}

/// 章の本文を `text` にすると、その章の誤り（E）が増えるなら、その理由。
pub(super) fn more_errors(project: &Project, file: &str, text: &str) -> Option<String> {
    let errors = |p: &Project| {
        scn_lang::analyze(p)
            .diagnostics
            .into_iter()
            .filter(|d| d.file == file && d.code.starts_with('E'))
            .count()
    };
    let before = errors(project);
    let mut trial = project.clone();
    if let Some(f) = trial.files.iter_mut().find(|f| f.path == file) {
        f.text = text.to_owned();
    }
    (errors(&trial) > before).then(|| "書き足すと章の誤り（E）が増えるので、書きません".to_owned())
}
