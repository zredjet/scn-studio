//! 実制作データ（行コメント・多言語翻訳・出自連動単回 Undo）の編集（T8-14 / D107）。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self};
use std::io;

use super::io::{error, safe_rollback_remove, safe_rollback_write};
use super::*;
use scn_lang::project::{ProjectError, write_source};
use scn_lang::project_buffers::{DiskRead as Disk, read_disk};
use scn_lang::provenance::{
    AI, AI_EDITED, HUMAN, Record, append_provenance, effective_production_origin,
    is_production_file, now as provenance_now, preflight_provenance_writable,
    production_value_hash, read_provenance,
};

impl Workspace {
    /// エントリの1つの項目の値を書き換える（[`set_field`]）。`seen` は、フロントが知っているディスクの内容。
    /// 外部で変わっていても、その項目が外部で変わっていなければ、今の内容に重ねて書く。その項目も外で
    /// 変わっていれば書かずに [`EntryEdit::Conflict`] を返す。
    /// 行コメント（`notes/comments.yaml`）を保存し、ファイル監視の自己変更通知を抑止する（T5-15）。
    pub fn set_comment(
        &mut self,
        line_id: &str,
        text: &str,
        kind: Option<&str>,
    ) -> Result<scn_lang::comments::CommentsData, ProjectError> {
        self.set_comment_checked(line_id, text, kind, None)
    }

