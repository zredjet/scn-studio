//! 作品フォルダ・本文編集・フロー／プロット編集・名前変更・ファイル監視の Tauri コマンド。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use scn_app_core::dto::WorkspaceChangedEventDto;
use scn_core::assist::completion_data;
use scn_core::complete::{self, CompleteOptions, utf8_to_utf16};
use scn_core::flowedit::{FlowEdge, StubMeta, StubPlace};
use scn_core::graph::{Level, build_graph};
use scn_core::index::build_index;
use scn_core::layout::{Point, read_layout as read_layout_file};
use scn_core::merge::{Choice, merge_text};
use scn_core::navigate;
use scn_core::overview::build_overview;
use scn_core::preview;
use scn_core::relations::build_relation_graph;
use scn_core::rename::{self, RenameTarget};
use scn_core::route;
use scn_core::scaffold::create_project as scaffold_project;
use scn_core::workspace::{
    FileChange, PriorFieldProvenance, PriorLineProvenance, SaveOutcome, Workspace,
};
use scn_core::{analyze, analyze_with_chapters};
use serde_json::json;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::settings::{capture_settings_write, finish_settings_write};
use crate::state::{EditOutcome, EditRequest, EditScope};
use crate::{
    AI_WINDOW, ANALYZE_STACK_SIZE, Analyzed, AppState, analyze_summary, brackets, json_response,
    measuring, remember_recent, title_of, title_of_project, to_json, with_ir,
};

/// ファイルの監視の通知を、まとめて取り込むまで待つ時間。
const WATCH_DEBOUNCE: Duration = Duration::from_millis(150);

/// 作品フォルダを開き、本文と、表示に必要なデータと、検証の段階1の診断を返す。ファイルの監視を始め、
/// 最近開いたものに加える。フロントの型は `OpenedProject`。
#[tauri::command]
pub(crate) fn open_project(
    path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let root = PathBuf::from(&path);
    let workspace = Workspace::open(&root).map_err(|e| e.to_string())?;
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(workspace.project(), true, None)?;
    let title = title_of(&workspace);
    let files_json = workspace
        .project()
        .files
        .iter()
        .map(|f| json!({ "path": f.path, "text": f.text }))
        .collect::<Vec<_>>();
    let brackets_json = brackets(workspace.project());
    let editor_settings = workspace.project().settings.editor;
    let assist_data = completion_data(workspace.project());
    // 新監視を先に構築してから `watcher` ロック下で旧監視停止・作品切替・セッション公開・新監視登録を原子的に行う（T8-05 / D107）。
    let session_cell = Arc::new(AtomicU64::new(0));
    let watcher = watch(&app, &root, Arc::clone(&session_cell))?;
    let switched = state.swap_workspace_and_watcher(workspace, watcher, &session_cell)?;
    let session_id = switched.session_id;
    let opened = json!({
        "session_id": session_id,
        "disk_revision": switched.disk_revision,
        "root": root.display().to_string(),
        "title": title,
        "files": files_json,
        "brackets": brackets_json,
        "editor": editor_settings,
        "assist": assist_data,
        "summary": summary,
        "checks": checks,
    });
    if app.get_webview_window(AI_WINDOW).is_some() {
        let _ = app.emit_to(
            AI_WINDOW,
            "ai-project-changed",
            json!({
                "session_id": session_id,
                "root": root.display().to_string(),
            }),
        );
    }
    // プレビューの素材（`assets/` の中だけ）をアセットプロトコルで見せる（T1-11、D050）。前に開いた作品の
    // `assets/` は、開き直しても許したまま（このアプリを閉じるまで）。
    // 開いた後に `assets/` を作っても見せられるよう、無くても許す。
    let _ = app
        .asset_protocol_scope()
        .allow_directory(preview::assets_dir(&root), true);
    remember_recent(&app, &root, &title);
    json_response(&opened)
}

/// 新しい作品フォルダを作って（`scn new` と同じ。D044）、開く。
#[tauri::command]
pub(crate) fn create_project(
    path: String,
    title: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let root = PathBuf::from(&path);
    let title = title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
        root.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    scaffold_project(&root, &title).map_err(|e| e.to_string())?;
    open_project(path, app, state)
}

