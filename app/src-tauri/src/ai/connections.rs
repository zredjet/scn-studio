//! AI 接続先・端末上書き・API キー・外部 CLI 確認・モデル一覧・接続テストの Tauri コマンド。

use std::sync::Arc;

use scn_core::ai::{self, KeyStore, MachineSettings, SystemKeys};
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State, WebviewWindow};

use super::{
    ai_settings_file, ensure_known_connection, key_for, known_endpoint, project_ai_settings,
    read_machine_settings_strict, register_ai_run, try_update_ai_settings, update_ai_settings,
};
use crate::{AppState, json_response, to_json};

/// 環境設定の接続先の一覧。キーそのものは渡さない（あるかどうかだけ）。キーチェーンを読む（確認ダイアログが
/// 出ることがある）ので、メインスレッドでは動かさない。
#[tauri::command(async)]
pub(crate) fn ai_connections(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let project = {
        let mut guard = crate::locked(&state.workspace)?;
        crate::open_workspace(&mut guard)?.project().clone()
    };
    let (machine, settings_problem) = ai::read_machine_settings(&ai_settings_file(&app)?);
    let (connections, key_problem_conn) =
        ai::connection_statuses_for(&project.settings, &machine, &SystemKeys);
    let eff_tasks = ai::effective_tasks_for(&project);
    let (roles, key_problem_roles) =
        ai::role_statuses_for(&project.settings, &machine, &SystemKeys, &eff_tasks);
    json_response(&json!({
        "connections": to_json(&connections, "接続先")?,
        "roles": to_json(&roles, "役割プロファイル")?,
        "has_active_roles": machine.has_active_roles(),
        "active_connection": machine.active_connection(),
        "cloud_confirm": machine.cloud.confirm_before_send,
        "task_override_count": machine.task_override_count(),
        "settings_problem": settings_problem,
        "key_problem": key_problem_conn.or(key_problem_roles),
    }))
}

/// 役割別モデルプロファイル（高速／執筆／精密）を設定・解除する（T6-07、D104）。
/// `connection` が空・None なら解除する。`model` 指定時は対象接続先の現在の `via`・`provider` を紐づけて保存し、
/// 後日 API⇔CLI 切替時のモデル誤送信を fail-closed 検知する。
/// 思考量やトークン上限のみの変更でモデルを変更していない場合（`confirm_model != Some(true)`）は、
/// 既存の `expected_via`・`expected_provider` を保持して不一致モデルの暗黙再承認を防ぐ。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn set_ai_role_profile(
    role: ai::ModelRole,
    connection: Option<String>,
    model: Option<String>,
    effort: Option<ai::EffortOverride>,
    context_tokens: Option<u64>,
    output_tokens: Option<u64>,
    confirm_model: Option<bool>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let clean_conn = connection
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let settings = project_ai_settings(&state)?;
    if let Some(name) = clean_conn.as_deref() {
        ensure_known_connection(&settings, name)?;
    }
    let clean_model = model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    try_update_ai_settings(&state, &app, |m| {
        let (expected_via, expected_provider) = if let (Some(name), Some(model_str)) =
            (clean_conn.as_deref(), clean_model.as_deref())
        {
            let prev = m.roles.get(&role);
            let same_conn_and_model = prev.and_then(|p| p.connection_name()) == Some(name)
                && prev.and_then(|p| p.model_override()) == Some(model_str);
            if confirm_model != Some(true)
                && same_conn_and_model
                && let Some(prev_prof) = prev
                && prev_prof.expected_via.is_some()
            {
                (prev_prof.expected_via, prev_prof.expected_provider)
            } else {
                let decls = ai::effective_decls_for(&settings);
                let decl = decls
                    .iter()
                    .find(|d| d.name == name)
                    .ok_or_else(|| format!("接続先「{name}」が見つかりません"))?;
                let resolved = ai::resolve_for_models(decl, m).map_err(|e| {
                    format!(
                        "接続先「{name}」の設定を解決できないため役割専用モデルを保存できません：{e}"
                    )
                })?;
                (
                    Some(resolved.via),
                    (resolved.via == ai::Via::Api).then_some(resolved.provider),
                )
            }
        } else {
            (None, None)
        };
        m.set_role_profile(
            role,
            ai::RoleProfile {
                connection: clean_conn,
                model: clean_model,
                expected_via,
                expected_provider,
                effort: effort.unwrap_or_default(),
                context_tokens,
                output_tokens,
            },
        );
        Ok(())
    })
}