    /// 行コメントを楽観的競合検知＋出自更新（`ai` → `ai-edited` / 削除 → `human`）付きで保存する（T6-12、D105）。
    pub fn set_comment_checked(
        &mut self,
        line_id: &str,
        text: &str,
        kind: Option<&str>,
        expected_current: Option<Option<(&str, Option<&str>)>>,
    ) -> Result<scn_lang::comments::CommentsData, ProjectError> {
        let key = scn_lang::comments::normalize_line_id(line_id)?;
        let _file_lock = scn_lang::comments::acquire_production_file_lock(
            self.buffers.root(),
            scn_lang::comments::COMMENTS_FILE,
        )?;
        let prov = read_provenance(self.buffers.root())?;
        let prior_prov = prov
            .latest_fields()
            .get(&(scn_lang::comments::COMMENTS_FILE, key.as_str()))
            .map(|r| (*r).clone());
        let deleting = text.trim().is_empty();
        let needs_prov_write = match prior_prov.as_ref().map(|r| r.origin.as_str()) {
            Some(AI) => true,
            Some(AI_EDITED) => deleting,
            _ => false,
        };
        if needs_prov_write {
            preflight_provenance_writable(self.buffers.root())?;
        }

        let outcome = scn_lang::comments::set_comment_with_options(
            self.buffers.root(),
            line_id,
            text,
            kind,
            expected_current,
        )?;
        let Some(content) = outcome.written else {
            return Ok(outcome.data);
        };

        let new_comment = outcome.data.comments.get(&outcome.key);
        let changed = match (&outcome.previous, new_comment) {
            (None, None) => false,
            (Some(a), Some(b)) => a.text != b.text || a.kind != b.kind,
            _ => true,
        };
        let record = if changed {
            if deleting {
                prior_prov
                    .as_ref()
                    .filter(|r| r.origin != HUMAN)
                    .map(|_| Record {
                        file: Some(scn_lang::comments::COMMENTS_FILE.to_owned()),
                        key: Some(outcome.key.clone()),
                        origin: HUMAN.to_owned(),
                        at: provenance_now(),
                        ..Record::default()
                    })
            } else {
                let vhash = new_comment.map(|c| production_value_hash(&c.text));
                prior_prov
                    .as_ref()
                    .filter(|r| r.origin == AI)
                    .map(|r| Record {
                        file: Some(scn_lang::comments::COMMENTS_FILE.to_owned()),
                        key: Some(outcome.key.clone()),
                        origin: AI_EDITED.to_owned(),
                        task: r.task.clone(),
                        model: r.model.clone(),
                        at: provenance_now(),
                        value_hash: vhash,
                        ..Record::default()
                    })
            }
        } else {
            None
        };

        if let Some(rec) = record
            && let Err(err) = append_provenance(self.buffers.root(), &[rec])
        {
            let rb = match &outcome.before {
                Some(prev) => safe_rollback_write(
                    self.buffers.root(),
                    scn_lang::comments::COMMENTS_FILE,
                    &content,
                    prev,
                ),
                None => safe_rollback_remove(
                    self.buffers.root(),
                    scn_lang::comments::COMMENTS_FILE,
                    &content,
                ),
            };
            if let Err(rb_err) = rb {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        self.buffers
            .moved_away_mut()
            .remove(scn_lang::comments::COMMENTS_FILE);
        self.buffers
            .settings_written_mut()
            .insert(scn_lang::comments::COMMENTS_FILE.to_owned(), content);
        Ok(outcome.data)
    }

    /// 新しい翻訳言語ファイル（`i18n/<lang>.yaml`）を作成し、自己変更通知を抑止する（T5-15）。
    pub fn create_language(
        &mut self,
        lang: &str,
    ) -> Result<scn_lang::i18n::TranslationFile, ProjectError> {
        let lang = scn_lang::i18n::ensure_canonical_lang(self.buffers.root(), lang)?;
        let rel = scn_lang::i18n::lang_rel_path(&lang)?;
        let (data, written) =
            scn_lang::i18n::create_language_with_text(self.buffers.root(), &lang)?;
        if let Some(content) = written {
            self.buffers.moved_away_mut().remove(&rel);
            self.buffers.settings_written_mut().insert(rel, content);
        }
        Ok(data)
    }

    /// 行訳（`i18n/<lang>.yaml`）を保存し、自己変更通知を抑止する（T5-15）。
    pub fn set_translation(
        &mut self,
        lang: &str,
        line_id: &str,
        text: &str,
    ) -> Result<scn_lang::i18n::TranslationFile, ProjectError> {
        Ok(self
            .set_translation_checked(lang, line_id, text, None, None)?
            .file)
    }

    /// 行訳を、クリーンな章の `source_hash` 付与・楽観的競合検知・出自更新付きで保存する（T6-11、D105）。
    /// 対象章が未保存または競合中の場合は `source_hash` を付与せず `Unmeasured` として保存する。
    pub fn set_translation_checked(
        &mut self,
        lang: &str,
        line_id: &str,
        text: &str,
        ir: Option<&scn_lang::ir::Ir>,
        expected_current: Option<Option<&str>>,
    ) -> Result<SetTranslationOutcome, ProjectError> {
        let lang = scn_lang::i18n::ensure_canonical_lang(self.buffers.root(), lang)?;
        let rel = scn_lang::i18n::lang_rel_path(&lang)?;
        let key = scn_lang::comments::normalize_line_id(line_id)?;
        let _file_lock =
            scn_lang::comments::acquire_production_file_lock(self.buffers.root(), &rel)?;
        let prov = read_provenance(self.buffers.root())?;
        let prior_prov = prov
            .latest_fields()
            .get(&(rel.as_str(), key.as_str()))
            .map(|r| (*r).clone());
        let deleting = text.trim().is_empty();
        let needs_prov_write = match prior_prov.as_ref().map(|r| r.origin.as_str()) {
            Some(AI) => true,
            Some(AI_EDITED) => deleting,
            _ => false,
        };
        if needs_prov_write {
            preflight_provenance_writable(self.buffers.root())?;
        }

        let mut dirty_chapter = false;
        let source_hash: Option<String> = if deleting {
            None
        } else if let Some(ir) = ir {
            let collected = scn_lang::i18n::collect_project_lines(ir);
            if let Some(line) = collected.get(&key) {
                if self.has_unsaved_or_conflicted_chapter(&line.file) {
                    dirty_chapter = true;
                    None
                } else {
                    Some(line.source_hash.clone())
                }
            } else {
                None
            }
        } else {
            None
        };

        let outcome = scn_lang::i18n::set_translation_with_options(
            self.buffers.root(),
            &lang,
            line_id,
            text,
            source_hash.as_deref(),
            expected_current,
        )?;
        let Some(content) = outcome.written else {
            return Ok(SetTranslationOutcome {
                file: outcome.data,
                measured: false,
                dirty_chapter,
            });
        };

        let new_text = outcome.data.entries.get(&outcome.key).map(String::as_str);
        let changed = outcome.previous_text.as_deref() != new_text;
        let record = if changed {
            if deleting {
                prior_prov
                    .as_ref()
                    .filter(|r| r.origin != HUMAN)
                    .map(|_| Record {
                        file: Some(rel.clone()),
                        key: Some(outcome.key.clone()),
                        origin: HUMAN.to_owned(),
                        at: provenance_now(),
                        ..Record::default()
                    })
            } else {
                let vhash = new_text.map(production_value_hash);
                prior_prov
                    .as_ref()
                    .filter(|r| r.origin == AI)
                    .map(|r| Record {
                        file: Some(rel.clone()),
                        key: Some(outcome.key.clone()),
                        origin: AI_EDITED.to_owned(),
                        task: r.task.clone(),
                        model: r.model.clone(),
                        at: provenance_now(),
                        value_hash: vhash,
                        ..Record::default()
                    })
            }
        } else {
            None
        };

        if let Some(rec) = record
            && let Err(err) = append_provenance(self.buffers.root(), &[rec])
        {
            let rb = match &outcome.before {
                Some(prev) => safe_rollback_write(self.buffers.root(), &rel, &content, prev),
                None => safe_rollback_remove(self.buffers.root(), &rel, &content),
            };
            if let Err(rb_err) = rb {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        self.buffers.moved_away_mut().remove(&rel);
        self.buffers.settings_written_mut().insert(rel, content);
        Ok(SetTranslationOutcome {
            file: outcome.data,
            measured: source_hash.is_some(),
            dirty_chapter,
        })
    }

    /// AI 翻訳案を人間訳保護・楽観的競合検知・トランザクション補償付きで `i18n/<lang>.yaml` へ一括採用する（T6-11、D105）。
    pub fn adopt_translations(
        &mut self,
        ir: &scn_lang::ir::Ir,
        lang: &str,
        items: &[TranslationAdoptItem],
        task: &str,
        model: &str,
    ) -> Result<TranslationAdoptReport, ProjectError> {
        let lang = scn_lang::i18n::ensure_canonical_lang(self.buffers.root(), lang)?;
        let rel = scn_lang::i18n::lang_rel_path(&lang)?;
        scn_lang::comments::ensure_no_symlink_components(self.buffers.root(), &rel)?;
        let _file_lock =
            scn_lang::comments::acquire_production_file_lock(self.buffers.root(), &rel)?;
        preflight_provenance_writable(self.buffers.root())?;

        let (current_file, before_raw) =
            scn_lang::i18n::read_translations_with_raw(self.buffers.root(), &lang)?;
        if let Some(problem) = &current_file.problem {
            return Err(ProjectError::Refused(format!(
                "{rel} が壊れているため採用できません：{problem}"
            )));
        }

        let mut seen_ids = BTreeSet::new();
        for item in items {
            let norm = scn_lang::comments::normalize_line_id(&item.line_id)?;
            if !seen_ids.insert(norm.clone()) {
                return Err(ProjectError::Refused(format!(
                    "採用リクエストに行ID ^{norm} が重複しています"
                )));
            }
        }

        let prov = read_provenance(self.buffers.root())?;
        let latest_fields = prov.latest_fields();
        let collected = scn_lang::i18n::collect_project_lines(ir);

        let mut updates: Vec<(String, String, String)> = Vec::new();
        let mut applied = Vec::new();
        let mut skipped = Vec::new();
        let mut prior_provenance = Vec::new();
        let mut prov_records = Vec::new();
        let at = provenance_now();

        for item in items {
            let key = scn_lang::comments::normalize_line_id(&item.line_id)?;
            if collected.duplicate_ids.contains(&key) {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "duplicate_line_id".to_owned(),
                    reason: "作品内で重複している行IDのため採用しませんでした".to_owned(),
                });
                continue;
            }
            let Some(line) = collected.get(&key) else {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "missing_line".to_owned(),
                    reason: "本文に存在しない行IDのため採用しませんでした".to_owned(),
                });
                continue;
            };
            if self.has_unsaved_or_conflicted_chapter(&line.file) {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "dirty_chapter".to_owned(),
                    reason: format!(
                        "{} に未保存の編集または外部変更との競合があるため採用しませんでした。保存してからやり直してください",
                        line.file
                    ),
                });
                continue;
            }
            if item.text.trim().is_empty() {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "empty_text".to_owned(),
                    reason: "訳文が空のため採用しませんでした".to_owned(),
                });
                continue;
            }
            if line.source_hash != item.expected_source_hash {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "source_changed".to_owned(),
                    reason: "生成後に原文が変更されているため採用しませんでした".to_owned(),
                });
                continue;
            }
            let live_text = current_file.entries.get(&key).map(String::as_str);
            if live_text != item.expected_current_text.as_deref() {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "concurrent_edit".to_owned(),
                    reason: "生成後に訳文が別操作で変更されているため採用しませんでした".to_owned(),
                });
                continue;
            }

            let state = scn_lang::i18n::classify_translation_line(
                line,
                &current_file,
                &collected.duplicate_ids,
            );
            let prior_rec = latest_fields.get(&(rel.as_str(), key.as_str())).copied();
            let eff_origin = live_text.and_then(|t| effective_production_origin(prior_rec, t));
            if let Some(expected_orig) = item.expected_origin.as_deref()
                && eff_origin != Some(expected_orig)
            {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "origin_changed".to_owned(),
                    reason: "生成後に訳文の出自が変更されているため採用しませんでした".to_owned(),
                });
                continue;
            }
            // 訳文も source_hash も現行と完全一致する no-op はスキップし、出自汚染や Undo 失敗を防ぐ。
            let live_hash = current_file.source_hashes.get(&key).map(String::as_str);
            if live_text == Some(item.text.as_str()) && live_hash == Some(line.source_hash.as_str())
            {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "unchanged".to_owned(),
                    reason: "現行の訳文および原文ハッシュと同一のため変更をスキップしました"
                        .to_owned(),
                });
                continue;
            }

            let allowed_without_confirm = live_text.is_none()
                || (state == scn_lang::i18n::TranslationLineState::Stale && eff_origin == Some(AI));
            if !allowed_without_confirm && !item.allow_replace_protected {
                skipped.push(TranslationAdoptSkip {
                    line_id: key,
                    code: "protected_translation".to_owned(),
                    reason: "既存の訳文（人手・編集済み・未計測・最新訳）を保護するため明示確認なしには上書きしませんでした".to_owned(),
                });
                continue;
            }

            let next_origin = if item.edited_by_user { AI_EDITED } else { AI };
            prior_provenance.push(PriorFieldProvenance {
                file: rel.clone(),
                key: key.clone(),
                origin: prior_rec.map(|r| r.origin.clone()),
                task: prior_rec.map(|r| r.task.clone()).unwrap_or_default(),
                model: prior_rec.map(|r| r.model.clone()).unwrap_or_default(),
                value_hash: prior_rec.and_then(|r| r.value_hash.clone()),
            });
            prov_records.push(Record {
                file: Some(rel.clone()),
                key: Some(key.clone()),
                origin: next_origin.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                value_hash: Some(production_value_hash(&item.text)),
                ..Record::default()
            });
            updates.push((key.clone(), item.text.clone(), line.source_hash.clone()));
            applied.push(key);
        }

        if updates.is_empty() {
            return Ok(TranslationAdoptReport {
                lang,
                file: rel,
                applied,
                skipped,
                change: None,
                prior_provenance: Vec::new(),
                translation_file: current_file,
            });
        }

        let (translation_file, before, after) = scn_lang::i18n::apply_translations_batch(
            self.buffers.root(),
            &lang,
            &updates,
            Some(before_raw.as_deref()),
        )?;

        if let Err(err) = append_provenance(self.buffers.root(), &prov_records) {
            let rb = match &before {
                Some(prev) => safe_rollback_write(self.buffers.root(), &rel, &after, prev),
                None => safe_rollback_remove(self.buffers.root(), &rel, &after),
            };
            if let Err(rb_err) = rb {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        self.buffers.moved_away_mut().remove(&rel);
        self.buffers
            .settings_written_mut()
            .insert(rel.clone(), after.clone());
        Ok(TranslationAdoptReport {
            lang,
            file: rel.clone(),
            applied,
            skipped,
            change: Some(FileChange {
                path: rel,
                before,
                after: Some(after),
            }),
            prior_provenance,
            translation_file,
        })
    }

    /// AI 収録演技メモ案を既存メモ保護（`SkipIfExists` / 冪等 `Append`＋混合出自 / 明示 `Replace`）・
    /// 楽観的競合検知・トランザクション補償付きで `notes/comments.yaml` へ一括採用する（T6-12、D105）。
    pub fn adopt_comments(
        &mut self,
        ir: &scn_lang::ir::Ir,
        items: &[CommentAdoptItem],
        task: &str,
        model: &str,
    ) -> Result<CommentAdoptReport, ProjectError> {
        let rel = scn_lang::comments::COMMENTS_FILE;
        scn_lang::comments::ensure_no_symlink_components(self.buffers.root(), rel)?;
        let _file_lock =
            scn_lang::comments::acquire_production_file_lock(self.buffers.root(), rel)?;
        preflight_provenance_writable(self.buffers.root())?;

        let (current_data, before_raw) =
            scn_lang::comments::read_comments_with_raw(self.buffers.root());
        if let Some(problem) = &current_data.problem {
            return Err(ProjectError::Refused(format!(
                "{rel} が壊れているため採用できません：{problem}"
            )));
        }

        let mut seen_ids = BTreeSet::new();
        for item in items {
            let norm = scn_lang::comments::normalize_line_id(&item.line_id)?;
            if !seen_ids.insert(norm.clone()) {
                return Err(ProjectError::Refused(format!(
                    "採用リクエストに行ID ^{norm} が重複しています"
                )));
            }
        }

        let prov = read_provenance(self.buffers.root())?;
        let latest_fields = prov.latest_fields();
        let collected = scn_lang::i18n::collect_project_lines(ir);

        let mut updates: Vec<(String, String, Option<String>)> = Vec::new();
        let mut applied = Vec::new();
        let mut skipped = Vec::new();
        let mut prior_provenance = Vec::new();
        let mut prov_records = Vec::new();
        let at = provenance_now();

        for item in items {
            let key = scn_lang::comments::normalize_line_id(&item.line_id)?;
            if collected.duplicate_ids.contains(&key) {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "duplicate_line_id".to_owned(),
                    reason: "作品内で重複している行IDのため採用しませんでした".to_owned(),
                });
                continue;
            }
            let Some(line) = collected.get(&key) else {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "missing_line".to_owned(),
                    reason: "本文に存在しない行IDのため採用しませんでした".to_owned(),
                });
                continue;
            };
            if self.has_unsaved_or_conflicted_chapter(&line.file) {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "dirty_chapter".to_owned(),
                    reason: format!(
                        "{} に未保存の編集または外部変更との競合があるため採用しませんでした。保存してからやり直してください",
                        line.file
                    ),
                });
                continue;
            }
            let clean_text = item.text.trim();
            if clean_text.is_empty() {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "empty_text".to_owned(),
                    reason: "メモ内容が空のため採用しませんでした".to_owned(),
                });
                continue;
            }
            if line.source_hash != item.expected_source_hash {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "source_changed".to_owned(),
                    reason: "生成後に原文が変更されているため採用しませんでした".to_owned(),
                });
                continue;
            }

            let existing = current_data.comments.get(&key);
            let live_text = existing.map(|c| c.text.as_str());
            let live_kind = existing.and_then(|c| c.kind.as_deref());
            if live_text != item.expected_existing_text.as_deref()
                || live_kind != item.expected_existing_kind.as_deref()
            {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "concurrent_edit".to_owned(),
                    reason: "生成後に行コメントが別操作で変更されているため採用しませんでした"
                        .to_owned(),
                });
                continue;
            }

            let prior_rec = latest_fields.get(&(rel, key.as_str())).copied();
            let eff_origin = existing.and_then(|c| effective_production_origin(prior_rec, &c.text));
            let default_kind = item
                .kind
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("収録")
                .to_owned();

            let (final_text, final_kind, base_origin) = match existing {
                None => (clean_text.to_owned(), Some(default_kind), AI),
                Some(prev) => match item.mode {
                    scn_lang::comments::CommentAdoptMode::SkipIfExists => {
                        skipped.push(CommentAdoptSkip {
                            line_id: key,
                            code: "already_has_comment".to_owned(),
                            reason: "既存メモを保護するためスキップしました".to_owned(),
                        });
                        continue;
                    }
                    scn_lang::comments::CommentAdoptMode::Append => {
                        let Some((merged_text, merged_kind)) =
                            scn_lang::comments::merge_append_comment(prev, clean_text)
                        else {
                            skipped.push(CommentAdoptSkip {
                                line_id: key,
                                code: "already_present".to_owned(),
                                reason: "同じ内容のメモが既に含まれているためスキップしました"
                                    .to_owned(),
                            });
                            continue;
                        };
                        let origin = if eff_origin == Some(AI) {
                            AI
                        } else {
                            AI_EDITED
                        };
                        (merged_text, merged_kind, origin)
                    }
                    scn_lang::comments::CommentAdoptMode::Replace => {
                        (clean_text.to_owned(), Some(default_kind), AI)
                    }
                },
            };

            // 現行メモと本文・種別ともに同一の no-op 置換はスキップし、出自汚染や Undo 失敗を防ぐ。
            if let Some(prev) = existing
                && prev.text == final_text
                && prev.kind == final_kind
            {
                skipped.push(CommentAdoptSkip {
                    line_id: key,
                    code: "unchanged".to_owned(),
                    reason: "現行の行メモと同一内容のため変更をスキップしました".to_owned(),
                });
                continue;
            }

            let next_origin = if item.edited_by_user {
                AI_EDITED
            } else {
                base_origin
            };

            prior_provenance.push(PriorFieldProvenance {
                file: rel.to_owned(),
                key: key.clone(),
                origin: prior_rec.map(|r| r.origin.clone()),
                task: prior_rec.map(|r| r.task.clone()).unwrap_or_default(),
                model: prior_rec.map(|r| r.model.clone()).unwrap_or_default(),
                value_hash: prior_rec.and_then(|r| r.value_hash.clone()),
            });
            prov_records.push(Record {
                file: Some(rel.to_owned()),
                key: Some(key.clone()),
                origin: next_origin.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                value_hash: Some(production_value_hash(&final_text)),
                ..Record::default()
            });
            updates.push((key.clone(), final_text, final_kind));
            applied.push(key);
        }

        if updates.is_empty() {
            return Ok(CommentAdoptReport {
                file: rel.to_owned(),
                applied,
                skipped,
                change: None,
                prior_provenance: Vec::new(),
                comments_data: current_data,
            });
        }

        let (comments_data, before, after) = scn_lang::comments::apply_comments_batch(
            self.buffers.root(),
            &updates,
            Some(before_raw.as_deref()),
        )?;

        if let Err(err) = append_provenance(self.buffers.root(), &prov_records) {
            let rb = match &before {
                Some(prev) => safe_rollback_write(self.buffers.root(), rel, &after, prev),
                None => safe_rollback_remove(self.buffers.root(), rel, &after),
            };
            if let Err(rb_err) = rb {
                return Err(ProjectError::Refused(format!(
                    "出自の記録に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        self.buffers.moved_away_mut().remove(rel);
        self.buffers
            .settings_written_mut()
            .insert(rel.to_owned(), after.clone());
        Ok(CommentAdoptReport {
            file: rel.to_owned(),
            applied,
            skipped,
            change: Some(FileChange {
                path: rel.to_owned(),
                before,
                after: Some(after),
            }),
            prior_provenance,
            comments_data,
        })
    }

    /// 実制作ファイル（`i18n/<lang>.yaml`・`notes/comments.yaml`）の AI 採用を 1 手 Undo し、
    /// `ai/provenance.jsonl` の該当キー出自も巻き戻す（T6-11・T6-12、D105）。
    pub fn restore_production_file(
        &mut self,
        change: &FileChange,
        prior_provenance: &[PriorFieldProvenance],
    ) -> Result<(), ProjectError> {
        let refused = ProjectError::Refused;
        let path_str = change.path.as_str();
        if !is_production_file(path_str) {
            return Err(refused(format!(
                "{path_str} は翻訳・行コメントファイルではないため戻せません"
            )));
        }
        let Some(after) = change.after.as_deref() else {
            return Err(refused(format!(
                "{path_str} の変更後の内容が無いため戻せません"
            )));
        };

        let full = scn_lang::comments::ensure_no_symlink_components(self.buffers.root(), path_str)?;
        let _file_lock =
            scn_lang::comments::acquire_production_file_lock(self.buffers.root(), path_str)?;
        preflight_provenance_writable(self.buffers.root())?;

        // 1. 変更前後のキー差分を算出し、未変更キーへの出自偽造・必須キーの欠落を防ぐ。
        let changed_keys = production_changed_keys(path_str, change.before.as_deref(), after)?;

        // 2. 現行ディスクが `after` と完全一致することと書き込み権限を検証する。
        match read_disk(&full) {
            Disk::Text(on_disk) if on_disk == after => {}
            Disk::Unreadable => {
                return Err(refused(format!("{path_str} を読めないので、戻せません")));
            }
            _ => {
                return Err(refused(format!(
                    "{path_str} が採用後に変更されているため、取り消せませんでした"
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

        // 3. `prior_provenance` を厳格検証して復元レコードを構築する（重複禁止・変更全キー網羅必須）。
        let at = provenance_now();
        let mut records = Vec::new();
        let mut covered = BTreeSet::new();
        for prior in prior_provenance {
            if prior.file != path_str {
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
            if !changed_keys.contains(&prior.key) {
                return Err(refused(format!(
                    "{path_str} の項目 {} は変更されていないため出自を復元できません",
                    prior.key
                )));
            }
            if !covered.insert(prior.key.as_str()) {
                return Err(refused(format!(
                    "{path_str} の項目 {} の出自復元情報が重複しています",
                    prior.key
                )));
            }
            let (origin, task, model, value_hash) = match prior.origin.as_deref() {
                None | Some(HUMAN) => (HUMAN.to_owned(), String::new(), String::new(), None),
                Some(AI) => (
                    AI.to_owned(),
                    prior.task.clone(),
                    prior.model.clone(),
                    prior.value_hash.clone(),
                ),
                Some(AI_EDITED) => (
                    AI_EDITED.to_owned(),
                    prior.task.clone(),
                    prior.model.clone(),
                    prior.value_hash.clone(),
                ),
                Some(_) => unreachable!(),
            };
            records.push(Record {
                file: Some(path_str.to_owned()),
                key: Some(prior.key.clone()),
                origin,
                task,
                model,
                at: at.clone(),
                value_hash,
                ..Record::default()
            });
        }
        if covered.len() != changed_keys.len() {
            return Err(refused(format!(
                "{path_str} の変更された全項目（{}件）の出自復元情報が揃っていないため戻せません",
                changed_keys.len()
            )));
        }

        // 4. ファイルを `before` へ戻す（新規作成時はファイル削除）。
        match change.before.as_deref() {
            Some(before) => write_source(self.buffers.root(), path_str, before)?,
            None => fs::remove_file(&full).map_err(|source| ProjectError::Write {
                path: full.clone(),
                source,
            })?,
        }

        // 5. 出自を巻き戻す。失敗した場合は `after` へ対称ロールバックする。
        if !records.is_empty()
            && let Err(err) = append_provenance(self.buffers.root(), &records)
        {
            let rb = match change.before.as_deref() {
                Some(before) => safe_rollback_write(self.buffers.root(), path_str, before, after),
                None => match read_disk(&full) {
                    Disk::Missing => write_source(self.buffers.root(), path_str, after)
                        .map_err(|e| e.to_string()),
                    _ => Err(format!(
                        "{path_str} が外部で再作成されたため自動巻き戻しを中止しました"
                    )),
                },
            };
            if let Err(rb_err) = rb {
                return Err(refused(format!(
                    "出自の復元に失敗しました（{err}）。さらに巻き戻しにも失敗しました：{rb_err}"
                )));
            }
            return Err(err);
        }

        // 6. 監視抑制状態を対称更新（新規作成の取消時は自己削除を `moved_away` へ登録して偽警告を防ぐ）。
        match change.before.as_deref() {
            Some(before) => {
                self.buffers.moved_away_mut().remove(path_str);
                self.buffers
                    .settings_written_mut()
                    .insert(path_str.to_owned(), before.to_owned());
            }
            None => {
                self.buffers.settings_written_mut().remove(path_str);
                self.buffers.moved_away_mut().insert(path_str.to_owned());
            }
        }
        Ok(())
    }
}

/// 実制作 YAML ファイルの変更前後（`before` → `after`）で値またはハッシュが変わったキー集合を算出する（T6-11・T6-12、D105）。
fn production_changed_keys(
    path_str: &str,
    before: Option<&str>,
    after: &str,
) -> Result<BTreeSet<String>, ProjectError> {
    let refused = ProjectError::Refused;
    let mut changed = BTreeSet::new();
    if path_str == scn_lang::comments::COMMENTS_FILE {
        let before_map = match before {
            Some(text) => scn_lang::comments::parse_comments(text).map_err(|e| {
                refused(format!(
                    "{path_str} の戻し先を YAML として読めないため戻せません：{e}"
                ))
            })?,
            None => BTreeMap::new(),
        };
        let after_map = scn_lang::comments::parse_comments(after).map_err(|e| {
            refused(format!(
                "{path_str} の変更後の内容を YAML として読めないため戻せません：{e}"
            ))
        })?;
        for key in before_map.keys().chain(after_map.keys()) {
            let b = before_map
                .get(key)
                .map(|c| (c.text.as_str(), c.kind.as_deref()));
            let a = after_map
                .get(key)
                .map(|c| (c.text.as_str(), c.kind.as_deref()));
            if b != a {
                changed.insert(key.clone());
            }
        }
        return Ok(changed);
    }

    let Some(lang) = path_str
        .strip_prefix(&format!("{}/", scn_lang::i18n::I18N_DIR))
        .and_then(|rest| rest.strip_suffix(".yaml"))
    else {
        return Err(refused(format!(
            "{path_str} は翻訳・行コメントファイルではないため戻せません"
        )));
    };
    let before_map = match before {
        Some(text) => scn_lang::i18n::parse_translation_key_states(lang, text).map_err(|e| {
            refused(format!(
                "{path_str} の戻し先を YAML として読めないため戻せません：{e}"
            ))
        })?,
        None => BTreeMap::new(),
    };
    let after_map = scn_lang::i18n::parse_translation_key_states(lang, after).map_err(|e| {
        refused(format!(
            "{path_str} の変更後の内容を YAML として読めないため戻せません：{e}"
        ))
    })?;
    for key in before_map.keys().chain(after_map.keys()) {
        if before_map.get(key) != after_map.get(key) {
            changed.insert(key.clone());
        }
    }
    Ok(changed)
}