/// 保存していない編集中の本文で、プロジェクト全体を解析し直し、表示に必要なデータを返す。
/// 本文は状態に残すので、別のファイルを編集しても、それまでの編集は解析に含まれる。
/// `scene` があれば、そのシーンの情報（文脈パネル）も返す。
#[tauri::command]
pub(crate) fn parse_buffer(
    file: String,
    text: String,
    scene: Option<String>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let started = std::time::Instant::now();
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::BufferOnly),
        |workspace, _| {
            let changed = workspace.text(&file) != Some(text.as_str());
            // 本文として読むのは `story/` の下（下のフォルダも）の *.scn だけ（仕様書17節）。知らないファイルは受け付けない。
            if !workspace.set_buffer(&file, &text) {
                return Err(format!("作品フォルダに無いファイルです：{file}"));
            }
            let project = workspace.project().clone();
            if changed {
                Ok(EditOutcome::buffer(project, vec![file.clone()]))
            } else {
                Ok(EditOutcome::unchanged(project))
            }
        },
    )?;
    let Analyzed { summary, scene, .. } =
        analyze_summary(&receipt.payload, false, scene.as_deref())?;
    let response = json_response(&json!({ "summary": summary, "scene": scene }));
    if measuring() {
        eprintln!(
            "[scn-studio] parse_buffer のコアの側（解析とJSON）：{:.1}ミリ秒",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    response
}

/// 本文を保存する（D045：行IDの無い行に行IDを付ける）。書いた本文と、表示に必要なデータと、検証の段階1の診断を返す。
/// まだ取り込んでいない外部の変更があれば、書かずに衝突を返す。`disk` は、フロントが知っているディスクの内容
/// （コアが取り込んだ外部の変更の通知を、フロントがまだ受け取っていなければ、それとも違うので衝突になる）。
/// フロントの型は `SavedFile`。
#[tauri::command]
pub(crate) fn save_file(
    file: String,
    text: String,
    disk: Option<String>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    // 永続化が成功した瞬間に `disk_revision` を確定し、後続の `analyze_summary` 失敗と分離する（T8-05 / D107）。
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, generator| {
            let prior_buffer = workspace.text(&file).map(str::to_owned);
            let changed = prior_buffer.as_deref() != Some(text.as_str());
            if !workspace.set_buffer(&file, &text) {
                return Err(format!("作品フォルダに無いファイルです：{file}"));
            }
            let outcome = match workspace.save(&file, disk.as_deref(), generator) {
                Ok(out) => out,
                Err(e) => {
                    if let Some(prev) = prior_buffer {
                        let _ = workspace.set_buffer(&file, &prev);
                    }
                    return Err(e.to_string());
                }
            };
            match outcome {
                SaveOutcome::Saved(saved) => {
                    let buffer_changed = changed || saved.text != text;
                    let payload = (SaveOutcome::Saved(saved), Some(workspace.project().clone()));
                    if buffer_changed {
                        Ok(EditOutcome::both(payload, vec![file.clone()]))
                    } else {
                        Ok(EditOutcome::disk(payload, vec![file.clone()]))
                    }
                }
                SaveOutcome::Conflict { deleted } => {
                    let payload = (SaveOutcome::Conflict { deleted }, None);
                    if changed {
                        Ok(EditOutcome::buffer(payload, vec![file.clone()]))
                    } else {
                        Ok(EditOutcome::unchanged(payload))
                    }
                }
            }
        },
    )?;
    match receipt.payload {
        (SaveOutcome::Saved(saved), Some(project)) => {
            let Analyzed {
                summary, checks, ..
            } = analyze_summary(&project, true, None)?;
            json_response(&json!({
                "kind": "saved",
                "text": saved.text,
                "assigned": saved.assigned.len(),
                "provenance": saved.provenance,
                "provenance_problem": saved.provenance_problem,
                "summary": summary,
                "checks": checks,
            }))
        }
        (SaveOutcome::Conflict { deleted }, _) => {
            json_response(&json!({ "kind": "conflict", "deleted": deleted }))
        }
        _ => Err("保存の結果を確定できませんでした".to_owned()),
    }
}

/// 外部の変更と衝突したファイルを「読み込み直す」。外部で消されていれば `text` は null。
#[tauri::command]
pub(crate) fn reload_file(
    file: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::System),
        |workspace, _| {
            let text = workspace
                .reload_from_disk(&file)
                .map_err(|e| e.to_string())?;
            Ok(EditOutcome::both(
                (text, workspace.project().clone()),
                vec![file.clone()],
            ))
        },
    )?;
    let (text, project) = receipt.payload;
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&project, true, None)?;
    json_response(&json!({ "text": text, "summary": summary, "checks": checks }))
}

/// 外部の変更と衝突したファイルで「自分の変更を残す」。`text` は、エディタの今の本文。
/// ディスクの内容（外部の内容。消されていれば null）と、表示に必要なデータと、検証の段階1の診断を返す。
#[tauri::command]
pub(crate) fn keep_mine(
    file: String,
    text: String,
    base: Option<String>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, _| {
            // アプリが覚えていた元（通知の途中の競合）は、人が直し始めた元でもある（出自の記録。T3-4）。
            if let Some(base) = &base {
                workspace.remember_base(&file, base);
            }
            let disk = workspace
                .keep_mine(&file, &text)
                .map_err(|e| e.to_string())?;
            Ok(EditOutcome::buffer(
                (disk, workspace.project().clone()),
                vec![file.clone()],
            ))
        },
    )?;
    let (disk, project) = receipt.payload;
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&project, true, None)?;
    json_response(&json!({ "disk": disk, "summary": summary, "checks": checks }))
}

