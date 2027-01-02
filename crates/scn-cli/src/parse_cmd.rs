//! `scn parse`・`ir`・`fmt`・`check`・`graph` サブコマンド（T8-15 / D107）。

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use scn_lang::check::check;
use scn_lang::graph::{Graph, GraphEdge, Level, build_graph};
use scn_lang::index::build_index;
use scn_lang::ir::IrDiagnostic;
use scn_lang::line_id::{LineIdGenerator, assign_line_ids};
use scn_lang::project::SourceFile;
use scn_lang::{LineIndex, ParseOptions, Severity, analyze, load_project, parse, write_source};
use serde::Serialize;

use crate::{CliError, HAS_ERRORS, SUCCESS, display_path, exit_code, finish, join_display};

// ---- scn parse ----

/// JSONで出す診断。IRの診断に、行と列（1から数える。列は文字の数）を足したもの。
#[derive(Serialize)]
struct CliDiagnostic<'a> {
    code: &'a str,
    severity: &'a str,
    file: String,
    line: usize,
    column: usize,
    end_line: usize,
    end_column: usize,
    span: scn_lang::Span,
    message: &'a str,
    /// 診断の行の行ID（`scn check` だけ。行IDが無ければ出さない）。
    #[serde(skip_serializing_if = "Option::is_none")]
    line_id: Option<&'a str>,
}

/// 診断を出すファイルと、位置（行と列）を数える本文。
struct Shown {
    /// 出力するパス。
    file: String,
    text: String,
    diagnostics: Vec<IrDiagnostic>,
}

pub(crate) fn run_parse(file: &Path, json: bool) -> Result<u8, CliError> {
    let text = fs::read_to_string(file).map_err(|source| CliError::Read {
        path: file.to_owned(),
        source,
    })?;
    let shown = file.display().to_string();
    let groups = match find_project_root(file) {
        Some(root) => analyze_in_project(&root, file, text)?,
        None => {
            let diagnostics = parse_alone(&text);
            vec![Shown {
                file: shown.clone(),
                text,
                diagnostics,
            }]
        }
    };

    let all: Vec<&IrDiagnostic> = groups.iter().flat_map(|g| &g.diagnostics).collect();
    let code = if all.iter().any(|d| d.severity == Severity::Error.as_str()) {
        HAS_ERRORS
    } else {
        SUCCESS
    };
    let mut out = io::stdout().lock();
    if json {
        let mut list: Vec<CliDiagnostic<'_>> = Vec::new();
        for group in &groups {
            let index = LineIndex::new(&group.text);
            for d in &group.diagnostics {
                let (line, column) = index.line_col(d.span.start);
                let (end_line, end_column) = index.line_col(d.span.end);
                list.push(CliDiagnostic {
                    code: d.code,
                    severity: d.severity,
                    file: group.file.clone(),
                    line,
                    column,
                    end_line,
                    end_column,
                    span: d.span,
                    message: &d.message,
                    line_id: None,
                });
            }
        }
        let body = serde_json::to_string_pretty(&list).map_err(|e| CliError::Write(e.into()))?;
        finish(writeln!(out, "{body}"), code)
    } else {
        let written = groups.iter().try_for_each(|group| {
            let index = LineIndex::new(&group.text);
            group.diagnostics.iter().try_for_each(|d| {
                let (line, column) = index.line_col(d.span.start);
                writeln!(
                    out,
                    "{}:{line}:{column} {} {}",
                    group.file, d.code, d.message
                )
            })
        });
        let count = |severity: Severity| {
            all.iter()
                .filter(|d| d.severity == severity.as_str())
                .count()
        };
        eprintln!(
            "{shown}：エラー {}件、警告 {}件、情報 {}件",
            count(Severity::Error),
            count(Severity::Warning),
            count(Severity::Info)
        );
        finish(written, code)
    }
}

/// ファイルのあるディレクトリから上へ、`project.toml` のあるディレクトリを探す。
fn find_project_root(file: &Path) -> Option<PathBuf> {
    let file = fs::canonicalize(file).ok()?;
    file.ancestors()
        .skip(1)
        .find(|dir| dir.join("project.toml").is_file())
        .map(Path::to_path_buf)
}

