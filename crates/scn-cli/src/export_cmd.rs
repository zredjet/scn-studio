//! `scn export` 系サブコマンド（script・orders・text・book・plugin・renpy・tyrano・utage。T8-15 / D107）。

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use clap::{Parser, ValueEnum};
use scn_lang::{Severity, analyze, load_project};

use crate::{BookArgs, CliError, FAILURE, PluginArgs, SUCCESS, display_path, exit_code, finish};

// ---- scn export script ----

/// `--format` の値。
#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum ScriptFormatArg {
    /// CSV（UTF-8 の BOM 付き、CRLF）
    Csv,
    /// Excel 形式（.xlsx。セルはすべて文字列）
    Xlsx,
}

impl From<ScriptFormatArg> for scn_ext::script::ScriptFormat {
    fn from(format: ScriptFormatArg) -> Self {
        match format {
            ScriptFormatArg::Csv => Self::Csv,
            ScriptFormatArg::Xlsx => Self::Xlsx,
        }
    }
}

/// 台本を書き出す（T1-12、D051。Excel 形式と再収録候補は T2-10、D061）。既定の書き出し先は作品フォルダの
/// `export/script.csv`（Excel 形式は `export/script.xlsx`。コアの `write_script`）。行IDの無い台詞、エラーの
/// 診断、収録の基準と比べた数があれば、標準エラーに出す。`baseline` なら、書き出した後に収録の基準を書き直す。
/// 終了コードは `ir` と同じ（エラーの診断があれば1）。
/// 書き出しの IR。`no_ai_drafts` なら AI下書きのシーンの台詞と地の文を省く（T3-9）。
fn analyze_for_export(project: &scn_lang::Project, no_ai_drafts: bool) -> scn_lang::Ir {
    let ir = analyze(project);
    if no_ai_drafts {
        scn_ai::without_ai_drafts(&ir)
    } else {
        ir
    }
}

pub(crate) fn run_export_script(
    dir: &Path,
    format: scn_ext::script::ScriptFormat,
    baseline: bool,
    no_ai_drafts: bool,
    filter: scn_ext::script::ScriptFilter,
    split_by_character: bool,
    output: Option<&Path>,
) -> Result<u8, CliError> {
    use scn_ext::script::{
        apply_comments, filter_script, mark_retakes, read_baseline, write_baseline,
        write_script_split_by_character,
    };
    use scn_lang::comments::read_comments;
    if baseline && (no_ai_drafts || !filter.characters.is_empty() || filter.retakes_only) {
        return Err(CliError::Refused(
            "--baseline は絞り込み（--character / --retakes-only / --no-ai-drafts）と同時には使えません（作品全体の基準が欠けるため）"
                .to_owned(),
        ));
    }
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze_for_export(&project, no_ai_drafts);
    let mut full_sheet = scn_ext::script::script(&project, &ir);
    let code = exit_code(&ir.diagnostics);
    match read_baseline(dir) {
        Ok(Some(base)) => {
            mark_retakes(&mut full_sheet, &base);
            if let Some(r) = &full_sheet.retakes {
                eprintln!(
                    "scn: 収録の基準から、変わった台詞 {} 行（再収録候補）、足した台詞 {} 行、無くなった台詞 {} 行",
                    r.changed, r.added, r.removed
                );
                if !r.removed_ids.is_empty() {
                    eprintln!("scn: 無くなった台詞の行ID：{}", r.removed_ids.join(" "));
                }
            }
        }
        Ok(None) => {}
        Err(problem) => {
            if filter.retakes_only {
                return Err(CliError::Refused(format!(
                    "収録の基準を読めないため --retakes-only で絞り込めません：{problem}"
                )));
            }
            eprintln!("scn: {problem}（再収録候補を付けずに書き出します）");
        }
    }
    if filter.with_comments {
        let comments = read_comments(dir);
        if let Some(problem) = &comments.problem {
            eprintln!("scn: {problem}（行コメントを付けずに書き出します）");
        } else {
            apply_comments(&mut full_sheet, &comments.comments);
        }
    }
    let sheet = if !filter.characters.is_empty() || filter.retakes_only {
        filter_script(&full_sheet, &filter).map_err(CliError::Project)?
    } else {
        full_sheet.clone()
    };
    if sheet.missing_line_ids > 0 {
        eprintln!(
            "scn: 行IDの無い（または形の合わない）台詞が {} 行あります。ボイスファイル名を空にしました（scn check で確認し、scn fmt で行IDを付けられます）",
            sheet.missing_line_ids
        );
    }
    let errors = ir
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error.as_str())
        .count();
    if errors > 0 {
        eprintln!("scn: エラーの診断が {errors} 件あります（scn check で確認できます）");
    }
    if split_by_character {
        let files =
            write_script_split_by_character(dir, &sheet, format).map_err(CliError::Project)?;
        if files.is_empty() {
            eprintln!("scn: 条件に一致する台詞が 0 行のため、ファイルは書き出しませんでした");
            return Ok(code);
        }
        if baseline {
            let written = write_baseline(dir, &full_sheet).map_err(CliError::Project)?;
            eprintln!("scn: 収録の基準を {} に記録しました", written.display());
        }
        let mut out = io::stdout().lock();
        let res = files.iter().try_for_each(|f| {
            writeln!(
                out,
                "{}（{}・{}行）",
                display_path(dir, &f.path),
                f.character,
                f.rows
            )
        });
        return finish(res, code);
    }
    let bytes = format.bytes(&sheet).map_err(CliError::Project)?;
    let path = match output {
        Some(path) if path == Path::new("-") => None,
        Some(path) => {
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent).map_err(|e| {
                    CliError::Refused(format!("{} を作れません：{e}", parent.display()))
                })?;
            }
            fs::write(path, &bytes)
                .map_err(|e| CliError::Refused(format!("{} に書けません：{e}", path.display())))?;
            Some(path.to_owned())
        }
        None => {
            Some(scn_ext::script::write_script(dir, &sheet, format).map_err(CliError::Project)?)
        }
    };
    if baseline {
        let written = write_baseline(dir, &full_sheet).map_err(CliError::Project)?;
        eprintln!("scn: 収録の基準を {} に記録しました", written.display());
    }
    let Some(path) = path else {
        return finish(io::stdout().lock().write_all(&bytes), code);
    };
    finish(
        writeln!(
            io::stdout().lock(),
            "{}（{}行）",
            path.display(),
            sheet.rows.len()
        ),
        code,
    )
}