/// 外部の変更とのマージの結果（T2-7、D058）：まとまった部分と競合。`base` は、アプリが覚えている元
/// （通知の途中の競合のとき）。
#[tauri::command]
pub(crate) fn merge_view(
    file: String,
    base: Option<String>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let merge = state
        .core
        .read_session(expected_session_id, |workspace, _| {
            workspace
                .merge_view(&file, base.as_deref())
                .map_err(|e| e.to_string())
        })?;
    json_response(&to_json(&merge, "マージの結果")?)
}

/// マージを適用する（競合ごとに選んだもの）。`token` は見せたマージの見分けで、入力が変わっていれば拒否する。
/// マージした本文と、ディスクの内容（外部の内容）と、表示に必要なデータと、検証の段階1の診断を返す。
#[tauri::command]
pub(crate) fn apply_merge(
    file: String,
    base: Option<String>,
    choices: Vec<Choice>,
    token: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, _| {
            let applied = workspace
                .apply_merge(&file, base.as_deref(), &choices, &token)
                .map_err(|e| e.to_string())?;
            Ok(EditOutcome::buffer(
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
        "text": applied.text,
        "disk": applied.disk,
        "summary": summary,
        "checks": checks,
    }))
}

/// 設定ファイルのソース表示の3方向のマージ（行IDを見ない）。競合は `<<<<<<<` のマーカーで囲んだテキストにする。
#[tauri::command]
pub(crate) fn merge_source(base: String, mine: String, theirs: String) -> Result<Response, String> {
    let merge = merge_text(&base, &mine, &theirs);
    json_response(&json!({ "text": merge.with_markers(), "conflicts": merge.conflicts }))
}

/// シーンの情報（文脈パネル。カーソルが別のシーンへ移ったとき）。
#[tauri::command]
pub(crate) fn scene_info(scene: String, state: State<'_, AppState>) -> Result<Response, String> {
    let project = state
        .core
        .read_session(None, |ws, _| Ok(ws.project().clone()))?;
    let Analyzed { scene, .. } = analyze_summary(&project, false, Some(&scene))?;
    json_response(&json!({ "scene": scene }))
}

