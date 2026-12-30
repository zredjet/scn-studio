//! AI タスク一覧・接続先選択・文脈下見・タスク実行・キャンセルの Tauri コマンド。

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use scn_core::Project;
use scn_core::ai::{self, SystemKeys};
use scn_core::analyze;
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State, WebviewWindow};

use super::{
    ai_settings_file, ensure_known_connection, key_for, read_machine_settings_strict,
    register_ai_run, task_connection, update_ai_settings,
};
use crate::{ANALYZE_STACK_SIZE, AppState, json_response, locked, open_workspace, to_json};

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
pub(super) fn task_for(
    project: &Project,
    task: &str,
    route: Option<&str>,
    scene: Option<&str>,
) -> Result<ai::AiTask, String> {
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
    // カーソル位置の続き 3 方向数行提案（T5-07、D098）。
    if definition.output == ai::TaskOutput::ContinuationCandidates {
        return match route.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => {
                let request: ai::ContinueSceneRequest = serde_json::from_str(r)
                    .map_err(|e| format!("続き提案の依頼を読めません：{e}"))?;
                ai::with_continue_scene_request(definition, &request)
            }
            None => Ok(definition.clone()),
        };
    }
    // 影響確認のシーン修正案や選択範囲の言い換えなど、diff タスクへの構造化依頼（T5-05・T5-07、D098）。
    if definition.output == ai::TaskOutput::Diff {
        if let Some(r) = route.map(str::trim).filter(|r| !r.is_empty()) {
            let parsed_val = serde_json::from_str::<Value>(r)
                .map_err(|e| format!("差分タスクの依頼を読めません：{e}"))?;
            let kind = parsed_val.get("kind").and_then(Value::as_str);
            if definition.id == "impact_fix_scene" || kind == Some("impact_fix_scene") {
                if definition.id != "impact_fix_scene"
                    && !definition.context.contains(&ai::ContextItem::TargetEntry)
                {
                    return Err(format!(
                        "{} は変更元エントリを文脈に持たないためシーン修正案として実行できません",
                        definition.id
                    ));
                }
                let request: ai::ImpactFixSceneRequest = serde_json::from_value(parsed_val)
                    .map_err(|e| format!("シーン修正案の依頼を読めません：{e}"))?;
                if let Some(sc) = scene.map(str::trim).filter(|s| !s.is_empty())
                    && request.scene.trim() != sc
                {
                    return Err(format!(
                        "実行対象のシーン（{sc}）と依頼のシーン（{}）が一致しません",
                        request.scene.trim()
                    ));
                }
                return ai::with_impact_fix_scene_request(definition, project, &request);
            }
            if kind == Some("rephrase_selection") {
                let request: ai::RephraseSelectionRequest = serde_json::from_value(parsed_val)
                    .map_err(|e| format!("言い換えの依頼を読めません：{e}"))?;
                return ai::with_rephrase_selection_request(definition, &request);
            }
            return Err("差分タスクの依頼種別が正しくありません".to_owned());
        }
        if definition.id == "impact_fix_scene" {
            return Err("シーン修正案の依頼を指定してください".to_owned());
        }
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
    let definition = task_for(&project, &task, route.as_deref(), scene.as_deref())?;
    let definition = &definition;
    let conn = task_connection(&project, &machine, definition)?;
    let sources = ai::read_sources(&root);
    let assembled = thread::scope(|scope| {
        thread::Builder::new()
            .name("ai-context".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(&project);
                let opts =
                    ai::AssembleOptions::for_connection(&conn, definition, ai::PrefixMode::Compact);
                ai::assemble_with_options(
                    &project,
                    &ir,
                    &sources,
                    definition,
                    scene.as_deref(),
                    conn.budget(),
                    opts,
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
            // 構造化出力（返す形）を実際に付けて送るか（タスク単位で統一解決。T4-2・D094・D102）。
            "structured": conn.sends_structured_output_for_task(definition),
            // 考える量（T4-28。この端末の上書き。無ければ null）。
            "effort": conn.effort,
        },
    }))
}

/// AIタスクを実行する（T3-7。今は指摘の段階）。届いた文字の数を `ai-run-progress` で知らせる。シーン要約の
/// 結果は `.cache/summaries.json` に入れる。`run` は画面が付けた回の番号（取り消しに使う）。`digest` は人が
/// 確かめた送る中身の要約値（`ai_prepare`）。クラウドの接続先では、組み立て直した中身と同じときだけ送る。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ai_run(
    task: String,
    scene: Option<String>,
    route: Option<String>,
    run: u64,
    digest: Option<String>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let (cancel, _registered) = register_ai_run(&state, &owner, run)?;
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let machine = read_machine_settings_strict(&app)?;
    let definition = task_for(&project, &task, route.as_deref(), scene.as_deref())?;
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
                                &owner,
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

/// 走っている回（「接続を試す」と AI タスクの実行）を取り消す（次のデータの合間で止まる）。まだ始まっていなければ、
/// 始まったときに止める。
#[tauri::command]
pub(crate) fn cancel_ai(
    run: u64,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<(), String> {
    /// 覚えておく、始まる前の取り消しの数。
    const EARLY_LIMIT: usize = 16;
    let owner = window.label();
    let mut slot = locked(&state.ai_cancel)?;
    if let Some((_, _, cancel)) = slot
        .running
        .iter()
        .find(|(o, r, _)| o == owner && *r == run)
    {
        cancel.store(true, Ordering::Relaxed);
    } else {
        slot.early.push((owner.to_owned(), run));
        let over = slot.early.len().saturating_sub(EARLY_LIMIT);
        slot.early.drain(..over);
    }
    Ok(())
}
