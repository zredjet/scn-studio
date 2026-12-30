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

use super::history::record_history_if_session_matches;
use super::{
    ai_settings_file, ensure_known_connection, key_for, read_machine_settings_strict,
    register_ai_run, should_record_run_error, task_connection_with_role, update_ai_settings,
};
use crate::{
    ANALYZE_STACK_SIZE, AppState, json_response, locked, open_workspace, to_json,
    verify_workspace_session,
};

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
    let (roles, _) = if settings_problem.is_some() {
        (Vec::new(), None)
    } else {
        ai::role_statuses_for(&project.settings, &machine, &SystemKeys, &eff_tasks)
    };
    let tasks: Vec<Value> = eff_tasks
        .iter()
        .map(|task| {
            let default_role = ai::default_role_for_task(task);
            let (conn, source, effective_role, role_override) =
                if let Some(problem) = &settings_problem {
                    (
                        Err(format!("{problem}。設定を直すか消してから実行します")),
                        None,
                        None,
                        None,
                    )
                } else {
                    let detailed = ai::task_connection_detailed_with_keys(
                        &project.settings,
                        &machine,
                        &SystemKeys,
                        Some(&ready),
                        task,
                    );
                    (
                        detailed.connection,
                        detailed.source,
                        detailed.effective_role,
                        detailed.role_override,
                    )
                };
            json!({
                "task": task,
                // どこで決めた接続先か（個別・一括・役割・自動・定義・既定。T4-1、D093、T6-07、D104）。
                "source": source,
                "default_role": default_role,
                "effective_role": effective_role,
                "role_override": if settings_problem.is_some() { None } else { role_override },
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
                    "execution_signature": c.execution_signature(),
                    "effort": c.effort,
                    "cloud": c.cloud,
                    "allowed": c.allowed,
                    "confirm_before_send": c.confirm_before_send,
                    "context_tokens": c.context_tokens,
                    "output_tokens": c.budget().output(),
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
                "via": conn.as_ref().ok().map(|c| c.via),
                "provider": conn.as_ref().ok().map(|c| c.provider),
                "ready": ready.contains(&decl.name),
            })
        })
        .collect();
    json_response(&json!({
        "tasks": tasks,
        "connections": connections,
        "roles": to_json(&roles, "役割プロファイル")?,
        "has_active_roles": settings_problem.is_none() && machine.has_active_roles(),
        "active_connection": if settings_problem.is_some() { None } else { machine.active_connection() },
        "task_override_count": if settings_problem.is_some() { 0 } else { machine.task_override_count() },
        "settings_problem": settings_problem,
    }))
}

/// この端末で、タスクに使う接続先または役割を選ぶ（T4-1・T6-07、D093・D104）。
/// `connection` と `role` がどちらも無ければ一括・役割・定義のままに戻す。
#[tauri::command]
pub(crate) fn set_ai_task_connection(
    task: String,
    connection: Option<String>,
    role: Option<ai::ModelRole>,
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
    let clean_conn = connection
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if clean_conn.is_some() && role.is_some() {
        return Err("タスクの上書きに接続先と役割を同時指定できません".to_owned());
    }
    if let Some(name) = clean_conn {
        ensure_known_connection(&project.settings, name)?;
    }
    update_ai_settings(&state, &app, |m| {
        if role.is_some() {
            m.set_task_role(&task, role);
        } else {
            m.set_task_connection(&task, clean_conn);
        }
    })
}

/// タスクの定義（組み込み29タスクも自動補完する。破損した `ai/*.yaml` は組み込みで置き換えない。T3-10、D093、D095、D096、D103）。
pub(super) fn task_for(
    project: &Project,
    task: &str,
    route: Option<&str>,
    scene: Option<&str>,
) -> Result<ai::AiTask, String> {
    task_for_with_ir(project, None, task, route, scene)
}

