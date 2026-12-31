//! 一括 AI 多言語翻訳バッチの Tauri コマンド（T6-11、D105）。
//!
//! - 実行中は `i18n/<lang>.yaml` へ一切自動書込せず、言語別チェックポイント
//!   `.cache/ai-translate-batch-<lang>.json` へ提案を保持する。
//! - `AppState.batch`（`BatchKind::Translate { lang }`）で一括点検バッチ・他言語翻訳バッチ・`ai_auto` と
//!   プロセス全体排他しつつ、点検バッチ UI と実行表示を分離する。

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use scn_core::ai::{
    self, TranslateBatchCheckpoint, TranslateBatchHost, TranslateBatchProgress,
    TranslateBatchScope, TranslateMode, TranslateProposalResolution,
};
use scn_core::{analyze, i18n, provenance};
use serde_json::json;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::ai::{
    ai_settings_file, key_for, read_machine_settings_strict, read_machine_settings_strict_at,
    register_ai_run, task_connection_with_role,
};
use crate::state::{
    BatchKind, BatchRunning, PreparedTranslateBatchPlan, acquire_batch_guard,
    clear_translate_batch_plans_for_root_lang, compute_file_fingerprint,
    compute_non_summary_sources_fingerprint, compute_project_fingerprint, next_prepared_seq,
    refuse_during_batch,
};
use crate::{
    ANALYZE_STACK_SIZE, AppState, json_response, locked, open_workspace, to_json,
    verify_workspace_session_required,
};

const MAX_PREPARED_TRANSLATE_PLANS: usize = 8;

struct TranslateBatchBroadcastGuard {
    app: AppHandle,
    session_id: u64,
    batch_id: String,
    lang: String,
}

impl Drop for TranslateBatchBroadcastGuard {
    fn drop(&mut self) {
        let _ = self.app.emit(
            "ai-batch-changed",
            json!({
                "session_id": self.session_id,
                "active": false,
                "batch_id": self.batch_id,
                "kind": { "kind": "translate", "lang": self.lang },
            }),
        );
    }
}

fn live_checks_for_checkpoint(
    project: &scn_core::Project,
    root: &std::path::Path,
    cp: &TranslateBatchCheckpoint,
) -> Result<BTreeMap<String, ai::LiveTranslationCheck>, String> {
    let lang = cp.lang.clone();
    let all_items: Vec<ai::TranslationProposalItem> = cp
        .jobs
        .iter()
        .flat_map(|j| j.proposals.iter().map(|p| p.item.clone()))
        .collect();
    if all_items.is_empty() {
        return Ok(BTreeMap::new());
    }
    let root_owned = root.to_owned();
    let project_owned = project.clone();
    thread::scope(|scope| {
        thread::Builder::new()
            .name("ai-tr-batch-verify".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, move || -> Result<_, String> {
                let ir = analyze(&project_owned);
                let file =
                    i18n::read_translations(&root_owned, &lang).map_err(|e| e.to_string())?;
                let prov = provenance::read_provenance(&root_owned).map_err(|e| e.to_string())?;
                let list = ai::verify_translation_items_live(&ir, &lang, &file, &prov, &all_items);
                Ok(list.into_iter().map(|c| (c.line.clone(), c)).collect())
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "翻訳バッチの照合が途中で止まりました".to_owned())?
    })
}

/// 指定言語の一括翻訳チェックポイントを読み込み、ライブ照合・アクティブ状態・チェックポイント言語一覧を返す。
#[tauri::command(async)]
pub(crate) fn ai_translate_batch_load(
    lang: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        (ws.project().clone(), ws.root().to_owned())
    };
    let active_run = locked(&state.batch)?
        .as_ref()
        .filter(|b| b.root == root)
        .map(|b| {
            json!({
                "batch_id": b.batch_id,
                "owner": b.owner,
                "run": b.run,
                "kind": b.kind,
            })
        });
    let active = active_run.is_some();
    let batch_languages = ai::list_translate_batch_languages(&root).unwrap_or_default();
    let file_name = ai::translate_batch_file_name(&lang)?;
    let gitignore_warning = ai::cache_gitignore_warning(&root, &file_name);

    match ai::read_translate_batch_checkpoint(&root, &lang) {
        Ok(Some(cp)) => {
            let live_checks = live_checks_for_checkpoint(&project, &root, &cp)?;
            let has_unadopted = ai::has_unadopted_translate_proposals(&cp);
            json_response(&json!({
                "checkpoint": to_json(&cp, "翻訳バッチ状態")?,
                "live_checks": to_json(&live_checks, "翻訳ライブ照合")?,
                "has_unadopted": has_unadopted,
                "problem": null,
                "gitignore_warning": gitignore_warning,
                "active": active,
                "active_run": active_run,
                "batch_languages": batch_languages,
            }))
        }
        Ok(None) => json_response(&json!({
            "checkpoint": null,
            "live_checks": {},
            "has_unadopted": false,
            "problem": null,
            "gitignore_warning": gitignore_warning,
            "active": active,
            "active_run": active_run,
            "batch_languages": batch_languages,
        })),
        Err(problem) => json_response(&json!({
            "checkpoint": null,
            "live_checks": {},
            "has_unadopted": false,
            "problem": problem,
            "gitignore_warning": gitignore_warning,
            "active": active,
            "active_run": active_run,
            "batch_languages": batch_languages,
        })),
    }
}

