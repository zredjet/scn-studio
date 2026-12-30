//! 本文エディタ右パネルの 1 クリック AI 支援（T5-07、D098）：
//! - カーソル位置の続き 3 方向数行提案（`continue_scene`、`output: continuation_candidates`）
//! - 選択範囲の言い換え（`rephrase` の選択範囲リクエスト `RephraseSelectionRequest`）

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::client::OutputSchema;
use super::develop::append_prompt;
use super::repair::ParseKind;
use super::run::parse_json_items_report;
use super::task::{AiTask, DiffScope};

/// 続き提案の既定数と上限。
const DEFAULT_CONTINUATIONS: usize = 3;
const MAX_CONTINUATIONS: usize = 5;
/// カーソル前後に添える本文抜粋の文字数上限（8K ローカル予算を圧迫しないため）。
const MAX_BEFORE_CURSOR_CHARS: usize = 1_200;
const MAX_AFTER_CURSOR_CHARS: usize = 400;
/// 選択範囲言い換えの上限文字数。
const MAX_SELECTION_CHARS: usize = 4_000;

/// カーソル位置の続き提案 1 案（T5-07、D098）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContinuationCandidate {
    /// 方向性の短い見出し（例：「感情を深める」「展開を動かす」「間・余韻を置く」）。
    pub label: String,
    /// この方向の狙い（任意）。
    pub reason: Option<String>,
    /// そのままエディタへ挿入できる .scn 本文（3〜6 行程度、行ID なし）。
    pub text: String,
}

/// カーソル位置の続き提案（`continue_scene`）のリクエスト JSON。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContinueSceneRequest {
    /// カーソル直前までの本文抜粋（未保存編集を含む）。
    #[serde(default)]
    pub before_cursor: String,
    /// カーソル直後にある本文抜粋（あれば。つなぎ目を自然にする）。
    #[serde(default)]
    pub after_cursor: Option<String>,
    /// 作者が指定した方向性（任意）。
    #[serde(default)]
    pub direction: Option<String>,
    /// 案の数（既定 3、1〜5）。
    #[serde(default)]
    pub count: Option<usize>,
}

/// 選択範囲の言い換え（`rephrase` の拡張）リクエスト JSON（T5-07、D098）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RephraseSelectionRequest {
    /// 言い換え対象の選択範囲テキスト（必須）。
    pub selection: String,
    /// 選択範囲に含まれる行ID（`^` なし。未保存行などで無ければ空）。
    #[serde(default)]
    pub line_ids: Vec<String>,
    /// 言い換えの方向性（任意：例「簡潔に」「感情を強める」）。
    #[serde(default)]
    pub direction: Option<String>,
}

fn tail_chars(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        text.to_owned()
    } else {
        let start = chars.len() - max;
        let tail: String = chars.get(start..).unwrap_or_default().iter().collect();
        format!("…\n{tail}")
    }
}

fn head_chars(text: &str, max: usize) -> String {
    let mut iter = text.chars();
    let head: String = iter.by_ref().take(max).collect();
    if iter.next().is_some() {
        format!("{head}\n…")
    } else {
        head
    }
}

/// `output: continuation_candidates` タスクへカーソル位置文脈と方向性を差し込む。
pub fn with_continue_scene_request(
    task: &AiTask,
    request: &ContinueSceneRequest,
) -> Result<AiTask, String> {
    let count = request
        .count
        .unwrap_or(DEFAULT_CONTINUATIONS)
        .clamp(1, MAX_CONTINUATIONS);
    let mut extra = Vec::new();
    let before = request.before_cursor.replace("\r\n", "\n");
    if !before.trim().is_empty() {
        extra.push(format!(
            "【カーソル直前の本文（この直後に続けてください）】\n{}",
            tail_chars(before.trim_end(), MAX_BEFORE_CURSOR_CHARS)
        ));
    }
    if let Some(after) = request
        .after_cursor
        .as_deref()
        .map(|s| s.replace("\r\n", "\n"))
        .filter(|s| !s.trim().is_empty())
    {
        extra.push(format!(
            "【カーソル直後に続く既存の本文（つながりを意識してください）】\n{}",
            head_chars(after.trim_start(), MAX_AFTER_CURSOR_CHARS)
        ));
    }
    if let Some(dir) = request
        .direction
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        extra.push(format!("特に意識したい方向性：{dir}"));
    }
    extra.push(format!(
        "案の数：{count}方向（各案は 3〜6 行程度の .scn 本文。互いに展開や感情の切り口を変えてください）"
    ));
    let mut t = task.clone();
    t.prompt = append_prompt(t.prompt, &extra);
    Ok(t)
}

