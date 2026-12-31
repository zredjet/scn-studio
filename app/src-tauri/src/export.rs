//! プレビュー・経路再生・通読・台本・出自・製本・プラグイン・各エンジン書き出しの Tauri コマンド。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::thread;

use scn_core::plugin::{self, PluginKind};
use scn_core::preview;
use scn_core::renpy;
use scn_core::route;
use scn_core::script;
use scn_core::{Project, analyze};
use serde_json::{Value, json};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{
    ANALYZE_STACK_SIZE, AppState, PREVIEW_WINDOW, export_ir, json_response, locked, open_workspace,
    to_json, with_export_ir, with_ir,
};

/// 簡易ADVプレビューのデータ（T1-11、D050）：IR全体と、画面・ウィンドウ・括弧・キャラクター・変数・素材。
/// プレビューの画面を開いているときにだけ呼ぶ（入力のたびの解析には入れない。D042）。
#[tauri::command]
pub(crate) fn preview_data(state: State<'_, AppState>) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let project = workspace.project();
    let root = workspace.root().to_owned();
    let data = thread::scope(|scope| {
        thread::Builder::new()
            .name("preview".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                let ir = analyze(project);
                serde_json::to_string(&preview::preview_data(project, &root, &ir))
                    .map_err(|e| format!("プレビューのデータをJSONにできません：{e}"))
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())?
    })?;
    Ok(Response::new(data))
}

// ---- 台本（T1-12、D051） ----

/// 大きなスタックのスレッドで解析して、台本を作る。
fn script_of(project: &Project, ai_drafts: bool) -> Result<script::ScriptSheet, String> {
    thread::scope(|scope| {
        thread::Builder::new()
            .name("script".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                script::script(project, &export_ir(project, ai_drafts))
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())
    })
}

/// 台本に、収録の基準と比べた再収録候補を書き足す（T2-10、D061）。基準を読めなければ、その理由を返す。
fn with_retakes(root: &Path, sheet: &mut script::ScriptSheet) -> Option<String> {
    match script::read_baseline(root) {
        Ok(Some(base)) => {
            script::mark_retakes(sheet, &base);
            None
        }
        Ok(None) => None,
        Err(problem) => Some(problem),
    }
}

// ---- 出自の記録（T3-4、D065） ----

/// AI が書いた行（行IDから、今の出自 `ai`・`ai-edited`）と、数と、出自の記録の読めない行の数。
/// エディタのマークと、出力の画面の「AIの出自」に使う。保存していない本文も含む。
#[tauri::command(async)]
pub(crate) fn ai_lines(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let payload = with_ir(&project, |ir| {
        let provenance = scn_core::provenance::read_provenance(&root).map_err(|e| e.to_string())?;
        let (rows, counts) = scn_core::provenance::provenance_rows(&project, ir, &provenance);
        let lines: BTreeMap<&str, &str> = rows
            .iter()
            .map(|r| (r.id.as_str(), r.origin.as_str()))
            .collect();
        let (field_rows, field_counts) =
            scn_core::provenance::provenance_field_rows(&root, &project, &provenance);
        let (prod_rows, production_counts) =
            scn_core::provenance::provenance_production_rows(&root, &provenance);
        let fields: Vec<Value> = field_rows
            .iter()
            .chain(prod_rows.iter())
            .map(|r| json!({ "file": r.file, "key": r.key, "origin": r.origin }))
            .collect();
        Ok(json!({
            "lines": lines,
            "counts": counts,
            // 企画書・設定DB・アイデア・あらすじおよび実制作（翻訳・行コメント）の AI 項目（T4-3・T6-11・T6-12）。
            "fields": fields,
            "field_counts": field_counts,
            "production_counts": production_counts,
            "problems": provenance.problems.len(),
        }))
    })?;
    json_response(&payload)
}

/// AI が書いた行の一覧を、作品フォルダの `export/provenance.csv` に書き出す（`scn provenance -o` と同じ）。
#[tauri::command(async)]
pub(crate) fn export_provenance(state: State<'_, AppState>) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let payload = with_ir(&project, |ir| {
        let provenance = scn_core::provenance::read_provenance(&root).map_err(|e| e.to_string())?;
        let (mut rows, _) = scn_core::provenance::provenance_rows(&project, ir, &provenance);
        let (field_rows, _) =
            scn_core::provenance::provenance_field_rows(&root, &project, &provenance);
        let (prod_rows, _) = scn_core::provenance::provenance_production_rows(&root, &provenance);
        rows.extend(field_rows);
        rows.extend(prod_rows);
        let path =
            scn_core::provenance::write_provenance_csv(&root, &rows).map_err(|e| e.to_string())?;
        Ok(json!({
            "path": path.display().to_string(),
            "rows": rows.len(),
        }))
    })?;
    json_response(&payload)
}

