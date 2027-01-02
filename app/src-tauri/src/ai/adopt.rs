//! AI の提案採用・下書き書き込み・分岐／骨格／あらすじ採用・シーン要約同期の Tauri コマンド。

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::thread;

use scn_ai as ai;
use scn_lang::analyze;
use scn_workspace::workspace::{FileChange, PriorLineProvenance};
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State, WebviewWindow};

use super::tasks::task_for;
use super::{
    ai_settings_file, key_for, read_machine_settings_strict_at, register_ai_run, task_connection,
};
use crate::state::{
    EditOutcome, EditRequest, EditScope, LongReadRequest, RevisionGuard,
    refuse_stale_ai_window_story_write,
};
use crate::{
    ANALYZE_STACK_SIZE, Analyzed, AppState, analyze_summary, json_response, to_json, with_ir,
};

/// 外部のAIエージェントが置いた提案（`ai/proposals/*.md`。T3-8）。
#[tauri::command]
pub(crate) fn proposal_files(state: State<'_, AppState>) -> Result<Response, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    json_response(&to_json(&ai::read_proposal_files(&root), "提案")?)
}

/// 提案を今の本文（保存していない本文も）と照合する：ファイル、シーン、今の文、採用できるか、差分。
#[tauri::command(async)]
pub(crate) fn view_proposals(
    proposals: Vec<ai::Proposal>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let project = state
        .core
        .read_session(None, |ws, _| Ok(ws.project().clone()))?;
    let views = thread::scope(|scope| {
        thread::Builder::new()
            .name("proposals".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(&project);
                ai::view_proposals(&project, &ir, &proposals)
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "提案の照合が途中で止まりました".to_owned())
    })?;
    json_response(&to_json(&views, "提案")?)
}

/// 提案を採用する（人の操作。T3-8）：`text` を今の本文にして、採用できる行だけを置き換えて保存し、採用した行の
/// 出自を `ai` として書き足す。`disk` はフロントが知っているディスクの内容（外部の変更を見分ける）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn adopt_proposals(
    file: String,
    text: String,
    disk: Option<String>,
    proposals: Vec<ai::Proposal>,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, generator| {
            refuse_stale_ai_window_story_write(
                &owner,
                workspace,
                &file,
                disk.as_deref(),
                Some(&text),
            )?;
            let prior_buffer = workspace.text(&file).map(str::to_owned);
            if !workspace.set_buffer(&file, &text) {
                return Err(format!("作品フォルダに無いファイルです：{file}"));
            }
            let adopted = match workspace.adopt_proposals(
                &file,
                &proposals,
                &task,
                &model,
                disk.as_deref(),
                generator,
            ) {
                Ok(a) => a,
                Err(e) => {
                    if let Some(prev) = prior_buffer {
                        let _ = workspace.set_buffer(&file, &prev);
                    }
                    return Err(e.to_string());
                }
            };
            let skipped: Vec<Value> = adopted
                .skipped
                .iter()
                .map(|(line, reason)| json!({ "line": line, "reason": reason }))
                .collect();
            if let Some(deleted) = adopted.conflict {
                if let Some(prev) = prior_buffer {
                    let _ = workspace.set_buffer(&file, &prev);
                }
                return Ok(EditOutcome::unchanged((
                    None,
                    json!({ "kind": "conflict", "deleted": deleted, "skipped": skipped }),
                )));
            }
            let Some(saved) = adopted.saved else {
                if let Some(prev) = prior_buffer {
                    let _ = workspace.set_buffer(&file, &prev);
                }
                return Ok(EditOutcome::unchanged((
                    None,
                    json!({ "kind": "none", "skipped": skipped }),
                )));
            };
            Ok(EditOutcome::both(
                (
                    Some(workspace.project().clone()),
                    json!({
                        "kind": "saved",
                        "text": saved.text,
                        "applied": adopted.applied,
                        "skipped": skipped,
                        "prior_provenance": adopted.prior_provenance,
                        "provenance_problem": saved.provenance_problem,
                    }),
                ),
                vec![file.clone()],
            ))
        },
    )?;
    let (project_opt, mut payload) = receipt.payload;
    if let Some(project) = project_opt {
        let Analyzed {
            summary, checks, ..
        } = analyze_summary(&project, true, None)?;
        if let Value::Object(map) = &mut payload {
            map.insert("summary".to_owned(), summary);
            map.insert("checks".to_owned(), json!(checks));
        }
    }
    json_response(&payload)
}

