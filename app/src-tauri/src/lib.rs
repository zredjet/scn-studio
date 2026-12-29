//! scn-studio のデスクトップアプリ（Tauri）。
//!
//! コマンドは薄く保ち、処理は scn-core に置く（`.claude/rules/rust.md`）。開いている作品フォルダは
//! コアの `Workspace` が持ち、ファイルを読み書きするのはコアだけにする。フロントには任意のパスを読ませない。
//!
//! 入力が止まるたびに渡すのは、表示に要る分（診断、シーンの一覧、辺）だけにする（D042）。命令列（IR全体）は
//! 渡さない（プレビューの画面を開いているときだけ `preview_data` で渡す）。検証の段階1は、開いたとき・保存したとき・外部の変更を取り込んだときに行う。

mod ai;
mod ai_auto;
mod export;
mod settings;
mod story;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use notify::RecommendedWatcher;
use scn_core::assist::{self, scene_chars, scene_options};
use scn_core::check::{check, overflow};
use scn_core::index::build_index;
use scn_core::ir::{Edge, IrDiagnostic, IrMeta};
use scn_core::line_id::LineIdGenerator;
use scn_core::workspace::Workspace;
use scn_core::{ChapterTitle, Project, Span, analyze, analyze_with_chapters};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};

/// 解析を走らせるスレッドのスタックの大きさ。ブロックの入れ子が深い本文でもあふれないよう、
/// メインスレッド（Windowsでは1MB）より大きくする。
pub(crate) const ANALYZE_STACK_SIZE: usize = 64 * 1024 * 1024;

/// プレビューの別ウィンドウのラベル。
pub(crate) const PREVIEW_WINDOW: &str = "preview";

/// 最近開いた作品フォルダを覚える数。
const RECENT_LIMIT: usize = 10;

/// シーンの一覧の1つ（IRのシーンから命令列を除いたもの）。
#[derive(Serialize)]
struct SceneSummary<'a> {
    id: &'a str,
    title: &'a str,
    pub(crate) file: &'a str,
    span: Span,
    meta: &'a IrMeta,
    is_stub: bool,
    /// 表示する文字の数（D047）。
    chars: usize,
    /// 選択肢の数（プロット表示のカード。T4-34）。
    choices: usize,
}

/// 表示に要る分（D042）。フロントの型は `app/src/core/types.ts` の `Summary`。
#[derive(Serialize)]
struct Summary<'a> {
    start_scene: Option<&'a str>,
    scenes: Vec<SceneSummary<'a>>,
    /// 章ごとの見出し（本文の画面のシーン一覧。T4-18）。
    chapters: &'a [ChapterTitle],
    edges: &'a [Edge],
    /// 解析の診断と、はみ出し（W203）。はみ出しは書いている最中に波線を引くため、入力が止まるたびに出す（D047）。
    diagnostics: Vec<&'a IrDiagnostic>,
}

/// 解析の結果（JSONにしたもの）。
pub(crate) struct Analyzed {
    pub(crate) summary: Value,
    /// 検証の段階1の診断（はみ出しは `summary` に入れるので除く）。
    pub(crate) checks: Option<Value>,
    /// 頼まれたシーンの情報（文脈パネル）。
    pub(crate) scene: Option<Value>,
}

pub(crate) fn to_json<T: Serialize>(value: &T, what: &str) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| format!("{what}をJSONにできません：{e}"))
}

