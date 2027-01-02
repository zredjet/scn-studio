//! AI の接続先・キー管理・タスク実行・提案・下書き・プロット支援・要約・取り消しの Tauri コマンド。

pub(crate) mod adopt;
pub(crate) mod compare;
pub(crate) mod connections;
pub(crate) mod history;
pub(crate) mod tasks;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use scn_core::Project;
use scn_core::ai::{self, KeyStore, MachineSettings, SystemKeys};
use tauri::{AppHandle, Emitter, Manager};

use crate::{AiRunGuard, AppState, locked, open_workspace};

/// 端末の AI の設定（アプリの設定のフォルダの `ai.toml`）。作品フォルダには書かない。
pub(crate) fn ai_settings_file(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|d| d.join(ai::MACHINE_SETTINGS_FILE))
        .map_err(|e| format!("アプリの設定のフォルダが分かりません：{e}"))
}

/// 端末の AI 設定を読み、壊れている・読めないときは既定値で続行せずエラーにする（fail-closed。D093）。
pub(crate) fn read_machine_settings_strict_at(path: &Path) -> Result<MachineSettings, String> {
    let (machine, problem) = ai::read_machine_settings(path);
    if let Some(problem) = problem {
        return Err(format!("{problem}。設定を直すか消してから実行します"));
    }
    Ok(machine)
}

pub(crate) fn read_machine_settings_strict(app: &AppHandle) -> Result<MachineSettings, String> {
    read_machine_settings_strict_at(&ai_settings_file(app)?)
}

pub(super) fn project_ai_settings(state: &AppState) -> Result<scn_core::project::Settings, String> {
    let mut guard = locked(&state.workspace)?;
    Ok(open_workspace(&mut guard)?.project().settings.clone())
}

pub(super) fn ai_decls(
    state: &AppState,
) -> Result<Vec<scn_core::project::AiConnectionDecl>, String> {
    Ok(ai::effective_decls_for(&project_ai_settings(state)?))
}

pub(crate) fn ensure_known_connection(
    settings: &scn_core::project::Settings,
    name: &str,
) -> Result<(), String> {
    if settings.broken_ai.iter().any(|b| b == name) {
        return Err(format!(
            "[ai.{name}] の定義に誤りがあります（project.toml を直します）"
        ));
    }
    if !ai::effective_decls_for(settings)
        .iter()
        .any(|d| d.name == name)
    {
        return Err(format!("接続先「{name}」が見つかりません"));
    }
    Ok(())
}

/// 今の作品フォルダ（組み込みの `local`・`cloud` を含む）の接続先のエンドポイントか（キーと制限は、そのエンドポイントにだけ書く）。
/// `model` を入れる前でもキー保存や制限の切替ができるよう `resolve_for_models` で確認する（D093）。
pub(super) fn known_endpoint(
    state: &AppState,
    app: &AppHandle,
    endpoint: &str,
) -> Result<(), String> {
    let machine = read_machine_settings_strict(app)?;
    let known = ai_decls(state)?
        .iter()
        .filter_map(|d| ai::resolve_for_models(d, &machine).ok())
        .any(|c| c.endpoint == endpoint);
    if known {
        Ok(())
    } else {
        Err(format!(
            "接続先のエンドポイント「{endpoint}」が見つかりません"
        ))
    }
}

pub(super) fn try_update_ai_settings(
    state: &AppState,
    app: &AppHandle,
    change: impl FnOnce(&mut MachineSettings) -> Result<(), String>,
) -> Result<(), String> {
    let _guard = locked(&state.ai_settings_lock)?;
    let path = ai_settings_file(app)?;
    let (mut machine, problem) = ai::read_machine_settings(&path);
    if let Some(problem) = problem {
        // 読めないファイルを、既定の値で通知なしに上書きしない。
        return Err(format!(
            "{problem}。書き換えません（直すか消してから、もう一度行います）"
        ));
    }
    change(&mut machine)?;
    ai::write_machine_settings(&path, &machine)
        .map_err(|e| format!("AIの端末の設定を書けません：{e}"))?;
    // 設定変更前の凍結比較スナップショット・バッチ計画を即時無効化する（D104）。
    crate::state::clear_all_prepared(state);
    let _ = app.emit("ai-connections-changed", ());
    Ok(())
}

