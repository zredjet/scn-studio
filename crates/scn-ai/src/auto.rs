//! 自律（T3-9、D070）：章のスタブのシーンを、上から順に「展開メモ → 本文 → 点検（`check` と AI のレビュー）→
//! 直す」で下書きにし、条件を満たすか反復の上限に達したらスタブに書き込む。トークン数の上限に達したら止める。
//!
//! - 点検と修正は、書き込む前に、下書きを差し込んだ作品のコピーで行う。書き込むのは各シーンで1回だけ（人の行は
//!   変えない。書き込みはワークスペースの [`scn_workspace::workspace::Workspace::write_draft`]）。
//! - LLM の呼び出し・書き込み・進み具合の通知は [`AutoHost`] が担当する（アプリは、呼び出しの間ワークスペースを
//!   ロックしないように、書き込みのときだけロックする）。
//! - 取り消しとトークン数の上限は、段（呼び出し）の合間ごとに見る。取り消したら、できている下書きも書かない。上限に
//!   達したら、できている下書きは書き込み（点検の残りを通知する）、次の段を始めない。

use serde::{Deserialize, Serialize};

use super::client::{AiError, ChatRequest, Completion, Usage, ensure_answer};
use super::connection::Connection;
use super::context::{
    AssembleOptions, ContextSources, PrefixMode, assemble_with_options, can_use_fixed_prefix,
};
use super::fielddraft::{
    ConceptDraft, EntriesDraft, EntryDraft, parse_concept_draft_report, parse_entries_draft_report,
    plan_concept_proposals,
};
use super::repair::{
    build_repair_request, is_repair_blocked_completion, is_truncated_stop_reason,
    refusal_or_filter_reason,
};
use super::run::{chat_request, parse_findings_report, resolve_findings};
use super::task::{AiTask, ContextItem, TaskLevel, TaskOutput};
use scn_lang::index::build_index;
use scn_lang::ir::Ir;
use scn_lang::line_id::LineIdGenerator;
use scn_lang::project::Project;
use scn_workspace::draft_edit::{
    draft_into_scene, generated_body, scene_range, stubs_in, with_line_ids, without_temp_ids,
};
use scn_workspace::workspace::{EntriesWritten, FieldsWritten};

/// 反復の上限を書かないときの既定。
pub const DEFAULT_MAX_ITERATIONS: u32 = 3;

/// 自律の進み具合の通知。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AutoEvent {
    /// 下書きにするシーン（本文の順）。
    Planned { scenes: Vec<String> },
    /// シーンの段（`beats`・`draft`・`check`・`fix`・`write`）。
    Step {
        scene: String,
        step: &'static str,
        iteration: u32,
    },
    /// シーンが終わった。
    SceneDone { scene: AutoScene },
    /// 使ったトークン数（総数とキャッシュ読取内数。T6-02、D102）。
    Tokens { used: u64, cached: u64 },
    /// 企画と設定の段階を始めた（`concept`・`entries`・`entries_after`。T4-6）。
    Stage { stage: &'static str },
    /// 企画と設定の段階が終わった（T4-6）。
    StageDone { stage: AutoStage },
}

/// 自律の企画と設定の段階（T4-6）：前段の企画書の空欄、前段の不足している設定、章の後の設定。既定はどれも行わない。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoStages {
    #[serde(default)]
    pub concept: bool,
    #[serde(default)]
    pub entries: bool,
    #[serde(default)]
    pub entries_after: bool,
}

/// 企画と設定の段階で使う組み込みのタスク。
pub const CONCEPT_STAGE_TASK: &str = "draft_concept";
pub const ENTRIES_STAGE_TASK: &str = "draft_entries";

/// 企画と設定の段階の結果（T4-6）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AutoStage {
    /// `concept`・`entries`・`entries_after`。
    pub stage: &'static str,
    pub task: String,
    /// 使ったモデル（案を採用したときの出自に記録する）。
    pub model: String,
    /// `written`（下書きを書いた）・`skipped`（行わなかった）・`failed`（呼び出しや書き込みに失敗した）。
    pub status: &'static str,
    pub message: Option<String>,
    /// 作ったエントリ。
    pub created: Vec<String>,
    /// ファイルごとの書いた項目と案。
    pub files: Vec<FieldsWritten>,
    /// 読まなかった・書かなかったものの理由。
    pub notes: Vec<String>,
    /// 段階の後の検証の結果（企画書：W701・W702、設定：W805・W806・W202）。
    pub issues: Vec<String>,
    /// JSON 自動修復で救済された新規エントリ作成候補（無人自動作成せず人の確認へ回す。T6-04、D102）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_entries: Vec<EntryDraft>,
}

/// シーンの結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AutoScene {
    pub scene: String,
    pub title: String,
    /// `written`（書き込んだ）・`skipped`（書き込まなかった）・`failed`（呼び出しに失敗した）。
    pub status: &'static str,
    /// 書き込んだ本文の字数。
    pub chars: usize,
    /// 直した回数。
    pub iterations: u32,
    /// 書き込んだときに残っていた点検の結果。
    pub issues: Vec<String>,
    pub message: Option<String>,
    /// 書き込んだ行の行ID。
    pub ids: Vec<String>,
}

