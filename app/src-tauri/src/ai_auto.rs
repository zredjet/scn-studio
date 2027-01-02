//! 自律実行（T3-9・T4-6）と AI ブランチ管理の Tauri コマンド。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use scn_ai as ai;
use scn_lang::Project;
use scn_lang::assist::completion_data;
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::ai::history::record_history_if_session_matches;
use crate::ai::{
    ai_settings_file, key_for, read_machine_settings_strict_at, register_ai_run,
    task_connection_with_role,
};
use crate::settings::ai_field_list;
use crate::state::{AutoLease, EditOutcome, EditRequest, EditScope};
use crate::{Analyzed, AppState, AutoTarget, analyze_summary, json_response, to_json};

/// 自律の実行を、アプリの作品フォルダにつなぐ（T3-9）。LLM を呼ぶ間はワークスペースをロックせず、書き込むときだけ
/// ロックする。書き込んだ本文と進み具合はフロントへ通知する。
struct AppAutoHost<'a> {
    app: &'a AppHandle,
    state: &'a AppState,
    lease: Arc<AutoLease>,
    root: PathBuf,
    settings_path: PathBuf,
    cancel: Arc<AtomicBool>,
    owner: String,
    run: u64,
    task: String,
    model: String,
    /// Git のブランチで書いている（書く章に保存していない変更があれば書かない）。
    branch: bool,
    /// 書き込んだファイル（作品フォルダからの相対パス。ブランチのコミットに入れる）。
    written: BTreeSet<String>,
    /// 開始時に確定したタスクごとの送信先（実行中に設定や接続先が変わったら止める。T4-1、D093）。
    expected_destinations: BTreeMap<String, String>,
    /// 実行開始時に人が確認したクラウド送信（`task_id\tdestination`。途中で確認が有効になったときに照合する）。
    confirmed_cloud: Vec<String>,
}

