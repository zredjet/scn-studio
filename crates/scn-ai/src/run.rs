//! AIタスクの実行（T3-7、D068）：文脈を組み立てて LLM を呼び、応答から指摘（行IDつき）やシーンの要約を読む。
//!
//! - 応答の形が崩れていても止めず、読み取れた部分を返す（読めなかった行は `unread`）。指摘は1行に1つの JSON を基本に、
//!   JSON の配列、コードブロックの囲み、箇条書きの記号、末尾のカンマも読む。
//! - 指摘の行IDは本文の行IDから位置を引く（無ければ `unresolved`）。行に結びつかない指摘はシーンに付ける。
//! - 今は指摘の段階（`review`：`findings`・`summary`）だけを実行する。提案・生成・自律は T3-8・T3-9。

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use serde_json::{Value, json};

use super::client::{
    AiError, CallOptions, ChatMessage, ChatRequest, Completion, OutputSchema, Received, Role,
    complete_observing_usage, ensure_answer, estimate_tokens,
};
use super::connection::Connection;
use super::context::{
    AssembleOptions, Assembled, ContextSources, PrefixMode, assemble_with_options,
};
use super::fielddraft::{
    ConceptDraft, EntriesDraft, concept_schema, entries_schema, parse_concept_draft_report,
    parse_entries_draft_report,
};
use super::plot::{
    BranchProposal, IdeaSuggestion, SkeletonScene, parse_branch_proposals,
    parse_idea_suggestions_report, parse_skeleton,
};
use super::repair::{
    ParseKind, RepairPolicy, build_repair_request, is_repair_blocked_completion,
    is_truncated_stop_reason, json_syntax_diagnostic, refusal_or_filter_reason,
};
use super::schema::output_schema_for_task;
use super::task::{AiTask, ContextItem, DiffScope, TaskLevel, TaskOutput};
use scn_lang::Span;
use scn_lang::index::build_index;
use scn_lang::ir::Ir;
use scn_lang::project::Project;
use scn_workspace::draft_edit::generated_body;
use scn_workspace::proposal::{Proposal, proposal_of};

/// 指摘の重大度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindingSeverity {
    Error,
    Warning,
    Info,
}

impl FindingSeverity {
    pub(super) fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "error" | "critical" | "high" | "エラー" | "誤り" | "重大" | "矛盾" => {
                Self::Error
            }
            "warning" | "warn" | "medium" | "警告" => Self::Warning,
            _ => Self::Info,
        }
    }
}

/// 応答から読んだ指摘（位置を引く前）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFinding {
    /// 行ID（`^` を除く）。
    pub line: Option<String>,
    pub scene: Option<String>,
    pub severity: FindingSeverity,
    pub message: String,
}

/// 指摘。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub line: Option<String>,
    /// 指摘のシーン（行IDのシーン、書かれたシーン、無ければ実行の対象のシーン）。
    pub scene: Option<String>,
    pub severity: FindingSeverity,
    pub message: String,
    /// 本文の位置（行IDの行、シーンの見出し）。
    pub file: Option<String>,
    pub span: Option<Span>,
    /// 書かれた行IDやシーンが本文に無い。
    pub unresolved: bool,
}

/// 応答の文から、まわりのコードブロックの記号（```json など）を除く。
/// 開きフェンスと同じ行に JSON 本体が書かれている場合（例：```` ```json {"findings":[]} ````）も
/// フェンス記号だけを除いて本体を保つ。
pub(super) fn without_fences(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(after_ticks) = trimmed.strip_prefix("```") {
            let mut rest = after_ticks.trim();
            if let Some(pos) =
                rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                && let Some((tag, rem)) = rest.split_at_checked(pos)
            {
                let remainder = rem.trim_start();
                if !remainder.is_empty()
                    && (tag.is_empty()
                        || tag.eq_ignore_ascii_case("json")
                        || tag.eq_ignore_ascii_case("jsonl")
                        || tag.eq_ignore_ascii_case("ndjson"))
                {
                    rest = remainder;
                } else {
                    continue;
                }
            } else {
                continue;
            }
            if let Some(before_close) = rest.strip_suffix("```") {
                let body = before_close.trim();
                if !body.is_empty() {
                    lines.push(body);
                }
            } else if !rest.is_empty() {
                lines.push(rest);
            }
        } else {
            lines.push(line);
        }
    }
    lines.join("\n")
}

fn finding_of(value: &Value) -> Option<RawFinding> {
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let message = text("message")
        .or_else(|| text("text"))
        .or_else(|| text("comment"))?;
    Some(RawFinding {
        line: text("line").map(|l| l.trim_start_matches('^').to_owned()),
        scene: text("scene"),
        severity: FindingSeverity::parse(&text("severity").unwrap_or_default()),
        message,
    })
}

/// JSON の配列・`{"<key>": [...]}`・`{"<key>": {...}}` として読む。読めなければ `None`。
/// 第3要素は `{"<key>": ...}` のラッパー形式だったか（前置き文付き空配列の判定に使う）。
fn items_of_json<T>(
    text: &str,
    key: &str,
    item: &dyn Fn(&Value) -> Option<T>,
) -> Option<(Vec<T>, Vec<String>, bool)> {
    let value = serde_json::from_str::<Value>(text.trim()).ok()?;
    if let Some(items) = value.as_array() {
        let mut found = Vec::new();
        let mut unread = Vec::new();
        for value in items {
            match item(value) {
                Some(f) => found.push(f),
                None => unread.push(value.to_string()),
            }
        }
        return Some((found, unread, false));
    }
    if let Some(slot) = value.get(key) {
        if let Some(items) = slot.as_array() {
            let mut found = Vec::new();
            let mut unread = Vec::new();
            for value in items {
                match item(value) {
                    Some(f) => found.push(f),
                    None => unread.push(value.to_string()),
                }
            }
            return Some((found, unread, true));
        }
        if slot.is_object() {
            return Some(match item(slot) {
                Some(f) => (vec![f], Vec::new(), true),
                None => (Vec::new(), vec![slot.to_string()], true),
            });
        }
    }
    None
}

