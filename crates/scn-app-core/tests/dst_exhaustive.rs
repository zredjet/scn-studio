//! Rust 側・幅優先小範囲全数探索（T8-09 / D107）。
//!
//! 公開 API のみを通じて本物の `AppCore` + `Workspace` + `LineIdGenerator` を幅優先（BFS）で網羅探索し、
//! 状態別テキスト正本整合・人間行 ID 不変性・セッション隔離・排他フェンス・単調版 CAS/Undo・
//! `CommitReceipt` 完全性の 6 不変条件を全遷移で検証する。

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use scn_ai as ai;
use scn_app_core::{
    AI_WINDOW, AppCore, AutoLease, AutoTarget, BatchKind, BatchLease, BatchRunning, EditOutcome,
    EditRequest, EditScope, LongReadRequest, LongTicket, PreparedBatchPlan, RevisionGuard,
    next_prepared_seq, refuse_stale_ai_window_story_write,
};
use scn_workspace::workspace::{FileChange, SaveOutcome, Workspace};

const CH1: &str = "story/01_intro.scn";
const CH2: &str = "story/02_next.scn";
const HUMAN_LINE_A: &str = "最初の人間行。 ^hu01";
const HUMAN_LINE_B: &str = "別作品の人間行。 ^hb01";
const INIT_A_CH1: &str = "# 第一章\n\n## 開始 #opening\n最初の人間行。 ^hu01\n未採番の行。\n\n## 下書き場面 #stub1\n---\nsummary: テスト下書き\nstatus: stub\n---\n";
const INIT_A_CH2: &str = "# 第二章\n\n## 次章 #next\n次章の人間行。 ^hu02\n";
const INIT_B_CH1: &str = "# 作品B\n\n## 開始 #opening\n別作品の人間行。 ^hb01\n";
const EDIT_V1: &str = "# 第一章\n\n## 開始 #opening\n最初の人間行。 ^hu01\n編集案1。\n\n## 下書き場面 #stub1\n---\nsummary: テスト下書き\nstatus: stub\n---\n";
const EDIT_V2: &str = "# 第一章\n\n## 開始 #opening\n最初の人間行。 ^hu01\n編集案2。\n\n## 下書き場面 #stub1\n---\nsummary: テスト下書き\nstatus: stub\n---\n";
const EXT_WRITE: &str = "# 第一章\n\n## 開始 #opening\n最初の人間行。 ^hu01\n外部ツール更新。\n\n## 下書き場面 #stub1\n---\nsummary: テスト下書き\nstatus: stub\n---\n";

struct FastTempWorkspace {
    base: PathBuf,
    root_a: PathBuf,
    root_b: PathBuf,
}

impl FastTempWorkspace {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("scn-dst-bfs-{}-{label}-{id}", std::process::id()));
        let root_a = base.join("a");
        let root_b = base.join("b");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(root_a.join("story")).unwrap();
        fs::create_dir_all(root_b.join("story")).unwrap();
        fs::write(
            root_a.join("project.toml"),
            "format_version = 0\ntitle = \"作品A\"\nstart_scene = \"opening\"\n",
        )
        .unwrap();
        fs::write(
            root_b.join("project.toml"),
            "format_version = 0\ntitle = \"作品B\"\nstart_scene = \"opening\"\n",
        )
        .unwrap();
        Self {
            base,
            root_a,
            root_b,
        }
    }

    fn reset(&self, touch_b: bool) {
        fs::write(self.root_a.join(CH1), INIT_A_CH1).unwrap();
        fs::write(self.root_a.join(CH2), INIT_A_CH2).unwrap();
        if touch_b {
            fs::write(self.root_b.join(CH1), INIT_B_CH1).unwrap();
        }
        for sub in ["notes", "ai"] {
            let pa = self.root_a.join(sub);
            if pa.exists() {
                let _ = fs::remove_dir_all(pa);
            }
            if touch_b {
                let pb = self.root_b.join(sub);
                if pb.exists() {
                    let _ = fs::remove_dir_all(pb);
                }
            }
        }
    }
}

impl Drop for FastTempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Op {
    EditV1,
    EditV2,
    SaveCh1,
    SaveCh2,
    ExternalWrite,
    ExternalWriteUnnotified,
    KeepMine,
    ReloadCh1,
    UndoRestore,
    SwitchProject,
    BeginAuto,
    FinishAuto,
    BeginBatch,
    FinishBatch,
    BeginTicket,
    CommitTicket,
    AiWindowStaleWrite,
    StaleSessionBuffer,
}