/// プロジェクトの外：構文解析だけを行う（括弧は既定の「」だけ）。
fn parse_alone(text: &str) -> Vec<IrDiagnostic> {
    parse(text, &ParseOptions::default())
        .diagnostics
        .into_iter()
        .map(|d| IrDiagnostic {
            code: d.code.as_str(),
            severity: d.severity().as_str(),
            file: String::new(),
            span: d.span,
            message: d.message,
        })
        .collect()
}

/// プロジェクトの中：プロジェクト全体で解析し、設定ファイルの読み込みの診断（E801〜W804。どの本文の
/// 解析にも響くため）と、そのファイルの診断を返す。ファイルが `story/` の下の `*.scn` でなくても、
/// プロジェクトの本文に加えて解析する。
fn analyze_in_project(root: &Path, file: &Path, text: String) -> Result<Vec<Shown>, CliError> {
    let mut project = load_project(root).map_err(CliError::Project)?;
    let relative = fs::canonicalize(file)
        .ok()
        .and_then(|f| f.strip_prefix(root).ok().map(Path::to_path_buf))
        .map(|p| {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default();
    // 読み込んだあとで内容が変わっていても、表示と解析に同じ内容を使う。
    match project.files.iter_mut().find(|f| f.path == relative) {
        Some(existing) => existing.text.clone_from(&text),
        None => {
            project.files.push(SourceFile {
                path: relative.clone(),
                text: text.clone(),
            });
            project.files.sort_by(|a, b| a.path.cmp(&b.path));
        }
    }
    let loaded = project.load_diagnostics.len();
    let ir = analyze(&project);
    let shown_root = typed_root(file, &relative).unwrap_or_else(|| root.to_path_buf());

    // IRの診断は、読み込みの診断が先に並ぶ（`analyze`）。
    let mut groups: Vec<Shown> = Vec::new();
    let mut own = Vec::new();
    for (i, d) in ir.diagnostics.into_iter().enumerate() {
        if i < loaded && (d.file == relative || !d.file.starts_with("story/")) {
            match groups.iter_mut().find(|g| g.file == d.file) {
                Some(group) => group.diagnostics.push(d),
                None => groups.push(Shown {
                    file: d.file.clone(),
                    text: fs::read(root.join(&d.file))
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                        .unwrap_or_default(),
                    diagnostics: vec![d],
                }),
            }
            continue;
        }
        if i >= loaded && d.file == relative {
            own.push(d);
        }
    }
    for group in &mut groups {
        group.file = join_display(&shown_root, &group.file);
    }
    groups.push(Shown {
        file: file.display().to_string(),
        text,
        diagnostics: own,
    });
    Ok(groups)
}

/// 引数のパスから、プロジェクトのフォルダを、引数と同じ書き方で求める
/// （`samples/houkago/story/a.scn` と `story/a.scn` なら `samples/houkago`）。求められなければ `None`。
fn typed_root(file: &Path, relative: &str) -> Option<PathBuf> {
    let mut root = file.to_path_buf();
    for part in relative.rsplit('/') {
        if root.file_name()? != part {
            return None;
        }
        root.pop();
    }
    Some(root)
}

// ---- scn ir ----

pub(crate) fn run_ir(dir: &Path, compact: bool) -> Result<u8, CliError> {
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze(&project);
    let body = if compact {
        serde_json::to_string(&ir)
    } else {
        serde_json::to_string_pretty(&ir)
    }
    .map_err(|e| CliError::Write(e.into()))?;
    finish(
        writeln!(io::stdout().lock(), "{body}"),
        exit_code(&ir.diagnostics),
    )
}

// ---- scn fmt ----

/// 行IDを付けた（`--check` では、付ける）行。行と列は1から数える（列は文字の数）。
#[derive(Serialize, Clone)]
struct FmtEntry {
    /// 引数のフォルダにプロジェクトのフォルダからの相対パスをつなげたもの（`.` なら相対パスだけ）。
    file: String,
    line: usize,
    column: usize,
    /// 付けた行ID。`--check` では無い。
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
}

/// 付けた行IDは、ファイルを1つ書くたびに、その分を出す。途中のファイルで書き込みに失敗しても、
/// 書き終えたファイルの行IDは出してから終了コード2で終える（AIの出自の記録に使うため。D041）。
pub(crate) fn run_fmt(
    dir: &Path,
    check: bool,
    json: bool,
    provenance: Option<(&str, &str)>,
) -> Result<u8, CliError> {
    let project = load_project(dir).map_err(CliError::Project)?;
    // 台詞の括弧が既定に戻っていると、複数行の台詞の途中の行にも行IDを付けてしまう（D042、D045）。
    if project.has_reading_errors() {
        let text = fs::read(dir.join("project.toml"))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let index = LineIndex::new(&text);
        let shown = display_path(dir, "project.toml");
        for d in project
            .load_diagnostics
            .iter()
            .filter(|d| d.file == "project.toml")
        {
            let (line, column) = index.line_col(d.diag.span.start);
            eprintln!(
                "{shown}:{line}:{column} {} {}",
                d.diag.code.as_str(),
                d.diag.message
            );
        }
        return Err(CliError::Refused(
            "project.toml の format_version か [dialogue] を書かれたとおりに読めないので、行IDを付けません（台詞の括弧が既定に戻るため）".into(),
        ));
    }
    let results = assign_line_ids(&project, &mut LineIdGenerator::new());
    let mut out = io::stdout().lock();
    let mut done: Vec<FmtEntry> = Vec::new();
    let mut failure = None;
    for result in &results {
        if !check && let Err(e) = write_source(dir, &result.path, &result.text) {
            failure = Some(CliError::Project(e));
            break;
        }
        let original = project
            .files
            .iter()
            .find(|f| f.path == result.path)
            .map(|f| f.text.as_str())
            .unwrap_or_default();
        let index = LineIndex::new(original);
        let shown = display_path(dir, &result.path);
        let entries: Vec<FmtEntry> = result
            .assigned
            .iter()
            .map(|assigned| {
                let (line, column) = index.line_col(assigned.offset);
                FmtEntry {
                    file: shown.clone(),
                    line,
                    column,
                    id: (!check).then(|| assigned.id.clone()),
                }
            })
            .collect();
        // 書いたファイルの行IDは、出力に失敗しても出自の記録に書き足せるよう、先に覚える。
        done.extend(entries.iter().cloned());
        if !json {
            let written = entries.iter().try_for_each(|e| match &e.id {
                Some(id) => writeln!(out, "{}:{}:{} ^{id}", e.file, e.line, e.column),
                None => writeln!(out, "{}:{}:{} 行IDがありません", e.file, e.line, e.column),
            });
            if let Err(e) = written
                && e.kind() != io::ErrorKind::BrokenPipe
            {
                failure = Some(CliError::Write(e));
                break;
            }
        }
    }

    if json {
        let body = serde_json::to_string_pretty(&done).map_err(|e| CliError::Write(e.into()))?;
        let written = writeln!(out, "{body}");
        if let Err(e) = written
            && e.kind() != io::ErrorKind::BrokenPipe
        {
            // 出力に失敗しても、書いたファイルの出自は下で書き足す（先の誤りがあれば、それを残す）。
            failure.get_or_insert(CliError::Write(e));
        }
    }
    // 付けた行IDを、AIが書いた行として出自の記録に書き足す（T3-4、D065。書き終えたファイルの分だけ）。
    if let Some((task, model)) = provenance
        && !check
    {
        let at = scn_lang::provenance::now();
        let records: Vec<scn_lang::provenance::Record> = done
            .iter()
            .filter_map(|e| e.id.clone())
            .map(|line| scn_lang::provenance::Record {
                line,
                origin: scn_lang::provenance::AI.to_owned(),
                task: task.to_owned(),
                model: model.to_owned(),
                at: at.clone(),
                ..scn_lang::provenance::Record::default()
            })
            .collect();
        match scn_lang::provenance::append_provenance(dir, &records) {
            Ok(()) if !records.is_empty() => eprintln!(
                "出自を記録しました：{}件（{}）",
                records.len(),
                scn_lang::provenance::PROVENANCE_FILE
            ),
            Ok(()) => {}
            // 書き込みの誤りが先にあれば、それを返す（出自の誤りは通知するだけ）。
            Err(e) if failure.is_some() => eprintln!("scn: 出自を記録できませんでした：{e}"),
            Err(e) => return Err(CliError::Project(e)),
        }
    }
    if let Some(e) = failure {
        if !done.is_empty() {
            eprintln!(
                "scn: 書き終えたファイルには行IDを付けました：{}件",
                done.len()
            );
        }
        return Err(e);
    }
    if done.is_empty() {
        eprintln!("行IDの無い行はありません");
    } else if check {
        eprintln!("行IDの無い行：{}件", done.len());
    } else {
        eprintln!(
            "行IDを付けました：{}件（{}ファイル）",
            done.len(),
            results.len()
        );
    }
    Ok(if check && !done.is_empty() {
        HAS_ERRORS
    } else {
        SUCCESS
    })
}

// ---- scn check ----

/// プロジェクト全体を検証する。読み込みの診断を先に、続けて本文のファイル（プロジェクトの順）、
/// ほかのファイル（パスの順）の診断を、位置の順に出す。
pub(crate) fn run_check(dir: &Path, stage: u8, json: bool) -> Result<u8, CliError> {
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze(&project);
    let index = build_index(&project, &ir);
    let loaded = project.load_diagnostics.len();
    let mut rest: Vec<IrDiagnostic> = ir.diagnostics.iter().skip(loaded).cloned().collect();
    rest.extend(check(&project, &ir, &index));
    // 検証の段階2（自動巡回。T3-2、D063）。
    let report = (stage >= 2).then(|| scn_lang::playthrough::stage2(&project, &ir));
    if let Some(report) = &report {
        rest.extend(report.diagnostics.iter().cloned());
    }
    let rank = |file: &str| {
        project
            .files
            .iter()
            .position(|f| f.path == file)
            .map_or((1, usize::MAX), |i| (0, i))
    };
    rest.sort_by(|a, b| {
        (rank(&a.file), &a.file, a.span.start).cmp(&(rank(&b.file), &b.file, b.span.start))
    });
    let diagnostics: Vec<IrDiagnostic> = ir
        .diagnostics
        .iter()
        .take(loaded)
        .cloned()
        .chain(rest)
        .collect();

    // 位置を数える本文。本文のファイルは読み込んだもの、ほかはディスクから読む。
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    for d in &diagnostics {
        if !texts.contains_key(&d.file) {
            let text = match project.files.iter().find(|f| f.path == d.file) {
                Some(f) => f.text.clone(),
                None => fs::read(dir.join(&d.file))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default(),
            };
            texts.insert(d.file.clone(), text);
        }
    }
    // 行と列は、ファイルごとに1回だけ作った `LineIndex` で数える。
    let line_indexes: BTreeMap<&str, LineIndex<'_>> = texts
        .iter()
        .map(|(file, text)| (file.as_str(), LineIndex::new(text)))
        .collect();
    let line_col = |d: &IrDiagnostic, offset: usize| {
        line_indexes
            .get(d.file.as_str())
            .map_or((1, 1), |index| index.line_col(offset))
    };
    // 行IDは、ファイルごとに位置の順に並べて、二分探索で引く（行IDの付く行は重ならない）。
    let mut line_ids: BTreeMap<&str, Vec<(usize, usize, &str)>> = BTreeMap::new();
    for l in &index.line_ids {
        line_ids.entry(l.location.file.as_str()).or_default().push((
            l.location.span.start,
            l.location.span.end,
            l.id.as_str(),
        ));
    }
    for list in line_ids.values_mut() {
        list.sort_unstable();
    }
    let line_id = |d: &IrDiagnostic| {
        let list = line_ids.get(d.file.as_str())?;
        let at = list.partition_point(|(start, _, _)| *start <= d.span.start);
        let (start, end, id) = list.get(at.checked_sub(1)?)?;
        (*start <= d.span.start && d.span.start <= *end).then_some(*id)
    };

    let code = exit_code(&diagnostics);
    let mut out = io::stdout().lock();
    if json {
        let list: Vec<CliDiagnostic<'_>> = diagnostics
            .iter()
            .map(|d| {
                let (line, column) = line_col(d, d.span.start);
                let (end_line, end_column) = line_col(d, d.span.end);
                CliDiagnostic {
                    code: d.code,
                    severity: d.severity,
                    file: display_path(dir, &d.file),
                    line,
                    column,
                    end_line,
                    end_column,
                    span: d.span,
                    message: &d.message,
                    line_id: line_id(d),
                }
            })
            .collect();
        let body = match &report {
            // 段階2では、診断と自動巡回の結果を1つの対応表にする。
            Some(report) => serde_json::to_string_pretty(&serde_json::json!({
                "diagnostics": list,
                "playthrough": report,
            })),
            None => serde_json::to_string_pretty(&list),
        }
        .map_err(|e| CliError::Write(e.into()))?;
        return finish(writeln!(out, "{body}"), code);
    }
    let written = diagnostics.iter().try_for_each(|d| {
        let (line, column) = line_col(d, d.span.start);
        let shown = display_path(dir, &d.file);
        match line_id(d) {
            Some(id) => writeln!(
                out,
                "{shown}:{line}:{column} {} {} ^{id}",
                d.code, d.message
            ),
            None => writeln!(out, "{shown}:{line}:{column} {} {}", d.code, d.message),
        }
    });
    let count = |severity: Severity| {
        diagnostics
            .iter()
            .filter(|d| d.severity == severity.as_str())
            .count()
    };
    if let Some(report) = &report {
        print_playthrough(report);
    }
    eprintln!(
        "エラー {}件、警告 {}件、情報 {}件",
        count(Severity::Error),
        count(Severity::Warning),
        count(Severity::Info)
    );
    finish(written, code)
}

/// 自動巡回の結果（カバレッジ、エンディングごとの到達条件、変数ごとの出た値）を標準エラーに出す。
fn print_playthrough(report: &scn_lang::playthrough::Playthrough) {
    eprintln!(
        "自動巡回：状態 {}、周回の始め方 {}、シーン {}/{}、選べた選択肢 {}/{}",
        report.states,
        report.starts,
        report.scenes.reached,
        report.scenes.total,
        report.options.reached,
        report.options.total
    );
    if let Some(limit) = &report.limit {
        eprintln!("自動巡回を調べきれませんでした：{limit}（W506・W507・W509 は出していません）");
    }
    for ending in &report.endings {
        if !ending.reached {
            // 調べきれなかったときは「着かない」と言わない。
            let state = if report.complete {
                "着かない"
            } else {
                "見つかっていない"
            };
            eprintln!("エンディング {}（{}）：{state}", ending.id, ending.scene);
            continue;
        }
        let example = scn_lang::playthrough::example_text(&ending.example);
        let values: Vec<String> = ending
            .values
            .iter()
            .map(|(k, v)| {
                let mut shown: Vec<String> = v
                    .iter()
                    .map(|v| serde_json::to_string(v).unwrap_or_default())
                    .collect();
                if ending.more.contains(k) {
                    shown.push("…".to_owned());
                }
                format!("{k} = {}", shown.join(" | "))
            })
            .collect();
        eprintln!(
            "エンディング {}（{}）：着く（状態 {}。例：{example}）{}",
            ending.id,
            ending.scene,
            ending.states,
            if values.is_empty() {
                String::new()
            } else {
                format!("　{}", values.join("、"))
            }
        );
    }
    for (var, seen) in &report.variables {
        let mut shown: Vec<String> = seen
            .values
            .iter()
            .map(|v| serde_json::to_string(v).unwrap_or_default())
            .collect();
        if seen.more {
            shown.push("…".to_owned());
        }
        eprintln!(
            "変数 {var}：{}{}",
            shown.join(" | "),
            if seen.flow {
                ""
            } else {
                "（流れに関わらないので、まとめた経路の先の値は数えていません）"
            }
        );
    }
}

// ---- scn graph ----

/// `--level` の値。
#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum GraphLevel {
    /// シーンごと
    Scene,
    /// 章（ファイル）ごと
    Chapter,
    /// ルートごと
    Route,
}

impl From<GraphLevel> for Level {
    fn from(level: GraphLevel) -> Self {
        match level {
            GraphLevel::Scene => Level::Scene,
            GraphLevel::Chapter => Level::Chapter,
            GraphLevel::Route => Level::Route,
        }
    }
}

pub(crate) fn run_graph(dir: &Path, level: Level, json: bool) -> Result<u8, CliError> {
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze(&project);
    let index = build_index(&project, &ir);
    let graph = build_graph(&ir, &index, level);
    let mut out = io::stdout().lock();
    if json {
        let body = serde_json::to_string_pretty(&graph).map_err(|e| CliError::Write(e.into()))?;
        return finish(writeln!(out, "{body}"), SUCCESS);
    }
    finish(write_graph(&mut out, dir, &graph), SUCCESS)
}

/// 構造の一覧を、人が読む形で書く。
fn write_graph(out: &mut impl Write, dir: &Path, graph: &Graph) -> io::Result<()> {
    for group in &graph.groups {
        match graph.level {
            Level::Scene => {
                let mut notes = Vec::new();
                if let Some(file) = &group.file {
                    notes.push(display_path(dir, file));
                }
                if let Some(route) = &group.route {
                    notes.push(format!("ルート {route}"));
                }
                if let Some(status) = &group.status {
                    notes.push(status.clone());
                }
                if group.is_stub == Some(true) {
                    notes.push("スタブ".into());
                }
                writeln!(
                    out,
                    "{} {}（{}）",
                    group.id.as_deref().unwrap_or_default(),
                    group.title.as_deref().unwrap_or_default(),
                    notes.join("、")
                )?;
            }
            Level::Chapter => writeln!(
                out,
                "{}（シーン {}）",
                display_path(dir, group.id.as_deref().unwrap_or_default()),
                group.scenes.join("、")
            )?,
            Level::Route => writeln!(
                out,
                "{}（シーン {}）",
                group
                    .id
                    .as_deref()
                    .map_or("ルートなし".to_owned(), |r| format!("ルート {r}")),
                group.scenes.join("、")
            )?,
        }
        for edge in &group.exits {
            writeln!(out, "  {}", edge_text(dir, graph.level, edge))?;
        }
        if !group.endings.is_empty() {
            writeln!(out, "  @エンディング {}", group.endings.join("、"))?;
        }
        if !group.reads.is_empty() {
            writeln!(out, "  読む：{}", group.reads.join("、"))?;
        }
        if !group.writes.is_empty() {
            writeln!(out, "  書く：{}", group.writes.join("、"))?;
        }
    }
    Ok(())
}

/// 辺を1行にする（`-> s014（選択肢「黙ってうなずく」 if 勇気 >= 2）`）。章とルートの粒度では、
/// 出るシーンと、行き先のまとまりも書く。
fn edge_text(dir: &Path, level: Level, edge: &GraphEdge) -> String {
    let arrow = if edge.kind == "call" { "@呼出" } else { "->" };
    let target = match level {
        Level::Scene => format!("{arrow} {}", edge.to),
        Level::Chapter | Level::Route => format!("{} {arrow} {}", edge.from, edge.to),
    };
    let cond = edge
        .cond_text
        .as_deref()
        .map(|c| format!(" if {c}"))
        .unwrap_or_default();
    let via = match edge.via {
        "choice" => format!(
            "（選択肢「{}」{cond}）",
            edge.label.as_deref().unwrap_or_default()
        ),
        // `if` は `@if` と `@elif` の両方の枝（いちばん内側の文脈だけ。D044）。
        "if" => format!("（条件 {}）", edge.cond_text.as_deref().unwrap_or_default()),
        "else" => "（@else の枝）".into(),
        _ => String::new(),
    };
    let group = match (level, &edge.to_group) {
        (_, _) if !edge.to_exists => " ※シーンがありません".to_owned(),
        (Level::Scene, _) => String::new(),
        (Level::Chapter, Some(file)) => format!(" → {}", display_path(dir, file)),
        (Level::Route, Some(route)) => format!(" → ルート {route}"),
        (_, None) => " → ルートなし".to_owned(),
    };
    format!("{target}{via}{group}")
}
