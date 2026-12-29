//! AI の接続先・キー管理・タスク実行・提案・下書き・プロット支援・要約・取り消しの Tauri コマンド。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use scn_core::Project;
use scn_core::ai::{self, KeyStore, MachineSettings, SystemKeys};
use scn_core::analyze;
use scn_core::line_id::LineIdGenerator;
use scn_core::workspace::{FileChange, Workspace};
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{
    ANALYZE_STACK_SIZE, AiRunGuard, Analyzed, AppState, analyze_summary, json_response, locked,
    open_workspace, refuse_during_auto, to_json,
};

// ---- AIの接続（T3-5、D066） ----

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

fn project_ai_settings(state: &AppState) -> Result<scn_core::project::Settings, String> {
    let mut guard = locked(&state.workspace)?;
    Ok(open_workspace(&mut guard)?.project().settings.clone())
}

fn ai_decls(state: &AppState) -> Result<Vec<scn_core::project::AiConnectionDecl>, String> {
    Ok(ai::effective_decls_for(&project_ai_settings(state)?))
}

fn ensure_known_connection(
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

/// 今の作品フォルダ（組み込みの `local`・`cloud` を含む）の接続先の行き先か（キーと制限は、その行き先にだけ書く）。
/// `model` を入れる前でもキー保存や制限の切替ができるよう `resolve_for_models` で確かめる（D093）。
fn known_endpoint(state: &AppState, app: &AppHandle, endpoint: &str) -> Result<(), String> {
    let machine = read_machine_settings_strict(app)?;
    let known = ai_decls(state)?
        .iter()
        .filter_map(|d| ai::resolve_for_models(d, &machine).ok())
        .any(|c| c.endpoint == endpoint);
    if known {
        Ok(())
    } else {
        Err(format!("接続先の行き先「{endpoint}」が見つかりません"))
    }
}

fn update_ai_settings(
    state: &AppState,
    app: &AppHandle,
    change: impl FnOnce(&mut MachineSettings),
) -> Result<(), String> {
    let _guard = locked(&state.ai_settings_lock)?;
    let path = ai_settings_file(app)?;
    let (mut machine, problem) = ai::read_machine_settings(&path);
    if let Some(problem) = problem {
        // 読めないファイルを、既定の値で黙って上書きしない。
        return Err(format!(
            "{problem}。書き換えません（直すか消してから、もう一度行います）"
        ));
    }
    change(&mut machine);
    ai::write_machine_settings(&path, &machine)
        .map_err(|e| format!("AIの端末の設定を書けません：{e}"))
}

/// 環境設定の接続先の一覧。キーそのものは渡さない（あるかどうかだけ）。キーチェーンを読む（確認の窓が
/// 出ることがある）ので、メインスレッドでは動かさない。
#[tauri::command(async)]
pub(crate) fn ai_connections(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let settings = project_ai_settings(&state)?;
    let (machine, settings_problem) = ai::read_machine_settings(&ai_settings_file(&app)?);
    let (connections, key_problem) = ai::connection_statuses_for(&settings, &machine, &SystemKeys);
    json_response(&json!({
        "connections": to_json(&connections, "接続先")?,
        "active_connection": machine.active_connection(),
        "cloud_confirm": machine.cloud.confirm_before_send,
        "task_override_count": machine.task_override_count(),
        "settings_problem": settings_problem,
        "key_problem": key_problem,
    }))
}

/// この端末での、接続先の種類（D093）・URL・モデル・文脈の長さ（T4-1）・返す分の上限（T4-10）・構造化出力（T4-2）の上書き。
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

/// クラウドへ送る前に毎回送る中身を確認するかを変える（D093。既定は偽）。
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

/// 外部 CLI（Claude Code・Codex・AGY）を確かめる（見つかった場所と版と、ログインの様子。T4-26、D094）。
/// ログインの様子が分からないときは null を返し、「接続を試す」で確かめる。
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
        // ログインしているか（LLM は呼ばない。分からなければ null で、「接続を試す」で確かめる）。
        let logged_in = ai::cli_logged_in_for(via, &path, std::time::Duration::from_secs(15));
        Ok(json!({
            "path": path.display().to_string(),
            "version": version,
            "logged_in": logged_in,
        }))
    })
    .await
    .map_err(|e| format!("CLI を確かめられません：{e}"))?
}

/// この端末から、クラウドの行き先へ送ることを許可する・やめる。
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
    SystemKeys.set(&endpoint, &key).map_err(|e| e.to_string())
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
    SystemKeys.delete(&endpoint).map_err(|e| e.to_string())
}