// ---- 検証の段階2（T3-2、D063） ----

/// 自動巡回（検証の画面の「自動巡回」）。保存していない本文も含む。大きなスタックのスレッドで行う。
/// 時間がかかることがあるので、作品のコピーを取ってワークスペースのロックを放してから調べる（その間も、
/// ほかのコマンドが動くように）。
#[tauri::command]
pub(crate) fn playthrough(state: State<'_, AppState>) -> Result<Response, String> {
    let project = {
        let mut guard = locked(&state.workspace)?;
        open_workspace(&mut guard)?.project().clone()
    };
    let report = thread::scope(|scope| {
        thread::Builder::new()
            .name("playthrough".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                scn_core::playthrough::stage2(&project, &analyze(&project))
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "自動巡回が途中で止まりました".to_owned())
    })?;
    json_response(&to_json(&report, "自動巡回の結果")?)
}

/// 台本（出力の画面で、書き出す前に内容を見る）。保存していない本文も含む。収録の基準があれば、変わった台詞を
/// 再収録候補にする（`baseline_problem` は基準を読めなかった理由）。
/// `with_comments` が true のとき `notes/comments.yaml` の行コメントを備考欄へ合流する（T5-15）。
#[tauri::command]
pub(crate) async fn script_sheet(
    ai_drafts: Option<bool>,
    with_comments: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let ai_drafts = ai_drafts.unwrap_or(true);
    let with_comments = with_comments.unwrap_or(false);
    let value = tauri::async_runtime::spawn_blocking(move || {
        let mut sheet = script_of(&project, ai_drafts)?;
        let problem = with_retakes(&root, &mut sheet);
        script::attach_voices(&root, &mut sheet);
        let comments_problem = if with_comments {
            let comments = scn_core::comments::read_comments(&root);
            script::apply_comments(&mut sheet, &comments.comments);
            comments.problem
        } else {
            None
        };
        let mut value = to_json(&sheet, "台本")?;
        if let Value::Object(map) = &mut value {
            map.insert("baseline_problem".to_owned(), json!(problem));
            map.insert("comments_problem".to_owned(), json!(comments_problem));
        }
        Ok::<_, String>(value)
    })
    .await
    .map_err(|e| format!("台本を作れません：{e}"))??;
    json_response(&value)
}

/// 台本を作品フォルダの `export/script.csv`（Excel 形式は `export/script.xlsx`）に書き出す（`scn export script`
/// と同じ）。`baseline` なら、書き出した台本を収録の基準として記録する（絞り込み中は基準更新を拒否する）。
/// `split_by_character` が true のときは話者ごとに別ファイルへ分割出力する（T5-15）。
#[tauri::command]
pub(crate) async fn export_script(
    format: script::ScriptFormat,
    baseline: bool,
    ai_drafts: Option<bool>,
    filter: Option<script::ScriptFilter>,
    split_by_character: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let filter = filter.unwrap_or_default();
    let ai_drafts = ai_drafts.unwrap_or(true);
    if baseline && (!filter.characters.is_empty() || filter.retakes_only || !ai_drafts) {
        return Err(
            "絞り込み中（キャラクター・再収録候補のみ・AI下書き除外）は、収録の基準を更新できません（全行の台本で基準を記録してください）"
                .to_owned(),
        );
    }
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let split = split_by_character.unwrap_or(false);
    let payload = tauri::async_runtime::spawn_blocking(move || {
        let mut sheet = script_of(&project, ai_drafts)?;
        let baseline_problem = with_retakes(&root, &mut sheet);
        if filter.retakes_only && baseline_problem.is_some() {
            return Err(format!(
                "収録の基準を読めないため、再収録候補のみに絞り込めません：{}",
                baseline_problem.unwrap_or_default()
            ));
        }
        if filter.with_comments {
            let comments = scn_core::comments::read_comments(&root);
            if let Some(problem) = comments.problem {
                return Err(format!("行コメントを読めません：{problem}"));
            }
            script::apply_comments(&mut sheet, &comments.comments);
        }
        let filtered = script::filter_script(&sheet, &filter).map_err(|e| e.to_string())?;
        if split {
            let files = script::write_script_split_by_character(&root, &filtered, format)
                .map_err(|e| e.to_string())?;
            if files.is_empty() {
                return Ok::<_, String>(json!({
                    "path": "",
                    "files": files,
                    "rows": 0,
                }));
            }
            if baseline {
                script::write_baseline(&root, &sheet).map_err(|e| e.to_string())?;
            }
            let path = if files.len() == 1 {
                root.join(&files[0].path).display().to_string()
            } else {
                root.join("export").display().to_string()
            };
            return Ok(json!({
                "path": path,
                "files": files,
                "rows": filtered.rows.len(),
            }));
        }
        let path = script::write_script(&root, &filtered, format).map_err(|e| e.to_string())?;
        if baseline {
            script::write_baseline(&root, &sheet).map_err(|e| e.to_string())?;
        }
        Ok(json!({
            "path": path.display().to_string(),
            "files": [],
            "rows": filtered.rows.len(),
        }))
    })
    .await
    .map_err(|e| format!("台本を書き出せません：{e}"))??;
    json_response(&payload)
}