impl ai::AutoHost for AppAutoHost<'_> {
    fn project(&mut self) -> Result<Project, String> {
        self.state
            .core
            .read_under_auto_lease(&self.lease, |ws, _| Ok(ws.project().clone()))
    }

    fn sources(&mut self) -> ai::ContextSources {
        ai::read_sources(&self.root)
    }

    fn connection(
        &mut self,
        task: &ai::AiTask,
    ) -> Result<(ai::Connection, Option<String>), String> {
        let machine = read_machine_settings_strict_at(&self.settings_path)?;
        let project = self.project()?;
        let (conn, _) = task_connection_with_role(&project, &machine, task)?;
        if conn.cloud && !conn.allowed {
            return Err(ai::AiError::CloudNotAllowed(conn.name).to_string());
        }
        let sig = conn.execution_signature();
        let sig_pair = format!("{}\t{sig}", task.id);
        let confirmed = self.confirmed_cloud.contains(&sig_pair);
        if conn.cloud && conn.confirm_before_send && !confirmed {
            return Err(format!(
                "{} の実行の途中でクラウドの送信前確認が有効になりました（{} · {}）。設定を確認してからやり直します",
                task.name,
                conn.name,
                conn.model_label()
            ));
        }
        if self.expected_destinations.get(&task.id).map(String::as_str) != Some(sig.as_str()) {
            return Err(format!(
                "{} の接続先または設定（{} · {}）が実行の途中で変わりました。設定を確認してからやり直します",
                task.name,
                conn.name,
                conn.model_label()
            ));
        }
        let key = key_for(&conn)?;
        Ok((conn, key))
    }

    fn complete(
        &mut self,
        conn: &ai::Connection,
        key: Option<&str>,
        request: &ai::ChatRequest,
    ) -> Result<ai::Completion, ai::AiError> {
        ai::complete(
            conn,
            key,
            request,
            &ai::CallOptions::default(),
            &self.cancel,
            &mut |_| {},
        )
    }

    fn complete_observing_usage(
        &mut self,
        conn: &ai::Connection,
        key: Option<&str>,
        request: &ai::ChatRequest,
        observed_usage: &mut Option<ai::Usage>,
    ) -> Result<ai::Completion, ai::AiError> {
        ai::complete_observing_usage(
            conn,
            key,
            request,
            &ai::CallOptions::default(),
            &self.cancel,
            &mut |_| {},
            observed_usage,
        )
    }

    fn write(&mut self, file: &str, scene: &str, body: &[String]) -> Result<Vec<String>, String> {
        if self.cancelled() {
            return Err("取り消したので書き込みませんでした".to_owned());
        }
        let branch = self.branch;
        let task = self.task.clone();
        let model = self.model.clone();
        let cancel = Arc::clone(&self.cancel);
        let receipt =
            self.state
                .core
                .edit_under_auto_lease(&self.lease, |workspace, generator| {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("取り消したので書き込みませんでした".to_owned());
                    }
                    if branch && workspace.is_dirty(file) {
                        return Err(format!(
                            "{file} に保存していない変更があるので、ブランチに書き込みませんでした"
                        ));
                    }
                    let seen = workspace.disk_text(file).map(str::to_owned);
                    // 書く前の本文（フロントは、これと同じ本文なら置き換える）。
                    let before = workspace.text(file).map(str::to_owned);
                    let written = workspace
                        .write_draft(file, scene, body, &task, &model, seen.as_deref(), generator)
                        .map_err(|e| e.to_string())?;
                    if let Some(reason) = written.refused {
                        return Err(reason);
                    }
                    if written.conflict.is_some() {
                        return Err(format!(
                            "{file} が外部で変更されていたので、書き込みませんでした"
                        ));
                    }
                    let updated_project =
                        written.saved.as_ref().map(|_| workspace.project().clone());
                    if written.saved.is_some() {
                        Ok(EditOutcome::both(
                            (written, before, updated_project),
                            vec![file.to_owned(), "ai/provenance.jsonl".to_owned()],
                        ))
                    } else {
                        Ok(EditOutcome::unchanged((written, before, None)))
                    }
                })?;
        let (written, before, updated_project) = receipt.payload;
        if let (Some(saved), Some(project)) = (&written.saved, &updated_project) {
            self.written.insert(file.to_owned());
            self.written.insert("ai/provenance.jsonl".to_owned());
            let Analyzed {
                summary, checks, ..
            } = analyze_summary(project, true, None)?;
            let _ = self.app.emit_to(
                &self.owner,
                "ai-draft-written",
                json!({
                    "run": self.run,
                    "file": file,
                    "before": before,
                    "text": saved.text,
                    "provenance_problem": saved.provenance_problem,
                    "summary": summary,
                    "checks": checks,
                }),
            );
            if self.owner != "main" && !self.branch {
                let _ = self.app.emit_to(
                    "main",
                    "ai-window-mutated",
                    json!({ "kind": "story", "file": file }),
                );
            }
        }
        Ok(written.ids)
    }

    fn write_concept(
        &mut self,
        draft: &ai::ConceptDraft,
        task: &str,
        model: &str,
    ) -> Result<scn_workspace::workspace::FieldsWritten, String> {
        if self.cancelled() {
            return Err("取り消したので書き込みませんでした".to_owned());
        }
        let cancel = Arc::clone(&self.cancel);
        let receipt = self
            .state
            .core
            .edit_under_auto_lease(&self.lease, |workspace, _| {
                if cancel.load(Ordering::Relaxed) {
                    return Err("取り消したので書き込みませんでした".to_owned());
                }
                let written = workspace
                    .write_concept_draft(draft, task, model)
                    .map_err(|e| e.to_string())?;
                let paths = written.written_paths();
                if paths.is_empty() {
                    Ok(EditOutcome::unchanged(written))
                } else {
                    Ok(EditOutcome::disk(written, paths))
                }
            })?;
        self.written.extend(receipt.payload.written_paths());
        Ok(receipt.payload)
    }

    fn write_entries(
        &mut self,
        draft: &ai::EntriesDraft,
        task: &str,
        model: &str,
    ) -> Result<scn_workspace::workspace::EntriesWritten, String> {
        if self.cancelled() {
            return Err("取り消したので書き込みませんでした".to_owned());
        }
        let cancel = Arc::clone(&self.cancel);
        let receipt = self
            .state
            .core
            .edit_under_auto_lease(&self.lease, |workspace, _| {
                if cancel.load(Ordering::Relaxed) {
                    return Err("取り消したので書き込みませんでした".to_owned());
                }
                let written = workspace
                    .write_entries_draft(draft, task, model, None)
                    .map_err(|e| e.to_string())?;
                let paths = written.written_paths();
                if paths.is_empty() {
                    Ok(EditOutcome::unchanged(written))
                } else {
                    Ok(EditOutcome::disk(written, paths))
                }
            })?;
        self.written.extend(receipt.payload.written_paths());
        Ok(receipt.payload)
    }

    fn preview_concept(
        &mut self,
        draft: &ai::ConceptDraft,
    ) -> Result<scn_workspace::workspace::FieldsWritten, String> {
        self.state
            .core
            .read_under_auto_lease(&self.lease, |workspace, _| {
                workspace
                    .preview_concept_draft(draft)
                    .map_err(|e| e.to_string())
            })
    }

    fn preview_entries(
        &mut self,
        draft: &ai::EntriesDraft,
    ) -> Result<
        (
            scn_workspace::workspace::EntriesWritten,
            Vec<ai::EntryDraft>,
        ),
        String,
    > {
        self.state
            .core
            .read_under_auto_lease(&self.lease, |workspace, _| {
                workspace
                    .preview_entries_draft(draft, None)
                    .map_err(|e| e.to_string())
            })
    }

    fn event(&mut self, event: ai::AutoEvent) {
        let _ = self.app.emit_to(
            &self.owner,
            "ai-auto-progress",
            json!({ "run": self.run, "event": event }),
        );
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// 自律で章のスタブを下書きにする（T3-9）。`branch` なら、Git のブランチ（`ai/<タスク>-<日時>`）を作って書き、
/// コミットして基のブランチへ戻る（人が差分を見て取り込む）。保存していない変更、コミットしていない変更があれば
/// 始めない。クラウドの接続先を使うときは、`confirmed_cloud`（人が送信内容を確認した送信先）に、その送信先が要る。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ai_auto(
    task: String,
    file: String,
    run: u64,
    branch: bool,
    confirmed_cloud: Vec<String>,
    stages: Option<ai::AutoStages>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let (cancel, _registered) = register_ai_run(&state, &owner, run)?;
    if state.core.active_auto()?.is_some() {
        return Err("ほかの自律の実行が進行中です。終わってから実行します".to_owned());
    }
    let (started_session, project, root, unsaved) =
        state
            .core
            .read_session_required(expected_session_id, |workspace, meta| {
                let unsaved: Vec<String> = workspace
                    .project()
                    .files
                    .iter()
                    .filter(|f| workspace.is_dirty(&f.path))
                    .map(|f| f.path.clone())
                    .collect();
                Ok((
                    meta.session_id,
                    workspace.project().clone(),
                    workspace.root().to_owned(),
                    unsaved,
                ))
            })?;
    if !unsaved.is_empty() {
        return Err(format!(
            "保存していない変更があります（{}）。保存してから自律で実行します",
            unsaved.join("、")
        ));
    }
    let settings_path = ai_settings_file(&app)?;
    let machine = read_machine_settings_strict_at(&settings_path)?;
    if project.broken_ai_tasks.iter().any(|id| id == &task) {
        return Err(format!(
            "ai/{task}.yaml の定義に誤りがあるため実行できません（検証の画面で確認します）"
        ));
    }
    let all = ai::effective_tasks_for(&project);
    let definition = all
        .iter()
        .find(|t| t.id == task)
        .cloned()
        .ok_or_else(|| format!("ai/{task}.yaml がありません"))?;
    if definition.level != ai::TaskLevel::Auto {
        return Err(format!("{} は自律のタスクではありません", definition.name));
    }
    // 企画と設定の段階（T4-6）。
    let stages = stages.unwrap_or_default();
    let stage_tasks: Vec<&str> = [
        (stages.concept, ai::CONCEPT_STAGE_TASK),
        (
            stages.entries || stages.entries_after,
            ai::ENTRIES_STAGE_TASK,
        ),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, id)| id)
    .collect();
    for id in definition
        .checks
        .iter()
        .map(String::as_str)
        .chain(stage_tasks.iter().copied())
    {
        if project.broken_ai_tasks.iter().any(|b| b == id) {
            return Err(format!(
                "ai/{id}.yaml の定義に誤りがあるため実行できません（検証の画面で確認します）"
            ));
        }
    }
    // クラウドへ送るタスク（自律と、点検のタスクと、段階のタスク）の接続先解決と確認照合（キーチェーン参照を含むため別スレッド）。
    let involved: Vec<ai::AiTask> = std::iter::once(definition.clone())
        .chain(
            all.iter()
                .filter(|t| {
                    definition.checks.contains(&t.id) || stage_tasks.contains(&t.id.as_str())
                })
                .cloned(),
        )
        .collect();
    let preflight_project = project.clone();
    let preflight_machine = machine.clone();
    let preflight_confirmed = confirmed_cloud.clone();
    let (model, main_conn_name, main_role, main_via, main_effort, expected_destinations) =
        tauri::async_runtime::spawn_blocking(move || {
            let mut expected = BTreeMap::new();
            let mut main_model = String::new();
            let mut main_conn_name = String::new();
            let mut main_role = None;
            let mut main_via = None;
            let mut main_effort = None;
            for (idx, t) in involved.iter().enumerate() {
                let (c, role) =
                    task_connection_with_role(&preflight_project, &preflight_machine, t)?;
                if c.cloud && !c.allowed {
                    return Err(ai::AiError::CloudNotAllowed(c.name).to_string());
                }
                let sig = c.execution_signature();
                let sig_pair = format!("{}\t{sig}", t.id);
                let ok_confirmed = preflight_confirmed.contains(&sig_pair);
                if c.cloud && c.confirm_before_send && !ok_confirmed {
                    return Err(format!(
                        "{} はクラウド（{}）へ送ります。送信内容を確認してから実行します",
                        t.name, c.name
                    ));
                }
                if idx == 0 {
                    main_model = c.model_label().to_owned();
                    main_conn_name = c.name.clone();
                    main_role = role;
                    main_via = Some(c.via);
                    main_effort = c.effort;
                }
                expected.insert(t.id.clone(), sig);
            }
            Ok::<_, String>((
                main_model,
                main_conn_name,
                main_role,
                main_via,
                main_effort,
                expected,
            ))
        })
        .await
        .map_err(|e| format!("自律の接続先を確認できません：{e}"))??;
    let mut branch_info: Option<(String, String)> = None;
    if branch {
        if !scn_workspace::gitops::is_repo(&root) {
            return Err(
                "作品フォルダが Git の作業ツリーではありません。ブランチを使わずに実行します（「ブランチで実行」を外す）"
                    .to_owned(),
            );
        }
        let dirty = scn_workspace::gitops::uncommitted(&root)?;
        if !dirty.is_empty() {
            return Err(format!(
                "コミットしていない変更があります（{}件）。コミットしてから、ブランチで実行します",
                dirty.len()
            ));
        }
        let base = scn_workspace::gitops::current_branch(&root)?;
        if base == "HEAD" {
            return Err(
                "Git がブランチの上にありません（detached HEAD）。ブランチに切り替えてから実行します"
                    .to_owned(),
            );
        }
        let template = definition
            .branch
            .clone()
            .unwrap_or_else(|| "ai/{task}-{date}".to_owned());
        let name = scn_workspace::gitops::branch_name(
            &root,
            &template,
            &definition.id,
            &scn_workspace::gitops::date_stamp(),
        );
        branch_info = Some((base, name));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("取り消しました".to_owned());
    }
    // 走っている間は、書く章（ブランチなら、どの章も）を人の保存から守る。単一 `ExecutionGate` で一括点検とも相互排他（D104）。
    // セッション検証・進行中保存との直列化付きでリースを取得する。
    let auto_lease = Arc::new(state.core.acquire_auto_lease(
        Some(started_session),
        AutoTarget {
            root: root.clone(),
            file: file.clone(),
            branch: branch_info.is_some(),
            settings: !stage_tasks.is_empty(),
        },
    )?);
    if cancel.load(Ordering::Relaxed) {
        return Err("取り消しました".to_owned());
    }
    if let Some((_, name)) = &branch_info {
        scn_workspace::gitops::start_branch(&root, name)?;
    }
    let host_app = app.clone();
    let task_id = definition.id.clone();
    let root_for_host = root.clone();
    let lease_for_host = Arc::clone(&auto_lease);
    let in_branch = branch_info.is_some();
    let started_auto = std::time::Instant::now();
    let task_name_for_history = definition.name.clone();
    let model_for_history = model.clone();
    let file_for_history = file.clone();
    let (outcome, written) = tauri::async_runtime::spawn_blocking(move || {
        let state = host_app.state::<AppState>();
        let mut host = AppAutoHost {
            app: &host_app,
            state: &state,
            lease: lease_for_host,
            root: root_for_host,
            settings_path,
            cancel,
            owner,
            run,
            task: task_id,
            model,
            branch: in_branch,
            written: BTreeSet::new(),
            expected_destinations,
            confirmed_cloud,
        };
        let outcome = ai::run_auto(&mut host, &definition, &file, &all, &stages);
        (outcome, host.written)
    })
    .await
    .map_err(|e| format!("自律で実行できません：{e}"))?;
    let mut branch_json = Value::Null;
    if let Some((base, name)) = branch_info {
        branch_json = finish_branch(&root, &base, &name, &outcome, &written);
    }
    // 企画と設定の段階で書いたら、設定を読み直して、補完の材料・表示に必要なデータ・診断・AI の項目を返す（T4-6）。
    // 読み直せなくても、実行の結果は返す（設定は null。外部の変更の通知か、次の操作で読み直す）。
    let mut settings_json = Value::Null;
    if outcome.stages.iter().any(|s| s.status == "written") {
        let refreshed = (|| -> Result<Value, String> {
            let receipt = state.core.edit_session(
                EditRequest::optional(Some(started_session), EditScope::System),
                |workspace, _| {
                    if workspace.root() != root {
                        return Err("別の作品フォルダが開かれています".to_owned());
                    }
                    let _ = workspace.reload_settings();
                    Ok(EditOutcome::disk(
                        (workspace.project().clone(), ai_field_list(workspace)),
                        vec![],
                    ))
                },
            )?;
            let (proj, fields) = receipt.payload;
            let Analyzed {
                summary, checks, ..
            } = analyze_summary(&proj, true, None)?;
            Ok(json!({
                "assist": completion_data(&proj),
                "summary": summary,
                "checks": checks,
                "ai_fields": fields,
            }))
        })();
        settings_json = refreshed.unwrap_or(Value::Null);
    }
    drop(auto_lease);
    let elapsed_ms = started_auto.elapsed().as_millis() as u64;
    let written_scenes = outcome
        .scenes
        .iter()
        .filter(|s| s.status == "written")
        .count();
    let auto_record = ai::AiHistoryRecord {
        id: ai::new_history_id(),
        at: ai::now_utc_iso(),
        group_id: None,
        task_id: outcome.task.clone(),
        task_name: task_name_for_history,
        task_level: ai::TaskLevel::Auto,
        task_output: ai::TaskOutput::Draft,
        target: ai::HistoryTarget::Project,
        target_label: Some(format!("章：{file_for_history}")),
        connection: main_conn_name,
        model: model_for_history,
        role: main_role,
        via: main_via,
        effort: main_effort,
        kind: ai::HistoryRecordKind::Auto,
        status: format!("自律 {written_scenes}/{}シーン", outcome.scenes.len()),
        usage: outcome.usage,
        elapsed_ms,
        repaired: false,
        error: outcome.stopped.clone(),
        payload_omitted: false,
        payload: None,
    };
    let history_problem =
        record_history_if_session_matches(&state, &app, started_session, &root, auto_record);
    json_response(&json!({
        "outcome": to_json(&outcome, "自律の結果")?,
        "branch": branch_json,
        "settings": settings_json,
        "history_problem": history_problem,
    }))
}