/// 構造グラフ（T1-9、D048）：粒度（`scene`・`chapter`・`route`）ごとのまとまりと辺（コアの `graph`）。
/// フローの画面を開いているときにだけ呼ぶ（入力のたびの解析には入れない。D042）。
#[tauri::command]
pub(crate) fn scene_graph(level: String, state: State<'_, AppState>) -> Result<Response, String> {
    let level = match level.as_str() {
        "scene" => Level::Scene,
        "chapter" => Level::Chapter,
        "route" => Level::Route,
        _ => return Err(format!("知らない粒度です：{level}")),
    };
    let project = state
        .core
        .read_session(None, |ws, _| Ok(ws.project().clone()))?;
    let graph = thread::scope(|scope| {
        thread::Builder::new()
            .name("graph".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(&project);
                let index = build_index(&project, &ir);
                to_json(&build_graph(&ir, &index, level), "構造グラフ")
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })?;
    json_response(&graph)
}

/// 俯瞰ダッシュボード（T5-13、D100）：章×キャラ出番マトリクス・伏線タイムライン・ルート別変数推移。
/// ロックを解放してから `spawn_blocking` ＋ 64 MiB スタックスレッドで計算し、非同期ワーカーを塞がない。
#[tauri::command]
pub(crate) async fn project_overview(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = state.core.read_session(None, |ws, _| {
        Ok((ws.project().clone(), ws.root().to_owned()))
    })?;
    let overview = tauri::async_runtime::spawn_blocking(move || {
        thread::Builder::new()
            .name("overview".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn(move || {
                let (ir, chapters) = analyze_with_chapters(&project);
                to_json(
                    &build_overview(&project, &ir, &chapters, Some(&root)),
                    "俯瞰データ",
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })
    .await
    .map_err(|e| format!("解析タスクが中断されました：{e}"))??;
    json_response(&overview)
}

/// キャラクター相関図（T5-14、D100）：キャラクターノード、`relationship`・参照・共演エッジ。
/// ロックを解放してから `spawn_blocking` ＋ 64 MiB スタックスレッドで計算し、非同期ワーカーを塞がない。
#[tauri::command]
pub(crate) async fn relation_graph(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = state.core.read_session(None, |ws, _| {
        Ok((ws.project().clone(), ws.root().to_owned()))
    })?;
    let graph = tauri::async_runtime::spawn_blocking(move || {
        thread::Builder::new()
            .name("relations".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn(move || {
                let ir = analyze(&project);
                let index = build_index(&project, &ir);
                to_json(
                    &build_relation_graph(&project, &ir, &index, &root),
                    "相関図",
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })
    .await
    .map_err(|e| format!("解析タスクが中断されました：{e}"))??;
    json_response(&graph)
}

/// フロー図の配置（`layout.json`）を読む。壊れていても止めず、読み取れた部分と、読み飛ばしたことを返す。
#[tauri::command]
pub(crate) fn read_layout(state: State<'_, AppState>) -> Result<Response, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    json_response(&to_json(&read_layout_file(&root), "配置")?)
}

/// フロー図・相関図の配置を書く。`positions` をその粒度の位置に重ねる。`replace` なら、その粒度の位置を
/// すべて捨ててから書く（自動整列）。ほかの粒度と、無いシーンを指す位置は残す（コアの `update_layout`）。
/// `expected_root` が渡され、現在開いている作品フォルダと一致しなければ古いプロジェクトからの遅延書込として無視する。
#[tauri::command]
pub(crate) fn write_layout(
    level: String,
    positions: BTreeMap<String, (f64, f64)>,
    replace: bool,
    expected_root: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let positions: BTreeMap<String, Point> = positions
        .into_iter()
        .map(|(id, (x, y))| (id, Point { x, y }))
        .collect();
    state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            if let Some(root) = &expected_root
                && workspace.root() != Path::new(root)
            {
                return Ok(EditOutcome::unchanged(()));
            }
            workspace
                .update_layout(&level, &positions, replace)
                .map_err(|e| e.to_string())?;
            Ok(EditOutcome::disk((), vec!["layout.json".to_owned()]))
        },
    )?;
    Ok(())
}

/// `story/` に章（空の `.scn`）を足す。
#[tauri::command]
pub(crate) fn add_chapter(name: String, state: State<'_, AppState>) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::System),
        |workspace, _| {
            let file = workspace.add_chapter(&name).map_err(|e| e.to_string())?;
            Ok(EditOutcome::disk(
                (file.clone(), workspace.project().clone()),
                vec![file],
            ))
        },
    )?;
    let (file, project) = receipt.payload;
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&project, true, None)?;
    json_response(&json!({ "file": file, "summary": summary, "checks": checks }))
}

// ---- フロー図からの編集（T2-9、D060） ----

/// 書き足した章と、表示に必要なデータと、検証の段階1の診断。
fn story_written_from(
    project: &scn_core::Project,
    written: &scn_core::workspace::StoryWritten,
) -> Result<Response, String> {
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(project, true, None)?;
    json_response(&json!({
        "file": written.file,
        "text": written.text,
        "summary": summary,
        "checks": checks,
    }))
}

/// スタブのシーンを足す（フロー図の「＋ スタブ」は章の末尾、プロット表示の挿入位置は前のカードの直後か先頭のカード
/// の直前。T4-34）。`ai_draft` は AI のカード案から足すとき（`status: ai-draft`。T4-38）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn add_stub(
    file: String,
    id: String,
    title: String,
    summary: Option<String>,
    route: Option<String>,
    place: Option<StubPlace>,
    ai_draft: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            None,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, _| {
            let before = workspace.text(&file).map(str::to_owned);
            let meta = StubMeta {
                summary: summary.as_deref(),
                route: route.as_deref(),
                ai_draft: ai_draft.unwrap_or(false),
            };
            let written = workspace
                .add_stub_with(&file, &id, &title, &meta, &place.unwrap_or_default())
                .map_err(|e| e.to_string())?;
            Ok(EditOutcome::both(
                (written, before, workspace.project().clone()),
                vec![file.clone()],
            ))
        },
    )?;
    let (written, before, project) = receipt.payload;
    story_changed_from(&project, &written, before)
}

/// 書き足した章と、取り消しに使う前と後（プロット表示。T4-35）。
fn story_changed_from(
    project: &scn_core::Project,
    written: &scn_core::workspace::StoryWritten,
    before: Option<String>,
) -> Result<Response, String> {
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(project, true, None)?;
    let changes = [FileChange {
        path: written.file.clone(),
        before,
        after: Some(written.text.clone()),
    }];
    json_response(&json!({
        "file": written.file,
        "text": written.text,
        "summary": summary,
        "checks": checks,
        "changes": changes,
    }))
}

/// プロット表示で動かした・消した・戻した章と、表示に必要なデータ（T4-35）。
fn plot_edited_from(
    project: &scn_core::Project,
    written: &[scn_core::workspace::StoryWritten],
    changes: &[FileChange],
    layout_removed: Option<scn_core::layout::Point>,
    memo: Option<&str>,
) -> Result<Response, String> {
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(project, true, None)?;
    json_response(&json!({
        "written": written,
        "summary": summary,
        "checks": checks,
        "changes": changes,
        "layout_removed": layout_removed,
        "memo": memo,
    }))
}

/// シーンを動かすときに見せるもの（書かない。T4-35）。`set_route` なら `route` に直す（`None` は消す）。
#[tauri::command]
pub(crate) fn move_scene_preview(
    scene: String,
    file: String,
    place: StubPlace,
    set_route: bool,
    route: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let preview = state.core.read_session(None, |workspace, _| {
        let route = set_route.then_some(route.as_deref());
        workspace
            .move_scene_preview(&scene, &file, &place, route)
            .map_err(|e| e.to_string())
    })?;
    json_response(&to_json(&preview, "動かす行")?)
}

/// シーンのブロックを動かす（プロット表示。章をまたいでもよい。T4-35）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn move_scene(
    scene: String,
    file: String,
    place: StubPlace,
    set_route: bool,
    route: Option<String>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let route_opt = set_route.then_some(route.as_deref());
    let core = &state.core;
    let receipt = thread::scope(|scope| {
        thread::Builder::new()
            .name("move-scene".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                core.edit_session(
                    EditRequest::optional(expected_session_id, EditScope::System),
                    |workspace, _| {
                        let preview = workspace
                            .move_scene_preview(&scene, &file, &place, route_opt)
                            .map_err(|e| e.to_string())?;
                        core.refuse_during_auto(workspace.root(), Some(&preview.removed.file))?;
                        core.refuse_during_auto(workspace.root(), Some(&preview.inserted.file))?;
                        let done = workspace
                            .move_scene(&scene, &file, &place, route_opt)
                            .map_err(|e| e.to_string())?;
                        let changed: Vec<String> =
                            done.written.iter().map(|w| w.file.clone()).collect();
                        Ok(EditOutcome::both(
                            (done, workspace.project().clone()),
                            changed,
                        ))
                    },
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "シーン移動が途中で止まりました".to_owned())?
    })?;
    let (done, project) = receipt.payload;
    plot_edited_from(
        &project,
        &done.written,
        &done.changes,
        done.layout_removed,
        None,
    )
}

/// スタブを消すときに見せるもの（書かない。T4-35）。
#[tauri::command]
pub(crate) fn delete_stub_preview(
    scene: String,
    keep_memo: bool,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let preview = state.core.read_session(None, |workspace, _| {
        workspace
            .delete_stub_preview(&scene, keep_memo)
            .map_err(|e| e.to_string())
    })?;
    json_response(&to_json(&preview, "消す行")?)
}

/// スタブを消す（プロット表示。メモに残せる。入ってくるジャンプは消さない。T4-35）。
#[tauri::command]
pub(crate) fn delete_stub(
    scene: String,
    keep_memo: bool,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let core = &state.core;
    let receipt = thread::scope(|scope| {
        thread::Builder::new()
            .name("delete-stub".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                core.edit_session(
                    EditRequest::optional(expected_session_id, EditScope::System),
                    |workspace, _| {
                        let preview = workspace
                            .delete_stub_preview(&scene, keep_memo)
                            .map_err(|e| e.to_string())?;
                        core.refuse_during_auto(workspace.root(), Some(&preview.removed.file))?;
                        let done = workspace
                            .delete_stub(&scene, keep_memo)
                            .map_err(|e| e.to_string())?;
                        let changed: Vec<String> =
                            done.written.iter().map(|w| w.file.clone()).collect();
                        Ok(EditOutcome::both(
                            (done, workspace.project().clone()),
                            changed,
                        ))
                    },
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "スタブ削除が途中で止まりました".to_owned())?
    })?;
    let (done, project) = receipt.payload;
    plot_edited_from(
        &project,
        &done.written,
        &done.changes,
        done.layout_removed,
        done.memo.as_deref(),
    )
}

/// プロット表示の操作を取り消す（書いた後のままなら前の内容に戻す。T4-35）。
/// 設定DBエントリ／企画書の取り消しは出自復元を伴う `restore_bible_files` を使う。
#[tauri::command]
pub(crate) fn restore_files(
    changes: Vec<FileChange>,
    prior_line_provenance: Option<Vec<PriorLineProvenance>>,
    prior_field_provenance: Option<Vec<PriorFieldProvenance>>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let prior_lines = prior_line_provenance.unwrap_or_default();
    let prior_fields = prior_field_provenance.unwrap_or_default();
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::System),
        |workspace, _| {
            for change in &changes {
                if workspace.text(&change.path).is_some() {
                    state
                        .core
                        .refuse_during_auto(workspace.root(), Some(&change.path))?;
                }
            }
            let written = workspace
                .restore_files_with_provenance(&changes, &prior_lines, &prior_fields)
                .map_err(|e| e.to_string())?;
            let paths: Vec<String> = changes.iter().map(|c| c.path.clone()).collect();
            let touched_story = !written.is_empty();
            let payload = (written, workspace.project().clone());
            if touched_story {
                Ok(EditOutcome::both(payload, paths))
            } else if paths.is_empty() {
                Ok(EditOutcome::unchanged(payload))
            } else {
                Ok(EditOutcome::disk(payload, paths))
            }
        },
    )?;
    let (written, project) = receipt.payload;
    plot_edited_from(&project, &written, &[], None, None)
}

/// シーンのカードの題名と要約を直す（プロット表示。見出しの題名と summary の行だけ。T4-34）。
#[tauri::command]
pub(crate) fn edit_scene_card(
    file: String,
    scene: String,
    title: Option<String>,
    summary: Option<String>,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, _| {
            let before = workspace.text(&file).map(str::to_owned);
            let written = workspace
                .edit_scene_card(&file, &scene, title.as_deref(), summary.as_deref())
                .map_err(|e| e.to_string())?;
            Ok(EditOutcome::both(
                (written, before, workspace.project().clone()),
                vec![file.clone()],
            ))
        },
    )?;
    let (written, before, project) = receipt.payload;
    story_changed_from(&project, &written, before)
}

/// 章ごとの検索の範囲（本文と行ID。作品全体の検索の「本文だけ」と執筆表示。保存していない本文も。バイト位置。T4-22）。
#[tauri::command]
pub(crate) fn story_search_ranges(state: State<'_, AppState>) -> Result<Response, String> {
    let ranges = state.core.read_session(None, |workspace, _| {
        Ok(scn_core::search::story_search_ranges(workspace.project()))
    })?;
    json_response(&to_json(&ranges, "検索の範囲")?)
}

/// スタブを足すときに書き込む行（書かない。足せなければ誤りの文。T4-20）。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn stub_preview(
    file: String,
    id: String,
    title: String,
    summary: Option<String>,
    route: Option<String>,
    place: Option<StubPlace>,
    ai_draft: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let preview = state.core.read_session(None, |workspace, _| {
        let meta = StubMeta {
            summary: summary.as_deref(),
            route: route.as_deref(),
            ai_draft: ai_draft.unwrap_or(false),
        };
        workspace
            .stub_preview_with(&file, &id, &title, &meta, &place.unwrap_or_default())
            .map_err(|e| e.to_string())
    })?;
    json_response(&to_json(&preview, "書き込む行")?)
}

