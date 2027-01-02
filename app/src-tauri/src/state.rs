//! アプリ全体の共有状態（[`AppState`]）と Tauri 固有のファイル監視・レスポンス補助（T8-05 / D107）。
//!
//! ワークスペース・セッション・二層リビジョン・排他ゲート・準備プラン・Undo トークン・AI 取消の
//! 12 個の状態ロックはすべて Tauri 非依存クレート `scn-app-core::AppCore` へ集約されており、
//! `AppState` が直接持つ生ロックは OS ファイル監視（`watcher`）のみに限定する。

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use notify::RecommendedWatcher;
use scn_lang::Project;
use scn_workspace::workspace::Workspace;
use serde_json::{Value, json};
use tauri::ipc::Response;

pub(crate) use scn_app_core::{
    AI_WINDOW, ANALYZE_STACK_SIZE, AiRunLease, AppCore, AutoLease, AutoTarget, BatchKind,
    BatchLease, BatchRunning, EditOutcome, EditRequest, EditScope, LongReadRequest, PREVIEW_WINDOW,
    PreparedBatchPlan, PreparedCompareSlot, PreparedCompareSnapshot, PreparedTranslateBatchPlan,
    RevisionGuard, SwitchedWorkspace, compute_file_fingerprint,
    compute_non_summary_sources_fingerprint, compute_project_fingerprint, next_prepared_seq,
    refuse_stale_ai_window_story_write,
};

/// Tauri アプリ共有状態：`AppCore`（12 ロック集約済み）と OS ファイル監視のみを保持する。
#[derive(Default)]
pub(crate) struct AppState {
    pub(crate) core: Arc<AppCore>,
    /// ファイルの監視。作品フォルダを開き直すと、前の監視を止める（捨てる）。
    watcher: Mutex<Option<RecommendedWatcher>>,
}

impl AppState {
    /// 作品切替と OS ファイル監視の差し替えを単一 `watcher` ロック下で直列化する。
    /// 新監視の生成は呼び出し前に完了しているため、監視作成失敗で状態が不整合になるのを防ぐ。
    pub(crate) fn swap_workspace_and_watcher(
        &self,
        workspace: Workspace,
        new_watcher: RecommendedWatcher,
        session_cell: &AtomicU64,
    ) -> Result<SwitchedWorkspace, String> {
        let mut guard = self
            .watcher
            .lock()
            .map_err(|_| "監視の状態を読めません".to_owned())?;
        // 旧監視を先に停止してから作品を切り替え、古い通知が新セッション切替後に走る余地を減らす。
        *guard = None;
        let switched = self.core.switch_workspace(workspace)?;
        session_cell.store(switched.session_id, Ordering::Release);
        *guard = Some(new_watcher);
        Ok(switched)
    }
}

/// 台詞の括弧（`project.toml` の `[dialogue.brackets]`）。ハイライトに使う。
pub(crate) fn brackets(project: &Project) -> Value {
    project
        .settings
        .brackets
        .iter()
        .map(|b| json!({ "open": b.open.to_string(), "close": b.close.to_string() }))
        .collect()
}

pub(crate) fn title_of_project(project: &Project, root: &Path) -> String {
    project.settings.title.clone().unwrap_or_else(|| {
        root.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
}

pub(crate) fn title_of(workspace: &Workspace) -> String {
    title_of_project(workspace.project(), workspace.root())
}

pub(crate) fn json_response(value: &Value) -> Result<Response, String> {
    serde_json::to_string(value)
        .map(Response::new)
        .map_err(|e| format!("JSONにできません：{e}"))
}
