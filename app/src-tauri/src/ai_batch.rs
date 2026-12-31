//! 章・ルート・作品全体の一括バッチ AI 点検 Tauri コマンド（T6-10、D104）。

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::thread;

use scn_core::ai::{
    self, BatchCheckpoint, BatchHost, BatchOptions, BatchProgressEvent, BatchScope,
    HistoryRecordKind, HistoryTarget, SystemKeys,
};
use scn_core::analyze;
use serde_json::json;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::ai::history::record_history_if_session_matches;
use crate::ai::{
    ai_settings_file, key_for, read_machine_settings_strict_at, register_ai_run,
    task_connection_with_role,
};
use crate::state::{
    BatchRunning, PreparedBatchPlan, acquire_batch_guard, clear_batch_plans_for_root,
    compute_non_summary_sources_fingerprint, compute_project_fingerprint, next_prepared_seq,
    refuse_during_batch,
};
use crate::{
    ANALYZE_STACK_SIZE, AppState, json_response, locked, open_workspace, to_json,
    verify_workspace_session_required,
};

const MAX_PREPARED_BATCH_PLANS: usize = 8;

/// バッチ開始／終了を確実に全ウィンドウへ通知するガード（途中エラーでも他ウィンドウのロック表示を解除）。
struct BatchBroadcastGuard {
    app: AppHandle,
    session_id: u64,
    batch_id: String,
}

impl Drop for BatchBroadcastGuard {
    fn drop(&mut self) {
        let _ = self.app.emit(
            "ai-batch-changed",
            json!({
                "session_id": self.session_id,
                "active": false,
                "batch_id": self.batch_id,
                "kind": { "kind": "inspect" },
            }),
        );
    }
}

/// 一括バッチ点検の事前計画を作成し、不変 `plan_id` を凍結して返す。
/// 計画時に対象章に未保存編集または未解決の外部変更がある場合は拒否する（D104）。
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ai_batch_plan(
    scope: BatchScope,
    task_ids: Vec<String>,
    options: Option<BatchOptions>,
    resume: Option<bool>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let (session_id, project, root, dirty_or_conflict_files) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        let dirty: Vec<String> = ws
            .project()
            .files
            .iter()
            .filter(|f| ws.is_dirty(&f.path) || ws.has_pending_conflict(&f.path))
            .map(|f| f.path.clone())
            .collect();
        (
            state.workspace_session.load(Ordering::Acquire),
            ws.project().clone(),
            ws.root().to_owned(),
            dirty,
        )
    };
    let settings_path = ai_settings_file(&app)?;
    let machine = read_machine_settings_strict_at(&settings_path)?;
    let sources = ai::read_sources(&root);
    let workspace_fingerprint = compute_project_fingerprint(&project);
    let non_summary_sources_fingerprint = compute_non_summary_sources_fingerprint(&sources);
    let resume_flag = resume.unwrap_or(false);

    let (plan, existing_cp) = thread::scope(|scope_th| {
        thread::Builder::new()
            .name("ai-batch-plan".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope_th, || -> Result<_, String> {
                let ir = analyze(&project);
                let existing = if resume_flag {
                    ai::read_batch_checkpoint(&root)?
                } else {
                    None
                };
                // 再開時はチェックポイントに保存された設定を復元する（設定変更は新規バッチ）。
                let (eff_scope, eff_tasks, eff_opts) = match &existing {
                    Some(cp) => (cp.scope.clone(), cp.task_ids.clone(), cp.options),
                    None => (scope, task_ids, options.unwrap_or_default()),
                };
                let target_files = ai::batch_scope_files(&project, &ir, &eff_scope)?;
                let unsaved: Vec<&str> = target_files
                    .iter()
                    .filter(|f| dirty_or_conflict_files.iter().any(|d| d == *f))
                    .map(String::as_str)
                    .collect();
                if !unsaved.is_empty() {
                    return Err(format!(
                        "対象の章に保存していない変更または未解決の外部変更があります（{}）。保存・解決してから一括点検を実行します",
                        unsaved.join("、")
                    ));
                }
                let plan = ai::plan_batch(
                    &project,
                    &ir,
                    &sources,
                    &machine,
                    &SystemKeys,
                    eff_scope,
                    &eff_tasks,
                    eff_opts,
                    existing.as_ref(),
                )?;
                Ok((plan, existing))
            })
            .map_err(|e| format!("一括点検の計画スレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "一括点検の計画が途中で止まりました".to_owned())?
    })?;

    let plan_id = plan.plan_id.clone();
    {
        let mut plans = locked(&state.batch_plans)?;
        while plans.len() >= MAX_PREPARED_BATCH_PLANS {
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
            plan_id,
            PreparedBatchPlan {
                created_seq: next_prepared_seq(),
                session_id,
                root,
                owner,
                project,
                sources,
                workspace_fingerprint,
                non_summary_sources_fingerprint,
                plan: plan.clone(),
                existing_checkpoint: existing_cp,
            },
        );
    }

    json_response(&to_json(&plan, "一括点検の計画")?)
}

struct AppBatchHost<'a> {
    app: &'a AppHandle,
    owner: String,
    session_id: u64,
    run: u64,
    root: PathBuf,
    settings_path: PathBuf,
    frozen_sources: ai::ContextSources,
    confirmed_cloud: Vec<String>,
    expected_batch_id: Option<String>,
    expected_revision: Option<u64>,
    seq: u64,
}