pub(crate) fn run_export_orders(dir: &Path, output: Option<&Path>) -> Result<u8, CliError> {
    use scn_lang::assets::{asset_list, orders, orders_csv, write_orders};
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze(&project);
    let index = scn_lang::index::build_index(&project, &ir);
    let rows = orders(&asset_list(&project, dir, &index));
    let code = exit_code(&ir.diagnostics);
    let errors = ir
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error.as_str())
        .count();
    if errors > 0 {
        eprintln!("scn: エラーの診断が {errors} 件あります（scn check で確認できます）");
    }
    let path = match output {
        Some(path) if path == Path::new("-") => {
            return finish(
                io::stdout().lock().write_all(orders_csv(&rows).as_bytes()),
                code,
            );
        }
        Some(path) => {
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent).map_err(|e| {
                    CliError::Refused(format!("{} を作れません：{e}", parent.display()))
                })?;
            }
            fs::write(path, orders_csv(&rows))
                .map_err(|e| CliError::Refused(format!("{} に書けません：{e}", path.display())))?;
            path.to_owned()
        }
        None => write_orders(dir, &rows).map_err(CliError::Project)?,
    };
    finish(
        writeln!(
            io::stdout().lock(),
            "{}（{}行）",
            path.display(),
            rows.len()
        ),
        code,
    )
}

