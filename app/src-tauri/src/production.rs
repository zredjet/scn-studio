//! 実制作支援（行コメント・多言語翻訳・収録ボイス解決）と AI 別ウィンドウ連携の Tauri コマンド（T5-15・T5-17、D101）。

use scn_lang::assist::completion_data;
use scn_lang::{comments, i18n, voice};
use scn_workspace::workspace::{CommentAdoptItem, TranslationAdoptItem};
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::state::{
    EditOutcome, EditRequest, EditScope, LongReadRequest, RevisionGuard,
    compute_project_fingerprint,
};
use crate::{
    AI_WINDOW, Analyzed, AppState, analyze_summary, brackets, json_response, title_of, to_json,
    with_ir,
};

// ---- 行コメント（notes/comments.yaml） ----

/// 作品の行コメント（`notes/comments.yaml`）を読む。
#[tauri::command]
pub(crate) fn read_comments(state: State<'_, AppState>) -> Result<comments::CommentsData, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    Ok(comments::read_comments(&root))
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
) -> Result<comments::CommentsData, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::Notes),
        |workspace, _| {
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
            Ok(EditOutcome::disk(
                data,
                vec![comments::COMMENTS_FILE.to_owned()],
            ))
        },
    )?;
    Ok(receipt.payload)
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
    let (ticket, (project, project_fp)) = state.core.begin_long_read(
        LongReadRequest::required(expected_session_id).with_scope(EditScope::Notes),
        |ws, _| {
            let p = ws.project().clone();
            let fp = compute_project_fingerprint(&p);
            Ok((p, fp))
        },
    )?;
    let core = &state.core;
    let (rep, undo_token) = with_ir(&project, |ir| {
        let receipt = core.commit_with_ticket(
            &ticket,
            EditScope::Notes,
            RevisionGuard::None,
            |ws, _| {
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
                    Some(change) => Some(core.register_production_undo(
                        ticket.session_id,
                        root,
                        change.clone(),
                        rep.prior_provenance.clone(),
                    )?),
                    None => None,
                };
                if rep.change.is_some() {
                    let file = rep.file.clone();
                    Ok(EditOutcome::disk((rep, undo_token), vec![file]))
                } else {
                    Ok(EditOutcome::unchanged((rep, undo_token)))
                }
            },
        )?;
        Ok(receipt.payload)
    })?;
    let mut val = to_json(&rep, "演技メモの採用結果")?;
    if let Value::Object(map) = &mut val {
        map.insert("undo_token".to_owned(), json!(undo_token));
    }
    json_response(&val)
}

// ---- 多言語翻訳（i18n/<lang>.yaml） ----

/// 作品フォルダの `i18n/*.yaml` に定義された言語コード一覧を返す。
#[tauri::command]
pub(crate) fn list_i18n_languages(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    i18n::list_languages(&root).map_err(|e| e.to_string())
}

/// 指定言語の翻訳ファイル（`i18n/<lang>.yaml`）を読む。
#[tauri::command]
pub(crate) fn read_translations(
    lang: String,
    state: State<'_, AppState>,
) -> Result<i18n::TranslationFile, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    i18n::read_translations(&root, &lang).map_err(|e| e.to_string())
}

