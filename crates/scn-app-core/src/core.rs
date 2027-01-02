//! 中核ワークスペース実行基盤（Slice D：`AppCore`・二層単調リビジョン・2 段階 `LongTicket`）。
//!
//! - `Workspace`・`session_id`・`disk_revision`・`buffer_revision`・`LineIdGenerator` を
//!   単一の非公開 `Mutex<WorkspaceSlot>` へ収め、ロック順逆転と部分更新を構造的に防ぐ。
//! - `disk_revision` は保存・設定書込・外部変更・全 6 種 Undo で必ず単調増加する（ABA 競合防止）。
//! - `buffer_revision` は `set_buffer` 等で実際に本文が変わったときだけ単調増加する。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use scn_lang::Project;
use scn_lang::line_id::LineIdGenerator;
use scn_workspace::workspace::{Change, FileChange, PriorFieldProvenance, SaveOutcome, Workspace};
use serde_json::Value;

use crate::AI_WINDOW;
use crate::dto::JS_MAX_SAFE_INTEGER;
use crate::gate::{AutoLease, AutoTarget, BatchLease, BatchRunning, ExecutionGate, normalize_root};
use crate::prepared::{
    PreparedBatchPlan, PreparedCompareSnapshot, PreparedStore, PreparedTranslateBatchPlan,
    StoredProductionUndo,
};
use crate::runtime::{AiRunLease, RuntimeControl};

/// 現在の作品セッションと二層リビジョンのスナップショット情報。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionMeta {
    pub session_id: u64,
    pub disk_revision: u64,
    pub buffer_revision: u64,
    pub root: PathBuf,
}

/// セッション ID 検証の厳格度。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionCheck {
    /// 渡されたときだけ一致を検証する（後方互換または読み取り専用操作用）。
    Optional(Option<u64>),
    /// 必須で指定かつ現在セッションとの一致を検証する。
    Required(Option<u64>),
}

/// 変更操作の対象領域（`ExecutionGate` の排他規約に対応）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditScope {
    /// 指定章（または `None` のときは任意の章）の本文書き込み。
    Story { file: Option<String> },
    /// 複数指定章の本文書き込み（シーン移動・複数章 Undo 等）。
    StoryFiles(Vec<String>),
    /// 複数章にまたがる本文書き込み（名前変更・3 骨格採用等）。
    AllStory,
    /// 企画書・設定DB・変数・型定義等の設定書き込み（アイデアメモパスは自動除外）。
    Settings { path: Option<String> },
    /// 複数指定設定ファイルの書き込み（設定DB一括 Undo 等）。
    SettingsFiles(Vec<String>),
    /// 設定と指定章の双方を書き換える操作（アイデアのシーン昇格等）。
    SettingsAndStory {
        settings_path: Option<String>,
        story_file: String,
    },
    /// 行コメント・翻訳・既読記録など実制作ノートの書き込み（ブランチ自律時のみ拒否）。
    Notes,
    /// メモリ上の未保存バッファ更新のみ（`parse_buffer` 等）。
    BufferOnly,
    /// 排他判定を伴わない内部状態操作。
    System,
}

/// 変更完了時にどのリビジョンを単調増加させるか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionBump {
    /// 変更なし（競合で書かなかった・同一本文だった等）。
    None,
    /// 未保存バッファのみ変化した。
    Buffer,
    /// ディスク永続化または外部変更・Undo 復元が行われた。
    Disk,
    /// バッファとディスクの双方が変化した（例：保存で行 ID 付与）。
    Both,
}

/// `commit_with_ticket` 時の楽観的版検証ポリシー。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionGuard {
    /// 版の進行を許容する（対象ファイル／行の内容照合で個別安全確認する操作向け）。
    None,
    /// `disk_revision` がチケット発行時と完全一致することを要求する。
    Disk,
    /// `buffer_revision` がチケット発行時と完全一致することを要求する。
    Buffer,
    /// `disk_revision` と `buffer_revision` の双方の一致を要求する。
    Both,
}

/// `edit_session` の設定パラメータ。
#[derive(Clone, Debug)]
pub struct EditRequest {
    pub session: SessionCheck,
    pub scope: EditScope,
}

impl EditRequest {
    pub fn required(expected_session_id: Option<u64>, scope: EditScope) -> Self {
        Self {
            session: SessionCheck::Required(expected_session_id),
            scope,
        }
    }

    pub fn optional(expected_session_id: Option<u64>, scope: EditScope) -> Self {
        Self {
            session: SessionCheck::Optional(expected_session_id),
            scope,
        }
    }
}

/// `begin_long_read` の設定パラメータ。
#[derive(Clone, Debug)]
pub struct LongReadRequest {
    pub session: SessionCheck,
    pub scope: Option<EditScope>,
}

impl LongReadRequest {
    pub fn required(expected_session_id: Option<u64>) -> Self {
        Self {
            session: SessionCheck::Required(expected_session_id),
            scope: None,
        }
    }

    pub fn optional(expected_session_id: Option<u64>) -> Self {
        Self {
            session: SessionCheck::Optional(expected_session_id),
            scope: None,
        }
    }

    pub fn with_scope(mut self, scope: EditScope) -> Self {
        self.scope = Some(scope);
        self
    }
}