/// 大きなスタックのスレッドで解析し、表示に要る分と、`with_checks` なら検証の段階1の診断と、
/// `scene` があればそのシーンの情報を返す。
///
/// 入れ子の深いIRは、作るのも、索引を作るのも、捨てるのも深く再帰する。IRはこのスレッドの中で捨て、
/// 外へは平らな値だけを返す。
pub(crate) fn analyze_summary(
    project: &Project,
    with_checks: bool,
    scene: Option<&str>,
) -> Result<Analyzed, String> {
    thread::scope(|scope| {
        thread::Builder::new()
            .name("analyze".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let (ir, chapters) = analyze_with_chapters(project);
                let overflow = overflow(project, &ir);
                let summary = to_json(
                    &Summary {
                        start_scene: ir.start_scene.as_deref(),
                        chapters: &chapters,
                        scenes: ir
                            .scenes
                            .iter()
                            .map(|s| SceneSummary {
                                id: &s.id,
                                title: &s.title,
                                file: &s.file,
                                span: s.span,
                                meta: &s.meta,
                                is_stub: s.is_stub,
                                chars: scene_chars(&s.ops),
                                choices: scene_options(&s.ops),
                            })
                            .collect(),
                        edges: &ir.edges,
                        diagnostics: ir.diagnostics.iter().chain(&overflow).collect(),
                    },
                    "解析の結果",
                )?;
                let index = (with_checks || scene.is_some()).then(|| build_index(project, &ir));
                let checks = match (&index, with_checks) {
                    (Some(index), true) => {
                        let checks: Vec<_> = check(project, &ir, index)
                            .into_iter()
                            .filter(|d| d.code != "W203")
                            .collect();
                        Some(to_json(&checks, "検証の結果")?)
                    }
                    _ => None,
                };
                let scene = match (&index, scene) {
                    (Some(index), Some(id)) => {
                        // アウトライン（シーン一覧。T4-18、U14）を添える。
                        let mut info =
                            to_json(&assist::scene_info(project, index, id), "シーンの情報")?;
                        info["outline"] = to_json(&assist::scene_outline(&ir, id), "アウトライン")?;
                        Some(info)
                    }
                    _ => None,
                };
                Ok(Analyzed {
                    summary,
                    checks,
                    scene,
                })
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })
}

/// 開いている作品フォルダ。
#[derive(Default)]
pub(crate) struct AppState {
    pub(crate) workspace: Mutex<Option<Workspace>>,
    /// ファイルの監視。作品フォルダを開き直すと、前の監視を止める（捨てる）。
    pub(crate) watcher: Mutex<Option<RecommendedWatcher>>,
    pub(crate) generator: Mutex<Option<LineIdGenerator>>,
    /// プレビューのウィンドウを開いたときに渡す、再生の頼み（ウィンドウが読み込みを終えてから受け取る）。
    pub(crate) preview_request: Mutex<Option<Value>>,
    /// 「接続を試す」の取り消し（T3-5）。
    pub(crate) ai_cancel: Mutex<AiCancel>,
    /// 端末の AI 設定（`ai.toml`）の読み書きを直列化するロック（D093）。
    pub(crate) ai_settings_lock: Mutex<()>,
    /// 走っている自律の実行（T3-9）。1つだけ。
    pub(crate) auto: Mutex<Option<AutoTarget>>,
}

/// 走っている自律の実行の書き込み先。
#[derive(Clone)]
pub(crate) struct AutoTarget {
    pub(crate) root: PathBuf,
    pub(crate) file: String,
    /// Git のブランチで書いている（作業ツリーが AI のブランチなので、本文を保存しない）。
    pub(crate) branch: bool,
    /// 企画と設定の段がある（企画書と設定DBも書くので、人の書き換えを止める。T4-6）。
    pub(crate) settings: bool,
}

/// 企画と設定の段のある自律の実行中に、企画書と設定DBのエントリを書き換える操作を止める（T4-6）。`path` が
/// アイデアメモなら止めない（段はメモを書かない）。
pub(crate) fn refuse_settings_during_auto(
    state: &AppState,
    root: &Path,
    path: Option<&str>,
) -> Result<(), String> {
    // アイデアメモも項目の記録を持てるが（T4-29）、段はメモを書かないので止めない。
    if path.is_some_and(|p| {
        scn_core::ideas::is_idea_path(p) || !scn_core::provenance::is_field_file(p)
    }) {
        return Ok(());
    }
    let auto = locked(&state.auto)?;
    if auto.as_ref().is_some_and(|t| t.root == root && t.settings) {
        return Err(
            "自律で実行しています（企画書と設定DBにも書いています）。終わってから書き換えます"
                .to_owned(),
        );
    }
    Ok(())
}

/// 自律の実行中に、本文を書き換える操作を止める（T3-9）。`file` は書き換える章（`None` は、どの章も書き換えうる
/// 操作）。ブランチで実行している間は、どの章も書き換えない。
pub(crate) fn refuse_during_auto(
    state: &AppState,
    root: &Path,
    file: Option<&str>,
) -> Result<(), String> {
    let auto = locked(&state.auto)?;
    let Some(target) = auto.as_ref().filter(|t| t.root == root) else {
        return Ok(());
    };
    if target.branch {
        return Err(
            "自律で実行しています（Git のブランチに書いています）。終わってから保存します"
                .to_owned(),
        );
    }
    match file {
        Some(f) if f != target.file => Ok(()),
        _ => Err(format!(
            "自律で実行しています（{} に書いています）。終わってから保存します",
            target.file
        )),
    }
}

/// 走っている自律の実行の登録。外れるときに消す。
pub(crate) struct AutoGuard<'a> {
    pub(crate) state: &'a AppState,
}