/// 新しい言語の空ファイル（`i18n/<lang>.yaml`）を作成する。
#[tauri::command]
pub(crate) fn create_language(
    lang: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<i18n::TranslationFile, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::Notes),
        |workspace, _| {
            let data = workspace
                .create_language(&lang)
                .map_err(|e| e.to_string())?;
            let path = format!("{}/{}.yaml", i18n::I18N_DIR, data.lang);
            Ok(EditOutcome::disk(data, vec![path]))
        },
    )?;
    Ok(receipt.payload)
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
    let (ticket, (project, project_fp)) = state.core.begin_long_read(
        LongReadRequest::optional(expected_session_id).with_scope(EditScope::Notes),
        |ws, _| {
            let p = ws.project().clone();
            let fp = compute_project_fingerprint(&p);
            Ok((p, fp))
        },
    )?;
    let core = &state.core;
    let outcome = with_ir(&project, |ir| {
        let receipt = core.commit_with_ticket(
            &ticket,
            EditScope::Notes,
            RevisionGuard::None,
            |ws, _| {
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
                let path = format!("{}/{}.yaml", i18n::I18N_DIR, outcome.file.lang);
                Ok(EditOutcome::disk(outcome, vec![path]))
            },
        )?;
        Ok(receipt.payload)
    })?;
    json_response(&json!({
        "lang": outcome.file.lang,
        "entries": outcome.file.entries,
        "source_hashes": outcome.file.source_hashes,
        "invalid_hash_ids": outcome.file.invalid_hash_ids,
        "has_comments": outcome.file.has_comments,
        "problem": outcome.file.problem,
        "measured": outcome.measured,
        "dirty_chapter": outcome.dirty_chapter,
    }))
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
    let (ticket, (project, project_fp)) = state.core.begin_long_read(
        LongReadRequest::required(expected_session_id).with_scope(EditScope::Notes),
        |ws, _| {
            let p = ws.project().clone();
            let fp = compute_project_fingerprint(&p);
            Ok((p, fp))
        },
    )?;
    let core = &state.core;
    let (rep, undo_token) = with_ir(&project, |ir| {
        let receipt = core.commit_with_ticket(
            &ticket,
            EditScope::Notes,
            RevisionGuard::None,
            |ws, _| {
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
                    Some(change) => Some(core.register_production_undo(
                        ticket.session_id,
                        root,
                        change.clone(),
                        rep.prior_provenance.clone(),
                    )?),
                    None => None,
                };
                if rep.change.is_some() {
                    let file = rep.file.clone();
                    Ok(EditOutcome::disk((rep, undo_token), vec![file]))
                } else {
                    Ok(EditOutcome::unchanged((rep, undo_token)))
                }
            },
        )?;
        Ok(receipt.payload)
    })?;
    let mut val = to_json(&rep, "翻訳の採用結果")?;
    if let Value::Object(map) = &mut val {
        map.insert("undo_token".to_owned(), json!(undo_token));
    }
    json_response(&val)
}

/// 実制作ファイル（`i18n/<lang>.yaml`・`notes/comments.yaml`）の AI 採用を、サーバー発行の単回 Undo トークンで 1 手戻す（T6-11・T6-12、D105）。
#[tauri::command]
pub(crate) fn restore_production_file(
    undo_token: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state
        .core
        .run_production_undo(expected_session_id, &undo_token, |ws, stored| {
            ws.restore_production_file(&stored.change, &stored.prior_provenance)
                .map_err(|e| e.to_string())
        })
        .map(|_| ())
}

/// 指定言語の翻訳進捗（全体・シーン別の翻訳済み件数、孤立 ID）を返す。
#[tauri::command(async)]
pub(crate) fn translation_status(
    lang: String,
    state: State<'_, AppState>,
) -> Result<i18n::TranslationStatus, String> {
    let (project, root) = state.core.read_session(None, |ws, _| {
        Ok((ws.project().clone(), ws.root().to_owned()))
    })?;
    with_ir(&project, |ir| {
        i18n::translation_status(ir, &root, &lang).map_err(|e| e.to_string())
    })
}

// ---- 収録済みボイス解決 ----

/// 話者 ID と行 ID から、作品フォルダ内の収録済み音声ファイルの絶対パスを解決する。
#[tauri::command]
pub(crate) fn resolve_voice(
    speaker_id: String,
    line_id: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    Ok(voice::resolve_voice_file(&root, &speaker_id, &line_id))
}

// ---- AI ワークスペース別ウィンドウ（T5-17、D101） ----

/// 現在開いている作品のスナップショット（`OpenedProject` と同形＋ディスク基準 `disk`・`dirty`・`session_id`）を返す。
/// 別ウィンドウ（AI ワークスペース）がファイル監視や履歴を触らずに現在の作品情報を復元するために使う。
#[tauri::command]
pub(crate) async fn current_project_snapshot(
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let captured = state.core.read_session_opt(|slot| {
        let Some((workspace, meta)) = slot else {
            return Ok(None);
        };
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
        Ok(Some((
            meta.session_id,
            meta.disk_revision,
            root,
            title,
            project,
            files,
        )))
    })?;
    let Some(captured) = captured else {
        return json_response(&Value::Null);
    };
    let snapshot = tauri::async_runtime::spawn_blocking(move || {
        let (session_id, disk_revision, root, title, project, files) = captured;
        let Analyzed {
            summary, checks, ..
        } = analyze_summary(&project, true, None)?;
        Ok::<_, String>(json!({
            "session_id": session_id,
            "disk_revision": disk_revision,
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
    state.core.read_session_opt(|slot| {
        let Some((workspace, _)) = slot else {
            return Ok(context.get("projectRoot").is_none_or(Value::is_null));
        };
        match context.get("projectRoot").and_then(Value::as_str) {
            Some(ctx_root) => Ok(ctx_root == workspace.root().display().to_string()),
            None => Ok(true),
        }
    })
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
        state.core.set_ai_context(valid_context.clone())?;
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
    let context = state.core.read_ai_context()?;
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
    state.core.set_ai_context(Some(context.clone()))?;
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
