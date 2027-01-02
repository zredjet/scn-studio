//! 既読状態管理・未読生成ゲート・要約変更波及コスト・無変化シーン検出・3 骨格生成＆安全採用の Tauri コマンド（Phase 7 Wave 2、T7-02〜T7-04、D106）。

use std::collections::BTreeSet;
use std::thread;
use std::time::{Duration, Instant};

use scn_core::ai;
use scn_core::analyze;
use scn_core::line_id::LineIdGenerator;
use scn_core::provenance::{now as provenance_now, read_provenance};
use scn_core::review::{
    DEFAULT_UNREAD_CHAR_LIMIT, DEFAULT_UNREAD_SCENE_LIMIT, append_review_records,
    collect_scene_review_records, compute_review_summary, detect_static_scenes, read_review_log,
    spot_check_scenes, summary_change_impact,
};
use scn_core::workspace::{FileChange, PlotDraft, PriorFieldProvenance};
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State, WebviewWindow};

use crate::ai::{
    ai_settings_file, ensure_known_connection, key_for, read_machine_settings_strict_at,
    register_ai_run, task_connection,
};
use crate::{
    ANALYZE_STACK_SIZE, Analyzed, AppState, analyze_summary, json_response, locked, open_workspace,
    refuse_during_auto, refuse_notes_during_branch_auto, to_json, verify_workspace_session,
    verify_workspace_session_required, with_ir,
};

fn resolve_skeleton_connection(
    project: &scn_core::project::Project,
    machine: &ai::MachineSettings,
    connection: Option<&str>,
) -> Result<ai::Connection, String> {
    if let Some(name) = connection.filter(|s| !s.trim().is_empty()) {
        ensure_known_connection(&project.settings, name)?;
        let decl = ai::effective_decls_for(&project.settings)
            .into_iter()
            .find(|d| d.name == name)
            .ok_or_else(|| format!("接続先「{name}」が見つかりません"))?;
        ai::resolve(&decl, machine)
    } else {
        let tasks = ai::effective_tasks_for(project);
        let base_task = tasks
            .iter()
            .find(|t| t.id == "route_skeleton")
            .or_else(|| tasks.first())
            .ok_or_else(|| "利用可能な AI タスク設定が見つかりません".to_owned())?;
        task_connection(project, machine, base_task)
    }
}

