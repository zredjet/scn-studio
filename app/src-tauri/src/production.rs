//! 実制作支援（行コメント・多言語翻訳・収録ボイス解決）と AI 別ウィンドウ連携の Tauri コマンド（T5-15・T5-17、D101）。

use std::sync::atomic::Ordering;

use scn_core::assist::completion_data;
use scn_core::workspace::{CommentAdoptItem, TranslationAdoptItem};
use scn_core::{comments, i18n, voice};
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::state::{compute_project_fingerprint, register_production_undo};
use crate::{
    AI_WINDOW, Analyzed, AppState, analyze_summary, brackets, json_response, locked,
    open_workspace, refuse_notes_during_branch_auto, title_of, to_json, verify_workspace_session,
    verify_workspace_session_required, with_ir,
};

// ---- 行コメント（notes/comments.yaml） ----

/// 作品の行コメント（`notes/comments.yaml`）を読む。
#[tauri::command]
pub(crate) fn read_comments(state: State<'_, AppState>) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let data = comments::read_comments(workspace.root());
    json_response(&to_json(&data, "行コメント")?)
}

/// 行コメントを追加・更新・削除する（`text` が空白のみなら削除。楽観的競合検知・セッション確認対応。T6-12、D105）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn set_comment(
    line_id: String,
    text: String,
    kind: Option<String>,
    expected_session_id: Option<u64>,
    check_expected: Option<bool>,
    expected_current_text: Option<String>,
    expected_current_kind: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    verify_workspace_session(&state, expected_session_id)?;
    let workspace = open_workspace(&mut guard)?;
    refuse_notes_during_branch_auto(&state, workspace.root())?;
    let expected = if check_expected == Some(true) {
        Some(
            expected_current_text
                .as_deref()
                .map(|t| (t, expected_current_kind.as_deref())),
        )
    } else {
        None
    };
    let data = workspace
        .set_comment_checked(&line_id, &text, kind.as_deref(), expected)
        .map_err(|e| e.to_string())?;
    json_response(&to_json(&data, "行コメント")?)
}

/// AI 収録演技メモ案を `notes/comments.yaml` へ一括採用し、バックエンド発行の Undo トークンを返す（T6-12、D105）。
#[tauri::command(async)]
pub(crate) fn adopt_comments(
    items: Vec<CommentAdoptItem>,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, project_fp) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        refuse_notes_during_branch_auto(&state, ws.root())?;
        let p = ws.project().clone();
        let fp = compute_project_fingerprint(&p);
        (p, fp)
    };
    let report = with_ir(&project, |ir| {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let session_id = state.workspace_session.load(Ordering::Acquire);
        let ws = open_workspace(&mut guard)?;
        refuse_notes_during_branch_auto(&state, ws.root())?;
        if compute_project_fingerprint(ws.project()) != project_fp {
            return Err(
                "演技メモの採用中に本文が更新されたため中止しました（最新の状態になってからやり直してください）"
                    .to_owned(),
            );
        }
        let root = ws.root().to_owned();
        let rep = ws
            .adopt_comments(ir, &items, &task, &model)
            .map_err(|e| e.to_string())?;
        let undo_token = match &rep.change {
            Some(change) => Some(register_production_undo(
                &state,
                session_id,
                root,
                change.clone(),
                rep.prior_provenance.clone(),
            )?),
            None => None,
        };
        let mut val = to_json(&rep, "演技メモの採用結果")?;
        if let Value::Object(map) = &mut val {
            map.insert("undo_token".to_owned(), json!(undo_token));
        }
        Ok(val)
    })?;
    json_response(&report)
}

// ---- 多言語翻訳（i18n/<lang>.yaml） ----

/// 作品フォルダの `i18n/*.yaml` に定義された言語コード一覧を返す。
#[tauri::command]
pub(crate) fn list_i18n_languages(state: State<'_, AppState>) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let langs = i18n::list_languages(workspace.root()).map_err(|e| e.to_string())?;
    json_response(&json!(langs))
}

