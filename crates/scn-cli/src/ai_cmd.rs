//! `scn ai context`・`scn mcp`・`scn provenance` サブコマンド（T8-15 / D107）。

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use scn_lang::{LineIndex, analyze, load_project};
use serde::Serialize;

use crate::{CliError, HAS_ERRORS, SUCCESS, display_path, finish};

// ---- scn provenance ----

/// JSONで出す、AIの行。
#[derive(Serialize)]
struct CliProvenance<'a> {
    file: String,
    line: usize,
    column: usize,
    id: &'a str,
    /// 項目の行（企画書と設定DBのエントリ。T4-3）のキー。本文の行では書かない。
    #[serde(skip_serializing_if = "str::is_empty")]
    key: &'a str,
    scene: &'a str,
    origin: &'a str,
    task: &'a str,
    model: &'a str,
    at: &'a str,
    text: &'a str,
}

/// `scn ai context`：タスクの文脈を組み立てて出す。あらまし（節、削った節、通知）は標準エラーに、指示と依頼は
/// 標準出力に。実行できない（入りきらない、シーンが要る）ときは終了コード1。
/// `tokens`・`output_tokens` は `--tokens`・`--output-tokens`（省くと接続先の値）。
#[allow(clippy::too_many_arguments)]
pub(crate) struct AiContextArgs<'a> {
    pub(crate) scene: Option<&'a str>,
    pub(crate) route: Option<&'a str>,
    pub(crate) entry: Option<&'a str>,
    pub(crate) partner: Option<&'a str>,
    pub(crate) change: Option<&'a str>,
    pub(crate) message: Option<&'a str>,
    pub(crate) line: Option<&'a str>,
    pub(crate) code: Option<&'a str>,
    pub(crate) source: Option<&'a str>,
    pub(crate) strict_line_scope: bool,
    pub(crate) lang: Option<&'a str>,
    pub(crate) include_commented: bool,
    pub(crate) tokens: Option<u64>,
    pub(crate) output_tokens: Option<u64>,
    pub(crate) json: bool,
}