/// [`parse_json_items`] と同じ読み方で、ドメインフィルタ前の [`ParseKind`] も返す（T6-04、D102）。
pub(super) fn parse_json_items_report<T>(
    raw_text: &str,
    key: &str,
    item: &dyn Fn(&Value) -> Option<T>,
) -> (Vec<T>, Vec<String>, ParseKind) {
    let raw_empty = raw_text.trim().is_empty();
    let text = without_fences(raw_text);
    if !raw_empty && text.trim().is_empty() {
        return (
            Vec::new(),
            vec![raw_text.trim().to_owned()],
            ParseKind::Unrecognized {
                reason: "コードブロックのみで JSON 本体が含まれていません".to_owned(),
            },
        );
    }
    // まるごと JSON の配列か、`{"<key>": [...]}` / `{"<key>": {...}}` なら、それを読む。
    if let Some((found, unread, _)) = items_of_json(&text, key, item) {
        let kind = if !found.is_empty() {
            ParseKind::ValidItems
        } else if unread.is_empty() {
            ParseKind::ExplicitEmpty
        } else {
            let head = unread
                .first()
                .map(|s| s.chars().take(120).collect::<String>())
                .unwrap_or_default();
            ParseKind::MalformedItems {
                reason: format!(
                    "JSON コンテナ `{key}` 内の要素が必須キーを満たしていません（先頭要素：{head}）"
                ),
            }
        };
        return (found, unread, kind);
    }
    for (open, close) in [('{', '}'), ('[', ']')] {
        // 配列は項目が1つ以上読めたときだけ採る（文の中の `[…]` を配列と取り違えない）。
        // `{"<key>": [...]}` のラッパー形式は空配列や要素不正でも明示的な構造応答として採る。
        if let (Some(start), Some(end)) = (text.find(open), text.rfind(close))
            && let Some(inner) = text.get(start..=end)
            && let Some((found, mut unread, is_wrapped)) = items_of_json(inner, key, item)
            && (!found.is_empty() || (open == '{' && is_wrapped))
        {
            let container_had_malformed = !unread.is_empty();
            let first_bad = unread
                .first()
                .map(|s| s.chars().take(120).collect::<String>())
                .unwrap_or_default();
            let before = text.get(..start).unwrap_or_default().trim();
            let after = text.get(end + 1..).unwrap_or_default().trim();
            for rest in [before, after] {
                unread.extend(
                    rest.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(str::to_owned),
                );
            }
            let kind = if !found.is_empty() {
                ParseKind::ValidItems
            } else if container_had_malformed {
                ParseKind::MalformedItems {
                    reason: format!(
                        "JSON コンテナ `{key}` 内の要素が必須キーを満たしていません（先頭要素：{first_bad}）"
                    ),
                }
            } else {
                ParseKind::ExplicitEmpty
            };
            return (found, unread, kind);
        }
    }
    if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}'))
        && let Some(inner) = text.get(start..=end)
        && let Ok(value) = serde_json::from_str::<Value>(inner)
    {
        if let Some(f) = item(&value) {
            let mut unread = Vec::new();
            for rest in [
                text.get(..start).unwrap_or_default().trim(),
                text.get(end + 1..).unwrap_or_default().trim(),
            ] {
                unread.extend(
                    rest.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(str::to_owned),
                );
            }
            return (vec![f], unread, ParseKind::ValidItems);
        }
        if value.is_object() {
            let unread: Vec<String> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            return (
                Vec::new(),
                unread,
                ParseKind::MalformedItems {
                    reason: format!(
                        "JSON オブジェクトに期待キー `{key}` または必須項目キーがありません"
                    ),
                },
            );
        }
    }
    let mut found = Vec::new();
    let mut unread = Vec::new();
    let mut saw_json_object_line = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "[" || trimmed == "]" {
            continue;
        }
        let body = trimmed
            .trim_start_matches(['-', '*', '・'])
            .trim_start()
            .trim_end_matches(',');
        let raw_json = body
            .starts_with('{')
            .then(|| serde_json::from_str::<Value>(body).ok())
            .flatten();
        if raw_json.as_ref().is_some_and(Value::is_object) {
            saw_json_object_line = true;
        }
        let parsed = raw_json.and_then(|v| item(&v));
        match parsed {
            Some(f) => found.push(f),
            None => unread.push(trimmed.to_owned()),
        }
    }
    let kind = if !found.is_empty() {
        ParseKind::ValidItems
    } else if raw_empty {
        ParseKind::ExplicitEmpty
    } else {
        if unread.is_empty() {
            unread.push(raw_text.trim().to_owned());
        }
        if saw_json_object_line {
            ParseKind::MalformedItems {
                reason: format!(
                    "各行の JSON オブジェクトに期待する必須項目キーがありません（`{key}`）"
                ),
            }
        } else {
            ParseKind::Unrecognized {
                reason: json_syntax_diagnostic(&text),
            }
        }
    };
    (found, unread, kind)
}

/// 応答の文から、1行に1つの JSON の項目を読む（指摘と提案に共通）。JSON の配列・`{"<key>": [...]}`・
/// コードブロックの囲み・前置きの文・箇条書きの記号・末尾のカンマも読む。読めなかった行（空でないもの）も返す。
pub fn parse_json_items<T>(
    text: &str,
    key: &str,
    item: &dyn Fn(&Value) -> Option<T>,
) -> (Vec<T>, Vec<String>) {
    let (found, unread, _) = parse_json_items_report(text, key, item);
    (found, unread)
}

/// 応答の文から指摘を読む。読めなかった行（空でないもの）も返す。
pub fn parse_findings(text: &str) -> (Vec<RawFinding>, Vec<String>) {
    parse_json_items(text, "findings", &finding_of)
}

/// 応答の文から指摘と [`ParseKind`] を読む（T6-04、D102）。
pub(super) fn parse_findings_report(text: &str) -> (Vec<RawFinding>, Vec<String>, ParseKind) {
    parse_json_items_report(text, "findings", &finding_of)
}

/// 応答の文から提案（行IDつきの差分。T3-8）を読む。読めなかった行も返す。
pub fn parse_diff(text: &str) -> (Vec<Proposal>, Vec<String>) {
    parse_json_items(text, "proposals", &proposal_of)
}