/// 指定言語の翻訳ファイル（`i18n/<lang>.yaml`）を読む。
#[tauri::command]
pub(crate) fn read_translations(
    lang: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let data = i18n::read_translations(workspace.root(), &lang).map_err(|e| e.to_string())?;
    json_response(&to_json(&data, "翻訳データ")?)
}

/// 新しい言語の空ファイル（`i18n/<lang>.yaml`）を作成する。
#[tauri::command]
pub(crate) fn create_language(
    lang: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    verify_workspace_session(&state, expected_session_id)?;
    let workspace = open_workspace(&mut guard)?;
    refuse_notes_during_branch_auto(&state, workspace.root())?;
    let data = workspace
        .create_language(&lang)
        .map_err(|e| e.to_string())?;
    json_response(&to_json(&data, "翻訳データ")?)
}

/// 指定言語の行訳を追加・更新・削除する（`text` が空白のみなら削除。クリーン章では `source_hash` を記録、
/// 楽観的競合検知・セッション確認対応。T6-11、D105）。
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn set_translation(
    lang: String,
    line_id: String,
    text: String,
    expected_session_id: Option<u64>,
    check_expected: Option<bool>,
    expected_current_text: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, project_fp) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        refuse_notes_during_branch_auto(&state, ws.root())?;
        let p = ws.project().clone();
        let fp = compute_project_fingerprint(&p);
        (p, fp)
    };
    let payload = with_ir(&project, |ir| {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        refuse_notes_during_branch_auto(&state, ws.root())?;
        if compute_project_fingerprint(ws.project()) != project_fp {
            return Err(
                "訳文の保存中に本文が更新されたため中止しました（最新の状態になってからやり直してください）"
                    .to_owned(),
            );
        }
        let expected = if check_expected == Some(true) {
            Some(expected_current_text.as_deref())
        } else {
            None
        };
        let outcome = ws
            .set_translation_checked(&lang, &line_id, &text, Some(ir), expected)
            .map_err(|e| e.to_string())?;
        Ok(json!({
            "lang": outcome.file.lang,
            "entries": outcome.file.entries,
            "source_hashes": outcome.file.source_hashes,
            "invalid_hash_ids": outcome.file.invalid_hash_ids,
            "has_comments": outcome.file.has_comments,
            "problem": outcome.file.problem,
            "measured": outcome.measured,
            "dirty_chapter": outcome.dirty_chapter,
        }))
    })?;
    json_response(&payload)
}

/// AI 翻訳案を人間訳保護・楽観的競合検知付きで `i18n/<lang>.yaml` へ一括採用し、Undo トークンを返す（T6-11、D105）。
#[tauri::command(async)]
pub(crate) fn adopt_translations(
    lang: String,
    items: Vec<TranslationAdoptItem>,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, project_fp) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        refuse_notes_during_branch_auto(&state, ws.root())?;
        let p = ws.project().clone();
        let fp = compute_project_fingerprint(&p);
        (p, fp)
    };
    let report = with_ir(&project, |ir| {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let session_id = state.workspace_session.load(Ordering::Acquire);
        let ws = open_workspace(&mut guard)?;
        refuse_notes_during_branch_auto(&state, ws.root())?;
        if compute_project_fingerprint(ws.project()) != project_fp {
            return Err(
                "翻訳の採用中に本文が更新されたため中止しました（最新の状態になってからやり直してください）"
                    .to_owned(),
            );
        }
        let root = ws.root().to_owned();
        let rep = ws
            .adopt_translations(ir, &lang, &items, &task, &model)
            .map_err(|e| e.to_string())?;
        let undo_token = match &rep.change {
            Some(change) => Some(register_production_undo(
                &state,
                session_id,
                root,
                change.clone(),
                rep.prior_provenance.clone(),
            )?),
            None => None,
        };
        let mut val = to_json(&rep, "翻訳の採用結果")?;
        if let Value::Object(map) = &mut val {
            map.insert("undo_token".to_owned(), json!(undo_token));
        }
        Ok(val)
    })?;
    json_response(&report)
}