impl Drop for AutoGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut auto) = self.state.auto.lock() {
            *auto = None;
        }
    }
}

/// 「接続を試す」の取り消し。画面が付けた回の番号で照らす（取り消しと次の回の頼みが前後して届いても、
/// 違う回を止めない。始まる前に届いた取り消しも覚えておく）。
#[derive(Default)]
pub(crate) struct AiCancel {
    /// 走っている回と、その取り消しの旗。
    pub(crate) running: Vec<(u64, Arc<AtomicBool>)>,
    /// 始まる前に取り消された回（新しいものを数件だけ）。
    pub(crate) early: Vec<u64>,
}

/// 走っている回の登録。外れるときに消す。
pub(crate) struct AiRunGuard<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) run: u64,
}

impl Drop for AiRunGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut cancel) = self.state.ai_cancel.lock() {
            cancel.running.retain(|(r, _)| *r != self.run);
        }
    }
}

pub(crate) fn locked<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, String> {
    mutex.lock().map_err(|_| "状態を読めません".to_owned())
}

/// 台詞の括弧（`project.toml` の `[dialogue.brackets]`）。ハイライトに使う。
pub(crate) fn brackets(project: &Project) -> Value {
    project
        .settings
        .brackets
        .iter()
        .map(|b| json!({ "open": b.open.to_string(), "close": b.close.to_string() }))
        .collect()
}

pub(crate) fn title_of(workspace: &Workspace) -> String {
    workspace
        .project()
        .settings
        .title
        .clone()
        .unwrap_or_else(|| {
            workspace
                .root()
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

pub(crate) fn json_response(value: &Value) -> Result<Response, String> {
    serde_json::to_string(value)
        .map(Response::new)
        .map_err(|e| format!("JSONにできません：{e}"))
}

pub(crate) fn open_workspace<'a>(
    guard: &'a mut MutexGuard<'_, Option<Workspace>>,
) -> Result<&'a mut Workspace, String> {
    guard
        .as_mut()
        .ok_or_else(|| "作品フォルダが開かれていません".to_owned())
}

/// 書き出しと通読の IR。`ai_drafts` が偽なら、AI下書きのシーンの台詞と地の文を省く（T3-9、D070）。
pub(crate) fn export_ir(project: &Project, ai_drafts: bool) -> scn_core::Ir {
    let ir = analyze(project);
    if ai_drafts {
        ir
    } else {
        scn_core::ai::without_ai_drafts(&ir)
    }
}

/// 大きなスタックのスレッドで解析して、`f` に渡す。
pub(crate) fn with_ir<T: Send>(
    project: &Project,
    f: impl FnOnce(&scn_core::Ir) -> Result<T, String> + Send,
) -> Result<T, String> {
    with_export_ir(project, true, f)
}

/// [`with_ir`] で、AI下書きを含めるかを選ぶ（T3-9）。
pub(crate) fn with_export_ir<T: Send>(
    project: &Project,
    ai_drafts: bool,
    f: impl FnOnce(&scn_core::Ir) -> Result<T, String> + Send,
) -> Result<T, String> {
    thread::scope(|scope| {
        thread::Builder::new()
            .name("route".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || f(&export_ir(project, ai_drafts)))
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })
}

/// 大きなスタックのスレッドで解析して索引を作り、`f` に渡す（IRはこのスレッドの中で捨てる）。
pub(crate) fn with_index<T: Send>(
    project: &Project,
    f: impl FnOnce(&scn_core::Ir, &scn_core::index::Index) -> Result<T, String> + Send,
) -> Result<T, String> {
    thread::scope(|scope| {
        thread::Builder::new()
            .name("index".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(project);
                let index = build_index(project, &ir);
                f(&ir, &index)
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })
}

// ---- 最近開いた作品フォルダ ----

/// 最近開いた作品フォルダ（アプリの設定のフォルダの `recent.json`）。作品フォルダの中には書かない。
#[derive(Serialize, Deserialize, Clone)]
struct RecentProject {
    path: String,
    title: String,
}

fn recent_file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("recent.json"))
}