/// 接続先に入っているモデルの一覧（OpenAI 互換・Anthropic API・AGY CLI。T4-23、D093、D094）。
/// この端末での上書きを当てた接続先へ頼み（model が無くてもよい）、照合キー（`base_url`）と一緒に返す。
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
/// `confirmed_destination` はクラウド確認が有効なときに人が確かめた送り先（`Connection::destination`）。
#[tauri::command]
pub(crate) async fn ai_test(
    name: String,
    run: u64,
    confirmed_destination: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    // 取り消しの旗は最初に登録する（作品やキーチェーンを読む間に届いた取り消しも効くように）。
    let (cancel, _registered) = register_ai_run(&state, run)?;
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
            "{} はクラウド（{} · {}）へ送ります。送る中身を確かめてから試します",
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

/// 走る回の取り消しの旗を登録する（外れるときに消す）。始まる前に届いた取り消しも拾う。
pub(crate) fn register_ai_run(
    state: &AppState,
    run: u64,
) -> Result<(Arc<AtomicBool>, AiRunGuard<'_>), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut slot = locked(&state.ai_cancel)?;
    if let Some(at) = slot.early.iter().position(|r| *r == run) {
        slot.early.remove(at);
        cancel.store(true, Ordering::Relaxed);
    }
    slot.running.push((run, Arc::clone(&cancel)));
    Ok((cancel, AiRunGuard { state, run }))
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

/// タスクの接続先（個別上書き → 一括 → 定義の `model` → 既定、未設定なら自動フォールバック。D093）を解決する。
pub(crate) fn task_connection(
    project: &Project,
    machine: &MachineSettings,
    task: &ai::AiTask,
) -> Result<ai::Connection, String> {
    ai::task_connection_for(&project.settings, machine, &SystemKeys, task).map(|(c, _)| c)
}

/// AI実行の画面のタスクの一覧（T3-7、D093）：組み込みタスクを自動補完し、接続先の様子と実行できるかを返す。
/// キーチェーンの参照を含むため、メインスレッドでは動かさない。
#[tauri::command(async)]
pub(crate) fn ai_tasks(state: State<'_, AppState>, app: AppHandle) -> Result<Response, String> {
    let project = {
        let mut guard = locked(&state.workspace)?;
        open_workspace(&mut guard)?.project().clone()
    };
    let (machine, settings_problem) = ai::read_machine_settings(&ai_settings_file(&app)?);
    let eff_decls = ai::effective_decls_for(&project.settings);
    let ready = if settings_problem.is_some() {
        BTreeSet::new()
    } else {
        ai::ready_connections_excluding(
            &project.settings.ai,
            &project.settings.broken_ai,
            &machine,
            Some(&SystemKeys),
        )
    };
    let eff_tasks = ai::effective_tasks_for(&project);
    let tasks: Vec<Value> = eff_tasks
        .iter()
        .map(|task| {
            let (conn, source) = if let Some(problem) = &settings_problem {
                (
                    Err(format!("{problem}。設定を直すか消してから実行します")),
                    None,
                )
            } else {
                ai::task_connection_resolved_for(&project.settings, &machine, &ready, task)
            };
            json!({
                "task": task,
                // どこで決めた接続先か（個別・一括・自動・定義・既定。T4-1、D093）。
                "source": source,
                "override": if settings_problem.is_some() {
                    None
                } else {
                    machine.task_connection_override(&task.id).map(str::to_owned)
                },
                "connection": conn.as_ref().ok().map(|c| json!({
                    "name": c.name,
                    "model": c.model_label(),
                    // 人がクラウドへ送ることを確かめる単位（行き先とモデル。T4-1）。
                    "destination": c.destination(),
                    "cloud": c.cloud,
                    "allowed": c.allowed,
                    "confirm_before_send": c.confirm_before_send,
                    "context_tokens": c.context_tokens,
                })),
                "connection_problem": conn.err(),
                // 自律は章を選んで `ai_auto` で実行する（T3-9）。
                "unsupported": if task.level == ai::TaskLevel::Auto {
                    None
                } else {
                    ai::runnable(task).err()
                },
            })
        })
        .collect();
    // タスクに選べる接続先（組み込みの local・cloud を含む。T4-1、D093）。
    let connections: Vec<Value> = eff_decls
        .iter()
        .map(|decl| {
            let conn = ai::resolve_for_models(decl, &machine);
            json!({
                "name": decl.name,
                "cloud": conn.as_ref().ok().map(|c| c.cloud),
                "ready": ready.contains(&decl.name),
            })
        })
        .collect();
    json_response(&json!({
        "tasks": tasks,
        "connections": connections,
        "active_connection": if settings_problem.is_some() { None } else { machine.active_connection() },
        "task_override_count": if settings_problem.is_some() { 0 } else { machine.task_override_count() },
        "settings_problem": settings_problem,
    }))
}

/// この端末で、タスクに使う接続先を選ぶ（T4-1、D093）。`connection` が無ければ一括または定義のまま。
#[tauri::command]
pub(crate) fn set_ai_task_connection(
    task: String,
    connection: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let project = {
        let mut guard = locked(&state.workspace)?;
        open_workspace(&mut guard)?.project().clone()
    };
    if project.broken_ai_tasks.iter().any(|id| id == &task) {
        return Err(format!(
            "ai/{task}.yaml の定義に誤りがあるため変更できません（検証の画面で確かめます）"
        ));
    }
    if !ai::effective_tasks_for(&project)
        .iter()
        .any(|t| t.id == task)
    {
        return Err(format!("ai/{task}.yaml がありません"));
    }
    if let Some(name) = connection
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        ensure_known_connection(&project.settings, name)?;
    }
    update_ai_settings(&state, &app, |m| {
        m.set_task_connection(&task, connection.as_deref())
    })
}

/// タスクの定義（組み込み26タスクも自動補完する。破損した `ai/*.yaml` は組み込みで置き換えない。T3-10、D093、D095、D096）。
fn task_for(project: &Project, task: &str, route: Option<&str>) -> Result<ai::AiTask, String> {
    if project.broken_ai_tasks.iter().any(|id| id == task) {
        return Err(format!(
            "ai/{task}.yaml の定義に誤りがあるため実行できません（検証の画面で確かめます）"
        ));
    }
    let tasks = ai::effective_tasks_for(project);
    let definition = tasks
        .iter()
        .find(|t| t.id == task)
        .ok_or_else(|| format!("ai/{task}.yaml がありません"))?;
    // ネタ出しでは、方向性と数（JSON。T4-29）。書いていなければ既定の数で頼む。
    if definition.output == ai::TaskOutput::IdeaCandidates {
        let request: ai::IdeaRequest = route
            .and_then(|r| serde_json::from_str(r).ok())
            .unwrap_or_default();
        return Ok(ai::with_idea_request(definition, &request));
    }
    // あらすじ（T4-37）と箱の案（T4-38）では、対象のルートと方向性（箱の案では位置と数も。JSON。ルートの名前
    // だけでもよい）。
    if matches!(
        definition.output,
        ai::TaskOutput::Plot | ai::TaskOutput::PlotCandidates
    ) {
        let request: ai::PlotRequest = match route {
            Some(r) => serde_json::from_str(r).unwrap_or_else(|_| ai::PlotRequest {
                route: Some(r.to_owned()),
                ..Default::default()
            }),
            None => ai::PlotRequest::default(),
        };
        return Ok(ai::with_plot_request(definition, &request));
    }
    // キャラクター深掘りAIなど、設定DBエントリを対象にするタスク（T4-39・T4-40、D095・D096）。
    if definition.output == ai::TaskOutput::FieldCandidates {
        return match route.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => {
                let request: ai::FieldCandidatesRequest = serde_json::from_str(r)
                    .map_err(|e| format!("案出しの依頼を読めません：{e}"))?;
                if definition.id == "character_overhaul"
                    && !matches!(request, ai::FieldCandidatesRequest::Overhaul(_))
                {
                    return Err(
                        "一括見直しタスク（character_overhaul）には見直し用の依頼を指定してください"
                            .to_owned(),
                    );
                }
                ai::with_field_candidates_request(definition, project, &request)
            }
            None => Ok(definition.clone()),
        };
    }
    if definition.output == ai::TaskOutput::EntryQuestions {
        return match route.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => {
                let request: ai::EntryQuestionsRequest =
                    serde_json::from_str(r).unwrap_or_else(|_| ai::EntryQuestionsRequest {
                        entry: r.to_owned(),
                        ..Default::default()
                    });
                ai::with_entry_questions_request(definition, project, &request)
            }
            None => Ok(definition.clone()),
        };
    }
    if definition.output == ai::TaskOutput::Dialogue {
        return match route.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => {
                let request: ai::DialogueRequest = serde_json::from_str(r)
                    .map_err(|e| format!("試し掛け合いの依頼を読めません：{e}"))?;
                ai::with_dialogue_request(definition, project, &request)
            }
            None => Ok(definition.clone()),
        };
    }
    // 影響範囲スキャン（T4-41、D096）。
    if definition.output == ai::TaskOutput::ImpactFindings {
        return match route.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => {
                let request: ai::ImpactScanRequest = serde_json::from_str(r)
                    .map_err(|e| format!("影響範囲スキャンの依頼を読めません：{e}"))?;
                ai::with_impact_scan_request(definition, project, &request)
            }
            None => Ok(definition.clone()),
        };
    }
    Ok(match route.map(str::trim).filter(|r| !r.is_empty()) {
        Some(route) if ai::is_skeleton(definition) => ai::with_route(definition, route),
        // 設定の下書きでは、対象のエントリのパス（T4-5）。
        Some(path) if definition.output == ai::TaskOutput::Entries => {
            ai::with_entry_target(definition, project, path)?
        }
        _ => definition.clone(),
    })
}