/// 生成の下書きをスタブのシーンに書き込む（T3-9）：`text` を今の本文にして、本文の行を差し込み、`ai-draft` にして
/// 保存し、差し込んだ行の出自を `ai` として書き足す。`disk` はフロントが知っているディスクの内容。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_ai_draft(
    file: String,
    scene: String,
    body: Vec<String>,
    task: String,
    model: String,
    text: String,
    disk: Option<String>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, generator| {
            refuse_stale_ai_window_story_write(
                &owner,
                workspace,
                &file,
                disk.as_deref(),
                Some(&text),
            )?;
            let prior_buffer = workspace.text(&file).map(str::to_owned);
            if !workspace.set_buffer(&file, &text) {
                return Err(format!("作品フォルダに無いファイルです：{file}"));
            }
            let written = match workspace.write_draft(
                &file,
                &scene,
                &body,
                &task,
                &model,
                disk.as_deref(),
                generator,
            ) {
                Ok(w) => w,
                Err(e) => {
                    if let Some(prev) = prior_buffer {
                        let _ = workspace.set_buffer(&file, &prev);
                    }
                    return Err(e.to_string());
                }
            };
            if let Some(reason) = written.refused {
                if let Some(prev) = prior_buffer {
                    let _ = workspace.set_buffer(&file, &prev);
                }
                return Ok(EditOutcome::unchanged((
                    None,
                    json!({ "kind": "refused", "reason": reason }),
                )));
            }
            if let Some(deleted) = written.conflict {
                if let Some(prev) = prior_buffer {
                    let _ = workspace.set_buffer(&file, &prev);
                }
                return Ok(EditOutcome::unchanged((
                    None,
                    json!({ "kind": "conflict", "deleted": deleted }),
                )));
            }
            let Some(saved) = written.saved else {
                if let Some(prev) = prior_buffer {
                    let _ = workspace.set_buffer(&file, &prev);
                }
                return Ok(EditOutcome::unchanged((
                    None,
                    json!({ "kind": "refused", "reason": "書き込めませんでした" }),
                )));
            };
            let changes = vec![FileChange {
                path: file.clone(),
                before: Some(text.clone()),
                after: Some(saved.text.clone()),
            }];
            let prior_provenance: Vec<PriorLineProvenance> = written
                .ids
                .iter()
                .map(|line| PriorLineProvenance {
                    line: line.clone(),
                    origin: None,
                    task: String::new(),
                    model: String::new(),
                })
                .collect();
            Ok(EditOutcome::both(
                (
                    Some(workspace.project().clone()),
                    json!({
                        "kind": "saved",
                        "text": saved.text,
                        "ids": written.ids,
                        "changes": changes,
                        "prior_provenance": prior_provenance,
                        "provenance_problem": saved.provenance_problem,
                    }),
                ),
                vec![file.clone()],
            ))
        },
    )?;
    let (project_opt, mut payload) = receipt.payload;
    if let Some(project) = project_opt {
        let Analyzed {
            summary, checks, ..
        } = analyze_summary(&project, true, None)?;
        if let Value::Object(map) = &mut payload {
            map.insert("summary".to_owned(), summary);
            map.insert("checks".to_owned(), json!(checks));
        }
    }
    json_response(&payload)
}