/// 自律の結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AutoOutcome {
    pub task: String,
    pub file: String,
    pub scenes: Vec<AutoScene>,
    /// 使ったトークン数（総数・キャッシュ読取内数）と上限（上限判定はキャッシュ読取を除いた実質消費。T6-02、D102）。
    pub tokens: u64,
    #[serde(default)]
    pub cached_tokens: u64,
    /// 内訳付きの累積トークン使用量（履歴記録用。T6-08、D104）。
    #[serde(default)]
    pub usage: Usage,
    pub budget: Option<u64>,
    /// 途中で止めた理由（上限、取り消し、呼び出しの失敗）。
    pub stopped: Option<String>,
    /// 企画と設定の段階の結果（行った順。T4-6）。
    pub stages: Vec<AutoStage>,
}

/// 自律の実行を支えるもの。
pub trait AutoHost {
    /// 今の作品（保存していない本文も）。
    fn project(&mut self) -> Result<Project, String>;
    fn sources(&mut self) -> ContextSources;
    /// タスクの接続先とキー。
    fn connection(&mut self, task: &AiTask) -> Result<(Connection, Option<String>), String>;
    fn complete(
        &mut self,
        conn: &Connection,
        key: Option<&str>,
        request: &ChatRequest,
    ) -> Result<Completion, AiError>;
    /// ストリーム途中で失敗した場合でも受信済みの `Usage` を返す呼び出し（既定実装は [`Self::complete`] へ委譲）。
    fn complete_observing_usage(
        &mut self,
        conn: &Connection,
        key: Option<&str>,
        request: &ChatRequest,
        _observed_usage: &mut Option<Usage>,
    ) -> Result<Completion, AiError> {
        self.complete(conn, key, request)
    }
    /// スタブに書き込む（書き込んだ行の行ID。書き込まなかったら理由）。
    fn write(&mut self, file: &str, scene: &str, body: &[String]) -> Result<Vec<String>, String>;
    /// 企画書の下書きを書く（T4-6。`Workspace::write_concept_draft`）。
    fn write_concept(
        &mut self,
        draft: &ConceptDraft,
        task: &str,
        model: &str,
    ) -> Result<FieldsWritten, String>;
    /// 設定の下書きを書く（T4-6。`Workspace::write_entries_draft`）。
    fn write_entries(
        &mut self,
        draft: &EntriesDraft,
        task: &str,
        model: &str,
    ) -> Result<EntriesWritten, String>;
    /// JSON 自動修復で救済された企画書下書きを書き込まずに案へ変換する（T6-04、D102）。
    fn preview_concept(&mut self, draft: &ConceptDraft) -> Result<FieldsWritten, String> {
        let sources = self.sources();
        let plan = plan_concept_proposals("concept.md", sources.concept.as_deref(), draft)?;
        Ok(FieldsWritten {
            file: "concept.md".to_owned(),
            text: sources.concept.unwrap_or_default(),
            written: Vec::new(),
            proposals: plan.proposals,
            notes: plan.notes,
            provenance_problem: None,
        })
    }
    /// JSON 自動修復で救済された設定下書きを書き込まずに既存エントリ案＋新規作成候補へ変換する（T6-04、D102）。
    fn preview_entries(
        &mut self,
        draft: &EntriesDraft,
    ) -> Result<(EntriesWritten, Vec<EntryDraft>), String> {
        Ok((EntriesWritten::default(), draft.entries.clone()))
    }
    fn event(&mut self, event: AutoEvent);
    fn cancelled(&self) -> bool;
}

/// 自律の中で使う、1つのシーンに書くタスク（自律のタスクの文脈に、前のシーンまでの要約と今のシーンを足す）。
/// `TaskLevel::Auto` を維持することで、`beats`・`draft`・`fix` が段階中立の共通システム指示でキャッシュを共有する（T6-01）。
fn scene_task(task: &AiTask, prompt: String) -> AiTask {
    let mut t = task.clone();
    t.level = TaskLevel::Auto;
    t.output = TaskOutput::Draft;
    for item in [ContextItem::PreviousSummaries, ContextItem::Scene] {
        if !t.context.contains(&item) {
            t.context.push(item);
        }
    }
    t.prompt = Some(prompt);
    t
}

/// 点検のためのコピー：下書きを差し込んだ作品、差し込んだ範囲、仮の行ID（書き込むときは付け直す）。
struct Candidate {
    project: Project,
    range: (usize, usize),
    temp_ids: Vec<String>,
}

fn candidate(
    project: &Project,
    ir: &Ir,
    file: &str,
    scene: &str,
    draft: &[String],
) -> Option<Candidate> {
    let (scene_file, start, end) = scene_range(project, ir, scene)?;
    if scene_file != file {
        return None;
    }
    let text = &project.files.iter().find(|f| f.path == file)?.text;
    let drafted = draft_into_scene(text.get(start..end)?, draft).ok()?;
    let new_text = format!("{}{}{}", text.get(..start)?, drafted.text, text.get(end..)?);
    let range = (start + drafted.inserted.0, start + drafted.inserted.1);
    let (with_ids, temp_ids) = with_line_ids(
        project,
        file,
        &new_text,
        range,
        &mut LineIdGenerator::with_seed(0x5ca1_ab1e),
    );
    let mut copy = project.clone();
    let f = copy.files.iter_mut().find(|f| f.path == file)?;
    f.text = with_ids;
    // 行IDを付けた行だけ、範囲の終わりがずれる。
    let grown = f.text.len().saturating_sub(new_text.len());
    Some(Candidate {
        project: copy,
        range: (range.0, range.1 + grown),
        temp_ids,
    })
}

