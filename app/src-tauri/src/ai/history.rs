//! AI 実行履歴（`.cache/ai-history.json`）の参照・削除・消去・記録の Tauri コマンド（T6-08、D104）。

use std::path::Path;
use std::sync::atomic::Ordering;
use std::thread;

use scn_core::ai::{self, AiHistoryRecord, HistoryPayload};
use scn_core::analyze;
use serde_json::json;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State};

use crate::{
    ANALYZE_STACK_SIZE, AppState, json_response, locked, open_workspace, to_json,
    verify_workspace_session_required,
};

/// 開始時の作品セッション ID が現在も一致しているときだけ `.cache/ai-history.json` へ追記し、
/// 全ウィンドウへ `ai-history-changed` を通知する。失敗は非致命の文字列として返す（AI 実行自体は失敗させない）。
pub(crate) fn record_history_if_session_matches(
    state: &AppState,
    app: &AppHandle,
    started_session: u64,
    root: &Path,
    record: AiHistoryRecord,
) -> Option<String> {
    if state.workspace_session.load(Ordering::Acquire) != started_session {
        return None;
    }
    match ai::append_history_record(root, record) {
        Ok(_) => {
            let _ = app.emit(
                "ai-history-changed",
                json!({ "session_id": started_session }),
            );
            None
        }
        Err(e) => Some(e),
    }
}

/// 実行履歴の軽量メタ一覧（`payload` なし）とキャッシュ統計を返す。
#[tauri::command(async)]
pub(crate) fn ai_history_list(
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let root = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        open_workspace(&mut guard)?.root().to_owned()
    };
    let list = ai::read_history_list(&root);
    json_response(&to_json(&list, "実行履歴")?)
}

/// 指定 ID の実行履歴 1 件（構造化ペイロード含む）をオンデマンドで読み込み、指摘・影響指摘なら現行本文へ位置再解決する。
#[tauri::command(async)]
pub(crate) fn ai_history_get(
    id: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let ws = open_workspace(&mut guard)?;
        (ws.project().clone(), ws.root().to_owned())
    };
    let mut record = ai::read_history_entry(&root, &id)?;
    let mut live_translations: Option<Vec<ai::LiveTranslationCheck>> = None;
    let mut live_acting_notes: Option<Vec<ai::LiveActingNoteCheck>> = None;
    let resolved_findings = match record.as_mut().and_then(|r| r.payload.as_mut()) {
        Some(HistoryPayload::Findings { findings }) => {
            let findings = findings.clone();
            let resolved = thread::scope(|scope| {
                thread::Builder::new()
                    .name("ai-history-resolve".into())
                    .stack_size(ANALYZE_STACK_SIZE)
                    .spawn_scoped(scope, || {
                        let ir = analyze(&project);
                        ai::resolve_stored_findings(&project, &ir, &findings)
                    })
                    .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
                    .join()
                    .map_err(|_| "履歴の位置解決が途中で止まりました".to_owned())
            })?;
            Some(resolved)
        }
        Some(HistoryPayload::ImpactFindings { findings }) => {
            let mut cloned = findings.clone();
            let updated = thread::scope(|scope| {
                thread::Builder::new()
                    .name("ai-history-impact-resolve".into())
                    .stack_size(ANALYZE_STACK_SIZE)
                    .spawn_scoped(scope, || {
                        let ir = analyze(&project);
                        ai::re_resolve_impact_findings(&project, &ir, &mut cloned);
                        cloned
                    })
                    .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
                    .join()
                    .map_err(|_| "履歴の影響指摘解決が途中で止まりました".to_owned())
            })?;
            *findings = updated;
            None
        }
        Some(HistoryPayload::Translations { lang, items, .. }) => {
            let lang = lang.clone();
            let items = items.clone();
            let root_ref = root.clone();
            let verified = thread::scope(|scope| {
                thread::Builder::new()
                    .name("ai-history-tr-verify".into())
                    .stack_size(ANALYZE_STACK_SIZE)
                    .spawn_scoped(scope, || -> Result<_, String> {
                        let ir = analyze(&project);
                        let file = scn_core::i18n::read_translations(&root_ref, &lang)
                            .map_err(|e| e.to_string())?;
                        let prov = scn_core::provenance::read_provenance(&root_ref)
                            .map_err(|e| e.to_string())?;
                        Ok(ai::verify_translation_items_live(
                            &ir, &lang, &file, &prov, &items,
                        ))
                    })
                    .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
                    .join()
                    .map_err(|_| "翻訳履歴の照合が途中で止まりました".to_owned())?
            })?;
            live_translations = Some(verified);
            None
        }
        Some(HistoryPayload::ActingNotes { items, .. }) => {
            let items = items.clone();
            let root_ref = root.clone();
            let verified = thread::scope(|scope| {
                thread::Builder::new()
                    .name("ai-history-an-verify".into())
                    .stack_size(ANALYZE_STACK_SIZE)
                    .spawn_scoped(scope, || -> Result<_, String> {
                        let ir = analyze(&project);
                        let comments = scn_core::comments::read_comments(&root_ref);
                        let prov = scn_core::provenance::read_provenance(&root_ref)
                            .map_err(|e| e.to_string())?;
                        Ok(ai::verify_acting_note_items_live(
                            &ir, &comments, &prov, &items,
                        ))
                    })
                    .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
                    .join()
                    .map_err(|_| "演技メモ履歴の照合が途中で止まりました".to_owned())?
            })?;
            live_acting_notes = Some(verified);
            None
        }
        _ => None,
    };
    json_response(&json!({
        "record": to_json(&record, "履歴詳細")?,
        "resolved_findings": to_json(&resolved_findings, "解決済み指摘")?,
        "live_translations": to_json(&live_translations, "翻訳ライブ照合")?,
        "live_acting_notes": to_json(&live_acting_notes, "演技メモライブ照合")?,
    }))
}

/// 指定 ID の実行履歴を 1 件削除し、全ウィンドウへ通知する。
#[tauri::command(async)]
pub(crate) fn ai_history_delete(
    id: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let (session_id, root) = {
        let mut guard = locked(&state.workspace)?;
        verify_workspace_session_required(&state, expected_session_id)?;
        let root = open_workspace(&mut guard)?.root().to_owned();
        (state.workspace_session.load(Ordering::Acquire), root)
    };
    let removed = ai::delete_history_entry(&root, &id)?;
    if removed {
        let _ = app.emit("ai-history-changed", json!({ "session_id": session_id }));
    }
    json_response(&json!({ "removed": removed }))
}

/// 実行履歴ファイル（破損ファイル含む）を安全に消去し、全ウィンドウへ通知する。
#[tauri::command(async)]
pub(crate) fn ai_history_clear(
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
    ai::clear_history(&root)?;
    let _ = app.emit("ai-history-changed", json!({ "session_id": session_id }));
    Ok(())
}