/// スタブ下書きリファインの安全置換（T6-05、D103）：初回スタブ原文を基準に差し込み直し、Undo 用変更・出自を返す。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn replace_ai_draft(
    file: String,
    scene: String,
    stub_before_text: String,
    expected_current_text: String,
    expected_written_ids: Vec<String>,
    body: Vec<String>,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::required(
            expected_session_id,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, generator| {
            let replaced = workspace
                .replace_ai_draft(
                    &file,
                    &scene,
                    &stub_before_text,
                    &expected_current_text,
                    &expected_written_ids,
                    &body,
                    &task,
                    &model,
                    generator,
                )
                .map_err(|e| e.to_string())?;
            if let Some(reason) = replaced.refused {
                return Ok(EditOutcome::unchanged((
                    None,
                    json!({ "kind": "refused", "reason": reason }),
                )));
            }
            if let Some(deleted) = replaced.conflict {
                return Ok(EditOutcome::unchanged((
                    None,
                    json!({ "kind": "conflict", "deleted": deleted }),
                )));
            }
            let Some(saved) = replaced.saved else {
                return Ok(EditOutcome::unchanged((
                    None,
                    json!({ "kind": "refused", "reason": "置き換えられませんでした" }),
                )));
            };
            Ok(EditOutcome::both(
                (
                    Some(workspace.project().clone()),
                    json!({
                        "kind": "saved",
                        "text": saved.text,
                        "ids": replaced.ids,
                        "changes": replaced.changes,
                        "prior_provenance": replaced.prior_provenance,
                        "provenance_problem": saved.provenance_problem,
                    }),
                ),
                vec![file.clone()],
            ))
        },
    )?;
    let (project_opt, mut payload) = receipt.payload;
    if let Some(project) = project_opt {
        let Analyzed {
            summary, checks, ..
        } = analyze_summary(&project, true, None)?;
        if let Value::Object(map) = &mut payload {
            map.insert("summary".to_owned(), summary);
            map.insert("checks".to_owned(), json!(checks));
        }
    }
    json_response(&payload)
}

/// 検証診断 1 件に対する修正可否・アクション一覧をコアの実解析から解決する（T6-06、D103）。
#[tauri::command(async)]
pub(crate) fn resolve_diagnostic_fix(
    code: String,
    file: String,
    span: scn_lang::Span,
    message: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let project = state
        .core
        .read_session(None, |ws, _| Ok(ws.project().clone()))?;
    let plan = thread::scope(|scope| {
        thread::Builder::new()
            .name("resolve-diag-fix".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(&project);
                ai::resolve_diagnostic_fix(&project, &ir, &code, &file, span, &message)
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "診断修正の解決が途中で止まりました".to_owned())
    })?;
    json_response(&to_json(&plan, "診断修正プラン")?)
}

/// W406（全角記号誤入力）を確定的に 1 クリック修正する（LLM 不要。T6-06、D103）。
#[tauri::command]
pub(crate) fn apply_w406_quickfix(
    file: String,
    span: scn_lang::Span,
    mode: scn_workspace::workspace::W406QuickfixMode,
    expected_text: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::required(
            expected_session_id,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, _| {
            let applied = workspace
                .apply_w406_quickfix(&file, span, mode, &expected_text)
                .map_err(|e| e.to_string())?;
            Ok(EditOutcome::both(
                (applied, workspace.project().clone()),
                vec![file.clone()],
            ))
        },
    )?;
    let (applied, project) = receipt.payload;
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&project, true, None)?;
    json_response(&json!({
        "kind": "saved",
        "file": applied.file,
        "text": applied.text,
        "changes": applied.changes,
        "summary": summary,
        "checks": checks,
    }))
}

/// AI が書いた結果（T3-10）を、フロントの形にし、書いた章の前と後（取り消し用）と行出自を添える。
fn plot_response_from(
    project: &scn_lang::Project,
    written: &scn_workspace::workspace::PlotWritten,
    changes: &[FileChange],
) -> Result<Response, String> {
    if let Some(reason) = &written.written.refused {
        return json_response(&json!({ "kind": "refused", "reason": reason }));
    }
    if let Some(deleted) = written.written.conflict {
        return json_response(&json!({ "kind": "conflict", "deleted": deleted }));
    }
    let Some(saved) = &written.written.saved else {
        return json_response(&json!({ "kind": "refused", "reason": "書けませんでした" }));
    };
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(project, true, None)?;
    json_response(&json!({
        "kind": "saved",
        "file": written.file,
        "text": saved.text,
        "ids": written.written.ids,
        "verification": written.checks,
        "provenance_problem": saved.provenance_problem,
        "summary": summary,
        "checks": checks,
        "changes": changes,
        "prior_line_provenance": written.prior_provenance,
    }))
}