/// 止めた理由。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Halt {
    /// 人が取り消した（下書きを書かない）。
    Cancelled,
    /// トークン数の上限（できている下書きは書く）。
    Budget(String),
    /// 呼び出しや文脈の誤り（できている下書きは書く）。
    Error(String),
}

impl Halt {
    fn message(&self) -> String {
        match self {
            Halt::Cancelled => "取り消しました".to_owned(),
            Halt::Budget(m) | Halt::Error(m) => m.clone(),
        }
    }
}

/// 呼び出しを数え、上限と取り消しを見る。
struct Meter<'a> {
    host: &'a mut dyn AutoHost,
    /// 総トークン数（`input_tokens + output_tokens`。表示用）。
    used: u64,
    /// キャッシュ読取トークン数（`used` の内数。表示用。T6-02）。
    cached: u64,
    /// キャッシュ読取を除いた実質消費トークン数（`budget.tokens` 上限判定用。T6-02、D102）。
    billable: u64,
    /// 累積の使用量内訳（input / output / cached / cache_creation）。
    usage: Usage,
    budget: Option<u64>,
    /// 章の点検で数えない診断（章の後に設定を作る段があれば、未登録の話者 W202 はその段で検出する。T4-6）。
    skip_codes: &'static [&'static str],
}

impl Meter<'_> {
    fn over(&self) -> Option<Halt> {
        if self.host.cancelled() {
            return Some(Halt::Cancelled);
        }
        match self.budget {
            Some(budget) if self.billable >= budget => Some(Halt::Budget(format!(
                "トークン数の上限（{budget}）に達しました（使った {}）",
                self.billable
            ))),
            _ => None,
        }
    }

    fn record_usage(&mut self, usage: Usage) {
        let clamped_cached = usage.cached_input_tokens.min(usage.input_tokens);
        self.usage.accumulate(usage);
        self.used = self
            .used
            .saturating_add(usage.input_tokens)
            .saturating_add(usage.output_tokens);
        self.cached = self.cached.saturating_add(clamped_cached);
        self.billable = self.billable.saturating_add(usage.billable_tokens());
        self.host.event(AutoEvent::Tokens {
            used: self.used,
            cached: self.cached,
        });
    }

    /// 上限と取り消しを見てから呼ぶ。
    fn call(&mut self, task: &AiTask, request: &ChatRequest) -> Result<Completion, Halt> {
        if let Some(halt) = self.over() {
            return Err(halt);
        }
        let (conn, key) = self.host.connection(task).map_err(Halt::Error)?;
        let done = self
            .host
            .complete(&conn, key.as_deref(), request)
            .map_err(|e| {
                if e == AiError::Cancelled {
                    Halt::Cancelled
                } else {
                    Halt::Error(e.to_string())
                }
            })?;
        self.record_usage(done.usage);
        // 思考だけで上限に達し、回答が無ければ、呼び出しの失敗として止める（T4-2）。
        ensure_answer(&done, request.max_tokens).map_err(|e| Halt::Error(e.to_string()))?;
        Ok(done)
    }

    /// 修復専用の呼び出し（T6-04、D102）：取り消しのみ `Err(Halt::Cancelled)` で伝播し、
    /// 上限到達・通信失敗・`ThinkingOnly` では全体を止めず `Ok(None)` を返して初回結果へ戻す。
    /// 応答が届いた部分のトークンは成否にかかわらず必ず計上する。
    fn call_repair(
        &mut self,
        task: &AiTask,
        request: &ChatRequest,
    ) -> Result<Option<Completion>, Halt> {
        if self.host.cancelled() {
            return Err(Halt::Cancelled);
        }
        if self.over().is_some() {
            return Ok(None);
        }
        let Ok((conn, key)) = self.host.connection(task) else {
            return Ok(None);
        };
        let mut observed = None;
        match self
            .host
            .complete_observing_usage(&conn, key.as_deref(), request, &mut observed)
        {
            Ok(done) => {
                self.record_usage(done.usage);
                if ensure_answer(&done, request.max_tokens).is_err()
                    || is_repair_blocked_completion(&done)
                {
                    return Ok(None);
                }
                Ok(Some(done))
            }
            Err(AiError::Cancelled) => {
                if let Some(u) = observed {
                    self.record_usage(u);
                }
                Err(Halt::Cancelled)
            }
            Err(_) => {
                if let Some(u) = observed {
                    self.record_usage(u);
                }
                Ok(None)
            }
        }
    }

    /// タスクの接続先を解決する（予算と構造化出力オプションの導出に使用）。
    fn conn(&mut self, task: &AiTask) -> Result<Connection, Halt> {
        self.host
            .connection(task)
            .map(|(c, _)| c)
            .map_err(Halt::Error)
    }
}