// ---- カーソル位置から再生と、プレビューの別ウィンドウ（T2-4、D055） ----

/// ファイルのある位置（バイト）から再生するための最短経路（保存していない本文も含む）。始められる命令が
/// 無ければ null。`persistent` は、プレビューの永続の変数の今の値。
#[tauri::command]
pub(crate) fn route_at(
    file: String,
    offset: usize,
    persistent: Option<route::Variables>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let project = open_workspace(&mut guard)?.project();
    let persistent = persistent.unwrap_or_default();
    let route = with_ir(project, |ir| {
        to_json(
            &route::route_at(project, ir, &file, offset, &persistent),
            "最短経路",
        )
    })?;
    json_response(&route)
}

/// シーンの頭から再生するための最短経路（デバッグパネルの「最短経路で開始」）。命令の無いシーンなら null。
#[tauri::command]
pub(crate) fn route_to_scene(
    scene: String,
    persistent: Option<route::Variables>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let project = open_workspace(&mut guard)?.project();
    let persistent = persistent.unwrap_or_default();
    let route = with_ir(project, |ir| {
        let found =
            route::scene_target(ir, &scene).map(|t| route::route_to(project, ir, &t, &persistent));
        to_json(&found, "最短経路")
    })?;
    json_response(&route)
}

/// エディタ連動ミニライブステージ用の素材カタログ・キャラ一覧（IR 解析なしで即座に返す。T5-10、D099）。
#[tauri::command]
pub(crate) fn mini_stage_assets(state: State<'_, AppState>) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let data = preview::mini_stage_assets(workspace.project(), workspace.root());
    json_response(&to_json(&data, "ミニステージ素材")?)
}

/// シーン開始時点の引き継ぎ舞台状態（開始シーンからの最短経路で算出。T5-10、D099）。
/// ロックを解放してから非同期スレッドプール上で IR 解析・経路探索を実行し、UI スレッドを塞がない。
#[tauri::command(async)]
pub(crate) fn scene_entry_stage(
    scene: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let project = {
        let mut guard = locked(&state.workspace)?;
        open_workspace(&mut guard)?.project().clone()
    };
    let stage = with_ir(&project, |ir| {
        to_json(
            &route::scene_entry_stage(&project, ir, &scene),
            "シーン開始時の舞台",
        )
    })?;
    json_response(&stage)
}

/// プレビューを別ウィンドウで開く（開いていれば前に出す）。`request` は再生の依頼：いつも預けて
/// （ウィンドウは読み込みを終えたときに `take_preview_request` で受け取る）、開いていれば通知する（通知を
/// 受けたウィンドウも、預けたものを受け取って消す）。読み込みの途中で通知が届かなくても、失われない。
/// ウィンドウを作るのは、Windows で固まらないよう、非同期のコマンドで行う（Tauri の注意）。
#[tauri::command]
pub(crate) async fn open_preview_window(
    request: Option<Value>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if request.is_some() {
        locked(&state.preview_request)?.clone_from(&request);
    }
    if let Some(window) = app.get_webview_window(PREVIEW_WINDOW) {
        if let Some(request) = request {
            app.emit_to(PREVIEW_WINDOW, "preview-request", request)
                .map_err(|e| format!("プレビューのウィンドウに通知できません：{e}"))?;
        }
        let _ = window.unminimize();
        return window
            .set_focus()
            .map_err(|e| format!("プレビューのウィンドウを前に出せません：{e}"));
    }
    tauri::WebviewWindowBuilder::new(&app, PREVIEW_WINDOW, tauri::WebviewUrl::default())
        .title("プレビュー — scn-studio")
        .inner_size(1120.0, 780.0)
        .build()
        .map_err(|e| format!("プレビューのウィンドウを開けません：{e}"))?;
    Ok(())
}

