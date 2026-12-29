//! 最近開いた作品フォルダ・ファイルごとの表示モード・開発用計測設定の Tauri コマンド。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use scn_core::workspace::Workspace;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager, State};

use crate::state::{AppState, locked, open_workspace};

/// 最近開いた作品フォルダを覚える数。
const RECENT_LIMIT: usize = 10;

/// 最近開いた作品フォルダ（アプリの設定のフォルダの `recent.json`）。作品フォルダの中には書かない。
#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct RecentProject {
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
pub(crate) fn recent_projects(app: AppHandle) -> Vec<RecentProject> {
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
pub(crate) fn view_modes(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BTreeMap<String, String>, String> {
    let mut guard = locked(&state.workspace)?;
    let key = project_key(open_workspace(&mut guard)?);
    Ok(read_view_modes(&app).remove(&key).unwrap_or_default())
}

/// ファイルの表示を覚える。書けなくても、表示の切り替えは止めない（エラーは返す）。
#[tauri::command]
pub(crate) fn set_view_mode(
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
pub(crate) fn dev_settings() -> Value {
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
pub(crate) fn dev_report(text: String) {
    if measuring() {
        eprintln!("[scn-studio] {text}");
    }
}
