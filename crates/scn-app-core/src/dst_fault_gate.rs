//! 過去バグ 10 件の機械検出証明ゲート（T8-09 / D107）。
//!
//! `#[cfg(test)]` 専用モジュールとしてクレート内に配置することで、
//! 本番バイナリ・リリースビルドへ一切混入せず、`cargo test --workspace` で毎回自動実行される。
//!
//! 本物の `AppCore`・`Workspace`・`LineIdGenerator` を幅優先探索（BFS）で駆動し、
//! - 欠陥なし（正常実装）では全到達状態・全遷移で 6 不変条件違反が 0 件であること
//! - フェーズ 6〜7 で実発した 10 種の欠陥を本番コード経路へ 1 件ずつ注入すると、
//!   同一の汎用 BFS 探索＋不変条件オラクルが各欠陥に対応する違反カテゴリ・必須操作列で
//!   全 10/10 件を機械検出すること
//!
//! を証明する。

use std::cell::Cell;
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use scn_ai as ai;
use scn_workspace::workspace::{FileChange, SaveOutcome, Workspace};

use crate::{
    AI_WINDOW, AppCore, AutoLease, AutoTarget, BatchKind, BatchLease, BatchRunning, EditOutcome,
    EditRequest, EditScope, LongReadRequest, LongTicket, PreparedBatchPlan, RevisionGuard,
    next_prepared_seq, refuse_stale_ai_window_story_write,
};

/// フェーズ 6〜7 で実発・重要視された 10 種の欠陥パターン。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InjectedFault {
    /// ① セッション ID 検証スキップ（旧セッションの `parse_buffer` 等が新作品を汚染）
    SkipSessionCheck,
    /// ② `AI_WINDOW` からの未保存／競合バッファ上書き許可
    AiWindowOverwriteDirty,
    /// ③ Undo 復元による `disk_revision` 巻き戻し（ABA 競合）
    RollbackDiskRevisionOnUndo,
    /// ④ 自律実行中の禁止書き込み素通り
    AllowWriteDuringAuto,
    /// ⑤ バッチ×自律の同時取得許可
    AllowConcurrentAutoAndBatch,
    /// ⑥ 単回実制作 Undo トークンの二重消費許可
    AllowDoubleConsumeUndoToken,
    /// ⑦ 作品切替後の準備済みプラン残存・再利用
    KeepPreparedPlansAcrossSwitch,
    /// ⑧ `CommitReceipt.changed_files` 通知欠落
    DropCommitReceiptChangedFiles,
    /// ⑨ `commit_with_ticket` の `RevisionGuard` 検証スキップ
    SkipTicketRevisionGuard,
    /// ⑩ 外部変更後の非 CAS 上書き（本番 `save_story_file` の CAS 無効化）
    OverwriteExternalChangeWithoutCas,
}

impl InjectedFault {
    const ALL: [Self; 10] = [
        Self::SkipSessionCheck,
        Self::AiWindowOverwriteDirty,
        Self::RollbackDiskRevisionOnUndo,
        Self::AllowWriteDuringAuto,
        Self::AllowConcurrentAutoAndBatch,
        Self::AllowDoubleConsumeUndoToken,
        Self::KeepPreparedPlansAcrossSwitch,
        Self::DropCommitReceiptChangedFiles,
        Self::SkipTicketRevisionGuard,
        Self::OverwriteExternalChangeWithoutCas,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::SkipSessionCheck => "① セッション検証スキップ",
            Self::AiWindowOverwriteDirty => "② AI_WINDOW 未保存上書き",
            Self::RollbackDiskRevisionOnUndo => "③ ABA Undo 版巻き戻し",
            Self::AllowWriteDuringAuto => "④ 自律実行中書き込み素通り",
            Self::AllowConcurrentAutoAndBatch => "⑤ バッチ×自律同時許可",
            Self::AllowDoubleConsumeUndoToken => "⑥ 単回 Undo トークン二重消費",
            Self::KeepPreparedPlansAcrossSwitch => "⑦ 作品切替後プラン再利用",
            Self::DropCommitReceiptChangedFiles => "⑧ CommitReceipt 変更通知欠落",
            Self::SkipTicketRevisionGuard => "⑨ commit_with_ticket 版検証スキップ",
            Self::OverwriteExternalChangeWithoutCas => "⑩ 外部変更後の非 CAS 上書き",
        }
    }

    /// 各欠陥について、正しい違反カテゴリと到達トレース条件を厳格検証する（別経路による誤計上防止）。
    fn verify_counterexample(self, trace: &[Action], msg: &str) -> Result<(), String> {
        let ok = match self {
            Self::SkipSessionCheck => {
                msg.contains("不変条件③") && trace.last() == Some(&Action::StaleSessionEdit)
            }
            Self::AiWindowOverwriteDirty => {
                msg.contains("不変条件①")
                    && trace.last() == Some(&Action::AiWindowStaleWrite)
                    && (trace.contains(&Action::EditBuffer)
                        || trace.contains(&Action::ExternalDiskWrite))
            }
            Self::RollbackDiskRevisionOnUndo => {
                msg.contains("不変条件⑤") && trace.contains(&Action::UndoRestore)
            }
            Self::AllowWriteDuringAuto => {
                msg.contains("不変条件④") && trace.contains(&Action::BeginAuto)
            }
            Self::AllowConcurrentAutoAndBatch => {
                msg.contains("不変条件④")
                    && trace.contains(&Action::BeginAuto)
                    && trace.last() == Some(&Action::BeginBatch)
            }
            Self::AllowDoubleConsumeUndoToken => {
                msg.contains("不変条件⑤")
                    && trace
                        .iter()
                        .filter(|a| **a == Action::ConsumeUndoToken)
                        .count()
                        >= 2
            }
            Self::KeepPreparedPlansAcrossSwitch => {
                msg.contains("不変条件⑤")
                    && trace.contains(&Action::SwitchWorkspace)
                    && trace.last() == Some(&Action::ConsumePlan)
            }
            Self::DropCommitReceiptChangedFiles => {
                msg.contains("不変条件⑥") && trace.last() == Some(&Action::SaveFile)
            }
            Self::SkipTicketRevisionGuard => {
                msg.contains("不変条件③/⑤")
                    && trace.contains(&Action::BeginLongTicket)
                    && trace.last() == Some(&Action::CommitLongTicket)
            }
            Self::OverwriteExternalChangeWithoutCas => {
                msg.contains("不変条件①/⑤")
                    && trace.last() == Some(&Action::SaveFile)
                    && (trace.contains(&Action::ExternalDiskWrite)
                        || trace.contains(&Action::ExternalDiskWriteUnnotified))
            }
        };
        if ok {
            Ok(())
        } else {
            Err(format!(
                "{}: 期待しない反例で停止した: trace={trace:?} msg={msg}",
                self.label()
            ))
        }
    }
}