/// 応答の文から提案と [`ParseKind`] を読む（T6-04、D102）。
pub(super) fn parse_diff_report(text: &str) -> (Vec<Proposal>, Vec<String>, ParseKind) {
    parse_json_items_report(text, "proposals", &proposal_of)
}

/// 指摘の行IDとシーンから、本文の位置を引く。`target` は実行の対象のシーン。
pub fn resolve_findings(
    project: &Project,
    ir: &Ir,
    raw: Vec<RawFinding>,
    target: Option<&str>,
) -> Vec<Finding> {
    let index = build_index(project, ir);
    raw.into_iter()
        .map(|f| {
            let at_line = f
                .line
                .as_deref()
                .and_then(|id| index.line_ids.iter().find(|l| l.id == id));
            let named_scene = f
                .scene
                .as_deref()
                .and_then(|id| ir.scenes.iter().find(|s| s.id == id));
            let (scene, file, span) = match (at_line, named_scene) {
                (Some(l), _) => (
                    Some(l.location.scene.clone()),
                    Some(l.location.file.clone()),
                    Some(l.location.span),
                ),
                (None, Some(s)) => (Some(s.id.clone()), Some(s.file.clone()), Some(s.span)),
                // 行もシーンも本文に無い：対象のシーンに付ける（書かれたシーンが無いときも）。
                (None, None) => {
                    let fallback = target.and_then(|id| ir.scenes.iter().find(|s| s.id == id));
                    (
                        target.map(str::to_owned),
                        fallback.map(|s| s.file.clone()),
                        fallback.map(|s| s.span),
                    )
                }
            };
            let unresolved = (f.line.is_some() && at_line.is_none())
                || (f.scene.is_some() && named_scene.is_none() && at_line.is_none());
            Finding {
                line: f.line,
                scene,
                severity: f.severity,
                message: f.message,
                file,
                span,
                unresolved,
            }
        })
        .collect()
}

/// シーンの要約の応答から、要約の文を取る（コードブロックの記号と、まわりの括弧・引用符を除く）。
pub fn parse_summary(text: &str) -> Option<String> {
    let text = without_fences(text);
    let text = text
        .trim()
        .trim_matches(|c| matches!(c, '"' | '「' | '」'))
        .trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// 実行の結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunOutcome {
    pub task: String,
    pub scene: Option<String>,
    /// 使った接続先の名前とモデル。
    pub connection: String,
    pub model: String,
    pub findings: Vec<Finding>,
    /// シーンの要約（`output: summary`）。
    pub summary: Option<String>,
    /// 提案（`output: diff`。T3-8）。
    pub proposals: Vec<Proposal>,
    /// 生成の下書き（`output: draft`。書き込む本文の行。T3-9）。
    pub draft: Vec<String>,
    /// 提案ノード（`output: proposals`。T3-10）。
    pub branches: Vec<BranchProposal>,
    /// ルートの骨格（生成の段階で、今のシーンを文脈に入れないタスク。足すスタブのシーン。T3-10）。
    pub skeleton: Vec<SkeletonScene>,
    /// アイデアメモの分類案（`output: ideas`。T3-10）。
    pub ideas: Vec<IdeaSuggestion>,
    /// アイデアの候補（`output: idea_candidates`。T4-29）。足すのは別（`Workspace::add_ai_ideas`）。
    pub idea_candidates: Vec<super::brainstorm::IdeaCandidate>,
    /// 企画書の下書き（`output: concept`。T4-4）。書くのは別（`Workspace::write_concept_draft`）。
    pub concept: Option<ConceptDraft>,
    /// 設定の下書き（`output: entries`。T4-5）。書くのは別（`Workspace::write_entries_draft`）。
    pub entries: Option<EntriesDraft>,
    /// あらすじ（`output: plot`。T4-37）。書くのは別（`Workspace::write_plot_draft`）。
    pub plot: Option<String>,
    /// カード案（`output: plot_candidates`。T4-38）。足すのと要約の採用は人の操作（`add_stub`・`edit_scene_card`）。
    pub plot_candidates: Vec<super::plot::PlotCandidate>,
    /// 設定DBエントリの項目候補（`output: field_candidates`。T4-39、D095）。
    pub field_candidates: Vec<super::develop::FieldCandidate>,
    /// 設定DBエントリへの問い返し質問（`output: entry_questions`。T4-39、D095）。
    pub entry_questions: Vec<super::develop::EntryQuestion>,
    /// 試し掛け合いの本文（`output: dialogue`。T4-39、D095）。
    pub dialogue: Option<String>,
    /// 影響範囲スキャンの指摘（`output: impact_findings`。T4-41、D096）。
    pub impact_findings: Vec<super::impact::ImpactFinding>,
    /// カーソル位置の続き複数案（`output: continuation_candidates`。T5-07、D098）。
    pub continuation_candidates: Vec<super::assist::ContinuationCandidate>,
    /// 行 ID ベースの多言語翻訳提案（`output: translations`。T6-11、D105）。
    #[serde(default)]
    pub translations: Vec<super::production::TranslationProposalItem>,
    /// 翻訳要求に対して応答から欠落した行 ID 一覧（T6-11、D105）。
    #[serde(default)]
    pub missing_line_ids: Vec<String>,
    /// 行 ID ベースの収録演技メモ提案（`output: acting_notes`。T6-12、D105）。
    #[serde(default)]
    pub acting_notes: Vec<super::production::ActingNoteProposalItem>,
    /// 応答のうち、読めなかった行。
    pub unread: Vec<String>,
    /// 応答の文（そのまま）。
    pub text: String,
    pub completion: Completion,
    /// JSON パース失敗からの 1 回自動修復リトライで結果を採用したか（T6-04、D102）。
    #[serde(default)]
    pub repaired: bool,
    /// JSON 自動修復リトライを試行したか（失敗して初回へ戻した場合も `true`。T6-04、D102）。
    #[serde(default)]
    pub repair_attempted: bool,
    /// 実行時に実際に適用された固定プレフィックスの有無（T6-10、D104）。
    #[serde(default)]
    pub fixed_prefix: bool,
    /// 組み立て済み文脈＋実行設定のダイジェスト（比較・バッチの再開照合用。T6-09・T6-10、D104）。
    #[serde(default)]
    pub input_digest: String,
}