/// 辺を足すときに書き込む行（書かない。足せなければ誤りの文。T4-20）。
#[tauri::command]
pub(crate) fn flow_edge_preview(
    edge: FlowEdge,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let preview = state.core.read_session(None, |workspace, _| {
        workspace.edge_preview(&edge).map_err(|e| e.to_string())
    })?;
    json_response(&to_json(&preview, "書き込む行")?)
}

/// フロー図で引いた辺を、本文に書き足す（ジャンプか選択肢）。
#[tauri::command]
pub(crate) fn add_flow_edge(
    edge: FlowEdge,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(None, EditScope::AllStory),
        |workspace, _| {
            let written = workspace.add_edge(&edge).map_err(|e| e.to_string())?;
            let path = written.file.clone();
            Ok(EditOutcome::both(
                (written, workspace.project().clone()),
                vec![path],
            ))
        },
    )?;
    let (written, project) = receipt.payload;
    story_written_from(&project, &written)
}

// ---- 名前の変更と章（T2-8、D059） ----

/// カーソル位置（バイト位置）の、名前を変えられるもの（F2）。無ければ null。
#[tauri::command]
pub(crate) fn symbol_at(
    file: String,
    offset: usize,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let sym = state.core.read_session(None, |workspace, _| {
        Ok(rename::symbol_at(workspace.project(), &file, offset))
    })?;
    json_response(&to_json(&sym, "名前")?)
}

