//! ワークスペースの低レベルファイル I/O・ロールバック・3-way マージ・一括復元（T8-14 / D107）。

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::*;
use crate::merge::{Choice, Merge, merge_scn};
use scn_lang::concept::CONCEPT_FILE;
use scn_lang::ideas::is_idea_path;
use scn_lang::project::{ProjectError, ensure_inside_root as check_inside_root, write_source};
use scn_lang::project_buffers::{DiskRead as Disk, read_disk};
use scn_lang::provenance::{
    AI, AI_EDITED, HUMAN, PROVENANCE_FILE, Record, append_provenance, edited_ai_fields,
    is_field_file, now as provenance_now, read_provenance,
};
use scn_lang::synopsis::is_plot_path;

pub(super) fn error(path: &Path, kind: io::ErrorKind, message: &str) -> ProjectError {
    ProjectError::Write {
        path: path.to_owned(),
        source: io::Error::new(kind, message.to_owned()),
    }
}

pub(super) fn not_open(path: &Path) -> ProjectError {
    error(path, io::ErrorKind::NotFound, "開いていないファイルです")
}

impl Workspace {
    /// 設定DBのエントリのパス（`bible/entries/<型>/<名前>.md`）を確認する。ほかのパスは読み書きしない
    /// （フロントに任意のパスを読ませない。`.claude/rules/rust.md`）。
    /// フォームとソースで書き換える文書（設定DBのエントリ、企画書、アイデアメモ）のパス。
    pub(super) fn entry_path(&self, file: &str) -> Result<PathBuf, ProjectError> {
        let parts: Vec<&str> = file.split('/').collect();
        let safe = |part: &str| !part.is_empty() && !part.starts_with('.') && !part.contains('\\');
        match parts.as_slice() {
            ["bible", "entries", type_id, name]
                if safe(type_id) && safe(name) && name.ends_with(".md") =>
            {
                Ok(self.buffers.root().join(file))
            }
            [CONCEPT_FILE] => Ok(self.buffers.root().join(file)),
            _ if is_idea_path(file) => Ok(self.buffers.root().join(file)),
            _ => Err(error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                "設定DBのエントリ、企画書、アイデアメモのパスではありません",
            )),
        }
    }

    /// ディスクの内容を読む。無ければ（外部で消された）エラー。
    pub(super) fn read_settings_file(&self, path: &Path) -> Result<String, ProjectError> {
        match read_disk(path) {
            Disk::Text(text) => Ok(text),
            Disk::Missing => Err(error(
                path,
                io::ErrorKind::NotFound,
                "ファイルがありません（外部で消されたかもしれません）",
            )),
            Disk::Unreadable => Err(error(path, io::ErrorKind::InvalidData, "UTF-8で読めません")),
        }
    }

    /// 設定ファイルを書き、覚えて（監視の通知を無視するため）、設定を読み直す。アイデアメモは設定ではない
    /// ので、読み直さない。
    pub(super) fn write_settings_file(
        &mut self,
        file: &str,
        text: &str,
    ) -> Result<(), ProjectError> {
        self.ensure_inside_root(&self.buffers.root().join(file))?;
        write_source(self.buffers.root(), file, text)?;
        self.buffers
            .settings_written_mut()
            .insert(file.to_owned(), text.to_owned());
        if is_idea_path(file) || is_plot_path(file) {
            return Ok(());
        }
        self.reload_settings()
    }

    /// 書き込み先パスがシンボリックリンク経由で作品フォルダの外に出ていないか確認する（fail-closed。T4-39・T4-40）。
    pub(super) fn ensure_inside_root(&self, path: &Path) -> Result<(), ProjectError> {
        check_inside_root(self.buffers.root(), path)
    }

    /// 人が企画書かエントリを書いた後に、直した AI の項目を記録する（T4-3）。書けなかったら、わけを
    /// [`Self::take_field_provenance_problem`] で受け取れるようにする（書いた内容は残す）。
    pub(super) fn record_edited_ai_fields(&mut self, file: &str, before: &str, after: &str) {
        if !is_field_file(file) {
            return;
        }
        let result = read_provenance(self.buffers.root()).and_then(|provenance| {
            let records = edited_ai_fields(file, before, after, &provenance, &provenance_now());
            append_provenance(self.buffers.root(), &records)
        });
        self.field_provenance_problem = result.err().map(|e| e.to_string());
    }

    /// マージの元・自分・外部。自分は今の本文。外部は、選ぶ前の外部の内容があればそれ、無ければディスクの内容。元は、
    /// アプリが渡したもの（通知の途中の競合で、アプリが読み込み直す前の内容を覚えているとき）か、選ぶ前の外の
    /// 内容があればディスクの内容（読み込んだときの内容）。外部で消されたファイルはマージしない。
    fn merge_inputs(
        &self,
        file: &str,
        base: Option<&str>,
    ) -> Result<(String, String, String), ProjectError> {
        let path = self.buffers.root().join(file);
        let invalid = |message: &str| error(&path, io::ErrorKind::InvalidInput, message);
        let Some(mine) = self.text(file).map(str::to_owned) else {
            return Err(not_open(&path));
        };
        let (theirs, known) = match self.buffers.pending_map().get(file) {
            Some(None) => return Err(invalid("外部で消されたファイルは、マージできません")),
            Some(Some(theirs)) => (theirs.clone(), self.disk_text(file).map(str::to_owned)),
            None => match self.disk_text(file) {
                Some(theirs) => (theirs.to_owned(), None),
                None => return Err(invalid("外部で消されたファイルは、マージできません")),
            },
        };
        let Some(base) = base.map(str::to_owned).or(known) else {
            return Err(invalid(
                "マージの元が分からないので、マージできません。読み込み直すか、自分の変更を残してください",
            ));
        };
        Ok((base, mine, theirs))
    }

    /// 外部の変更とのマージの結果（3方向。行IDのある行は行IDで対応させる）。画面は競合を並べて選ばせる。
    /// `base` は、アプリが覚えている元（通知の途中の競合のとき）。
    pub fn merge_view(&self, file: &str, base: Option<&str>) -> Result<Merge, ProjectError> {
        let (base, mine, theirs) = self.merge_inputs(file, base)?;
        Ok(merge_scn(&base, &mine, &theirs))
    }

    /// マージを適用する：競合ごとに選んだ結果を、保存していない変更として開く（ディスクの内容は外部の内容。
    /// 「自分の変更を残す」と同じ扱い）。`token` は画面に見せたマージの [`Merge::token`] で、今の入力から作った
    /// マージと違えば（見せた後に本文か外部の内容が変わった）、何も変えずに拒否する。
    pub fn apply_merge(
        &mut self,
        file: &str,
        base: Option<&str>,
        choices: &[Choice],
        token: &str,
    ) -> Result<MergeApplied, ProjectError> {
        // アプリが覚えていた元（通知の途中の競合）は、人が直し始めた元でもある（出自の記録。T3-4）。
        let given = base.map(str::to_owned);
        let (base, mine, theirs) = self.merge_inputs(file, base)?;
        let merge = merge_scn(&base, &mine, &theirs);
        let refuse = |message: &str| {
            Err(error(
                &self.buffers.root().join(file),
                io::ErrorKind::InvalidInput,
                message,
            ))
        };
        if merge.token != token {
            return refuse(
                "マージを開いた後に、本文か外部の内容が変わりました。もう一度マージしてください",
            );
        }
        let Some(text) = merge.resolve(choices) else {
            return refuse("選んだ数が、競合の数と合いません。もう一度マージしてください");
        };
        if let Some(given) = &given {
            self.remember_base(file, given);
        }
        let disk = self.keep_mine(file, &text)?;
        Ok(MergeApplied { text, disk })
    }

    // ---- 企画とアイデアメモ（T2-6、D057） ----

    /// プロット表示の操作を取り消す（T4-35）：`changes` のファイルがすべて書いた後のまま（`after`）なら、
    /// 前の内容（`before`。`None` なら消す）に戻す。本文の章（保存していない変更も、取り込んでいない外部の変更も無いこと）・
    /// アイデアメモ・あらすじだけ。設定DBエントリ／企画書は出自復元を伴う [`Self::restore_entry_files`] を使う。
    /// 1つでも変わっていれば、どれも戻さない。戻した章を返す。
    pub fn restore_files(
        &mut self,
        changes: &[FileChange],
    ) -> Result<Vec<StoryWritten>, ProjectError> {
        self.restore_files_with_provenance(changes, &[], &[])
    }

    /// [`Self::restore_files`] に加えて、AI 採用時の行出自・あらすじ出自も変更前の状態へ追記式で巻き戻す（T5-05）。
    pub fn restore_files_with_provenance(
        &mut self,
        changes: &[FileChange],
        prior_lines: &[PriorLineProvenance],
        prior_fields: &[PriorFieldProvenance],
    ) -> Result<Vec<StoryWritten>, ProjectError> {
        let refused = |message: String| ProjectError::Refused(message);
        let mut story_paths = BTreeSet::new();
        let mut restored_line_ids = BTreeSet::new();
        let mut plot_paths = BTreeSet::new();
        for change in changes {
            let path = &change.path;
            if self.file(path).is_some() {
                self.check_clean_chapter(path)?;
                let Some(after) = &change.after else {
                    return Err(refused(format!(
                        "{path} は章なので、作ったり消したりして戻せません"
                    )));
                };
                let on_disk = match read_disk(&self.buffers.root().join(path)) {
                    Disk::Text(t) => Some(t),
                    _ => None,
                };
                if self.text(path) != Some(after.as_str())
                    || on_disk.as_deref() != Some(after.as_str())
                {
                    return Err(refused(format!(
                        "{path} が書いた後に変わっているので、戻せません"
                    )));
                }
                if let Some(before) = &change.before {
                    restored_line_ids.extend(crate::draft_edit::line_ids_in(before));
                }
                restored_line_ids.extend(crate::draft_edit::line_ids_in(after));
                story_paths.insert(path.as_str());
            } else if is_idea_path(path) || is_plot_path(path) {
                self.ensure_inside_root(&self.buffers.root().join(path))?;
                let on_disk = match read_disk(&self.buffers.root().join(path)) {
                    Disk::Text(t) => Some(t),
                    Disk::Missing => None,
                    Disk::Unreadable => {
                        return Err(refused(format!("{path} を読めないので、戻せません")));
                    }
                };
                if on_disk != change.after {
                    return Err(refused(format!(
                        "{path} が書いた後に変わっているので、戻せません"
                    )));
                }
                if is_plot_path(path) {
                    plot_paths.insert(path.as_str());
                }
            } else {
                return Err(refused(format!(
                    "{path} は本文の章でもアイデアメモでもあらすじでもないので、戻しません"
                )));
            }
        }
        // 出自復元レコードを検証・構築する（ファイル書き換え前に不正を除外する）。
        let mut prov_records: Vec<Record> = Vec::new();
        if !prior_lines.is_empty() || !prior_fields.is_empty() {
            let prov_path = self.buffers.root().join(PROVENANCE_FILE);
            self.ensure_inside_root(&prov_path)?;
            if fs::metadata(&prov_path).is_ok_and(|m| m.permissions().readonly()) {
                return Err(error(
                    &prov_path,
                    io::ErrorKind::PermissionDenied,
                    "出自の記録（ai/provenance.jsonl）が読み取り専用のため戻せません",
                ));
            }
            let at = provenance_now();
            let mut covered_lines = BTreeSet::new();
            for prior in prior_lines {
                if prior.line.is_empty() || prior.line.chars().any(char::is_control) {
                    return Err(refused("出自の行IDが不正です".to_owned()));
                }
                if story_paths.is_empty() {
                    return Err(refused(
                        "取り消し対象の本文章が無いため行の出自を復元できません".to_owned(),
                    ));
                }
                if !restored_line_ids.contains(&prior.line) {
                    return Err(refused(format!(
                        "取り消し対象の本文に含まれない行ID ^{} の出自は復元できません",
                        prior.line
                    )));
                }
                if let Some(origin) = prior.origin.as_deref()
                    && !matches!(origin, HUMAN | AI | AI_EDITED)
                {
                    return Err(refused(format!("知らない出自「{origin}」は復元できません")));
                }
                if !covered_lines.insert(prior.line.as_str()) {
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
                prov_records.push(Record {
                    line: prior.line.clone(),
                    origin,
                    task,
                    model,
                    at: at.clone(),
                    ..Record::default()
                });
            }
            let mut covered_fields = BTreeSet::new();
            for prior in prior_fields {
                if !plot_paths.contains(prior.file.as_str()) {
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
                if !covered_fields.insert((prior.file.as_str(), prior.key.as_str())) {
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
                prov_records.push(Record {
                    file: Some(prior.file.clone()),
                    key: Some(prior.key.clone()),
                    origin,
                    task,
                    model,
                    at: at.clone(),
                    ..Record::default()
                });
            }
        }
        let mut written = Vec::new();
        let mut committed: Vec<&FileChange> = Vec::new();
        let rollback = |ws: &mut Self, done: &[&FileChange]| -> Vec<String> {
            let mut failed = Vec::new();
            for change in done.iter().rev() {
                let p = &change.path;
                if ws.file(p).is_some() {
                    if let Some(after) = &change.after {
                        if let Err(e) = write_source(ws.root(), p, after) {
                            failed.push(format!("{p}: {e}"));
                        } else {
                            ws.set_buffer(p, after);
                            ws.synced(p, after);
                        }
                    }
                } else if p.starts_with("story/") && p.ends_with(".scn") {
                    if let Some(after) = &change.after {
                        if let Err(e) = write_source(ws.root(), p, after) {
                            failed.push(format!("{p}: {e}"));
                        } else {
                            ws.insert_file(p, after);
                        }
                    }
                } else {
                    match &change.after {
                        Some(after) => {
                            if let Err(e) = write_source(ws.root(), p, after) {
                                failed.push(format!("{p}: {e}"));
                            } else {
                                ws.buffers
                                    .settings_written_mut()
                                    .insert(p.clone(), after.clone());
                            }
                        }
                        None => {
                            let full = ws.root().join(p);
                            if let Err(e) = ws.ensure_inside_root(&full).and_then(|()| {
                                fs::remove_file(&full).map_err(|source| ProjectError::Write {
                                    path: full.clone(),
                                    source,
                                })
                            }) {
                                failed.push(format!("{p}: {e}"));
                            } else {
                                ws.buffers.settings_written_mut().remove(p);
                            }
                        }
                    }
                }
            }
            failed
        };
        // 書いたときと逆の順に戻す（動かしは「先に足し、後で抜く」ので、戻すときは先に抜いた元を戻す。途中で
        // 書けなくても、シーンがどちらの章にも無いことにならない）。途中失敗または出自追記失敗時は全件ロールバックする。
        for change in changes.iter().rev() {
            let path = &change.path;
            let step_res = if self.file(path).is_some() {
                match (&change.before, &change.after) {
                    (Some(before), _) => self.write_chapter(path, before).map(|()| {
                        written.push(StoryWritten {
                            file: path.clone(),
                            text: before.clone(),
                        });
                    }),
                    (None, Some(after)) => self.delete_chapter_if_unchanged(path, after),
                    (None, None) => Ok(()),
                }
            } else {
                match &change.before {
                    Some(before) => self.write_settings_file(path, before),
                    None => {
                        let full = self.buffers.root().join(path);
                        self.ensure_inside_root(&full)
                            .and_then(|()| {
                                fs::remove_file(&full).map_err(|source| ProjectError::Write {
                                    path: full.clone(),
                                    source,
                                })
                            })
                            .map(|()| {
                                self.buffers.settings_written_mut().remove(path);
                            })
                    }
                }
            };
            if let Err(err) = step_res {
                let rb_errs = rollback(self, &committed);
                if rb_errs.is_empty() {
                    return Err(err);
                }
                return Err(refused(format!(
                    "{err}（さらに巻き戻しにも失敗しました：{}）",
                    rb_errs.join("、")
                )));
            }
            committed.push(change);
        }
        if !prov_records.is_empty()
            && let Err(err) = append_provenance(self.buffers.root(), &prov_records)
        {
            let rb_errs = rollback(self, &committed);
            if rb_errs.is_empty() {
                return Err(err);
            }
            return Err(refused(format!(
                "出自の復元に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{}",
                rb_errs.join("、")
            )));
        }
        Ok(written)
    }
}

/// 出自追記失敗時のロールバックで、直前に書き込んだ内容（`expected_after`）がまだディスク上に残っているときだけ
/// 元の内容（`rollback_to`）へ巻き戻す。外部編集と競合していれば上書きせずエラーを返す。
pub(super) fn safe_rollback_write(
    root: &Path,
    file: &str,
    expected_after: &str,
    rollback_to: &str,
) -> Result<(), String> {
    let full =
        scn_lang::comments::ensure_no_symlink_components(root, file).map_err(|e| e.to_string())?;
    match read_disk(&full) {
        Disk::Text(on_disk) if on_disk == expected_after => {
            write_source(root, file, rollback_to).map_err(|e| e.to_string())
        }
        _ => Err(format!(
            "{file} が外部で変更されたため自動巻き戻しを中止しました"
        )),
    }
}

/// 新規作成したファイルの出自追記失敗時のロールバック。直前に書いた内容のままなら削除する。
pub(super) fn safe_rollback_remove(
    root: &Path,
    file: &str,
    expected_after: &str,
) -> Result<(), String> {
    let full =
        scn_lang::comments::ensure_no_symlink_components(root, file).map_err(|e| e.to_string())?;
    match read_disk(&full) {
        Disk::Text(on_disk) if on_disk == expected_after => {
            fs::remove_file(&full).map_err(|e| format!("{file}: {e}"))
        }
        Disk::Missing => Ok(()),
        _ => Err(format!(
            "{file} が外部で変更されたため自動削除を中止しました"
        )),
    }
}

/// 存在しないはずの設定ファイルを `create_new(true)` で原子的に新規作成する（TOCTOU 上書き防止）。
/// 既に存在していれば `Ok(false)` を返す。
pub(super) fn create_new_file_atomic(full: &Path, text: &str) -> Result<bool, ProjectError> {
    let mut handle = match OpenOptions::new().write(true).create_new(true).open(full) {
        Ok(h) => h,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
        Err(source) => {
            return Err(ProjectError::Write {
                path: full.to_owned(),
                source,
            });
        }
    };
    if let Err(source) = handle
        .write_all(text.as_bytes())
        .and_then(|()| handle.flush())
    {
        drop(handle);
        let _ = fs::remove_file(full);
        return Err(ProjectError::Write {
            path: full.to_owned(),
            source,
        });
    }
    Ok(true)
}
