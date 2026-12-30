//! アプリ全体の共有状態（[`AppState`]）と自律実行の排他ロック・共通レスポンス補助。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use notify::RecommendedWatcher;
use scn_core::Project;
use scn_core::line_id::LineIdGenerator;
use scn_core::workspace::Workspace;
use serde_json::{Value, json};
use tauri::ipc::Response;

/// 解析を走らせるスレッドのスタックの大きさ。ブロックの入れ子が深い本文でもあふれないよう、
/// メインスレッド（Windowsでは1MB）より大きくする。
pub(crate) const ANALYZE_STACK_SIZE: usize = 64 * 1024 * 1024;

/// プレビューの別ウィンドウのラベル。
pub(crate) const PREVIEW_WINDOW: &str = "preview";
/// AI ワークスペースの別ウィンドウのラベル（T5-17、D101）。
pub(crate) const AI_WINDOW: &str = "ai";

/// 開いている作品フォルダ。
#[derive(Default)]
pub(crate) struct AppState {
    pub(crate) workspace: Mutex<Option<Workspace>>,
    /// 作品を開き直すたびに単調増加するセッション ID（マルチウィンドウ間の古い操作を拒否する。T5-17）。
    pub(crate) workspace_session: AtomicU64,
    /// ファイルの監視。作品フォルダを開き直すと、前の監視を止める（捨てる）。
    pub(crate) watcher: Mutex<Option<RecommendedWatcher>>,
    pub(crate) generator: Mutex<Option<LineIdGenerator>>,
    /// プレビューのウィンドウを開いたときに渡す、再生の頼み（ウィンドウが読み込みを終えてから受け取る）。
    pub(crate) preview_request: Mutex<Option<Value>>,
    /// AI ワークスペース別ウィンドウへ同期する現在のコンテキスト（T5-17、D101）。
    pub(crate) ai_context: Mutex<Option<Value>>,
    /// 「接続を試す」の取り消し（T3-5）。
    pub(crate) ai_cancel: Mutex<AiCancel>,
    /// 端末の AI 設定（`ai.toml`）の読み書きを直列化するロック（D093）。
    pub(crate) ai_settings_lock: Mutex<()>,
    /// 走っている自律の実行（T3-9）。1つだけ。
    pub(crate) auto: Mutex<Option<AutoTarget>>,
}

/// 走っている自律の実行の書き込み先。
#[derive(Clone)]
pub(crate) struct AutoTarget {
    pub(crate) root: PathBuf,
    pub(crate) file: String,
    /// Git のブランチで書いている（作業ツリーが AI のブランチなので、本文を保存しない）。
    pub(crate) branch: bool,
    /// 企画と設定の段がある（企画書と設定DBも書くので、人の書き換えを止める。T4-6）。
    pub(crate) settings: bool,
}

/// 企画と設定の段のある自律の実行中に、企画書と設定DBのエントリを書き換える操作を止める（T4-6）。`path` が
/// アイデアメモなら止めない（段はメモを書かない）。
pub(crate) fn refuse_settings_during_auto(
    state: &AppState,
    root: &Path,
    path: Option<&str>,
) -> Result<(), String> {
    // アイデアメモも項目の記録を持てるが（T4-29）、段はメモを書かないので止めない。
    if path.is_some_and(|p| {
        scn_core::ideas::is_idea_path(p) || !scn_core::provenance::is_field_file(p)
    }) {
        return Ok(());
    }
    let auto = locked(&state.auto)?;
    if auto.as_ref().is_some_and(|t| t.root == root && t.settings) {
        return Err(
            "自律で実行しています（企画書と設定DBにも書いています）。終わってから書き換えます"
                .to_owned(),
        );
    }
    Ok(())
}

/// 自律の実行中に、本文を書き換える操作を止める（T3-9）。`file` は書き換える章（`None` は、どの章も書き換えうる
/// 操作）。ブランチで実行している間は、どの章も書き換えない。
pub(crate) fn refuse_during_auto(
    state: &AppState,
    root: &Path,
    file: Option<&str>,
) -> Result<(), String> {
    let auto = locked(&state.auto)?;
    let Some(target) = auto.as_ref().filter(|t| t.root == root) else {
        return Ok(());
    };
    if target.branch {
        return Err(
            "自律で実行しています（Git のブランチに書いています）。終わってから保存します"
                .to_owned(),
        );
    }
    match file {
        Some(f) if f != target.file => Ok(()),
        _ => Err(format!(
            "自律で実行しています（{} に書いています）。終わってから保存します",
            target.file
        )),
    }
}