/// 下書きの点検：`check`（構文・意味・検証の段階1と、段階2の表記の検査（I204〜I206）のうち、下書きの行の範囲の
/// もの）と、`checks` の指摘のタスク（下書きの行への指摘だけ）。
///
/// 戻り値は `(actionable_issues, check_warnings)`：
/// - `actionable_issues`：本文の修正（`fix` ループ）へ渡す実在の指摘
/// - `check_warnings`：点検不能（読めない応答・拒否・途中切れ等）の通知（表示用 `issues` には残すが `fix` ループは回さない）
#[allow(clippy::too_many_arguments)]
fn inspect(
    meter: &mut Meter<'_>,
    task: &AiTask,
    all: &[AiTask],
    sources: &ContextSources,
    candidate: &Candidate,
    file: &str,
    scene: &str,
) -> Result<(Vec<String>, Vec<String>), Halt> {
    let project = &candidate.project;
    let ir = scn_lang::analyze(project);
    let (start, end) = candidate.range;
    let mut actionable = Vec::new();
    let mut warnings = Vec::new();
    if task.checks.iter().any(|c| c == "check") {
        let index = build_index(project, &ir);
        let mut diags = ir.diagnostics.clone();
        diags.extend(scn_lang::check::check(project, &ir, &index));
        diags.extend(scn_lang::wording::wording(project, &ir));
        for d in diags
            .into_iter()
            .filter(|d| !meter.skip_codes.contains(&d.code))
        {
            let inside = d.file == file && d.span.start >= start && d.span.start < end;
            let counted = matches!(d.code.chars().next(), Some('E' | 'W'))
                || matches!(d.code, "I204" | "I205" | "I206");
            if inside && counted {
                actionable.push(format!("{} {}", d.code, d.message));
            }
        }
    }
    for name in task.checks.iter().filter(|c| c.as_str() != "check") {
        let Some(check) = all.iter().find(|t| &t.id == name) else {
            warnings.push(format!("（点検のタスク {name} がありません）"));
            continue;
        };
        if check.level != TaskLevel::Review || check.output != TaskOutput::Findings {
            continue;
        }
        let conn = meter.conn(check)?;
        let prefix_mode = if can_use_fixed_prefix(project, &ir, sources, check, conn.budget()) {
            PrefixMode::FixedPrefix
        } else {
            PrefixMode::Compact
        };
        let opts = AssembleOptions::for_connection_batch(&conn, check, prefix_mode);
        let assembled = assemble_with_options(
            project,
            &ir,
            sources,
            check,
            Some(scene),
            conn.budget(),
            opts,
        );
        if let Some(problem) = assembled.problem {
            warnings.push(format!("（{} を実行できません：{problem}）", check.name));
            continue;
        }
        let done = meter.call(check, &chat_request(check, &assembled))?;
        if let Some(reason) = refusal_or_filter_reason(&done) {
            warnings.push(format!("（{}：{reason}）", check.name));
            continue;
        }
        let (raw, _, kind) = parse_findings_report(&done.text);
        if is_truncated_stop_reason(done.stop_reason.as_deref()) && raw.is_empty() {
            warnings.push(format!(
                "（{} の応答が出力上限で途中で切れたため読めませんでした）",
                check.name
            ));
            continue;
        }
        if assembled.structured && done.text.trim().is_empty() {
            warnings.push(format!("（{} の応答が空でした）", check.name));
            continue;
        }
        let resolve_actionable = |items: Vec<super::run::RawFinding>| -> Vec<String> {
            resolve_findings(project, &ir, items, Some(scene))
                .into_iter()
                .filter_map(|f| {
                    f.line
                        .filter(|l| candidate.temp_ids.contains(l))
                        .map(|line| format!("^{line} {}（{}）", f.message, check.name))
                })
                .collect()
        };
        if let Some(reason) = kind.repair_reason() {
            let mut adopted = Vec::new();
            if !is_repair_blocked_completion(&done)
                && let Some(repair_req) = build_repair_request(&conn, check, &done.text, reason)
                && let Some(rep_done) = meter.call_repair(check, &repair_req)?
            {
                let (rep_raw, _, rep_kind) = parse_findings_report(&rep_done.text);
                if rep_kind.is_adopted_repair() {
                    let rep_actionable = resolve_actionable(rep_raw);
                    if !rep_actionable.is_empty() {
                        adopted = rep_actionable;
                    }
                }
            }
            if adopted.is_empty() {
                warnings.push(format!(
                    "（{} の応答を JSON として読めませんでした）",
                    check.name
                ));
            } else {
                actionable.extend(adopted);
            }
        } else {
            actionable.extend(resolve_actionable(raw));
        }
    }
    Ok((actionable, warnings))
}

/// 点検の結果の仮の行IDを、書き込んだ行の行IDに付け替える（差し込んだ順で対応する）。
fn rename_ids(issues: &[String], temp: &[String], written: &[String]) -> Vec<String> {
    if temp.len() != written.len() {
        return issues.to_vec();
    }
    issues
        .iter()
        .map(|issue| {
            let mut out = issue.clone();
            for (t, w) in temp.iter().zip(written) {
                out = out.replace(&format!("^{t}"), &format!("^{w}"));
            }
            out
        })
        .collect()
}