/// 提案ノードを採用する（人の操作。T3-10）：スタブを足し、選択肢を書き足して保存し、出自を記録して検証する。
#[tauri::command]
pub(crate) fn adopt_branch_proposal(
    proposal: ai::BranchProposal,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let (ticket, project) = state
        .core
        .begin_long_read(LongReadRequest::optional(expected_session_id), |ws, _| {
            Ok(ws.project().clone())
        })?;
    let core = &state.core;
    let (updated_project, written, changes) = with_ir(&project, |ir| {
        let file = ir
            .scenes
            .iter()
            .find(|s| s.id == proposal.from)
            .map(|s| s.file.clone());
        let receipt = core.commit_with_ticket(
            &ticket,
            EditScope::Story { file: file.clone() },
            RevisionGuard::Both,
            |workspace, generator| {
                if let Some(ref f) = file {
                    refuse_stale_ai_window_story_write(&owner, workspace, f, None, None)?;
                }
                let written = workspace
                    .adopt_branch(&proposal, &task, &model, generator)
                    .map_err(|e| e.to_string())?;
                let changes = match (&written.written.saved, &written.before_text) {
                    (Some(saved), Some(before)) => vec![FileChange {
                        path: written.file.clone(),
                        before: Some(before.clone()),
                        after: Some(saved.text.clone()),
                    }],
                    _ => Vec::new(),
                };
                let updated_project = workspace.project().clone();
                if written.written.saved.is_some() {
                    let path = written.file.clone();
                    Ok(EditOutcome::both(
                        (updated_project, written, changes),
                        vec![path],
                    ))
                } else {
                    Ok(EditOutcome::unchanged((updated_project, written, changes)))
                }
            },
        )?;
        Ok(receipt.payload)
    })?;
    plot_response_from(&updated_project, &written, &changes)
}

/// ルートの骨格を書く（T3-10）：`file` の章（`new_chapter` なら、その名前の新しい章を作って）の末尾に、スタブの
/// シーンを足して保存する。新しい章に書けなければ、作った章を消す。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_ai_skeleton(
    file: Option<String>,
    new_chapter: Option<String>,
    scenes: Vec<ai::SkeletonScene>,
    route: Option<String>,
    task: String,
    model: String,
    adopted: Option<bool>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let core = &state.core;
    let receipt = thread::scope(|scope| {
        thread::Builder::new()
            .name("write-ai-skeleton".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                core.edit_session(
                    EditRequest::optional(
                        expected_session_id,
                        EditScope::Story { file: file.clone() },
                    ),
                    |workspace, generator| {
                        if new_chapter.is_none()
                            && let Some(ref f) = file
                        {
                            refuse_stale_ai_window_story_write(&owner, workspace, f, None, None)?;
                        }
                        // プロット表示で選んだ候補だけを書く（T4-37）：採用しなかった候補へのジャンプは除く。
                        let scenes = if adopted == Some(true) {
                            let mut known: std::collections::BTreeSet<String> =
                                analyze(workspace.project())
                                    .scenes
                                    .iter()
                                    .map(|s| s.id.clone())
                                    .collect();
                            known.extend(scenes.iter().map(|s| s.id.clone()));
                            ai::adopted_skeleton(&scenes, &known)
                        } else {
                            scenes
                        };
                        let before = file
                            .as_deref()
                            .and_then(|f| workspace.text(f))
                            .map(str::to_owned);
                        let (target_file, created) = match (file.as_ref(), new_chapter.as_ref()) {
                            (_, Some(name)) => (
                                workspace.add_chapter(name).map_err(|e| e.to_string())?,
                                true,
                            ),
                            (Some(f), None) => (f.clone(), false),
                            (None, None) => return Err("書く章を選びます".to_owned()),
                        };
                        let route_opt = route.as_deref().map(str::trim).filter(|r| !r.is_empty());
                        let written = workspace.write_skeleton(
                            &target_file,
                            &scenes,
                            route_opt,
                            &task,
                            &model,
                            generator,
                        );
                        // 新しい章に書けなかったら、外部で書き込まれた内容を誤削除しないよう空のときだけ消す。
                        if created && !written.as_ref().is_ok_and(|w| w.written.saved.is_some()) {
                            let _ = workspace.delete_chapter_if_unchanged(&target_file, "");
                        }
                        let written = written.map_err(|e| e.to_string())?;
                        // 今ある章に書いたら、前と後（プロット表示の取り消し。T4-37）。
                        let changes = match (&written.written.saved, before) {
                            (Some(saved), Some(before)) if !created => vec![FileChange {
                                path: written.file.clone(),
                                before: Some(before),
                                after: Some(saved.text.clone()),
                            }],
                            _ => Vec::new(),
                        };
                        let updated_project = workspace.project().clone();
                        if written.written.saved.is_some() {
                            let path = written.file.clone();
                            Ok(EditOutcome::both(
                                (updated_project, written, changes),
                                vec![path],
                            ))
                        } else {
                            Ok(EditOutcome::unchanged((updated_project, written, changes)))
                        }
                    },
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "骨格の書き込みが途中で止まりました".to_owned())?
    })?;
    let (updated_project, written, changes) = receipt.payload;
    plot_response_from(&updated_project, &written, &changes)
}