/// タスク実行オプション（プレフィックス方針・JSON 自動修復方針・バッチキャッシュ・ローカル含むダイジェスト強制。T6-01・T6-04・T6-09・T6-10）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunOptions {
    pub prefix_mode: PrefixMode,
    pub repair: RepairPolicy,
    /// 連続・バッチ実行として `Compact` フォールバック時も Anthropic `cache_control` を維持する（T6-10、D104）。
    pub cache_prefix: bool,
    /// ローカル接続先でも `confirmed` ダイジェスト一致を厳格検証する（比較・バッチのスナップショット固定用。T6-09・T6-10、D104）。
    pub enforce_digest: bool,
}

/// 実行できなかった。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunError {
    /// 文脈を組み立てられない（シーンが要る、入りきらないなど）。
    #[error("{0}")]
    Context(String),
    /// まだ実行できない段階（提案・生成・自律）。
    #[error("{0}")]
    Unsupported(String),
    /// クラウドへ送信内容が、人が確認した内容と違う（確認していない、本文や設定が変わった）。
    #[error(
        "クラウドへ送信内容が、確認した内容と違います（本文や設定が変わったかもしれません）。もう一度「送信内容を見る」で確認してから送ります"
    )]
    Unconfirmed,
    #[error("{0}")]
    Ai(#[from] AiError),
}

/// 実行できる段階か。自律は章を選んで `run_auto` で実行する。
pub fn runnable(task: &AiTask) -> Result<(), String> {
    match (task.level, task.output) {
        (TaskLevel::Review, _)
        | (
            TaskLevel::Propose,
            TaskOutput::Diff
            | TaskOutput::IdeaCandidates
            | TaskOutput::Plot
            | TaskOutput::PlotCandidates
            | TaskOutput::FieldCandidates
            | TaskOutput::Dialogue
            | TaskOutput::ContinuationCandidates
            | TaskOutput::Translations
            | TaskOutput::ActingNotes,
        ) => Ok(()),
        // 提案ノードは、対象のシーンの後に足す選択肢の案（T3-10）。
        (TaskLevel::Propose, _) if task.context.contains(&ContextItem::Scene) => Ok(()),
        (TaskLevel::Propose, _) => Err(format!(
            "{} は提案ノード（proposals）を出すタスクです。対象のシーンを文脈に入れます（context に scene）",
            task.name
        )),
        // 生成は、今のシーン（スタブ）に書くタスク（T3-9）と、シーンを足すルートの骨格（T3-10）。
        (TaskLevel::Generate, _) => Ok(()),
        (TaskLevel::Auto, _) => Err(format!(
            "{} は自律のタスクです。章を選んで自律で実行します",
            task.name
        )),
    }
}

/// ルートの骨格を作るタスク（生成の段階で本文に書き、今のシーンを文脈に入れないもの）か。
pub fn is_skeleton(task: &AiTask) -> bool {
    task.level == TaskLevel::Generate
        && task.output == TaskOutput::Draft
        && !task.context.contains(&ContextItem::Scene)
}

/// 出力の形ごとの、返す形の JSON Schema（構造化出力。接続先で有効にしたときだけ送る。T4-2）。JSON で返す形
/// （指摘・提案・メモの分類案）だけ。読み方（[`parse_json_items`]）は `{"<名前>": [...]}` も読む。
pub fn output_schema(output: TaskOutput) -> Option<OutputSchema> {
    let text = || json!({"type": "string"});
    let (name, item) = match output {
        TaskOutput::Findings => (
            "findings",
            json!({
                "type": "object",
                "properties": {
                    "line": {"type": ["string", "null"]},
                    "scene": {"type": ["string", "null"]},
                    "severity": {"type": "string", "enum": ["error", "warning", "info"]},
                    "message": text(),
                },
                "required": ["severity", "message"],
            }),
        ),
        TaskOutput::Diff => (
            "proposals",
            json!({
                "type": "object",
                "properties": {
                    "line": text(),
                    "before": text(),
                    "after": text(),
                    "reason": text(),
                },
                "required": ["line", "before", "after"],
            }),
        ),
        TaskOutput::Ideas => (
            "ideas",
            json!({
                "type": "object",
                "properties": {
                    "file": text(),
                    "status": {"type": "string", "enum": ["未整理", "採用", "保留", "没"]},
                    "tags": {"type": "array", "items": text()},
                    "reason": text(),
                },
                "required": ["file"],
            }),
        ),
        TaskOutput::IdeaCandidates => (
            "ideas",
            json!({
                "type": "object",
                "properties": {
                    "title": text(),
                    "body": text(),
                    "tags": {"type": "array", "items": text()},
                },
                "required": ["body"],
            }),
        ),
        TaskOutput::PlotCandidates => (
            "candidates",
            json!({
                "type": "object",
                "properties": {
                    "title": text(),
                    "summary": text(),
                    "reason": text(),
                },
                "required": ["title", "summary"],
            }),
        ),
        TaskOutput::Concept => return Some(concept_schema()),
        TaskOutput::Entries => return Some(entries_schema()),
        TaskOutput::FieldCandidates => return Some(super::develop::field_candidates_schema()),
        TaskOutput::EntryQuestions => return Some(super::develop::entry_questions_schema()),
        TaskOutput::ImpactFindings => return Some(super::impact::impact_findings_schema()),
        TaskOutput::ContinuationCandidates => {
            return Some(super::assist::continuation_candidates_schema());
        }
        TaskOutput::Translations => return Some(super::production::translations_schema()),
        TaskOutput::ActingNotes => return Some(super::production::acting_notes_schema()),
        TaskOutput::Summary
        | TaskOutput::Proposals
        | TaskOutput::Draft
        | TaskOutput::Plot
        | TaskOutput::Dialogue => {
            return None;
        }
    };
    Some(OutputSchema {
        name: name.to_owned(),
        schema: json!({
            "type": "object",
            "properties": {name: {"type": "array", "items": item}},
            "required": [name],
        }),
    })
}