/// この端末での、接続先の種類（D093）・URL・モデル・コンテキスト長（T4-1）・出力トークンの上限（T4-10）・構造化出力（T4-2）の上書き。
/// 空なら上書きをやめる。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn set_ai_override(
    name: String,
    provider: Option<ai::Provider>,
    base_url: Option<String>,
    model: Option<String>,
    context_tokens: Option<u64>,
    output_tokens: Option<u64>,
    structured_output: Option<bool>,
    effort: Option<ai::Effort>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let settings = project_ai_settings(&state)?;
    ensure_known_connection(&settings, &name)?;
    update_ai_settings(&state, &app, |m| {
        m.set_override(
            &name,
            ai::Override {
                provider,
                base_url,
                model,
                context_tokens,
                output_tokens,
                structured_output,
                effort,
                via: None,
                cli: None,
                ..ai::Override::default()
            },
        );
    })
}

/// この端末で、すべてのタスクに一括で使う接続先を選ぶ（None ならタスク定義どおり。D093）。
#[tauri::command]
pub(crate) fn set_ai_active_connection(
    connection: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    if let Some(name) = connection
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        let settings = project_ai_settings(&state)?;
        ensure_known_connection(&settings, name)?;
    }
    update_ai_settings(&state, &app, |m| {
        m.set_active_connection(connection.as_deref())
    })
}

/// この端末のタスク個別の接続先の上書きをすべて解除する（D093）。
#[tauri::command]
pub(crate) fn clear_ai_task_connections(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    update_ai_settings(&state, &app, MachineSettings::clear_task_connections)
}

/// クラウドへ送る前に毎回送信内容を確認するかを変える（D093。既定は偽）。
#[tauri::command]
pub(crate) fn set_ai_cloud_confirm(
    confirm: bool,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    update_ai_settings(&state, &app, |m| m.set_cloud_confirm(confirm))
}

/// この端末での呼び方（API キーか外部 CLI：Claude Code・Codex・AGY）と CLI の場所（T4-26、N3、D094）。ほかの上書きは残す。
#[tauri::command]
pub(crate) fn set_ai_via(
    name: String,
    via: ai::Via,
    cli: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let settings = project_ai_settings(&state)?;
    ensure_known_connection(&settings, &name)?;
    update_ai_settings(&state, &app, |m| m.set_via(&name, via, cli.as_deref()))
}

/// 外部 CLI（Claude Code・Codex・AGY）を確認する（見つかった場所とバージョンと、ログインの様子。T4-26、D094）。
/// ログインの様子が分からないときは null を返し、「接続を試す」で確認する。
#[tauri::command]
pub(crate) async fn ai_cli_check(via: ai::Via, cli: Option<String>) -> Result<Value, String> {
    let Some(default_name) = via.cli_name() else {
        return Err("API 呼び出しでは CLI を確認できません".to_owned());
    };
    tauri::async_runtime::spawn_blocking(move || {
        let path = ai::find_cli_for(via, cli.as_deref()).ok_or_else(|| match cli.as_deref() {
            Some(p) if !p.trim().is_empty() => format!("{} が見つかりません", p.trim()),
            _ => format!("{default_name} が見つかりません（インストールするか、場所を書きます）"),
        })?;
        let version = ai::cli_version_for(via, &path, std::time::Duration::from_secs(15))
            .map_err(|e| e.to_string())?;
        // ログインしているか（LLM は呼ばない。分からなければ null で、「接続を試す」で確認する）。
        let logged_in = ai::cli_logged_in_for(via, &path, std::time::Duration::from_secs(15));
        Ok(json!({
            "path": path.display().to_string(),
            "version": version,
            "logged_in": logged_in,
        }))
    })
    .await
    .map_err(|e| format!("CLI を確認できません：{e}"))?
}

/// この端末から、クラウドのエンドポイントへ送ることを許可する・やめる。
#[tauri::command]
pub(crate) fn set_ai_cloud_allowed(
    endpoint: String,
    allowed: bool,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    known_endpoint(&state, &app, &endpoint)?;
    update_ai_settings(&state, &app, |m| m.set_cloud_allowed(&endpoint, allowed))
}

/// キーを OS のキーチェーンに保存する（フロントからコアへ渡すだけで、返さない）。
#[tauri::command(async)]
pub(crate) fn set_ai_key(
    endpoint: String,
    key: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    if endpoint.starts_with("cli ") {
        return Err(
            "CLI 経由の接続先では API キーを保存しません（CLI 側のログインを使います）".to_owned(),
        );
    }
    known_endpoint(&state, &app, &endpoint)?;
    SystemKeys.set(&endpoint, &key).map_err(|e| e.to_string())?;
    crate::state::clear_all_prepared(&state);
    let _ = app.emit("ai-connections-changed", ());
    Ok(())
}