/// エディタの現在行に対する補完候補（`scn-core::complete::complete_line` へ一本化。T5-02、X11）。
/// 現在行のカーソル前後文字列だけを受け取り、UTF-16 単位の置換開始位置・カーソル位置へ変換して返す。
#[tauri::command]
pub(crate) fn editor_complete(
    before: String,
    after: String,
    scenes: Vec<(String, String)>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let items = state.core.read_session(None, |workspace, _| {
        let project = workspace.project();
        let scene_refs: Vec<(&str, &str)> = scenes
            .iter()
            .map(|(id, title)| (id.as_str(), title.as_str()))
            .collect();
        Ok(complete::complete_line(
            project,
            &scene_refs,
            &before,
            &after,
            0,
            CompleteOptions {
                allow_create_stub: true,
            },
        ))
    })?;
    let payload: Vec<_> = items
        .into_iter()
        .map(|item| {
            let replace_from_utf16 = utf8_to_utf16(&before, item.span.start);
            let cursor_utf16 = item.cursor.map(|b| utf8_to_utf16(&item.insert, b));
            json!({
                "label": item.label,
                "detail": item.detail,
                "kind": item.kind,
                "replace_from_utf16": replace_from_utf16,
                "insert": item.insert,
                "cursor_utf16": cursor_utf16,
                "action": item.action,
            })
        })
        .collect();
    json_response(&json!(payload))
}