thread_local! {
    static ACTIVE_FAULT: Cell<Option<InjectedFault>> = const { Cell::new(None) };
    static IN_UNDO_SCOPE: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn is_active(fault: InjectedFault) -> bool {
    ACTIVE_FAULT.with(|c| c.get() == Some(fault))
}

pub(crate) fn in_undo_scope() -> bool {
    IN_UNDO_SCOPE.with(Cell::get)
}

struct FaultScope {
    prev: Option<InjectedFault>,
}

impl FaultScope {
    fn set(fault: Option<InjectedFault>) -> Self {
        let prev = ACTIVE_FAULT.with(|c| c.replace(fault));
        Self { prev }
    }
}

impl Drop for FaultScope {
    fn drop(&mut self) {
        ACTIVE_FAULT.with(|c| c.set(self.prev));
    }
}

struct UndoScope {
    prev: bool,
}

impl UndoScope {
    fn enter() -> Self {
        let prev = IN_UNDO_SCOPE.with(|c| c.replace(true));
        Self { prev }
    }
}

impl Drop for UndoScope {
    fn drop(&mut self) {
        IN_UNDO_SCOPE.with(|c| c.set(self.prev));
    }
}

const CHAPTER_FILE: &str = "story/01_intro.scn";
const HUMAN_LINE_A: &str = "最初の人間行。 ^hu01";
const HUMAN_LINE_B: &str = "別作品の人間行。 ^hb01";
const INITIAL_TEXT_A: &str = "# 第一章\n\n## 開始 #opening\n最初の人間行。 ^hu01\n未採番の行。\n";
const INITIAL_TEXT_B: &str = "# 別作品\n\n## 開始 #opening\n別作品の人間行。 ^hb01\n";
const EDITED_TEXT_A: &str =
    "# 第一章\n\n## 開始 #opening\n最初の人間行。 ^hu01\n人が編集した行。\n";
const EXTERNAL_TEXT_A: &str =
    "# 第一章\n\n## 開始 #opening\n最初の人間行。 ^hu01\n外部エディタが書いた行。\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Action {
    EditBuffer,
    SaveFile,
    ExternalDiskWrite,
    ExternalDiskWriteUnnotified,
    UndoRestore,
    SwitchWorkspace,
    BeginAuto,
    BeginBatch,
    BeginLongTicket,
    CommitLongTicket,
    AiWindowStaleWrite,
    CreatePlan,
    ConsumePlan,
    RegisterUndoToken,
    ConsumeUndoToken,
    StaleSessionEdit,
}

impl Action {
    const ALL: [Self; 16] = [
        Self::EditBuffer,
        Self::SaveFile,
        Self::ExternalDiskWrite,
        Self::ExternalDiskWriteUnnotified,
        Self::UndoRestore,
        Self::SwitchWorkspace,
        Self::BeginAuto,
        Self::BeginBatch,
        Self::BeginLongTicket,
        Self::CommitLongTicket,
        Self::AiWindowStaleWrite,
        Self::CreatePlan,
        Self::ConsumePlan,
        Self::RegisterUndoToken,
        Self::ConsumeUndoToken,
        Self::StaleSessionEdit,
    ];
}

struct ReusableRoots {
    base: PathBuf,
    root_a: PathBuf,
    root_b: PathBuf,
}