/// 出自を書けなかった理由を、段階の通知にする。
fn provenance_note(problem: Option<&str>) -> Vec<String> {
    problem
        .map(|p| vec![format!("出自を記録できませんでした：{p}")])
        .unwrap_or_default()
}

/// 企画と設定の段階を1つ行う（T4-6）：組み込みのタスクで下書きを依頼し、書き、段階の後の検証の結果を数える。止めたら
/// その理由も返す（取り消したら、その段の下書きは書かない）。
fn run_stage(
    meter: &mut Meter<'_>,
    stage: &'static str,
    id: &str,
    all: &[AiTask],
) -> (AutoStage, Option<Halt>) {
    let mut result = AutoStage {
        stage,
        task: id.to_owned(),
        model: String::new(),
        status: "skipped",
        message: None,
        created: Vec::new(),
        files: Vec::new(),
        notes: Vec::new(),
        issues: Vec::new(),
        pending_entries: Vec::new(),
    };
    meter.host.event(AutoEvent::Stage { stage });
    let concept = stage == "concept";
    let expected = if concept {
        TaskOutput::Concept
    } else {
        TaskOutput::Entries
    };
    let Some(task) = all
        .iter()
        .find(|t| t.id == id && t.level == TaskLevel::Generate && t.output == expected)
    else {
        result.message = Some(format!(
            "ai/{id}.yaml（生成の段階で output: {}）が無いので、この段階は行いませんでした",
            if concept { "concept" } else { "entries" }
        ));
        return (result, None);
    };
    if let Some(halt) = meter.over() {
        result.message = Some(halt.message());
        return (result, Some(halt));
    }
    let project = match meter.host.project() {
        Ok(p) => p,
        Err(e) => {
            result.status = "failed";
            result.message = Some(e.clone());
            return (result, Some(Halt::Error(e)));
        }
    };
    let ir = scn_lang::analyze(&project);
    let sources = meter.host.sources();
    let (conn, model) = match meter.host.connection(task) {
        Ok((c, _)) => {
            let label = c.model_label().to_owned();
            result.model = label.clone();
            (c, label)
        }
        Err(e) => {
            result.status = "failed";
            result.message = Some(e.clone());
            return (result, Some(Halt::Error(e)));
        }
    };
    let opts = AssembleOptions::for_connection_batch(&conn, task, PrefixMode::Compact);
    let assembled = assemble_with_options(&project, &ir, &sources, task, None, conn.budget(), opts);
    if let Some(problem) = assembled.problem {
        result.status = "failed";
        result.message = Some(problem);
        return (result, None);
    }
    let done = match meter.call(task, &chat_request(task, &assembled)) {
        Ok(done) => done,
        Err(halt) => {
            if halt != Halt::Cancelled {
                result.status = "failed";
            }
            result.message = Some(halt.message());
            return (result, Some(halt));
        }
    };
    if meter.host.cancelled() {
        result.message = Some("取り消したので書き込みませんでした".to_owned());
        return (result, Some(Halt::Cancelled));
    }
    if let Some(reason) = refusal_or_filter_reason(&done) {
        result.status = "failed";
        result.message = Some(reason);
        return (result, None);
    }
    if is_truncated_stop_reason(done.stop_reason.as_deref()) {
        result.status = "failed";
        result.message = Some("応答が出力上限で途中で切れたため、書き込みませんでした".to_owned());
        return (result, None);
    }
    let mut repaired_stage = false;
    let written = if concept {
        let (mut draft, mut unread, kind) = parse_concept_draft_report(&done.text);
        if !is_repair_blocked_completion(&done)
            && let Some(reason) = kind.repair_reason()
            && let Some(repair_req) = build_repair_request(&conn, task, &done.text, reason)
        {
            match meter.call_repair(task, &repair_req) {
                Ok(Some(rep_done)) => {
                    let (rep_draft, rep_unread, rep_kind) =
                        parse_concept_draft_report(&rep_done.text);
                    if rep_kind.is_adopted_repair()
                        && rep_draft
                            .as_ref()
                            .is_some_and(|c| !c.values.is_empty() || c.body.is_some())
                    {
                        draft = rep_draft;
                        unread = rep_unread;
                        repaired_stage = true;
                    }
                }
                Err(Halt::Cancelled) => {
                    result.message = Some("取り消したので書き込みませんでした".to_owned());
                    return (result, Some(Halt::Cancelled));
                }
                Ok(None) | Err(_) => {}
            }
        }
        result.notes = unread;
        if meter.host.cancelled() {
            result.message = Some("取り消したので書き込みませんでした".to_owned());
            return (result, Some(Halt::Cancelled));
        }
        if repaired_stage {
            result.status = "skipped";
            if let Some(ref d) = draft {
                match meter.host.preview_concept(d) {
                    Ok(preview) => result.files = vec![preview],
                    Err(e) => result.notes.push(e),
                }
            }
            result.message = Some(
                "応答の JSON を自動修復したため、安全のため自動書き込みは行わず、下の案として表示しています"
                    .to_owned(),
            );
            return (result, None);
        }
        if kind.repair_reason().is_some() {
            Err("応答から企画書の下書きを読めませんでした".to_owned())
        } else {
            match draft {
                None => Err("応答から企画書の下書きを読めませんでした".to_owned()),
                Some(draft) => meter.host.write_concept(&draft, &task.id, &model).map(|w| {
                    let notes = provenance_note(w.provenance_problem.as_deref());
                    (Vec::new(), vec![w], notes)
                }),
            }
        }
    } else {
        let (mut draft, mut unread, kind) = parse_entries_draft_report(&done.text, &project);
        if !is_repair_blocked_completion(&done)
            && let Some(reason) = kind.repair_reason()
            && let Some(repair_req) = build_repair_request(&conn, task, &done.text, reason)
        {
            match meter.call_repair(task, &repair_req) {
                Ok(Some(rep_done)) => {
                    let (rep_draft, rep_unread, rep_kind) =
                        parse_entries_draft_report(&rep_done.text, &project);
                    if rep_kind.is_adopted_repair()
                        && rep_draft.as_ref().is_some_and(|e| !e.entries.is_empty())
                    {
                        draft = rep_draft;
                        unread = rep_unread;
                        repaired_stage = true;
                    }
                }
                Err(Halt::Cancelled) => {
                    result.message = Some("取り消したので書き込みませんでした".to_owned());
                    return (result, Some(Halt::Cancelled));
                }
                Ok(None) | Err(_) => {}
            }
        }
        result.notes = unread;
        if meter.host.cancelled() {
            result.message = Some("取り消したので書き込みませんでした".to_owned());
            return (result, Some(Halt::Cancelled));
        }
        if repaired_stage {
            result.status = "skipped";
            if let Some(ref d) = draft {
                match meter.host.preview_entries(d) {
                    Ok((preview, pending_new)) => {
                        result.files = preview.files;
                        result.notes.extend(preview.notes);
                        result.pending_entries = pending_new;
                    }
                    Err(e) => result.notes.push(e),
                }
            }
            result.message = Some(
                "応答の JSON を自動修復したため、安全のため自動書き込みは行わず、下の案として表示しています"
                    .to_owned(),
            );
            return (result, None);
        }
        if kind.repair_reason().is_some() {
            Err("応答から設定の下書きを読めませんでした".to_owned())
        } else {
            match draft {
                None => Err("応答から設定の下書きを読めませんでした".to_owned()),
                Some(draft) => meter.host.write_entries(&draft, &task.id, &model).map(|w| {
                    let mut notes = w.notes;
                    notes.extend(provenance_note(w.provenance_problem.as_deref()));
                    (w.created, w.files, notes)
                }),
            }
        }
    };
    match written {
        Ok((created, files, notes)) => {
            result.status = "written";
            result.created = created;
            result.files = files;
            result.notes.extend(notes);
        }
        Err(e) => {
            result.status = "failed";
            result.message = Some(e);
        }
    }
    // 段階の後の検証（企画書：本文と照合したエンディング、設定：項目の値と参照、未登録の話者）。
    if let Ok(project) = meter.host.project() {
        let ir = scn_lang::analyze(&project);
        let index = build_index(&project, &ir);
        let codes: &[&str] = if concept {
            &["W701", "W702"]
        } else {
            &["W805", "W806", "W202"]
        };
        let mut diags = ir.diagnostics.clone();
        diags.extend(scn_lang::check::check(&project, &ir, &index));
        result.issues = diags
            .iter()
            .filter(|d| codes.contains(&d.code))
            .map(|d| format!("{} {}", d.code, d.message))
            .collect();
    }
    (result, None)
}

