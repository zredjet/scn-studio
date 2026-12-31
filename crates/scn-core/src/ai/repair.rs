//! JSON パース失敗時の 1 回軽量自動修復リトライ（Phase 6 Wave 0、T6-04、D102）。
//!
//! - ドメインフィルタ（`DiffScope`・`target_keys`・未知メモ・構造行除外）の **前段階** で JSON 構文／スキーマ抽出結果
//!   （[`ParseKind`]）を分類する。
//! - 空応答・モデル拒否（`refusal`）・`content_filter`・`length`/`max_tokens` 途中切れ・部分成功（有効項目 1 件以上）・
//!   正当な空コンテナ（`[]`・`{"findings": []}` 等）では **絶対に発動しない**。
//! - 作品全文脈は再送せず、「失敗箇所の診断＋期待 JSON Schema＋元の壊れた出力（切り詰めなしで収まる場合のみ）」を
//!   同一接続先へ 1 回だけ送る。
//! - **修復結果が [`ParseKind::ValidItems`]（有効項目 1 件以上）になったときだけ採用**し、非空の壊れた応答が
//!   空配列へ化けて「問題なし」扱いになる事故を構造的に禁止する（fail-closed）。

use serde_json::Value;

use super::client::{ChatMessage, ChatRequest, Completion, Role, estimate_tokens};
use super::connection::Connection;
use super::schema::{effective_output_schema, output_schema_for_task};
use super::task::{AiTask, DiffScope, TaskOutput};

/// ドメインフィルタ前の JSON 構文／スキーマ抽出結果（T6-04、D102）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseKind {
    /// JSON 構文・スキーマ抽出を通過した有効項目が 1 件以上ある（後段のドメインフィルタで 0 件になっても再試行しない）。
    ValidItems,
    /// 正当な空コンテナ（`[]`・`{"findings": []}` 等、読めなかった要素 0 件）、または空応答。
    ExplicitEmpty,
    /// JSON コンテナは認識できたが、要素（またはキー）が 1 件以上あるのに 1 件もスキーマ抽出を通らなかった（誤キー名等）。
    MalformedItems { reason: String },
    /// 非空テキストが JSON として読めなかった（閉じ括弧欠落・末尾カンマ・JSON 周辺崩れ等）。
    Unrecognized { reason: String },
}

impl ParseKind {
    /// 自動修復リトライの対象となる失敗種別なら診断理由を返す。
    pub fn repair_reason(&self) -> Option<&str> {
        match self {
            Self::MalformedItems { reason } | Self::Unrecognized { reason } => Some(reason),
            Self::ValidItems | Self::ExplicitEmpty => None,
        }
    }

    /// 修復結果として採用できるか（fail-closed：有効項目が 1 件以上あるときだけ採用。空配列化けを禁止）。
    pub fn is_adopted_repair(&self) -> bool {
        matches!(self, Self::ValidItems)
    }
}

/// JSON 自動修復リトライの方針（T6-04、D102）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RepairPolicy {
    /// 既定：JSON パース失敗時に 1 回だけ軽量修復リトライを行う。
    #[default]
    Once,
    /// 修復リトライを行わない。
    Never,
}

/// 応答が長さ・コンテキスト上限による途中切れで終わったか（大文字・小文字を区別しない。T6-04）。
pub fn is_truncated_stop_reason(reason: Option<&str>) -> bool {
    reason.is_some_and(|r| {
        matches!(
            r.trim().to_ascii_lowercase().as_str(),
            "length" | "max_tokens" | "model_context_window_exceeded"
        )
    })
}

/// 応答がモデル拒否・安全性フィルタで遮断されたか。該当すれば表示用の説明を返す（T6-04）。
pub fn refusal_or_filter_reason(completion: &Completion) -> Option<String> {
    if let Some(refusal) = completion
        .refusal
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        return Some(format!("モデルが応答を拒否しました：{refusal}"));
    }
    let reason = completion.stop_reason.as_deref()?.trim();
    match reason.to_ascii_lowercase().as_str() {
        "content_filter" | "refusal" | "safety" | "recitation" | "prohibited_content"
        | "blocklist" | "spii" => Some(format!(
            "モデルの安全フィルタまたは拒否により応答が遮断されました（{reason}）"
        )),
        _ => None,
    }
}