pub(crate) fn run_export_text(
    dir: &Path,
    route: Option<&str>,
    ending: Option<&str>,
    notes: bool,
    no_ai_drafts: bool,
    lang: Option<&str>,
    output: Option<&Path>,
) -> Result<u8, CliError> {
    use scn_ext::plaintext::{plain_text_with_translations, safe_text_stem, write_plain_text};
    use scn_lang::i18n::read_existing_translations;
    use scn_lang::route::{ReadingTarget, Variables, read, reading_choices, target_label};
    let project = load_project(dir).map_err(CliError::Project)?;
    let translations = match lang {
        Some(code_lang) => {
            let entries = read_existing_translations(dir, code_lang).map_err(CliError::Project)?;
            Some((code_lang.trim().to_owned(), entries))
        }
        None => None,
    };
    let ir = analyze_for_export(&project, no_ai_drafts);
    let code = exit_code(&ir.diagnostics);
    let targets: Vec<ReadingTarget> = match (route, ending) {
        (Some(name), _) => vec![ReadingTarget::Route {
            name: name.to_owned(),
        }],
        (None, Some(id)) => vec![ReadingTarget::Ending { id: id.to_owned() }],
        (None, None) => reading_choices(&ir)
            .into_iter()
            .map(|c| c.target)
            .filter(|t| !matches!(t, ReadingTarget::Ending { .. }))
            .collect(),
    };
    if targets.is_empty() {
        return Err(CliError::Refused("シーンがありません".to_owned()));
    }
    let single = route.is_some() || ending.is_some();
    if output.is_some() && targets.len() > 1 {
        return Err(CliError::Refused(
            "-o は --route か --ending と一緒に使います（1つの経路だけを書き出すとき）".to_owned(),
        ));
    }
    let mut out = io::stdout().lock();
    let mut used_stems = std::collections::BTreeSet::new();
    for target in &targets {
        let reading = read(&project, &ir, target, &Variables::new());
        let label = target_label(&ir, target);
        if let Some(message) = &reading.message {
            // 1つの経路を指定して着けなければ、書き出せないので2。まとめて書くときは、着けない経路を飛ばす。
            if single {
                return Err(CliError::Refused(format!("{label}：{message}")));
            }
            eprintln!("scn: {label}：{message}");
            continue;
        }
        let text = plain_text_with_translations(
            &project,
            &reading,
            &label,
            notes,
            translations.as_ref().map(|(_, map)| map),
        );
        let base_label = match &translations {
            Some((code_lang, _)) => format!("{label}_{code_lang}"),
            None => label,
        };
        let mut file_label = base_label.clone();
        if output.is_none() {
            let mut suffix = 2usize;
            while !used_stems.insert(safe_text_stem(&file_label).to_lowercase()) {
                file_label = format!("{base_label}_{suffix}");
                suffix += 1;
            }
        }
        match output {
            Some(path) if path == Path::new("-") => {
                return finish(out.write_all(text.as_bytes()), code);
            }
            Some(path) => {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    fs::create_dir_all(parent).map_err(|e| {
                        CliError::Refused(format!("{} を作れません：{e}", parent.display()))
                    })?;
                }
                fs::write(path, &text).map_err(|e| {
                    CliError::Refused(format!("{} に書けません：{e}", path.display()))
                })?;
                return finish(writeln!(out, "{}", path.display()), code);
            }
            None => {
                let path = write_plain_text(dir, &file_label, &text).map_err(CliError::Project)?;
                if let Err(e) = writeln!(out, "{}（{}）", path.display(), reading.stop) {
                    return finish(Err(e), code);
                }
            }
        }
    }
    Ok(code)
}