pub(crate) fn run_ai_context(
    dir: &Path,
    task_id: &str,
    args: AiContextArgs<'_>,
) -> Result<u8, CliError> {
    let AiContextArgs {
        scene,
        route,
        entry,
        partner,
        change,
        message,
        line,
        code,
        source,
        strict_line_scope,
        lang,
        include_commented,
        tokens,
        output_tokens,
        json,
    } = args;
    use scn_ai as ai;
    let project = load_project(dir).map_err(CliError::Project)?;
    if project.broken_ai_tasks.iter().any(|id| id == task_id) {
        return Err(CliError::Refused(format!(
            "ai/{task_id}.yaml に誤りがあるため読めません（scn check で確認します）"
        )));
    }
    let tasks = ai::effective_tasks_for(&project);
    let Some(task) = tasks.iter().find(|t| t.id == task_id) else {
        let names: Vec<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
        return Err(CliError::Refused(format!(
            "ai/{task_id}.yaml がありません（タスク：{}）",
            if names.is_empty() {
                "なし".to_owned()
            } else {
                names.join("、")
            }
        )));
    };
    // 接続先の値（CLI は端末の上書き `ai.toml` を読まない。組み込みの local・cloud も含む）。`--tokens` と
    // `--output-tokens` がそれぞれ上書きする。
    let machine = ai::MachineSettings::default();
    let decls = ai::effective_decls_for(&project.settings);
    let name = task.model.clone().or_else(|| {
        ai::effective_default_connection(&project.settings.ai, &decls, &machine).map(str::to_owned)
    });
    let selected_decl = name
        .as_deref()
        .and_then(|name| decls.iter().find(|d| d.name == name));
    let resolved = selected_decl.map(|d| ai::resolve_for_models(d, &machine));
    let resolved_conn = match resolved {
        Some(Ok(conn)) => Some(conn),
        Some(Err(problem)) => {
            if tokens.is_none() {
                eprintln!(
                    "{problem}。コンテキスト長を {} とします",
                    ai::DEFAULT_CONTEXT_TOKENS
                );
            }
            None
        }
        None => {
            if tokens.is_none() {
                eprintln!(
                    "接続先「{}」が project.toml にありません。コンテキスト長を {} とします",
                    name.as_deref().unwrap_or("（なし）"),
                    ai::DEFAULT_CONTEXT_TOKENS
                );
            }
            None
        }
    };
    let connection = resolved_conn.as_ref().map(ai::Connection::budget);
    let budget = ai::TokenBudget {
        context_tokens: tokens
            .or(connection.map(|c| c.context_tokens))
            .unwrap_or(ai::DEFAULT_CONTEXT_TOKENS),
        output_tokens: output_tokens.or(connection.and_then(|c| c.output_tokens)),
    };
    let ir = analyze(&project);
    let mut sources = ai::read_sources(dir);
    let has_finding_flags = message.is_some()
        || line.is_some()
        || code.is_some()
        || source.is_some()
        || strict_line_scope;
    let task = &if task.output == ai::TaskOutput::Translations {
        let Some(target_lang) = lang.map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(CliError::Refused(
                "translate_scene では --lang <言語コード> を指定してください（例：--lang en）"
                    .to_owned(),
            ));
        };
        let Some(sc) = scene.map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(CliError::Refused(
                "translate_scene では --scene <シーンID> を指定してください".to_owned(),
            ));
        };
        sources.production = ai::ProductionSnapshot::load(dir, Some(target_lang), false);
        let req = ai::TranslateRequest {
            kind: "translate_scene".to_owned(),
            lang: target_lang.to_owned(),
            lang_label: None,
            mode: ai::TranslateMode::UntranslatedAndStale,
            line_ids: None,
            instructions: change.map(str::to_owned),
        };
        match ai::plan_translation_task(
            &project,
            &ir,
            &sources,
            task,
            sc,
            &req,
            budget.output() as usize,
        )
        .map_err(CliError::Refused)?
        {
            ai::ProductionPlanOutcome::NoTargets { reason } => {
                if json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "nothing_to_do": true,
                            "reason": reason,
                        })
                    );
                } else {
                    eprintln!("{reason}");
                }
                return Ok(SUCCESS);
            }
            ai::ProductionPlanOutcome::Ready(planned) => planned.task,
        }
    } else if task.output == ai::TaskOutput::ActingNotes {
        let Some(sc) = scene.map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(CliError::Refused(
                "acting_notes では --scene <シーンID> を指定してください".to_owned(),
            ));
        };
        sources.production = ai::ProductionSnapshot::load(dir, None, true);
        let req = ai::ActingNotesRequest {
            kind: "acting_notes".to_owned(),
            scope: ai::ActingNotesScope::DialogueOnly,
            only_uncommented: !include_commented,
            speakers: None,
            direction: change.map(str::to_owned),
            line_ids: None,
        };
        match ai::plan_acting_notes_task(
            &project,
            &ir,
            &sources,
            task,
            sc,
            &req,
            budget.output() as usize,
        )
        .map_err(CliError::Refused)?
        {
            ai::ProductionPlanOutcome::NoTargets { reason } => {
                if json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "nothing_to_do": true,
                            "reason": reason,
                        })
                    );
                } else {
                    eprintln!("{reason}");
                }
                return Ok(SUCCESS);
            }
            ai::ProductionPlanOutcome::Ready(planned) => planned.task,
        }
    } else if task.id == "finding_fix_scene" {
        if entry.is_some() {
            eprintln!("finding_fix_scene では --entry を使いません");
        }
        if partner.is_some() {
            eprintln!("finding_fix_scene では --partner を使いません");
        }
        ai::with_finding_fix_scene_request(
            task,
            &project,
            &ir,
            &ai::FindingFixSceneRequest {
                source: source.unwrap_or("cli").to_owned(),
                scene: scene.unwrap_or_default().to_owned(),
                line: line.map(str::to_owned),
                excerpt: None,
                code: code.map(str::to_owned),
                message: message.unwrap_or_default().to_owned(),
                hint: change.map(str::to_owned),
                strict_line_scope,
            },
        )
        .map_err(CliError::Refused)?
    } else if let Some(entry_path) = entry {
        if has_finding_flags {
            eprintln!(
                "{} では --message/--line/--code/--source/--strict-line-scope を使いません",
                task.id
            );
        }
        match task.output {
            ai::TaskOutput::FieldCandidates => {
                let req = if task.id == "character_overhaul" {
                    ai::FieldCandidatesRequest::Overhaul(ai::EntryOverhaulRequest {
                        entry: entry_path.to_owned(),
                        direction: change.unwrap_or_default().to_owned(),
                        ..Default::default()
                    })
                } else {
                    ai::FieldCandidatesRequest::Candidates(ai::EntryCandidatesRequest {
                        entry: entry_path.to_owned(),
                        direction: change.map(str::to_owned),
                        ..Default::default()
                    })
                };
                ai::with_field_candidates_request(task, &project, &req)
                    .map_err(CliError::Refused)?
            }
            ai::TaskOutput::EntryQuestions => ai::with_entry_questions_request(
                task,
                &project,
                &ai::EntryQuestionsRequest {
                    entry: entry_path.to_owned(),
                    focus: change.map(str::to_owned),
                    ..Default::default()
                },
            )
            .map_err(CliError::Refused)?,
            ai::TaskOutput::Dialogue => ai::with_dialogue_request(
                task,
                &project,
                &ai::DialogueRequest {
                    entry: entry_path.to_owned(),
                    partner_entry: partner.map(str::to_owned),
                    topic: change.map(str::to_owned),
                    ..Default::default()
                },
            )
            .map_err(CliError::Refused)?,
            ai::TaskOutput::ImpactFindings => ai::with_impact_scan_request(
                task,
                &project,
                &ai::ImpactScanRequest {
                    entry: entry_path.to_owned(),
                    change_summary: change.map(str::to_owned),
                    ..Default::default()
                },
            )
            .map_err(CliError::Refused)?,
            ai::TaskOutput::Diff
                if task.id == "impact_fix_scene"
                    || task.context.contains(&ai::ContextItem::TargetEntry) =>
            {
                ai::with_impact_fix_scene_request(
                    task,
                    &project,
                    &ai::ImpactFixSceneRequest {
                        entry: entry_path.to_owned(),
                        scene: scene.unwrap_or_default().to_owned(),
                        message: change.unwrap_or_default().to_owned(),
                        ..Default::default()
                    },
                )
                .map_err(CliError::Refused)?
            }
            ai::TaskOutput::Entries => {
                if change.is_some() {
                    eprintln!("{} では --change を使いません", task.id);
                }
                ai::with_entry_target(task, &project, entry_path).map_err(CliError::Refused)?
            }
            _ => {
                eprintln!(
                    "{} は対象の設定DBエントリを使うタスクではないので、--entry を使いません",
                    task.id
                );
                if change.is_some() {
                    eprintln!("{} では --change を使いません", task.id);
                }
                task.clone()
            }
        }
    } else {
        if has_finding_flags {
            eprintln!(
                "{} では --message/--line/--code/--source/--strict-line-scope を使いません",
                task.id
            );
        }
        if partner.is_some() {
            eprintln!("--partner は --entry と一緒に指定します");
        }
        if change.is_some() {
            eprintln!("--change は --entry と一緒に指定します");
        }
        match route {
            Some(route) if ai::is_skeleton(task) => ai::with_route(task, route),
            // あらすじのタスク（T4-37）は対象のルートのあらすじを書く。
            Some(route) if task.output == ai::TaskOutput::Plot => ai::with_plot_request(
                task,
                &ai::PlotRequest {
                    route: Some(route.to_owned()),
                    ..Default::default()
                },
            ),
            // カード案（T4-38）は、そのルートの列で、--scene のカードの差し替えの案。
            Some(route) if task.output == ai::TaskOutput::PlotCandidates => ai::with_plot_request(
                task,
                &ai::PlotRequest {
                    route: Some(route.to_owned()),
                    at: scene.map(|s| ai::PlotAt::Replace {
                        scene: s.to_owned(),
                    }),
                    ..Default::default()
                },
            ),
            // ネタ出し（T4-38）は、そのルートの筋に入るネタ。
            Some(route) if task.output == ai::TaskOutput::IdeaCandidates => ai::with_idea_request(
                task,
                &ai::IdeaRequest {
                    route: Some(route.to_owned()),
                    ..Default::default()
                },
            ),
            Some(_) => {
                eprintln!(
                    "{} はルートの骨格・あらすじ・カード案・ネタ出しのタスクではないので、--route を使いません",
                    task.id
                );
                task.clone()
            }
            None => task.clone(),
        }
    };
    let structured = match resolved_conn.as_ref() {
        Some(c) => c.sends_structured_output_for_task(task),
        // `base_url` が端末側 `ai.toml` にあるなどで完全解決できない場合も、`project.toml` 側の
        // `structured_output = true` 指定を尊重して事前確認の指示形式を揃える（T6-03）。
        None => selected_decl.is_some_and(|d| {
            d.structured_output == Some(true) && ai::output_schema_for_task(task).is_some()
        }),
    };
    let assembled = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        task,
        scene,
        budget,
        ai::AssembleOptions {
            prefix_mode: ai::PrefixMode::Compact,
            structured,
            cache_prefix: false,
        },
    );
    let code = if assembled.problem.is_some() {
        HAS_ERRORS
    } else {
        SUCCESS
    };
    let mut out = io::stdout().lock();
    if json {
        let text = serde_json::to_string_pretty(&assembled)
            .map_err(|e| CliError::Write(io::Error::other(e)))?;
        return finish(writeln!(out, "{text}"), code);
    }
    eprintln!(
        "タスク {}（{}）、コンテキスト長 {}、出力トークンの上限 {}、上限 {}、見積もり {}",
        task.id,
        task.name,
        assembled.context_tokens,
        assembled.output_tokens,
        assembled.limit,
        assembled.tokens
    );
    for s in &assembled.sections {
        eprintln!("  入れた：{}（{}）{}", s.title, s.item, s.tokens);
    }
    for t in &assembled.trimmed {
        let how = if t.how == "shortened" {
            "短くした"
        } else {
            "削った"
        };
        eprintln!("  {how}：{}（{}）{}", t.title, t.item, t.tokens);
    }
    for n in &assembled.notes {
        eprintln!("  通知：{n}");
    }
    if let Some(problem) = &assembled.problem {
        eprintln!("実行できません：{problem}");
    }
    if assembled.system.is_empty() {
        // 組み立てる前に止まった（タスクに prompt が無い、シーンが要る）。
        return Ok(code);
    }
    finish(
        write!(
            out,
            "=== system ===\n{}\n\n=== user ===\n{}\n",
            assembled.system, assembled.user
        ),
        code,
    )
}

