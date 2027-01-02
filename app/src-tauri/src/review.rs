//! 既読状態管理・未読生成ゲート・要約変更波及コスト・無変化シーン検出・3 骨格生成＆安全採用の Tauri コマンド（Phase 7 Wave 2、T7-02〜T7-04、D106）。

use std::collections::BTreeSet;
use std::thread;
use std::time::{Duration, Instant};

use scn_ai as ai;
use scn_app_core::dto::{
    MarkSceneReviewedDto, PreparedStorySkeletons, ReviewSummary, SkeletonAdoptionPlan,
    StaticScenesReportDto, StorySkeletonsResult, SummaryChangeImpact,
};
use scn_lang::analyze;
use scn_lang::provenance::{now as provenance_now, read_provenance};
use scn_lang::review::{
    DEFAULT_UNREAD_CHAR_LIMIT, DEFAULT_UNREAD_SCENE_LIMIT, REVIEW_FILE, append_review_records,
    collect_scene_review_records, compute_review_summary, detect_static_scenes, read_review_log,
    spot_check_scenes, summary_change_impact,
};
use scn_workspace::workspace::{FileChange, PlotDraft, PriorFieldProvenance};
use serde_json::json;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State, WebviewWindow};

use crate::ai::{
    ai_settings_file, ensure_known_connection, key_for, read_machine_settings_strict_at,
    task_connection,
};
use crate::state::{
    EditOutcome, EditScope, LongReadRequest, RevisionGuard, compute_file_fingerprint,
    refuse_stale_ai_window_story_write,
};
use crate::{
    ANALYZE_STACK_SIZE, Analyzed, AppState, analyze_summary, json_response, to_json, with_ir,
};