/// `scn export epub`・`scn export pdf`：経路ごとに EPUB か印刷用の HTML を書き出す（経路の選び方は `export text` と
/// 同じ）。
pub(crate) fn run_export_book(args: &BookArgs, print: bool) -> Result<u8, CliError> {
    use scn_ext::book::{
        BOOK_PROFILE, EPUB_DIR, PRINT_DIR, book_path, epub, print_html, read_profile, write_book,
    };
    use scn_lang::route::{ReadingTarget, Variables, read, reading_choices, target_label};
    let dir = args.project.as_path();
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze_for_export(&project, args.no_ai_drafts);
    let code = exit_code(&ir.diagnostics);
    let (mut profile, problems) = read_profile(dir);
    for problem in &problems {
        eprintln!("scn: {BOOK_PROFILE}：{problem}");
    }
    let typeset = if args.typeset {
        if !print {
            return Err(CliError::Refused(
                "--typeset は scn export pdf で使います".to_owned(),
            ));
        }
        if args.output.as_deref() == Some(Path::new("-")) {
            return Err(CliError::Refused(
                "--typeset は -o - と一緒に使えません（PDF を組むには HTML のファイルが要ります）"
                    .to_owned(),
            ));
        }
        match &profile.pdf_command {
            Some(argv) => Some(argv.clone()),
            None => {
                return Err(CliError::Refused(format!(
                    "{BOOK_PROFILE} に pdf_command（PDF を組むコマンド）がありません"
                )));
            }
        }
    } else {
        None
    };
    if args.horizontal {
        profile.vertical = false;
    }
    if args.no_notes {
        profile.notes = false;
    }
    let targets: Vec<ReadingTarget> = match (&args.route, &args.ending) {
        (Some(name), _) => vec![ReadingTarget::Route { name: name.clone() }],
        (None, Some(id)) => vec![ReadingTarget::Ending { id: id.clone() }],
        (None, None) => reading_choices(&ir)
            .into_iter()
            .map(|c| c.target)
            .filter(|t| !matches!(t, ReadingTarget::Ending { .. }))
            .collect(),
    };
    if targets.is_empty() {
        return Err(CliError::Refused("シーンがありません".to_owned()));
    }
    let single = args.route.is_some() || args.ending.is_some();
    if args.output.is_some() && !single {
        return Err(CliError::Refused(
            "-o は --route か --ending と一緒に使います（1つの経路だけを書き出すとき）".to_owned(),
        ));
    }
    let modified = scn_lang::provenance::now();
    let mut out = io::stdout().lock();
    for target in &targets {
        let reading = read(&project, &ir, target, &Variables::new());
        let label = target_label(&ir, target);
        if let Some(message) = &reading.message {
            if single {
                return Err(CliError::Refused(format!("{label}：{message}")));
            }
            eprintln!("scn: {label}：{message}");
            continue;
        }
        let (bytes, default) = if print {
            (
                print_html(&project, &reading, &label, &profile).into_bytes(),
                book_path(dir, PRINT_DIR, &label, "html"),
            )
        } else {
            (
                epub(&project, &reading, &label, &profile, &modified)
                    .map_err(|e| CliError::Refused(e.to_string()))?,
                book_path(dir, EPUB_DIR, &label, "epub"),
            )
        };
        if args.output.as_deref() == Some(Path::new("-")) {
            return finish(out.write_all(&bytes), code);
        }
        let path = args.output.clone().unwrap_or(default);
        write_book(&path, &bytes).map_err(CliError::Project)?;
        if let Err(e) = writeln!(out, "{}（{}）", path.display(), reading.stop) {
            return finish(Err(e), code);
        }
        if let Some(argv) = &typeset {
            let pdf = path.with_extension("pdf");
            eprintln!("scn: 実行します：{}", scn_ext::plugin::command_line(argv));
            scn_ext::plugin::typeset(dir, argv, profile.pdf_timeout, &path, &pdf, false)
                .map_err(|e| CliError::Refused(e.to_string()))?;
            if let Err(e) = writeln!(out, "{}", pdf.display()) {
                return finish(Err(e), code);
            }
        }
    }
    if print && typeset.is_none() {
        if profile.pdf_command.is_some() {
            eprintln!("scn: --typeset で {BOOK_PROFILE} の pdf_command を実行して PDF を組みます");
        } else {
            eprintln!(
                "scn: PDF は CSS 組版ツールで組みます（例：vivliostyle build <HTML> -o <PDF>。\
                 {BOOK_PROFILE} の pdf_command に書けば --typeset で組めます）"
            );
        }
    }
    Ok(code)
}

/// `scn export <プロファイル名>`：作品フォルダの出力プロファイル `export/<名前>.yaml` のプラグインで書き出す
/// （T3-14、D075）。テンプレートは書いたファイルを、外部コマンドは書き出し先のフォルダを出す。外部コマンドの
/// 標準出力と標準エラーはそのまま流す。プロファイルやテンプレートの誤り、コマンドの失敗は2。
pub(crate) fn run_export_plugin(raw: &[OsString]) -> Result<u8, CliError> {
    use scn_ext::plugin::{
        PluginError, PluginKind, command_line, export_command, list_plugins, read_plugin,
        render_template, write_output,
    };
    let Some(name) = raw.first().and_then(|n| n.to_str()) else {
        return Err(CliError::Refused(
            "プロファイルの名前は UTF-8 の文字で書きます".to_owned(),
        ));
    };
    // 使い方の表示は `scn export <名前>` にする。
    let shown = std::iter::once(OsString::from(format!("scn export {name}")))
        .chain(raw.iter().skip(1).cloned());
    let args = match PluginArgs::try_parse_from(shown) {
        Ok(args) => args,
        Err(e) => {
            let _ = e.print();
            return Ok(if e.use_stderr() { FAILURE } else { SUCCESS });
        }
    };
    let dir = args.project.as_path();
    let project = load_project(dir).map_err(CliError::Project)?;
    let plugin = read_plugin(dir, name).map_err(|e| {
        let mut message = e.to_string();
        if matches!(e, PluginError::Missing(_)) {
            let names: Vec<String> = list_plugins(dir).into_iter().map(|(n, _)| n).collect();
            if names.is_empty() {
                message.push_str("（プラグインのプロファイルはありません）");
            } else {
                message.push_str(&format!(
                    "（プラグインのプロファイル：{}）",
                    names.join("、")
                ));
            }
        }
        CliError::Refused(message)
    })?;
    for problem in &plugin.problems {
        eprintln!("scn: {}：{problem}", plugin.profile);
    }
    let ir = analyze_for_export(&project, args.no_ai_drafts);
    let code = exit_code(&ir.diagnostics);
    match &plugin.kind {
        PluginKind::Template { .. } => {
            let text = render_template(dir, &plugin, &project, &ir)
                .map_err(|e| CliError::Refused(e.to_string()))?;
            let mut out = io::stdout().lock();
            match args.output.as_deref() {
                Some(path) if path == Path::new("-") => {
                    finish(out.write_all(text.as_bytes()), code)
                }
                output => {
                    let path = output.map_or_else(|| dir.join(&plugin.output), Path::to_owned);
                    write_output(&path, &text).map_err(|e| CliError::Refused(e.to_string()))?;
                    finish(writeln!(out, "{}", path.display()), code)
                }
            }
        }
        PluginKind::Command { argv } => {
            if args.output.as_deref() == Some(Path::new("-")) {
                return Err(CliError::Refused(
                    "外部コマンドの -o は書き出し先のフォルダです（- は使えません）".to_owned(),
                ));
            }
            let path = args
                .output
                .clone()
                .unwrap_or_else(|| dir.join(&plugin.output));
            eprintln!("scn: 実行します：{}", command_line(argv));
            export_command(dir, &plugin, &ir, &path, false)
                .map_err(|e| CliError::Refused(e.to_string()))?;
            finish(writeln!(io::stdout().lock(), "{}", path.display()), code)
        }
    }
}