/// 実制作ファイル（`i18n/<lang>.yaml`・`notes/comments.yaml`）の AI 採用を、サーバー発行の単回 Undo トークンで 1 手戻す（T6-11・T6-12、D105）。
#[tauri::command]
pub(crate) fn restore_production_file(
    undo_token: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut guard = locked(&state.workspace)?;
    verify_workspace_session_required(&state, expected_session_id)?;
    let current_session = state.workspace_session.load(Ordering::Acquire);
    let ws = open_workspace(&mut guard)?;
    refuse_notes_during_branch_auto(&state, ws.root())?;
    let stored = {
        let store = locked(&state.production_undo_tokens)?;
        let Some(entry) = store.get(&undo_token) else {
            return Err("元に戻す履歴が見つからないか、すでに取り消し済みです".to_owned());
        };
        if entry.session_id != current_session || entry.root != ws.root() {
            return Err("別の作品フォルダの取り消し履歴のため実行できません".to_owned());
        }
        entry.clone()
    };
    ws.restore_production_file(&stored.change, &stored.prior_provenance)
        .map_err(|e| e.to_string())?;
    if let Ok(mut store) = state.production_undo_tokens.lock() {
        store.remove(&undo_token);
    }
    Ok(())
}

/// 指定言語の翻訳進捗（全体・シーン別の翻訳済み件数、孤立 ID）を返す。
#[tauri::command(async)]
pub(crate) fn translation_status(
    lang: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let status = with_ir(&project, |ir| {
        let report = i18n::translation_status(ir, &root, &lang).map_err(|e| e.to_string())?;
        to_json(&report, "翻訳の進捗")
    })?;
    json_response(&status)
}

// ---- 収録済みボイス解決 ----

/// 話者 ID と行 ID から、作品フォルダ内の収録済み音声ファイルの絶対パスを解決する。
#[tauri::command]
pub(crate) fn resolve_voice(
    speaker_id: String,
    line_id: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let found = voice::resolve_voice_file(workspace.root(), &speaker_id, &line_id);
    json_response(&json!(found))
}

// ---- AI ワークスペース別ウィンドウ（T5-17、D101） ----

/// 現在開いている作品のスナップショット（`OpenedProject` と同形＋ディスク基準 `disk`・`dirty`・`session_id`）を返す。
/// 別ウィンドウ（AI ワークスペース）がファイル監視や履歴を触らずに現在の作品情報を復元するために使う。
#[tauri::command]
pub(crate) async fn current_project_snapshot(
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let captured = {
        let mut guard = locked(&state.workspace)?;
        let Some(workspace) = guard.as_mut() else {
            return json_response(&Value::Null);
        };
        let session_id = state.workspace_session.load(Ordering::Acquire);
        let root = workspace.root().display().to_string();
        let title = title_of(workspace);
        let project = workspace.project().clone();
        let files: Vec<Value> = project
            .files
            .iter()
            .map(|f| {
                json!({
                    "path": f.path,
                    "text": f.text,
                    "disk": workspace.disk_text(&f.path),
                    "dirty": workspace.is_dirty(&f.path),
                })
            })
            .collect();
        (session_id, root, title, project, files)
    };
    let snapshot = tauri::async_runtime::spawn_blocking(move || {
        let (session_id, root, title, project, files) = captured;
        let Analyzed {
            summary, checks, ..
        } = analyze_summary(&project, true, None)?;
        Ok::<_, String>(json!({
            "session_id": session_id,
            "root": root,
            "title": title,
            "files": files,
            "brackets": brackets(&project),
            "editor": project.settings.editor,
            "assist": completion_data(&project),
            "summary": summary,
            "checks": checks,
        }))
    })
    .await
    .map_err(|e| format!("作品スナップショットを作れません：{e}"))??;
    json_response(&snapshot)
}