/// 実行する前に、組み立てた文脈（送る中身と見積もり）を見る。保存していない本文も含む。
#[tauri::command(async)]
pub(crate) fn ai_prepare(
    task: String,
    scene: Option<String>,
    route: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let machine = read_machine_settings_strict(&app)?;
    let definition = task_for(&project, &task, route.as_deref())?;
    let definition = &definition;
    let conn = task_connection(&project, &machine, definition)?;
    let sources = ai::read_sources(&root);
    let assembled = thread::scope(|scope| {
        thread::Builder::new()
            .name("ai-context".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(&project);
                ai::assemble(
                    &project,
                    &ir,
                    &sources,
                    definition,
                    scene.as_deref(),
                    conn.budget(),
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "文脈の組み立てが途中で止まりました".to_owned())
    })?;
    json_response(&json!({
        "digest": ai::content_digest(&conn, &assembled),
        "assembled": to_json(&assembled, "文脈")?,
        "connection": {
            "name": conn.name,
            "model": conn.model_label(),
            "destination": conn.destination(),
            "cloud": conn.cloud,
            "allowed": conn.allowed,
            "confirm_before_send": conn.confirm_before_send,
            // 構造化出力（返す形）を実際に付けて送るか（Codex の entries など省略時は false。T4-2、D094）。
            "structured": conn.sends_structured_output(definition.output),
            // 考える量（T4-28。この端末の上書き。無ければ null）。
            "effort": conn.effort,
        },
    }))
}

/// AIタスクを実行する（T3-7。今は指摘の段階）。届いた文字の数を `ai-run-progress` で知らせる。シーン要約の
/// 結果は `.cache/summaries.json` に入れる。`run` は画面が付けた回の番号（取り消しに使う）。`digest` は人が
/// 確かめた送る中身の要約値（`ai_prepare`）。クラウドの接続先では、組み立て直した中身と同じときだけ送る。
#[tauri::command]
pub(crate) async fn ai_run(
    task: String,
    scene: Option<String>,
    route: Option<String>,
    run: u64,
    digest: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let (cancel, _registered) = register_ai_run(&state, run)?;
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let machine = read_machine_settings_strict(&app)?;
    let definition = task_for(&project, &task, route.as_deref())?;
    let emitter = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let conn = task_connection(&project, &machine, &definition)?;
        let key = key_for(&conn)?;
        thread::Builder::new()
            .name("ai-run".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn(move || {
                let ir = analyze(&project);
                let sources = ai::read_sources(&root);
                let mut received = 0usize;
                let mut last = std::time::Instant::now();
                let mut thinking = false;
                let outcome = ai::run_task(
                    &project,
                    &ir,
                    &sources,
                    &definition,
                    scene.as_deref(),
                    &conn,
                    key.as_deref(),
                    digest.as_deref(),
                    &ai::CallOptions::default(),
                    &cancel,
                    &mut |r| {
                        received += r.text().chars().count();
                        // 考えている間か（T4-2）。変わったときはすぐ知らせる。
                        let changed = thinking != r.thinking();
                        thinking = r.thinking();
                        if changed || last.elapsed() >= Duration::from_millis(200) {
                            last = std::time::Instant::now();
                            let _ = emitter.emit_to(
                                "main",
                                "ai-run-progress",
                                json!({ "run": run, "chars": received, "thinking": thinking }),
                            );
                        }
                    },
                );
                // シーンの要約は、要約を作った本文のハッシュと一緒にキャッシュへ。取り消した回は書かない。
                // 実行の間にほかの回が書いたかもしれないので、キャッシュを読み直してから足す。
                let mut stored = None;
                if let Ok(outcome) = &outcome
                    && !cancel.load(Ordering::Relaxed)
                    && let (Some(summary), Some(scene)) = (&outcome.summary, &outcome.scene)
                    && let Some(source) = ai::scene_source(&project, &ir, scene)
                {
                    let mut fresh = ai::read_sources(&root).summaries;
                    stored = Some(ai::store_summary(&root, &mut fresh, scene, source, summary));
                }
                (outcome, stored)
            })
            .map_err(|e| format!("実行のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "AIタスクの実行が途中で止まりました".to_owned())
    })
    .await
    .map_err(|e| format!("AIタスクを実行できません：{e}"))??;
    let (outcome, stored) = result;
    let outcome = outcome.map_err(|e| e.to_string())?;
    let mut value = to_json(&outcome, "実行の結果")?;
    if let Value::Object(map) = &mut value {
        map.insert(
            "summary_problem".to_owned(),
            json!(stored.and_then(Result::err)),
        );
    }
    json_response(&value)
}

/// 外部のAIエージェントが置いた提案（`ai/proposals/*.md`。T3-8）。
#[tauri::command]
pub(crate) fn proposal_files(state: State<'_, AppState>) -> Result<Response, String> {
    let root = {
        let mut guard = locked(&state.workspace)?;
        open_workspace(&mut guard)?.root().to_owned()
    };
    json_response(&to_json(&ai::read_proposal_files(&root), "提案")?)
}

/// 提案を今の本文（保存していない本文も）と照らす：ファイル、シーン、今の文、採用できるか、差分。
#[tauri::command(async)]
pub(crate) fn view_proposals(
    proposals: Vec<ai::Proposal>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let project = {
        let mut guard = locked(&state.workspace)?;
        open_workspace(&mut guard)?.project().clone()
    };
    let views = thread::scope(|scope| {
        thread::Builder::new()
            .name("proposals".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(&project);
                ai::view_proposals(&project, &ir, &proposals)
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "提案の照らし合わせが途中で止まりました".to_owned())
    })?;
    json_response(&to_json(&views, "提案")?)
}

/// 提案を採用する（人の操作。T3-8）：`text` を今の本文にして、採用できる行だけを置き換えて保存し、採用した行の
/// 出自を `ai` として書き足す。`disk` はフロントが知っているディスクの中身（外部の変更を見分ける）。
#[tauri::command]
pub(crate) fn adopt_proposals(
    file: String,
    text: String,
    disk: Option<String>,
    proposals: Vec<ai::Proposal>,
    task: String,
    model: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    refuse_during_auto(&state, workspace.root(), Some(&file))?;
    if !workspace.set_buffer(&file, &text) {
        return Err(format!("作品フォルダに無いファイルです：{file}"));
    }
    let adopted = {
        let mut generator = locked(&state.generator)?;
        let generator = generator.get_or_insert_with(LineIdGenerator::new);
        workspace
            .adopt_proposals(&file, &proposals, &task, &model, disk.as_deref(), generator)
            .map_err(|e| e.to_string())?
    };
    let skipped: Vec<Value> = adopted
        .skipped
        .iter()
        .map(|(line, reason)| json!({ "line": line, "reason": reason }))
        .collect();
    if let Some(deleted) = adopted.conflict {
        return json_response(
            &json!({ "kind": "conflict", "deleted": deleted, "skipped": skipped }),
        );
    }
    let Some(saved) = adopted.saved else {
        return json_response(&json!({ "kind": "none", "skipped": skipped }));
    };
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(workspace.project(), true, None)?;
    json_response(&json!({
        "kind": "saved",
        "text": saved.text,
        "applied": adopted.applied,
        "skipped": skipped,
        "provenance_problem": saved.provenance_problem,
        "summary": summary,
        "checks": checks,
    }))
}

/// 生成の下書きをスタブのシーンに書き込む（T3-9）：`text` を今の本文にして、本文の行を差し込み、`ai-draft` にして
/// 保存し、差し込んだ行の出自を `ai` として書き足す。`disk` はフロントが知っているディスクの中身。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_ai_draft(
    file: String,
    scene: String,
    body: Vec<String>,
    task: String,
    model: String,
    text: String,
    disk: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    refuse_during_auto(&state, workspace.root(), Some(&file))?;
    if !workspace.set_buffer(&file, &text) {
        return Err(format!("作品フォルダに無いファイルです：{file}"));
    }
    let written = {
        let mut generator = locked(&state.generator)?;
        let generator = generator.get_or_insert_with(LineIdGenerator::new);
        workspace
            .write_draft(
                &file,
                &scene,
                &body,
                &task,
                &model,
                disk.as_deref(),
                generator,
            )
            .map_err(|e| e.to_string())?
    };
    if let Some(reason) = written.refused {
        return json_response(&json!({ "kind": "refused", "reason": reason }));
    }
    if let Some(deleted) = written.conflict {
        return json_response(&json!({ "kind": "conflict", "deleted": deleted }));
    }
    let Some(saved) = written.saved else {
        return json_response(&json!({ "kind": "refused", "reason": "書き込めませんでした" }));
    };
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(workspace.project(), true, None)?;
    json_response(&json!({
        "kind": "saved",
        "text": saved.text,
        "ids": written.ids,
        "provenance_problem": saved.provenance_problem,
        "summary": summary,
        "checks": checks,
    }))
}

/// AI が書いた結果（T3-10）を、フロントの形にする：保存した本文、行ID、書いた後の検証、表示に要る分。
fn plot_response(
    workspace: &Workspace,
    written: &scn_core::workspace::PlotWritten,
) -> Result<Response, String> {
    plot_response_with(workspace, written, &[])
}

/// [`plot_response`] に、書いた章の前と後（プロット表示の取り消し。T4-37）を添える。
fn plot_response_with(
    workspace: &Workspace,
    written: &scn_core::workspace::PlotWritten,
    changes: &[FileChange],
) -> Result<Response, String> {
    if let Some(reason) = &written.written.refused {
        return json_response(&json!({ "kind": "refused", "reason": reason }));
    }
    if let Some(deleted) = written.written.conflict {
        return json_response(&json!({ "kind": "conflict", "deleted": deleted }));
    }
    let Some(saved) = &written.written.saved else {
        return json_response(&json!({ "kind": "refused", "reason": "書けませんでした" }));
    };
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(workspace.project(), true, None)?;
    json_response(&json!({
        "kind": "saved",
        "file": written.file,
        "text": saved.text,
        "ids": written.written.ids,
        "verification": written.checks,
        "provenance_problem": saved.provenance_problem,
        "summary": summary,
        "checks": checks,
        "changes": changes,
    }))
}

/// 提案ノードを採用する（人の操作。T3-10）：スタブを足し、選択肢を書き足して保存し、出自を記録して検証する。
#[tauri::command]
pub(crate) fn adopt_branch_proposal(
    proposal: ai::BranchProposal,
    task: String,
    model: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let file = analyze(workspace.project())
        .scenes
        .iter()
        .find(|s| s.id == proposal.from)
        .map(|s| s.file.clone());
    refuse_during_auto(&state, workspace.root(), file.as_deref())?;
    let written = {
        let mut generator = locked(&state.generator)?;
        let generator = generator.get_or_insert_with(LineIdGenerator::new);
        workspace
            .adopt_branch(&proposal, &task, &model, generator)
            .map_err(|e| e.to_string())?
    };
    plot_response(workspace, &written)
}

/// ルートの骨格を書く（T3-10）：`file` の章（`new_chapter` なら、その名前の新しい章を作って）の末尾に、スタブの
/// シーンを足して保存する。新しい章に書けなければ、作った章を消す。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_ai_skeleton(
    file: Option<String>,
    new_chapter: Option<String>,
    scenes: Vec<ai::SkeletonScene>,
    route: Option<String>,
    task: String,
    model: String,
    adopted: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    refuse_during_auto(&state, workspace.root(), file.as_deref())?;
    // プロット表示で選んだ候補だけを書く（T4-37）：採用しなかった候補へのジャンプは除く。
    let scenes = if adopted == Some(true) {
        let mut known: std::collections::BTreeSet<String> = analyze(workspace.project())
            .scenes
            .iter()
            .map(|s| s.id.clone())
            .collect();
        known.extend(scenes.iter().map(|s| s.id.clone()));
        ai::adopted_skeleton(&scenes, &known)
    } else {
        scenes
    };
    let before = file
        .as_deref()
        .and_then(|f| workspace.text(f))
        .map(str::to_owned);
    let (file, created) = match (file, new_chapter) {
        (_, Some(name)) => (
            workspace.add_chapter(&name).map_err(|e| e.to_string())?,
            true,
        ),
        (Some(file), None) => (file, false),
        (None, None) => return Err("書く章を選びます".to_owned()),
    };
    let route = route.as_deref().map(str::trim).filter(|r| !r.is_empty());
    let written = {
        let mut generator = locked(&state.generator)?;
        let generator = generator.get_or_insert_with(LineIdGenerator::new);
        workspace.write_skeleton(&file, &scenes, route, &task, &model, generator)
    };
    // 新しい章に書けなかったら（断った・入出力の誤り）、作った章を消す。
    if created && !written.as_ref().is_ok_and(|w| w.written.saved.is_some()) {
        let _ = workspace.delete_chapter(&file);
    }
    let written = written.map_err(|e| e.to_string())?;
    // 今ある章に書いたら、前と後（プロット表示の取り消し。T4-37）。
    let changes = match (&written.written.saved, before) {
        (Some(saved), Some(before)) if !created => vec![FileChange {
            path: written.file.clone(),
            before: Some(before),
            after: Some(saved.text.clone()),
        }],
        _ => Vec::new(),
    };
    plot_response_with(workspace, &written, &changes)
}