/// 解析済み `Ir` を共有してタスク定義と構造化依頼を解決する（`finding_fix_scene` 対応。T6-06、D103）。
pub(super) fn task_for_with_ir(
    project: &Project,
    ir: Option<&scn_core::Ir>,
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
    // 指摘・診断からのシーン修正案（T6-06、D103）：上書き定義で output が変わっていても必ず専用検証を通す。
    if definition.id == "finding_fix_scene" {
        if definition.output != ai::TaskOutput::Diff {
            return Err("finding_fix_scene の定義は output: diff である必要があります".to_owned());
        }
        let Some(r) = route.map(str::trim).filter(|r| !r.is_empty()) else {
            return Err("指摘・診断からの修正依頼を指定してください".to_owned());
        };
        let request: ai::FindingFixSceneRequest =
            serde_json::from_str(r).map_err(|e| format!("指摘修正案の依頼を読めません：{e}"))?;
        if let Some(sc) = scene.map(str::trim).filter(|s| !s.is_empty())
            && request.scene.trim() != sc
        {
            return Err(format!(
                "実行対象のシーン（{sc}）と依頼のシーン（{}）が一致しません",
                request.scene.trim()
            ));
        }
        return match ir {
            Some(ir) => ai::with_finding_fix_scene_request(definition, project, ir, &request),
            None => {
                let computed = analyze(project);
                ai::with_finding_fix_scene_request(definition, project, &computed, &request)
            }
        };
    }
    // ネタ出しでは、方向性と数（JSON。T4-29）。書いていなければ既定の数で頼む。
    if definition.output == ai::TaskOutput::IdeaCandidates {
        let request: ai::IdeaRequest = match route.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => {
                serde_json::from_str(r).map_err(|e| format!("ネタ出しの依頼を読めません：{e}"))?
            }
            None => ai::IdeaRequest::default(),
        };
        return Ok(ai::with_idea_request(definition, &request));
    }
    // あらすじ（T4-37）と箱の案（T4-38）では、対象のルートと方向性（箱の案では位置と数も。JSON。ルートの名前
    // だけでもよい）。`{` で始まる破損 JSON は生ルート名へフォールバックせず拒否する。
    if matches!(
        definition.output,
        ai::TaskOutput::Plot | ai::TaskOutput::PlotCandidates
    ) {
        let request: ai::PlotRequest = match route.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) if r.starts_with('{') => {
                serde_json::from_str(r).map_err(|e| format!("あらすじの依頼を読めません：{e}"))?
            }
            Some(r) => ai::PlotRequest {
                route: Some(r.to_owned()),
                ..Default::default()
            },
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
                let request: ai::EntryQuestionsRequest = if r.starts_with('{') {
                    serde_json::from_str(r)
                        .map_err(|e| format!("問い返しの依頼を読めません：{e}"))?
                } else {
                    ai::EntryQuestionsRequest {
                        entry: r.to_owned(),
                        ..Default::default()
                    }
                };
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
            if kind == Some("finding_fix_scene") {
                return Err(
                    "指摘・診断からの修正依頼は finding_fix_scene タスクでのみ実行できます"
                        .to_owned(),
                );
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

/// `ai_prepare` と `ai_run` で共通のタスク解決パイプライン（`task_for` → `apply_fix_hint` → `apply_refine`）。
/// 常に同一順序・同一予算で組み立てることで `content_digest` を 100% 一致させる（T6-05・T6-06・T6-07、D103・D104）。
#[allow(clippy::too_many_arguments)]
fn resolve_prepared_task(
    project: &Project,
    ir: &scn_core::Ir,
    sources: &ai::ContextSources,
    task: &str,
    route: Option<&str>,
    scene: Option<&str>,
    fix_hint: Option<&ai::FindingFixHint>,
    refine: Option<&ai::RefineRequest>,
    target_override: Option<&ai::RunTargetOverride>,
    machine: &ai::MachineSettings,
) -> Result<(ai::AiTask, ai::Connection, Option<ai::ModelRole>), String> {
    let base = task_for_with_ir(project, Some(ir), task, route, scene)?;
    let (conn, role) = match target_override {
        Some(target) => {
            ai::resolve_target_override(&project.settings, machine, Some(&SystemKeys), target)?
        }
        None => task_connection_with_role(project, machine, &base)?,
    };
    let budget = conn.budget();
    let input_limit = budget.context_tokens.saturating_sub(budget.output()) as usize;
    let mut prepared = base;
    if let Some(hint) = fix_hint {
        prepared = ai::apply_fix_hint(&prepared, project, ir, Some(sources), hint)?;
    }
    if let Some(ref_req) = refine {
        prepared = ai::apply_refine(&prepared, ref_req, input_limit)?;
    }
    Ok((prepared, conn, role))
}

/// 実行する前に、組み立てた文脈（送る中身と見積もり）を見る。保存していない本文も含む。
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ai_prepare(
    task: String,
    scene: Option<String>,
    route: Option<String>,
    refine: Option<ai::RefineRequest>,
    fix_hint: Option<ai::FindingFixHint>,
    target_override: Option<ai::RunTargetOverride>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session(&state, expected_session_id)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let machine = read_machine_settings_strict(&app)?;
    let sources = ai::read_sources(&root);
    let (definition, conn, role, assembled) = thread::scope(|scope| {
        thread::Builder::new()
            .name("ai-context".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || -> Result<_, String> {
                let ir = analyze(&project);
                let (definition, conn, role) = resolve_prepared_task(
                    &project,
                    &ir,
                    &sources,
                    &task,
                    route.as_deref(),
                    scene.as_deref(),
                    fix_hint.as_ref(),
                    refine.as_ref(),
                    target_override.as_ref(),
                    &machine,
                )?;
                let opts = ai::AssembleOptions::for_connection(
                    &conn,
                    &definition,
                    ai::PrefixMode::Compact,
                );
                let assembled = ai::assemble_with_options(
                    &project,
                    &ir,
                    &sources,
                    &definition,
                    scene.as_deref(),
                    conn.budget(),
                    opts,
                );
                Ok((definition, conn, role, assembled))
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "文脈の組み立てが途中で止まりました".to_owned())?
    })?;
    json_response(&json!({
        "digest": ai::content_digest(&conn, &assembled),
        "assembled": to_json(&assembled, "文脈")?,
        "role": to_json(&role, "役割")?,
        "connection": {
            "name": conn.name,
            "model": conn.model_label(),
            "destination": conn.destination(),
            "execution_signature": conn.execution_signature(),
            "cloud": conn.cloud,
            "allowed": conn.allowed,
            "confirm_before_send": conn.confirm_before_send,
            // 構造化出力（返す形）を実際に付けて送るか（タスク単位で統一解決。T4-2・D094・D102）。
            "structured": conn.sends_structured_output_for_task(&definition),
            // 考える量（T4-28・T6-07。役割オーバーレイ含む。無ければ null）。
            "effort": conn.effort,
        },
    }))
}

/// AIタスクを実行する（T3-7。Wave 1 でリファイン・指摘修正・リアルタイム途中表示、Wave 2 で役割・履歴永続化・副作用抑止へ拡張。D103・D104）。
/// 受信テキスト・思考状態・自動修復遷移を 100ms 間隔（＋フェーズ切替・終端フラッシュ）で `ai-run-progress` へ送る。
/// シーン要約の結果は `.cache/summaries.json` に入れる（リファイン・修正・比較・`no_side_effects` 時は書き込まない）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ai_run(
    task: String,
    scene: Option<String>,
    route: Option<String>,
    run: u64,
    digest: Option<String>,
    refine: Option<ai::RefineRequest>,
    fix_hint: Option<ai::FindingFixHint>,
    target_override: Option<ai::RunTargetOverride>,
    no_side_effects: Option<bool>,
    history_kind: Option<ai::HistoryRecordKind>,
    group_id: Option<String>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let (cancel, _registered) = register_ai_run(&state, &owner, run)?;
    let (started_session, project, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session(&state, expected_session_id)?;
        let workspace = open_workspace(&mut guard)?;
        (
            state.workspace_session.load(Ordering::Acquire),
            workspace.project().clone(),
            workspace.root().to_owned(),
        )
    };
    let machine = read_machine_settings_strict(&app)?;
    let emitter = app.clone();
    let suppress_side_effects = no_side_effects == Some(true) || target_override.is_some();
    let allow_summary_cache = !suppress_side_effects && refine.is_none() && fix_hint.is_none();
    let effective_kind = history_kind.unwrap_or_else(|| {
        if target_override.is_some() {
            ai::HistoryRecordKind::Compare
        } else if refine.is_some() {
            ai::HistoryRecordKind::Refine
        } else if fix_hint.is_some() {
            ai::HistoryRecordKind::FindingFix
        } else {
            ai::HistoryRecordKind::Normal
        }
    });
    let root_for_history = root.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        thread::Builder::new()
            .name("ai-run".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn(move || -> Result<_, String> {
                let ir = analyze(&project);
                let sources = ai::read_sources(&root);
                let (definition, conn, role) = resolve_prepared_task(
                    &project,
                    &ir,
                    &sources,
                    &task,
                    route.as_deref(),
                    scene.as_deref(),
                    fix_hint.as_ref(),
                    refine.as_ref(),
                    target_override.as_ref(),
                    &machine,
                )?;
                let key = key_for(&conn)?;
                let started = std::time::Instant::now();

                // ストリーミング途中表示のバッチ送出状態（100ms / 1,024 バイト / フェーズ切替 / 終端フラッシュ。D103）。
                const FLUSH_INTERVAL: Duration = Duration::from_millis(100);
                const FLUSH_BYTES: usize = 1024;
                let mut seq: u64 = 0;
                let mut cur_attempt: u32 = 1;
                let mut cur_phase: Option<ai::StreamPhase> = None;
                let mut chars: usize = 0;
                let mut pending_delta = String::new();
                let mut pending_reset = false;
                let mut pending_progress = false;
                let mut last_emit = std::time::Instant::now();

                let emit_event =
                    |seq: &mut u64,
                     attempt: u32,
                     phase: ai::StreamPhase,
                     chars: usize,
                     pending_delta: &mut String,
                     pending_reset: &mut bool,
                     pending_progress: &mut bool,
                     last_emit: &mut std::time::Instant| {
                        *seq += 1;
                        let phase_str = match phase {
                            ai::StreamPhase::Thinking => "thinking",
                            ai::StreamPhase::Text => "text",
                            ai::StreamPhase::Repairing => "repairing",
                        };
                        let delta = if phase == ai::StreamPhase::Text {
                            std::mem::take(pending_delta)
                        } else {
                            pending_delta.clear();
                            String::new()
                        };
                        let reset = std::mem::take(pending_reset);
                        *pending_progress = false;
                        let _ = emitter.emit_to(
                            &owner,
                            "ai-run-progress",
                            json!({
                                "run": run,
                                "seq": *seq,
                                "attempt": attempt,
                                "phase": phase_str,
                                "chars": chars,
                                "thinking": phase == ai::StreamPhase::Thinking,
                                "delta": delta,
                                "reset": reset,
                            }),
                        );
                        *last_emit = std::time::Instant::now();
                    };

                let outcome = ai::run_task_with_progress(
                    &project,
                    &ir,
                    &sources,
                    &definition,
                    scene.as_deref(),
                    &conn,
                    key.as_deref(),
                    digest.as_deref(),
                    &ai::CallOptions::default(),
                    ai::RunOptions::default(),
                    &cancel,
                    &mut |progress| {
                        if cancel.load(Ordering::Relaxed) {
                            pending_delta.clear();
                            pending_reset = false;
                            pending_progress = false;
                            return;
                        }
                        let attempt_changed = progress.attempt != cur_attempt;
                        if attempt_changed {
                            cur_attempt = progress.attempt;
                            cur_phase = Some(progress.phase);
                            chars = progress.text.chars().count();
                            pending_delta.clear();
                            if progress.phase == ai::StreamPhase::Text {
                                pending_delta.push_str(progress.text);
                            }
                            pending_reset = true;
                            emit_event(
                                &mut seq,
                                cur_attempt,
                                progress.phase,
                                chars,
                                &mut pending_delta,
                                &mut pending_reset,
                                &mut pending_progress,
                                &mut last_emit,
                            );
                            return;
                        }
                        if progress.reset {
                            pending_delta.clear();
                            cur_phase = Some(progress.phase);
                            chars = progress.text.chars().count();
                            if progress.phase == ai::StreamPhase::Text {
                                pending_delta.push_str(progress.text);
                            }
                            pending_reset = true;
                            emit_event(
                                &mut seq,
                                cur_attempt,
                                progress.phase,
                                chars,
                                &mut pending_delta,
                                &mut pending_reset,
                                &mut pending_progress,
                                &mut last_emit,
                            );
                            return;
                        }
                        let phase_changed = cur_phase != Some(progress.phase);
                        if phase_changed {
                            if let Some(prev) = cur_phase
                                && (pending_progress || !pending_delta.is_empty() || pending_reset)
                            {
                                emit_event(
                                    &mut seq,
                                    cur_attempt,
                                    prev,
                                    chars,
                                    &mut pending_delta,
                                    &mut pending_reset,
                                    &mut pending_progress,
                                    &mut last_emit,
                                );
                            }
                            cur_phase = Some(progress.phase);
                        }
                        if !progress.text.is_empty() || phase_changed {
                            pending_progress = true;
                        }
                        chars += progress.text.chars().count();
                        if progress.phase == ai::StreamPhase::Text {
                            pending_delta.push_str(progress.text);
                        }
                        if phase_changed
                            || pending_delta.len() >= FLUSH_BYTES
                            || last_emit.elapsed() >= FLUSH_INTERVAL
                        {
                            emit_event(
                                &mut seq,
                                cur_attempt,
                                progress.phase,
                                chars,
                                &mut pending_delta,
                                &mut pending_reset,
                                &mut pending_progress,
                                &mut last_emit,
                            );
                        }
                    },
                );

                // 正常完了直前に未送信バッファ・最終文字数を必ず終端フラッシュする。キャンセル時は破棄する（D103）。
                if !cancel.load(Ordering::Relaxed)
                    && outcome.is_ok()
                    && let Some(phase) = cur_phase
                    && (pending_progress || !pending_delta.is_empty() || pending_reset)
                {
                    emit_event(
                        &mut seq,
                        cur_attempt,
                        phase,
                        chars,
                        &mut pending_delta,
                        &mut pending_reset,
                        &mut pending_progress,
                        &mut last_emit,
                    );
                }

                let elapsed_ms = started.elapsed().as_millis() as u64;
                // シーンの要約は、要約を作った本文のハッシュと一緒にロック内トランザクション更新する（取り消し・リファイン・比較時は書かない）。
                let mut stored = None;
                if allow_summary_cache
                    && let Ok(outcome) = &outcome
                    && !cancel.load(Ordering::Relaxed)
                    && let (Some(summary), Some(scene_id)) = (&outcome.summary, &outcome.scene)
                    && let Some(source) = ai::scene_source(&project, &ir, scene_id)
                {
                    stored = Some(ai::upsert_summary(&root, scene_id, source, summary).map(|_| ()));
                }
                let hist_record = match &outcome {
                    Ok(ok) if !cancel.load(Ordering::Relaxed) => Some(ai::build_history_record(
                        &project,
                        &ir,
                        &definition,
                        &conn,
                        role,
                        effective_kind,
                        group_id.clone(),
                        ok,
                        elapsed_ms,
                    )),
                    Err(e) if should_record_run_error(e) => Some(ai::build_error_history_record(
                        &ir,
                        &definition,
                        &conn,
                        role,
                        effective_kind,
                        group_id.clone(),
                        scene.as_deref(),
                        ai::Usage::default(),
                        elapsed_ms,
                        &e.to_string(),
                    )),
                    _ => None,
                };
                Ok((outcome, stored, elapsed_ms, role, hist_record))
            })
            .map_err(|e| format!("実行のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "AIタスクの実行が途中で止まりました".to_owned())?
    })
    .await
    .map_err(|e| format!("AIタスクを実行できません：{e}"))??;
    let (outcome, stored, elapsed_ms, role, hist_record) = result;
    let history_problem = hist_record.and_then(|rec| {
        record_history_if_session_matches(&state, &app, started_session, &root_for_history, rec)
    });
    let outcome = outcome.map_err(|e| e.to_string())?;
    let mut value = to_json(&outcome, "実行の結果")?;
    if let Value::Object(map) = &mut value {
        map.insert(
            "summary_problem".to_owned(),
            json!(stored.and_then(Result::err)),
        );
        map.insert("elapsed_ms".to_owned(), json!(elapsed_ms));
        map.insert("role".to_owned(), to_json(&role, "役割")?);
        map.insert("history_problem".to_owned(), json!(history_problem));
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