/// 作品全体の既読状態サマリーと未読 AI 生成ゲートを返す（T7-02）。
#[tauri::command(async)]
pub(crate) fn read_review_summary(
    scene_limit: Option<usize>,
    char_limit: Option<usize>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        (ws.project().clone(), ws.root().to_owned())
    };
    let s_limit = scene_limit.unwrap_or(DEFAULT_UNREAD_SCENE_LIMIT);
    let c_limit = char_limit.unwrap_or(DEFAULT_UNREAD_CHAR_LIMIT);
    let summary = thread::scope(|scope| {
        thread::Builder::new()
            .name("review-summary".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(
                scope,
                || -> Result<scn_core::review::ReviewSummary, String> {
                    let ir = analyze(&project);
                    let prov = read_provenance(&root).map_err(|e| e.to_string())?;
                    let rev = read_review_log(&root).map_err(|e| e.to_string())?;
                    Ok(compute_review_summary(
                        &project, &ir, &prov, &rev, s_limit, c_limit,
                    ))
                },
            )
            .map_err(|e| format!("既読解析スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "既読解析が途中で止まりました".to_owned())?
    })?;
    json_response(&to_json(&summary, "既読サマリー")?)
}

/// 指定シーンの AI 行を明示的に既読（または未読）として `ai/review.jsonl` へ追記し、最新の既読サマリーを返す（T7-02）。
/// 未保存変更・外部変更競合・Git ブランチ自律実行中の書き込み・古いセッションをすべて拒否する。
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn mark_scene_reviewed(
    scene_id: String,
    reviewed: bool,
    up_to_byte: Option<usize>,
    scene_limit: Option<usize>,
    char_limit: Option<usize>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        refuse_notes_during_branch_auto(&state, ws.root())?;
        (ws.project().clone(), ws.root().to_owned())
    };
    let s_limit = scene_limit.unwrap_or(DEFAULT_UNREAD_SCENE_LIMIT);
    let c_limit = char_limit.unwrap_or(DEFAULT_UNREAD_CHAR_LIMIT);

    // 1. 大スタック上で対象シーンと追記レコード・対象章の本文スナップショットを算出する。
    let (scene_file, expected_text, recs) = thread::scope(|scope| {
        thread::Builder::new()
            .name("mark-reviewed-plan".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(
                scope,
                || -> Result<(String, String, Vec<scn_core::review::ReviewRecord>), String> {
                    let ir = analyze(&project);
                    let mut matching = ir.scenes.iter().filter(|s| s.id == scene_id);
                    let scene = matching
                        .next()
                        .ok_or_else(|| format!("シーン {scene_id} が見つかりません"))?;
                    if matching.next().is_some() {
                        return Err(format!(
                            "シーンID {scene_id} が重複しています（E108）。重複を解消してから既読にしてください。"
                        ));
                    }
                    let scene_file = scene.file.clone();
                    let expected_text = project
                        .files
                        .iter()
                        .find(|f| f.path == scene_file)
                        .map(|f| f.text.clone())
                        .unwrap_or_default();
                    let prov = read_provenance(&root).map_err(|e| e.to_string())?;
                    if !prov.problems.is_empty() {
                        return Err(
                            "出自の記録（ai/provenance.jsonl）に破損行があるため既読を更新できません。"
                                .to_owned(),
                        );
                    }
                    let at = provenance_now();
                    let recs = collect_scene_review_records(
                        &project, &ir, &prov, &scene_id, reviewed, up_to_byte, &at,
                    )?;
                    Ok((scene_file, expected_text, recs))
                },
            )
            .map_err(|e| format!("既読解析スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "既読解析が途中で止まりました".to_owned())?
    })?;

    // 2. ワークスペースロックを再取得してセッション・未保存/競合・本文一致を再検証した上で追記する。
    let (latest_project, latest_root, records_written) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        refuse_notes_during_branch_auto(&state, ws.root())?;
        if ws.is_dirty(&scene_file) || ws.has_pending_conflict(&scene_file) {
            return Err(
                "この章には未保存の変更または外部変更との競合があります。保存（⌘S）してから既読にしてください。"
                    .to_owned(),
            );
        }
        if ws.text(&scene_file) != Some(expected_text.as_str()) {
            return Err(
                "既読処理の途中で本文が変わったため中断しました。もう一度実行してください。"
                    .to_owned(),
            );
        }
        let count = recs.len();
        if !recs.is_empty() {
            append_review_records(ws.root(), &recs).map_err(|e| e.to_string())?;
        }
        (ws.project().clone(), ws.root().to_owned(), count)
    };

    let summary = thread::scope(|scope| {
        thread::Builder::new()
            .name("mark-reviewed-summary".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(
                scope,
                || -> Result<scn_core::review::ReviewSummary, String> {
                    let ir = analyze(&latest_project);
                    let prov = read_provenance(&latest_root).map_err(|e| e.to_string())?;
                    let rev = read_review_log(&latest_root).map_err(|e| e.to_string())?;
                    Ok(compute_review_summary(
                        &latest_project,
                        &ir,
                        &prov,
                        &rev,
                        s_limit,
                        c_limit,
                    ))
                },
            )
            .map_err(|e| format!("既読サマリー再計算スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "既読サマリー再計算が途中で止まりました".to_owned())?
    })?;

    json_response(&json!({
        "updated": records_written,
        "summary": to_json(&summary, "既読サマリー")?,
    }))
}

/// 指定シーンの要約（意図）変更による下流書き直し対象規模・上流未確定シーンを返す（T7-03）。
#[tauri::command(async)]
pub(crate) fn scene_summary_impact(
    scene_id: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        (ws.project().clone(), ws.root().to_owned())
    };
    let impact = thread::scope(|scope| {
        thread::Builder::new()
            .name("summary-impact".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(
                scope,
                || -> Result<Option<scn_core::review::SummaryChangeImpact>, String> {
                    let ir = analyze(&project);
                    let prov = read_provenance(&root).map_err(|e| e.to_string())?;
                    let rev = read_review_log(&root).map_err(|e| e.to_string())?;
                    Ok(summary_change_impact(&project, &ir, &prov, &rev, &scene_id))
                },
            )
            .map_err(|e| format!("波及解析スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "波及解析が途中で止まりました".to_owned())?
    })?;
    json_response(&to_json(&impact, "要約変更の波及")?)
}

/// 変化の薄いシーン（決定論的検出）と、指摘ゼロの AI シーン抜き取り確認候補を返す（T7-03・T7-06）。
#[tauri::command(async)]
pub(crate) fn static_scenes_report(
    flagged_scene_ids: Vec<String>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        (ws.project().clone(), ws.root().to_owned())
    };
    let flagged: BTreeSet<String> = flagged_scene_ids.into_iter().collect();
    let payload = thread::scope(|scope| {
        thread::Builder::new()
            .name("static-scenes".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || -> Result<Value, String> {
                let ir = analyze(&project);
                let prov = read_provenance(&root).map_err(|e| e.to_string())?;
                let rev = read_review_log(&root).map_err(|e| e.to_string())?;
                let static_scenes = detect_static_scenes(&project, &ir);
                let mut all_flagged = flagged;
                for s in &static_scenes {
                    all_flagged.insert(s.scene_id.clone());
                }
                let review_summary = compute_review_summary(
                    &project,
                    &ir,
                    &prov,
                    &rev,
                    DEFAULT_UNREAD_SCENE_LIMIT,
                    DEFAULT_UNREAD_CHAR_LIMIT,
                );
                let spot_checks = spot_check_scenes(&review_summary, &all_flagged);
                Ok(json!({
                    "static_scenes": to_json(&static_scenes, "変化の薄いシーン")?,
                    "spot_checks": to_json(&spot_checks, "抜き取り確認候補")?,
                }))
            })
            .map_err(|e| format!("静的シーン解析スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "静的シーン解析が途中で止まりました".to_owned())?
    })?;
    json_response(&payload)
}

/// 3 骨格生成の送信内容・トークン見積り・クラウド確認ダイジェストを事前に組み立てる（T7-04）。
#[tauri::command(async)]
pub(crate) fn prepare_story_skeletons(
    request: ai::StorySkeletonsRequest,
    connection: Option<String>,
    expected_session_id: Option<u64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let project = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        open_workspace(&mut guard)?.project().clone()
    };
    let settings_path = ai_settings_file(&app)?;
    let machine = read_machine_settings_strict_at(&settings_path)?;
    let conn = resolve_skeleton_connection(&project, &machine, connection.as_deref())?;
    let _ = key_for(&conn)?;
    let prepared = thread::scope(|scope| {
        thread::Builder::new()
            .name("prepare-story-skeletons".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(&project);
                ai::prepare_story_skeletons(&conn, &project, &ir, &request)
            })
            .map_err(|e| format!("3骨格確認スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "3骨格確認が途中で止まりました".to_owned())
    })?;
    json_response(&to_json(&prepared, "3骨格の送信内容確認")?)
}

/// 3 骨格（結末・対立の異なる全編仮稿 3 案）を AI で生成する（クラウド送信確認必須。T7-04）。
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ai_story_skeletons(
    run: u64,
    request: ai::StorySkeletonsRequest,
    connection: Option<String>,
    confirmed_digest: Option<String>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    // 作品切替キャンセル掃引の取りこぼしを防ぐため、プロジェクト取得前に実行を登録する。
    let (cancel, _guard) = register_ai_run(&state, window.label(), run)?;
    let project = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        open_workspace(&mut guard)?.project().clone()
    };
    let settings_path = ai_settings_file(&app)?;
    let machine = read_machine_settings_strict_at(&settings_path)?;
    let conn = resolve_skeleton_connection(&project, &machine, connection.as_deref())?;
    let api_key = key_for(&conn)?;

    // 送信直前にセッションを再確認（接続解決中に別作品へ切り替わっていれば中止する）。
    {
        let _guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
    }

    let win_label = window.label().to_owned();
    let result = thread::scope(|scope| {
        thread::Builder::new()
            .name("story-skeletons".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(&project);
                let mut last_emit: Option<Instant> = None;
                let mut last_thinking: Option<bool> = None;
                ai::run_story_skeletons(
                    &conn,
                    api_key.as_deref(),
                    &project,
                    &ir,
                    &request,
                    confirmed_digest.as_deref(),
                    Duration::from_secs(180),
                    &cancel,
                    |recv| {
                        let thinking = matches!(recv, ai::Received::Thinking(_));
                        let now = Instant::now();
                        let should_emit = last_thinking != Some(thinking)
                            || last_emit.is_none_or(|prev| {
                                now.duration_since(prev) >= Duration::from_millis(100)
                            });
                        if should_emit {
                            last_emit = Some(now);
                            last_thinking = Some(thinking);
                            let _ = app.emit_to(
                                &win_label,
                                "ai-skeletons-progress",
                                json!({ "run": run, "thinking": thinking }),
                            );
                        }
                    },
                )
            })
            .map_err(|e| format!("3骨格生成スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "3骨格生成が途中で止まりました".to_owned())?
            .map_err(|e| e.to_string())
    })?;

    json_response(&to_json(&result, "3骨格生成結果")?)
}

/// 選択した骨格案の採用プレビュー（ID 衝突リマップとスキップされる既存あらすじ）を返す（T7-04）。
#[tauri::command]
pub(crate) fn preview_story_skeleton_adoption(
    option: ai::StorySkeletonOption,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    verify_workspace_session(&state, expected_session_id)?;
    let workspace = open_workspace(&mut guard)?;
    let existing_routes: BTreeSet<String> = workspace
        .synopses()
        .synopses
        .iter()
        .filter(|s| !s.body.trim().is_empty())
        .filter_map(|s| s.route.clone())
        .collect();
    let plan = with_ir(workspace.project(), |ir| {
        ai::plan_skeleton_adoption(ir, &existing_routes, &option)
    })?;
    json_response(&to_json(&plan, "骨格採用プレビュー")?)
}

/// 選択した骨格案を安全に採用する（既存シーン・非空あらすじを一切上書きせず追記し、新章・あらすじを含む完全な取り消し差分を返す。T7-04）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn adopt_story_skeleton(
    option: ai::StorySkeletonOption,
    file: Option<String>,
    new_chapter: Option<String>,
    write_synopses: bool,
    model: String,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let file = file.filter(|s| !s.trim().is_empty());
    let new_chapter = new_chapter.filter(|s| !s.trim().is_empty());
    if file.is_some() && new_chapter.is_some() {
        return Err("既存の章と新しい章は同時に指定できません".to_owned());
    }

    let mut guard = locked(&state.workspace)?;
    verify_workspace_session_required(&state, expected_session_id)?;
    let workspace = open_workspace(&mut guard)?;
    // プロジェクト内で自律実行が走っている間は、どの章への骨格採用も拒否する。
    refuse_during_auto(&state, workspace.root(), None)?;
    if let Some(ref f) = file {
        crate::state::refuse_stale_ai_window_story_write(window.label(), workspace, f, None, None)?;
    }

    let existing_routes: BTreeSet<String> = workspace
        .synopses()
        .synopses
        .iter()
        .filter(|s| !s.body.trim().is_empty())
        .filter_map(|s| s.route.clone())
        .collect();
    let plan = with_ir(workspace.project(), |ir| {
        ai::plan_skeleton_adoption(ir, &existing_routes, &option)
    })?;
    if plan.scenes.is_empty() {
        return Err("採用できるシーンがありません".to_owned());
    }

    let before = file
        .as_deref()
        .and_then(|f| workspace.text(f))
        .map(str::to_owned);
    let (target_file, created) = match (file, new_chapter) {
        (None, Some(name)) => (
            workspace.add_chapter(&name).map_err(|e| e.to_string())?,
            true,
        ),
        (Some(f), None) => (f, false),
        _ => return Err("書き込む章を選んでください".to_owned()),
    };

    let written = thread::scope(|scope| {
        thread::Builder::new()
            .name("adopt-story-skeleton".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let mut generator = locked(&state.generator)?;
                let generator = generator.get_or_insert_with(LineIdGenerator::new);
                Ok::<_, String>(workspace.write_skeleton(
                    &target_file,
                    &plan.scenes,
                    None,
                    "story_skeletons",
                    &model,
                    generator,
                ))
            })
            .map_err(|e| format!("骨格採用スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "骨格採用が途中で止まりました".to_owned())?
    })?;
    if created && !written.as_ref().is_ok_and(|w| w.written.saved.is_some()) {
        // 外部で書き込まれた内容を誤削除しないよう、空のままのときだけ削除する。
        let _ = workspace.delete_chapter_if_unchanged(&target_file, "");
    }
    let written = written.map_err(|e| e.to_string())?;
    if let Some(reason) = &written.written.refused {
        return Err(reason.clone());
    }
    let saved = written
        .written
        .saved
        .as_ref()
        .ok_or_else(|| "骨格の保存で外部の変更と競合しました".to_owned())?;

    let mut changes: Vec<FileChange> = vec![FileChange {
        path: written.file.clone(),
        before: if created { None } else { before },
        after: Some(saved.text.clone()),
    }];
    let mut prior_field_provenance: Vec<PriorFieldProvenance> = Vec::new();
    let mut synopses_written = Vec::new();
    let mut skipped_synopses = plan.skipped_existing_synopses.clone();
    let mut synopsis_errors = Vec::new();

    if write_synopses {
        for (route_name, body) in &plan.synopses {
            match workspace.write_plot_draft(
                Some(route_name.as_str()),
                body,
                false,
                "story_skeletons",
                &model,
            ) {
                Ok(PlotDraft::Written {
                    file: syn_file,
                    before: syn_before,
                    text: syn_text,
                    prior_provenance,
                }) => {
                    synopses_written.push(syn_file.clone());
                    changes.push(FileChange {
                        path: syn_file,
                        before: syn_before,
                        after: Some(syn_text),
                    });
                    if let Some(prior) = prior_provenance {
                        prior_field_provenance.push(prior);
                    }
                }
                Ok(PlotDraft::Proposed { .. }) => {
                    skipped_synopses.push(route_name.clone());
                }
                Err(e) => {
                    synopsis_errors.push(format!("{route_name}：{e}"));
                }
            }
        }
    }

    let Analyzed {
        summary, checks, ..
    } = analyze_summary(workspace.project(), true, None)?;

    json_response(&json!({
        "file": written.file,
        "text": saved.text,
        "summary": summary,
        "checks": checks,
        "added_scenes": plan.scenes.len(),
        "remapped_ids": plan.remapped_ids,
        "synopses_written": synopses_written,
        "skipped_synopses": skipped_synopses,
        "synopsis_errors": synopsis_errors,
        "changes": to_json(&changes, "取り消し差分")?,
        "prior_line_provenance": to_json(&written.prior_provenance, "行出自の復元情報")?,
        "prior_field_provenance": to_json(&prior_field_provenance, "あらすじ出自の復元情報")?,
    }))
}