impl BatchHost for AppBatchHost<'_> {
    fn resolve_and_verify_connection(
        &mut self,
        task: &ai::AiTask,
        expected_signature: &str,
    ) -> Result<(ai::Connection, Option<String>, Option<ai::ModelRole>), String> {
        let state = self.app.state::<AppState>();
        if state.workspace_session.load(Ordering::Acquire) != self.session_id {
            return Err(
                "実行の途中で作品フォルダが切り替わったため一括点検を中断しました".to_owned(),
            );
        }
        let live_project = {
            let mut guard = locked(&state.workspace)?;
            let ws = open_workspace(&mut guard)?;
            if ws.root() != self.root {
                return Err(
                    "実行の途中で別の作品フォルダが開かれたため一括点検を中断しました".to_owned(),
                );
            }
            ws.project().clone()
        };
        let machine = read_machine_settings_strict_at(&self.settings_path)?;
        let (conn, role) = task_connection_with_role(&live_project, &machine, task)?;
        if conn.cloud && !conn.allowed {
            return Err(ai::AiError::CloudNotAllowed(conn.name).to_string());
        }
        let sig = conn.execution_signature();
        if sig != expected_signature {
            return Err(format!(
                "{} の接続先または設定（{} · {}）が実行の途中で変わりました。設定を確認してからやり直します",
                task.name,
                conn.name,
                conn.model_label()
            ));
        }
        let token = format!("{}\t{sig}", task.id);
        if conn.cloud && conn.confirm_before_send && !self.confirmed_cloud.contains(&token) {
            return Err(format!(
                "{} の実行の途中でクラウドの送信前確認が有効になりました（{} · {}）。設定を確認してからやり直します",
                task.name,
                conn.name,
                conn.model_label()
            ));
        }
        let key = key_for(&conn)?;
        Ok((conn, key, role))
    }

    fn persist_summary(
        &mut self,
        scene_id: &str,
        source: &str,
        summary: &str,
    ) -> Result<(), String> {
        ai::upsert_summary(&self.root, scene_id, source, summary).map(|_| ())
    }

    fn reload_sources(&mut self) -> ai::ContextSources {
        // 計画時に確認した `concept.md`・`style.md`・`ideas`・`plot` は凍結したまま、`.cache/summaries.json` のみ再読込する。
        let mut next = self.frozen_sources.clone();
        if let ai::CacheRead::Ok(summaries) =
            ai::read_cache_json::<ai::SummaryCache>(&self.root, ai::SUMMARY_CACHE_FILE_NAME)
        {
            next.summaries = summaries;
        }
        next
    }

    fn save_checkpoint(&mut self, checkpoint: &BatchCheckpoint) -> Result<(), String> {
        let res = ai::save_batch_checkpoint_checked(
            &self.root,
            checkpoint,
            self.expected_batch_id.as_deref(),
            self.expected_revision,
        );
        if res.is_ok() {
            self.expected_batch_id = Some(checkpoint.batch_id.clone());
            self.expected_revision = Some(checkpoint.revision);
        }
        res
    }

    fn emit_progress(&mut self, event: BatchProgressEvent) {
        self.seq += 1;
        let _ = self.app.emit_to(
            &self.owner,
            "ai-batch-progress",
            json!({
                "session_id": self.session_id,
                "run": self.run,
                "seq": self.seq,
                "event": event,
            }),
        );
    }
}