/// 自律の実行の後のブランチ：書き込んだファイル（と出自の記録）だけをコミットして、基のブランチに戻る。何も
/// 書かなければブランチを消す。コミットできなければ、書いた内容を失わないように、ブランチにとどまる。
fn finish_branch(
    root: &Path,
    base: &str,
    name: &str,
    outcome: &ai::AutoOutcome,
    written: &BTreeSet<String>,
) -> Value {
    let paths: Vec<String> = written.iter().cloned().collect();
    let committed = scn_workspace::gitops::commit_paths(
        root,
        &paths,
        &format!("ai: {} の下書き（{}）", outcome.task, outcome.file),
    );
    let (kept, problem) = match &committed {
        Err(e) => (
            true,
            Some(format!(
                "コミットできなかったので、ブランチ {name} にとどまりました（{e}）"
            )),
        ),
        Ok(done) => match scn_workspace::gitops::switch(root, base) {
            Err(e) => (true, Some(format!("{base} に戻れませんでした（{e}）"))),
            Ok(()) if !done => (
                false,
                scn_workspace::gitops::delete_branch(root, name)
                    .err()
                    .map(|e| format!("空のブランチ {name} を消せませんでした（{e}）")),
            ),
            Ok(()) => (true, None),
        },
    };
    json!({
        "name": name,
        "base": base,
        "committed": committed.as_ref().ok(),
        "kept": kept,
        "problem": problem,
    })
}