/// 行IDの妥当性（4〜12文字の小文字英数字）。
pub(super) fn is_valid_line_id(id: &str) -> bool {
    (4..=12).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// シーン構造を壊す見出し・メタ情報区切り行（`## `・`# `・`---`）が含まれるか。
pub(super) fn has_structural_scn_line(text: &str) -> bool {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .lines()
        .any(|l| {
            let s = l.trim_start();
            s.starts_with("## ") || s.starts_with("# ") || l.trim() == "---"
        })
}

/// 選択範囲の言い換えリクエストを `output: diff` タスクへ差し込む。
pub fn with_rephrase_selection_request(
    task: &AiTask,
    request: &RephraseSelectionRequest,
) -> Result<AiTask, String> {
    let normalized = request.selection.replace("\r\n", "\n").replace('\r', "\n");
    // 先頭・末尾の改行だけを除き、全角空白の段落字下げや行頭の空白は保持する。
    let selection = normalized.trim_matches('\n');
    if selection.trim().is_empty() {
        return Err("言い換え対象の本文を選択してください".to_owned());
    }
    let char_count = selection.chars().count();
    if char_count > MAX_SELECTION_CHARS {
        return Err(format!(
            "選択範囲が長すぎます（{char_count}文字。上限 {MAX_SELECTION_CHARS}文字）。範囲を分けて言い換えてください"
        ));
    }
    let mut clean_ids: Vec<String> = Vec::new();
    for raw in &request.line_ids {
        let id = raw.trim().trim_start_matches('^').trim();
        if id.is_empty() {
            continue;
        }
        if !is_valid_line_id(id) {
            return Err(format!("行ID「{raw}」の形式が正しくありません"));
        }
        if !clean_ids.iter().any(|x| x == id) {
            clean_ids.push(id.to_owned());
        }
    }

    let mut extra = vec![format!("【言い換え対象の選択範囲】\n{selection}")];
    let diff_scope = if !clean_ids.is_empty() {
        let formatted: Vec<String> = clean_ids.iter().map(|id| format!("^{id}")).collect();
        extra.push(format!(
            "対象の行ID：{}（この行IDの範囲だけを対象に言い換え案を出してください。他の行は変更しないでください）",
            formatted.join("、")
        ));
        DiffScope::LineIds(clean_ids)
    } else {
        extra.push(
            "選択範囲にはまだ行IDが付いていないため、JSON の `line` に \"selection\" を指定し、`before` に元の文、`after` に言い換え案（改行を含めてもよい）を1件返してください。"
                .to_owned(),
        );
        DiffScope::Selection
    };
    if let Some(dir) = request
        .direction
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        extra.push(format!("言い換えの方向性：{dir}"));
    }
    let mut t = task.clone();
    t.diff_scope = Some(diff_scope);
    t.prompt = append_prompt(t.prompt, &extra);
    Ok(t)
}

/// 続き提案（`continuation_candidates`）の閉じた構造化出力スキーマ（OpenAI / Codex strict・AGY・ローカル対応）。
pub fn continuation_candidates_schema() -> OutputSchema {
    let text = || json!({"type": "string"});
    let nullable_text = || json!({"type": ["string", "null"]});
    OutputSchema {
        name: "continuation_candidates".to_owned(),
        schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "candidates": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "label": text(),
                            "reason": nullable_text(),
                            "text": text(),
                        },
                        "required": ["label", "reason", "text"],
                    },
                },
            },
            "required": ["candidates"],
        }),
    }
}

