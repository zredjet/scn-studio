//! 複数モデル並列比較（2〜3 スロット、単一スナップショット凍結＋全スロット一括プリフライト＋副作用ゼロ。T6-09、D104）。

use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use scn_core::ai::{self, HistoryRecordKind, SystemKeys};
use scn_core::analyze;
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State, WebviewWindow};

use super::history::record_history_if_session_matches;
use super::tasks::task_for_with_ir;
use super::{key_for, read_machine_settings_strict, register_ai_run, should_record_run_error};
use crate::state::{PreparedCompareSlot, PreparedCompareSnapshot, next_prepared_seq};
use crate::{ANALYZE_STACK_SIZE, AppState, json_response, to_json};

const MIN_COMPARE_SLOTS: usize = 2;
const MAX_COMPARE_SLOTS: usize = 3;

/// 単一の作品スナップショット・文脈ソース・端末設定を凍結し、2〜3 スロットすべてを一括プリフライトする。
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ai_compare_prepare(
    task: String,
    scene: Option<String>,
    route: Option<String>,
    refine: Option<ai::RefineRequest>,
    fix_hint: Option<ai::FindingFixHint>,
    targets: Vec<ai::RunTargetOverride>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    if !(MIN_COMPARE_SLOTS..=MAX_COMPARE_SLOTS).contains(&targets.len()) {
        return Err(format!(
            "並列比較は {MIN_COMPARE_SLOTS}〜{MAX_COMPARE_SLOTS} 件のモデルを指定してください"
        ));
    }
    let owner = window.label().to_owned();
    let (session_id, project, root, dirty_chapters) =
        state
            .core
            .read_session_required(expected_session_id, |ws, meta| {
                Ok((
                    meta.session_id,
                    ws.project().clone(),
                    ws.root().to_owned(),
                    super::tasks::collect_dirty_or_conflicted_chapters(ws),
                ))
            })?;
    let machine = read_machine_settings_strict(&app)?;
    let mut sources = ai::read_sources(&root);
    super::tasks::attach_production_snapshot(
        &root,
        &project,
        &task,
        route.as_deref(),
        &mut sources,
    )?;

    let prepared_outcome = thread::scope(|scope| {
        thread::Builder::new()
            .name("ai-compare-prepare".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || -> Result<_, String> {
                let ir = analyze(&project);
                let mut base_task = task_for_with_ir(
                    &project,
                    Some(&ir),
                    &task,
                    route.as_deref(),
                    scene.as_deref(),
                )?;
                if base_task.level == ai::TaskLevel::Auto {
                    return Err("自律タスクは複数モデル並列比較の対象外です".to_owned());
                }
                if base_task.output == ai::TaskOutput::ContinuationCandidates
                    && route.as_deref().map(str::trim).unwrap_or("").is_empty()
                {
                    return Err(
                        "続きの候補の並列比較は、エディタのカーソル位置から起動してください"
                            .to_owned(),
                    );
                }
                // 実制作タスクは全スロット同一チャンクで比較するため、最小出力予算で 1 回計画して凍結する（T6-11・T6-12）。
                type ResolvedCompareTarget = (
                    ai::RunTargetOverride,
                    Result<(ai::Connection, Option<ai::ModelRole>), String>,
                );
                let resolved_targets: Vec<ResolvedCompareTarget> = targets
                    .into_iter()
                    .map(|target| {
                        let r = ai::resolve_target_override(
                            &project.settings,
                            &machine,
                            Some(&SystemKeys),
                            &target,
                        );
                        (target, r)
                    })
                    .collect();
                let mut production_meta: Option<super::tasks::ProductionPrepareMeta> = None;
                if matches!(
                    base_task.output,
                    ai::TaskOutput::Translations | ai::TaskOutput::ActingNotes
                ) {
                    let sc_id = scene
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| format!("{} は対象シーンを指定してください", base_task.name))?;
                    let sc = ir
                        .scenes
                        .iter()
                        .find(|s| s.id == sc_id)
                        .ok_or_else(|| format!("シーン {sc_id} が見つかりません"))?;
                    if dirty_chapters.iter().any(|f| f == &sc.file) {
                        return Err(format!(
                            "{} に未保存の編集または外部変更との競合があります。保存・解決してから実行してください",
                            sc.file
                        ));
                    }
                    let min_output = resolved_targets
                        .iter()
                        .filter_map(|(_, r)| r.as_ref().ok().map(|(c, _)| c.budget().output() as usize))
                        .min()
                        .unwrap_or(4096);
                    match base_task.output {
                        ai::TaskOutput::Translations => {
                            let req = ai::parse_translate_request(route.as_deref())?;
                            match ai::plan_translation_task(
                                &project, &ir, &sources, &base_task, sc_id, &req, min_output,
                            )? {
                                ai::ProductionPlanOutcome::NoTargets { reason } => {
                                    return Ok(Err(reason));
                                }
                                ai::ProductionPlanOutcome::Ready(planned) => {
                                    production_meta = Some(super::tasks::ProductionPrepareMeta {
                                        target_line_ids: planned.target_line_ids,
                                        total_eligible_lines: planned.total_eligible_lines,
                                        remaining_line_ids: planned.remaining_line_ids,
                                        next_chunk_line_ids: planned.next_chunk_line_ids,
                                        duplicate_ids_in_scene: planned.duplicate_ids_in_scene,
                                        has_yaml_comments: planned.has_yaml_comments,
                                        disclosure_categories: planned.disclosure_categories,
                                    });
                                    base_task = planned.task;
                                }
                            }
                        }
                        ai::TaskOutput::ActingNotes => {
                            let req = ai::parse_acting_notes_request(route.as_deref())?;
                            match ai::plan_acting_notes_task(
                                &project, &ir, &sources, &base_task, sc_id, &req, min_output,
                            )? {
                                ai::ProductionPlanOutcome::NoTargets { reason } => {
                                    return Ok(Err(reason));
                                }
                                ai::ProductionPlanOutcome::Ready(planned) => {
                                    production_meta = Some(super::tasks::ProductionPrepareMeta {
                                        target_line_ids: planned.target_line_ids,
                                        total_eligible_lines: planned.total_eligible_lines,
                                        remaining_line_ids: planned.remaining_line_ids,
                                        next_chunk_line_ids: planned.next_chunk_line_ids,
                                        duplicate_ids_in_scene: planned.duplicate_ids_in_scene,
                                        has_yaml_comments: planned.has_yaml_comments,
                                        disclosure_categories: planned.disclosure_categories,
                                    });
                                    base_task = planned.task;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                ai::runnable(&base_task)?;
                let mut prepared_slots = Vec::with_capacity(resolved_targets.len());
                let mut slots_json = Vec::with_capacity(resolved_targets.len());
                for (slot_index, (target, resolved)) in resolved_targets.into_iter().enumerate() {
                    match resolved {
                        Ok((conn, role)) => {
                            let budget = conn.budget();
                            let input_limit =
                                budget.context_tokens.saturating_sub(budget.output()) as usize;
                            let mut slot_task = base_task.clone();
                            let mut prep_err = None;
                            if let Some(hint) = fix_hint.as_ref() {
                                match ai::apply_fix_hint(
                                    &slot_task,
                                    &project,
                                    &ir,
                                    Some(&sources),
                                    hint,
                                ) {
                                    Ok(t) => slot_task = t,
                                    Err(e) => prep_err = Some(e),
                                }
                            }
                            if prep_err.is_none()
                                && let Some(ref_req) = refine.as_ref()
                            {
                                match ai::apply_refine(&slot_task, ref_req, input_limit) {
                                    Ok(t) => slot_task = t,
                                    Err(e) => prep_err = Some(e),
                                }
                            }
                            if let Some(err) = prep_err {
                                slots_json.push(json!({
                                    "slot_index": slot_index,
                                    "target": target,
                                    "ready": false,
                                    "error": err,
                                    "digest": null,
                                    "assembled": null,
                                    "connection": null,
                                    "role": role,
                                }));
                                prepared_slots.push(PreparedCompareSlot {
                                    target,
                                    task: slot_task,
                                    connection: Err(err),
                                    digest: None,
                                    consumed: false,
                                });
                                continue;
                            }
                            let opts = ai::AssembleOptions::for_connection(
                                &conn,
                                &slot_task,
                                ai::PrefixMode::Compact,
                            );
                            let assembled = ai::assemble_with_options(
                                &project,
                                &ir,
                                &sources,
                                &slot_task,
                                scene.as_deref(),
                                conn.budget(),
                                opts,
                            );
                            let digest = ai::content_digest(&conn, &assembled);
                            let problem = assembled.problem.clone();
                            let ready = problem.is_none();
                            slots_json.push(json!({
                                "slot_index": slot_index,
                                "target": target,
                                "ready": ready,
                                "error": problem,
                                "digest": if ready { Some(&digest) } else { None },
                                "assembled": to_json(&assembled, "文脈")?,
                                "role": role,
                                "connection": {
                                    "name": conn.name,
                                    "model": conn.model_label(),
                                    "destination": conn.destination(),
                                    "execution_signature": conn.execution_signature(),
                                    "cloud": conn.cloud,
                                    "allowed": conn.allowed,
                                    "confirm_before_send": conn.confirm_before_send,
                                    "structured": conn.sends_structured_output_for_task(&slot_task),
                                    "effort": conn.effort,
                                    "context_tokens": conn.context_tokens,
                                    "output_tokens": conn.budget().output(),
                                },
                            }));
                            prepared_slots.push(PreparedCompareSlot {
                                target,
                                task: slot_task,
                                connection: match problem {
                                    None => Ok((conn, role)),
                                    Some(p) => Err(p),
                                },
                                digest: ready.then_some(digest),
                                consumed: false,
                            });
                        }
                        Err(err) => {
                            slots_json.push(json!({
                                "slot_index": slot_index,
                                "target": target,
                                "ready": false,
                                "error": err,
                                "digest": null,
                                "assembled": null,
                                "connection": null,
                                "role": null,
                            }));
                            prepared_slots.push(PreparedCompareSlot {
                                target,
                                task: base_task.clone(),
                                connection: Err(err),
                                digest: None,
                                consumed: false,
                            });
                        }
                    }
                }
                Ok(Ok((prepared_slots, slots_json, production_meta)))
            })
            .map_err(|e| format!("比較準備のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "比較準備が途中で止まりました".to_owned())?
    })?;

    let (prepared_slots, slots_json, production_meta) = match prepared_outcome {
        Err(reason) => {
            return json_response(&json!({
                "nothing_to_do": true,
                "nothing_to_do_reason": reason,
                "compare_id": null,
                "all_ready": false,
                "session_id": session_id,
                "slots": [],
                "production_meta": null,
            }));
        }
        Ok(ok) => ok,
    };

    // D104：全スロット一括プリフライト。1 件でも準備不能があればスナップショットを登録せず部分課金を防ぐ。
    let all_ready = prepared_slots
        .iter()
        .all(|s| s.connection.is_ok() && s.digest.is_some());
    let compare_id = if all_ready {
        let id = ai::new_batch_id("cmp");
        state.core.insert_compare_snapshot(
            id.clone(),
            PreparedCompareSnapshot {
                created_seq: next_prepared_seq(),
                group_id: id.clone(),
                session_id,
                root,
                owner,
                scene,
                project,
                sources,
                slots: prepared_slots,
            },
        )?;
        Some(id)
    } else {
        None
    };

    json_response(&json!({
        "nothing_to_do": false,
        "nothing_to_do_reason": null,
        "compare_id": compare_id,
        "all_ready": all_ready,
        "session_id": session_id,
        "slots": slots_json,
        "production_meta": to_json(&production_meta, "実制作メタ情報")?,
    }))
}

/// 凍結済み比較スナップショットの 1 スロットを副作用ゼロで並列実行する。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ai_compare_run_slot(
    compare_id: String,
    slot_index: usize,
    run: u64,
    digest: String,
    group_id: Option<String>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let (cancel, _registered) = register_ai_run(&state, &owner, run)?;
    state.core.verify_session_required(expected_session_id)?;

    // 最新の端末設定・作品設定を再読込し、準備後のクラウド無効化・設定変更・確認有効化を fail-closed 検知する（D104）。
    let live_machine = read_machine_settings_strict(&app)?;
    let (live_session, live_root, live_settings) =
        state
            .core
            .read_session_required(expected_session_id, |ws, meta| {
                Ok((
                    meta.session_id,
                    ws.root().to_owned(),
                    ws.project().settings.clone(),
                ))
            })?;

    // 1. まずロック保持下でスロット条件を検査し、OS キーチェーン参照に必要な対象と準備済み接続だけ取り出す（I/O でロックを塞がない）。
    let (slot_target, prepared_conn, expected_digest) =
        state.core.peek_compare_snapshot(&compare_id, |snap| {
            if snap.owner != owner {
                return Err("別ウィンドウで作成した比較スナップショットは実行できません".to_owned());
            }
            if snap.session_id != live_session || snap.root != live_root {
                return Err("作品が切り替わったため比較実行を中止しました".to_owned());
            }
            let slot = snap
                .slots
                .get(slot_index)
                .ok_or_else(|| format!("比較スロット番号 {slot_index} が範囲外です"))?;
            if slot.consumed {
                return Err("この比較スロットはすでに実行済みです（やり直してください）".to_owned());
            }
            let (prepared_conn, _) = slot.connection.clone()?;
            let expected_digest = slot
                .digest
                .clone()
                .ok_or_else(|| "このスロットの準備が完了していません".to_owned())?;
            if expected_digest != digest {
                return Err(
                    "比較スナップショットのダイジェストが一致しません（やり直してください）"
                        .to_owned(),
                );
            }
            Ok((slot.target.clone(), prepared_conn, expected_digest))
        })?;

    // 2. ロック外（ブロッキングスレッド）で OS キーチェーンを含む接続再解決を行い、条件逸脱を fail-closed 拒否する。
    let (live_conn, live_role) = tauri::async_runtime::spawn_blocking(move || {
        ai::resolve_target_override(
            &live_settings,
            &live_machine,
            Some(&SystemKeys),
            &slot_target,
        )
    })
    .await
    .map_err(|e| format!("比較接続先の再確認に失敗しました：{e}"))??;
    if live_conn.cloud && !live_conn.allowed {
        return Err(ai::AiError::CloudNotAllowed(live_conn.name).to_string());
    }
    if live_conn.execution_signature() != prepared_conn.execution_signature() {
        return Err(
            "比較準備のあとに接続先またはモデル設定が変わりました（もう一度比較を実行してください）"
                .to_owned(),
        );
    }
    if live_conn.confirm_before_send && !prepared_conn.confirm_before_send {
        return Err(
            "比較準備のあとにクラウドの送信前確認が有効になりました（もう一度比較を実行してください）"
                .to_owned(),
        );
    }

    // 3. 最後に短時間ロックでセッション・未消費・ダイジェストを再検証してスロットを 1 回消費する。
    let (started_session, root, scene, project, sources, slot_task, effective_group_id) =
        state.core.with_compare_snapshot_mut(&compare_id, |snap| {
            if state.core.current_session_id() != live_session {
                return Err("作品が切り替わったため比較実行を中止しました".to_owned());
            }
            if snap.owner != owner {
                return Err("別ウィンドウで作成した比較スナップショットは実行できません".to_owned());
            }
            if snap.session_id != live_session || snap.root != live_root {
                return Err("作品が切り替わったため比較実行を中止しました".to_owned());
            }
            let slot = snap
                .slots
                .get_mut(slot_index)
                .ok_or_else(|| format!("比較スロット番号 {slot_index} が範囲外です"))?;
            if slot.consumed {
                return Err("この比較スロットはすでに実行済みです（やり直してください）".to_owned());
            }
            if slot.digest.as_deref() != Some(expected_digest.as_str()) {
                return Err(
                    "比較スナップショットのダイジェストが一致しません（やり直してください）"
                        .to_owned(),
                );
            }
            slot.consumed = true;
            let slot_task_cloned = slot.task.clone();
            Ok((
                snap.session_id,
                snap.root.clone(),
                snap.scene.clone(),
                snap.project.clone(),
                snap.sources.clone(),
                slot_task_cloned,
                group_id.unwrap_or_else(|| snap.group_id.clone()),
            ))
        })?;

    let emitter = app.clone();
    let owner_for_thread = owner.clone();
    let root_for_thread = root.clone();
    let task_for_history = slot_task.clone();
    let conn_for_history = live_conn.clone();
    let scene_for_history = scene.clone();

    let result = tauri::async_runtime::spawn_blocking(move || {
        let key = key_for(&live_conn)?;
        thread::Builder::new()
            .name("ai-compare-slot".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn(move || -> Result<_, String> {
                let ir = analyze(&project);
                let started = Instant::now();
                const FLUSH_INTERVAL: Duration = Duration::from_millis(100);
                const FLUSH_BYTES: usize = 1024;
                let mut seq: u64 = 0;
                let mut cur_attempt: u32 = 1;
                let mut cur_phase: Option<ai::StreamPhase> = None;
                let mut chars: usize = 0;
                let mut pending_delta = String::new();
                let mut pending_reset = false;
                let mut pending_progress = false;
                let mut last_emit = Instant::now();

                let emit_event = |seq: &mut u64,
                                  attempt: u32,
                                  phase: ai::StreamPhase,
                                  chars: usize,
                                  pending_delta: &mut String,
                                  pending_reset: &mut bool,
                                  pending_progress: &mut bool,
                                  last_emit: &mut Instant| {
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
                        &owner_for_thread,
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
                    *last_emit = Instant::now();
                };

                let outcome = ai::run_task_with_progress(
                    &project,
                    &ir,
                    &sources,
                    &slot_task,
                    scene.as_deref(),
                    &live_conn,
                    key.as_deref(),
                    Some(&expected_digest),
                    &ai::CallOptions::default(),
                    ai::RunOptions {
                        prefix_mode: ai::PrefixMode::Compact,
                        repair: ai::RepairPolicy::Once,
                        cache_prefix: false,
                        enforce_digest: true,
                    },
                    &cancel,
                    &mut |progress| {
                        if cancel.load(Ordering::Relaxed) {
                            pending_delta.clear();
                            pending_reset = false;
                            pending_progress = false;
                            return;
                        }
                        if progress.attempt != cur_attempt {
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
                let elapsed_ms = started.elapsed().as_millis() as u64;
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
                let hist_record = match &outcome {
                    Ok(ok) if !cancel.load(Ordering::Relaxed) => Some(ai::build_history_record(
                        &project,
                        &ir,
                        &task_for_history,
                        &conn_for_history,
                        live_role,
                        HistoryRecordKind::Compare,
                        Some(effective_group_id.clone()),
                        ok,
                        elapsed_ms,
                    )),
                    Err(e) if should_record_run_error(e) => Some(ai::build_error_history_record(
                        &ir,
                        &task_for_history,
                        &conn_for_history,
                        live_role,
                        HistoryRecordKind::Compare,
                        Some(effective_group_id.clone()),
                        scene_for_history.as_deref(),
                        ai::Usage::default(),
                        elapsed_ms,
                        &e.to_string(),
                    )),
                    _ => None,
                };
                Ok((outcome, elapsed_ms, hist_record))
            })
            .map_err(|e| format!("比較実行のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "比較実行が途中で止まりました".to_owned())?
    })
    .await
    .map_err(|e| format!("比較スロットを実行できません：{e}"))??;

    let (outcome, elapsed_ms, hist_record) = result;
    let history_problem = hist_record.and_then(|rec| {
        record_history_if_session_matches(&state, &app, started_session, &root_for_thread, rec)
    });
    let outcome = outcome.map_err(|e| e.to_string())?;
    let mut value = to_json(&outcome, "比較実行の結果")?;
    if let Value::Object(map) = &mut value {
        map.insert("summary_problem".to_owned(), Value::Null);
        map.insert("elapsed_ms".to_owned(), json!(elapsed_ms));
        map.insert("role".to_owned(), to_json(&live_role, "役割")?);
        map.insert("history_problem".to_owned(), json!(history_problem));
    }
    json_response(&value)
}