#[tauri::command(async)]
pub(crate) fn delete_ai_key(
    endpoint: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    if endpoint.starts_with("cli ") {
        return Err("CLI 経由の接続先では API キーを使いません".to_owned());
    }
    known_endpoint(&state, &app, &endpoint)?;
    SystemKeys.delete(&endpoint).map_err(|e| e.to_string())?;
    crate::state::clear_all_prepared(&state);
    let _ = app.emit("ai-connections-changed", ());
    Ok(())
}

/// 接続先に入っているモデルの一覧（OpenAI 互換・Anthropic API・AGY CLI。T4-23、D093、D094）。
/// この端末での上書きを適用した接続先へ依頼し（model が無くてもよい）、照合キー（`base_url`）と一緒に返す。
#[tauri::command]
pub(crate) async fn ai_models(
    name: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<serde_json::Value, String> {
    let settings = project_ai_settings(&state)?;
    ensure_known_connection(&settings, &name)?;
    let machine = read_machine_settings_strict(&app)?;
    let decls = ai::effective_decls_for(&settings);
    let decl = decls
        .iter()
        .find(|d| d.name == name)
        .ok_or_else(|| format!("接続先「{name}」が見つかりません"))?;
    let conn = ai::resolve_for_models(decl, &machine)?;
    let base_url = if conn.via == ai::Via::Agy {
        format!("agy:{}", conn.cli.as_deref().unwrap_or(""))
    } else {
        conn.base_url.clone()
    };
    let options = ai::CallOptions {
        connect_timeout: std::time::Duration::from_secs(5),
        idle_timeout: std::time::Duration::from_secs(20),
    };
    let listed = tauri::async_runtime::spawn_blocking(move || {
        if conn.cloud && !conn.allowed {
            return Ok(Err(ai::AiError::CloudNotAllowed(conn.name)));
        }
        let key = if conn.via.is_cli() {
            None
        } else {
            key_for(&conn)?
        };
        Ok::<_, String>(ai::list_models(&conn, key.as_deref(), &options))
    })
    .await
    .map_err(|e| format!("モデルの一覧を読めません：{e}"))??;
    Ok(match listed {
        Ok(names) => json!({ "base_url": base_url, "names": names, "error": null }),
        Err(e) => json!({ "base_url": base_url, "names": null, "error": e.to_string() }),
    })
}

/// 接続を試す：決まった短い問い（`ai::test_request`）を送り、応答とトークン数と時間を返す。
/// 呼び出しは別のスレッドで行い、その間もほかのコマンドが動く。`run` は画面が付けた回の番号（取り消しに使う）。
/// `confirmed_destination` はクラウド確認が有効なときに人が確認した送信先（`Connection::destination`）。
#[tauri::command]
pub(crate) async fn ai_test(
    name: String,
    run: u64,
    confirmed_destination: Option<String>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    // 取り消しの旗は最初に登録する（作品やキーチェーンを読む間に届いた取り消しも効くように）。
    let (cancel, _registered) = register_ai_run(&state, window.label(), run)?;
    let settings = project_ai_settings(&state)?;
    ensure_known_connection(&settings, &name)?;
    let machine = read_machine_settings_strict(&app)?;
    let decls = ai::effective_decls_for(&settings);
    let decl = decls
        .iter()
        .find(|d| d.name == name)
        .ok_or_else(|| format!("接続先「{name}」が見つかりません"))?;
    let conn = ai::resolve(decl, &machine).and_then(ai::reject_placeholder_model)?;
    if conn.cloud && !conn.allowed {
        return Err(ai::AiError::CloudNotAllowed(conn.name).to_string());
    }
    if conn.cloud
        && (conn.confirm_before_send || confirmed_destination.is_some())
        && confirmed_destination.as_deref() != Some(conn.destination().as_str())
    {
        return Err(format!(
            "{} はクラウド（{} · {}）へ送ります。送信内容を確認してから試します",
            conn.name,
            conn.endpoint,
            conn.model_label()
        ));
    }
    let flag = Arc::clone(&cancel);
    let (done, elapsed) = tauri::async_runtime::spawn_blocking(move || {
        let key = key_for(&conn)?;
        let started = std::time::Instant::now();
        let done = ai::complete(
            &conn,
            key.as_deref(),
            &ai::test_request(),
            &ai::CallOptions::default(),
            &flag,
            &mut |_| {},
        );
        Ok::<_, String>((done, started.elapsed()))
    })
    .await
    .map_err(|e| format!("接続を試せません：{e}"))??;
    let done = done.map_err(|e| e.to_string())?;
    json_response(&json!({
        "text": done.text,
        "usage": to_json(&done.usage, "トークン数")?,
        "stop_reason": done.stop_reason,
        "thinking_chars": done.thinking_chars,
        "elapsed_ms": u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
    }))
}