/// あらすじの下書き（AI の応答。T4-37）：空いていれば書き（`propose_only` なら書かない）、あれば案を返す。
#[tauri::command]
pub(crate) fn write_plot_draft(
    route: Option<String>,
    body: String,
    propose_only: bool,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::System),
        |workspace, _| {
            let draft = workspace
                .write_plot_draft(route.as_deref(), &body, propose_only, &task, &model)
                .map_err(|e| e.to_string())?;
            let provenance_problem = workspace.take_field_provenance_problem();
            match &draft {
                scn_workspace::workspace::PlotDraft::Written { file, .. } => {
                    let f = file.clone();
                    Ok(EditOutcome::disk((draft, provenance_problem), vec![f]))
                }
                scn_workspace::workspace::PlotDraft::Proposed { .. } => {
                    Ok(EditOutcome::unchanged((draft, provenance_problem)))
                }
            }
        },
    )?;
    let (draft, provenance_problem) = receipt.payload;
    json_response(&json!({
        "draft": draft,
        "provenance_problem": provenance_problem,
    }))
}

/// あらすじの案を採用する（人の操作。T4-37）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn adopt_plot_draft(
    route: Option<String>,
    file: Option<String>,
    seen: Option<String>,
    body: String,
    task: String,
    model: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::System),
        |workspace, _| {
            let written = workspace
                .adopt_plot_draft(
                    route.as_deref(),
                    file.as_deref(),
                    seen.as_deref(),
                    &body,
                    &task,
                    &model,
                )
                .map_err(|e| e.to_string())?;
            match &written {
                scn_workspace::workspace::SynopsisWritten::Saved { file, .. } => {
                    let f = file.clone();
                    Ok(EditOutcome::disk(written, vec![f]))
                }
                scn_workspace::workspace::SynopsisWritten::Conflict { .. } => {
                    Ok(EditOutcome::unchanged(written))
                }
            }
        },
    )?;
    json_response(&to_json(&receipt.payload, "あらすじ")?)
}

/// 要約のずれ（T3-10）：シーン要約（`.cache/summaries.json` の、本文の変わっていないもの）とメタ情報の summary が
/// 違うシーン。
#[tauri::command(async)]
pub(crate) fn summary_drift(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = state.core.read_session(None, |ws, _| {
        Ok((ws.project().clone(), ws.root().to_owned()))
    })?;
    let cache = ai::read_sources(&root).summaries;
    let payload = with_ir(&project, |ir| {
        // 章ごとの、要約を作り直すシーンの数（まとめて作り直すときに、送る回数として見せる）。
        let pending: BTreeMap<String, usize> = project
            .files
            .iter()
            .map(|f| {
                (
                    f.path.clone(),
                    ai::summaries_to_refresh(&project, ir, &cache, Some(&f.path)).len(),
                )
            })
            .collect();
        Ok(json!({
            "drift": to_json(&ai::summary_drift(&project, ir, &cache), "要約のずれ")?,
            "pending": pending,
        }))
    })?;
    json_response(&payload)
}