fn read_recent(app: &AppHandle) -> Vec<RecentProject> {
    recent_file(app)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// 最近開いたものの先頭に加える。書けなくても、開くのは止めない。
pub(crate) fn remember_recent(app: &AppHandle, root: &Path, title: &str) {
    let Some(file) = recent_file(app) else {
        return;
    };
    let path = std::fs::canonicalize(root)
        .unwrap_or_else(|_| root.to_owned())
        .display()
        .to_string();
    let mut list = read_recent(app);
    list.retain(|r| r.path != path);
    list.insert(
        0,
        RecentProject {
            path,
            title: title.to_owned(),
        },
    );
    list.truncate(RECENT_LIMIT);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&list) {
        let _ = std::fs::write(file, text);
    }
}

/// 最近開いた作品フォルダ（新しい順）。
#[tauri::command]
fn recent_projects(app: AppHandle) -> Vec<RecentProject> {
    read_recent(&app)
}

// ---- ファイルごとの表示 ----

/// 表示の名前（フロントの `ViewMode`）。
const VIEW_MODES: [&str; 2] = ["writing", "source"];

/// ファイルごとの表示（執筆表示かソース表示か）。アプリの設定のフォルダの `view-modes.json` に、
/// 作品フォルダの実際のパスごとに覚える。作品フォルダには書かない（D046）。
type ViewModes = BTreeMap<String, BTreeMap<String, String>>;

fn view_modes_file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("view-modes.json"))
}

fn read_view_modes(app: &AppHandle) -> ViewModes {
    view_modes_file(app)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// 開いている作品フォルダの、覚えるときの名前（実際のパス）。
fn project_key(workspace: &Workspace) -> String {
    std::fs::canonicalize(workspace.root())
        .unwrap_or_else(|_| workspace.root().to_owned())
        .display()
        .to_string()
}

/// 開いている作品フォルダの、ファイルごとの表示。覚えていないファイルは含めない（フロントで執筆表示にする）。
#[tauri::command]
fn view_modes(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BTreeMap<String, String>, String> {
    let mut guard = locked(&state.workspace)?;
    let key = project_key(open_workspace(&mut guard)?);
    Ok(read_view_modes(&app).remove(&key).unwrap_or_default())
}

/// ファイルの表示を覚える。書けなくても、表示の切り替えは止めない（エラーは返す）。
#[tauri::command]
fn set_view_mode(
    file: String,
    mode: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if !VIEW_MODES.contains(&mode.as_str()) {
        return Err(format!("知らない表示です：{mode}"));
    }
    let key = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        if workspace.text(&file).is_none() {
            return Err(format!("作品フォルダに無いファイルです：{file}"));
        }
        project_key(workspace)
    };
    let Some(path) = view_modes_file(&app) else {
        return Err("アプリの設定のフォルダが分かりません".to_owned());
    };
    let mut all = read_view_modes(&app);
    all.entry(key).or_default().insert(file, mode);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{} に書けません：{e}", path.display()))
}

// ---- 開発用 ----

/// 受け渡しの時間を測っているか（環境変数 `SCN_MEASURE_IPC`。D045）。
pub(crate) fn measuring() -> bool {
    std::env::var_os("SCN_MEASURE_IPC").is_some()
}

/// 開発用の設定。
/// - `project`：起動時に開く作品フォルダ。環境変数 `SCN_DEV_PROJECT`。無ければ、デバッグビルドでは
///   `samples/houkago`、リリースビルドでは開かない
/// - `measure_ipc`：環境変数 `SCN_MEASURE_IPC` があれば、開いた後に受け渡しの時間を測る（D045）。
///   解析の速さはビルドで大きく違うので、リリースビルド（`tauri dev --release`）でも測れるようにする
#[tauri::command]
fn dev_settings() -> Value {
    let project = std::env::var("SCN_DEV_PROJECT").ok().or_else(|| {
        cfg!(debug_assertions)
            .then(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../samples/houkago")
                    .canonicalize()
                    .ok()
                    .map(|p| p.display().to_string())
            })
            .flatten()
    });
    json!({ "project": project, "measure_ipc": measuring() })
}