/// 変更クロージャが返す結果と、版更新・通知対象ファイル情報。
pub struct EditOutcome<T> {
    pub payload: T,
    pub changed_files: Vec<String>,
    pub bump: RevisionBump,
}

impl<T> EditOutcome<T> {
    pub fn disk(payload: T, changed_files: Vec<String>) -> Self {
        Self {
            payload,
            changed_files,
            bump: RevisionBump::Disk,
        }
    }

    pub fn buffer(payload: T, changed_files: Vec<String>) -> Self {
        Self {
            payload,
            changed_files,
            bump: RevisionBump::Buffer,
        }
    }

    pub fn both(payload: T, changed_files: Vec<String>) -> Self {
        Self {
            payload,
            changed_files,
            bump: RevisionBump::Both,
        }
    }

    pub fn unchanged(payload: T) -> Self {
        Self {
            payload,
            changed_files: Vec::new(),
            bump: RevisionBump::None,
        }
    }
}

/// 変更確定時に必ず発行される受領証（版・変更ファイル・ペイロードを一括返却）。
#[derive(Clone, Debug)]
pub struct CommitReceipt<T> {
    pub session_id: u64,
    pub disk_revision: u64,
    pub buffer_revision: u64,
    pub changed_files: Vec<String>,
    pub payload: T,
}

/// 2 段階長時間操作（`begin_long_read` → ロック外計算 → `commit_with_ticket`）用の所有チケット。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LongTicket {
    pub session_id: u64,
    pub disk_revision: u64,
    pub buffer_revision: u64,
    pub root: PathBuf,
}

/// 作品切替完了時のメタ情報。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchedWorkspace {
    pub session_id: u64,
    pub disk_revision: u64,
    pub buffer_revision: u64,
    pub root: PathBuf,
}

/// ファイル監視スレッドからの外部変更取込結果。
pub struct ExternalChangeBatch {
    pub session_id: u64,
    pub disk_revision: u64,
    pub buffer_revision: u64,
    pub root: PathBuf,
    pub changes: Vec<Change>,
    pub project: Project,
}

#[derive(Default)]
struct WorkspaceSlot {
    workspace: Option<Workspace>,
    session_id: u64,
    disk_revision: u64,
    buffer_revision: u64,
    generator: Option<LineIdGenerator>,
}

impl WorkspaceSlot {
    fn open_ref(&self) -> Result<&Workspace, String> {
        self.workspace
            .as_ref()
            .ok_or_else(|| "作品フォルダが開かれていません".to_owned())
    }

    fn meta(&self) -> Result<SessionMeta, String> {
        let ws = self.open_ref()?;
        Ok(SessionMeta {
            session_id: self.session_id,
            disk_revision: self.disk_revision,
            buffer_revision: self.buffer_revision,
            root: ws.root().to_owned(),
        })
    }

    fn open_mut_with_gen(&mut self) -> Result<(&mut Workspace, &mut LineIdGenerator), String> {
        let ws = self
            .workspace
            .as_mut()
            .ok_or_else(|| "作品フォルダが開かれていません".to_owned())?;
        let generator = self.generator.get_or_insert_with(LineIdGenerator::new);
        Ok((ws, generator))
    }

    fn next_counter(value: u64, label: &str) -> Result<u64, String> {
        let next = value
            .checked_add(1)
            .filter(|v| *v <= JS_MAX_SAFE_INTEGER)
            .ok_or_else(|| {
                format!("{label} が安全上限に達しました（アプリを再起動してください）")
            })?;
        Ok(next)
    }

    fn apply_bump(&mut self, bump: RevisionBump) -> Result<(), String> {
        #[cfg(test)]
        if crate::dst_fault_gate::is_active(
            crate::dst_fault_gate::InjectedFault::RollbackDiskRevisionOnUndo,
        ) && crate::dst_fault_gate::in_undo_scope()
            && matches!(bump, RevisionBump::Disk | RevisionBump::Both)
            && self.disk_revision >= 2
        {
            // 過去バグ③注入：Undo 復元時に disk_revision まで巻き戻してしまう ABA 欠陥を再現する。
            self.disk_revision -= 1;
            if matches!(bump, RevisionBump::Both) {
                self.buffer_revision = Self::next_counter(self.buffer_revision, "buffer_revision")?;
            }
            return Ok(());
        }
        match bump {
            RevisionBump::None => Ok(()),
            RevisionBump::Buffer => {
                self.buffer_revision = Self::next_counter(self.buffer_revision, "buffer_revision")?;
                Ok(())
            }
            RevisionBump::Disk => {
                self.disk_revision = Self::next_counter(self.disk_revision, "disk_revision")?;
                Ok(())
            }
            RevisionBump::Both => {
                let next_disk = Self::next_counter(self.disk_revision, "disk_revision")?;
                let next_buf = Self::next_counter(self.buffer_revision, "buffer_revision")?;
                self.disk_revision = next_disk;
                self.buffer_revision = next_buf;
                Ok(())
            }
        }
    }
}

/// Tauri 非依存のアプリ中核状態コンテナ。
/// 全 12 個の内部状態ロックを非公開にし、型付き入口からのみ操作させる。
pub struct AppCore {
    slot: Mutex<WorkspaceSlot>,
    /// ロック外からの高速照合用ミラー（常に `slot` ロック保持中に更新する）。
    session_mirror: AtomicU64,
    gate: Arc<ExecutionGate>,
    prepared: PreparedStore,
    runtime: Arc<RuntimeControl>,
}