/// 壊れたテキストに対して `serde_json` の構文エラー位置（行・列）を含む短い診断文を返す（T6-04）。
pub fn json_syntax_diagnostic(text: &str) -> String {
    let trimmed = text.trim();
    match serde_json::from_str::<Value>(trimmed) {
        Err(err) => format!(
            "JSON 構文エラー（{}行{}列目付近）：{err}",
            err.line(),
            err.column()
        ),
        Ok(_) => "有効な JSON ではありますが、期待するトップレベル構造と一致しません".to_owned(),
    }
}

/// 終端応答の状態から、軽量修復リトライを禁止すべきケースを最優先で除外する（T6-04、D102）。
///
/// 空応答・拒否（`refusal`）・`content_filter`/安全フィルタ・`length`/`max_tokens`/`model_context_window_exceeded` 途中切れでは修復しない。
pub fn is_repair_blocked_completion(completion: &Completion) -> bool {
    completion.text.trim().is_empty()
        || refusal_or_filter_reason(completion).is_some()
        || is_truncated_stop_reason(completion.stop_reason.as_deref())
}

/// 軽量修復リクエストを組み立てる。
///
/// 元の壊れた出力と送る構造化スキーマの合計が切り詰めなしで接続先の文脈上限（`limit`）に収まらない場合は
/// `None` を返し、通知なしに後ろの項目を切り捨てない（T6-04、D102）。
pub fn build_repair_request(
    conn: &Connection,
    task: &AiTask,
    broken_text: &str,
    reason: &str,
) -> Option<ChatRequest> {
    let raw_schema = output_schema_for_task(task)?;
    let effective = effective_output_schema(conn, task);
    let schema_for_prompt = effective.as_ref().unwrap_or(&raw_schema);
    let schema_json = serde_json::to_string(&schema_for_prompt.schema).ok()?;
    let mut system = String::from(
        "あなたは壊れた応答を指定された JSON スキーマに合う有効な JSON へ整形する修正係です。\n\
         元の応答に含まれる内容・意味・ID だけをそのまま構造化し、新しい事実や項目を創作しないでください。\n\
         前置き・解説・コードブロック（```）は書かず、有効な JSON だけを返してください。",
    );
    if task.output == TaskOutput::Diff && matches!(task.diff_scope, Some(DiffScope::Selection)) {
        system.push_str(
            "\n選択範囲の言い換えのため、`line` は必ず \"selection\" にし、見出し（##）・メタ情報（---）・行ID（^xxxx）は含めないでください。",
        );
    }
    let user = format!(
        "直前の応答を JSON として読めませんでした。\n\n\
         【パース失敗の理由】\n{reason}\n\n\
         【期待する JSON Schema】\n{schema_json}\n\n\
         【元の壊れた応答（この内容だけを整形してください）】\n\
         <broken_output>\n{}\n</broken_output>",
        broken_text.trim()
    );
    let budget = conn.budget();
    let output_tokens = budget.output();
    let limit = budget.context_tokens.saturating_sub(output_tokens);
    // 構造化出力有効時は API 側へ別送される JSON Schema 分のトークンも予算へ含めて安全側に見積もる。
    let wire_schema_tokens = if effective.is_some() {
        estimate_tokens(&schema_json)
    } else {
        0
    };
    let needed = estimate_tokens(&system)
        .saturating_add(estimate_tokens(&user))
        .saturating_add(wire_schema_tokens);
    if needed > limit {
        return None;
    }
    Some(ChatRequest {
        system: Some(system),
        messages: vec![ChatMessage {
            role: Role::User,
            content: user,
        }],
        max_tokens: Some(u32::try_from(output_tokens).unwrap_or(u32::MAX)),
        temperature: None,
        schema: Some(raw_schema),
        cache_breakpoint: None,
        prompt_cache_key: None,
    })
}