impl Op {
    const ALL: [Self; 18] = [
        Self::EditV1,
        Self::EditV2,
        Self::SaveCh1,
        Self::SaveCh2,
        Self::ExternalWrite,
        Self::ExternalWriteUnnotified,
        Self::KeepMine,
        Self::ReloadCh1,
        Self::UndoRestore,
        Self::SwitchProject,
        Self::BeginAuto,
        Self::FinishAuto,
        Self::BeginBatch,
        Self::FinishBatch,
        Self::BeginTicket,
        Self::CommitTicket,
        Self::AiWindowStaleWrite,
        Self::StaleSessionBuffer,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DocMode {
    Clean,
    Dirty,
    Conflicted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CanonicalState {
    active_b: bool,
    doc: DocMode,
    buf_variant: u8,
    disk_variant: u8,
    unnotified_disk_diff: bool,
    has_auto: bool,
    has_batch: bool,
    ticket_state: u8, // 0=none, 1=fresh, 2=stale_rev, 3=stale_session
    has_undo: bool,
    has_prev_session: bool,
}

impl CanonicalState {
    fn op_applicable(&self, op: Op) -> bool {
        match op {
            Op::FinishAuto => self.has_auto,
            Op::BeginAuto => !self.has_auto,
            Op::FinishBatch => self.has_batch,
            Op::BeginBatch => !self.has_batch,
            Op::SaveCh2 => !self.active_b,
            Op::KeepMine => self.doc == DocMode::Conflicted,
            Op::UndoRestore => self.has_undo,
            Op::CommitTicket => self.ticket_state != 0,
            Op::StaleSessionBuffer => self.has_prev_session,
            _ => true,
        }
    }
}

struct ExhaustiveRunner<'a> {
    fs_roots: &'a FastTempWorkspace,
    core: AppCore,
    active_b: bool,
    sid: u64,
    prev_sid: Option<u64>,
    last_disk_rev: u64,
    last_buf_rev: u64,
    known_disk_ch1: Option<String>,
    known_disk_ch2: Option<String>,
    auto_lease: Option<AutoLease>,
    batch_lease: Option<BatchLease>,
    ticket: Option<LongTicket>,
    undo_change: Option<(u64, FileChange)>,
}

impl<'a> ExhaustiveRunner<'a> {
    fn new(fs_roots: &'a FastTempWorkspace, touch_b: bool) -> Self {
        fs_roots.reset(touch_b);
        let core = AppCore::new();
        let ws = Workspace::open(&fs_roots.root_a).unwrap();
        let sw = core.switch_workspace(ws).unwrap();
        Self {
            fs_roots,
            core,
            active_b: false,
            sid: sw.session_id,
            prev_sid: None,
            last_disk_rev: sw.disk_revision,
            last_buf_rev: sw.buffer_revision,
            known_disk_ch1: Some(INIT_A_CH1.to_owned()),
            known_disk_ch2: Some(INIT_A_CH2.to_owned()),
            auto_lease: None,
            batch_lease: None,
            ticket: None,
            undo_change: None,
        }
    }

    fn root(&self) -> &Path {
        if self.active_b {
            &self.fs_roots.root_b
        } else {
            &self.fs_roots.root_a
        }
    }

    fn canonical(&self) -> CanonicalState {
        let (doc, buf, meta) = self
            .core
            .read_session(Some(self.sid), |ws, m| {
                let d = if ws.has_pending_conflict(CH1) {
                    DocMode::Conflicted
                } else if ws.is_dirty(CH1) {
                    DocMode::Dirty
                } else {
                    DocMode::Clean
                };
                Ok((d, ws.text(CH1).unwrap_or("").to_owned(), m))
            })
            .unwrap();
        let on_disk = fs::read_to_string(self.root().join(CH1)).unwrap_or_default();
        let unnotified_disk_diff = self.known_disk_ch1.as_deref() != Some(on_disk.as_str());
        let buf_variant = if buf.contains("編集案1") {
            1
        } else if buf.contains("編集案2") {
            2
        } else if buf.contains("外部ツール") {
            3
        } else {
            0
        };
        let disk_variant = if on_disk.contains("編集案1") {
            1
        } else if on_disk.contains("編集案2") {
            2
        } else if on_disk.contains("外部ツール") {
            3
        } else {
            0
        };
        let ticket_state = match &self.ticket {
            None => 0,
            Some(t) if t.session_id != self.sid => 3,
            Some(t)
                if t.disk_revision != meta.disk_revision
                    || t.buffer_revision != meta.buffer_revision =>
            {
                2
            }
            Some(_) => 1,
        };
        CanonicalState {
            active_b: self.active_b,
            doc,
            buf_variant,
            disk_variant,
            unnotified_disk_diff,
            has_auto: self.core.active_auto().unwrap().is_some(),
            has_batch: self.core.active_batch().unwrap().is_some(),
            ticket_state,
            has_undo: self
                .undo_change
                .as_ref()
                .is_some_and(|(s, _)| *s == self.sid),
            has_prev_session: self.prev_sid.is_some(),
        }
    }

    fn apply(&mut self, op: Op) {
        let before_meta = self
            .core
            .read_session(Some(self.sid), |_, m| Ok(m))
            .unwrap();
        match op {
            Op::EditV1 | Op::EditV2 => {
                let text = if self.active_b {
                    if op == Op::EditV1 {
                        "# 作品B\n\n## 開始 #opening\n別作品の人間行。 ^hb01\n編集案1。\n"
                    } else {
                        "# 作品B\n\n## 開始 #opening\n別作品の人間行。 ^hb01\n編集案2。\n"
                    }
                } else if op == Op::EditV1 {
                    EDIT_V1
                } else {
                    EDIT_V2
                };
                let rec = self
                    .core
                    .edit_session(
                        EditRequest::required(Some(self.sid), EditScope::BufferOnly),
                        |ws, _| {
                            let changed = ws.text(CH1) != Some(text);
                            ws.set_buffer(CH1, text);
                            if changed {
                                Ok(EditOutcome::buffer((), vec![CH1.to_owned()]))
                            } else {
                                Ok(EditOutcome::unchanged(()))
                            }
                        },
                    )
                    .unwrap();
                assert!(rec.buffer_revision >= before_meta.buffer_revision);
                self.last_buf_rev = rec.buffer_revision;
            }
            Op::SaveCh1 => {
                let had_auto = self.core.active_auto().unwrap().is_some();
                let disk_before = fs::read_to_string(self.root().join(CH1)).unwrap_or_default();
                let (text_to_save, had_pending) = self
                    .core
                    .read_session(Some(self.sid), |ws, _| {
                        Ok((
                            ws.text(CH1).unwrap_or("").to_owned(),
                            ws.has_pending_conflict(CH1),
                        ))
                    })
                    .unwrap();
                let had_conflict =
                    had_pending || self.known_disk_ch1.as_deref() != Some(disk_before.as_str());
                let res = self.core.save_story_file(
                    Some(self.sid),
                    CH1,
                    &text_to_save,
                    self.known_disk_ch1.as_deref(),
                );
                if had_auto {
                    assert!(res.is_err(), "自律実行中に対象章保存が通ってしまった");
                } else {
                    let rec = res.unwrap();
                    let before = rec.payload.before_disk;
                    match rec.payload.outcome {
                        SaveOutcome::Saved(saved) => {
                            assert!(
                                !had_conflict,
                                "未解決の外部変更があるのに保存が競合せず上書きされた"
                            );
                            assert!(rec.disk_revision > before_meta.disk_revision);
                            assert_eq!(rec.changed_files, vec![CH1.to_owned()]);
                            self.last_disk_rev = rec.disk_revision;
                            self.last_buf_rev = rec.buffer_revision;
                            self.known_disk_ch1 = Some(saved.text.clone());
                            self.undo_change = Some((
                                self.sid,
                                FileChange {
                                    path: CH1.to_owned(),
                                    before,
                                    after: Some(saved.text),
                                },
                            ));
                        }
                        SaveOutcome::Conflict { .. } => {
                            assert!(had_conflict, "競合がないのに保存が Conflict を返した");
                            let disk_after =
                                fs::read_to_string(self.root().join(CH1)).unwrap_or_default();
                            assert_eq!(
                                disk_after, disk_before,
                                "Conflict 保存でディスク内容が書き換わった"
                            );
                        }
                    }
                }
            }
            Op::SaveCh2 => {
                if self.active_b {
                    return;
                }
                // 非ブランチ自律実行中でも別章 CH2 とバッチ実行中の通常保存は必ず通過する
                let text = self
                    .core
                    .read_session(Some(self.sid), |ws, _| {
                        Ok(ws.text(CH2).unwrap_or("").to_owned())
                    })
                    .unwrap();
                let rec = self
                    .core
                    .save_story_file(Some(self.sid), CH2, &text, self.known_disk_ch2.as_deref())
                    .unwrap();
                if let SaveOutcome::Saved(s) = rec.payload.outcome {
                    assert!(rec.disk_revision > before_meta.disk_revision);
                    self.last_disk_rev = rec.disk_revision;
                    self.known_disk_ch2 = Some(s.text);
                }
            }
            Op::ExternalWrite | Op::ExternalWriteUnnotified => {
                let abs = self.root().join(CH1);
                let ext = if self.active_b {
                    "# 作品B\n\n## 開始 #opening\n別作品の人間行。 ^hb01\n外部ツール更新。\n"
                } else {
                    EXT_WRITE
                };
                fs::write(&abs, ext).unwrap();
                if op == Op::ExternalWriteUnnotified {
                    return;
                }
                let (was_dirty, buf_before) = self
                    .core
                    .read_session(Some(self.sid), |ws, _| {
                        Ok((ws.is_dirty(CH1), ws.text(CH1).unwrap_or("").to_owned()))
                    })
                    .unwrap();
                if let Some(batch) = self.core.apply_external_changes(self.sid, &[abs]).unwrap() {
                    assert!(batch.disk_revision > before_meta.disk_revision);
                    self.last_disk_rev = batch.disk_revision;
                    self.last_buf_rev = batch.buffer_revision;
                    if was_dirty {
                        let buf_after = self
                            .core
                            .read_session(Some(self.sid), |ws, _| {
                                Ok(ws.text(CH1).unwrap_or("").to_owned())
                            })
                            .unwrap();
                        assert_eq!(buf_after, buf_before, "未保存編集中に外部変更が上書きした");
                    } else {
                        self.known_disk_ch1 = Some(ext.to_owned());
                    }
                }
            }
            Op::KeepMine => {
                let had_auto = self.core.active_auto().unwrap().is_some();
                let text = self
                    .core
                    .read_session(Some(self.sid), |ws, _| {
                        Ok(ws.text(CH1).unwrap_or("").to_owned())
                    })
                    .unwrap();
                let res = self.core.edit_session(
                    EditRequest::required(
                        Some(self.sid),
                        EditScope::Story {
                            file: Some(CH1.to_owned()),
                        },
                    ),
                    |ws, _| {
                        let disk = ws.keep_mine(CH1, &text).map_err(|e| e.to_string())?;
                        Ok(EditOutcome::buffer(disk, vec![CH1.to_owned()]))
                    },
                );
                if had_auto {
                    assert!(res.is_err(), "自律実行中に KeepMine が通ってしまった");
                } else {
                    let rec = res.unwrap();
                    self.known_disk_ch1 = rec.payload;
                    self.last_buf_rev = rec.buffer_revision;
                }
            }
            Op::ReloadCh1 => {
                let rec = self
                    .core
                    .edit_session(
                        EditRequest::required(Some(self.sid), EditScope::System),
                        |ws, _| {
                            let t = ws.reload_from_disk(CH1).map_err(|e| e.to_string())?;
                            Ok(EditOutcome::both(t, vec![CH1.to_owned()]))
                        },
                    )
                    .unwrap();
                assert!(rec.disk_revision > before_meta.disk_revision);
                self.last_disk_rev = rec.disk_revision;
                self.last_buf_rev = rec.buffer_revision;
                self.known_disk_ch1 = rec.payload;
            }
            Op::UndoRestore => {
                let Some((sid, change)) = self.undo_change.clone() else {
                    return;
                };
                if sid != self.sid {
                    return;
                }
                let had_auto = self.core.active_auto().unwrap().is_some();
                let (is_clean, disk_matches_after) = self
                    .core
                    .read_session(Some(self.sid), |ws, _| {
                        let clean = !ws.is_dirty(CH1) && !ws.has_pending_conflict(CH1);
                        let on_disk = fs::read_to_string(ws.root().join(CH1)).ok();
                        Ok((clean, on_disk == change.after))
                    })
                    .unwrap();
                let core = &self.core;
                // 本番 `story.rs::restore_files` と同一のファイル別排他チェックを使用
                let res = core.edit_session(
                    EditRequest::required(Some(self.sid), EditScope::System),
                    |ws, _| {
                        if ws.text(&change.path).is_some() {
                            core.refuse_during_auto(ws.root(), Some(&change.path))?;
                        }
                        let written = ws
                            .restore_files(std::slice::from_ref(&change))
                            .map_err(|e| e.to_string())?;
                        let after = ws.disk_text(CH1).map(str::to_owned);
                        if written.is_empty() {
                            Ok(EditOutcome::unchanged(after))
                        } else {
                            Ok(EditOutcome::both(after, vec![CH1.to_owned()]))
                        }
                    },
                );
                if had_auto {
                    assert!(
                        res.is_err(),
                        "自律実行中に対象章の Undo 復元が通ってしまった"
                    );
                } else if is_clean && disk_matches_after {
                    let rec = res.expect("前提を満たす Undo 復元が失敗してはならない");
                    assert!(rec.disk_revision > before_meta.disk_revision);
                    assert_eq!(rec.payload, change.before);
                    self.last_disk_rev = rec.disk_revision;
                    self.last_buf_rev = rec.buffer_revision;
                    self.known_disk_ch1 = rec.payload;
                    self.undo_change = None;
                } else {
                    assert!(res.is_err(), "前提外の Undo 復元が通ってしまった");
                }
            }
            Op::SwitchProject => {
                self.auto_lease = None;
                self.batch_lease = None;
                self.prev_sid = Some(self.sid);
                self.active_b = !self.active_b;
                let ws = Workspace::open(self.root()).unwrap();
                let d1 = ws.disk_text(CH1).map(str::to_owned);
                let d2 = ws.disk_text(CH2).map(str::to_owned);
                let sw = self.core.switch_workspace(ws).unwrap();
                assert!(sw.session_id > self.sid);
                self.sid = sw.session_id;
                self.last_disk_rev = sw.disk_revision;
                self.last_buf_rev = sw.buffer_revision;
                self.known_disk_ch1 = d1;
                self.known_disk_ch2 = d2;
            }
            Op::BeginAuto => {
                if self.core.active_auto().unwrap().is_some() {
                    return;
                }
                let res = self.core.acquire_auto_lease(
                    Some(self.sid),
                    AutoTarget {
                        root: self.root().to_owned(),
                        file: CH1.to_owned(),
                        branch: false,
                        settings: false,
                    },
                );
                if self.core.active_batch().unwrap().is_some() {
                    assert!(res.is_err());
                } else {
                    self.auto_lease = Some(res.unwrap());
                }
            }
            Op::FinishAuto => {
                self.auto_lease = None;
                assert!(self.core.active_auto().unwrap().is_none());
            }
            Op::BeginBatch => {
                if self.core.active_batch().unwrap().is_some() {
                    return;
                }
                let res = self.core.acquire_batch_lease(BatchRunning {
                    kind: BatchKind::Inspect,
                    root: self.root().to_owned(),
                    batch_id: "b1".to_owned(),
                    owner: "main".to_owned(),
                    run: 1,
                });
                if self.core.active_auto().unwrap().is_some() {
                    assert!(res.is_err());
                } else {
                    self.batch_lease = Some(res.unwrap());
                }
            }
            Op::FinishBatch => {
                self.batch_lease = None;
                assert!(self.core.active_batch().unwrap().is_none());
            }
            Op::BeginTicket => {
                let (t, _) = self
                    .core
                    .begin_long_read(LongReadRequest::required(Some(self.sid)), |_, _| Ok(()))
                    .unwrap();
                self.ticket = Some(t);
            }
            Op::CommitTicket => {
                let Some(t) = self.ticket.clone() else {
                    return;
                };
                let is_stale = t.session_id != self.sid
                    || t.disk_revision != before_meta.disk_revision
                    || t.buffer_revision != before_meta.buffer_revision;
                let res = self.core.commit_with_ticket(
                    &t,
                    EditScope::Notes,
                    RevisionGuard::Both,
                    |ws, _| {
                        let _ = ws
                            .set_comment_checked("hu01", "ticket-note", None, None)
                            .map_err(|e| e.to_string())?;
                        Ok(EditOutcome::disk(
                            (),
                            vec!["notes/comments.yaml".to_owned()],
                        ))
                    },
                );
                if is_stale {
                    assert!(res.is_err(), "古いチケットのコミットが拒否されなかった");
                } else {
                    let rec = res.unwrap();
                    assert!(rec.disk_revision > before_meta.disk_revision);
                    assert!(self.root().join("notes/comments.yaml").exists());
                    self.last_disk_rev = rec.disk_revision;
                }
            }
            Op::AiWindowStaleWrite => {
                self.core
                    .read_session(Some(self.sid), |ws, _| {
                        assert!(
                            refuse_stale_ai_window_story_write(
                                AI_WINDOW,
                                ws,
                                CH1,
                                Some("stale"),
                                Some("stale"),
                            )
                            .is_err()
                        );
                        if ws.is_dirty(CH1) || ws.has_pending_conflict(CH1) {
                            let cur_disk = ws.disk_text(CH1);
                            assert!(
                                refuse_stale_ai_window_story_write(
                                    AI_WINDOW, ws, CH1, cur_disk, cur_disk
                                )
                                .is_err()
                            );
                        }
                        Ok(())
                    })
                    .unwrap();
            }
            Op::StaleSessionBuffer => {
                let Some(old_sid) = self.prev_sid else {
                    return;
                };
                let before_text = self
                    .core
                    .read_session(Some(self.sid), |ws, _| {
                        Ok(ws.text(CH1).unwrap_or("").to_owned())
                    })
                    .unwrap();
                assert!(
                    self.core
                        .edit_session(
                            EditRequest::optional(Some(old_sid), EditScope::BufferOnly),
                            |ws, _| {
                                ws.set_buffer(CH1, "stale-session-pollution");
                                Ok(EditOutcome::buffer((), vec![CH1.to_owned()]))
                            },
                        )
                        .is_err()
                );
                let after_text = self
                    .core
                    .read_session(Some(self.sid), |ws, _| {
                        Ok(ws.text(CH1).unwrap_or("").to_owned())
                    })
                    .unwrap();
                assert_eq!(before_text, after_text);
            }
        }
        let disk_mutated = matches!(
            op,
            Op::SaveCh1 | Op::SaveCh2 | Op::ExternalWrite | Op::ReloadCh1 | Op::UndoRestore
        );
        self.assert_invariants(disk_mutated);
    }

    fn assert_invariants(&self, verify_reopen: bool) {
        let expected_line = if self.active_b {
            HUMAN_LINE_B
        } else {
            HUMAN_LINE_A
        };
        let (is_dirty, has_conflict, mem_text, meta) = self
            .core
            .read_session(Some(self.sid), |ws, m| {
                Ok((
                    ws.is_dirty(CH1),
                    ws.has_pending_conflict(CH1),
                    ws.text(CH1).unwrap_or("").to_owned(),
                    m,
                ))
            })
            .unwrap();
        let disk_text = fs::read_to_string(self.root().join(CH1)).unwrap();
        let unnotified_diff = self.known_disk_ch1.as_deref() != Some(disk_text.as_str());

        // 1. 状態別テキスト正本整合
        if !is_dirty && !has_conflict && !unnotified_diff {
            assert_eq!(mem_text, disk_text, "clean 状態でメモリとディスクが不一致");
            if verify_reopen {
                let reopened = Workspace::open(self.root()).unwrap();
                assert_eq!(
                    reopened.text(CH1).unwrap(),
                    mem_text,
                    "clean 状態の再オープン解析が不一致"
                );
            }
        }

        // 2. 人間行（本文＋行 ID の対応）不変性
        assert!(mem_text.lines().any(|l| l == expected_line));
        assert!(disk_text.lines().any(|l| l == expected_line));

        // 4. 排他フェンス（auto と batch が同一 root で共存しない）
        assert!(
            !(self.core.active_auto().unwrap().is_some()
                && self.core.active_batch().unwrap().is_some())
        );

        // 5. 単調版
        assert!(meta.disk_revision >= self.last_disk_rev);
        assert!(meta.buffer_revision >= self.last_buf_rev);
    }
}

#[test]
fn bfs_exhaustive_interleaving_preserves_all_six_invariants() {
    let started = Instant::now();
    let roots = FastTempWorkspace::new("bfs");

    let mut visited: HashSet<CanonicalState> = HashSet::new();
    let mut queue: VecDeque<(Vec<Op>, CanonicalState)> = VecDeque::new();

    let init = ExhaustiveRunner::new(&roots, true);
    init.assert_invariants(true);
    let init_key = init.canonical();
    visited.insert(init_key);
    queue.push_back((Vec::new(), init_key));

    let max_depth = 3;
    let mut transitions = 0usize;

    while let Some((path, parent_key)) = queue.pop_front() {
        if path.len() >= max_depth {
            continue;
        }
        let path_uses_b = path.contains(&Op::SwitchProject);
        for op in Op::ALL {
            if !parent_key.op_applicable(op) {
                continue;
            }
            let uses_b = path_uses_b || op == Op::SwitchProject;
            let mut runner = ExhaustiveRunner::new(&roots, uses_b);
            for &p in &path {
                runner.apply(p);
            }
            runner.apply(op);
            transitions += 1;

            let key = runner.canonical();
            if visited.insert(key) {
                let mut next = path.clone();
                next.push(op);
                queue.push_back((next, key));
            }
        }
    }

    let elapsed = started.elapsed();
    assert!(
        visited.len() >= 90 && transitions >= 600,
        "探索状態数が不足しています: states={}, transitions={transitions}",
        visited.len()
    );
    assert!(
        elapsed.as_secs() < 15,
        "BFS 探索が時間予算を超過しました: {:?} (states={}, transitions={transitions})",
        elapsed,
        visited.len()
    );
}

#[test]
fn minimal_targeted_interleaving_sequences_for_phase6_7_regressions() {
    let roots = FastTempWorkspace::new("targeted");

    // 0. 有効な SCN シーン解析＋初回保存で行 ID 付与＋スタブへの AI 下書き挿入成功を検証
    {
        let r = ExhaustiveRunner::new(&roots, false);
        let rec = r
            .core
            .save_story_file(Some(r.sid), CH1, INIT_A_CH1, Some(INIT_A_CH1))
            .unwrap();
        let saved_text = match rec.payload.outcome {
            SaveOutcome::Saved(s) => {
                assert!(!s.assigned.is_empty(), "未採番行に行 ID が付与されるべき");
                s.text
            }
            SaveOutcome::Conflict { .. } => panic!("unexpected conflict"),
        };
        let draft_rec = r
            .core
            .edit_session(
                EditRequest::required(
                    Some(r.sid),
                    EditScope::Story {
                        file: Some(CH1.to_owned()),
                    },
                ),
                |ws, generator| {
                    let w = ws
                        .write_draft(
                            CH1,
                            "stub1",
                            &["AIが書いた下書き行。".to_owned()],
                            "draft",
                            "dst-model",
                            Some(&saved_text),
                            generator,
                        )
                        .map_err(|e| e.to_string())?;
                    Ok(EditOutcome::both(w, vec![CH1.to_owned()]))
                },
            )
            .unwrap();
        assert!(draft_rec.payload.saved.is_some());
        assert!(!draft_rec.payload.ids.is_empty());
    }

    // 1. A -> B -> A Undo の後に古いチケット（A の disk_revision）が拒否される
    {
        let mut r = ExhaustiveRunner::new(&roots, true);
        r.apply(Op::BeginTicket);
        r.apply(Op::EditV1);
        r.apply(Op::SaveCh1);
        r.apply(Op::UndoRestore);
        assert_eq!(
            fs::read_to_string(r.root().join(CH1)).unwrap(),
            INIT_A_CH1,
            "Undo で A の本文へ完全復元されるべき"
        );
        r.apply(Op::CommitTicket);
    }

    // 2. 編集中に外部変更（通知あり・通知なし双方）-> 保存は Conflict で外部バイトを無傷保持 -> KeepMine 後に保存成功
    {
        let mut r = ExhaustiveRunner::new(&roots, true);
        r.apply(Op::EditV1);
        r.apply(Op::ExternalWrite);
        r.apply(Op::SaveCh1);
        let (has_conflict, buf) = r
            .core
            .read_session(Some(r.sid), |ws, _| {
                Ok((
                    ws.has_pending_conflict(CH1),
                    ws.text(CH1).unwrap().to_owned(),
                ))
            })
            .unwrap();
        assert!(has_conflict, "競合状態が維持されているべき");
        assert!(buf.contains("編集案1"));
        assert!(
            fs::read_to_string(r.root().join(CH1))
                .unwrap()
                .contains("外部ツール更新"),
            "競合保存で外部ディスク内容が壊れてはならない"
        );
        r.apply(Op::KeepMine);
        r.apply(Op::SaveCh1);
        let disk = fs::read_to_string(r.root().join(CH1)).unwrap();
        assert!(disk.contains("編集案1"));
    }

    // 2b. 未通知の外部変更に対しても保存 CAS が必ず Conflict で外部バイトを守る
    {
        let mut r = ExhaustiveRunner::new(&roots, false);
        r.apply(Op::EditV1);
        r.apply(Op::ExternalWriteUnnotified);
        r.apply(Op::SaveCh1);
        assert!(
            fs::read_to_string(r.root().join(CH1))
                .unwrap()
                .contains("外部ツール更新")
        );
    }

    // 3. AutoLease 解放後の保存成功・非対象章 CH2 の Undo 許可・作品切替後の旧トークン/プラン拒否
    {
        let mut r = ExhaustiveRunner::new(&roots, true);
        // CH2 を保存して Undo 差分を作る
        let ch2_edited = "# 第二章\n\n## 次章 #next\n次章の人間行。 ^hu02\n追記。\n";
        let ch2_saved = r
            .core
            .save_story_file(Some(r.sid), CH2, ch2_edited, Some(INIT_A_CH2))
            .unwrap();
        let ch2_after = match ch2_saved.payload.outcome {
            SaveOutcome::Saved(s) => s.text,
            SaveOutcome::Conflict { .. } => panic!("unexpected conflict"),
        };

        // CH1 で非ブランチ AutoLease 中：CH1 保存は拒否、別章 CH2 の Undo は許可
        r.apply(Op::BeginAuto);
        r.apply(Op::SaveCh1);
        let ch2_change = FileChange {
            path: CH2.to_owned(),
            before: Some(INIT_A_CH2.to_owned()),
            after: Some(ch2_after),
        };
        let core = &r.core;
        core.edit_session(
            EditRequest::required(Some(r.sid), EditScope::System),
            |ws, _| {
                core.refuse_during_auto(ws.root(), Some(CH2))?;
                let written = ws
                    .restore_files(std::slice::from_ref(&ch2_change))
                    .map_err(|e| e.to_string())?;
                Ok(EditOutcome::both(written, vec![CH2.to_owned()]))
            },
        )
        .expect("非ブランチ自律中は非対象章 CH2 の Undo を許可するべき");

        // 解放後は CH1 保存が再び通る
        r.apply(Op::FinishAuto);
        r.apply(Op::EditV1);
        r.apply(Op::SaveCh1);

        // プラン＋実制作 Undo トークン＋LongTicket を作って作品切替すると全破棄
        let project = r
            .core
            .read_session(Some(r.sid), |ws, _| Ok(ws.project().clone()))
            .unwrap();
        r.core
            .insert_batch_plan(
                "p-switch".to_owned(),
                PreparedBatchPlan {
                    created_seq: next_prepared_seq(),
                    session_id: r.sid,
                    root: r.root().to_owned(),
                    owner: "main".to_owned(),
                    project,
                    sources: ai::ContextSources::default(),
                    workspace_fingerprint: "fp".to_owned(),
                    non_summary_sources_fingerprint: "src".to_owned(),
                    plan: ai::BatchPlan {
                        plan_id: "p-switch".to_owned(),
                        batch_id: "b-switch".to_owned(),
                        expected_checkpoint_revision: None,
                        scope: ai::BatchScope::Project,
                        task_ids: vec![],
                        options: ai::BatchOptions::default(),
                        resuming_batch_id: None,
                        tasks: vec![],
                        jobs: vec![],
                        total_jobs: 0,
                        run_jobs: 0,
                        reused_jobs: 0,
                        skipped_fresh_jobs: 0,
                        cloud_confirm_tokens: vec![],
                    },
                    existing_checkpoint: None,
                },
            )
            .unwrap();
        let undo_tok = r
            .core
            .register_production_undo(
                r.sid,
                r.root().to_owned(),
                FileChange {
                    path: "notes/comments.yaml".to_owned(),
                    before: None,
                    after: Some("x".to_owned()),
                },
                vec![],
            )
            .unwrap();
        r.apply(Op::BeginTicket);
        r.apply(Op::SwitchProject);
        r.apply(Op::StaleSessionBuffer);
        r.apply(Op::CommitTicket);
        assert!(r.core.take_batch_plan_if("p-switch", |_| Ok(())).is_err());
        assert!(!r.core.has_production_undo_token(&undo_tok));
    }
}
