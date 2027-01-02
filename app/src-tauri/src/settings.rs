//! 設定DB・アイデア・あらすじ・企画書・型・変数・作品設定・素材カタログの Tauri コマンド。

use std::path::{Path, PathBuf};
use std::thread;

use scn_ai as ai;
use scn_lang::assets;
use scn_lang::assist::completion_data;
use scn_lang::bible;
use scn_lang::concept::concept_data;
use scn_lang::ideas::{self, Promotion};
use scn_lang::typedef::TypeEdit;
use scn_workspace::workspace::{
    AdoptEdit, AssetKey, CatalogEdit, EntryEdit, FieldAdoptItem, FileChange, PriorFieldProvenance,
    Promoted, Workspace,
};

fn adopt_edit_wrote(edit: &AdoptEdit) -> bool {
    matches!(edit, AdoptEdit::Saved { changes, .. } if !changes.is_empty())
}

fn entry_edit_wrote(edit: &EntryEdit) -> bool {
    matches!(edit, EntryEdit::Saved { .. })
}

fn catalog_edit_wrote(edit: &CatalogEdit) -> bool {
    matches!(edit, CatalogEdit::Saved { .. })
}
use serde_json::{Value, json};
use tauri::State;
use tauri::ipc::Response;

use crate::state::{EditOutcome, EditRequest, EditScope};
use crate::{
    Analyzed, AppState, analyze_summary, brackets, json_response, title_of, to_json, with_index,
    with_ir,
};

// ---- 設定DBと変数（T1-10、D049） ----

/// 設定DBの内容（設定DBの画面）。型、読めたエントリ、エントリのファイル（読めなかったものを含む。
/// ソース表示で直せるように）、キャラクターの型、立ち絵の差分の名前。フロントの型は `BibleData`。
fn bible_data(workspace: &Workspace) -> Value {
    let project = workspace.project();
    let bible = &project.bible;
    let files: Vec<Value> = workspace
        .entry_files()
        .into_iter()
        .map(|(path, text)| {
            let entry = bible.entries.iter().find(|e| e.path == path);
            json!({ "path": path, "text": text, "entry": entry })
        })
        .collect();
    json!({
        "character_type": bible.character_type(),
        "types": bible.types,
        "files": files,
        "expressions": project.catalog.characters,
        "placeholders": assets::placeholder_expressions(project, workspace.root()),
    })
}

/// 企画書と設定DBのエントリの、今の出自が `ai`・`ai-edited` の項目（画面のマーク。T4-3）。記録を読めなければ空。
pub(crate) fn ai_field_list(workspace: &Workspace) -> Vec<Value> {
    let Ok(provenance) = scn_lang::provenance::read_provenance(workspace.root()) else {
        return Vec::new();
    };
    let (rows, _) = scn_lang::provenance::provenance_field_rows(
        workspace.root(),
        workspace.project(),
        &provenance,
    );
    rows.iter()
        .map(|r| json!({ "file": r.file, "key": r.key, "origin": r.origin }))
        .collect()
}

/// 設定DBか変数を書いた後に返すもの：書いた結果、設定DBの内容、補完の材料、表示に必要なデータ、検証の段階1の診断、
/// AI の項目と、その出自を書けなかった理由（T4-3）。
pub(crate) struct SettingsWritePayload {
    edit: Value,
    bible: Value,
    project: scn_lang::Project,
    ai_fields: Vec<Value>,
    provenance_problem: Option<String>,
}

pub(crate) fn capture_settings_write(
    workspace: &mut Workspace,
    edit: Value,
) -> SettingsWritePayload {
    let provenance_problem = workspace.take_field_provenance_problem();
    SettingsWritePayload {
        edit,
        bible: bible_data(workspace),
        project: workspace.project().clone(),
        ai_fields: ai_field_list(workspace),
        provenance_problem,
    }
}

pub(crate) fn finish_settings_write(payload: SettingsWritePayload) -> Result<Response, String> {
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&payload.project, true, None)?;
    json_response(&json!({
        "edit": payload.edit,
        "bible": payload.bible,
        "assist": completion_data(&payload.project),
        "summary": summary,
        "checks": checks,
        "ai_fields": payload.ai_fields,
        "provenance_problem": payload.provenance_problem,
    }))
}