/// 一括翻訳バッチの事前計画を作成し、不変 `plan_id` を凍結して返す（未保存章・破損 YAML は拒否）。
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ai_translate_batch_plan(
    lang: String,
    lang_label: Option<String>,
    scope: TranslateBatchScope,
    mode: Option<TranslateMode>,
    skip_stubs: Option<bool>,
    instructions: Option<String>,
    resume: Option<bool>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    if !i18n::is_valid_lang(&lang) {
        return Err(format!("言語コードの形が正しくありません：{lang}"));
    }
    let owner = window.label().to_owned();
    let (session_id, project, root, dirty_or_conflict_files) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        let dirty: Vec<String> = ws
            .project()
            .files
            .iter()
            .filter(|f| ws.has_unsaved_or_conflicted_chapter(&f.path))
            .map(|f| f.path.clone())
            .collect();
        (
            state.workspace_session.load(Ordering::Acquire),
            ws.project().clone(),
            ws.root().to_owned(),
            dirty,
        )
    };
    refuse_during_batch(&state, &root)?;
    let lang = i18n::ensure_canonical_lang(&root, &lang).map_err(|e| e.to_string())?;

    let machine = read_machine_settings_strict(&app)?;
    let mut sources = ai::read_sources(&root);
    sources.production = ai::ProductionSnapshot::load(&root, Some(&lang), false);
    let _ = sources.production.translation_file(&lang)?;

    let rel_i18n = format!("{}/{lang}.yaml", i18n::I18N_DIR);
    let i18n_fingerprint = compute_file_fingerprint(&root, &rel_i18n)?;
    let resume_flag = resume == Some(true);
    let effective_mode = mode.unwrap_or_default();
    let effective_skip_stubs = skip_stubs.unwrap_or(true);
    let existing_cp = ai::read_translate_batch_checkpoint(&root, &lang)?;

    let tasks = ai::effective_tasks_for(&project);
    let base_task = tasks
        .into_iter()
        .find(|t| t.id == "translate_scene")
        .ok_or_else(|| "組み込みタスク translate_scene が見つかりません".to_owned())?;
    let (conn, role) = task_connection_with_role(&project, &machine, &base_task)?;

    let workspace_fp = compute_project_fingerprint(&project);
    let non_summary_fp = compute_non_summary_sources_fingerprint(&sources);

    let plan = thread::scope(|s| {
        thread::Builder::new()
            .name("ai-tr-batch-plan".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(s, || -> Result<_, String> {
                let ir = analyze(&project);
                let mut target_files: BTreeSet<String> = BTreeSet::new();
                if resume_flag
                    && let Some(cp) = existing_cp.as_ref()
                {
                    let cp_scene_ids: BTreeSet<&str> =
                        cp.jobs.iter().map(|j| j.scene_id.as_str()).collect();
                    for job in &cp.jobs {
                        target_files.insert(job.file.clone());
                    }
                    for sc in &ir.scenes {
                        if cp_scene_ids.contains(sc.id.as_str()) {
                            target_files.insert(sc.file.clone());
                        }
                    }
                } else {
                    let target_scenes =
                        ai::scenes_for_translate_scope(&ir, &scope, effective_skip_stubs)?;
                    for sc in &ir.scenes {
                        if target_scenes.contains(&sc.id) {
                            target_files.insert(sc.file.clone());
                        }
                    }
                }
                let blocked: Vec<String> = dirty_or_conflict_files
                    .iter()
                    .filter(|f| target_files.contains(f.as_str()))
                    .cloned()
                    .collect();
                if !blocked.is_empty() {
                    return Err(format!(
                        "対象の章に未保存の変更または外部変更との競合があります（{}）。保存・解決してから一括翻訳を計画してください",
                        blocked.join("、")
                    ));
                }
                let plan = ai::plan_translate_batch(
                    &project,
                    &ir,
                    &sources,
                    &base_task,
                    &conn,
                    &lang,
                    lang_label.as_deref(),
                    &scope,
                    effective_mode,
                    effective_skip_stubs,
                    instructions.as_deref(),
                    resume_flag,
                    existing_cp.as_ref(),
                )?;
                let mut plan_files: BTreeSet<&str> =
                    plan.jobs.iter().map(|j| j.file.as_str()).collect();
                let plan_scene_ids: BTreeSet<&str> =
                    plan.jobs.iter().map(|j| j.scene_id.as_str()).collect();
                for sc in &ir.scenes {
                    if plan_scene_ids.contains(sc.id.as_str()) {
                        plan_files.insert(sc.file.as_str());
                    }
                }
                let post_blocked: Vec<String> = dirty_or_conflict_files
                    .iter()
                    .filter(|f| plan_files.contains(f.as_str()))
                    .cloned()
                    .collect();
                if !post_blocked.is_empty() {
                    return Err(format!(
                        "対象の章に未保存の変更または外部変更との競合があります（{}）。保存・解決してから一括翻訳を計画してください",
                        post_blocked.join("、")
                    ));
                }
                Ok(plan)
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "一括翻訳の計画作成が途中で止まりました".to_owned())?
    })?;

    if plan.pending_chunks > 0 {
        if conn.cloud && !conn.allowed {
            return Err(ai::AiError::CloudNotAllowed(conn.name.clone()).to_string());
        }
        let _ = key_for(&conn)?;
    }

    let plan_id = ai::new_batch_id("trp");
    let effective_instructions = plan.effective_instructions.clone();
    {
        let mut plans = locked(&state.translate_batch_plans)?;
        while plans.len() >= MAX_PREPARED_TRANSLATE_PLANS {
            if let Some(oldest) = plans
                .iter()
                .min_by_key(|(_, p)| p.created_seq)
                .map(|(k, _)| k.clone())
            {
                plans.remove(&oldest);
            } else {
                break;
            }
        }
        plans.insert(
            plan_id.clone(),
            PreparedTranslateBatchPlan {
                created_seq: next_prepared_seq(),
                session_id,
                root,
                owner,
                lang,
                instructions: effective_instructions,
                project,
                sources,
                base_task,
                conn,
                role,
                workspace_fingerprint: workspace_fp,
                non_summary_sources_fingerprint: non_summary_fp,
                i18n_fingerprint,
                plan: plan.clone(),
                existing_checkpoint: existing_cp,
            },
        );
    }

    json_response(&json!({
        "plan_id": plan_id,
        "session_id": session_id,
        "plan": to_json(&plan, "一括翻訳計画")?,
    }))
}

struct AppTranslateBatchHost<'a> {
    app: &'a AppHandle,
    owner: String,
    session_id: u64,
    run: u64,
    root: PathBuf,
    settings_path: PathBuf,
    base_task: ai::AiTask,
    expected_signature: String,
    confirmed_cloud: Vec<String>,
    project: &'a scn_core::Project,
    ir: &'a scn_core::Ir,
    sources: &'a ai::ContextSources,
}