impl Default for AppCore {
    fn default() -> Self {
        Self::new()
    }
}

/// `AppCore::save_story_file` の戻り値ペイロード。
pub struct StorySavePayload {
    pub outcome: SaveOutcome,
    pub project: Option<Project>,
    pub before_disk: Option<String>,
}

impl AppCore {
    pub fn new() -> Self {
        Self {
            slot: Mutex::new(WorkspaceSlot::default()),
            session_mirror: AtomicU64::new(0),
            gate: Arc::new(ExecutionGate::default()),
            prepared: PreparedStore::default(),
            runtime: Arc::new(RuntimeControl::default()),
        }
    }

    fn lock_slot(&self) -> Result<MutexGuard<'_, WorkspaceSlot>, String> {
        self.slot.lock().map_err(|_| "状態を読めません".to_owned())
    }

    fn check_session_in_slot(current: u64, check: SessionCheck) -> Result<(), String> {
        #[cfg(test)]
        if crate::dst_fault_gate::is_active(crate::dst_fault_gate::InjectedFault::SkipSessionCheck)
        {
            return Ok(());
        }
        match check {
            SessionCheck::Optional(None) => Ok(()),
            SessionCheck::Optional(Some(expected)) => {
                if current == 0 {
                    return Err("作品フォルダが開かれていません".to_owned());
                }
                if current != expected {
                    return Err(
                        "別の作品フォルダが開かれているため操作を中止しました（画面を更新してからやり直してください）"
                            .to_owned(),
                    );
                }
                Ok(())
            }
            SessionCheck::Required(None) => Err(
                "作品セッション ID が指定されていないため操作を中止しました（画面を更新してからやり直してください）"
                    .to_owned(),
            ),
            SessionCheck::Required(Some(expected)) => {
                if current == 0 {
                    return Err("作品フォルダが開かれていません".to_owned());
                }
                if current != expected {
                    return Err(
                        "別の作品フォルダが開かれているため操作を中止しました（画面を更新してからやり直してください）"
                            .to_owned(),
                    );
                }
                Ok(())
            }
        }
    }

    /// 現在の作品セッション ID（ロック不要の高速参照）。
    pub fn current_session_id(&self) -> u64 {
        self.session_mirror.load(Ordering::Acquire)
    }

    /// 現在のセッション ID が期待値と一致するか確認する（オプション）。
    pub fn verify_session(&self, expected: Option<u64>) -> Result<(), String> {
        Self::check_session_in_slot(self.current_session_id(), SessionCheck::Optional(expected))
    }

    /// 現在のセッション ID が期待値と一致するか必須確認する。
    pub fn verify_session_required(&self, expected: Option<u64>) -> Result<(), String> {
        Self::check_session_in_slot(self.current_session_id(), SessionCheck::Required(expected))
    }

    /// 1. 読み取り専用入口（`&Workspace` のみ公開・書き換えコンパイル不可）。
    pub fn read_session<R>(
        &self,
        expected_session_id: Option<u64>,
        f: impl FnOnce(&Workspace, SessionMeta) -> Result<R, String>,
    ) -> Result<R, String> {
        let guard = self.lock_slot()?;
        Self::check_session_in_slot(
            guard.session_id,
            SessionCheck::Optional(expected_session_id),
        )?;
        let meta = guard.meta()?;
        let ws = guard.open_ref()?;
        f(ws, meta)
    }

    /// 1b. セッション ID 必須の読み取り専用入口。
    pub fn read_session_required<R>(
        &self,
        expected_session_id: Option<u64>,
        f: impl FnOnce(&Workspace, SessionMeta) -> Result<R, String>,
    ) -> Result<R, String> {
        let guard = self.lock_slot()?;
        Self::check_session_in_slot(
            guard.session_id,
            SessionCheck::Required(expected_session_id),
        )?;
        let meta = guard.meta()?;
        let ws = guard.open_ref()?;
        f(ws, meta)
    }

    /// 1c. 作品未オープンも正常として扱う読み取り専用入口（スナップショット取得・AI コンテキスト照合用）。
    pub fn read_session_opt<R>(
        &self,
        f: impl FnOnce(Option<(&Workspace, SessionMeta)>) -> Result<R, String>,
    ) -> Result<R, String> {
        let guard = self.lock_slot()?;
        match guard.workspace.as_ref() {
            Some(ws) => {
                let meta = SessionMeta {
                    session_id: guard.session_id,
                    disk_revision: guard.disk_revision,
                    buffer_revision: guard.buffer_revision,
                    root: ws.root().to_owned(),
                };
                f(Some((ws, meta)))
            }
            None => f(None),
        }
    }

    /// 2. 同期変更入口（セッション検証・排他チェック・変更適用・単調版確定を一括実行）。
    ///
    /// 永続化が成功した時点で `disk_revision` / `buffer_revision` を即座に確定し、後続の解析失敗と分離する。
    pub fn edit_session<R>(
        &self,
        req: EditRequest,
        f: impl FnOnce(&mut Workspace, &mut LineIdGenerator) -> Result<EditOutcome<R>, String>,
    ) -> Result<CommitReceipt<R>, String> {
        let mut guard = self.lock_slot()?;
        Self::check_session_in_slot(guard.session_id, req.session)?;
        let root = guard.open_ref()?.root().to_owned();
        self.gate.check_edit_scope(&root, &req.scope)?;
        let result = {
            let (ws, generator) = guard.open_mut_with_gen()?;
            f(ws, generator)
        };
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(e) => {
                // 部分書込・バッファ変更後に失敗したケースでも古いチケットが版検証を通過しないよう安全側で進める。
                let _ = guard.apply_bump(RevisionBump::Both);
                return Err(e);
            }
        };
        guard.apply_bump(outcome.bump)?;
        #[cfg(test)]
        let changed_files = if crate::dst_fault_gate::is_active(
            crate::dst_fault_gate::InjectedFault::DropCommitReceiptChangedFiles,
        ) {
            Vec::new()
        } else {
            outcome.changed_files
        };
        #[cfg(not(test))]
        let changed_files = outcome.changed_files;
        Ok(CommitReceipt {
            session_id: guard.session_id,
            disk_revision: guard.disk_revision,
            buffer_revision: guard.buffer_revision,
            changed_files,
            payload: outcome.payload,
        })
    }

    /// 2b. 本文ファイルの保存（CAS・行 ID 付与・失敗時バッファロールバック・正確な版更新を一元実行）。
    ///
    /// Tauri `save_file` コマンドとヘッドレス検証ハーネス・DST ゲートが同一の本番保存経路を共有する。
    pub fn save_story_file(
        &self,
        expected_session_id: Option<u64>,
        file: &str,
        text: &str,
        disk: Option<&str>,
    ) -> Result<CommitReceipt<StorySavePayload>, String> {
        self.edit_session(
            EditRequest::optional(
                expected_session_id,
                EditScope::Story {
                    file: Some(file.to_owned()),
                },
            ),
            |workspace, generator| {
                let prior_buffer = workspace.text(file).map(str::to_owned);
                let before_disk = workspace.disk_text(file).map(str::to_owned);
                let changed = prior_buffer.as_deref() != Some(text);
                if !workspace.set_buffer(file, text) {
                    return Err(format!("作品フォルダに無いファイルです：{file}"));
                }

                #[cfg(test)]
                let effective_seen: Option<String> = if crate::dst_fault_gate::is_active(
                    crate::dst_fault_gate::InjectedFault::OverwriteExternalChangeWithoutCas,
                ) {
                    // 過去バグ⑩注入：本番の保存 CAS をバイパスし、未解決の外部変更を無断上書きする欠陥を再現する。
                    if workspace.has_pending_conflict(file) {
                        let _ = workspace.keep_mine(file, text);
                    }
                    std::fs::read_to_string(workspace.root().join(file)).ok()
                } else {
                    disk.map(str::to_owned)
                };
                #[cfg(not(test))]
                let effective_seen: Option<&str> = disk;

                #[cfg(test)]
                let outcome = workspace.save(file, effective_seen.as_deref(), generator);
                #[cfg(not(test))]
                let outcome = workspace.save(file, effective_seen, generator);

                let outcome = match outcome {
                    Ok(out) => out,
                    Err(e) => {
                        if let Some(prev) = prior_buffer {
                            let _ = workspace.set_buffer(file, &prev);
                        }
                        return Err(e.to_string());
                    }
                };
                match outcome {
                    SaveOutcome::Saved(saved) => {
                        let buffer_changed = changed || saved.text != text;
                        let payload = StorySavePayload {
                            outcome: SaveOutcome::Saved(saved),
                            project: Some(workspace.project().clone()),
                            before_disk,
                        };
                        if buffer_changed {
                            Ok(EditOutcome::both(payload, vec![file.to_owned()]))
                        } else {
                            Ok(EditOutcome::disk(payload, vec![file.to_owned()]))
                        }
                    }
                    SaveOutcome::Conflict { deleted } => {
                        let payload = StorySavePayload {
                            outcome: SaveOutcome::Conflict { deleted },
                            project: None,
                            before_disk,
                        };
                        if changed {
                            Ok(EditOutcome::buffer(payload, vec![file.to_owned()]))
                        } else {
                            Ok(EditOutcome::unchanged(payload))
                        }
                    }
                }
            },
        )
    }

    /// 3a. 2 段階長時間操作の前半：ロック保持下で `Send + 'static` な所有スナップショットのみ取り出す。
    /// `&Workspace` や `MutexGuard` をロック外の計算（`spawn_blocking` / 64MB `with_ir`）へ持ち出せない。
    pub fn begin_long_read<S: Send + 'static>(
        &self,
        req: LongReadRequest,
        snapshot: impl FnOnce(&Workspace, SessionMeta) -> Result<S, String>,
    ) -> Result<(LongTicket, S), String> {
        let guard = self.lock_slot()?;
        Self::check_session_in_slot(guard.session_id, req.session)?;
        let meta = guard.meta()?;
        if let Some(scope) = &req.scope {
            self.gate.check_edit_scope(&meta.root, scope)?;
        }
        let ws = guard.open_ref()?;
        let data = snapshot(ws, meta.clone())?;
        let ticket = LongTicket {
            session_id: meta.session_id,
            disk_revision: meta.disk_revision,
            buffer_revision: meta.buffer_revision,
            root: meta.root,
        };
        Ok((ticket, data))
    }

    /// 3b. 2 段階長時間操作の後半：セッション・作品ルート・排他・版（指定時）を再検証して反映確定する。
    /// 64MB スレッド（`with_ir`）の中からそのまま呼べるため、`Ir` を 1MB スレッドへ返さずに済む。
    pub fn commit_with_ticket<R>(
        &self,
        ticket: &LongTicket,
        scope: EditScope,
        rev_guard: RevisionGuard,
        commit: impl FnOnce(&mut Workspace, &mut LineIdGenerator) -> Result<EditOutcome<R>, String>,
    ) -> Result<CommitReceipt<R>, String> {
        let mut guard = self.lock_slot()?;
        Self::check_session_in_slot(
            guard.session_id,
            SessionCheck::Required(Some(ticket.session_id)),
        )?;
        let root = guard.open_ref()?.root().to_owned();
        if root != ticket.root {
            return Err("実行の途中で別の作品フォルダが開かれました".to_owned());
        }
        #[cfg(test)]
        let skip_rev_guard = crate::dst_fault_gate::is_active(
            crate::dst_fault_gate::InjectedFault::SkipTicketRevisionGuard,
        );
        #[cfg(not(test))]
        let skip_rev_guard = false;
        if !skip_rev_guard {
            match rev_guard {
                RevisionGuard::None => {}
                RevisionGuard::Disk => {
                    if guard.disk_revision != ticket.disk_revision {
                        return Err(
                            "実行の途中で作品が保存または変更されたため中止しました（最新の状態でやり直してください）"
                                .to_owned(),
                        );
                    }
                }
                RevisionGuard::Buffer => {
                    if guard.buffer_revision != ticket.buffer_revision {
                        return Err(
                            "実行の途中で編集中の本文が変更されたため中止しました（最新の状態でやり直してください）"
                                .to_owned(),
                        );
                    }
                }
                RevisionGuard::Both => {
                    if guard.disk_revision != ticket.disk_revision
                        || guard.buffer_revision != ticket.buffer_revision
                    {
                        return Err(
                            "実行の途中で作品が変更されたため中止しました（最新の状態でやり直してください）"
                                .to_owned(),
                        );
                    }
                }
            }
        }
        self.gate.check_edit_scope(&root, &scope)?;
        let result = {
            let (ws, generator) = guard.open_mut_with_gen()?;
            commit(ws, generator)
        };
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(e) => {
                let _ = guard.apply_bump(RevisionBump::Both);
                return Err(e);
            }
        };
        guard.apply_bump(outcome.bump)?;
        #[cfg(test)]
        let changed_files = if crate::dst_fault_gate::is_active(
            crate::dst_fault_gate::InjectedFault::DropCommitReceiptChangedFiles,
        ) {
            Vec::new()
        } else {
            outcome.changed_files
        };
        #[cfg(not(test))]
        let changed_files = outcome.changed_files;
        Ok(CommitReceipt {
            session_id: guard.session_id,
            disk_revision: guard.disk_revision,
            buffer_revision: guard.buffer_revision,
            changed_files,
            payload: outcome.payload,
        })
    }

    /// 3c. 同期単発の長時間操作用ラッパー（`begin_long_read` → ロック外 `compute` → `commit_with_ticket`）。
    pub fn long_session<S: Send + 'static, T, R>(
        &self,
        req: LongReadRequest,
        scope: EditScope,
        rev_guard: RevisionGuard,
        snapshot: impl FnOnce(&Workspace, SessionMeta) -> Result<S, String>,
        compute: impl FnOnce(S) -> Result<T, String>,
        commit: impl FnOnce(&mut Workspace, &mut LineIdGenerator, T) -> Result<EditOutcome<R>, String>,
    ) -> Result<CommitReceipt<R>, String> {
        let (ticket, snap) = self.begin_long_read(req, snapshot)?;
        let computed = compute(snap)?;
        self.commit_with_ticket(&ticket, scope, rev_guard, |ws, generator| {
            commit(ws, generator, computed)
        })
    }

    /// 4. 自律実行（`AutoLease` 保有者）専用の反復書込入口。
    ///
    /// 発行元ゲート・セッション ID・正規化ルートを単一ロック下で検証し、同一パスの開き直しや別インスタンスからの書込も拒否する。
    pub fn edit_under_auto_lease<R>(
        &self,
        lease: &AutoLease,
        f: impl FnOnce(&mut Workspace, &mut LineIdGenerator) -> Result<EditOutcome<R>, String>,
    ) -> Result<CommitReceipt<R>, String> {
        if !Arc::ptr_eq(&self.gate, lease.gate()) {
            return Err("別の実行コンテキストの自律実行リースのため操作できません".to_owned());
        }
        let mut guard = self.lock_slot()?;
        let root = guard.open_ref()?.root().to_owned();
        if guard.session_id != lease.session_id() || normalize_root(&root) != lease.root() {
            return Err("実行の途中で、別の作品フォルダを開きました".to_owned());
        }
        let result = {
            let (ws, generator) = guard.open_mut_with_gen()?;
            f(ws, generator)
        };
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(e) => {
                let _ = guard.apply_bump(RevisionBump::Both);
                return Err(e);
            }
        };
        guard.apply_bump(outcome.bump)?;
        #[cfg(test)]
        let changed_files = if crate::dst_fault_gate::is_active(
            crate::dst_fault_gate::InjectedFault::DropCommitReceiptChangedFiles,
        ) {
            Vec::new()
        } else {
            outcome.changed_files
        };
        #[cfg(not(test))]
        let changed_files = outcome.changed_files;
        Ok(CommitReceipt {
            session_id: guard.session_id,
            disk_revision: guard.disk_revision,
            buffer_revision: guard.buffer_revision,
            changed_files,
            payload: outcome.payload,
        })
    }

    /// 4b. 自律実行（`AutoLease` 保有者）の読み取り専用入口（セッション ID・正規化ルート検証付き）。
    pub fn read_under_auto_lease<R>(
        &self,
        lease: &AutoLease,
        f: impl FnOnce(&Workspace, SessionMeta) -> Result<R, String>,
    ) -> Result<R, String> {
        if !Arc::ptr_eq(&self.gate, lease.gate()) {
            return Err("別の実行コンテキストの自律実行リースのため操作できません".to_owned());
        }
        let guard = self.lock_slot()?;
        let meta = guard.meta()?;
        if meta.session_id != lease.session_id() || normalize_root(&meta.root) != lease.root() {
            return Err("実行の途中で、別の作品フォルダを開きました".to_owned());
        }
        let ws = guard.open_ref()?;
        f(ws, meta)
    }

    /// 5. ファイル監視スレッド専用の外部変更取込入口。
    ///
    /// `watched_session_id` が現在セッションと一致しない古い監視通知（または未初期化の `0`）は副作用ゼロで破棄する。
    /// 本文バッファが書き換わる外部変更（`Reloaded` / `Added` / `Removed`）では `disk_revision` と `buffer_revision` の双方を進める。
    pub fn apply_external_changes(
        &self,
        watched_session_id: u64,
        paths: &[PathBuf],
    ) -> Result<Option<ExternalChangeBatch>, String> {
        if watched_session_id == 0 {
            return Ok(None);
        }
        let mut guard = self.lock_slot()?;
        if guard.session_id != watched_session_id {
            return Ok(None);
        }
        let Some(ws) = guard.workspace.as_mut() else {
            return Ok(None);
        };
        let changes: Vec<Change> = paths
            .iter()
            .flat_map(|path| ws.external_changes(path))
            .collect();
        if changes.is_empty() {
            return Ok(None);
        }
        let root = ws.root().to_owned();
        let project = ws.project().clone();
        let mutates_buffers = changes.iter().any(|c| {
            matches!(
                c,
                Change::Reloaded { .. } | Change::Added { .. } | Change::Removed { .. }
            )
        });
        let bump = if mutates_buffers {
            RevisionBump::Both
        } else {
            RevisionBump::Disk
        };
        guard.apply_bump(bump)?;
        Ok(Some(ExternalChangeBatch {
            session_id: guard.session_id,
            disk_revision: guard.disk_revision,
            buffer_revision: guard.buffer_revision,
            root,
            changes,
            project,
        }))
    }

    /// 6. 作品切替入口：ロック外で開いた `Workspace` を原子的に差し替え、
    ///
    /// 同一 `slot` ロック保持下でセッション ID 更新・版リセット・全ウィンドウの進行中 AI 取消・
    /// 準備済みプラン＆Undo トークン破棄を一括完了してから `session_mirror` を公開する。
    pub fn switch_workspace(&self, workspace: Workspace) -> Result<SwitchedWorkspace, String> {
        let root = workspace.root().to_owned();
        let mut guard = self.lock_slot()?;
        let next_session = WorkspaceSlot::next_counter(guard.session_id, "session_id")?;
        guard.session_id = next_session;
        guard.disk_revision = 1;
        guard.buffer_revision = 1;
        guard.workspace = Some(workspace);
        self.runtime.clear_ai_context();
        self.runtime.clear_preview_request();
        self.runtime.cancel_all_runs();
        self.prepared.clear_all_for_workspace_switch();
        self.session_mirror.store(next_session, Ordering::Release);
        Ok(SwitchedWorkspace {
            session_id: next_session,
            disk_revision: 1,
            buffer_revision: 1,
            root,
        })
    }

    /// 別ウィンドウ（`AI_WINDOW`）が閉じたときの後始末を一括実行する。
    pub fn on_ai_window_closed(&self) {
        self.runtime.cancel_runs_for_window(AI_WINDOW);
        self.prepared.clear_prepared_for_window(AI_WINDOW);
        self.runtime.clear_ai_context();
    }

    // ---- 排他ゲート委譲（Slice A） ----

    pub fn refuse_during_auto(&self, root: &Path, file: Option<&str>) -> Result<(), String> {
        self.gate.refuse_during_auto(root, file)
    }

    pub fn refuse_settings_during_auto(
        &self,
        root: &Path,
        path: Option<&str>,
    ) -> Result<(), String> {
        self.gate.refuse_settings_during_auto(root, path)
    }

    pub fn refuse_notes_during_branch_auto(&self, root: &Path) -> Result<(), String> {
        self.gate.refuse_notes_during_branch_auto(root)
    }

    pub fn refuse_during_batch(&self, root: &Path) -> Result<(), String> {
        self.gate.refuse_during_batch(root)
    }

    /// セッション検証・進行中保存との直列化（`slot -> gate` 固定ロック順）付きで自律実行リースを取得する。
    pub fn acquire_auto_lease(
        &self,
        expected_session_id: Option<u64>,
        target: AutoTarget,
    ) -> Result<AutoLease, String> {
        let guard = self.lock_slot()?;
        Self::check_session_in_slot(
            guard.session_id,
            SessionCheck::Required(expected_session_id),
        )?;
        let current_root = guard.open_ref()?.root();
        if normalize_root(current_root) != normalize_root(&target.root) {
            return Err("実行の途中で、別の作品フォルダを開きました".to_owned());
        }
        self.gate.acquire_auto(guard.session_id, target)
    }

    pub fn acquire_batch_lease(&self, running: BatchRunning) -> Result<BatchLease, String> {
        self.gate.acquire_batch(running)
    }

    pub fn active_batch(&self) -> Result<Option<BatchRunning>, String> {
        self.gate.active_batch()
    }

    pub fn active_auto(&self) -> Result<Option<AutoTarget>, String> {
        self.gate.active_auto()
    }

    // ---- 準備済みプラン＆実制作 Undo 保管庫委譲（Slice B） ----

    pub fn insert_batch_plan(&self, id: String, plan: PreparedBatchPlan) -> Result<(), String> {
        self.prepared.insert_batch_plan(id, plan)
    }

    pub fn peek_batch_plan<R>(
        &self,
        id: &str,
        f: impl FnOnce(&PreparedBatchPlan) -> Result<R, String>,
    ) -> Result<R, String> {
        self.prepared.peek_batch_plan(id, f)
    }

    pub fn take_batch_plan_if<F>(&self, id: &str, validate: F) -> Result<PreparedBatchPlan, String>
    where
        F: FnOnce(&PreparedBatchPlan) -> Result<(), String>,
    {
        self.prepared.take_batch_plan_if(id, validate)
    }

    pub fn insert_translate_batch_plan(
        &self,
        id: String,
        plan: PreparedTranslateBatchPlan,
    ) -> Result<(), String> {
        self.prepared.insert_translate_batch_plan(id, plan)
    }

    pub fn peek_translate_batch_plan<R>(
        &self,
        id: &str,
        f: impl FnOnce(&PreparedTranslateBatchPlan) -> Result<R, String>,
    ) -> Result<R, String> {
        self.prepared.peek_translate_batch_plan(id, f)
    }

    pub fn take_translate_batch_plan_if<F>(
        &self,
        id: &str,
        validate: F,
    ) -> Result<PreparedTranslateBatchPlan, String>
    where
        F: FnOnce(&PreparedTranslateBatchPlan) -> Result<(), String>,
    {
        self.prepared.take_translate_batch_plan_if(id, validate)
    }

    pub fn insert_compare_snapshot(
        &self,
        id: String,
        snap: PreparedCompareSnapshot,
    ) -> Result<(), String> {
        self.prepared.insert_compare_snapshot(id, snap)
    }

    pub fn peek_compare_snapshot<R>(
        &self,
        id: &str,
        f: impl FnOnce(&PreparedCompareSnapshot) -> Result<R, String>,
    ) -> Result<R, String> {
        self.prepared.peek_compare_snapshot(id, f)
    }

    pub fn with_compare_snapshot_mut<R>(
        &self,
        id: &str,
        f: impl FnOnce(&mut PreparedCompareSnapshot) -> Result<R, String>,
    ) -> Result<R, String> {
        self.prepared.with_compare_snapshot_mut(id, f)
    }

    pub fn register_production_undo(
        &self,
        session_id: u64,
        root: PathBuf,
        change: FileChange,
        prior_provenance: Vec<PriorFieldProvenance>,
    ) -> Result<String, String> {
        self.prepared
            .register_production_undo(session_id, root, change, prior_provenance)
    }

    pub fn take_production_undo_if<F>(
        &self,
        token: &str,
        validate: F,
    ) -> Result<StoredProductionUndo, String>
    where
        F: FnOnce(&StoredProductionUndo) -> Result<(), String>,
    {
        self.prepared.take_production_undo_if(token, validate)
    }

    /// 失敗時の実制作 Undo トークン復元（現在セッション・作品ルートが一致するときだけ戻し、切替後の旧セッション復活を防ぐ）。
    pub fn restore_production_undo(&self, token: String, entry: StoredProductionUndo) {
        let Ok(guard) = self.slot.lock() else {
            return;
        };
        if guard.session_id != entry.session_id {
            return;
        }
        if !guard
            .workspace
            .as_ref()
            .is_some_and(|w| normalize_root(w.root()) == normalize_root(&entry.root))
        {
            return;
        }
        self.prepared.restore_production_undo(token, entry);
    }

    /// 実制作ファイルの Undo 復元を単一 `slot` ロック下で原子的に実行する（トークン消費・復元・失敗時ロールバック）。
    ///
    /// ロック順は `slot -> gate -> prepared` に固定されており、作品切替との TOCTOU や再入デッドロックを構造的に防ぐ。
    pub fn run_production_undo<R>(
        &self,
        expected_session_id: Option<u64>,
        token: &str,
        f: impl FnOnce(&mut Workspace, &StoredProductionUndo) -> Result<R, String>,
    ) -> Result<CommitReceipt<R>, String> {
        let mut guard = self.lock_slot()?;
        Self::check_session_in_slot(
            guard.session_id,
            SessionCheck::Required(expected_session_id),
        )?;
        let current_session = guard.session_id;
        let current_root = guard.open_ref()?.root().to_owned();
        let norm_current = normalize_root(&current_root);
        self.gate
            .check_edit_scope(&current_root, &EditScope::Notes)?;
        let stored = self.prepared.take_production_undo_if(token, |entry| {
            if entry.session_id != current_session || normalize_root(&entry.root) != norm_current {
                return Err("別の作品フォルダの取り消し履歴のため実行できません".to_owned());
            }
            Ok(())
        })?;
        let changed_path = stored.change.path.clone();
        let result = {
            let (ws, _) = guard.open_mut_with_gen()?;
            f(ws, &stored)
        };
        match result {
            Ok(payload) => {
                guard.apply_bump(RevisionBump::Disk)?;
                Ok(CommitReceipt {
                    session_id: guard.session_id,
                    disk_revision: guard.disk_revision,
                    buffer_revision: guard.buffer_revision,
                    changed_files: vec![changed_path],
                    payload,
                })
            }
            Err(e) => {
                self.prepared
                    .restore_production_undo(token.to_owned(), stored);
                let _ = guard.apply_bump(RevisionBump::Both);
                Err(e)
            }
        }
    }

    pub fn clear_batch_plans_for_root(&self, root: &Path) {
        self.prepared.clear_batch_plans_for_root(root);
    }

    pub fn clear_translate_batch_plans_for_root_lang(&self, root: &Path, lang: &str) {
        self.prepared
            .clear_translate_batch_plans_for_root_lang(root, lang);
    }

    pub fn clear_prepared_for_window(&self, owner: &str) {
        self.prepared.clear_prepared_for_window(owner);
    }

    pub fn clear_all_prepared(&self) {
        self.prepared.clear_all_prepared();
    }

    pub fn clear_production_undo_tokens(&self) {
        self.prepared.clear_production_undo_tokens();
    }

    pub fn has_production_undo_token(&self, token: &str) -> bool {
        self.prepared.has_production_undo_token(token)
    }

    pub fn prepared_plan_counts(&self) -> (usize, usize, usize) {
        self.prepared.prepared_plan_counts()
    }

    // ---- 実行制御＆別ウィンドウ連携委譲（Slice C） ----

    pub fn register_ai_run(
        &self,
        owner: &str,
        run: u64,
    ) -> Result<(Arc<AtomicBool>, AiRunLease), String> {
        self.runtime.register_ai_run(owner, run)
    }

    pub fn cancel_ai_run(&self, owner: &str, run: u64) -> Result<(), String> {
        self.runtime.cancel_ai_run(owner, run)
    }

    pub fn cancel_runs_for_window(&self, owner: &str) {
        self.runtime.cancel_runs_for_window(owner);
    }

    pub fn with_ai_settings_lock<R>(
        &self,
        f: impl FnOnce() -> Result<R, String>,
    ) -> Result<R, String> {
        self.runtime.with_ai_settings_lock(f)
    }

    pub fn read_ai_context(&self) -> Result<Option<Value>, String> {
        self.runtime.read_ai_context()
    }

    pub fn set_ai_context(&self, ctx: Option<Value>) -> Result<(), String> {
        self.runtime.set_ai_context(ctx)
    }

    pub fn clear_ai_context(&self) {
        self.runtime.clear_ai_context();
    }

    pub fn set_preview_request(&self, req: Option<Value>) -> Result<(), String> {
        self.runtime.set_preview_request(req)
    }

    pub fn take_preview_request(&self) -> Result<Option<Value>, String> {
        self.runtime.take_preview_request()
    }
}