/// AI のブランチ（`ai/` で始まるもの）と、今のブランチ。Git でなければ `repo: false`。
#[tauri::command]
pub(crate) fn ai_branches(state: State<'_, AppState>) -> Result<Response, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    if !scn_workspace::gitops::is_repo(&root) {
        return json_response(&json!({ "repo": false, "current": null, "branches": [] }));
    }
    json_response(&json!({
        "repo": true,
        "current": scn_workspace::gitops::current_branch(&root).ok(),
        "branches": scn_workspace::gitops::ai_branches(&root)?,
    }))
}

/// AI のブランチと今のブランチの差分（あらましと本文）。
#[tauri::command]
pub(crate) fn ai_branch_diff(name: String, state: State<'_, AppState>) -> Result<Response, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    let base = scn_workspace::gitops::current_branch(&root)?;
    let (stat, patch) = scn_workspace::gitops::diff(&root, &base, &name)?;
    json_response(&json!({ "base": base, "stat": stat, "patch": patch }))
}

/// AI のブランチを今のブランチに取り込む。保存していない変更があれば取り込まない（ファイルが変わるため）。
#[tauri::command]
pub(crate) fn ai_branch_merge(
    name: String,
    expected_session: Option<u64>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let root = state.core.read_session(expected_session, |workspace, _| {
        state.core.refuse_during_auto(workspace.root(), None)?;
        if workspace
            .project()
            .files
            .iter()
            .any(|f| workspace.is_dirty(&f.path))
        {
            return Err("保存していない変更があります。保存してから取り込みます".to_owned());
        }
        Ok(workspace.root().to_owned())
    })?;
    scn_workspace::gitops::merge(&root, &name)
}

/// AI のブランチを取り込まずに捨てる。
#[tauri::command]
pub(crate) fn ai_branch_delete(
    name: String,
    expected_session: Option<u64>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let root = state.core.read_session(expected_session, |workspace, _| {
        state.core.refuse_during_auto(workspace.root(), None)?;
        Ok(workspace.root().to_owned())
    })?;
    scn_workspace::gitops::delete_branch(&root, &name)
}