pub(super) fn update_ai_settings(
    state: &AppState,
    app: &AppHandle,
    change: impl FnOnce(&mut MachineSettings),
) -> Result<(), String> {
    try_update_ai_settings(state, app, |m| {
        change(m);
        Ok(())
    })
}

/// 実行エラーを `.cache/ai-history.json` へ失敗記録すべきか（送信前拒否・キャンセルは記録しない）。
pub(crate) fn should_record_run_error(err: &ai::RunError) -> bool {
    !matches!(
        err,
        ai::RunError::Unconfirmed
            | ai::RunError::Context(_)
            | ai::RunError::Unsupported(_)
            | ai::RunError::Ai(
                ai::AiError::Cancelled
                    | ai::AiError::CloudNotAllowed(_)
                    | ai::AiError::NoKey(_)
                    | ai::AiError::Insecure
            )
    )
}

/// 走る回の取り消しの旗を登録する（外れるときに消す）。始まる前に届いた取り消しも検出する。
/// 同一ウィンドウ内での重複 `run` ID 登録は拒否し、キャンセル取り違えを防ぐ（T6-09、D104）。
pub(crate) fn register_ai_run<'a>(
    state: &'a AppState,
    owner: &str,
    run: u64,
) -> Result<(Arc<AtomicBool>, AiRunGuard<'a>), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut slot = locked(&state.ai_cancel)?;
    if slot.running.iter().any(|(o, r, _)| o == owner && *r == run) {
        return Err(format!(
            "同じ実行番号（{run}）がすでに実行中です（やり直してください）"
        ));
    }
    if let Some(at) = slot.early.iter().position(|(o, r)| o == owner && *r == run) {
        slot.early.remove(at);
        cancel.store(true, Ordering::Relaxed);
    }
    slot.running
        .push((owner.to_owned(), run, Arc::clone(&cancel)));
    Ok((
        cancel,
        AiRunGuard {
            state,
            owner: owner.to_owned(),
            run,
        },
    ))
}

/// 接続先のキー。クラウドの送信が無効ならキーチェーンには触れずエラーにする。
/// キーの要らないローカルの OpenAI 互換は、キーチェーンを読めなくても続ける。
pub(crate) fn key_for(conn: &ai::Connection) -> Result<Option<String>, String> {
    if conn.cloud && !conn.allowed {
        return Err(ai::AiError::CloudNotAllowed(conn.name.clone()).to_string());
    }
    // 外部 CLI で呼ぶなら、キーは使わない（T4-26、D094）。
    if conn.via.is_cli() {
        return Ok(None);
    }
    match SystemKeys.get(&conn.endpoint) {
        Ok(key) => Ok(key),
        Err(_) if !conn.cloud && conn.provider == ai::Provider::OpenaiCompatible => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// タスクの接続先（個別上書き → 一括 → 役割プロファイル → 定義 → 既定 → 自動フォールバック。D093・D104）を解決する。
pub(crate) fn task_connection(
    project: &Project,
    machine: &MachineSettings,
    task: &ai::AiTask,
) -> Result<ai::Connection, String> {
    ai::task_connection_for(&project.settings, machine, &SystemKeys, task).map(|(c, _)| c)
}

/// タスクの接続先と実効役割をまとめて解決する（履歴記録・比較・バッチ用。T6-07・T6-08、D104）。
pub(crate) fn task_connection_with_role(
    project: &Project,
    machine: &MachineSettings,
    task: &ai::AiTask,
) -> Result<(ai::Connection, Option<ai::ModelRole>), String> {
    let detailed =
        ai::task_connection_detailed_with_keys(&project.settings, machine, &SystemKeys, None, task);
    detailed
        .connection
        .map(|conn| (conn, detailed.effective_role))
}