/// `system` と静的プレフィックスから OpenAI `prompt_cache_key`（PII・パス非含有ハッシュ）を作る（T6-01、D102）。
pub fn prompt_cache_key_for(system: &str, static_prefix: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in [system, static_prefix] {
        for b in part.bytes().chain(std::iter::once(0x1f)) {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("scn-{hash:016x}")
}

/// 組み立てた文脈を、LLM への依頼にする（返す形・キャッシュ境界・`prompt_cache_key` を添える。T4-2・T6-01・T6-03）。
pub fn chat_request(task: &AiTask, assembled: &Assembled) -> ChatRequest {
    let valid_bp = assembled
        .stable_prefix_bytes
        .filter(|&bp| bp > 0 && assembled.user.get(..bp).is_some());
    // 単発の Compact 実行では Anthropic のキャッシュ書込割増（1.25x）を無駄払いしないよう、
    // 固定プレフィックス有効時または連続／バッチ実行（`cache_eligible`）で 1,024 トークン以上の静的プレフィックスがあるときだけ
    // ブレークポイントを付与する（T6-01、D102）。
    let cache_breakpoint = valid_bp.filter(|&bp| {
        assembled.fixed_prefix
            || (assembled.cache_eligible
                && assembled
                    .user
                    .get(..bp)
                    .is_some_and(|prefix| estimate_tokens(prefix) >= 1_024))
    });
    let prompt_cache_key = valid_bp.and_then(|bp| {
        assembled
            .user
            .get(..bp)
            .map(|prefix| prompt_cache_key_for(&assembled.system, prefix))
    });
    ChatRequest {
        system: Some(assembled.system.clone()),
        messages: vec![ChatMessage {
            role: Role::User,
            content: assembled.user.clone(),
        }],
        // 出力トークンの上限（コンテキスト長から文脈の上限を除いたもの）。u32 に収まらなければ u32 の最大に切り詰める（上限なしで
        // 送らない。T4-10）。
        max_tokens: Some(
            u32::try_from(assembled.context_tokens.saturating_sub(assembled.limit))
                .unwrap_or(u32::MAX),
        ),
        temperature: None,
        schema: output_schema_for_task(task),
        cache_breakpoint,
        prompt_cache_key,
    }
}

/// 送信内容の要約値（エンドポイント、モデル、指示と依頼、CLI の呼び方と実行ファイル、構造化・思考量・出力上限・固定プレフィックスの
/// FNV-1a 64 ビットの16進）。クラウドへは、人が確認した内容と同じときだけ送る（[`run_task`] の `confirmed`）。
pub fn content_digest(conn: &Connection, assembled: &Assembled) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    // CLI で呼ぶなら、呼び方と CLI の場所も混ぜる（API や別の CLI・別のバイナリで確認した内容を、再確認せずに送らない。T4-26、D094）。
    let via = conn.via.is_cli().then(|| conn.via.name());
    let cli = conn.via.is_cli().then(|| conn.cli.as_deref().unwrap_or(""));
    let structured = if assembled.structured { "1" } else { "0" };
    let effort = conn.effort.map_or("", super::connection::Effort::name);
    let context_limit = conn.context_tokens.to_string();
    let output_limit = assembled.output_tokens.to_string();
    let cloud = if conn.cloud { "1" } else { "0" };
    let fixed_prefix = if assembled.fixed_prefix { "1" } else { "0" };
    let prefix_bp = assembled
        .stable_prefix_bytes
        .map_or_else(String::new, |n| n.to_string());
    let cache_eligible = if assembled.cache_eligible { "1" } else { "0" };
    for part in [
        conn.name.as_str(),
        conn.provider.name(),
        conn.via.name(),
        conn.base_url.as_str(),
        conn.endpoint.as_str(),
        conn.model_label(),
        cloud,
        assembled.system.as_str(),
        assembled.user.as_str(),
        structured,
        effort,
        context_limit.as_str(),
        output_limit.as_str(),
        fixed_prefix,
        prefix_bp.as_str(),
        cache_eligible,
    ]
    .into_iter()
    .chain(via)
    .chain(cli)
    {
        for b in part.bytes().chain(std::iter::once(0x1f)) {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

#[derive(Default)]
struct ParsedTaskOutput {
    findings: Vec<Finding>,
    summary: Option<String>,
    proposals: Vec<Proposal>,
    draft: Vec<String>,
    branches: Vec<BranchProposal>,
    skeleton: Vec<SkeletonScene>,
    ideas: Vec<IdeaSuggestion>,
    idea_candidates: Vec<super::brainstorm::IdeaCandidate>,
    concept: Option<ConceptDraft>,
    entries: Option<EntriesDraft>,
    plot: Option<String>,
    plot_candidates: Vec<super::plot::PlotCandidate>,
    field_candidates: Vec<super::develop::FieldCandidate>,
    entry_questions: Vec<super::develop::EntryQuestion>,
    dialogue: Option<String>,
    impact_findings: Vec<super::impact::ImpactFinding>,
    continuation_candidates: Vec<super::assist::ContinuationCandidate>,
    translations: Vec<super::production::TranslationProposalItem>,
    missing_line_ids: Vec<String>,
    acting_notes: Vec<super::production::ActingNoteProposalItem>,
    unread: Vec<String>,
}

impl ParsedTaskOutput {
    /// ドメインフィルタを通過した実際に利用可能な出力項目が 1 件以上あるか（T6-04、fail-closed 採用判定）。
    fn has_usable_items(&self, output: TaskOutput) -> bool {
        match output {
            TaskOutput::Findings => !self.findings.is_empty(),
            TaskOutput::Diff => self.proposals.iter().any(|p| p.before.is_some()),
            TaskOutput::Ideas => !self.ideas.is_empty(),
            TaskOutput::IdeaCandidates => !self.idea_candidates.is_empty(),
            TaskOutput::PlotCandidates => !self.plot_candidates.is_empty(),
            TaskOutput::Concept => self
                .concept
                .as_ref()
                .is_some_and(|c| !c.values.is_empty() || c.body.is_some()),
            TaskOutput::Entries => self.entries.as_ref().is_some_and(|e| !e.entries.is_empty()),
            TaskOutput::FieldCandidates => !self.field_candidates.is_empty(),
            TaskOutput::EntryQuestions => !self.entry_questions.is_empty(),
            TaskOutput::ImpactFindings => !self.impact_findings.is_empty(),
            TaskOutput::ContinuationCandidates => !self.continuation_candidates.is_empty(),
            TaskOutput::Translations => !self.translations.is_empty(),
            TaskOutput::ActingNotes => !self.acting_notes.is_empty(),
            TaskOutput::Summary => self.summary.is_some(),
            TaskOutput::Proposals => !self.branches.is_empty(),
            TaskOutput::Draft => !self.draft.is_empty() || !self.skeleton.is_empty(),
            TaskOutput::Plot => self.plot.is_some(),
            TaskOutput::Dialogue => self.dialogue.is_some(),
        }
    }
}

fn parse_task_output(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    task: &AiTask,
    scene: Option<&str>,
    text: &str,
) -> (ParsedTaskOutput, Option<ParseKind>) {
    let mut out = ParsedTaskOutput::default();
    let unread_if = |empty: bool| {
        if empty && !text.trim().is_empty() {
            vec![text.trim().to_owned()]
        } else {
            Vec::new()
        }
    };
    let kind = match task.output {
        TaskOutput::Summary => {
            out.summary = parse_summary(text);
            out.unread = if out.summary.is_none() && !text.trim().is_empty() {
                vec![text.trim().to_owned()]
            } else {
                Vec::new()
            };
            None
        }
        TaskOutput::Diff => {
            let (found, mut unread, kind) = parse_diff_report(text);
            match (&task.diff_scope, task.target_scene.as_deref()) {
                (Some(DiffScope::Selection), _) => {
                    for mut p in found {
                        if p.line != "selection" {
                            unread.push(format!(
                                "選択範囲外の行 ^{} の案は対象外のため省きました",
                                p.line
                            ));
                            continue;
                        }
                        if super::assist::has_structural_scn_line(&p.after) {
                            unread.push(
                                "言い換え案に見出しやメタ情報（## / ---）が含まれるため省きました"
                                    .to_owned(),
                            );
                            continue;
                        }
                        p.after = p
                            .after
                            .replace("\r\n", "\n")
                            .replace('\r', "\n")
                            .lines()
                            .map(super::assist::strip_trailing_line_id)
                            .collect::<Vec<_>>()
                            .join("\n");
                        if p.after.trim().is_empty() {
                            unread.push("言い換え案が空のため省きました".to_owned());
                            continue;
                        }
                        out.proposals.push(p);
                    }
                }
                (Some(DiffScope::LineIds(allowed)), _) => {
                    let index = build_index(project, ir);
                    let scoped_scene = task.target_scene.as_deref().or(scene);
                    for p in found {
                        let in_allowed = allowed.iter().any(|id| id == &p.line);
                        let in_scene = scoped_scene.is_none_or(|sc| {
                            index
                                .line_ids
                                .iter()
                                .any(|l| l.id == p.line && l.location.scene == sc)
                        });
                        if in_allowed && in_scene {
                            out.proposals.push(p);
                        } else {
                            unread.push(format!(
                                "選択範囲外の行 ^{} の案は対象外のため省きました",
                                p.line
                            ));
                        }
                    }
                }
                (None, Some(target_scene)) => {
                    let index = build_index(project, ir);
                    for p in found {
                        let in_scene = index
                            .line_ids
                            .iter()
                            .any(|l| l.id == p.line && l.location.scene == target_scene);
                        if in_scene {
                            out.proposals.push(p);
                        } else {
                            unread.push(format!(
                                "対象シーン {target_scene} 外の行 ^{} の案は対象外のため省きました",
                                p.line
                            ));
                        }
                    }
                }
                (None, None) => {
                    out.proposals = found;
                }
            }
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::Draft if is_skeleton(task) => {
            let (scenes, mut unread) = parse_skeleton(text);
            out.skeleton = scenes;
            unread.extend(unread_if(out.skeleton.is_empty()));
            out.unread = unread;
            None
        }
        TaskOutput::Draft => {
            out.draft = generated_body(text);
            out.unread = unread_if(out.draft.is_empty());
            None
        }
        TaskOutput::Proposals => {
            let parsed = parse_branch_proposals(text, ir, scene.unwrap_or_default());
            if let Some(expected_target) = task.target_branch_scene.as_deref() {
                let mut unread = Vec::new();
                for p in parsed {
                    if p.target == expected_target && p.stubs.is_empty() {
                        out.branches.push(p);
                    } else {
                        unread.push(format!(
                            "接続先が {expected_target} ではない（または新規スタブを含む）分岐案「{}」は対象外のため省きました",
                            p.label
                        ));
                    }
                }
                if out.branches.is_empty() && unread.is_empty() {
                    unread.extend(unread_if(true));
                }
                out.unread = unread;
            } else {
                out.branches = parsed;
                out.unread = unread_if(out.branches.is_empty());
            }
            None
        }
        TaskOutput::Ideas => {
            let (found, unread, kind) = parse_idea_suggestions_report(text, &sources.ideas);
            out.ideas = found;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::IdeaCandidates => {
            let (found, mut unread, kind) = super::brainstorm::parse_idea_candidates_report(text);
            unread.extend(unread_if(found.is_empty()));
            out.idea_candidates = found;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::Concept => {
            let (draft, unread, kind) = parse_concept_draft_report(text);
            out.concept = draft;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::Entries => {
            let (mut draft, mut unread, kind) = parse_entries_draft_report(text, project);
            // 診断修正（W202 / W806 等）で特定の `(type_id, id)` に絞る指示がある場合は無関係なエントリを除外する（T6-06、D103）。
            if let Some((expected_type, expected_id)) = task.filter_entry_target.as_ref()
                && let Some(ref mut d) = draft
            {
                let before_len = d.entries.len();
                d.entries
                    .retain(|e| &e.type_id == expected_type && &e.id == expected_id);
                if d.entries.len() < before_len {
                    unread.push(format!(
                        "対象外のエントリ案（{expected_type}/{expected_id} 以外）を省きました"
                    ));
                }
            }
            out.entries = draft;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::Plot => {
            out.plot = super::plot::parse_plot_text(text);
            out.unread = unread_if(out.plot.is_none());
            None
        }
        TaskOutput::PlotCandidates => {
            let (found, mut unread, kind) = super::plot::parse_plot_candidates_report(text);
            unread.extend(unread_if(found.is_empty()));
            out.plot_candidates = found;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::FieldCandidates => {
            let entry_path = task.target_entry.as_ref().map(|t| t.path.as_str());
            let (found, mut unread, kind) = super::develop::parse_field_candidates_report(
                text,
                project,
                Some(ir),
                entry_path,
                task.target_keys.as_deref(),
            );
            if found.is_empty() && unread.is_empty() {
                unread.extend(unread_if(true));
            }
            out.field_candidates = found;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::EntryQuestions => {
            let entry_path = task.target_entry.as_ref().map(|t| t.path.as_str());
            let (found, mut unread, kind) =
                super::develop::parse_entry_questions_report(text, project, entry_path);
            if found.is_empty() && unread.is_empty() {
                unread.extend(unread_if(true));
            }
            out.entry_questions = found;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::Dialogue => {
            out.dialogue = super::develop::parse_dialogue(text);
            out.unread = unread_if(out.dialogue.is_none());
            None
        }
        TaskOutput::ImpactFindings => {
            let (found, unread, kind) =
                super::impact::parse_and_resolve_impact_findings_report(text, project, ir, sources);
            out.impact_findings = found;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::ContinuationCandidates => {
            let (found, mut unread, kind) =
                super::assist::parse_continuation_candidates_report(text);
            if found.is_empty() && unread.is_empty() {
                unread.extend(unread_if(true));
            }
            out.continuation_candidates = found;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::Translations => {
            let (found, missing, mut unread, kind) = super::production::parse_translations_report(
                text,
                task.production_context.as_deref(),
            );
            if found.is_empty() && unread.is_empty() {
                unread.extend(unread_if(true));
            }
            out.translations = found;
            out.missing_line_ids = missing;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::ActingNotes => {
            let (found, mut unread, kind) = super::production::parse_acting_notes_report(
                text,
                task.production_context.as_deref(),
            );
            if found.is_empty() && unread.is_empty() && kind != ParseKind::ExplicitEmpty {
                unread.extend(unread_if(true));
            }
            out.acting_notes = found;
            out.unread = unread;
            Some(kind)
        }
        TaskOutput::Findings => {
            let (raw, unread, kind) = parse_findings_report(text);
            out.findings = resolve_findings(project, ir, raw, scene);
            out.unread = unread;
            Some(kind)
        }
    };
    (out, kind)
}

/// タスクを実行する（既定オプション：`PrefixMode::Compact`・JSON 自動修復 1 回）。
#[allow(clippy::too_many_arguments)]
pub fn run_task(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    task: &AiTask,
    scene: Option<&str>,
    conn: &Connection,
    key: Option<&str>,
    confirmed: Option<&str>,
    options: &CallOptions,
    cancel: &AtomicBool,
    on_text: &mut dyn FnMut(Received<'_>),
) -> Result<RunOutcome, RunError> {
    run_task_with_options(
        project,
        ir,
        sources,
        task,
        scene,
        conn,
        key,
        confirmed,
        options,
        RunOptions::default(),
        cancel,
        on_text,
    )
}

/// ストリーミング途中表示のフェーズ（T6-05、D103）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamPhase {
    Thinking,
    Text,
    Repairing,
}

/// ストリーミング進捗通知（T6-05、D103）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunProgress<'a> {
    /// 試行番号（1 = 初回実行、2 = JSON 自動修復リトライ）。
    pub attempt: u32,
    pub phase: StreamPhase,
    /// `reset == false` のときは増分、`reset == true` のときは置換全文（修復開始時は空文字）。
    pub text: &'a str,
    /// true のとき表示バッファをリセットして `text` で置き換える。
    pub reset: bool,
}

/// オプション（プレフィックス方針・JSON 自動修復方針）を指定してタスクを実行する（T6-01・T6-04、D102）。
/// クラウドの接続先では、組み立てた内容の要約値（[`content_digest`]）が `confirmed` と同じでなければ送らない。
#[allow(clippy::too_many_arguments)]
pub fn run_task_with_options(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    task: &AiTask,
    scene: Option<&str>,
    conn: &Connection,
    key: Option<&str>,
    confirmed: Option<&str>,
    options: &CallOptions,
    run_options: RunOptions,
    cancel: &AtomicBool,
    on_text: &mut dyn FnMut(Received<'_>),
) -> Result<RunOutcome, RunError> {
    run_task_with_progress(
        project,
        ir,
        sources,
        task,
        scene,
        conn,
        key,
        confirmed,
        options,
        run_options,
        cancel,
        &mut |p| {
            // 既存コールバック互換：試行 1（初回応答）の進捗のみ通知し、修復試行のテキストを連結させない。
            if p.attempt != 1 {
                return;
            }
            match (p.phase, p.reset) {
                (StreamPhase::Thinking, _) => on_text(Received::Thinking(p.text)),
                (StreamPhase::Text, true) => on_text(Received::Replace(p.text)),
                (StreamPhase::Text, false) => on_text(Received::Text(p.text)),
                (StreamPhase::Repairing, _) => {}
            }
        },
    )
}

/// 試行番号・フェーズ・増分／全文置換つき進捗コールバックでタスクを実行する（T6-05、D103）。
#[allow(clippy::too_many_arguments)]
pub fn run_task_with_progress(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    task: &AiTask,
    scene: Option<&str>,
    conn: &Connection,
    key: Option<&str>,
    confirmed: Option<&str>,
    options: &CallOptions,
    run_options: RunOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(RunProgress<'_>),
) -> Result<RunOutcome, RunError> {
    runnable(task).map_err(RunError::Unsupported)?;
    let assemble_opts = if run_options.cache_prefix {
        AssembleOptions::for_connection_batch(conn, task, run_options.prefix_mode)
    } else {
        AssembleOptions::for_connection(conn, task, run_options.prefix_mode)
    };
    let assembled = assemble_with_options(
        project,
        ir,
        sources,
        task,
        scene,
        conn.budget(),
        assemble_opts,
    );
    if let Some(problem) = assembled.problem {
        return Err(RunError::Context(problem));
    }
    let digest = content_digest(conn, &assembled);
    let check_digest = (conn.cloud && (conn.confirm_before_send || confirmed.is_some()))
        || run_options.enforce_digest;
    if check_digest && confirmed != Some(digest.as_str()) {
        return Err(RunError::Unconfirmed);
    }
    let request = chat_request(task, &assembled);
    let mut _initial_observed = None;
    let mut completion = complete_observing_usage(
        conn,
        key,
        &request,
        options,
        cancel,
        &mut |r| match r {
            Received::Thinking(t) => on_progress(RunProgress {
                attempt: 1,
                phase: StreamPhase::Thinking,
                text: t,
                reset: false,
            }),
            Received::Text(t) => on_progress(RunProgress {
                attempt: 1,
                phase: StreamPhase::Text,
                text: t,
                reset: false,
            }),
            Received::Replace(t) => on_progress(RunProgress {
                attempt: 1,
                phase: StreamPhase::Text,
                text: t,
                reset: true,
            }),
        },
        &mut _initial_observed,
    )?;
    ensure_answer(&completion, request.max_tokens)?;

    let (mut parsed, parse_kind) =
        parse_task_output(project, ir, sources, task, scene, &completion.text);
    // 拒否・安全フィルタ・途中切れ（有効項目なし）は通知なしに「問題なし／指摘なし」にしない（fail-closed。T6-04）。
    if let Some(reason) = refusal_or_filter_reason(&completion) {
        parsed.unread.push(reason);
    } else if is_truncated_stop_reason(completion.stop_reason.as_deref())
        && !parsed.has_usable_items(task.output)
    {
        parsed.unread.push(
            "応答が出力上限で途中で切れたため、結果を読めませんでした（出力トークンの上限を増やすか再実行してください）"
                .to_owned(),
        );
    } else if assembled.structured
        && parse_kind.is_some()
        && completion.text.trim().is_empty()
        && parsed.unread.is_empty()
    {
        parsed
            .unread
            .push("応答が空のため結果を読めませんでした".to_owned());
    }
    let mut repaired = false;
    let mut repair_attempted = false;

    if run_options.repair == RepairPolicy::Once
        && !is_repair_blocked_completion(&completion)
        && let Some(reason) = parse_kind.as_ref().and_then(ParseKind::repair_reason)
        && let Some(repair_req) = build_repair_request(conn, task, &completion.text, reason)
    {
        if cancel.load(Ordering::Relaxed) {
            return Err(RunError::Ai(AiError::Cancelled));
        }
        repair_attempted = true;
        // 試行 2（自動修復）の開始を明示通知し、初回テキストと修復出力が混線しないようにする（T6-05、D103）。
        on_progress(RunProgress {
            attempt: 2,
            phase: StreamPhase::Repairing,
            text: "",
            reset: true,
        });
        let mut observed_repair_usage = None;
        match complete_observing_usage(
            conn,
            key,
            &repair_req,
            options,
            cancel,
            &mut |r| {
                on_progress(RunProgress {
                    attempt: 2,
                    phase: StreamPhase::Repairing,
                    text: r.text(),
                    reset: r.is_replace(),
                });
            },
            &mut observed_repair_usage,
        ) {
            Ok(rep_comp) => {
                completion.usage.accumulate(rep_comp.usage);
                completion.thinking_chars = completion
                    .thinking_chars
                    .saturating_add(rep_comp.thinking_chars);
                if ensure_answer(&rep_comp, repair_req.max_tokens).is_ok()
                    && !is_repair_blocked_completion(&rep_comp)
                {
                    let (rep_parsed, rep_kind) =
                        parse_task_output(project, ir, sources, task, scene, &rep_comp.text);
                    // fail-closed：構文抽出（ValidItems）かつドメインフィルタ後も有効項目が 1 件以上あるときだけ採用する。
                    if rep_kind.as_ref().is_some_and(ParseKind::is_adopted_repair)
                        && rep_parsed.has_usable_items(task.output)
                    {
                        completion.text = rep_comp.text;
                        completion.stop_reason = rep_comp.stop_reason;
                        parsed = rep_parsed;
                        repaired = true;
                    }
                }
                if !repaired {
                    parsed.unread.push(
                        "JSON の自動修復リトライを試みましたが読めなかったため、初回の応答を表示します"
                            .to_owned(),
                    );
                }
            }
            Err(
                e @ (AiError::Cancelled
                | AiError::Auth { .. }
                | AiError::CloudNotAllowed(_)
                | AiError::NoKey(_)
                | AiError::Insecure),
            ) => return Err(RunError::Ai(e)),
            Err(AiError::Http { status, message }) if status == 401 || status == 403 => {
                return Err(RunError::Ai(AiError::Http { status, message }));
            }
            Err(_) => {
                // ストリーム途中で失敗した場合も、受信済みの課金トークンは必ず合算する（T6-02・T6-04）。
                if let Some(u) = observed_repair_usage {
                    completion.usage.accumulate(u);
                }
                parsed.unread.push(
                    "JSON の自動修復リトライに失敗したため、初回の応答を表示します".to_owned(),
                );
            }
        }
    }

    let text = completion.text.clone();
    Ok(RunOutcome {
        task: task.id.clone(),
        scene: scene.map(str::to_owned),
        connection: conn.name.clone(),
        model: conn.model_label().to_owned(),
        findings: parsed.findings,
        summary: parsed.summary,
        proposals: parsed.proposals,
        draft: parsed.draft,
        branches: parsed.branches,
        skeleton: parsed.skeleton,
        ideas: parsed.ideas,
        idea_candidates: parsed.idea_candidates,
        concept: parsed.concept,
        entries: parsed.entries,
        plot: parsed.plot,
        plot_candidates: parsed.plot_candidates,
        field_candidates: parsed.field_candidates,
        entry_questions: parsed.entry_questions,
        dialogue: parsed.dialogue,
        impact_findings: parsed.impact_findings,
        continuation_candidates: parsed.continuation_candidates,
        translations: parsed.translations,
        missing_line_ids: parsed.missing_line_ids,
        acting_notes: parsed.acting_notes,
        unread: parsed.unread,
        text,
        completion,
        repaired,
        repair_attempted,
        fixed_prefix: assembled.fixed_prefix,
        input_digest: digest,
    })
}