/// 作品専用の MCP サーバーを標準入出力（stdio JSON-RPC 2.0）で動かす（T5-16、D101）。
pub(crate) fn run_mcp(dir: &Path, read_only: bool) -> Result<u8, CliError> {
    // 起動時に作品フォルダ（project.toml 存在）を確認する。
    let _ = load_project(dir).map_err(CliError::Project)?;
    let server = scn_ext::mcp::McpServer::new(dir.to_owned(), read_only);
    let stdin = io::stdin();
    let stdout = io::stdout();
    server
        .serve(stdin.lock(), stdout.lock())
        .map_err(CliError::Write)?;
    Ok(SUCCESS)
}

/// 外部エージェント等が編集した設定DB・企画書・メモ・あらすじ項目の出自を追記する（T5-16、D101、Y7）。
pub(crate) fn run_provenance_record(
    dir: &Path,
    file: &str,
    keys: &[String],
    origin: &str,
    task: &str,
    model: &str,
    json: bool,
) -> Result<u8, CliError> {
    let _ = load_project(dir).map_err(CliError::Project)?;
    let records =
        scn_lang::provenance::record_field_provenance(dir, file, keys, origin, task, model)
            .map_err(CliError::Project)?;
    let mut out = io::stdout().lock();
    if json {
        let body = serde_json::to_string_pretty(&records).map_err(|e| CliError::Write(e.into()))?;
        return finish(writeln!(out, "{body}"), SUCCESS);
    }
    let res = records.iter().try_for_each(|r| {
        writeln!(
            out,
            "{} {} {} {} {} {}",
            display_path(dir, r.file.as_deref().unwrap_or("")),
            r.key.as_deref().unwrap_or(""),
            r.origin,
            r.task,
            r.model,
            r.at
        )
    });
    finish(res, SUCCESS)
}