/// 開いたときの再生の依頼を受け取る（一度だけ）。
#[tauri::command]
pub(crate) fn take_preview_request(state: State<'_, AppState>) -> Result<Response, String> {
    let request = locked(&state.preview_request)?.take();
    json_response(&request.unwrap_or(Value::Null))
}

// ---- 通読（縦書きビュー）とプレーンテキスト（T2-5、D056） ----

/// 通読の経路の候補（共通、ルート、エンディング）。
#[tauri::command]
pub(crate) fn reading_choices(state: State<'_, AppState>) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let project = open_workspace(&mut guard)?.project();
    let choices = with_ir(project, |ir| {
        to_json(&route::reading_choices(ir), "通読の経路の候補")
    })?;
    json_response(&choices)
}

/// 通読する（保存していない本文も含む）。`persistent` は、永続の変数の今の値。
#[tauri::command]
pub(crate) fn read_route(
    target: route::ReadingTarget,
    persistent: Option<route::Variables>,
    ai_drafts: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let project = open_workspace(&mut guard)?.project();
    let persistent = persistent.unwrap_or_default();
    let reading = with_export_ir(project, ai_drafts.unwrap_or(true), |ir| {
        let reading = route::read(project, ir, &target, &persistent);
        let label = route::target_label(ir, &target);
        Ok(json!({
            "label": label,
            "reading": to_json(&reading, "通読")?,
        }))
    })?;
    json_response(&reading)
}

/// 通読の経路を、作品フォルダの `export/text/<経路の名前>.txt` に書き出す（`scn export text` と同じ）。
/// `lang` が指定されたときは `i18n/<lang>.yaml` の訳文を適用し、`<経路の名前>_<lang>.txt` へ書き出す（T5-15）。
#[tauri::command]
pub(crate) async fn export_text(
    target: route::ReadingTarget,
    notes: bool,
    ai_drafts: Option<bool>,
    lang: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (project, root) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        (workspace.project().clone(), workspace.root().to_owned())
    };
    let ai_drafts = ai_drafts.unwrap_or(true);
    let path = tauri::async_runtime::spawn_blocking(move || {
        let lang = lang.map(|l| l.trim().to_owned()).filter(|l| !l.is_empty());
        let translations = match lang.as_deref() {
            Some(lang_code) => Some(
                scn_core::i18n::read_existing_translations(&root, lang_code)
                    .map_err(|e| e.to_string())?,
            ),
            None => None,
        };
        let (label, text, message) = with_export_ir(&project, ai_drafts, |ir| {
            let reading = route::read(&project, ir, &target, &route::Variables::new());
            let label = route::target_label(ir, &target);
            let text = scn_core::plaintext::plain_text_with_translations(
                &project,
                &reading,
                &label,
                notes,
                translations.as_ref(),
            );
            Ok((label, text, reading.message))
        })?;
        if let Some(message) = message {
            return Err(format!("{label}：{message}"));
        }
        let file_label = match &lang {
            Some(l) => format!("{label}_{l}"),
            None => label,
        };
        scn_core::plaintext::write_plain_text(&root, &file_label, &text).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("テキストを書き出せません：{e}"))??;
    json_response(&json!({ "path": path.display().to_string() }))
}

/// 出力プロファイル（`export/book.yaml`）の書き方と注記（「出力」の画面のチェックの初めの値。T3-13）と、PDF を
/// 組むコマンド（`pdf_command`。見せるための1行。T3-14）。
#[tauri::command]
pub(crate) fn book_settings(state: State<'_, AppState>) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let (profile, _) = scn_core::book::read_profile(workspace.root());
    json_response(&json!({
        "vertical": profile.vertical,
        "notes": profile.notes,
        "pdf_command": profile.pdf_command.as_deref().map(plugin::command_line),
    }))
}