/// シーンのメタ情報の summary を書く（同期のずれの採用・比較／履歴からの要約採用。T3-10 / T6-09）：
/// `text` を今の本文にして summary の1行を書き換え、保存する。`cache_adopted_summary` が `true` のときは
/// 採用した新しい要約で `.cache/summaries.json` を更新する（比較・履歴採用時のキャッシュ不整合を防ぐ）。
/// それ以外（既存の同期ズレ採用）は、書く前の本文がキャッシュ済み要約の本文と同じならキャッシュのハッシュのみ書き直す。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn set_scene_summary(
    file: String,
    scene: String,
    summary: String,
    text: String,
    disk: Option<String>,
    cache_adopted_summary: Option<bool>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let core = &state.core;
    let receipt = thread::scope(|scope| {
        thread::Builder::new()
            .name("set-scene-summary".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                core.edit_session(
                    EditRequest::optional(
                        expected_session_id,
                        EditScope::Story {
                            file: Some(file.clone()),
                        },
                    ),
                    |workspace, generator| {
                        refuse_stale_ai_window_story_write(
                            &owner,
                            workspace,
                            &file,
                            disk.as_deref(),
                            Some(&text),
                        )?;
                        let prior_buffer = workspace.text(&file).map(str::to_owned);
                        if !workspace.set_buffer(&file, &text) {
                            return Err(format!("作品フォルダに無いファイルです：{file}"));
                        }
                        let root = workspace.root().to_owned();
                        let initial_summaries = ai::read_sources(&root).summaries;
                        // 書く前の本文で作った要約か（キャッシュの要約と、その本文のハッシュ）。
                        let fresh = ai::fresh_summary(
                            workspace.project(),
                            &analyze(workspace.project()),
                            &initial_summaries,
                            &scene,
                        );
                        let written = match workspace.set_scene_summary(
                            &file,
                            &scene,
                            &summary,
                            disk.as_deref(),
                            generator,
                        ) {
                            Ok(w) => w,
                            Err(e) => {
                                if let Some(prev) = prior_buffer {
                                    let _ = workspace.set_buffer(&file, &prev);
                                }
                                return Err(e.to_string());
                            }
                        };
                        if let Some(reason) = written.refused {
                            if let Some(prev) = prior_buffer {
                                let _ = workspace.set_buffer(&file, &prev);
                            }
                            return Ok(EditOutcome::unchanged((
                                None,
                                json!({ "kind": "refused", "reason": reason }),
                            )));
                        }
                        if let Some(deleted) = written.conflict {
                            if let Some(prev) = prior_buffer {
                                let _ = workspace.set_buffer(&file, &prev);
                            }
                            return Ok(EditOutcome::unchanged((
                                None,
                                json!({ "kind": "conflict", "deleted": deleted }),
                            )));
                        }
                        let Some(saved) = written.saved else {
                            if let Some(prev) = prior_buffer {
                                let _ = workspace.set_buffer(&file, &prev);
                            }
                            return Ok(EditOutcome::unchanged((
                                None,
                                json!({ "kind": "refused", "reason": "書けませんでした" }),
                            )));
                        };
                        let ir = analyze(workspace.project());
                        let cache_text = if cache_adopted_summary == Some(true) {
                            Some(
                                scn_lang::ideas::summary_line(&summary)
                                    .unwrap_or(summary.clone()),
                            )
                        } else {
                            fresh
                        };
                        let (prior_summary_cache, written_summary_cache, cache_problem) =
                            match (cache_text, ai::scene_source(workspace.project(), &ir, &scene))
                            {
                                (Some(cached), Some(source)) => {
                                    match ai::upsert_summary_with_prior(
                                        &root, &scene, source, &cached,
                                    ) {
                                        Ok((_, prior, written_entry)) => {
                                            (prior, Some(written_entry), None)
                                        }
                                        Err(e) => (None, None, Some(e)),
                                    }
                                }
                                _ => (
                                    None,
                                    None,
                                    Some(
                                        "要約を作った後に本文が変わっていたので、要約のキャッシュは書き直しません（要約を作り直します）"
                                            .to_owned(),
                                    ),
                                ),
                            };
                        let changes = vec![FileChange {
                            path: file.clone(),
                            before: Some(text.clone()),
                            after: Some(saved.text.clone()),
                        }];
                        Ok(EditOutcome::both(
                            (
                                Some(workspace.project().clone()),
                                json!({
                                    "kind": "saved",
                                    "text": saved.text,
                                    "changes": changes,
                                    "prior_summary_cache": prior_summary_cache,
                                    "written_summary_cache": written_summary_cache,
                                    "cache_problem": cache_problem,
                                }),
                            ),
                            vec![file.clone()],
                        ))
                    },
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "シーン要約の書き込みが途中で止まりました".to_owned())?
    })?;
    let (project_opt, mut payload) = receipt.payload;
    if let Some(project) = project_opt {
        let Analyzed {
            summary, checks, ..
        } = analyze_summary(&project, true, None)?;
        if let Value::Object(map) = &mut payload {
            map.insert("summary".to_owned(), summary);
            map.insert("checks".to_owned(), json!(checks));
        }
    }
    json_response(&payload)
}