/// `AI_WINDOW` からの本文採用時に、バックエンド側で未保存編集・外部衝突・ディスク不整合を `set_buffer` より前に拒否する（D104）。
pub fn refuse_stale_ai_window_story_write(
    owner: &str,
    workspace: &Workspace,
    file: &str,
    disk: Option<&str>,
    text: Option<&str>,
) -> Result<(), String> {
    if owner != AI_WINDOW {
        return Ok(());
    }
    #[cfg(test)]
    let skip_dirty_guard = crate::dst_fault_gate::is_active(
        crate::dst_fault_gate::InjectedFault::AiWindowOverwriteDirty,
    );
    #[cfg(not(test))]
    let skip_dirty_guard = false;
    if !skip_dirty_guard && (workspace.is_dirty(file) || workspace.has_pending_conflict(file)) {
        return Err(format!(
            "{file} にメイン画面で未保存の変更または未解決の外部変更があるため、AI 別ウィンドウからは反映できません（先にメイン画面で保存・解決してください）"
        ));
    }
    let Some(current_disk) = workspace.disk_text(file) else {
        return Err(format!(
            "{file} の最新ディスク状態を確認できないため、AI 別ウィンドウからは反映できません（画面が同期されてからやり直してください）"
        ));
    };
    if let Some(incoming_text) = text {
        if disk != Some(current_disk) || incoming_text != current_disk {
            return Err(format!(
                "{file} が更新されているため、AI 別ウィンドウからは反映できません（画面が同期されてからやり直してください）"
            ));
        }
    } else if let Some(seen) = disk
        && seen != current_disk
    {
        return Err(format!(
            "{file} が更新されているため、AI 別ウィンドウからは反映できません（画面が同期されてからやり直してください）"
        ));
    }
    Ok(())
}