/// 通読の経路を、EPUB（`export/epub/<経路の名前>.epub`）か、縦書きPDFを組むための印刷用の HTML
/// （`export/pdf/<経路の名前>.html`）に書き出す（`scn export epub`・`scn export pdf` と同じ。T3-13、D074）。
/// `horizontal`・`notes` はプロファイル（`export/book.yaml`）を上書きする。書いたパスとプロファイルの誤りを返す。
/// `typeset` なら、印刷用の HTML を書いた後に `pdf_command` で PDF を組む（`scn export pdf --typeset`。T3-14）。
/// 作品フォルダのコマンドなので、この端末で確認していなければ、何も書かずに `needs_approval`（コマンドの1行）を
/// 返す。`approved`（人が見て「はい」と言ったコマンドの1行）が今のコマンドと同じなら、確認したことを覚えてから
/// 実行する。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn export_book(
    target: route::ReadingTarget,
    print: bool,
    horizontal: bool,
    notes: bool,
    ai_drafts: Option<bool>,
    typeset: Option<bool>,
    approved: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    use scn_core::book;
    let (root, path, problems, command, timeout) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        let (project, root) = (workspace.project(), workspace.root());
        let (mut profile, problems) = book::read_profile(root);
        let command = match (typeset.unwrap_or(false) && print, &profile.pdf_command) {
            (false, _) => None,
            (true, None) => {
                return Err(format!(
                    "{} に pdf_command（PDF を組むコマンド）がありません",
                    book::BOOK_PROFILE
                ));
            }
            (true, Some(argv)) => {
                if !command_approved(&app, root, book::BOOK_PROFILE, argv, approved.as_deref())? {
                    return json_response(&json!({
                        "needs_approval": plugin::command_line(argv),
                        "profile": book::BOOK_PROFILE,
                    }));
                }
                Some(argv.clone())
            }
        };
        if horizontal {
            profile.vertical = false;
        }
        profile.notes = notes;
        let modified = scn_core::provenance::now();
        let (label, bytes, message) = with_export_ir(project, ai_drafts.unwrap_or(true), |ir| {
            let reading = route::read(project, ir, &target, &route::Variables::new());
            let label = route::target_label(ir, &target);
            let bytes = if print {
                book::print_html(project, &reading, &label, &profile).into_bytes()
            } else {
                book::epub(project, &reading, &label, &profile, &modified)
                    .map_err(|e| e.to_string())?
            };
            Ok((label, bytes, reading.message))
        })?;
        if let Some(message) = message {
            return Err(format!("{label}：{message}"));
        }
        let path = if print {
            book::book_path(root, book::PRINT_DIR, &label, "html")
        } else {
            book::book_path(root, book::EPUB_DIR, &label, "epub")
        };
        book::write_book(&path, &bytes).map_err(|e| e.to_string())?;
        (
            root.to_owned(),
            path,
            problems,
            command,
            profile.pdf_timeout,
        )
    };
    let Some(argv) = command else {
        return json_response(&json!({ "path": path.display().to_string(), "problems": problems }));
    };
    let pdf = path.with_extension("pdf");
    let (input, output) = (path.clone(), pdf.clone());
    let result = tauri::async_runtime::spawn_blocking(move || {
        plugin::typeset(&root, &argv, timeout, &input, &output, true)
    })
    .await
    .map_err(|e| format!("PDF を組めません：{e}"))?;
    let (ok, error, output) = run_outcome(result);
    json_response(&json!({
        "path": path.display().to_string(),
        "problems": problems,
        "pdf": ok.then(|| pdf.display().to_string()),
        "error": error,
        "stdout": output.stdout,
        "stderr": output.stderr,
    }))
}

// ---- 書き出しのプラグイン（T3-14、D075） ----

/// 作品フォルダのコマンドを、この端末で実行してよいと確認したもの（アプリの設定のフォルダの
/// `export-commands.json`）。作品フォルダの実際のパスごとに、プロファイル（`export/<名前>.yaml`・
/// `export/book.yaml`）と、確認したコマンド（置き換える前の引数の列）を覚える。作品フォルダには書かない（人から
/// 受け取った作品フォルダのコマンドが、確認せずに動かないように）。
type Approvals = BTreeMap<String, BTreeMap<String, Vec<String>>>;