/// エディタの定義へ移動（F12・Mod-クリック、`scn-core::navigate` へ一本化。T5-02、X11）。
/// 未保存の編集を含む現在章のテキストと UTF-8 バイト位置（`PositionMap.utf16ToByte` で変換済み）を受け取り、型付き定義先を返す。
#[tauri::command]
pub(crate) fn editor_definition(
    file: String,
    text: String,
    offset: usize,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut project = state
        .core
        .read_session(None, |ws, _| Ok(ws.project().clone()))?;
    let Some(slot) = project.files.iter_mut().find(|f| f.path == file) else {
        return json_response(&serde_json::Value::Null);
    };
    slot.text = text.clone();
    let target = with_ir(&project, |ir| {
        to_json(
            &navigate::definition_target_in_source(&project, ir, &text, offset),
            "定義先",
        )
    })?;
    json_response(&target)
}

/// エディタのホバー辞書（T5-09、D099）：未保存の編集を含む現在章テキストと UTF-8 バイト位置を受け取り、
/// キャラクター・変数・シーン・設定DBエントリの構造化ホバー情報を返す。
/// シーン参照以外では全章 IR 解析を省略し、非同期スレッドプール上で実行して UI スレッドを塞がない。
#[tauri::command(async)]
pub(crate) fn editor_hover(
    file: String,
    text: String,
    offset: usize,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut project = state
        .core
        .read_session(None, |ws, _| Ok(ws.project().clone()))?;
    let Some(slot) = project.files.iter_mut().find(|f| f.path == file) else {
        return json_response(&serde_json::Value::Null);
    };
    slot.text = text.clone();
    let info = if navigate::hover_needs_ir(&project, &text, offset) {
        with_ir(&project, |ir| {
            to_json(
                &navigate::hover_info_in_source_opt(&project, Some(ir), &text, offset),
                "ホバー情報",
            )
        })?
    } else {
        to_json(
            &navigate::hover_info_in_source_opt(&project, None, &text, offset),
            "ホバー情報",
        )?
    };
    json_response(&info)
}

/// 名前の変更の見積もり（変わる本文の数と、ファイル）。名前が正しくなければ誤りの文。
#[tauri::command]
pub(crate) fn rename_preview(
    target: RenameTarget,
    new: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let plan = state.core.read_session(None, |workspace, _| {
        rename::plan_rename(workspace.project(), workspace.root(), &target, &new)
    })?;
    let story: Vec<&str> = plan.story.iter().map(|c| c.file.as_str()).collect();
    // 変わる場所（ファイルごとの行と数。T4-20）。
    let places: Vec<_> = plan
        .story
        .iter()
        .map(|c| json!({ "file": c.file, "lines": c.lines, "edits": c.edits.len() }))
        .collect();
    let settings: Vec<&str> = plan.settings.iter().map(|c| c.file.as_str()).collect();
    json_response(&json!({
        "story_edits": plan.story_edits,
        "story": story,
        "places": places,
        "settings": settings,
        "moves": plan.moves,
        "notes": plan.notes,
    }))
}

/// 名前を変える。変わる本文のファイル（保存していない変更ごと書く）と、設定を書いた後と同じものを返す。
#[tauri::command]
pub(crate) fn apply_rename(
    target: RenameTarget,
    new: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::AllStory),
        |workspace, _| {
            let renamed = workspace.rename(&target, &new).map_err(|e| e.to_string())?;
            let changed: Vec<String> = renamed.story.iter().map(|s| s.file.clone()).collect();
            let payload = capture_settings_write(workspace, to_json(&renamed, "名前の変更")?);
            Ok(EditOutcome::both(payload, changed))
        },
    )?;
    finish_settings_write(receipt.payload)
}

/// 章のファイル名を変える。
#[tauri::command]
pub(crate) fn rename_chapter(
    file: String,
    name: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(expected_session_id, EditScope::AllStory),
        |workspace, _| {
            let to = workspace
                .rename_chapter(&file, &name)
                .map_err(|e| e.to_string())?;
            Ok(EditOutcome::both(
                (to.clone(), workspace.project().clone()),
                vec![file.clone(), to],
            ))
        },
    )?;
    let (to, project) = receipt.payload;
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&project, true, None)?;
    json_response(&json!({ "file": to, "summary": summary, "checks": checks }))
}

/// 章を消す。
#[tauri::command]
pub(crate) fn delete_chapter(
    file: String,
    expected_session_id: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let receipt = state.core.edit_session(
        EditRequest::optional(
            expected_session_id,
            EditScope::Story {
                file: Some(file.clone()),
            },
        ),
        |workspace, _| {
            workspace.delete_chapter(&file).map_err(|e| e.to_string())?;
            Ok(EditOutcome::both(
                workspace.project().clone(),
                vec![file.clone()],
            ))
        },
    )?;
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&receipt.payload, true, None)?;
    json_response(&json!({ "summary": summary, "checks": checks }))
}