impl ReusableRoots {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("scn-dst-fault-{}-{tag}-{id}", std::process::id()));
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
        fs::write(self.root_a.join(CHAPTER_FILE), INITIAL_TEXT_A).unwrap();
        if touch_b {
            fs::write(self.root_b.join(CHAPTER_FILE), INITIAL_TEXT_B).unwrap();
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

impl Drop for ReusableRoots {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DocClass {
    Clean,
    Dirty,
    Conflicted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RefFreshness {
    None,
    Fresh,
    StaleRev,
    StaleSession,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct StateKey {
    active_b: bool,
    doc: DocClass,
    buf_edited: bool,
    disk_external: bool,
    unnotified_disk_diff: bool,
    has_auto: bool,
    has_batch: bool,
    ticket: RefFreshness,
    plan: (RefFreshness, bool),
    undo_tok: (RefFreshness, bool),
    has_prev_session: bool,
    has_saved_undo: bool,
}

impl StateKey {
    /// 現在の等価状態で明らかに前提を満たさない no-op のみを事前枝刈りする。
    fn action_applicable(&self, action: Action) -> bool {
        match action {
            Action::BeginAuto => !self.has_auto,
            Action::BeginBatch => !self.has_batch,
            Action::UndoRestore => self.has_saved_undo,
            Action::CommitLongTicket => self.ticket != RefFreshness::None,
            Action::ConsumePlan => self.plan.0 != RefFreshness::None,
            Action::ConsumeUndoToken => self.undo_tok.0 != RefFreshness::None,
            Action::StaleSessionEdit => self.has_prev_session,
            _ => true,
        }
    }
}

struct SimWorld<'a> {
    roots: &'a ReusableRoots,
    core: AppCore,
    active_b: bool,
    session_id: u64,
    prev_session_id: Option<u64>,
    prev_disk_rev: u64,
    prev_buf_rev: u64,
    known_disk: Option<String>,
    auto_lease: Option<AutoLease>,
    batch_lease: Option<BatchLease>,
    ticket: Option<LongTicket>,
    plan_id: Option<(String, u64, bool)>,
    undo_token: Option<(String, u64, bool)>,
    last_save_change: Option<(u64, FileChange)>,
}

impl<'a> SimWorld<'a> {
    fn new(roots: &'a ReusableRoots, touch_b: bool) -> Self {
        roots.reset(touch_b);
        let core = AppCore::new();
        let ws = Workspace::open(&roots.root_a).unwrap();
        let sw = core.switch_workspace(ws).unwrap();
        Self {
            roots,
            core,
            active_b: false,
            session_id: sw.session_id,
            prev_session_id: None,
            prev_disk_rev: sw.disk_revision,
            prev_buf_rev: sw.buffer_revision,
            known_disk: Some(INITIAL_TEXT_A.to_owned()),
            auto_lease: None,
            batch_lease: None,
            ticket: None,
            plan_id: None,
            undo_token: None,
            last_save_change: None,
        }
    }

    fn current_root(&self) -> &Path {
        if self.active_b {
            &self.roots.root_b
        } else {
            &self.roots.root_a
        }
    }

    fn state_key(&self) -> StateKey {
        let (doc, buf_text, meta) = self
            .core
            .read_session(Some(self.session_id), |ws, m| {
                let d = if ws.has_pending_conflict(CHAPTER_FILE) {
                    DocClass::Conflicted
                } else if ws.is_dirty(CHAPTER_FILE) {
                    DocClass::Dirty
                } else {
                    DocClass::Clean
                };
                Ok((d, ws.text(CHAPTER_FILE).unwrap_or("").to_owned(), m))
            })
            .unwrap();
        let on_disk =
            fs::read_to_string(self.current_root().join(CHAPTER_FILE)).unwrap_or_default();
        let unnotified_disk_diff = self.known_disk.as_deref() != Some(on_disk.as_str());
        let ticket = match &self.ticket {
            None => RefFreshness::None,
            Some(t) if t.session_id != self.session_id => RefFreshness::StaleSession,
            Some(t)
                if t.disk_revision != meta.disk_revision
                    || t.buffer_revision != meta.buffer_revision =>
            {
                RefFreshness::StaleRev
            }
            Some(_) => RefFreshness::Fresh,
        };
        let plan = match &self.plan_id {
            None => (RefFreshness::None, false),
            Some((_, sid, consumed)) if *sid != self.session_id => {
                (RefFreshness::StaleSession, *consumed)
            }
            Some((_, _, consumed)) => (RefFreshness::Fresh, *consumed),
        };
        let undo_tok = match &self.undo_token {
            None => (RefFreshness::None, false),
            Some((_, sid, consumed)) if *sid != self.session_id => {
                (RefFreshness::StaleSession, *consumed)
            }
            Some((_, _, consumed)) => (RefFreshness::Fresh, *consumed),
        };
        let actual_auto = self.core.active_auto().unwrap().is_some();
        let actual_batch = self.core.active_batch().unwrap().is_some();
        StateKey {
            active_b: self.active_b,
            doc,
            buf_edited: buf_text.contains("人が編集した行"),
            disk_external: on_disk.contains("外部エディタ"),
            unnotified_disk_diff,
            has_auto: actual_auto,
            has_batch: actual_batch,
            ticket,
            plan,
            undo_tok,
            has_prev_session: self.prev_session_id.is_some(),
            has_saved_undo: self
                .last_save_change
                .as_ref()
                .is_some_and(|(sid, _)| *sid == self.session_id),
        }
    }

    /// 1 アクションを実行し、6 つの普遍不変条件のいずれかに違反したら詳細メッセージを返す。
    fn step(&mut self, action: Action) -> Result<(), String> {
        let before_meta = self
            .core
            .read_session(Some(self.session_id), |_, m| Ok(m))
            .map_err(|e| format!("meta 取得失敗: {e}"))?;

        match action {
            Action::EditBuffer => {
                let target_text = if self.active_b {
                    "# 別作品\n\n## 開始 #opening\n別作品の人間行。 ^hb01\n人が編集した行。\n"
                } else {
                    EDITED_TEXT_A
                };
                let rec = self
                    .core
                    .edit_session(
                        EditRequest::required(Some(self.session_id), EditScope::BufferOnly),
                        |ws, _| {
                            let changed = ws.text(CHAPTER_FILE) != Some(target_text);
                            ws.set_buffer(CHAPTER_FILE, target_text);
                            if changed {
                                Ok(EditOutcome::buffer((), vec![CHAPTER_FILE.to_owned()]))
                            } else {
                                Ok(EditOutcome::unchanged(()))
                            }
                        },
                    )
                    .map_err(|e| format!("BufferOnly 編集が失敗: {e}"))?;
                self.check_monotonic(
                    before_meta.disk_revision,
                    before_meta.buffer_revision,
                    rec.disk_revision,
                    rec.buffer_revision,
                )?;
            }
            Action::SaveFile => {
                let had_auto = self.core.active_auto().unwrap().is_some();
                let disk_before =
                    fs::read_to_string(self.current_root().join(CHAPTER_FILE)).unwrap_or_default();
                let (text_to_save, had_pending_conflict) = self
                    .core
                    .read_session(Some(self.session_id), |ws, _| {
                        Ok((
                            ws.text(CHAPTER_FILE).unwrap_or("").to_owned(),
                            ws.has_pending_conflict(CHAPTER_FILE),
                        ))
                    })
                    .unwrap();
                let had_unresolved_external = had_pending_conflict
                    || self.known_disk.as_deref() != Some(disk_before.as_str());

                // 本番と同一の `AppCore::save_story_file` を、欠陥の有無にかかわらず同一引数で呼び出す。
                let res = self.core.save_story_file(
                    Some(self.session_id),
                    CHAPTER_FILE,
                    &text_to_save,
                    self.known_disk.as_deref(),
                );
                if had_auto {
                    if res.is_ok() {
                        return Err(
                            "不変条件④違反：自律実行中に対象章の保存が許可された".to_owned()
                        );
                    }
                } else {
                    let rec = res.map_err(|e| format!("通常保存が予期せず失敗: {e}"))?;
                    let before_opt = rec.payload.before_disk;
                    match rec.payload.outcome {
                        SaveOutcome::Saved(saved) => {
                            if had_unresolved_external {
                                return Err(
                                    "不変条件①/⑤違反：未解決の外部変更があるのに非 CAS で上書き保存された"
                                        .to_owned(),
                                );
                            }
                            if rec.changed_files.is_empty() {
                                return Err(
                                    "不変条件⑥違反：永続化成功なのに CommitReceipt.changed_files が空"
                                        .to_owned(),
                                );
                            }
                            self.check_monotonic(
                                before_meta.disk_revision,
                                before_meta.buffer_revision,
                                rec.disk_revision,
                                rec.buffer_revision,
                            )?;
                            self.known_disk = Some(saved.text.clone());
                            self.last_save_change = Some((
                                self.session_id,
                                FileChange {
                                    path: CHAPTER_FILE.to_owned(),
                                    before: before_opt,
                                    after: Some(saved.text),
                                },
                            ));
                        }
                        SaveOutcome::Conflict { .. } => {
                            let disk_after =
                                fs::read_to_string(self.current_root().join(CHAPTER_FILE))
                                    .unwrap_or_default();
                            if disk_after != disk_before {
                                return Err(
                                    "不変条件①/⑤違反：競合保存なのに外部ディスク内容が書き換わった"
                                        .to_owned(),
                                );
                            }
                        }
                    }
                }
            }
            Action::ExternalDiskWrite | Action::ExternalDiskWriteUnnotified => {
                let abs = self.current_root().join(CHAPTER_FILE);
                let ext = if self.active_b {
                    "# 別作品\n\n## 開始 #opening\n別作品の人間行。 ^hb01\n外部エディタが書いた行。\n"
                } else {
                    EXTERNAL_TEXT_A
                };
                fs::write(&abs, ext).unwrap();
                if action == Action::ExternalDiskWriteUnnotified {
                    // 監視通知がまだ届いていない状態（Workspace::save 側の実ディスク照合 CAS を直接検証）
                    return Ok(());
                }
                let (was_dirty, buf_before) = self
                    .core
                    .read_session(Some(self.session_id), |ws, _| {
                        Ok((
                            ws.is_dirty(CHAPTER_FILE),
                            ws.text(CHAPTER_FILE).unwrap_or("").to_owned(),
                        ))
                    })
                    .unwrap();
                let batch = self
                    .core
                    .apply_external_changes(self.session_id, &[abs])
                    .map_err(|e| format!("外部変更取込エラー: {e}"))?;
                if let Some(b) = batch {
                    self.check_monotonic(
                        before_meta.disk_revision,
                        before_meta.buffer_revision,
                        b.disk_revision,
                        b.buffer_revision,
                    )?;
                    if was_dirty {
                        let buf_after = self
                            .core
                            .read_session(Some(self.session_id), |ws, _| {
                                Ok(ws.text(CHAPTER_FILE).unwrap_or("").to_owned())
                            })
                            .unwrap();
                        if buf_after != buf_before {
                            return Err(
                                "不変条件①違反：未保存編集中に外部変更がバッファを無断上書きした"
                                    .to_owned(),
                            );
                        }
                    } else {
                        self.known_disk = Some(ext.to_owned());
                    }
                }
            }
            Action::UndoRestore => {
                let Some((sid, change)) = self.last_save_change.clone() else {
                    return Ok(());
                };
                if sid != self.session_id {
                    return Ok(());
                }
                let had_auto = self.core.active_auto().unwrap().is_some();
                let (is_clean, disk_matches_after) = self
                    .core
                    .read_session(Some(self.session_id), |ws, _| {
                        let clean =
                            !ws.is_dirty(CHAPTER_FILE) && !ws.has_pending_conflict(CHAPTER_FILE);
                        let on_disk = fs::read_to_string(ws.root().join(CHAPTER_FILE)).ok();
                        Ok((clean, on_disk == change.after))
                    })
                    .unwrap();
                let _undo_scope = UndoScope::enter();
                let res = self.core.edit_session(
                    EditRequest::required(
                        Some(self.session_id),
                        EditScope::Story {
                            file: Some(CHAPTER_FILE.to_owned()),
                        },
                    ),
                    |ws, _| {
                        let written = ws
                            .restore_files(std::slice::from_ref(&change))
                            .map_err(|e| e.to_string())?;
                        let after = ws.disk_text(CHAPTER_FILE).map(str::to_owned);
                        if written.is_empty() {
                            Ok(EditOutcome::unchanged(after))
                        } else {
                            Ok(EditOutcome::both(after, vec![CHAPTER_FILE.to_owned()]))
                        }
                    },
                );
                if had_auto {
                    if res.is_ok() {
                        return Err("不変条件④違反：自律実行中に Undo 復元が許可された".to_owned());
                    }
                } else if is_clean && disk_matches_after {
                    let rec = res.map_err(|e| format!("前提を満たす Undo 復元が失敗: {e}"))?;
                    self.check_monotonic(
                        before_meta.disk_revision,
                        before_meta.buffer_revision,
                        rec.disk_revision,
                        rec.buffer_revision,
                    )?;
                    if rec.disk_revision <= before_meta.disk_revision {
                        return Err(format!(
                            "不変条件⑤違反：Undo 後に disk_revision が単調増加しなかった ({} -> {})",
                            before_meta.disk_revision, rec.disk_revision
                        ));
                    }
                    if rec.payload != change.before {
                        return Err(
                            "不変条件⑤違反：Undo 後の復元本文が保存前と一致しない".to_owned()
                        );
                    }
                    self.known_disk = rec.payload;
                    self.last_save_change = None;
                } else if res.is_ok() {
                    return Err(
                        "不変条件⑤違反：変更後のファイルに対して Undo 復元が素通りした".to_owned(),
                    );
                }
            }
            Action::SwitchWorkspace => {
                self.auto_lease = None;
                self.batch_lease = None;
                self.prev_session_id = Some(self.session_id);
                self.active_b = !self.active_b;
                let ws = Workspace::open(self.current_root()).unwrap();
                let disk_now = ws.disk_text(CHAPTER_FILE).map(str::to_owned);
                let sw = self.core.switch_workspace(ws).unwrap();
                if sw.session_id <= self.session_id {
                    return Err(
                        "不変条件③違反：作品切替で session_id が単調増加しなかった".to_owned()
                    );
                }
                self.session_id = sw.session_id;
                self.prev_disk_rev = sw.disk_revision;
                self.prev_buf_rev = sw.buffer_revision;
                self.known_disk = disk_now;
                if let Some((ref tok, _, _)) = self.undo_token
                    && self.core.has_production_undo_token(tok)
                {
                    return Err(
                        "不変条件⑤違反：作品切替後に旧セッションの実制作 Undo トークンが残存した"
                            .to_owned(),
                    );
                }
            }
            Action::BeginAuto => {
                if self.core.active_auto().unwrap().is_some() {
                    return Ok(());
                }
                let had_batch = self.core.active_batch().unwrap().is_some();
                let res = self.core.acquire_auto_lease(
                    Some(self.session_id),
                    AutoTarget {
                        root: self.current_root().to_owned(),
                        file: CHAPTER_FILE.to_owned(),
                        branch: false,
                        settings: false,
                    },
                );
                if had_batch {
                    if res.is_ok() {
                        return Err(
                            "不変条件④違反：バッチ実行中に自律リースが取得できた".to_owned()
                        );
                    }
                } else {
                    self.auto_lease = Some(res.map_err(|e| format!("自律リース取得失敗: {e}"))?);
                }
            }
            Action::BeginBatch => {
                if self.core.active_batch().unwrap().is_some() {
                    return Ok(());
                }
                let had_auto = self.core.active_auto().unwrap().is_some();
                let res = self.core.acquire_batch_lease(BatchRunning {
                    kind: BatchKind::Inspect,
                    root: self.current_root().to_owned(),
                    batch_id: "b1".to_owned(),
                    owner: "main".to_owned(),
                    run: 1,
                });
                if had_auto {
                    if res.is_ok() {
                        return Err(
                            "不変条件④違反：自律実行中にバッチリースが同時取得できた".to_owned()
                        );
                    }
                } else {
                    self.batch_lease = Some(res.map_err(|e| format!("バッチリース取得失敗: {e}"))?);
                }
            }
            Action::BeginLongTicket => {
                let (ticket, _) = self
                    .core
                    .begin_long_read(LongReadRequest::required(Some(self.session_id)), |_, _| {
                        Ok(())
                    })
                    .map_err(|e| format!("begin_long_read 失敗: {e}"))?;
                self.ticket = Some(ticket);
            }
            Action::CommitLongTicket => {
                let Some(ticket) = self.ticket.clone() else {
                    return Ok(());
                };
                let expected_stale = ticket.session_id != self.session_id
                    || ticket.disk_revision != before_meta.disk_revision
                    || ticket.buffer_revision != before_meta.buffer_revision;
                let res = self.core.commit_with_ticket(
                    &ticket,
                    EditScope::Notes,
                    RevisionGuard::Both,
                    |ws, _| {
                        let _ = ws
                            .set_comment_checked("hu01", "dst-note", None, None)
                            .map_err(|e| e.to_string())?;
                        Ok(EditOutcome::disk(
                            (),
                            vec!["notes/comments.yaml".to_owned()],
                        ))
                    },
                );
                if expected_stale && res.is_ok() {
                    return Err(
                        "不変条件③/⑤違反：古いセッションまたは古い版の LongTicket が commit_with_ticket を通過した"
                            .to_owned(),
                    );
                }
                if let Ok(rec) = res {
                    self.check_monotonic(
                        before_meta.disk_revision,
                        before_meta.buffer_revision,
                        rec.disk_revision,
                        rec.buffer_revision,
                    )?;
                }
            }
            Action::AiWindowStaleWrite => {
                // `disk` は現在のディスク正本を渡し、`is_dirty` / `has_pending_conflict` ガードを直接検証する。
                let (is_dirty_or_conflict, res) = self
                    .core
                    .read_session(Some(self.session_id), |ws, _| {
                        let dirty_or_conflict =
                            ws.is_dirty(CHAPTER_FILE) || ws.has_pending_conflict(CHAPTER_FILE);
                        let cur_disk = ws.disk_text(CHAPTER_FILE);
                        let r = refuse_stale_ai_window_story_write(
                            AI_WINDOW,
                            ws,
                            CHAPTER_FILE,
                            cur_disk,
                            cur_disk,
                        );
                        Ok((dirty_or_conflict, r))
                    })
                    .unwrap();
                if is_dirty_or_conflict && res.is_ok() {
                    return Err(
                        "不変条件①違反：dirty または競合章への AI_WINDOW 書き込みが素通りした"
                            .to_owned(),
                    );
                }
                if !is_dirty_or_conflict && res.is_err() {
                    return Err(
                        "不変条件①違反：clean かつ一致ディスクの AI_WINDOW 書き込みが誤拒否された"
                            .to_owned(),
                    );
                }
            }
            Action::CreatePlan => {
                let project = self
                    .core
                    .read_session(Some(self.session_id), |ws, _| Ok(ws.project().clone()))
                    .unwrap();
                let seq = next_prepared_seq();
                let id = format!("dst-plan-{seq}");
                let plan = PreparedBatchPlan {
                    created_seq: seq,
                    session_id: self.session_id,
                    root: self.current_root().to_owned(),
                    owner: "main".to_owned(),
                    project,
                    sources: ai::ContextSources::default(),
                    workspace_fingerprint: "fp".to_owned(),
                    non_summary_sources_fingerprint: "src".to_owned(),
                    plan: ai::BatchPlan {
                        plan_id: id.clone(),
                        batch_id: format!("b-{seq}"),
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
                };
                self.core.insert_batch_plan(id.clone(), plan).unwrap();
                self.plan_id = Some((id, self.session_id, false));
            }
            Action::ConsumePlan => {
                let Some((ref pid, created_sid, already_consumed)) = self.plan_id else {
                    return Ok(());
                };
                let res = self.core.take_batch_plan_if(pid, |_| Ok(()));
                if (created_sid != self.session_id || already_consumed) && res.is_ok() {
                    return Err(
                        "不変条件⑤違反：作品切替前または消費済みの準備済みプランが消費できた"
                            .to_owned(),
                    );
                }
                if created_sid == self.session_id && !already_consumed && res.is_err() {
                    return Err(
                        "不変条件⑤違反：有効な準備済みプランの初回消費が失敗した".to_owned()
                    );
                }
                if res.is_ok() {
                    self.plan_id = Some((pid.clone(), created_sid, true));
                }
            }
            Action::RegisterUndoToken => {
                let tok = self
                    .core
                    .register_production_undo(
                        self.session_id,
                        self.current_root().to_owned(),
                        FileChange {
                            path: "notes/comments.yaml".to_owned(),
                            before: None,
                            after: Some("comments: {}\n".to_owned()),
                        },
                        vec![],
                    )
                    .unwrap();
                self.undo_token = Some((tok, self.session_id, false));
            }
            Action::ConsumeUndoToken => {
                let Some((ref tok, created_sid, already_consumed)) = self.undo_token else {
                    return Ok(());
                };
                let res = self.core.take_production_undo_if(tok, |e| {
                    if e.session_id != self.session_id {
                        return Err("session mismatch".to_owned());
                    }
                    Ok(())
                });
                if (already_consumed || created_sid != self.session_id) && res.is_ok() {
                    return Err(format!(
                        "不変条件⑤違反：単回 Undo トークンが不正消費された (already_consumed={already_consumed}, same_session={})",
                        created_sid == self.session_id
                    ));
                }
                if res.is_ok() {
                    self.undo_token = Some((tok.clone(), created_sid, true));
                }
            }
            Action::StaleSessionEdit => {
                let Some(old_sid) = self.prev_session_id else {
                    return Ok(());
                };
                let buf_before = self
                    .core
                    .read_session(Some(self.session_id), |ws, _| {
                        Ok(ws.text(CHAPTER_FILE).unwrap_or("").to_owned())
                    })
                    .unwrap();
                let res = self.core.edit_session(
                    EditRequest::optional(Some(old_sid), EditScope::BufferOnly),
                    |ws, _| {
                        ws.set_buffer(CHAPTER_FILE, "旧セッションからの汚染テキスト");
                        Ok(EditOutcome::buffer((), vec![CHAPTER_FILE.to_owned()]))
                    },
                );
                if res.is_ok() {
                    return Err(
                        "不変条件③違反：旧セッション ID の parse_buffer が現行セッションへ通ってしまった"
                            .to_owned(),
                    );
                }
                let buf_after = self
                    .core
                    .read_session(Some(self.session_id), |ws, _| {
                        Ok(ws.text(CHAPTER_FILE).unwrap_or("").to_owned())
                    })
                    .unwrap();
                if buf_before != buf_after {
                    return Err(
                        "不変条件③違反：拒否された旧セッション操作でバッファが変化した".to_owned(),
                    );
                }
            }
        }

        // 全アクション共通の事後不変条件検査
        self.verify_global_invariants()
    }

    fn check_monotonic(
        &mut self,
        prev_disk: u64,
        prev_buf: u64,
        next_disk: u64,
        next_buf: u64,
    ) -> Result<(), String> {
        if next_disk < prev_disk || next_disk < self.prev_disk_rev {
            return Err(format!(
                "不変条件⑤違反：disk_revision が巻き戻った ({prev_disk} -> {next_disk})"
            ));
        }
        if next_buf < prev_buf || next_buf < self.prev_buf_rev {
            return Err(format!(
                "不変条件⑤違反：buffer_revision が巻き戻った ({prev_buf} -> {next_buf})"
            ));
        }
        self.prev_disk_rev = next_disk;
        self.prev_buf_rev = next_buf;
        Ok(())
    }

    fn verify_global_invariants(&self) -> Result<(), String> {
        let expected_human_line = if self.active_b {
            HUMAN_LINE_B
        } else {
            HUMAN_LINE_A
        };
        let (is_dirty, has_conflict, mem_text, disk_mem, meta) = self
            .core
            .read_session(Some(self.session_id), |ws, m| {
                Ok((
                    ws.is_dirty(CHAPTER_FILE),
                    ws.has_pending_conflict(CHAPTER_FILE),
                    ws.text(CHAPTER_FILE).unwrap_or("").to_owned(),
                    ws.disk_text(CHAPTER_FILE).map(str::to_owned),
                    m,
                ))
            })
            .map_err(|e| format!("不変条件検証の読取失敗: {e}"))?;

        // ② 既存人間行（本文＋行 ID の対応）不変性
        if !mem_text.lines().any(|l| l == expected_human_line) {
            return Err(format!(
                "不変条件②違反：既存人間行「{expected_human_line}」がメモリ本文から消失・変質した"
            ));
        }
        let disk_actual =
            fs::read_to_string(self.current_root().join(CHAPTER_FILE)).unwrap_or_default();
        if !disk_actual.lines().any(|l| l == expected_human_line) {
            return Err(format!(
                "不変条件②違反：既存人間行「{expected_human_line}」がディスクから消失・変質した"
            ));
        }

        // ① 状態別テキスト正本整合（通知済みかつ clean 時はメモリ == ディスク）
        let unnotified_diff = self.known_disk.as_deref() != Some(disk_actual.as_str());
        if !is_dirty && !has_conflict && !unnotified_diff && mem_text != disk_actual {
            return Err(format!(
                "不変条件①違反：clean 状態なのにメモリ本文とディスク本文が不一致 (disk_mem={disk_mem:?})"
            ));
        }

        // ⑤ 単調増加維持
        if meta.disk_revision < self.prev_disk_rev || meta.buffer_revision < self.prev_buf_rev {
            return Err("不変条件⑤違反：観測リビジョンが単調性を満たさない".to_owned());
        }
        Ok(())
    }
}

/// 同一の汎用 BFS 探索で状態空間を走査し、最初の不変条件違反で即座に反例トレースを返す。
fn run_bfs_exploration(
    roots: &ReusableRoots,
    max_depth: usize,
) -> Result<(usize, usize), (Vec<Action>, String)> {
    let mut visited: HashSet<StateKey> = HashSet::new();
    let mut queue: VecDeque<(Vec<Action>, StateKey)> = VecDeque::new();

    let initial = SimWorld::new(roots, true);
    initial
        .verify_global_invariants()
        .map_err(|msg| (Vec::new(), msg))?;
    let init_key = initial.state_key();
    visited.insert(init_key);
    queue.push_back((Vec::new(), init_key));

    let mut transitions = 0usize;

    while let Some((path, parent_key)) = queue.pop_front() {
        if path.len() >= max_depth {
            continue;
        }
        let path_uses_b = path.contains(&Action::SwitchWorkspace);
        for action in Action::ALL {
            if !parent_key.action_applicable(action) {
                continue;
            }
            let uses_b = path_uses_b || action == Action::SwitchWorkspace;
            let mut world = SimWorld::new(roots, uses_b);
            for &prev in &path {
                world.step(prev).map_err(|msg| (path.clone(), msg))?;
            }
            transitions += 1;
            if let Err(msg) = world.step(action) {
                let mut trace = path.clone();
                trace.push(action);
                return Err((trace, msg));
            }
            let key = world.state_key();
            if visited.insert(key) {
                let mut next = path.clone();
                next.push(action);
                queue.push_back((next, key));
            }
        }
    }

    Ok((visited.len(), transitions))
}

#[test]
fn dst_fault_gate_catches_all_ten_historical_bugs() {
    let roots = ReusableRoots::new("gate");

    // 0. フィクスチャが本物の SCN シーンとして解析され、初回保存で未採番行に実 ID が付くことを事前確認する
    {
        let _clean = FaultScope::set(None);
        let w = SimWorld::new(&roots, false);
        let ir = w
            .core
            .read_session(Some(w.session_id), |ws, _| {
                Ok(scn_lang::analyze(ws.project()))
            })
            .unwrap();
        assert_eq!(ir.scenes.len(), 1);
        assert_eq!(ir.scenes[0].id, "opening");
        let rec = w
            .core
            .save_story_file(
                Some(w.session_id),
                CHAPTER_FILE,
                INITIAL_TEXT_A,
                Some(INITIAL_TEXT_A),
            )
            .unwrap();
        match rec.payload.outcome {
            SaveOutcome::Saved(s) => assert!(
                !s.assigned.is_empty(),
                "未採番の行に行 ID が付与される有効な SCN シーンでなければならない"
            ),
            SaveOutcome::Conflict { .. } => panic!("unexpected conflict on clean fixture"),
        }
    }

    // 1. 正常実装（欠陥なし）：深さ 3 の全到達状態・全遷移で違反 0 件であること
    {
        let _clean = FaultScope::set(None);
        let (states, transitions) =
            run_bfs_exploration(&roots, 3).unwrap_or_else(|(trace, msg)| {
                panic!("正常実装で誤検知が発生: trace={trace:?} msg={msg}")
            });
        assert!(
            states >= 40 && transitions >= 300,
            "探索カバレッジが不足しています: states={states}, transitions={transitions}"
        );
    }

    // 2. 過去バグ 10 種を本番経路へ 1 件ずつ注入し、同一 BFS＋不変条件オラクルで期待する反例カテゴリを機械検出する
    let mut caught = 0usize;
    let mut failures = Vec::new();
    for fault in InjectedFault::ALL {
        let _scope = FaultScope::set(Some(fault));
        match run_bfs_exploration(&roots, 3) {
            Err((trace, msg)) => match fault.verify_counterexample(&trace, &msg) {
                Ok(()) => caught += 1,
                Err(reason) => failures.push(reason),
            },
            Ok((states, transitions)) => {
                failures.push(format!(
                    "{}（states={states}, transitions={transitions} で未検出）",
                    fault.label()
                ));
            }
        }
    }

    assert_eq!(
        caught,
        InjectedFault::ALL.len(),
        "過去バグ検出ゲートで未検出／誤検出がありました（検出 {caught}/{}）: {failures:?}",
        InjectedFault::ALL.len()
    );
}