fn approvals_file(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|d| d.join("export-commands.json"))
        .map_err(|e| format!("アプリの設定のフォルダが分かりません：{e}"))
}

/// 作品フォルダのコマンドを確認したか。`approved`（人に見せて「はい」と言われたコマンドの1行）が今のコマンドと
/// 同じなら、確認したこととして覚える（書けなければ実行しない）。見せている間にプロファイルが変わっていれば、
/// 覚えずに再確認する。コマンドが変われば、再確認する。
fn command_approved(
    app: &AppHandle,
    root: &Path,
    profile: &str,
    argv: &[String],
    approved: Option<&str>,
) -> Result<bool, String> {
    let file = approvals_file(app)?;
    let mut approvals: Approvals = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let project = std::fs::canonicalize(root)
        .unwrap_or_else(|_| root.to_owned())
        .display()
        .to_string();
    let known = approvals
        .get(&project)
        .and_then(|p| p.get(profile))
        .is_some_and(|a| a.as_slice() == argv);
    if known || approved != Some(plugin::command_line(argv).as_str()) {
        return Ok(known);
    }
    approvals
        .entry(project)
        .or_default()
        .insert(profile.to_owned(), argv.to_vec());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{} を作れません：{e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(&approvals).map_err(|e| e.to_string())?;
    std::fs::write(&file, text).map_err(|e| format!("{} に書けません：{e}", file.display()))?;
    Ok(true)
}

/// 外部コマンドの結果を、成功か、誤りの1行と、標準出力と標準エラーにする。
fn run_outcome(
    result: Result<plugin::CommandOutput, plugin::PluginError>,
) -> (bool, Option<String>, plugin::CommandOutput) {
    match result {
        Ok(output) => (true, None, output),
        Err(e) => {
            let output = e.output().cloned().unwrap_or_default();
            (false, Some(e.to_string()), output)
        }
    }
}

/// 作品フォルダのプラグインのプロファイル（`export/*.yaml` のうち `template` か `command` のあるもの）の一覧。
#[tauri::command]
pub(crate) fn export_plugins(state: State<'_, AppState>) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let items: Vec<Value> = plugin::list_plugins(workspace.root())
        .into_iter()
        .map(|(name, result)| match result {
            Ok(p) => {
                let (kind, detail) = match &p.kind {
                    PluginKind::Template { template } => ("template", template.clone()),
                    PluginKind::Command { argv } => ("command", plugin::command_line(argv)),
                };
                json!({
                    "name": name,
                    "profile": p.profile,
                    "kind": kind,
                    "detail": detail,
                    "output": p.output,
                    "problems": p.problems,
                    "error": null,
                })
            }
            Err(e) => json!({
                "name": name,
                "profile": format!("{}/{name}.yaml", plugin::PROFILE_DIR),
                "kind": "error",
                "detail": "",
                "output": "",
                "problems": [],
                "error": e.to_string(),
            }),
        })
        .collect();
    json_response(&json!(items))
}

/// プラグインで書き出す（`scn export <名前>` と同じ。保存していない本文も含める）。テンプレートは書いたファイルを
/// 返す。外部コマンドは、この端末で確認していなければ、実行せずに `needs_approval`（コマンドの1行）を返し、
/// `approved`（人が見て「はい」と言ったコマンドの1行）が今のコマンドと同じなら、確認したことを覚えてから実行する。
/// コマンドの失敗は `error` と標準出力・標準エラーで返す。
#[tauri::command]
pub(crate) async fn export_plugin(
    name: String,
    ai_drafts: Option<bool>,
    approved: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Response, String> {
    let (root, found, ir) = {
        let mut guard = locked(&state.workspace)?;
        let workspace = open_workspace(&mut guard)?;
        let (project, root) = (workspace.project(), workspace.root());
        let found = plugin::read_plugin(root, &name).map_err(|e| e.to_string())?;
        match &found.kind {
            PluginKind::Template { .. } => {
                let text = with_export_ir(project, ai_drafts.unwrap_or(true), |ir| {
                    plugin::render_template(root, &found, project, ir).map_err(|e| e.to_string())
                })?;
                let path = root.join(&found.output);
                plugin::write_output(&path, &text).map_err(|e| e.to_string())?;
                return json_response(&json!({
                    "path": path.display().to_string(),
                    "problems": found.problems,
                }));
            }
            PluginKind::Command { argv } => {
                if !command_approved(&app, root, &found.profile, argv, approved.as_deref())? {
                    return json_response(&json!({
                        "needs_approval": plugin::command_line(argv),
                        "profile": found.profile,
                    }));
                }
            }
        }
        let ir = with_export_ir(project, ai_drafts.unwrap_or(true), |ir| Ok(ir.clone()))?;
        (root.to_owned(), found, ir)
    };
    let output = root.join(&found.output);
    let path = output.display().to_string();
    let problems = found.problems.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        plugin::export_command(&root, &found, &ir, &output, true)
    })
    .await
    .map_err(|e| format!("書き出せません：{e}"))?;
    let (ok, error, output) = run_outcome(result);
    json_response(&json!({
        "path": ok.then_some(path),
        "problems": problems,
        "error": error,
        "stdout": output.stdout,
        "stderr": output.stderr,
    }))
}