pub(crate) fn run_export_renpy(
    dir: &Path,
    output: Option<&Path>,
    no_ai_drafts: bool,
) -> Result<u8, CliError> {
    use scn_ext::renpy::{RENPY_PROFILE, export_renpy, read_profile, write_renpy};
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze_for_export(&project, no_ai_drafts);
    let code = exit_code(&ir.diagnostics);
    let (profile, problems) = read_profile(dir);
    for problem in &problems {
        eprintln!("scn: {RENPY_PROFILE}：{problem}");
    }
    let export = export_renpy(&project, dir, &ir, &profile);
    for warning in &export.warnings {
        eprintln!("scn: {warning}");
    }
    let errors = ir
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error.as_str())
        .count();
    if errors > 0 {
        eprintln!("scn: エラーの診断が {errors} 件あります（scn check で確認できます）");
    }
    let base = write_renpy(dir, &profile, &export, output).map_err(CliError::Project)?;
    finish(
        writeln!(
            io::stdout().lock(),
            "{}（{}ファイル）",
            base.display(),
            export.files.len()
        ),
        code,
    )
}

pub(crate) fn run_export_tyrano(
    dir: &Path,
    output: Option<&Path>,
    no_ai_drafts: bool,
) -> Result<u8, CliError> {
    use scn_ext::tyrano::{TYRANO_PROFILE, export_tyrano, read_profile, write_tyrano};
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze_for_export(&project, no_ai_drafts);
    let code = exit_code(&ir.diagnostics);
    let (profile, problems) = read_profile(dir);
    for problem in &problems {
        eprintln!("scn: {TYRANO_PROFILE}：{problem}");
    }
    let export = export_tyrano(&project, dir, &ir, &profile);
    for warning in &export.warnings {
        eprintln!("scn: {warning}");
    }
    let errors = ir
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error.as_str())
        .count();
    if errors > 0 {
        eprintln!("scn: エラーの診断が {errors} 件あります（scn check で確認できます）");
    }
    let base = write_tyrano(dir, &profile, &export, output).map_err(CliError::Project)?;
    finish(
        writeln!(
            io::stdout().lock(),
            "{}（{}ファイル）",
            base.display(),
            export.files.len()
        ),
        code,
    )
}

pub(crate) fn run_export_utage(
    dir: &Path,
    output: Option<&Path>,
    no_ai_drafts: bool,
) -> Result<u8, CliError> {
    use scn_ext::utage::{UTAGE_PROFILE, export_utage, read_profile, write_utage};
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze_for_export(&project, no_ai_drafts);
    let code = exit_code(&ir.diagnostics);
    let (profile, problems) = read_profile(dir);
    for problem in &problems {
        eprintln!("scn: {UTAGE_PROFILE}：{problem}");
    }
    let export = export_utage(&project, dir, &ir, &profile);
    for warning in &export.warnings {
        eprintln!("scn: {warning}");
    }
    let errors = ir
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error.as_str())
        .count();
    if errors > 0 {
        eprintln!("scn: エラーの診断が {errors} 件あります（scn check で確認できます）");
    }
    let base = write_utage(dir, &profile, &export, output).map_err(CliError::Project)?;
    finish(
        writeln!(
            io::stdout().lock(),
            "{}（{}ファイル）",
            base.display(),
            export.files.len()
        ),
        code,
    )
}