impl AppTranslateBatchHost<'_> {
    fn resolve_and_verify_live_connection(
        &self,
    ) -> Result<(ai::Connection, Option<String>), ai::RunError> {
        let state = self.app.state::<AppState>();
        if state.workspace_session.load(Ordering::Acquire) != self.session_id {
            return Err(ai::RunError::Unsupported(
                "実行の途中で作品フォルダが切り替わったため一括翻訳を中断しました".to_owned(),
            ));
        }
        let live_project = {
            let mut guard = locked(&state.workspace).map_err(ai::RunError::Unsupported)?;
            let ws = open_workspace(&mut guard).map_err(ai::RunError::Unsupported)?;
            if ws.root() != self.root {
                return Err(ai::RunError::Unsupported(
                    "実行の途中で別の作品フォルダが開かれたため一括翻訳を中断しました".to_owned(),
                ));
            }
            ws.project().clone()
        };
        let machine = read_machine_settings_strict_at(&self.settings_path)
            .map_err(ai::RunError::Unsupported)?;
        let (live_conn, _) = task_connection_with_role(&live_project, &machine, &self.base_task)
            .map_err(ai::RunError::Unsupported)?;
        if live_conn.cloud && !live_conn.allowed {
            return Err(ai::RunError::Ai(ai::AiError::CloudNotAllowed(
                live_conn.name,
            )));
        }
        let sig = live_conn.execution_signature();
        if sig != self.expected_signature {
            return Err(ai::RunError::Unsupported(format!(
                "一括翻訳の接続先または設定（{} · {}）が実行の途中で変わりました。設定を確認してからやり直します",
                live_conn.name,
                live_conn.model_label()
            )));
        }
        let token = format!("{}\t{sig}", self.base_task.id);
        if live_conn.cloud
            && live_conn.confirm_before_send
            && !self.confirmed_cloud.contains(&token)
        {
            return Err(ai::RunError::Unconfirmed);
        }
        let key = key_for(&live_conn).map_err(|e| ai::RunError::Ai(ai::AiError::NoKey(e)))?;
        Ok((live_conn, key))
    }
}