/// シーン要約採用の Undo 時に `.cache/summaries.json` の 1 シーン分を安全に復元する（T6-09、D104）。
/// `expected_current` が指定された場合は、現在のキャッシュ値が採用時と一致するときのみ復元する（別処理で更新済みなら上書きしない）。
#[tauri::command]
pub(crate) fn restore_scene_summary_cache(
    scene: String,
    prior: Option<ai::CachedSummary>,
    expected_current: Option<ai::CachedSummary>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::required(expected_session_id, EditScope::System),
        |workspace, _| {
            let root = workspace.root().to_owned();
            let restored = match &expected_current {
                Some(expected) => {
                    ai::restore_summary_entry_if_matches(&root, &scene, expected, prior.clone())?.0
                }
                None => {
                    ai::restore_summary_entry(&root, &scene, prior.clone())?;
                    true
                }
            };
            if restored {
                Ok(EditOutcome::disk(
                    true,
                    vec![".cache/summaries.json".to_owned()],
                ))
            } else {
                Ok(EditOutcome::unchanged(false))
            }
        },
    )?;
    json_response(&json!({ "ok": true, "restored": receipt.payload }))
}

/// 章のシーンの要約をまとめて作り直す（同期。T3-10）：要約のキャッシュが無いか、本文が変わったシーンを本文の順に、
/// シーン要約のタスク（`task`）で要約してキャッシュに入れる。シーンごとに `ai-summarize-progress` で通知する。
/// クラウドの接続先では、`confirmed_cloud`（人が送信内容を確認した実行条件 `Connection::execution_signature`）に
/// 一致するトークンが要る（確認した後に接続先・モデル・思考量・トークン上限が変わっていれば拒否する。T4-1・D104）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ai_summarize(
    task: String,
    file: String,
    run: u64,
    confirmed_cloud: Vec<String>,
    expected_session_id: Option<u64>,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let owner = window.label().to_owned();
    let (cancel, _registered) = register_ai_run(&state, &owner, run)?;
    let (project, root) = state
        .core
        .read_session_required(expected_session_id, |ws, _| {
            Ok((ws.project().clone(), ws.root().to_owned()))
        })?;
    let settings_path = ai_settings_file(&app)?;
    let machine = read_machine_settings_strict_at(&settings_path)?;
    let definition = task_for(&project, &task, None, None)?;
    if definition.output != ai::TaskOutput::Summary {
        return Err(format!(
            "{} はシーン要約のタスクではありません",
            definition.name
        ));
    }
    let emitter = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let conn = task_connection(&project, &machine, &definition)?;
        if conn.cloud && !conn.allowed {
            return Err(ai::AiError::CloudNotAllowed(conn.name).to_string());
        }
        let expected_sig = conn.execution_signature();
        if conn.cloud && conn.confirm_before_send && !confirmed_cloud.contains(&expected_sig) {
            return Err(format!(
                "{} はクラウド（{}）へ送ります。送信内容を確認してから実行します",
                definition.name, conn.name
            ));
        }
        let key = key_for(&conn)?;
        thread::Builder::new()
            .name("ai-summarize".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn(move || {
                let ir = analyze(&project);
                let mut sources = ai::read_sources(&root);
                let targets =
                    ai::summaries_to_refresh(&project, &ir, &sources.summaries, Some(&file));
                let total = targets.len();
                // バッチ開始時に 1 回だけ固定プレフィックス可否を判定し、毎シーンの再計算とモード揺れを防ぐ（T6-01、D102）。
                let prefix_mode = if ai::can_use_fixed_prefix(
                    &project,
                    &ir,
                    &sources,
                    &definition,
                    conn.budget(),
                ) {
                    ai::PrefixMode::FixedPrefix
                } else {
                    ai::PrefixMode::Compact
                };
                let refresh_dynamic_summaries =
                    !definition.context.contains(&ai::ContextItem::SceneSummaries);
                let mut done = Vec::new();
                let mut problems = Vec::new();
                let mut stopped = None;
                for (i, scene) in targets.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        stopped = Some("取り消しました".to_owned());
                        break;
                    }
                    // 実行の途中で端末設定（クラウド許可・接続先・確認設定など）が変わっていれば止める（D093）。
                    let cur_machine = match read_machine_settings_strict_at(&settings_path) {
                        Ok(m) => m,
                        Err(e) => {
                            stopped = Some(e);
                            break;
                        }
                    };
                    let cur_conn = match task_connection(&project, &cur_machine, &definition) {
                        Ok(c) => c,
                        Err(e) => {
                            stopped = Some(e);
                            break;
                        }
                    };
                    if cur_conn.cloud && !cur_conn.allowed {
                        stopped = Some(ai::AiError::CloudNotAllowed(cur_conn.name).to_string());
                        break;
                    }
                    if cur_conn.cloud
                        && cur_conn.confirm_before_send
                        && !confirmed_cloud.contains(&cur_conn.execution_signature())
                    {
                        stopped = Some(format!(
                            "実行の途中でクラウドの送信前確認が有効になりました（{} · {}）。設定を確認してからやり直します",
                            cur_conn.name,
                            cur_conn.model_label()
                        ));
                        break;
                    }
                    if cur_conn.execution_signature() != expected_sig {
                        stopped = Some(format!(
                            "実行の途中で接続先・実行条件が変わりました（{} · {}）。設定を確認してからやり直します",
                            cur_conn.name,
                            cur_conn.model_label()
                        ));
                        break;
                    }
                    let _ = emitter.emit_to(
                        &owner,
                        "ai-summarize-progress",
                        json!({ "run": run, "scene": scene, "done": i, "total": total }),
                    );
                    // バッチ要約では `ai::run_task_with_options` と同じオプションでダイジェストを算出する（T6-01、D102）。
                    let assemble_opts =
                        ai::AssembleOptions::for_connection_batch(&conn, &definition, prefix_mode);
                    let assembled = ai::assemble_with_options(
                        &project,
                        &ir,
                        &sources,
                        &definition,
                        Some(scene),
                        conn.budget(),
                        assemble_opts,
                    );
                    let digest = ai::content_digest(&conn, &assembled);
                    match ai::run_task_with_options(
                        &project,
                        &ir,
                        &sources,
                        &definition,
                        Some(scene),
                        &conn,
                        key.as_deref(),
                        Some(&digest),
                        &ai::CallOptions::default(),
                        ai::RunOptions {
                            prefix_mode,
                            repair: ai::RepairPolicy::Once,
                            cache_prefix: true,
                            enforce_digest: false,
                        },
                        &cancel,
                        &mut |_| {},
                    ) {
                        Ok(outcome) if cancel.load(Ordering::Relaxed) => {
                            let _ = outcome;
                            stopped = Some("取り消しました".to_owned());
                            break;
                        }
                        Ok(outcome) => {
                            match (outcome.summary, ai::scene_source(&project, &ir, scene)) {
                                (Some(summary), Some(source)) => {
                                    match ai::upsert_summary(&root, scene, source, &summary) {
                                        Ok(updated) => {
                                            if refresh_dynamic_summaries {
                                                sources.summaries = updated;
                                            }
                                            done.push(scene.clone());
                                        }
                                        Err(e) => problems.push(format!("{scene}：{e}")),
                                    }
                                }
                                _ => problems.push(format!("{scene}：要約を読めませんでした")),
                            }
                        }
                        Err(ai::RunError::Ai(ai::AiError::Cancelled)) => {
                            stopped = Some("取り消しました".to_owned());
                            break;
                        }
                        Err(e) => problems.push(format!("{scene}：{e}")),
                    }
                }
                json!({ "done": done, "problems": problems, "stopped": stopped, "total": total })
            })
            .map_err(|e| format!("実行のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "要約の作り直しが途中で止まりました".to_owned())
    })
    .await
    .map_err(|e| format!("要約を作り直せません：{e}"))??;
    json_response(&result)
}