/// 自律で、章（`file`）のスタブのシーンを下書きにする。`all` は作品のすべてのタスク（`checks` が指す）。`stages` は
/// 企画と設定の段階（前段は章のスタブより前、`entries_after` は章の後。T4-6）。
pub fn run_auto(
    host: &mut dyn AutoHost,
    task: &AiTask,
    file: &str,
    all: &[AiTask],
    stages: &AutoStages,
) -> AutoOutcome {
    let max_iterations = task.max_iterations.unwrap_or(DEFAULT_MAX_ITERATIONS);
    let mut outcome = AutoOutcome {
        task: task.id.clone(),
        file: file.to_owned(),
        scenes: Vec::new(),
        tokens: 0,
        cached_tokens: 0,
        usage: Usage::default(),
        budget: task.budget_tokens,
        stopped: None,
        stages: Vec::new(),
    };
    let mut meter = Meter {
        host,
        used: 0,
        cached: 0,
        billable: 0,
        usage: Usage::default(),
        budget: task.budget_tokens,
        skip_codes: if stages.entries_after { &["W202"] } else { &[] },
    };
    let finalize = |mut outcome: AutoOutcome, meter: &Meter<'_>| {
        outcome.tokens = meter.used;
        outcome.cached_tokens = meter.cached;
        outcome.usage = meter.usage;
        outcome
    };
    // 前段（T4-6）：企画書の空欄 → 不足している設定。上から下へ降りる。
    let before = [
        (stages.concept, "concept", CONCEPT_STAGE_TASK),
        (stages.entries, "entries", ENTRIES_STAGE_TASK),
    ];
    for (_, stage, id) in before.into_iter().filter(|(on, _, _)| *on) {
        let (result, halt) = run_stage(&mut meter, stage, id, all);
        // 段がどこで終わっても、終わったことを通知する（進み具合に「実行中」を残さない）。
        meter.host.event(AutoEvent::StageDone {
            stage: result.clone(),
        });
        outcome.stages.push(result);
        if let Some(halt) = halt {
            outcome.stopped = Some(halt.message());
            return finalize(outcome, &meter);
        }
    }
    let project = match meter.host.project() {
        Ok(p) => p,
        Err(e) => {
            outcome.stopped = Some(e);
            return finalize(outcome, &meter);
        }
    };
    let ir = scn_lang::analyze(&project);
    let scenes = stubs_in(&ir, file);
    meter.host.event(AutoEvent::Planned {
        scenes: scenes.clone(),
    });
    let base_prompt = task.prompt.clone().unwrap_or_default();
    // 章の開始時に 1 回だけ固定プレフィックス可否を判定し、シーン間でモードが揺れないようにする（T6-01、D102）。
    let init_sources = meter.host.sources();
    let probe_task = scene_task(task, base_prompt.clone());
    let chapter_prefix_mode = if meter.conn(&probe_task).ok().is_some_and(|c| {
        can_use_fixed_prefix(&project, &ir, &init_sources, &probe_task, c.budget())
    }) {
        PrefixMode::FixedPrefix
    } else {
        PrefixMode::Compact
    };
    for scene in scenes {
        if let Some(halt) = meter.over() {
            outcome.stopped = Some(halt.message());
            break;
        }
        // 書いている間に人が書き足したかもしれないので、シーンごとに今の作品を読み直す。
        let project = match meter.host.project() {
            Ok(p) => p,
            Err(e) => {
                outcome.stopped = Some(e);
                break;
            }
        };
        let ir = scn_lang::analyze(&project);
        let mut result = AutoScene {
            scene: scene.clone(),
            title: ir
                .scenes
                .iter()
                .find(|s| s.id == scene)
                .map(|s| s.title.clone())
                .unwrap_or_default(),
            status: "skipped",
            chars: 0,
            iterations: 0,
            issues: Vec::new(),
            message: None,
            ids: Vec::new(),
        };
        if !ir.scenes.iter().any(|s| s.id == scene && s.is_stub) {
            result.message = Some("もうスタブではないので書き込みません".to_owned());
            meter.host.event(AutoEvent::SceneDone {
                scene: result.clone(),
            });
            outcome.scenes.push(result);
            continue;
        }
        let sources = meter.host.sources();
        let (draft, halt) = draft_scene(
            &mut meter,
            task,
            all,
            &project,
            &ir,
            &sources,
            file,
            &scene,
            &base_prompt,
            max_iterations,
            chapter_prefix_mode,
            &mut result,
        );
        // 書き込む（取り消したときは書かない。書き込み直前にもキャンセルを再確認する。上限や誤りで止めたときは、できている下書きを書く）。
        if halt == Some(Halt::Cancelled) || meter.host.cancelled() {
            result.message = Some("取り消したので書き込みませんでした".to_owned());
            meter.host.event(AutoEvent::SceneDone {
                scene: result.clone(),
            });
            outcome.scenes.push(result);
            outcome.stopped = Some(Halt::Cancelled.message());
            break;
        } else if draft.is_empty() {
            if result.message.is_none() {
                result.message = Some("書き込む本文の行がありません".to_owned());
            }
            if matches!(halt, Some(Halt::Error(_))) {
                result.status = "failed";
            }
        } else {
            meter.host.event(AutoEvent::Step {
                scene: scene.clone(),
                step: "write",
                iteration: result.iterations,
            });
            // Step イベント通知中に取り消された場合も書き込みを止める（T6-04）。
            if meter.host.cancelled() {
                result.message = Some("取り消したので書き込みませんでした".to_owned());
                meter.host.event(AutoEvent::SceneDone {
                    scene: result.clone(),
                });
                outcome.scenes.push(result);
                outcome.stopped = Some(Halt::Cancelled.message());
                break;
            }
            match meter.host.write(file, &scene, &draft.lines) {
                Ok(ids) => {
                    result.status = "written";
                    result.chars = draft.lines.iter().map(|l| l.chars().count()).sum();
                    result.issues = rename_ids(&result.issues, &draft.temp_ids, &ids);
                    result.ids = ids;
                    if halt.is_some() && result.message.is_none() {
                        result.message = Some("点検の途中で止めました".to_owned());
                    }
                }
                Err(e) => result.message = Some(e),
            }
        }
        meter.host.event(AutoEvent::SceneDone {
            scene: result.clone(),
        });
        outcome.scenes.push(result);
        if let Some(halt) = halt {
            outcome.stopped = Some(halt.message());
            break;
        }
    }
    // 章の後（T4-6）：下書きで新しく出た話者などの設定。
    if outcome.stopped.is_none() && stages.entries_after {
        let (result, halt) = run_stage(&mut meter, "entries_after", ENTRIES_STAGE_TASK, all);
        meter.host.event(AutoEvent::StageDone {
            stage: result.clone(),
        });
        outcome.stages.push(result);
        if let Some(halt) = halt {
            outcome.stopped = Some(halt.message());
        }
    }
    // 最後のシーンで上限に達していたら、それも通知する。
    if outcome.stopped.is_none()
        && let Some(halt) = meter.over()
    {
        outcome.stopped = Some(halt.message());
    }
    finalize(outcome, &meter)
}