/// あらすじの下書き（AI の応答。T4-37）：空いていれば書き（`propose_only` なら書かない）、あれば案を返す。
#[tauri::command]
pub(crate) fn write_plot_draft(
    route: Option<String>,
    body: String,
    propose_only: bool,
    task: String,
    model: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let draft = workspace
        .write_plot_draft(route.as_deref(), &body, propose_only, &task, &model)
        .map_err(|e| e.to_string())?;
    json_response(&json!({
        "draft": draft,
        "provenance_problem": workspace.take_field_provenance_problem(),
    }))
}

/// あらすじの案を採用する（人の操作。T4-37）。
#[tauri::command]
pub(crate) fn adopt_plot_draft(
    route: Option<String>,
    file: Option<String>,
    seen: Option<String>,
    body: String,
    task: String,
    model: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let written = workspace
        .adopt_plot_draft(
            route.as_deref(),
            file.as_deref(),
            seen.as_deref(),
            &body,
            &task,
            &model,
        )
        .map_err(|e| e.to_string())?;
    json_response(&to_json(&written, "あらすじ")?)
}

/// 要約のずれ（T3-10）：シーン要約（`.cache/summaries.json` の、本文の変わっていないもの）とメタ情報の summary が
/// 違うシーン。
#[tauri::command(async)]
pub(crate) fn summary_drift(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let cache = ai::read_sources(&root).summaries;
    let ir = analyze(&project);
    // 章ごとの、要約を作り直すシーンの数（まとめて作り直すときに、送る回数として見せる）。
    let pending: BTreeMap<String, usize> = project
        .files
        .iter()
        .map(|f| {
            (
                f.path.clone(),
                ai::summaries_to_refresh(&project, &ir, &cache, Some(&f.path)).len(),
            )
        })
        .collect();
    json_response(&json!({
        "drift": to_json(&ai::summary_drift(&project, &ir, &cache), "要約のずれ")?,
        "pending": pending,
    }))
}