/// 共通とルートごとの文字数と、読み終えるまでの目安（ステータスバー）。
#[tauri::command]
pub(crate) fn route_stats(state: State<'_, AppState>) -> Result<Response, String> {
    let project = state
        .core
        .read_session(None, |ws, _| Ok(ws.project().clone()))?;
    let stats = with_ir(&project, |ir| {
        to_json(&route::route_stats(&project, ir), "ルートの文字数")
    })?;
    json_response(&stats)
}

/// 指定ファイルの履歴一覧（Git コミット＋設定DBの退避スナップショット。T5-11、D099）。
#[tauri::command(async)]
pub(crate) fn file_history(
    path: String,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    let history = scn_core::history::list_file_history(&root, &path, limit.unwrap_or(40))?;
    json_response(&to_json(&history, "ファイル履歴")?)
}

/// 本文ファイルの過去コミットと現在エディタ本文のハンク差分を返す（T5-11、D099）。
#[tauri::command(async)]
pub(crate) fn history_story_diff(
    path: String,
    rev: String,
    current_text: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let root = state
        .core
        .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
    let source = scn_core::history::HistorySourceRef::Git { hash: rev };
    let old_text = scn_core::history::read_history_source(&root, &path, &source)?;
    let hunks = scn_core::history::diff_line_hunks(&old_text, &current_text, 2);
    json_response(&json!({
        "old_text": old_text,
        "hunks": hunks,
    }))
}

/// ファイルの監視を始める。通知は少し待ってまとめ、監視対象 `session_cell` のセッション ID 付きでコアへ取り込み、
/// 変わったものがあれば `workspace-changed` をフロントへ送る（古いセッション・未公開 `0` の通知は副作用ゼロで破棄する）。
fn watch(
    app: &AppHandle,
    root: &Path,
    session_cell: Arc<AtomicU64>,
) -> Result<RecommendedWatcher, String> {
    let (tx, rx) = mpsc::channel::<notify::Result<notify::Event>>();
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = tx.send(event);
    })
    .map_err(|e| format!("ファイルの監視を始められません：{e}"))?;
    watcher
        .watch(root, RecursiveMode::Recursive)
        .map_err(|e| format!("ファイルの監視を始められません：{e}"))?;
    let app = app.clone();
    thread::Builder::new()
        .name("watch".into())
        .spawn(move || {
            // 監視が捨てられると送り手も捨てられ、受け取りが終わって、このスレッドも終わる。
            while let Ok(first) = rx.recv() {
                let mut paths = BTreeSet::new();
                let mut add = |event: notify::Result<notify::Event>| {
                    if let Ok(event) = event {
                        paths.extend(event.paths);
                    }
                };
                add(first);
                loop {
                    match rx.recv_timeout(WATCH_DEBOUNCE) {
                        Ok(event) => add(event),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                let watched_session_id = session_cell.load(Ordering::Acquire);
                if watched_session_id == 0 {
                    continue;
                }
                if let Err(e) = take_changes(&app, watched_session_id, &paths) {
                    let state = app.state::<AppState>();
                    if state.core.current_session_id() == watched_session_id {
                        let _ = app.emit("workspace-error", e);
                    }
                }
            }
        })
        .map_err(|e| format!("ファイルの監視を始められません：{e}"))?;
    Ok(watcher)
}

/// 外部の変更を取り込み、変わったものがあればフロントへ通知する（セッション ID・単調 `disk_revision` 付き）。
fn take_changes(
    app: &AppHandle,
    watched_session_id: u64,
    paths: &BTreeSet<PathBuf>,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let path_list: Vec<PathBuf> = paths.iter().cloned().collect();
    let Some(batch) = state
        .core
        .apply_external_changes(watched_session_id, &path_list)?
    else {
        return Ok(());
    };
    let Analyzed {
        summary, checks, ..
    } = analyze_summary(&batch.project, true, None)?;
    // 解析中に別作品へ切り替わっていれば古いセッションのイベント送出を止める。
    if state.core.current_session_id() != batch.session_id {
        return Ok(());
    }
    let payload = WorkspaceChangedEventDto {
        session_id: batch.session_id,
        disk_revision: batch.disk_revision,
        changes: to_json(&batch.changes, "外部変更")?,
        brackets: brackets(&batch.project),
        title: title_of_project(&batch.project, &batch.root),
        editor: to_json(&batch.project.settings.editor, "エディタ設定")?,
        assist: to_json(&completion_data(&batch.project), "補完データ")?,
        summary,
        checks: checks.unwrap_or_else(|| serde_json::Value::Array(Vec::new())),
    };
    app.emit("workspace-changed", payload)
        .map_err(|e| format!("画面に通知できません：{e}"))
}