/// 走っている自律の実行の登録。外れるときに消す。
pub(crate) struct AutoGuard<'a> {
    pub(crate) state: &'a AppState,
}

impl Drop for AutoGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut auto) = self.state.auto.lock() {
            *auto = None;
        }
    }
}

/// Git ブランチで自律実行している間、行メモ・翻訳ファイルの書き込みを止める（T5-15）。
pub(crate) fn refuse_notes_during_branch_auto(state: &AppState, root: &Path) -> Result<(), String> {
    let auto = locked(&state.auto)?;
    if auto.as_ref().is_some_and(|t| t.root == root && t.branch) {
        return Err(
            "自律で実行しています（Git のブランチに書いています）。終わってから保存します"
                .to_owned(),
        );
    }
    Ok(())
}

/// 呼び出し元が期待する作品セッション ID と現在のセッション ID が一致するか確かめる（T5-17）。
pub(crate) fn verify_workspace_session(
    state: &AppState,
    expected: Option<u64>,
) -> Result<(), String> {
    if let Some(expected_id) = expected {
        let current = state.workspace_session.load(Ordering::Acquire);
        if current != expected_id {
            return Err(
                "別の作品フォルダが開かれているため操作を中止しました（画面を更新してからやり直してください）"
                    .to_owned(),
            );
        }
    }
    Ok(())
}

/// 呼び出し元が期待する作品セッション ID を必須で検証する（Wave 1 新規変更コマンド用。T6-05・T6-06、D103）。
pub(crate) fn verify_workspace_session_required(
    state: &AppState,
    expected: Option<u64>,
) -> Result<(), String> {
    let Some(expected_id) = expected else {
        return Err(
            "作品セッション ID が指定されていないため操作を中止しました（画面を更新してからやり直してください）"
                .to_owned(),
        );
    };
    verify_workspace_session(state, Some(expected_id))
}

/// 指定ウィンドウが開始した進行中の AI 実行をすべて取り消す（別ウィンドウ閉鎖・作品切替時）。
pub(crate) fn cancel_runs_for_window(state: &AppState, owner: &str) {
    if let Ok(mut slot) = state.ai_cancel.lock() {
        for (o, _, flag) in &slot.running {
            if o == owner {
                flag.store(true, Ordering::Relaxed);
            }
        }
        slot.early.retain(|(o, _)| o != owner);
    }
}

/// 「接続を試す」や AI タスク実行の取り消し。ウィンドウラベルと画面が付けた回の番号で照らす
/// （取り消しと次の回の頼みが前後して届いても、別ウィンドウの同じ回番号を止めない）。
#[derive(Default)]
pub(crate) struct AiCancel {
    /// 走っている回（ウィンドウラベル・回番号）と、その取り消しの旗。
    pub(crate) running: Vec<(String, u64, Arc<AtomicBool>)>,
    /// 始まる前に取り消された回（ウィンドウラベル・回番号。新しいものを数件だけ）。
    pub(crate) early: Vec<(String, u64)>,
}

/// 走っている回の登録。外れるときに消す。
pub(crate) struct AiRunGuard<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) owner: String,
    pub(crate) run: u64,
}

impl Drop for AiRunGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut cancel) = self.state.ai_cancel.lock() {
            cancel
                .running
                .retain(|(o, r, _)| !(o == &self.owner && *r == self.run));
        }
    }
}

pub(crate) fn locked<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, String> {
    mutex.lock().map_err(|_| "状態を読めません".to_owned())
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

pub(crate) fn title_of(workspace: &Workspace) -> String {
    workspace
        .project()
        .settings
        .title
        .clone()
        .unwrap_or_else(|| {
            workspace
                .root()
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

pub(crate) fn json_response(value: &Value) -> Result<Response, String> {
    serde_json::to_string(value)
        .map(Response::new)
        .map_err(|e| format!("JSONにできません：{e}"))
}

pub(crate) fn open_workspace<'a>(
    guard: &'a mut MutexGuard<'_, Option<Workspace>>,
) -> Result<&'a mut Workspace, String> {
    guard
        .as_mut()
        .ok_or_else(|| "作品フォルダが開かれていません".to_owned())
}