/// シーンのメタ情報の summary を書く（同期のずれの採用。T3-10）：`text` を今の本文にして summary の1行を書き換え、
/// 保存する。書く前のシーンの本文が要約を作った本文と同じなら、書いた後の本文で要約のキャッシュを書き直す（元の
/// 要約のまま。summary を書いただけで、作り直す要約にならないように）。違えば書き直さない（作り直すよう知らせる）。
#[tauri::command]
pub(crate) fn set_scene_summary(
    file: String,
    scene: String,
    summary: String,
    text: String,
    disk: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    refuse_during_auto(&state, workspace.root(), Some(&file))?;
    if !workspace.set_buffer(&file, &text) {
        return Err(format!("作品フォルダに無いファイルです：{file}"));
    }
    let root = workspace.root().to_owned();
    // 書く前の本文で作った要約か（キャッシュの要約と、その本文のハッシュ）。
    let fresh = ai::fresh_summary(
        workspace.project(),
        &analyze(workspace.project()),
        &ai::read_sources(&root).summaries,
        &scene,
    );
    let written = {
        let mut generator = locked(&state.generator)?;
        let generator = generator.get_or_insert_with(LineIdGenerator::new);
        workspace
            .set_scene_summary(&file, &scene, &summary, disk.as_deref(), generator)
            .map_err(|e| e.to_string())?
    };
    if let Some(reason) = written.refused {
        return json_response(&json!({ "kind": "refused", "reason": reason }));
    }
    if let Some(deleted) = written.conflict {
        return json_response(&json!({ "kind": "conflict", "deleted": deleted }));
    }
    let Some(saved) = written.saved else {
        return json_response(&json!({ "kind": "refused", "reason": "書けませんでした" }));
    };
    let ir = analyze(workspace.project());
    let cache_problem = match (fresh, ai::scene_source(workspace.project(), &ir, &scene)) {
        (Some(cached), Some(source)) => {
            let mut cache = ai::read_sources(&root).summaries;
            ai::store_summary(&root, &mut cache, &scene, source, &cached).err()
        }
        _ => Some(
            "要約を作った後に本文が変わっていたので、要約のキャッシュは書き直しません（要約を作り直します）"
                .to_owned(),
        ),
    };
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(workspace.project(), true, None)?;
    json_response(&json!({
        "kind": "saved",
        "text": saved.text,
        "summary": summary,
        "checks": checks,
        "cache_problem": cache_problem,
    }))
}