/// 凍結済みプラン（`plan_id`）で一括バッチ点検を実行する。
/// プロセス全体（メインウィンドウ・別ウィンドウ共通）で 1 本に排他し、`ai_auto` とも相互排他する（D104）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ai_batch_run(
    plan_id: String,
    run: u64,
    confirmed_cloud: Vec<String>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let (cancel, _registered) = register_ai_run(&state, &owner, run)?;
    verify_workspace_session_required(&state, expected_session_id)?;

    // 1. まずプランを消費せずに検証（所有者・セッション・クラウド確認トークン）する。
    let (plan_session_id, plan_root, plan_batch_id, plan_ws_fp, plan_src_fp, plan_resume_check) = {
        let plans = locked(&state.batch_plans)?;
        let Some(entry) = plans.get(&plan_id) else {
            return Err(
                "一括点検の計画が見つからないか実行済みです（もう一度開始してください）".to_owned(),
            );
        };
        if entry.owner != owner {
            return Err("別ウィンドウで作成した一括点検計画は実行できません".to_owned());
        }
        if state.workspace_session.load(Ordering::Acquire) != entry.session_id {
            return Err("作品が切り替わったため一括点検を中止しました".to_owned());
        }
        for token in &entry.plan.cloud_confirm_tokens {
            if !confirmed_cloud.contains(token) {
                return Err(
                    "クラウド送信の確認が済んでいません。内容を確認してから実行します".to_owned(),
                );
            }
        }
        (
            entry.session_id,
            entry.root.clone(),
            entry.plan.batch_id.clone(),
            entry.workspace_fingerprint.clone(),
            entry.non_summary_sources_fingerprint.clone(),
            entry
                .plan
                .resuming_batch_id
                .clone()
                .map(|id| (id, entry.plan.expected_checkpoint_revision)),
        )
    };

    // 2. 計画作成から実行開始までの間に作品本文・設定・企画書／文体／あらすじが変更されていないか検証する。
    {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        if ws.root() != plan_root {
            return Err("作品が切り替わったため一括点検を中止しました".to_owned());
        }
        if compute_project_fingerprint(ws.project()) != plan_ws_fp {
            return Err(
                "計画の作成後に本文や設定が変更されました。内容を確認するためもう一度計画してください"
                    .to_owned(),
            );
        }
        if ws
            .project()
            .files
            .iter()
            .any(|f| ws.is_dirty(&f.path) || ws.has_pending_conflict(&f.path))
        {
            return Err(
                "未保存の変更または未解決の外部変更があるため一括点検を開始できません（保存・解決してからやり直してください）"
                    .to_owned(),
            );
        }
    }
    let live_sources = ai::read_sources(&plan_root);
    if compute_non_summary_sources_fingerprint(&live_sources) != plan_src_fp {
        return Err(
            "計画の作成後に企画書・文体・メモ・あらすじが変更されました。もう一度計画してください"
                .to_owned(),
        );
    }

    // 3. 再開プランの場合、チェックポイントが消去・更新されていないか事前検証する。
    if let Some((ref exp_id, exp_rev)) = plan_resume_check {
        match ai::read_batch_checkpoint(&plan_root)? {
            Some(cp) if &cp.batch_id == exp_id && exp_rev.is_none_or(|r| cp.revision == r) => {}
            _ => {
                return Err(
                    "チェックポイントが変更または消去されたため再開できません（最新の状態を読み直してください）"
                        .to_owned(),
                );
            }
        }
    }

    // 4. バッチ排他ロックを取得してからプランを 1 回消費する（別バッチ実行中で失敗してもプランを誤消去しない）。
    let _batch_guard = acquire_batch_guard(
        &state,
        BatchRunning {
            kind: crate::state::BatchKind::Inspect,
            root: plan_root.clone(),
            batch_id: plan_batch_id.clone(),
            owner: owner.clone(),
            run,
        },
    )?;

    let prepared = {
        let mut plans = locked(&state.batch_plans)?;
        let Some(entry) = plans.remove(&plan_id) else {
            return Err(
                "一括点検の計画が失効しました（設定変更または再読込が行われました。もう一度開始してください）"
                    .to_owned(),
            );
        };
        if entry.owner != owner || entry.session_id != plan_session_id {
            return Err("一括点検の計画が無効になりました（もう一度開始してください）".to_owned());
        }
        entry
    };

    // 他ウィンドウへ実行開始を通知し、終了時（エラー含む）は Drop ガードで確実に解除通知を送る。
    let _ = app.emit(
        "ai-batch-changed",
        json!({
            "session_id": prepared.session_id,
            "active": true,
            "batch_id": plan_batch_id,
            "kind": { "kind": "inspect" },
        }),
    );
    let _broadcast_guard = BatchBroadcastGuard {
        app: app.clone(),
        session_id: prepared.session_id,
        batch_id: plan_batch_id,
    };

    let settings_path = ai_settings_file(&app)?;
    let started_session = prepared.session_id;
    let root = prepared.root.clone();
    let host_app = app.clone();
    let expected_batch_id = prepared.plan.resuming_batch_id.clone();
    let expected_revision = prepared.plan.expected_checkpoint_revision;
    let frozen_sources = prepared.sources.clone();

    let outcome = tauri::async_runtime::spawn_blocking(move || {
        thread::Builder::new()
            .name("ai-batch-run".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn(move || {
                let ir = analyze(&prepared.project);
                let mut host = AppBatchHost {
                    app: &host_app,
                    owner,
                    session_id: started_session,
                    run,
                    root: prepared.root.clone(),
                    settings_path,
                    frozen_sources,
                    confirmed_cloud,
                    expected_batch_id,
                    expected_revision,
                    seq: 0,
                };
                ai::run_batch_plan(
                    &prepared.project,
                    &ir,
                    prepared.sources,
                    &prepared.plan,
                    prepared.existing_checkpoint,
                    &ai::CallOptions::default(),
                    &cancel,
                    &mut host,
                )
            })
            .map_err(|e| format!("一括点検のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "一括点検が途中で止まりました".to_owned())
    })
    .await
    .map_err(|e| format!("一括点検を実行できません：{e}"))??;

    // 完了時の指摘解決は最新のワークスペース状態（セッション一致時）で行う。
    let latest_project = {
        let guard = locked(&state.workspace)?;
        if state.workspace_session.load(Ordering::Acquire) == started_session {
            guard.as_ref().map(|ws| ws.project().clone())
        } else {
            None
        }
    };
    let resolved_findings = if let Some(proj) = latest_project {
        let cp_for_resolve = outcome.checkpoint.clone();
        thread::scope(|scope| {
            thread::Builder::new()
                .name("ai-batch-resolve-final".into())
                .stack_size(ANALYZE_STACK_SIZE)
                .spawn_scoped(scope, || {
                    let ir = analyze(&proj);
                    ai::resolve_batch_findings(&proj, &ir, &cp_for_resolve)
                })
                .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
                .join()
                .map_err(|_| "バッチ指摘の解決が途中で止まりました".to_owned())
        })?
    } else {
        Vec::new()
    };

    // 今回呼び出しで新たに発生した課金差分のみタスク単位で履歴へ記録する（再開時の二重計上をゼロにする）。
    let mut history_problem: Option<String> = None;
    for delta in &outcome.deltas {
        let total_delta = delta.done_count + delta.failed_count;
        if total_delta == 0 {
            continue;
        }
        let status = if delta.task.output == ai::TaskOutput::Summary {
            format!(
                "一括要約 {}件（失敗 {}件）",
                delta.done_count, delta.failed_count
            )
        } else {
            format!(
                "一括点検 {}シーン・指摘 {}件（失敗 {}件）",
                delta.done_count, delta.finding_count, delta.failed_count
            )
        };
        let scope_label = match &outcome.checkpoint.scope {
            BatchScope::Chapter { file } => format!("章：{file}"),
            BatchScope::Route { route: Some(r), .. } => format!("ルート：{r}"),
            BatchScope::Route { route: None, .. } => "共通ルート".to_owned(),
            BatchScope::Project => "作品全体".to_owned(),
        };
        let rec = ai::AiHistoryRecord {
            id: ai::new_history_id(),
            at: ai::now_utc_iso(),
            group_id: Some(outcome.checkpoint.batch_id.clone()),
            task_id: delta.task.id.clone(),
            task_name: delta.task.name.clone(),
            task_level: delta.task.level,
            task_output: delta.task.output,
            target: HistoryTarget::Project,
            target_label: Some(scope_label),
            connection: delta.connection.name.clone(),
            model: delta.connection.model_label().to_owned(),
            role: delta.role,
            via: Some(delta.connection.via),
            effort: delta.connection.effort,
            kind: HistoryRecordKind::Batch,
            status,
            usage: delta.usage,
            elapsed_ms: delta.elapsed_ms,
            repaired: false,
            error: outcome.stopped.clone(),
            payload_omitted: false,
            payload: None,
        };
        if let Some(prob) =
            record_history_if_session_matches(&state, &app, started_session, &root, rec)
            && history_problem.is_none()
        {
            history_problem = Some(prob);
        }
    }

    // Drop 順を明示：`_batch_guard` を先に解放してから `_broadcast_guard` が `active: false` を通知する。
    drop(_batch_guard);
    drop(_broadcast_guard);

    json_response(&json!({
        "checkpoint": to_json(&outcome.checkpoint, "バッチ結果")?,
        "findings": to_json(&resolved_findings, "集約指摘")?,
        "stopped": outcome.stopped,
        "history_problem": history_problem,
    }))
}

/// 保存済みバッチチェックポイントを読み込み、現行本文へ位置再解決した集約指摘と一緒に返す。
#[tauri::command(async)]
pub(crate) fn ai_batch_load(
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
    let gitignore_warning = ai::cache_gitignore_warning(&root, ai::BATCH_STATE_FILE_NAME);
    match ai::read_batch_checkpoint(&root) {
        Ok(Some(cp)) => {
            let findings = thread::scope(|scope| {
                thread::Builder::new()
                    .name("ai-batch-resolve".into())
                    .stack_size(ANALYZE_STACK_SIZE)
                    .spawn_scoped(scope, || {
                        let ir = analyze(&project);
                        ai::resolve_batch_findings(&project, &ir, &cp)
                    })
                    .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
                    .join()
                    .map_err(|_| "バッチ指摘の解決が途中で止まりました".to_owned())
            })?;
            json_response(&json!({
                "checkpoint": to_json(&cp, "バッチ状態")?,
                "findings": to_json(&findings, "集約指摘")?,
                "problem": null,
                "gitignore_warning": gitignore_warning,
                "active": active,
                "active_run": active_run,
            }))
        }
        Ok(None) => json_response(&json!({
            "checkpoint": null,
            "findings": [],
            "problem": null,
            "gitignore_warning": gitignore_warning,
            "active": active,
            "active_run": active_run,
        })),
        Err(problem) => json_response(&json!({
            "checkpoint": null,
            "findings": [],
            "problem": problem,
            "gitignore_warning": gitignore_warning,
            "active": active,
            "active_run": active_run,
        })),
    }
}

/// 保存済みバッチチェックポイント（破損ファイル含む）を安全に消去する。実行中は拒否する。
#[tauri::command(async)]
pub(crate) fn ai_batch_clear(
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let (session_id, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let root = open_workspace(&mut guard)?.root().to_owned();
        (state.workspace_session.load(Ordering::Acquire), root)
    };
    refuse_during_batch(&state, &root)?;
    clear_batch_plans_for_root(&state, &root);
    ai::clear_batch_checkpoint(&root)?;
    let _ = app.emit(
        "ai-batch-changed",
        json!({
            "session_id": session_id,
            "active": false,
            "batch_id": null,
        }),
    );
    Ok(())
}