fn resolve_skeleton_connection(
    project: &scn_lang::project::Project,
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
) -> Result<ReviewSummary, String> {
    let (project, root) = state.core.read_session(expected_session_id, |ws, _| {
        Ok((ws.project().clone(), ws.root().to_owned()))
    })?;
    let s_limit = scene_limit.unwrap_or(DEFAULT_UNREAD_SCENE_LIMIT);
    let c_limit = char_limit.unwrap_or(DEFAULT_UNREAD_CHAR_LIMIT);
    thread::scope(|scope| {
        thread::Builder::new()
            .name("review-summary".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || -> Result<ReviewSummary, String> {
                let ir = analyze(&project);
                let prov = read_provenance(&root).map_err(|e| e.to_string())?;
                let rev = read_review_log(&root).map_err(|e| e.to_string())?;
                Ok(compute_review_summary(
                    &project, &ir, &prov, &rev, s_limit, c_limit,
                ))
            })
            .map_err(|e| format!("既読解析スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "既読解析が途中で止まりました".to_owned())?
    })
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
) -> Result<MarkSceneReviewedDto, String> {
    let (ticket, (project, root, prov_fp)) = state.core.begin_long_read(
        LongReadRequest::required(expected_session_id).with_scope(EditScope::Notes),
        |ws, _| {
            let root = ws.root().to_owned();
            let prov_fp = compute_file_fingerprint(&root, "ai/provenance.jsonl")?;
            Ok((ws.project().clone(), root, prov_fp))
        },
    )?;
    let s_limit = scene_limit.unwrap_or(DEFAULT_UNREAD_SCENE_LIMIT);
    let c_limit = char_limit.unwrap_or(DEFAULT_UNREAD_CHAR_LIMIT);

    // 1. 大スタック上で対象シーンと追記レコード・対象章の本文スナップショットを算出する。
    let (scene_file, expected_text, recs) = thread::scope(|scope| {
        thread::Builder::new()
            .name("mark-reviewed-plan".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(
                scope,
                || -> Result<(String, String, Vec<scn_lang::review::ReviewRecord>), String> {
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

    // 2. チケット再検証（セッション・ルート・排他・バッファ不変・出自ログ不変・未保存/競合・本文一致）の上で追記する。
    // `RevisionGuard::Buffer` + `ai/provenance.jsonl` 指紋により、E108 重複シーン混入や保存競合を防ぎつつ、
    // 連続クリック時の `ai/review.jsonl` 監視遅延通知（150ms）による誤拒否を回避する。
    let receipt = state.core.commit_with_ticket(
        &ticket,
        EditScope::Notes,
        RevisionGuard::Buffer,
        |ws, _| {
            if compute_file_fingerprint(ws.root(), "ai/provenance.jsonl")? != prov_fp {
                return Err(
                    "既読処理の途中で出自の記録（ai/provenance.jsonl）が更新されたため中断しました。もう一度実行してください。"
                        .to_owned(),
                );
            }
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
                Ok(EditOutcome::disk(
                    (ws.project().clone(), ws.root().to_owned(), count),
                    vec![REVIEW_FILE.to_owned()],
                ))
            } else {
                Ok(EditOutcome::unchanged((
                    ws.project().clone(),
                    ws.root().to_owned(),
                    count,
                )))
            }
        },
    )?;
    let (latest_project, latest_root, records_written) = receipt.payload;

    let summary = thread::scope(|scope| {
        thread::Builder::new()
            .name("mark-reviewed-summary".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || -> Result<ReviewSummary, String> {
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
            })
            .map_err(|e| format!("既読サマリー再計算スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "既読サマリー再計算が途中で止まりました".to_owned())?
    })?;

    Ok(MarkSceneReviewedDto {
        updated: records_written,
        summary,
    })
}

/// 指定シーンの要約（意図）変更による下流書き直し対象規模・上流未確定シーンを返す（T7-03）。
#[tauri::command(async)]
pub(crate) fn scene_summary_impact(
    scene_id: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Option<SummaryChangeImpact>, String> {
    let (project, root) = state.core.read_session(expected_session_id, |ws, _| {
        Ok((ws.project().clone(), ws.root().to_owned()))
    })?;
    thread::scope(|scope| {
        thread::Builder::new()
            .name("summary-impact".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || -> Result<Option<SummaryChangeImpact>, String> {
                let ir = analyze(&project);
                let prov = read_provenance(&root).map_err(|e| e.to_string())?;
                let rev = read_review_log(&root).map_err(|e| e.to_string())?;
                Ok(summary_change_impact(&project, &ir, &prov, &rev, &scene_id))
            })
            .map_err(|e| format!("波及解析スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "波及解析が途中で止まりました".to_owned())?
    })
}

/// 変化の薄いシーン（決定論的検出）と、指摘ゼロの AI シーン抜き取り確認候補を返す（T7-03・T7-06）。
#[tauri::command(async)]
pub(crate) fn static_scenes_report(
    flagged_scene_ids: Vec<String>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<StaticScenesReportDto, String> {
    let (project, root) = state.core.read_session(expected_session_id, |ws, _| {
        Ok((ws.project().clone(), ws.root().to_owned()))
    })?;
    let flagged: BTreeSet<String> = flagged_scene_ids.into_iter().collect();
    thread::scope(|scope| {
        thread::Builder::new()
            .name("static-scenes".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || -> Result<StaticScenesReportDto, String> {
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
                Ok(StaticScenesReportDto {
                    static_scenes,
                    spot_checks,
                })
            })
            .map_err(|e| format!("静的シーン解析スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "静的シーン解析が途中で止まりました".to_owned())?
    })
}

/// 3 骨格生成の送信内容・トークン見積り・クラウド確認ダイジェストを事前に組み立てる（T7-04）。
#[tauri::command(async)]
pub(crate) fn prepare_story_skeletons(
    request: ai::StorySkeletonsRequest,
    connection: Option<String>,
    expected_session_id: Option<u64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PreparedStorySkeletons, String> {
    let project = state
        .core
        .read_session_required(expected_session_id, |ws, _| Ok(ws.project().clone()))?;
    let settings_path = ai_settings_file(&app)?;
    let machine = read_machine_settings_strict_at(&settings_path)?;
    let conn = resolve_skeleton_connection(&project, &machine, connection.as_deref())?;
    let _ = key_for(&conn)?;
    thread::scope(|scope| {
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
    })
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
) -> Result<StorySkeletonsResult, String> {
    // 作品切替キャンセル掃引の取りこぼしを防ぐため、プロジェクト取得前に実行を登録する。
    let (cancel, _guard) = state.core.register_ai_run(window.label(), run)?;
    let project = state
        .core
        .read_session_required(expected_session_id, |ws, _| Ok(ws.project().clone()))?;
    let settings_path = ai_settings_file(&app)?;
    let machine = read_machine_settings_strict_at(&settings_path)?;
    let conn = resolve_skeleton_connection(&project, &machine, connection.as_deref())?;
    let api_key = key_for(&conn)?;

    // 送信直前にセッションを再確認（接続解決中に別作品へ切り替わっていれば中止する）。
    state.core.verify_session_required(expected_session_id)?;

    let win_label = window.label().to_owned();
    thread::scope(|scope| {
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
    })
}

/// 選択した骨格案の採用プレビュー（ID 衝突リマップとスキップされる既存あらすじ）を返す（T7-04）。
#[tauri::command]
pub(crate) fn preview_story_skeleton_adoption(
    option: ai::StorySkeletonOption,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<SkeletonAdoptionPlan, String> {
    let (project, existing_routes) = state.core.read_session(expected_session_id, |ws, _| {
        let existing_routes: BTreeSet<String> = ws
            .synopses()
            .synopses
            .iter()
            .filter(|s| !s.body.trim().is_empty())
            .filter_map(|s| s.route.clone())
            .collect();
        Ok((ws.project().clone(), existing_routes))
    })?;
    with_ir(&project, |ir| {
        ai::plan_skeleton_adoption(ir, &existing_routes, &option)
    })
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
    if file.is_none() && new_chapter.is_none() {
        return Err("書き込む章を選んでください".to_owned());
    }
    let owner = window.label().to_owned();

    // 1. 前半：ロック保持下で排他事前チェックとプロジェクト＋既存あらすじルートのみ取得。
    let (ticket, (project, existing_routes)) = state.core.begin_long_read(
        LongReadRequest::required(expected_session_id).with_scope(EditScope::AllStory),
        |ws, _| {
            if let Some(ref f) = file {
                refuse_stale_ai_window_story_write(&owner, ws, f, None, None)?;
            }
            let existing_routes: BTreeSet<String> = ws
                .synopses()
                .synopses
                .iter()
                .filter(|s| !s.body.trim().is_empty())
                .filter_map(|s| s.route.clone())
                .collect();
            Ok((ws.project().clone(), existing_routes))
        },
    )?;

    // 2. 64MB スレッド上で計画を組み立て、同スレッド内で `commit_with_ticket` を実行する（Ir を 1MB スレッドへ返さず、write_skeleton も 64MB スタック上で動く）。
    let core = &state.core;
    let committed = with_ir(&project, |ir| {
        let plan = ai::plan_skeleton_adoption(ir, &existing_routes, &option)?;
        if plan.scenes.is_empty() {
            return Err("採用できるシーンがありません".to_owned());
        }
        let receipt = core.commit_with_ticket(
            &ticket,
            EditScope::AllStory,
            RevisionGuard::Both,
            |workspace, generator| {
                if let Some(ref f) = file {
                    refuse_stale_ai_window_story_write(&owner, workspace, f, None, None)?;
                }
                let before = file
                    .as_deref()
                    .and_then(|f| workspace.text(f))
                    .map(str::to_owned);
                let (target_file, created) = match (file.as_ref(), new_chapter.as_ref()) {
                    (None, Some(name)) => (
                        workspace.add_chapter(name).map_err(|e| e.to_string())?,
                        true,
                    ),
                    (Some(f), None) => (f.clone(), false),
                    _ => return Err("書き込む章を選んでください".to_owned()),
                };

                let written = workspace.write_skeleton(
                    &target_file,
                    &plan.scenes,
                    None,
                    "story_skeletons",
                    &model,
                    generator,
                );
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
                let mut changed_files = vec![written.file.clone()];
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
                                changed_files.push(syn_file.clone());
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

                Ok(EditOutcome::both(
                    (
                        workspace.project().clone(),
                        written.file.clone(),
                        saved.text.clone(),
                        plan.scenes.len(),
                        plan.remapped_ids.clone(),
                        synopses_written,
                        skipped_synopses,
                        synopsis_errors,
                        changes,
                        written.prior_provenance.clone(),
                        prior_field_provenance,
                    ),
                    changed_files,
                ))
            },
        )?;
        Ok(receipt.payload)
    })?;

    let (
        updated_project,
        written_file,
        saved_text,
        added_scenes,
        remapped_ids,
        synopses_written,
        skipped_synopses,
        synopsis_errors,
        changes,
        prior_line_provenance,
        prior_field_provenance,
    ) = committed;

    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&updated_project, true, None)?;

    json_response(&json!({
        "file": written_file,
        "text": saved_text,
        "summary": summary,
        "checks": checks,
        "added_scenes": added_scenes,
        "remapped_ids": remapped_ids,
        "synopses_written": synopses_written,
        "skipped_synopses": skipped_synopses,
        "synopsis_errors": synopsis_errors,
        "changes": to_json(&changes, "取り消し差分")?,
        "prior_line_provenance": to_json(&prior_line_provenance, "行出自の復元情報")?,
        "prior_field_provenance": to_json(&prior_field_provenance, "あらすじ出自の復元情報")?,
    }))
}