/// 章のシーンの要約をまとめて作り直す（同期。T3-10）：要約のキャッシュが無いか、本文が変わったシーンを本文の順に、
/// シーン要約のタスク（`task`）で要約してキャッシュに入れる。シーンごとに `ai-summarize-progress` で知らせる。
/// クラウドの接続先では、`confirmed_cloud`（人が送る中身を確かめた送り先。`Connection::destination`）に、その
/// 送り先が要る（確かめた後に接続先を選び直していれば断る。T4-1）。取り消しと端末設定の変更はシーンの合間で効く。
#[tauri::command]
pub(crate) async fn ai_summarize(
    task: String,
    file: String,
    run: u64,
    confirmed_cloud: Vec<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let (cancel, _registered) = register_ai_run(&state, run)?;
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let settings_path = ai_settings_file(&app)?;
    let machine = read_machine_settings_strict_at(&settings_path)?;
    let definition = task_for(&project, &task, None)?;
    if definition.output != ai::TaskOutput::Summary {
        return Err(format!(
            "{} はシーン要約のタスクではありません",
            definition.name
        ));
    }
    let emitter = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let conn = task_connection(&project, &machine, &definition)?;
        if conn.cloud && !conn.allowed {
            return Err(ai::AiError::CloudNotAllowed(conn.name).to_string());
        }
        if conn.cloud && conn.confirm_before_send && !confirmed_cloud.contains(&conn.destination()) {
            return Err(format!(
                "{} はクラウド（{}）へ送ります。送る中身を確かめてから実行します",
                definition.name, conn.name
            ));
        }
        let expected_dest = conn.destination();
        let key = key_for(&conn)?;
        thread::Builder::new()
            .name("ai-summarize".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn(move || {
                let ir = analyze(&project);
                let sources = ai::read_sources(&root);
                let targets =
                    ai::summaries_to_refresh(&project, &ir, &sources.summaries, Some(&file));
                let total = targets.len();
                let mut done = Vec::new();
                let mut problems = Vec::new();
                let mut stopped = None;
                for (i, scene) in targets.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        stopped = Some("取り消しました".to_owned());
                        break;
                    }
                    // 実行の途中で端末設定（クラウド許可・接続先・確認設定など）が変わっていれば止める（D093）。
                    let cur_machine = match read_machine_settings_strict_at(&settings_path) {
                        Ok(m) => m,
                        Err(e) => {
                            stopped = Some(e);
                            break;
                        }
                    };
                    let cur_conn = match task_connection(&project, &cur_machine, &definition) {
                        Ok(c) => c,
                        Err(e) => {
                            stopped = Some(e);
                            break;
                        }
                    };
                    if cur_conn.cloud && !cur_conn.allowed {
                        stopped = Some(ai::AiError::CloudNotAllowed(cur_conn.name).to_string());
                        break;
                    }
                    if cur_conn.cloud
                        && cur_conn.confirm_before_send
                        && !confirmed_cloud.contains(&cur_conn.destination())
                    {
                        stopped = Some(format!(
                            "実行の途中でクラウドの送信前確認が有効になりました（{} · {}）。設定を確かめてからやり直します",
                            cur_conn.name,
                            cur_conn.model_label()
                        ));
                        break;
                    }
                    if cur_conn.destination() != expected_dest {
                        stopped = Some(format!(
                            "実行の途中で接続先が変わりました（{} · {}）。設定を確かめてからやり直します",
                            cur_conn.name,
                            cur_conn.model_label()
                        ));
                        break;
                    }
                    let _ = emitter.emit_to(
                        "main",
                        "ai-summarize-progress",
                        json!({ "run": run, "scene": scene, "done": i, "total": total }),
                    );
                    // クラウドでは、人が確かめた（まとめて送る）ので、組み立てた中身の要約値を添える。
                    let assembled = ai::assemble(
                        &project,
                        &ir,
                        &sources,
                        &definition,
                        Some(scene),
                        conn.budget(),
                    );
                    let digest = ai::content_digest(&conn, &assembled);
                    match ai::run_task(
                        &project,
                        &ir,
                        &sources,
                        &definition,
                        Some(scene),
                        &conn,
                        key.as_deref(),
                        Some(&digest),
                        &ai::CallOptions::default(),
                        &cancel,
                        &mut |_| {},
                    ) {
                        Ok(outcome) if cancel.load(Ordering::Relaxed) => {
                            let _ = outcome;
                            stopped = Some("取り消しました".to_owned());
                            break;
                        }
                        Ok(outcome) => {
                            match (outcome.summary, ai::scene_source(&project, &ir, scene)) {
                                (Some(summary), Some(source)) => {
                                    let mut fresh = ai::read_sources(&root).summaries;
                                    match ai::store_summary(
                                        &root, &mut fresh, scene, source, &summary,
                                    ) {
                                        Ok(()) => done.push(scene.clone()),
                                        Err(e) => problems.push(format!("{scene}：{e}")),
                                    }
                                }
                                _ => problems.push(format!("{scene}：要約を読めませんでした")),
                            }
                        }
                        Err(ai::RunError::Ai(ai::AiError::Cancelled)) => {
                            stopped = Some("取り消しました".to_owned());
                            break;
                        }
                        Err(e) => problems.push(format!("{scene}：{e}")),
                    }
                }
                json!({ "done": done, "problems": problems, "stopped": stopped, "total": total })
            })
            .map_err(|e| format!("実行のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "要約の作り直しが途中で止まりました".to_owned())
    })
    .await
    .map_err(|e| format!("要約を作り直せません：{e}"))??;
    json_response(&result)
}

/// 走っている回（「接続を試す」と AI タスクの実行）を取り消す（次のデータの合間で止まる）。まだ始まっていなければ、
/// 始まったときに止める。
#[tauri::command]
pub(crate) fn cancel_ai(run: u64, state: State<'_, AppState>) -> Result<(), String> {
    /// 覚えておく、始まる前の取り消しの数。
    const EARLY_LIMIT: usize = 16;
    let mut slot = locked(&state.ai_cancel)?;
    if let Some((_, cancel)) = slot.running.iter().find(|(r, _)| *r == run) {
        cancel.store(true, Ordering::Relaxed);
    } else {
        slot.early.push(run);
        let over = slot.early.len().saturating_sub(EARLY_LIMIT);
        slot.early.drain(..over);
    }
    Ok(())
}