/// 開発用：フロントで測った値を、ターミナルに書く（受け渡しの時間を測っているときだけ）。
#[tauri::command]
fn dev_report(text: String) {
    if measuring() {
        eprintln!("[scn-studio] {text}");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        // メインウィンドウを閉じたら、プレビューのウィンドウも閉じて終える。プレビューのウィンドウを閉じたら、
        // メインウィンドウに知らせる（再生をメインウィンドウの画面に戻す）。
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                if window.label() == "main" {
                    window.app_handle().exit(0);
                } else if window.label() == PREVIEW_WINDOW {
                    let _ = window
                        .app_handle()
                        .emit_to("main", "preview-window-closed", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            story::open_project,
            story::create_project,
            story::parse_buffer,
            story::save_file,
            story::reload_file,
            story::keep_mine,
            story::merge_view,
            story::apply_merge,
            story::merge_source,
            story::add_chapter,
            story::add_stub,
            story::edit_scene_card,
            story::move_scene_preview,
            story::move_scene,
            story::delete_stub_preview,
            story::delete_stub,
            story::restore_files,
            settings::read_synopses,
            settings::write_synopsis,
            ai::write_plot_draft,
            ai::adopt_plot_draft,
            story::add_flow_edge,
            story::symbol_at,
            story::rename_preview,
            story::stub_preview,
            story::flow_edge_preview,
            story::story_search_ranges,
            story::apply_rename,
            story::rename_chapter,
            story::delete_chapter,
            story::route_stats,
            story::scene_info,
            settings::read_bible,
            settings::entry_usage,
            settings::set_entry_field,
            settings::set_entry_body,
            settings::write_entry_source,
            settings::create_entry,
            settings::type_text,
            settings::edit_type,
            settings::create_type,
            settings::type_templates,
            settings::read_ideas,
            settings::create_idea,
            settings::promote_idea,
            settings::read_concept,
            settings::create_concept,
            settings::read_variables,
            settings::write_variables,
            settings::set_variable_field,
            settings::add_variable,
            export::preview_data,
            export::script_sheet,
            export::playthrough,
            export::ai_lines,
            export::export_provenance,
            ai::ai_connections,
            ai::set_ai_override,
            ai::set_ai_active_connection,
            ai::clear_ai_task_connections,
            ai::set_ai_task_connection,
            settings::write_concept_draft,
            settings::write_entries_draft,
            settings::adopt_field_proposal,
            settings::adopt_field_proposals,
            settings::restore_bible_files,
            settings::snapshot_entry,
            settings::entry_impact_scope,
            ai::set_ai_cloud_allowed,
            ai::set_ai_cloud_confirm,
            ai::set_ai_key,
            ai::delete_ai_key,
            ai::ai_test,
            ai::ai_models,
            ai::set_ai_via,
            settings::add_ai_ideas,
            settings::add_task_template,
            ai::ai_cli_check,
            settings::project_settings,
            settings::set_project_settings,
            ai::cancel_ai,
            ai::ai_tasks,
            ai::ai_prepare,
            ai::ai_run,
            ai::proposal_files,
            ai::view_proposals,
            ai::adopt_proposals,
            ai::write_ai_draft,
            ai::adopt_branch_proposal,
            ai::write_ai_skeleton,
            ai::summary_drift,
            ai::set_scene_summary,
            ai::ai_summarize,
            ai_auto::ai_auto,
            ai_auto::ai_branches,
            ai_auto::ai_branch_diff,
            ai_auto::ai_branch_merge,
            ai_auto::ai_branch_delete,
            export::export_script,
            export::export_renpy,
            export::export_tyrano,
            export::export_utage,
            export::book_settings,
            export::export_book,
            export::export_plugins,
            export::export_plugin,
            settings::asset_list,
            settings::asset_location,
            settings::reveal_project,
            export::route_at,
            export::route_to_scene,
            export::reading_choices,
            export::read_route,
            export::export_text,
            export::open_preview_window,
            export::take_preview_request,
            settings::add_catalog_entries,
            settings::assign_asset_file,
            settings::export_orders,
            story::scene_graph,
            story::read_layout,
            story::write_layout,
            recent_projects,
            view_modes,
            set_view_mode,
            dev_settings,
            dev_report
        ])
        .run(tauri::generate_context!())
        .expect("Tauriのアプリを起動できません");
}

#[cfg(test)]
mod tests {
    /// Windows の長いパスの印を外す（T3-1、R191）。
    #[test]
    fn plain_paths() {
        assert_eq!(
            settings::plain_path(Path::new(r"\\?\C:\作品\assets")),
            PathBuf::from(r"C:\作品\assets")
        );
        assert_eq!(
            settings::plain_path(Path::new(r"\\?\UNC\server\share\a")),
            PathBuf::from(r"\\server\share\a")
        );
        assert_eq!(
            settings::plain_path(Path::new("/Users/me/assets")),
            PathBuf::from("/Users/me/assets")
        );
    }

    use super::*;

    /// 入れ子の深い本文でも、解析と直列化と破棄が落ちない。Windowsのメインスレッド（1MB）を模して、
    /// スタックが1MBのスレッドから呼ぶ。
    #[test]
    fn deep_nesting_on_small_caller_stack() {
        let mut text = String::from("## a #s1\n");
        for _ in 0..1000 {
            text.push_str("@if a\n");
        }
        let project = Project {
            files: vec![scn_core::project::SourceFile {
                path: "story/a.scn".into(),
                text,
            }],
            ..Project::default()
        };
        let (summary, checks, scene) = thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(move || {
                analyze_summary(&project, true, Some("s1")).map(|a| (a.summary, a.checks, a.scene))
            })
            .unwrap()
            .join()
            .unwrap()
            .unwrap();
        assert_eq!(summary["scenes"].as_array().unwrap().len(), 1);
        assert!(checks.is_some());
        assert_eq!(scene.unwrap()["scene"], "s1");
    }

    /// 渡すのは表示に要る分だけで、命令列（`ops`）を含まない（D042）。
    #[test]
    fn summary_has_no_ops() {
        let project = scn_core::load_project(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago"),
        )
        .unwrap();
        let Analyzed {
            summary,
            checks,
            scene,
        } = analyze_summary(&project, false, None).unwrap();
        assert!(scene.is_none());
        assert_eq!(summary["scenes"].as_array().unwrap().len(), 13);
        assert!(summary["scenes"][0].get("ops").is_none());
        assert_eq!(summary["edges"].as_array().unwrap().len(), 12);
        assert_eq!(summary["start_scene"], "s010");
        // シーンごとの文字数を持つ（D047）。
        assert!(summary["scenes"][0]["chars"].as_u64().unwrap() > 0);
        assert!(checks.is_none());
        // 章の見出し（T4-18）。
        assert_eq!(summary["chapters"][0]["file"], "story/chapter01.scn");
        assert_eq!(summary["chapters"][0]["title"], "第1章 放課後");
        // シーンの情報にアウトラインを添える（T4-18）。
        let Analyzed { scene, .. } = analyze_summary(&project, false, Some("s012")).unwrap();
        let outline = &scene.unwrap()["outline"];
        assert_eq!(outline.as_array().unwrap().len(), 4);
        assert_eq!(outline[0]["kind"], "direction");
    }

    /// はみ出し（W203）は、入力が止まるたびの診断（summary）に入れ、検証の段階1（checks）からは除く（D047）。
    #[test]
    fn overflow_in_summary_not_in_checks() {
        let project = scn_core::load_project(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/scn-core/tests/fixtures/check/overflow"),
        )
        .unwrap();
        let Analyzed {
            summary, checks, ..
        } = analyze_summary(&project, true, None).unwrap();
        let codes = |v: &Value| -> Vec<String> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|d| d["code"].as_str().unwrap().to_owned())
                .collect()
        };
        assert!(codes(&summary["diagnostics"]).contains(&"W203".to_owned()));
        assert!(!codes(&checks.unwrap()).contains(&"W203".to_owned()));
    }
}