/// 企画書の下書き（T4-4）を書く：空いている項目にだけ書き、値のある項目は提案にして返す（書くのはコア）。
/// `propose_only` が真のとき（JSON 自動修復の救済結果など。T6-04）は書き込まず、全項目を案として返す。
#[tauri::command]
pub(crate) fn write_concept_draft(
    draft: ai::ConceptDraft,
    task: String,
    model: String,
    propose_only: Option<bool>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    if propose_only == Some(true) {
        let preview = state
            .core
            .read_session(expected_session_id, |workspace, _| {
                workspace
                    .preview_concept_draft(&draft)
                    .map_err(|e| e.to_string())
            })?;
        return json_response(&json!({ "written": to_json(&preview, "案の結果")? }));
    }
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::Settings { path: None }),
        |workspace, _| {
            let written = workspace
                .write_concept_draft(&draft, &task, &model)
                .map_err(|e| e.to_string())?;
            let paths = written.written_paths();
            let payload = capture_settings_write(workspace, to_json(&written, "書いた結果")?);
            if paths.is_empty() {
                Ok(EditOutcome::unchanged(payload))
            } else {
                Ok(EditOutcome::disk(payload, paths))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 設定の下書き（T4-5）を書く：足りないエントリを作り、今あるエントリの空いている項目に書き、値のある項目は
/// 案にして返す（書くのはコア）。`only` があれば、そのエントリにだけ書く。
/// `propose_only` が真のとき（JSON 自動修復の救済結果など。T6-04）は書き込まず、既存エントリの案と新規作成候補を返す。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_entries_draft(
    draft: ai::EntriesDraft,
    task: String,
    model: String,
    only: Option<String>,
    propose_only: Option<bool>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    if propose_only == Some(true) {
        let (preview, pending_entries) =
            state
                .core
                .read_session(expected_session_id, |workspace, _| {
                    workspace
                        .preview_entries_draft(&draft, only.as_deref())
                        .map_err(|e| e.to_string())
                })?;
        return json_response(&json!({
            "written": to_json(&preview, "案の結果")?,
            "pending_entries": to_json(&pending_entries, "新規作成候補")?,
        }));
    }
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::Settings { path: None }),
        |workspace, _| {
            let written = workspace
                .write_entries_draft(&draft, &task, &model, only.as_deref())
                .map_err(|e| e.to_string())?;
            let paths = written.written_paths();
            let payload = capture_settings_write(workspace, to_json(&written, "書いた結果")?);
            if paths.is_empty() {
                Ok(EditOutcome::unchanged(payload))
            } else {
                Ok(EditOutcome::disk(payload, paths))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// AI の下書きの項目の案を採用する（人の操作。T4-4。Wave 1 で Undo 用変更・出自も返却。T6-06、D103）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn adopt_field_proposal(
    file: String,
    key: String,
    value: Value,
    seen: String,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Settings {
                path: Some(file.clone()),
            },
        ),
        |workspace, _| {
            let edit = workspace
                .adopt_field_proposal_with_undo(&file, &key, &value, &seen, &task, &model)
                .map_err(|e| e.to_string())?;
            let wrote = adopt_edit_wrote(&edit);
            let payload = capture_settings_write(workspace, to_json(&edit, "書いた結果")?);
            if wrote {
                Ok(EditOutcome::disk(payload, vec![file.clone()]))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// AI の項目案を1件または複数件まとめて採用する（置き換え・追記・リスト追加。T4-39・T4-40、D095・D096）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn adopt_field_proposals(
    file: String,
    items: Vec<FieldAdoptItem>,
    seen: String,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Settings {
                path: Some(file.clone()),
            },
        ),
        |workspace, _| {
            let edit = workspace
                .adopt_field_proposals(&file, &items, &seen, &task, &model)
                .map_err(|e| e.to_string())?;
            let wrote = adopt_edit_wrote(&edit);
            let payload = capture_settings_write(workspace, to_json(&edit, "書いた結果")?);
            if wrote {
                Ok(EditOutcome::disk(payload, vec![file.clone()]))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 企画書の `endings` 配列末尾へ 1 件だけ安全追記する（W702 用。T6-06、D103）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_concept_ending(
    ending_id: String,
    name: String,
    intent: String,
    seen: String,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::required(
            expected_session_id,
            EditScope::Settings {
                path: Some("concept.md".to_owned()),
            },
        ),
        |workspace, _| {
            let edit = workspace
                .append_concept_ending(&ending_id, &name, &intent, &seen, &task, &model)
                .map_err(|e| e.to_string())?;
            let wrote = adopt_edit_wrote(&edit);
            let payload = capture_settings_write(workspace, to_json(&edit, "追記した結果")?);
            if wrote {
                Ok(EditOutcome::disk(payload, vec!["concept.md".to_owned()]))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// AI が提案した新規設定DBエントリを 1 件だけ安全作成する（既存衝突は必ず拒否。T6-05・T6-06、D103）。
#[tauri::command]
pub(crate) fn create_ai_entry_only(
    draft: ai::EntryDraft,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::required(expected_session_id, EditScope::Settings { path: None }),
        |workspace, _| {
            let created = workspace
                .create_ai_entry_only(&draft, &task, &model)
                .map_err(|e| e.to_string())?;
            let created_path = created.path.clone();
            let payload = capture_settings_write(workspace, to_json(&created, "作成した結果")?);
            Ok(EditOutcome::disk(payload, vec![created_path]))
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// [`create_ai_entry_only`] で作成した設定DBエントリを 1 手で取り消す（T6-05・T6-06、D103）。
#[tauri::command]
pub(crate) fn undo_created_entry(
    path: String,
    expected_text: String,
    prior_provenance: Vec<PriorFieldProvenance>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::required(
            expected_session_id,
            EditScope::Settings {
                path: Some(path.clone()),
            },
        ),
        |workspace, _| {
            workspace
                .undo_created_entry(&path, &expected_text, &prior_provenance)
                .map_err(|e| e.to_string())?;
            let payload =
                capture_settings_write(workspace, json!({ "kind": "undone", "path": path }));
            Ok(EditOutcome::disk(payload, vec![path.clone()]))
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 設定DBエントリ・企画書への一括採用を `FileChange` ベースで原子的に取り消し、出自も巻き戻す（T4-40、D096）。
#[tauri::command]
pub(crate) fn restore_bible_files(
    changes: Vec<FileChange>,
    prior_provenance: Vec<PriorFieldProvenance>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let paths: Vec<String> = changes.iter().map(|c| c.path.clone()).collect();
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::SettingsFiles(paths.clone())),
        |workspace, _| {
            workspace
                .restore_entry_files(&changes, &prior_provenance)
                .map_err(|e| e.to_string())?;
            let payload =
                capture_settings_write(workspace, json!({ "kind": "restored", "paths": paths }));
            if paths.is_empty() {
                Ok(EditOutcome::unchanged(payload))
            } else {
                Ok(EditOutcome::disk(payload, paths.clone()))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 設定DBエントリ・企画書の過去のバージョン（Git コミットまたは退避スナップショット）と現在内容の項目差分を返す（T5-11、D099）。
#[tauri::command(async)]
pub(crate) fn history_entry_diff(
    file: String,
    source: scn_workspace::history::HistorySourceRef,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (root, project, current_text) = state.core.read_session(None, |workspace, _| {
        let root = workspace.root().to_owned();
        let current = workspace
            .read_entry_or_concept_text(&file)
            .map_err(|e| e.to_string())?;
        Ok((root, workspace.project().clone(), current))
    })?;
    let old_text = scn_workspace::history::read_history_source(&root, &file, &source)?;
    let fields =
        scn_workspace::history::diff_entry_fields(&project, &file, &old_text, &current_text)?;
    json_response(&json!({
        "old_text": old_text,
        "current_text": current_text,
        "fields": fields,
    }))
}

/// 履歴・退避スナップショットから選んだ設定DB項目を一括部分復元する（T5-11、D099）。
#[tauri::command]
pub(crate) fn restore_entry_fields_from_history(
    file: String,
    items: Vec<scn_workspace::history::FieldRestoreItem>,
    seen: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            None,
            EditScope::Settings {
                path: Some(file.clone()),
            },
        ),
        |workspace, _| {
            let edit = workspace
                .restore_entry_fields_from_history(&file, &items, &seen)
                .map_err(|e| e.to_string())?;
            let wrote = entry_edit_wrote(&edit);
            let payload = capture_settings_write(workspace, to_json(&edit, "復元した結果")?);
            if wrote {
                Ok(EditOutcome::disk(payload, vec![file.clone()]))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 設定DBエントリ・企画書の現在内容をアイデアメモ（`ideas/idea-NNN.md`、`status: 保留`、人手出自）へ退避する（T4-40、D096）。
#[tauri::command]
pub(crate) fn snapshot_entry(
    file: String,
    reason: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let (idea_file, text) = workspace
                .snapshot_entry(&file, reason.as_deref())
                .map_err(|e| e.to_string())?;
            let provenance_problem = workspace.take_field_provenance_problem();
            Ok(EditOutcome::disk(
                (idea_file.clone(), text, provenance_problem),
                vec![idea_file],
            ))
        },
    )?;
    let (idea_file, text, provenance_problem) = receipt.payload;
    json_response(&json!({
        "file": idea_file,
        "text": text,
        "provenance_problem": provenance_problem,
    }))
}

/// エントリの影響範囲（登場・言及シーン・関連あらすじ・他キャラ／関係／伏線・変数・設定差分）をコアの逆引きで求める（T4-41、D096）。
/// ワークスペースロックはスナップショット取得直後に解放し、解析とファイル読込はバックグラウンドスレッドで行う。
#[tauri::command(async)]
pub(crate) fn entry_impact_scope(
    path: String,
    before_text: Option<String>,
    diffs: Option<Vec<ai::FieldDiffItem>>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (root, project) = state.core.read_session(None, |workspace, _| {
        Ok((workspace.root().to_owned(), workspace.project().clone()))
    })?;
    let entry = project
        .bible
        .entries
        .iter()
        .find(|e| e.path == path)
        .ok_or_else(|| format!("設定DBのエントリ {path} がありません"))?;
    let resolved_diffs = match diffs {
        Some(list) if !list.is_empty() => ai::normalize_explicit_diffs(&project, entry, &list),
        _ => match before_text.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(before) => ai::diff_entry_against_loaded(&project, &path, before)?,
            None => Vec::new(),
        },
    };
    let sources = ai::read_sources(&root);
    let scope = with_ir(&project, |ir| {
        let computed = ai::compute_impact_scope(&project, ir, &sources, &path, resolved_diffs)?;
        to_json(&computed, "影響範囲")
    })?;
    json_response(&scope)
}

/// 設定DBの内容（設定DBの画面を開いたとき、設定が外部で変わったとき）。
#[tauri::command]
pub(crate) fn read_bible(state: State<'_, AppState>) -> Result<Response, String> {
    let data = state
        .core
        .read_session(None, |workspace, _| Ok(bible_data(workspace)))?;
    json_response(&data)
}

/// エントリの逆引き（登場シーン、参照、紐づく変数）。無いエントリなら null。
#[tauri::command]
pub(crate) fn entry_usage(path: String, state: State<'_, AppState>) -> Result<Response, String> {
    let project = state
        .core
        .read_session(None, |ws, _| Ok(ws.project().clone()))?;
    let mut usage = with_index(&project, |ir, index| {
        to_json(&bible::entry_usage(&project, ir, index, &path), "逆引き")
    })?;
    // 「AIに渡す内容」（T3-6）：どのタスクに、どの部分が渡るか。
    if let Value::Object(map) = &mut usage {
        map.insert(
            "ai".to_owned(),
            to_json(&ai::entry_context(&project, &path), "AIに渡す内容")?,
        );
    }
    json_response(&usage)
}

/// エントリの1つの項目を直す（直したキーの値だけを差し替える。D049）。`seen` はフロントが知っている
/// ファイルの内容。
#[tauri::command]
pub(crate) fn set_entry_field(
    path: String,
    key: String,
    value: Value,
    seen: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Settings {
                path: Some(path.clone()),
            },
        ),
        |workspace, _| {
            let edit = workspace
                .set_entry_field(&path, &key, &value, &seen)
                .map_err(|e| e.to_string())?;
            let wrote = entry_edit_wrote(&edit);
            let payload = capture_settings_write(workspace, to_json(&edit, "書いた結果")?);
            if wrote {
                Ok(EditOutcome::disk(payload, vec![path.clone()]))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// エントリの本文（フロントマターの後ろ）を直す。
#[tauri::command]
pub(crate) fn set_entry_body(
    path: String,
    body: String,
    seen: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Settings {
                path: Some(path.clone()),
            },
        ),
        |workspace, _| {
            let edit = workspace
                .set_entry_body(&path, &body, &seen)
                .map_err(|e| e.to_string())?;
            let wrote = entry_edit_wrote(&edit);
            let payload = capture_settings_write(workspace, to_json(&edit, "書いた結果")?);
            if wrote {
                Ok(EditOutcome::disk(payload, vec![path.clone()]))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// エントリのファイル全体を書く（ソース表示）。`seen` が null なら上書きする。
#[tauri::command]
pub(crate) fn write_entry_source(
    path: String,
    text: String,
    seen: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            None,
            EditScope::Settings {
                path: Some(path.clone()),
            },
        ),
        |workspace, _| {
            let edit = workspace
                .write_entry_source(&path, &text, seen.as_deref())
                .map_err(|e| e.to_string())?;
            let wrote = entry_edit_wrote(&edit);
            let payload = capture_settings_write(workspace, to_json(&edit, "書いた結果")?);
            if wrote {
                Ok(EditOutcome::disk(payload, vec![path.clone()]))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// エントリを新しく作る（未登録の話者の登録も、ここから。D047、D049）。
#[tauri::command]
pub(crate) fn create_entry(
    type_id: String,
    id: String,
    name: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::Settings { path: None }),
        |workspace, _| {
            let file = workspace
                .create_entry(&type_id, &id, &name)
                .map_err(|e| e.to_string())?;
            let payload =
                capture_settings_write(workspace, json!({ "kind": "created", "path": file }));
            Ok(EditOutcome::disk(payload, vec![file]))
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// アイデアメモの一覧（`ideas/*.md`。昇格先を解いたもの。T2-6、D057）。
#[tauri::command]
pub(crate) fn read_ideas(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = state.core.read_session(None, |workspace, _| {
        Ok((workspace.project().clone(), workspace.root().to_owned()))
    })?;
    let list = with_ir(&project, |ir| {
        to_json(&ideas::ideas(&root, &project, ir), "アイデアメモ")
    })?;
    json_response(&list)
}

/// アイデアメモを新しく作る（`ideas/idea-NNN.md`）。
#[tauri::command]
pub(crate) fn create_idea(
    body: String,
    tags: Vec<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let (file, text) = workspace
                .create_idea(&body, &tags)
                .map_err(|e| e.to_string())?;
            // 同じ名前の古い AI の記録を打ち消せなかった理由（T4-29。後の別の操作の通知にしない）。
            let provenance_problem = workspace.take_field_provenance_problem();
            Ok(EditOutcome::disk(
                (file.clone(), text, provenance_problem),
                vec![file],
            ))
        },
    )?;
    let (file, text, provenance_problem) = receipt.payload;
    json_response(&json!({ "file": file, "text": text, "provenance_problem": provenance_problem }))
}

/// 組み込みのタスクの定義を、ひな形から作品フォルダに足す（前に作った作品で新しいタスクを使うため。T4-29）。
#[tauri::command]
pub(crate) fn add_task_template(
    task: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let file = workspace
                .add_task_template(&task)
                .map_err(|e| e.to_string())?;
            Ok(EditOutcome::disk(file.clone(), vec![file]))
        },
    )?;
    Ok(receipt.payload)
}

/// ネタ出しの候補のうち選んだものを、アイデアメモ（未整理。プロット表示からは `adopted` で採用。T4-38）として
/// 足す（本文の出自は ai。T4-29）。足したメモと、出自を書けなかった理由。
#[tauri::command]
pub(crate) fn add_ai_ideas(
    candidates: Vec<ai::IdeaCandidate>,
    task: String,
    model: String,
    adopted: Option<bool>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::System),
        |workspace, _| {
            let (added, failed) =
                workspace.add_ai_ideas(&candidates, &task, &model, adopted.unwrap_or(false));
            // 途中で足せなかったら、追加した項目と一緒に、理由を返す（追加した項目を画面に出し、二重に足さないため）。
            // 出自の記録の誤りはいつも受け取る（後の別の操作の通知にしない）。
            let provenance = workspace.take_field_provenance_problem();
            let problem = match (failed, provenance) {
                (Some(f), Some(p)) => Some(format!("{f}。{p}")),
                (f, p) => f.or(p),
            };
            let ai_fields = ai_field_list(workspace);
            let paths: Vec<String> = added.iter().map(|(f, _)| f.clone()).collect();
            if paths.is_empty() {
                Ok(EditOutcome::unchanged((added, ai_fields, problem)))
            } else {
                Ok(EditOutcome::disk((added, ai_fields, problem), paths))
            }
        },
    )?;
    let (added, ai_fields, problem) = receipt.payload;
    json_response(&json!({
        "added": added
            .iter()
            .map(|(file, text)| json!({ "file": file, "text": text }))
            .collect::<Vec<_>>(),
        "ai_fields": ai_fields,
        "provenance_problem": problem,
    }))
}

/// アイデアメモを昇格する（エントリかスタブのシーンを作り、メモに `promoted_to` を書く）。`seen` はフロントが
/// 知っているメモの内容。設定と本文が変わるので、設定DBを書いた後と同じものを返す。
#[tauri::command]
pub(crate) fn promote_idea(
    path: String,
    seen: String,
    promotion: Promotion,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let scope = match &promotion {
        Promotion::Scene { file, .. } => EditScope::SettingsAndStory {
            settings_path: None,
            story_file: file.clone(),
        },
        Promotion::Entry { .. } => EditScope::Settings { path: None },
    };
    let receipt = state
        .core
        .edit_session(EditRequest::optional(None, scope), |workspace, _| {
            let chapter_before = match &promotion {
                Promotion::Scene { file, .. } => workspace.text(file).map(str::to_owned),
                Promotion::Entry { .. } => None,
            };
            let promoted = workspace
                .promote_idea(&path, &seen, &promotion)
                .map_err(|e| e.to_string())?;
            let mut value = to_json(&promoted, "昇格の結果")?;
            let mut changed = vec![path.clone()];
            // スタブにしたら、メモと章の前と後（プロット表示の取り消し。T4-36）。
            if let Promoted::Saved {
                text,
                scene: Some(scene),
                ..
            } = &promoted
                && let Some(object) = value.as_object_mut()
            {
                changed.push(scene.file.clone());
                let changes = [
                    FileChange {
                        path: path.clone(),
                        before: Some(seen.clone()),
                        after: Some(text.clone()),
                    },
                    FileChange {
                        path: scene.file.clone(),
                        before: chapter_before,
                        after: Some(scene.text.clone()),
                    },
                ];
                object.insert("changes".to_owned(), json!(changes));
            } else if let Promoted::MemoUnwritten {
                scene: Some(scene), ..
            } = &promoted
            {
                changed.push(scene.file.clone());
            }
            let payload = capture_settings_write(workspace, value);
            match &promoted {
                Promoted::Saved { scene: Some(_), .. }
                | Promoted::MemoUnwritten { scene: Some(_), .. } => {
                    Ok(EditOutcome::both(payload, changed))
                }
                Promoted::Saved { scene: None, .. }
                | Promoted::MemoUnwritten { scene: None, .. } => {
                    Ok(EditOutcome::disk(payload, changed))
                }
                Promoted::Conflict { .. } | Promoted::Unsupported { .. } => {
                    Ok(EditOutcome::unchanged(payload))
                }
            }
        })?;
    finish_settings_write(receipt.payload)
}

/// あらすじ（`plot/*.md`）と、読み飛ばしたもの（T4-36）。
#[tauri::command]
pub(crate) fn read_synopses(state: State<'_, AppState>) -> Result<Response, String> {
    let syn = state.core.read_session(None, |ws, _| Ok(ws.synopses()))?;
    json_response(&to_json(&syn, "あらすじ")?)
}

/// あらすじの本文を書く（`file` が無ければ `route` のあらすじを作る。`seen` は画面が読んだときの内容。T4-36）。
#[tauri::command]
pub(crate) fn write_synopsis(
    file: Option<String>,
    route: Option<String>,
    seen: Option<String>,
    body: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let written = workspace
                .write_synopsis(file.as_deref(), route.as_deref(), seen.as_deref(), &body)
                .map_err(|e| e.to_string())?;
            let changed = match &written {
                scn_workspace::workspace::SynopsisWritten::Saved { file, .. } => vec![file.clone()],
                scn_workspace::workspace::SynopsisWritten::Conflict { .. } => Vec::new(),
            };
            if changed.is_empty() {
                Ok(EditOutcome::unchanged(written))
            } else {
                Ok(EditOutcome::disk(written, changed))
            }
        },
    )?;
    json_response(&to_json(&receipt.payload, "あらすじ")?)
}

/// 企画書の画面の内容（フロントマターの項目、主要キャラ、エンディングと本文の対応）。
#[tauri::command]
pub(crate) fn read_concept(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = state.core.read_session(None, |workspace, _| {
        Ok((workspace.project().clone(), workspace.root().to_owned()))
    })?;
    let data = with_ir(&project, |ir| {
        to_json(&concept_data(&root, &project, ir), "企画書")
    })?;
    json_response(&data)
}

/// 企画書（`concept.md`）をひな形で作る。
#[tauri::command]
pub(crate) fn create_concept(state: State<'_, AppState>) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::Settings { path: None }),
        |workspace, _| {
            let text = workspace.create_concept().map_err(|e| e.to_string())?;
            let payload =
                capture_settings_write(workspace, json!({ "kind": "saved", "text": text }));
            Ok(EditOutcome::disk(payload, vec!["concept.md".to_owned()]))
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 型定義のファイルの内容（型の編集の画面。T2-10）。
#[tauri::command]
pub(crate) fn type_text(type_id: String, state: State<'_, AppState>) -> Result<Response, String> {
    let text = state.core.read_session(None, |workspace, _| {
        workspace.type_text(&type_id).map_err(|e| e.to_string())
    })?;
    json_response(&json!(text))
}

/// 型定義を編集する（項目を足す・直す・動かす・消す。T2-10）。
#[tauri::command]
pub(crate) fn edit_type(
    type_id: String,
    edit: TypeEdit,
    seen: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let result = workspace
                .edit_type(&type_id, &edit, &seen)
                .map_err(|e| e.to_string())?;
            let wrote = entry_edit_wrote(&result);
            let payload = capture_settings_write(workspace, to_json(&result, "書いた結果")?);
            if wrote {
                Ok(EditOutcome::disk(
                    payload,
                    vec![format!("bible/types/{type_id}.yaml")],
                ))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 型を作る（T2-10）。`source` は元にするもの（空の型、型のテンプレート、今ある型の複製。T4-9）。
#[tauri::command]
pub(crate) fn create_type(
    type_id: String,
    name: String,
    source: scn_lang::typedef::TypeSource,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::Settings { path: None }),
        |workspace, _| {
            let file = workspace
                .create_type(&type_id, &name, &source)
                .map_err(|e| e.to_string())?;
            let payload =
                capture_settings_write(workspace, json!({ "kind": "created", "path": file }));
            Ok(EditOutcome::disk(payload, vec![file]))
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 相関図から新しい関係エントリを原子的に作成する（T5-14、D100）。
/// 関係型が無ければ標準テンプレートから同時に作成し、`expected_root` が現在作品と異なれば拒否する。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn create_relationship(
    id: String,
    from: String,
    to: String,
    kind: String,
    from_view: Option<String>,
    to_view: Option<String>,
    expected_root: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::Settings { path: None }),
        |workspace, _| {
            if let Some(root) = &expected_root
                && workspace.root() != Path::new(root)
            {
                return Err(
                    "別の作品フォルダへ切り替わったため、関係の作成を中止しました".to_owned(),
                );
            }
            let file = workspace
                .create_relationship(
                    &id,
                    &from,
                    &to,
                    &kind,
                    from_view.as_deref(),
                    to_view.as_deref(),
                )
                .map_err(|e| e.to_string())?;
            let payload =
                capture_settings_write(workspace, json!({ "kind": "created", "path": file }));
            Ok(EditOutcome::disk(payload, vec![file]))
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 設定DBの型のテンプレート集（「＋ 型」の元。T4-9）。作品に依らない。
#[tauri::command]
pub(crate) fn type_templates() -> Vec<scn_workspace::scaffold::TypeTemplateRow> {
    scn_workspace::scaffold::type_template_rows()
}

/// 変数の画面の内容：`variables.yaml` の内容（無ければ null）と、変数の一覧（読み書きの位置を含む）。
fn variables_data_from(project: &scn_lang::Project, text: Option<String>) -> Result<Value, String> {
    let rows = with_index(project, |_, index| {
        to_json(&bible::variable_rows(project, index), "変数の一覧")
    })?;
    Ok(json!({ "text": text, "rows": rows }))
}

#[tauri::command]
pub(crate) fn read_variables(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, text) = state.core.read_session(None, |workspace, _| {
        let text = workspace.variables_text().map_err(|e| e.to_string())?;
        Ok((workspace.project().clone(), text))
    })?;
    json_response(&variables_data_from(&project, text)?)
}

/// `variables.yaml` を書く（宣言はテキストで直す。フォームはフェーズ2）。`seen` が null なら上書きする。
#[tauri::command]
pub(crate) fn write_variables(
    text: String,
    seen: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let edit = workspace
                .write_variables(&text, seen.as_deref())
                .map_err(|e| e.to_string())?;
            let wrote = entry_edit_wrote(&edit);
            let var_text = workspace.variables_text().map_err(|e| e.to_string())?;
            let payload = (
                to_json(&edit, "書いた結果")?,
                workspace.project().clone(),
                var_text,
            );
            if wrote {
                Ok(EditOutcome::disk(
                    payload,
                    vec!["variables.yaml".to_owned()],
                ))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    let (edit, project, var_text) = receipt.payload;
    finish_variables_write(&project, var_text, edit)
}

/// 変数の宣言を書いた後に返すもの（`write_variables` と同じ形）。
fn finish_variables_write(
    project: &scn_lang::Project,
    var_text: Option<String>,
    edit: Value,
) -> Result<Response, String> {
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(project, true, None)?;
    json_response(&json!({
        "edit": edit,
        "variables": variables_data_from(project, var_text)?,
        "assist": completion_data(project),
        "summary": summary,
        "checks": checks,
    }))
}

/// 環境設定の「この作品」のページに出す `project.toml` の値（T4-25、N6）。読んだ設定（無いキーは既定の値か null）と、
/// `project.toml` の診断の文。
fn project_settings_data(project: &scn_lang::Project) -> Value {
    let s = &project.settings;
    json!({
        "title": s.title,
        "start_scene": s.start_scene,
        "brackets": s
            .brackets
            .iter()
            .map(|b| json!({ "pair": format!("{}{}", b.open, b.close), "style": b.style }))
            .collect::<Vec<_>>(),
        "screen": s.screen.map(|x| json!({ "width": x.width, "height": x.height })),
        "message_window": s
            .message_window
            .map(|m| json!({ "lines": m.lines, "chars_per_line": m.chars_per_line })),
        "editor": s.editor,
        "problems": project
            .load_diagnostics
            .iter()
            .filter(|d| d.file == "project.toml")
            .map(|d| format!("{} {}", d.diag.code, d.diag.message))
            .collect::<Vec<_>>(),
    })
}

/// `project.toml` の、環境設定のページで直せる値（T4-25）。
#[tauri::command]
pub(crate) fn project_settings(state: State<'_, AppState>) -> Result<Response, String> {
    let data = state
        .core
        .read_session(None, |ws, _| Ok(project_settings_data(ws.project())))?;
    json_response(&data)
}

/// `project.toml` のキーを直す（環境設定の「この作品」のページ。T4-25）。書いたら、読み直した設定と、作品名・台詞の
/// 括弧・エディタの設定・補完の材料・解析の結果を返す（外部で変わったときの通知と同じもの）。
#[tauri::command]
pub(crate) fn set_project_settings(
    edits: Vec<scn_workspace::projectedit::SettingEdit>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    // 台詞の括弧が変わると、どの章も読み方が変わるので、自律の実行中は書かない。
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::AllStory),
        |workspace, _| {
            let edit = workspace
                .set_project_settings(&edits)
                .map_err(|e| e.to_string())?;
            let wrote = entry_edit_wrote(&edit);
            let payload = (
                to_json(&edit, "書いた結果")?,
                workspace.project().clone(),
                title_of(workspace),
            );
            if wrote {
                Ok(EditOutcome::disk(payload, vec!["project.toml".to_owned()]))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    let (edit, project, title) = receipt.payload;
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&project, true, None)?;
    json_response(&json!({
        "edit": edit,
        "settings": project_settings_data(&project),
        "title": title,
        "brackets": brackets(&project),
        "editor": project.settings.editor,
        "assist": completion_data(&project),
        "summary": summary,
        "checks": checks,
    }))
}

/// 変数の宣言の1つの項目を直す（フォーム。T2-10）。`value` が null なら項目を消す。
#[tauri::command]
pub(crate) fn set_variable_field(
    key: String,
    field: String,
    value: Value,
    seen: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let edit = workspace
                .set_variable_field(&key, &field, &value, &seen)
                .map_err(|e| e.to_string())?;
            let wrote = entry_edit_wrote(&edit);
            let var_text = workspace.variables_text().map_err(|e| e.to_string())?;
            let payload = (
                to_json(&edit, "書いた結果")?,
                workspace.project().clone(),
                var_text,
            );
            if wrote {
                Ok(EditOutcome::disk(
                    payload,
                    vec!["variables.yaml".to_owned()],
                ))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    let (edit, project, var_text) = receipt.payload;
    finish_variables_write(&project, var_text, edit)
}

/// 変数を宣言する（フォーム。T2-10）。
#[tauri::command]
pub(crate) fn add_variable(
    key: String,
    ty: String,
    values: Vec<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let edit = workspace
                .add_variable(&key, &ty, &values)
                .map_err(|e| e.to_string())?;
            let wrote = entry_edit_wrote(&edit);
            let var_text = workspace.variables_text().map_err(|e| e.to_string())?;
            let payload = (
                to_json(&edit, "書いた結果")?,
                workspace.project().clone(),
                var_text,
            );
            if wrote {
                Ok(EditOutcome::disk(
                    payload,
                    vec!["variables.yaml".to_owned()],
                ))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    let (edit, project, var_text) = receipt.payload;
    finish_variables_write(&project, var_text, edit)
}

// ---- 素材カタログ（T2-3、D054） ----

/// 素材の一覧（保存していない本文も含めて数える）。
fn asset_list_of(project: &scn_lang::Project, root: &Path) -> Result<Value, String> {
    with_index(project, |_, index| {
        to_json(&assets::asset_list(project, root, index), "素材の一覧")
    })
}

/// カタログを書いた後に返すもの：書いた結果、素材の一覧、補完の材料、表示に必要なデータ、検証の段階1の診断。
fn finish_catalog_write(
    project: &scn_lang::Project,
    root: &Path,
    edit: Value,
) -> Result<Response, String> {
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(project, true, None)?;
    json_response(&json!({
        "edit": edit,
        "assets": asset_list_of(project, root)?,
        "assist": completion_data(project),
        "summary": summary,
        "checks": checks,
    }))
}

/// 素材の場所（T3-1、R191）：作品フォルダの `assets/`（`file` が無いとき）か、素材のファイル（`assets/` から数えた
/// パス。カタログの書き方）。場所の決め方はコア（`assets::asset_location`。無いファイルはいちばん近いある親のフォルダ、
/// `assets/` の外は拒否する）。`reveal` なら OS のファイルの画面（Finder、エクスプローラー）で見せる（`assets/` が無ければ
/// 作る）。返すのは絶対のパス（画面に見せて、コピーできるように）。
#[tauri::command]
pub(crate) fn asset_location(
    file: Option<String>,
    reveal: bool,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    let assets = plain_path(&std::path::absolute(root.join("assets")).map_err(|e| e.to_string())?);
    if reveal {
        std::fs::create_dir_all(&assets)
            .map_err(|e| format!("{} を作れません：{e}", assets.display()))?;
    }
    let target = plain_path(&assets::asset_location(&assets, file.as_deref())?);
    if reveal {
        // 素材のフォルダそのものはそのまま開く（リンクなら、起動しないよう選んだ状態で見せる）。
        let linked = std::fs::symlink_metadata(&assets).is_ok_and(|m| m.file_type().is_symlink());
        reveal_in_file_manager(&target, target == assets && !linked)?;
    }
    Ok(target.display().to_string())
}

/// 作品フォルダを OS のファイルの画面で見せる（タイトルバーの作品メニューの「フォルダを表示」。T4-17）。
#[tauri::command]
pub(crate) fn reveal_project(state: State<'_, AppState>) -> Result<(), String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    let root = plain_path(&std::path::absolute(root).map_err(|e| e.to_string())?);
    reveal_in_file_manager(&root, true)
}

/// Windows の長いパスの接頭辞（`\\?\`）を外す（エクスプローラーと、人がコピーして使うパスのため）。ほかの OS ではそのまま。
pub(crate) fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

/// OS のファイルの画面で見せる。素材のフォルダ（`folder`）はそのまま開き、ほかは親の中で選んだ状態で見せる
/// （macOS の `open` にフォルダを渡すと、`.app` のようなバンドルはアプリとして起動してしまうため）。
fn reveal_in_file_manager(path: &Path, folder: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let spawned = {
        let mut command = std::process::Command::new("open");
        if !folder {
            command.arg("-R");
        }
        command.arg(path).spawn()
    };
    #[cfg(target_os = "windows")]
    let spawned = {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("explorer");
        if folder {
            command.arg(path);
        } else {
            // `/select,"パス"` は1つの引数として、引用符ごとそのまま渡す。
            command.raw_arg(format!("/select,\"{}\"", path.display()));
        }
        command.spawn()
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let spawned = {
        let dir = if folder {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        std::process::Command::new("xdg-open").arg(dir).spawn()
    };
    let mut child = spawned.map_err(|e| format!("ファイルの画面を開けません：{e}"))?;
    // すぐ終わるコマンドを待って片づける（画面は止めない）。
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// 素材の一覧（素材カタログの画面を開いたとき、本文や設定が変わったとき）。
#[tauri::command]
pub(crate) fn asset_list(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = state.core.read_session(None, |workspace, _| {
        Ok((workspace.project().clone(), workspace.root().to_owned()))
    })?;
    json_response(&asset_list_of(&project, &root)?)
}

/// カタログに意味名を足す（仮素材。D054）。
#[tauri::command]
pub(crate) fn add_catalog_entries(
    items: Vec<AssetKey>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let edit = workspace
                .add_catalog_entries(&items)
                .map_err(|e| e.to_string())?;
            let wrote = catalog_edit_wrote(&edit);
            let payload = (
                to_json(&edit, "書いた結果")?,
                workspace.project().clone(),
                workspace.root().to_owned(),
            );
            if wrote {
                Ok(EditOutcome::disk(
                    payload,
                    vec!["assets/catalog.yaml".to_owned()],
                ))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    let (edit, project, root) = receipt.payload;
    finish_catalog_write(&project, &root, edit)
}

/// カタログの意味名にファイルを割り当てる。`path` は選んだファイル（`assets/` の中だけ。コアで確認する）。
#[tauri::command]
pub(crate) fn assign_asset_file(
    item: AssetKey,
    path: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let edit = workspace
                .assign_asset_file(&item, Path::new(&path))
                .map_err(|e| e.to_string())?;
            let wrote = catalog_edit_wrote(&edit);
            let payload = (
                to_json(&edit, "書いた結果")?,
                workspace.project().clone(),
                workspace.root().to_owned(),
            );
            if wrote {
                Ok(EditOutcome::disk(
                    payload,
                    vec!["assets/catalog.yaml".to_owned()],
                ))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    let (edit, project, root) = receipt.payload;
    finish_catalog_write(&project, &root, edit)
}

/// D&D で渡されたファイルを素材へ割り当てる（作品外ファイルは `assets/<種別>/` へ非破壊コピー。T5-12、D099）。
#[tauri::command(async)]
pub(crate) fn import_and_assign_asset_file(
    item: AssetKey,
    path: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let (edit, copied) = workspace
                .import_and_assign_asset_file(&item, Path::new(&path))
                .map_err(|e| e.to_string())?;
            let wrote = catalog_edit_wrote(&edit) || copied.is_some();
            let mut changed = Vec::new();
            if catalog_edit_wrote(&edit) {
                changed.push("assets/catalog.yaml".to_owned());
            }
            if let Some(ref c) = copied {
                changed.push(c.clone());
            }
            let payload = (
                to_json(&edit, "書いた結果")?,
                copied,
                workspace.project().clone(),
                workspace.root().to_owned(),
            );
            if wrote {
                Ok(EditOutcome::disk(payload, changed))
            } else {
                Ok(EditOutcome::unchanged(payload))
            }
        },
    )?;
    let (edit, copied, project, root) = receipt.payload;
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&project, true, None)?;
    json_response(&json!({
        "edit": edit,
        "copied": copied,
        "assets": asset_list_of(&project, &root)?,
        "assist": completion_data(&project),
        "summary": summary,
        "checks": checks,
    }))
}

/// 発注リストを作品フォルダの `export/orders.csv` に書き出す（`scn export orders` と同じ）。
#[tauri::command]
pub(crate) fn export_orders(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = state.core.read_session(None, |workspace, _| {
        Ok((workspace.project().clone(), workspace.root().to_owned()))
    })?;
    let rows = with_index(&project, |_, index| {
        Ok(assets::orders(&assets::asset_list(&project, &root, index)))
    })?;
    let path = assets::write_orders(&root, &rows).map_err(|e| e.to_string())?;
    json_response(&json!({
        "path": path.display().to_string(),
        "rows": rows.len(),
    }))
}