/// AIが書いた行の一覧を出す（T3-4、D065）。`-o` で CSV に書き出す。出自の記録の読めない行と数を標準エラーに。
pub(crate) fn run_provenance(
    dir: &Path,
    json: bool,
    output: Option<&Path>,
) -> Result<u8, CliError> {
    use scn_lang::provenance::{
        provenance_csv, provenance_field_rows, provenance_production_rows, provenance_rows,
        read_provenance,
    };
    let project = load_project(dir).map_err(CliError::Project)?;
    let ir = analyze(&project);
    let provenance = read_provenance(dir).map_err(CliError::Project)?;
    for (line, problem) in &provenance.problems {
        eprintln!(
            "{}:{line}:1 出自の記録の行を読めません：{problem}",
            display_path(dir, scn_lang::provenance::PROVENANCE_FILE)
        );
    }
    let (mut rows, counts) = provenance_rows(&project, &ir, &provenance);
    let (field_rows, fields) = provenance_field_rows(dir, &project, &provenance);
    let (prod_rows, prod_counts) = provenance_production_rows(dir, &provenance);
    rows.extend(field_rows);
    rows.extend(prod_rows);
    eprintln!(
        "AIの行 {}（ai {}、ai-edited {}）／行IDのある行 {}",
        counts.ai + counts.ai_edited,
        counts.ai,
        counts.ai_edited,
        counts.lines
    );
    if fields.ai + fields.ai_edited > 0 {
        eprintln!(
            "AIの項目 {}（ai {}、ai-edited {}）",
            fields.ai + fields.ai_edited,
            fields.ai,
            fields.ai_edited
        );
    }
    if prod_counts.ai + prod_counts.ai_edited > 0 {
        eprintln!(
            "AIの翻訳・行メモ {}（ai {}、ai-edited {}）",
            prod_counts.ai + prod_counts.ai_edited,
            prod_counts.ai,
            prod_counts.ai_edited
        );
    }
    let mut out = io::stdout().lock();
    if let Some(path) = output {
        let csv = provenance_csv(&rows);
        if path == Path::new("-") {
            return finish(out.write_all(csv.as_bytes()), SUCCESS);
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| {
                CliError::Refused(format!("{} を作れません：{e}", parent.display()))
            })?;
        }
        fs::write(path, csv)
            .map_err(|e| CliError::Refused(format!("{} に書けません：{e}", path.display())))?;
        return finish(
            writeln!(out, "{}（{}行）", path.display(), rows.len()),
            SUCCESS,
        );
    }
    let positions = |file: &str, offset: usize| {
        project
            .files
            .iter()
            .find(|f| f.path == file)
            .map_or((1, 1), |f| LineIndex::new(&f.text).line_col(offset))
    };
    if json {
        let list: Vec<CliProvenance<'_>> = rows
            .iter()
            .map(|r| {
                let (line, column) = positions(&r.file, r.span.start);
                CliProvenance {
                    file: display_path(dir, &r.file),
                    line,
                    column,
                    id: &r.id,
                    key: &r.key,
                    scene: &r.scene,
                    origin: &r.origin,
                    task: &r.task,
                    model: &r.model,
                    at: &r.at,
                    text: &r.text,
                }
            })
            .collect();
        let body = serde_json::to_string_pretty(&list).map_err(|e| CliError::Write(e.into()))?;
        return finish(writeln!(out, "{body}"), SUCCESS);
    }
    let written = rows.iter().try_for_each(|r| {
        if !r.key.is_empty() {
            // 項目の行（T4-3）：ファイルと項目。
            return writeln!(
                out,
                "{} {} {} {} {} {}",
                display_path(dir, &r.file),
                r.key,
                r.origin,
                r.task,
                r.model,
                r.at
            );
        }
        let (line, column) = positions(&r.file, r.span.start);
        writeln!(
            out,
            "{}:{line}:{column} ^{} {} {} {} {}",
            display_path(dir, &r.file),
            r.id,
            r.origin,
            r.task,
            r.model,
            r.at
        )
    });
    finish(written, SUCCESS)
}