/// 挿入テキストの各行からコードフェンスと末尾の行ID（` ^xxxx`・タブ区切り・大文字含む）を取り除き、
/// シーン構造を壊す見出し・メタ情報区切りが含まれていれば拒否する。
fn sanitize_continuation_text(raw: &str) -> Result<String, &'static str> {
    let norm = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = Vec::new();
    for line in norm.lines() {
        if line.trim_start().starts_with("```") {
            continue;
        }
        let s = line.trim_start();
        if s.starts_with("## ") || s.starts_with("# ") || line.trim() == "---" {
            return Err("見出しやメタ情報（## / ---）が含まれるため省きました");
        }
        lines.push(strip_trailing_line_id(line).to_owned());
    }
    let joined = lines.join("\n");
    let trimmed = joined.trim_matches('\n').to_owned();
    if trimmed.trim().is_empty() {
        return Err("本文が空のため省きました");
    }
    Ok(trimmed)
}

pub(super) fn strip_trailing_line_id(line: &str) -> &str {
    let trimmed = line.trim_end_matches([' ', '\t']);
    let Some(caret) = trimmed.rfind('^') else {
        return line;
    };
    let Some(before_caret) = trimmed.get(..caret) else {
        return line;
    };
    let Some(id) = trimmed.get(caret + 1..) else {
        return line;
    };
    if !before_caret.ends_with([' ', '\t']) {
        return line;
    }
    if (3..=24).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        before_caret.trim_end_matches([' ', '\t'])
    } else {
        line
    }
}

/// 応答からカーソル位置の続き候補（[`ContinuationCandidate`]）を読む。
pub fn parse_continuation_candidates(text: &str) -> (Vec<ContinuationCandidate>, Vec<String>) {
    let (items, unread, _) = parse_continuation_candidates_report(text);
    (items, unread)
}

/// 続き候補のパースと、構造行サニタイズ前の [`ParseKind`] を返す（T6-04、D102）。
pub(super) fn parse_continuation_candidates_report(
    text: &str,
) -> (Vec<ContinuationCandidate>, Vec<String>, ParseKind) {
    if text.trim().is_empty() {
        return (
            Vec::new(),
            vec!["応答が空のため続きの案を読めませんでした".to_owned()],
            ParseKind::ExplicitEmpty,
        );
    }
    enum ParsedCand {
        Ok(ContinuationCandidate),
        Rejected(String),
    }
    let (parsed, mut unread, kind) = parse_json_items_report(text, "candidates", &|v: &Value| {
        let label = v
            .get("label")
            .or_else(|| v.get("direction"))
            .or_else(|| v.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)?;
        let reason = v
            .get("reason")
            .or_else(|| v.get("note"))
            .or_else(|| v.get("intent"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let raw_text = v
            .get("text")
            .or_else(|| v.get("body"))
            .or_else(|| v.get("lines"))
            .and_then(|val| match val {
                Value::String(s) => Some(s.clone()),
                Value::Array(arr) => {
                    let parts: Vec<&str> = arr.iter().filter_map(Value::as_str).collect();
                    (!parts.is_empty()).then(|| parts.join("\n"))
                }
                _ => None,
            })?;
        match sanitize_continuation_text(&raw_text) {
            Ok(cleaned) => Some(ParsedCand::Ok(ContinuationCandidate {
                label,
                reason,
                text: cleaned,
            })),
            Err(why) => Some(ParsedCand::Rejected(format!("「{label}」は{why}"))),
        }
    });
    let mut items = Vec::new();
    for entry in parsed {
        match entry {
            ParsedCand::Ok(c) => items.push(c),
            ParsedCand::Rejected(note) => unread.push(note),
        }
    }
    if items.is_empty() && unread.is_empty() {
        if matches!(kind, ParseKind::ExplicitEmpty | ParseKind::ValidItems) {
            unread.push("続きの案が見つかりませんでした".to_owned());
        } else {
            unread.push(text.trim().to_owned());
        }
    }
    (items, unread, kind)
}