/// Ren'Py のスクリプトを、出力プロファイル（`export/renpy.yaml`）に従って書き出す（`scn export renpy` と
/// 同じ。D053）。保存していない本文も含める。書き出し先、ファイルの数、通知、プロファイルの誤りを返す。
#[tauri::command]
pub(crate) fn export_renpy(
    ai_drafts: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let (project, root) = (workspace.project(), workspace.root());
    let (profile, problems) = renpy::read_profile(root);
    let export = thread::scope(|scope| {
        thread::Builder::new()
            .name("renpy".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                renpy::export_renpy(
                    project,
                    root,
                    &export_ir(project, ai_drafts.unwrap_or(true)),
                    &profile,
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())
    })?;
    let path = renpy::write_renpy(root, &profile, &export, None).map_err(|e| e.to_string())?;
    json_response(&json!({
        "path": path.display().to_string(),
        "files": export.files.len(),
        "warnings": export.warnings,
        "problems": problems,
    }))
}

/// ティラノスクリプトのシナリオを、出力プロファイル（`export/tyrano.yaml`）に従って書き出す（`scn export tyrano`
/// と同じ。T3-11、D072）。保存していない本文も含める。書き出し先、ファイルの数、通知、プロファイルの誤りを返す。
#[tauri::command]
pub(crate) fn export_tyrano(
    ai_drafts: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let (project, root) = (workspace.project(), workspace.root());
    let (profile, problems) = scn_core::tyrano::read_profile(root);
    let export = thread::scope(|scope| {
        thread::Builder::new()
            .name("tyrano".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                scn_core::tyrano::export_tyrano(
                    project,
                    root,
                    &export_ir(project, ai_drafts.unwrap_or(true)),
                    &profile,
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())
    })?;
    let path =
        scn_core::tyrano::write_tyrano(root, &profile, &export, None).map_err(|e| e.to_string())?;
    json_response(&json!({
        "path": path.display().to_string(),
        "files": export.files.len(),
        "warnings": export.warnings,
        "problems": problems,
    }))
}

/// 宴のシナリオと設定のシートを、出力プロファイル（`export/utage.yaml`）に従って書き出す（`scn export utage` と
/// 同じ。T3-12、D073）。保存していない本文も含める。書き出し先、ファイルの数、通知、プロファイルの誤りを返す。
#[tauri::command]
pub(crate) fn export_utage(
    ai_drafts: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let mut guard = locked(&state.workspace)?;
    let workspace = open_workspace(&mut guard)?;
    let (project, root) = (workspace.project(), workspace.root());
    let (profile, problems) = scn_core::utage::read_profile(root);
    let export = thread::scope(|scope| {
        thread::Builder::new()
            .name("utage".into())
            .stack_size(ANALYZE_STACK_SIZE)
            .spawn_scoped(scope, || {
                scn_core::utage::export_utage(
                    project,
                    root,
                    &export_ir(project, ai_drafts.unwrap_or(true)),
                    &profile,
                )
            })
            .map_err(|e| format!("解析のスレッドを作れません：{e}"))?
            .join()
            .map_err(|_| "解析が途中で止まりました".to_owned())
    })?;
    let path =
        scn_core::utage::write_utage(root, &profile, &export, None).map_err(|e| e.to_string())?;
    json_response(&json!({
        "path": path.display().to_string(),
        "files": export.files.len(),
        "warnings": export.warnings,
        "problems": problems,
    }))
}