impl TranslateBatchHost for AppTranslateBatchHost<'_> {
    fn run_chunk(
        &mut self,
        task: &ai::AiTask,
        scene_id: &str,
        _conn: &ai::Connection,
        options: ai::RunOptions,
        confirmed_digest: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<ai::RunOutcome, ai::RunError> {
        let (live_conn, key) = self.resolve_and_verify_live_connection()?;
        ai::run_task_with_progress(
            self.project,
            self.ir,
            self.sources,
            task,
            Some(scene_id),
            &live_conn,
            key.as_deref(),
            confirmed_digest,
            &ai::CallOptions::default(),
            options,
            cancel,
            &mut |_| {},
        )
    }

    fn save_checkpoint(
        &mut self,
        checkpoint: &TranslateBatchCheckpoint,
        expected_batch_id: Option<&str>,
        expected_revision: Option<u64>,
        allow_discard_pending: bool,
    ) -> Result<(), String> {
        ai::save_translate_batch_checkpoint_checked(
            &self.root,
            checkpoint,
            expected_batch_id,
            expected_revision,
            allow_discard_pending,
        )
    }

    fn on_progress(&mut self, progress: &TranslateBatchProgress) {
        let _ = self.app.emit_to(
            &self.owner,
            "ai-translate-batch-progress",
            json!({
                "session_id": self.session_id,
                "run": self.run,
                "progress": progress,
            }),
        );
    }
}