/// できた下書き（書き込む本文の行と、最後の点検で付けた仮の行ID）。
#[derive(Default)]
struct Draft {
    lines: Vec<String>,
    temp_ids: Vec<String>,
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// 1つのシーンの、展開メモ → 本文 → 点検 → 直す。止めたら、その理由も返す。
#[allow(clippy::too_many_arguments)]
fn draft_scene(
    meter: &mut Meter<'_>,
    task: &AiTask,
    all: &[AiTask],
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    file: &str,
    scene: &str,
    base_prompt: &str,
    max_iterations: u32,
    prefix_mode: PrefixMode,
    result: &mut AutoScene,
) -> (Draft, Option<Halt>) {
    let step = |meter: &mut Meter<'_>, step: &'static str, iteration: u32| {
        meter.host.event(AutoEvent::Step {
            scene: scene.to_owned(),
            step,
            iteration,
        });
    };
    let ask = |meter: &mut Meter<'_>, on: &Project, prompt: String| -> Result<String, Halt> {
        let t = scene_task(task, prompt);
        let conn = meter.conn(&t)?;
        let on_ir = scn_lang::analyze(on);
        let opts = AssembleOptions::for_connection_batch(&conn, &t, prefix_mode);
        let mut assembled =
            assemble_with_options(on, &on_ir, sources, &t, Some(scene), conn.budget(), opts);
        if let Some(problem) = assembled.problem.take() {
            return Err(Halt::Error(problem));
        }
        Ok(meter.call(&t, &chat_request(&t, &assembled))?.text)
    };
    let _ = ir;
    let mut draft = Draft::default();
    // 1. 展開メモ（`system` を変えず `prompt` 側で指示し、同シーンの beats → draft → fix でプレフィックスキャッシュを共有する。T6-01）。
    step(meter, "beats", 0);
    let beats_prompt = format!(
        "{base_prompt}\n\n【この段階の依頼】\n本文はまだ書かず、対象のシーンの展開メモ（出来事の流れ）だけを 5〜8 行の箇条書きで返してください。"
    );
    let beats = match ask(meter, project, beats_prompt) {
        Ok(text) => text,
        Err(halt) => {
            result.message = Some(halt.message());
            return (draft, Some(halt));
        }
    };
    // 2. 本文。
    step(meter, "draft", 0);
    match ask(
        meter,
        project,
        format!(
            "{base_prompt}\n\n展開メモ：\n{}\n\n対象のシーンの本文を、展開メモに沿って書いてください。",
            beats.trim()
        ),
    ) {
        Ok(text) => draft.lines = generated_body(&text),
        Err(halt) => {
            result.message = Some(halt.message());
            return (draft, Some(halt));
        }
    }
    // 3. 点検と修正（反復の上限まで）。
    // 直した後、点検し直す前に止めたら、前の点検の結果は今の下書きのものではないので捨てる。
    let unchecked = |result: &mut AutoScene, halt: Halt| {
        if result.iterations > 0 {
            result.issues.clear();
            result.message = Some(format!(
                "直した後の点検の前に止めました（{}）",
                halt.message()
            ));
        }
        Some(halt)
    };
    loop {
        if draft.is_empty() {
            return (draft, None);
        }
        if let Some(halt) = meter.over() {
            return (draft, unchecked(result, halt));
        }
        step(meter, "check", result.iterations);
        let Some(cand) = candidate(project, ir, file, scene, &draft.lines) else {
            return (draft, None);
        };
        draft.temp_ids = cand.temp_ids.clone();
        match inspect(meter, task, all, sources, &cand, file, scene) {
            Ok((actionable, warnings)) => {
                // 表示用には点検不能の通知も含めて残すが、`fix` ループへ渡すのは実在の指摘のみ（T6-04）。
                let mut combined = actionable.clone();
                combined.extend(warnings);
                result.issues = combined;
                if actionable.is_empty() || result.iterations >= max_iterations {
                    return (draft, None);
                }
                result.iterations += 1;
                step(meter, "fix", result.iterations);
                let fixed = ask(
                    meter,
                    &cand.project,
                    format!(
                        "{base_prompt}\n\n対象のシーンの下書きについて、次の点を直した本文を、同じ形で返してください。\n{}",
                        actionable.join("\n")
                    ),
                );
                match fixed {
                    Ok(text) => {
                        // 点検のために付けた仮の行IDは、応答から除いて読む（行IDの付いた行は書かないため）。
                        let lines = generated_body(&without_temp_ids(&text, &cand.temp_ids));
                        if !lines.is_empty() {
                            draft.lines = lines;
                        }
                    }
                    Err(halt) => return (draft, Some(halt)),
                }
            }
            Err(halt) => return (draft, unchecked(result, halt)),
        }
    }
}