/// 同期されてきた AI コンテキストが現在開いている作品のものか確認する。
fn context_matches_workspace(state: &AppState, context: &Value) -> Result<bool, String> {
    let guard = locked(&state.workspace)?;
    let Some(workspace) = guard.as_ref() else {
        return Ok(context.get("projectRoot").is_none_or(Value::is_null));
    };
    match context.get("projectRoot").and_then(Value::as_str) {
        Some(ctx_root) => Ok(ctx_root == workspace.root().display().to_string()),
        None => Ok(true),
    }
}

/// AI ワークスペースを別ウィンドウで開く（すでに開いていればコンテキストを同期して前に出す）。
/// ウィンドウ作成は Windows でのデッドロックを避けるため非同期コマンドで行う。
#[tauri::command]
pub(crate) async fn open_ai_window(
    context: Option<Value>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let valid_context = match context {
        Some(ctx) if context_matches_workspace(&state, &ctx)? => Some(ctx),
        _ => None,
    };
    if valid_context.is_some() {
        locked(&state.ai_context)?.clone_from(&valid_context);
    }
    if let Some(window) = app.get_webview_window(AI_WINDOW) {
        if let Some(context) = valid_context {
            app.emit_to(AI_WINDOW, "ai-context-sync", context)
                .map_err(|e| format!("AI ウィンドウにコンテキストを送れません：{e}"))?;
        }
        let _ = window.unminimize();
        return window
            .set_focus()
            .map_err(|e| format!("AI ウィンドウを前に出せません：{e}"));
    }
    tauri::WebviewWindowBuilder::new(&app, AI_WINDOW, tauri::WebviewUrl::default())
        .title("AI ワークスペース — scn-studio")
        .inner_size(1040.0, 760.0)
        .min_inner_size(720.0, 520.0)
        .build()
        .map_err(|e| format!("AI ウィンドウを開けません：{e}"))?;
    Ok(())
}

/// 最後に同期された AI ウィンドウのコンテキストを返す（未設定なら null）。
#[tauri::command]
pub(crate) fn read_ai_context(state: State<'_, AppState>) -> Result<Response, String> {
    let context = locked(&state.ai_context)?.clone();
    json_response(&context.unwrap_or(Value::Null))
}

/// メインウィンドウの現在地（作品・画面・シーン・設定エントリ・未保存状態など）を AI ウィンドウへ同期する。
#[tauri::command]
pub(crate) fn sync_ai_context(
    context: Value,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if !context_matches_workspace(&state, &context)? {
        return Ok(());
    }
    *locked(&state.ai_context)? = Some(context.clone());
    if app.get_webview_window(AI_WINDOW).is_some() {
        app.emit_to(AI_WINDOW, "ai-context-sync", context)
            .map_err(|e| format!("AI ウィンドウへ同期できません：{e}"))?;
    }
    Ok(())
}

/// AI ウィンドウ側で行った書き込み（設定・アイデア・プロット・本文採用など）をメインウィンドウへ通知する。
#[tauri::command]
pub(crate) fn notify_ai_window_mutation(event: Value, app: AppHandle) -> Result<(), String> {
    app.emit_to("main", "ai-window-mutated", event)
        .map_err(|e| format!("メインウィンドウへ変更を通知できません：{e}"))
}

/// AI ウィンドウ側からメインウィンドウの指定画面・シーン・エントリへ移動し、メインウィンドウを前面に出す。
#[tauri::command]
pub(crate) fn notify_ai_window_navigate(target: Value, app: AppHandle) -> Result<(), String> {
    app.emit_to("main", "ai-window-navigate", target)
        .map_err(|e| format!("メインウィンドウへ移動を通知できません：{e}"))?;
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.unminimize();
        let _ = main.set_focus();
    }
    Ok(())
}