/// 凍結済み `plan_id` の一括翻訳バッチを実行する（`i18n/<lang>.yaml` へは自動書込しない）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ai_translate_batch_run(
    plan_id: String,
    run: u64,
    confirmed_cloud: Option<Vec<String>>,
    discard_pending: Option<bool>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let (cancel, _registered) = register_ai_run(&state, &owner, run)?;

    let settings_path = ai_settings_file(&app)?;
    let live_machine = read_machine_settings_strict_at(&settings_path)?;
    let confirmed_tokens = confirmed_cloud.unwrap_or_default();

    let (
        plan_session_id,
        plan_root,
        plan_lang,
        plan_batch_id,
        plan_ws_fp,
        plan_src_fp,
        plan_i18n_fp,
        plan_pending_chunks,
        plan_resume,
        plan_has_existing_pending,
        plan_exec_sig,
        plan_confirm_token,
        plan_base_task,
        plan_job_files,
    ) = {
        let plans = locked(&state.translate_batch_plans)?;
        let Some(p) = plans.get(&plan_id) else {
            return Err(
                "一括翻訳の計画が見つかりません（失効した可能性があります。もう一度計画してください）"
                    .to_owned(),
            );
        };
        if p.owner != owner {
            return Err("別のウィンドウで作成された一括翻訳計画は実行できません".to_owned());
        }
        let job_files: BTreeSet<String> = p.plan.jobs.iter().map(|j| j.file.clone()).collect();
        (
            p.session_id,
            p.root.clone(),
            p.lang.clone(),
            p.plan.batch_id.clone(),
            p.workspace_fingerprint.clone(),
            p.non_summary_sources_fingerprint.clone(),
            p.i18n_fingerprint.clone(),
            p.plan.pending_chunks,
            p.plan.resume,
            p.plan.has_existing_pending_proposals,
            p.plan.execution_signature.clone(),
            format!("{}\t{}", p.base_task.id, p.plan.execution_signature),
            p.base_task.clone(),
            job_files,
        )
    };

    if !plan_resume && plan_has_existing_pending && discard_pending != Some(true) {
        return Err(format!(
            "言語 {plan_lang} の未採用の翻訳提案がチェックポイントに残っています。確認のうえで破棄するか、先に採用してください"
        ));
    }

    let live_project = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let current_session = state.workspace_session.load(Ordering::Acquire);
        if current_session != plan_session_id {
            return Err("作品が切り替わったため一括翻訳計画は無効になりました".to_owned());
        }
        let ws = open_workspace(&mut guard)?;
        if ws.root() != plan_root {
            return Err("作品フォルダが切り替わったため一括翻訳計画は無効になりました".to_owned());
        }
        if compute_project_fingerprint(ws.project()) != plan_ws_fp {
            return Err(
                "計画後に本文・設定が変更されたため一括翻訳を開始しませんでした。もう一度計画し直してください"
                    .to_owned(),
            );
        }
        let dirty: Vec<String> = plan_job_files
            .iter()
            .filter(|f| ws.has_unsaved_or_conflicted_chapter(f))
            .cloned()
            .collect();
        if !dirty.is_empty() {
            return Err(format!(
                "対象の章に未保存の変更または外部変更との競合があります（{}）。保存・解決してから一括翻訳を実行してください",
                dirty.join("、")
            ));
        }
        ws.project().clone()
    };

    let current_sources = ai::read_sources(&plan_root);
    if compute_non_summary_sources_fingerprint(&current_sources) != plan_src_fp {
        return Err(
            "計画後に企画書・文体・あらすじ等が変更されたため一括翻訳を開始しませんでした。もう一度計画し直してください"
                .to_owned(),
        );
    }
    let rel_i18n = format!("{}/{plan_lang}.yaml", i18n::I18N_DIR);
    if compute_file_fingerprint(&plan_root, &rel_i18n)? != plan_i18n_fp {
        return Err(format!(
            "計画後に {rel_i18n} が更新されたため一括翻訳を開始しませんでした。もう一度計画し直してください"
        ));
    }

    if plan_pending_chunks > 0 {
        let (live_conn, _) =
            task_connection_with_role(&live_project, &live_machine, &plan_base_task)?;
        if live_conn.cloud && !live_conn.allowed {
            return Err(ai::AiError::CloudNotAllowed(live_conn.name).to_string());
        }
        if live_conn.execution_signature() != plan_exec_sig {
            return Err(
                "計画後に接続先またはモデル設定が変更されたため一括翻訳を開始しませんでした。もう一度計画し直してください"
                    .to_owned(),
            );
        }
        let _ = key_for(&live_conn)?;
        if live_conn.cloud
            && live_conn.confirm_before_send
            && !confirmed_tokens.iter().any(|t| t == &plan_confirm_token)
        {
            return Err(
                "クラウド接続先への送信確認が一致しないため一括翻訳を開始しませんでした".to_owned(),
            );
        }
    }

    let _batch_guard = acquire_batch_guard(
        &state,
        BatchRunning {
            kind: BatchKind::Translate {
                lang: plan_lang.clone(),
            },
            root: plan_root.clone(),
            batch_id: plan_batch_id.clone(),
            owner: owner.clone(),
            run,
        },
    )?;

    let prepared = {
        let mut plans = locked(&state.translate_batch_plans)?;
        let Some(entry) = plans.remove(&plan_id) else {
            return Err("一括翻訳の計画が失効しました。もう一度計画してください".to_owned());
        };
        if entry.owner != owner || entry.session_id != plan_session_id {
            return Err("一括翻訳の計画が無効になりました。もう一度計画してください".to_owned());
        }
        entry
    };

    let _ = app.emit(
        "ai-batch-changed",
        json!({
            "session_id": prepared.session_id,
            "active": true,
            "batch_id": plan_batch_id,
            "kind": { "kind": "translate", "lang": plan_lang },
        }),
    );
    let _broadcast_guard = TranslateBatchBroadcastGuard {
        app: app.clone(),
        session_id: prepared.session_id,
        batch_id: plan_batch_id,
        lang: plan_lang,
    };

    let allow_discard = discard_pending == Some(true);
    let host_app = app.clone();
    let root_for_verify = prepared.root.clone();
    let fallback_project_for_verify = prepared.project.clone();
    let expected_verify_session = prepared.session_id;

    let outcome = tauri::async_runtime::spawn_blocking(move || {
        thread::Builder::new()
            .name("ai-tr-batch-run".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn(move || {
                let ir = analyze(&prepared.project);
                let mut host = AppTranslateBatchHost {
                    app: &host_app,
                    owner,
                    session_id: prepared.session_id,
                    run,
                    root: prepared.root.clone(),
                    settings_path,
                    base_task: prepared.base_task.clone(),
                    expected_signature: prepared.plan.execution_signature.clone(),
                    confirmed_cloud: confirmed_tokens,
                    project: &prepared.project,
                    ir: &ir,
                    sources: &prepared.sources,
                };
                ai::run_translate_batch(
                    &prepared.project,
                    &ir,
                    &prepared.sources,
                    &prepared.base_task,
                    &prepared.conn,
                    prepared.role,
                    &prepared.plan,
                    prepared.instructions.as_deref(),
                    prepared.existing_checkpoint,
                    allow_discard,
                    &cancel,
                    &mut host,
                )
            })
            .map_err(|e| format!("一括翻訳のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "一括翻訳の実行が途中で止まりました".to_owned())
    })
    .await
    .map_err(|e| format!("一括翻訳を実行できません：{e}"))??;

    // 実行中にユーザーが別ファイル等を編集した場合でも最新本文でライブ照合する（セッション一致時）。
    let latest_project_for_verify = {
        let guard = locked(&state.workspace)?;
        if state.workspace_session.load(Ordering::Acquire) == expected_verify_session
            && let Some(ws) = guard.as_ref()
            && ws.root() == root_for_verify
        {
            ws.project().clone()
        } else {
            fallback_project_for_verify
        }
    };
    let live_checks = live_checks_for_checkpoint(
        &latest_project_for_verify,
        &root_for_verify,
        &outcome.checkpoint,
    )?;

    drop(_batch_guard);
    drop(_broadcast_guard);

    json_response(&json!({
        "checkpoint": to_json(&outcome.checkpoint, "一括翻訳結果")?,
        "live_checks": to_json(&live_checks, "翻訳ライブ照合")?,
        "has_unadopted": ai::has_unadopted_translate_proposals(&outcome.checkpoint),
        "stopped": outcome.stopped,
    }))
}

/// 指定言語の一括翻訳チェックポイントを消去する（実行中・未確認の未採用提案・CAS 不一致は拒否）。
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ai_translate_batch_clear(
    lang: String,
    allow_discard_pending: Option<bool>,
    expected_batch_id: Option<String>,
    expected_revision: Option<u64>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let (session_id, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        (
            state.workspace_session.load(Ordering::Acquire),
            ws.root().to_owned(),
        )
    };
    refuse_during_batch(&state, &root)?;
    let lang = i18n::ensure_canonical_lang(&root, &lang).map_err(|e| e.to_string())?;
    ai::clear_translate_batch_checkpoint_checked(
        &root,
        &lang,
        expected_batch_id.as_deref(),
        expected_revision,
        allow_discard_pending == Some(true),
    )?;
    clear_translate_batch_plans_for_root_lang(&state, &root, &lang);
    let _ = app.emit(
        "ai-batch-changed",
        json!({
            "session_id": session_id,
            "active": false,
            "batch_id": "",
            "kind": { "kind": "translate", "lang": lang },
        }),
    );
    Ok(())
}

/// チェックポイント内の指定行 ID の採用／却下状態を更新する（実行中は拒否・CAS 検証・全ウィンドウ通知）。
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ai_translate_batch_mark(
    lang: String,
    line_ids: Vec<String>,
    resolution: TranslateProposalResolution,
    expected_batch_id: Option<String>,
    expected_revision: Option<u64>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let (session_id, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        (
            state.workspace_session.load(Ordering::Acquire),
            ws.root().to_owned(),
        )
    };
    refuse_during_batch(&state, &root)?;
    let lang = i18n::ensure_canonical_lang(&root, &lang).map_err(|e| e.to_string())?;
    let updated = ai::mark_translate_batch_proposals_checked(
        &root,
        &lang,
        &line_ids,
        resolution,
        expected_batch_id.as_deref(),
        expected_revision,
    )?;
    clear_translate_batch_plans_for_root_lang(&state, &root, &lang);
    let _ = app.emit(
        "ai-batch-changed",
        json!({
            "session_id": session_id,
            "active": false,
            "batch_id": updated.as_ref().map(|c| c.batch_id.as_str()).unwrap_or(""),
            "kind": { "kind": "translate", "lang": lang },
        }),
    );
    json_response(&json!({
        "checkpoint": to_json(&updated, "翻訳バッチ状態")?,
        "has_unadopted": updated.as_ref().is_some_and(ai::has_unadopted_translate_proposals),
    }))
}
