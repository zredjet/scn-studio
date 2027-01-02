//! LLM の呼び出し（T3-5、D066）：OpenAI 互換のチャットの補完と、Anthropic の Messages API。
//!
//! - どちらもストリーミング（SSE）で依頼し、届いた文字を順に渡す。サーバーがストリーミングで返さなければ
//!   （`text/event-stream` でなければ）、まとめての応答として読む。
//! - タイムアウトは、つなぐまでと、次のデータが届くまで（全体の時間は区切らない）。
//! - 取り消しは、データの合間に確認する。
//! - トークン数は応答の `usage`。無ければ、送った文字と受け取った文字から見積もる（`estimated`）。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::connection::{Connection, Provider, Via};
use super::schema::{anthropic_schema, strict_schema};

/// Messages API で `max_tokens` を書かないときの上限（Messages API では必須）。
pub const ANTHROPIC_MAX_TOKENS: u32 = 4096;
/// Messages API のバージョン（`anthropic-version`）。
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
/// 受け取る量の上限（壊れたサーバーが送り続けても止める）。
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
/// 誤りの応答から読む量の上限。
const MAX_ERROR_BYTES: u64 = 64 * 1024;
/// モデルの一覧の応答から読む量の上限。
const MAX_LIST_BYTES: u64 = 4 * 1024 * 1024;

/// 発言の役。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

/// 依頼する内容。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatRequest {
    /// 指示（OpenAI 互換では最初の `system` の発言、Messages API では `system`）。
    pub system: Option<String>,
    pub messages: Vec<ChatMessage>,
    /// 返す長さの上限。Messages API では無ければ [`ANTHROPIC_MAX_TOKENS`]。
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    /// 返す形（構造化出力。接続先で有効にしたときだけ送る。T4-2・T6-03）。
    pub schema: Option<OutputSchema>,
    /// 先頭の `User` メッセージ内の固定プレフィックス終端バイト位置（Anthropic `cache_control` 付与位置。T6-01）。
    pub cache_breakpoint: Option<usize>,
    /// OpenAI 公式 API 向けのキャッシュルーティングキー（`prompt_cache_key`。PII なしハッシュ。T6-01）。
    pub prompt_cache_key: Option<String>,
}

/// 返す形の JSON Schema（OpenAI 互換の `response_format` の `json_schema`。T4-2）。
#[derive(Debug, Clone, PartialEq)]
pub struct OutputSchema {
    pub name: String,
    pub schema: Value,
}

/// 届いた文字（進み具合・ストリーミング途中表示に使う）。思考内容（`<think>` の中、`reasoning_content`）は
/// 本文に入れない（T4-2・T6-05）。`Replace` は Codex の途中書き直しや単独 `</think>` 検出時の全文置換。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Received<'a> {
    Text(&'a str),
    Thinking(&'a str),
    Replace(&'a str),
}

impl<'a> Received<'a> {
    pub fn text(&self) -> &'a str {
        match self {
            Self::Text(t) | Self::Thinking(t) | Self::Replace(t) => t,
        }
    }

    pub fn thinking(&self) -> bool {
        matches!(self, Self::Thinking(_))
    }

    pub fn is_replace(&self) -> bool {
        matches!(self, Self::Replace(_))
    }
}

/// タイムアウト。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallOptions {
    /// つなぐまで。
    pub connect_timeout: Duration,
    /// 次のデータが届くまで（応答の始まりを待つ間も含む。ローカルのモデルの読み込みを待てる長さ）。
    pub idle_timeout: Duration,
}

impl Default for CallOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(180),
        }
    }
}

/// トークン数（全 5 系統で `input_tokens` はキャッシュ読取・書込を含む総入力トークン数に統一。T6-02、D102）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct Usage {
    /// 総入力トークン数（キャッシュ読取・書込を含む）。
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub input_tokens: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub output_tokens: u64,
    /// キャッシュから読まれた入力トークン数（`input_tokens` の内数）。
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub cached_input_tokens: u64,
    /// キャッシュへ新規書き込みされた入力トークン数（`input_tokens` の内数）。
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub cache_creation_input_tokens: u64,
    /// 応答に数が無く、文字数から見積もった。
    #[serde(default)]
    pub estimated: bool,
}

impl Usage {
    /// 複数回の呼び出し（初回＋修復リトライ等）の使用量を安全に合算する。
    pub fn accumulate(&mut self, other: Self) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cached_input_tokens = self
            .cached_input_tokens
            .saturating_add(other.cached_input_tokens)
            .min(self.input_tokens);
        self.cache_creation_input_tokens = self
            .cache_creation_input_tokens
            .saturating_add(other.cache_creation_input_tokens)
            .min(self.input_tokens.saturating_sub(self.cached_input_tokens));
        self.estimated |= other.estimated;
    }

    /// キャッシュ読取分を除いた実質消費トークン数（自律実行の `budget.tokens` 判定用。D102）。
    pub fn billable_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_sub(self.cached_input_tokens)
            .saturating_add(self.output_tokens)
    }

    /// トークン数が 1 つも記録されていないか（見積もりフォールバック判定用）。
    pub fn is_empty(&self) -> bool {
        self.input_tokens == 0
            && self.output_tokens == 0
            && self.cached_input_tokens == 0
            && self.cache_creation_input_tokens == 0
    }
}

/// 応答。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Completion {
    pub text: String,
    pub usage: Usage,
    /// 終わった理由（`stop`、`length`、`end_turn`、`max_tokens` など。サーバーの書いたまま）。
    pub stop_reason: Option<String>,
    /// 思考内容の字数（本文から除いたもの。T4-2）。
    pub thinking_chars: u64,
    /// モデルが回答を拒否したときの理由文（OpenAI `refusal` 等。T6-04）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
}

/// 呼び出しの誤り。文にキーを含めない。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    #[error(
        "接続先「{0}」はクラウドです。環境設定で、この端末からクラウドへ送ることを許可してから使います"
    )]
    CloudNotAllowed(String),
    #[error("接続先「{0}」のキーがありません。環境設定でキーを保存します")]
    NoKey(String),
    #[error("暗号化しない http の URL では、キーをクラウドへ送りません（https にします）")]
    Insecure,
    #[error("接続先につなげません：{0}")]
    Connect(String),
    #[error("応答がありません（タイムアウト）")]
    Timeout,
    #[error("取り消しました")]
    Cancelled,
    #[error("認証に失敗しました（{status}）：{message}")]
    Auth { status: u16, message: String },
    #[error("接続先が誤りを返しました（{status}）：{message}")]
    Http { status: u16, message: String },
    #[error("接続先が途中で誤りを返しました：{0}")]
    Server(String),
    #[error("応答を読めません：{0}")]
    Protocol(String),
    /// 思考だけで出力トークンの上限に達し、回答が無い（T4-2）。`max_tokens` は送った出力トークンの上限（T4-10）。
    #[error("{}", thinking_only_message(*.chars, *.max_tokens))]
    ThinkingOnly { chars: u64, max_tokens: Option<u32> },
}

fn thinking_only_message(chars: u64, max_tokens: Option<u32>) -> String {
    let limit = max_tokens.map_or_else(String::new, |n| format!("（{n} トークン）"));
    format!(
        "思考だけで出力トークンの上限{limit}に達し、回答がありません（思考 {chars} 字）。環境設定で接続先の「出力トークンの上限」を増やすか、思考を無効にしたモデルを使います"
    )
}

/// 思考内容の開きと閉じのタグ（T4-2）。
const THINK_TAGS: [(&str, &str); 2] = [("<think>", "</think>"), ("<thinking>", "</thinking>")];

/// 本文から思考内容を除く（T4-2）：初めの `<think>…</think>`（閉じが無ければ終わりまで）か、開きが無く閉じだけが
/// あるときはその前まで。除いた字数（前後の空白を除いて数える。思考を無効にしたモデルの空の `<think></think>` は0）も
/// 返す。
pub fn strip_thinking(text: &str) -> (String, u64) {
    let count = |t: &str| chars_of(t.trim());
    let lead = text.trim_start();
    for (open, close) in THINK_TAGS {
        if let Some(rest) = lead.strip_prefix(open) {
            return match rest.split_once(close) {
                Some((thought, answer)) => (answer.trim_start().to_owned(), count(thought)),
                None => (String::new(), count(rest)),
            };
        }
    }
    for (open, close) in THINK_TAGS {
        if let Some((thought, answer)) = text.split_once(close)
            && !thought.contains(open)
        {
            return (answer.trim_start().to_owned(), count(thought));
        }
    }
    (text.to_owned(), 0)
}

/// 応答が `<think>` で始まっておらず、そのまままたはコードフェンス除去後に妥当な JSON として読めるか（T6-03）。
/// 構造化出力の JSON 文字列値に含まれるリテラル `</think>` を誤切断しないために使う。
pub(super) fn is_valid_json_or_fenced_json(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || THINK_TAGS.iter().any(|(open, _)| trimmed.starts_with(open)) {
        return false;
    }
    if serde_json::from_str::<Value>(trimmed).is_ok() {
        return true;
    }
    let unfenced = super::run::without_fences(trimmed);
    let unfenced = unfenced.trim();
    !unfenced.is_empty() && serde_json::from_str::<Value>(unfenced).is_ok()
}

/// 答えがあるか（T4-2）：思考内容を除くと空で、長さの上限で終わったら、回答の無い誤り。タスクの実行で使う
/// （「接続を試す」では誤りにしない）。`max_tokens` は送った出力トークンの上限（誤りの文に添える。T4-10）。
pub fn ensure_answer(completion: &Completion, max_tokens: Option<u32>) -> Result<(), AiError> {
    let ended_by_length =
        super::repair::is_truncated_stop_reason(completion.stop_reason.as_deref());
    if completion.text.trim().is_empty() && completion.thinking_chars > 0 && ended_by_length {
        return Err(AiError::ThinkingOnly {
            chars: completion.thinking_chars,
            max_tokens,
        });
    }
    Ok(())
}

/// ストリームの途中で思考タグ（`<think>` / `<thinking>`）と本文を境界単位で分割する共有サニタイザ（T6-05、D103）。
///
/// - 1 チャンク内に `</think>答え…` が混在しても回答の冒頭を落とさない。
/// - `<` で始まる通常の本文（`<br>` 等）を思考扱いして欠落させない。
/// - 開きタグ無しの単独 `</think>` を後から検出したときは `Received::Replace` で直前の思考プレビューを消去する。
/// - 構造化出力（JSON）内のリテラル `</think>` は誤って思考閉じタグ扱いしない。
#[derive(Debug)]
pub(super) struct ThinkTracker {
    structured: bool,
    state: ThinkState,
    buffer: String,
    answer_buf: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThinkState {
    Undecided,
    Thinking { close: &'static str },
    Answer { allow_orphan_close: bool },
}

impl Default for ThinkTracker {
    fn default() -> Self {
        Self::new(false)
    }
}

impl ThinkTracker {
    const MAX_ORPHAN_SCAN_BYTES: usize = 64 * 1024;

    pub(super) fn new(structured: bool) -> Self {
        Self {
            structured,
            state: ThinkState::Undecided,
            buffer: String::new(),
            answer_buf: String::new(),
        }
    }

    /// 受信したテキスト差分を思考部と本文部に分割して `on_text` へ通知する。
    pub(super) fn push(&mut self, delta: &str, on_text: &mut dyn FnMut(Received<'_>)) {
        if delta.is_empty() {
            return;
        }
        match self.state {
            ThinkState::Undecided => {
                self.buffer.push_str(delta);
                let lead = self.buffer.trim_start();
                if lead.is_empty() {
                    return;
                }
                if self.structured && (lead.starts_with('{') || lead.starts_with('[')) {
                    let buf = std::mem::take(&mut self.buffer);
                    self.state = ThinkState::Answer {
                        allow_orphan_close: false,
                    };
                    on_text(Received::Text(&buf));
                    return;
                }
                if let Some((open, close, rest_len)) =
                    THINK_TAGS.iter().find_map(|&(open, close)| {
                        lead.strip_prefix(open)
                            .map(|rest| (open, close, rest.len()))
                    })
                {
                    let total = self.buffer.len();
                    let head_len = total.saturating_sub(rest_len);
                    let open_part = self.buffer.get(..head_len).unwrap_or(open).to_owned();
                    let rest = self.buffer.get(head_len..).unwrap_or_default().to_owned();
                    self.buffer.clear();
                    self.state = ThinkState::Thinking { close };
                    if !open_part.is_empty() {
                        on_text(Received::Thinking(&open_part));
                    }
                    if !rest.is_empty() {
                        self.push_thinking(&rest, close, on_text);
                    }
                    return;
                }
                if THINK_TAGS.iter().any(|(open, _)| open.starts_with(lead)) {
                    return;
                }
                let buf = std::mem::take(&mut self.buffer);
                self.state = ThinkState::Answer {
                    allow_orphan_close: true,
                };
                self.push_answer(&buf, on_text);
            }
            ThinkState::Thinking { close } => {
                self.push_thinking(delta, close, on_text);
            }
            ThinkState::Answer { .. } => {
                self.push_answer(delta, on_text);
            }
        }
    }

    /// ストリーム終端で保留中の文字を漏れなく吐き出す（短い `<` 単独応答などの欠落防止）。
    pub(super) fn flush(&mut self, on_text: &mut dyn FnMut(Received<'_>)) {
        let buf = std::mem::take(&mut self.buffer);
        if buf.is_empty() {
            return;
        }
        match self.state {
            ThinkState::Undecided => {
                self.state = ThinkState::Answer {
                    allow_orphan_close: false,
                };
                on_text(Received::Text(&buf));
            }
            ThinkState::Thinking { .. } => {
                on_text(Received::Thinking(&buf));
            }
            ThinkState::Answer { .. } => {
                on_text(Received::Text(&buf));
            }
        }
    }

    fn push_thinking(
        &mut self,
        delta: &str,
        close: &'static str,
        on_text: &mut dyn FnMut(Received<'_>),
    ) {
        self.buffer.push_str(delta);
        if let Some(pos) = self.buffer.find(close) {
            let end = pos + close.len();
            let thought = self.buffer.get(..end).unwrap_or_default().to_owned();
            let after = self
                .buffer
                .get(end..)
                .unwrap_or_default()
                .trim_start()
                .to_owned();
            self.buffer.clear();
            self.state = ThinkState::Answer {
                allow_orphan_close: false,
            };
            if !thought.is_empty() {
                on_text(Received::Thinking(&thought));
            }
            if !after.is_empty() {
                on_text(Received::Text(&after));
            }
            return;
        }
        // 閉じタグ（最大 `close.len() - 1` バイト）がチャンク境界を跨いでも検出できる末尾だけを残して出力する。
        let keep = close.len().saturating_sub(1);
        let target = self.buffer.len().saturating_sub(keep);
        let split = self
            .buffer
            .char_indices()
            .map(|(i, _)| i)
            .take_while(|&i| i <= target)
            .last()
            .unwrap_or(0);
        if split > 0 {
            let emit: String = self.buffer.drain(..split).collect();
            on_text(Received::Thinking(&emit));
        }
    }

    fn push_answer(&mut self, delta: &str, on_text: &mut dyn FnMut(Received<'_>)) {
        let ThinkState::Answer { allow_orphan_close } = self.state else {
            on_text(Received::Text(delta));
            return;
        };
        if !allow_orphan_close {
            on_text(Received::Text(delta));
            return;
        }
        if self.answer_buf.len().saturating_add(delta.len()) > Self::MAX_ORPHAN_SCAN_BYTES {
            self.state = ThinkState::Answer {
                allow_orphan_close: false,
            };
            self.answer_buf.clear();
            on_text(Received::Text(delta));
            return;
        }
        self.answer_buf.push_str(delta);
        let trimmed = self.answer_buf.trim_start();
        let looks_like_json = (self.structured
            && (trimmed.starts_with('{')
                || trimmed.starts_with('[')
                || trimmed.starts_with("```")))
            || trimmed.starts_with('{')
            || trimmed.starts_with('[')
            || trimmed.starts_with("```json");
        if !looks_like_json && !is_valid_json_or_fenced_json(&self.answer_buf) {
            for (open, close) in THINK_TAGS {
                if let Some((thought, after)) = self.answer_buf.split_once(close)
                    && !thought.contains(open)
                {
                    let clean = after.trim_start().to_owned();
                    self.state = ThinkState::Answer {
                        allow_orphan_close: false,
                    };
                    self.answer_buf.clear();
                    on_text(Received::Replace(&clean));
                    return;
                }
            }
        }
        on_text(Received::Text(delta));
    }
}

/// URL にパス（`/v1` など）が無いときの通知（T3-1）。LM Studio の「Reachable at」のようなサーバーの根を貼ると、
/// 依頼する先が `/chat/completions` になり、「その場所は無い」と返される。環境設定の画面と、そう返されたときの誤りの
/// 文に添える。
pub fn missing_path_hint(conn: &Connection) -> Option<&'static str> {
    if conn.via.is_cli() {
        return None;
    }
    let url = reqwest::Url::parse(&conn.base_url).ok()?;
    (url.path().is_empty() || url.path() == "/").then_some(
        "URL にパスがありません。多くの接続先は /v1 まで書きます（例：http://127.0.0.1:1234/v1）",
    )
}

/// 依頼する先の URL。
pub fn request_url(conn: &Connection) -> String {
    match conn.provider {
        Provider::OpenaiCompatible => format!("{}/chat/completions", conn.base_url),
        Provider::Anthropic => format!("{}/messages", conn.base_url),
    }
}

/// `prompt_cache_key` を既定送信してよい HTTPS の OpenAI 公式ホストか（T6-01、D102）。
/// ローカル／LAN（`!conn.cloud`）・非 HTTPS・userInfo 付き・非標準ポート・不正ドメイン・非 OpenAI 互換クラウドには送らない。
pub fn supports_openai_prompt_cache_key(conn: &Connection) -> bool {
    if conn.via != Via::Api || conn.provider != Provider::OpenaiCompatible || !conn.cloud {
        return false;
    }
    let Ok(url) = reqwest::Url::parse(&conn.base_url) else {
        return false;
    };
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
    {
        return false;
    }
    let Some(url::Host::Domain(domain)) = url.host() else {
        return false;
    };
    let lower = domain.to_ascii_lowercase();
    let host = lower.strip_suffix('.').unwrap_or(&lower);
    if host.is_empty() || host.starts_with('.') || host.contains("..") {
        return false;
    }
    host == "openai.com" || host.ends_with(".openai.com") || host.ends_with(".openai.azure.com")
}

/// HTTP 400/422 降格状態（単調増加で機能を無効化。T6-01・T6-03、D102）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct DowngradeFlags {
    disable_prompt_cache_key: bool,
    disable_cache_control: bool,
    disable_strict_schema: bool,
}

impl DowngradeFlags {
    fn any(self) -> bool {
        self.disable_prompt_cache_key || self.disable_cache_control || self.disable_strict_schema
    }

    fn merge(&mut self, other: Self) {
        self.disable_prompt_cache_key |= other.disable_prompt_cache_key;
        self.disable_cache_control |= other.disable_cache_control;
        self.disable_strict_schema |= other.disable_strict_schema;
    }
}

/// 同一プロセス内で `(endpoint, model)` ごとに降格結果を記憶し、バッチ実行での毎件 400 往復を防ぐ。
fn compat_cache() -> &'static Mutex<HashMap<(String, String), DowngradeFlags>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String), DowngradeFlags>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// テスト用：プロセス内の互換降格キャッシュを消去する。
pub fn clear_compat_cache() {
    if let Ok(mut guard) = compat_cache().lock() {
        guard.clear();
    }
}

fn load_compat_flags(conn: &Connection) -> DowngradeFlags {
    compat_cache()
        .lock()
        .ok()
        .and_then(|map| {
            map.get(&(conn.endpoint.clone(), conn.model.clone()))
                .copied()
        })
        .unwrap_or_default()
}

fn save_compat_flags(conn: &Connection, flags: DowngradeFlags) {
    if !flags.any() {
        return;
    }
    if let Ok(mut map) = compat_cache().lock() {
        map.entry((conn.endpoint.clone(), conn.model.clone()))
            .or_default()
            .merge(flags);
    }
}

/// リクエスト構築時に実際に有効化した任意機能（400/422 降格判定に使う）。
#[derive(Debug, Clone, Copy, Default)]
struct SentFeatures {
    prompt_cache_key: bool,
    cache_control: bool,
    strict_schema: bool,
    schema: bool,
}

fn build_request_body(
    conn: &Connection,
    request: &ChatRequest,
    flags: DowngradeFlags,
    allow_prompt_cache_key: bool,
) -> (Value, SentFeatures) {
    let mut sent = SentFeatures::default();
    match conn.provider {
        Provider::OpenaiCompatible => {
            let mut messages = Vec::new();
            if let Some(system) = &request.system {
                messages.push(json!({"role": "system", "content": system}));
            }
            for m in &request.messages {
                messages.push(json!({"role": m.role, "content": m.content}));
            }
            let mut body = json!({
                "model": conn.model,
                "messages": messages,
                "stream": true,
                "stream_options": {"include_usage": true},
            });
            if let Some(object) = body.as_object_mut() {
                if let Some(max) = request.max_tokens {
                    object.insert("max_tokens".to_owned(), json!(max));
                }
                if let Some(t) = request.temperature {
                    object.insert("temperature".to_owned(), json!(t));
                }
                // 思考量（T4-28）。
                if let Some(effort) = conn.effort {
                    object.insert("reasoning_effort".to_owned(), json!(effort.name()));
                }
                if !flags.disable_prompt_cache_key
                    && allow_prompt_cache_key
                    && let Some(key) = request
                        .prompt_cache_key
                        .as_deref()
                        .map(str::trim)
                        .filter(|k| !k.is_empty())
                {
                    object.insert("prompt_cache_key".to_owned(), json!(key));
                    sent.prompt_cache_key = true;
                }
                if conn.structured_output
                    && let Some(schema) = &request.schema
                {
                    if !flags.disable_strict_schema
                        && let Some(strict) = strict_schema(&schema.schema)
                    {
                        object.insert(
                            "response_format".to_owned(),
                            json!({
                                "type": "json_schema",
                                "json_schema": {
                                    "name": schema.name,
                                    "strict": true,
                                    "schema": strict,
                                },
                            }),
                        );
                        sent.strict_schema = true;
                        sent.schema = true;
                    } else {
                        object.insert(
                            "response_format".to_owned(),
                            json!({
                                "type": "json_schema",
                                "json_schema": {"name": schema.name, "schema": schema.schema},
                            }),
                        );
                        sent.schema = true;
                    }
                }
            }
            (body, sent)
        }
        Provider::Anthropic => {
            let messages: Vec<Value> = request
                .messages
                .iter()
                .enumerate()
                .map(|(idx, m)| {
                    if idx == 0
                        && m.role == Role::User
                        && !flags.disable_cache_control
                        && let Some(bp) = request.cache_breakpoint
                        && bp > 0
                        && bp <= m.content.len()
                        && m.content.is_char_boundary(bp)
                    {
                        let (prefix, suffix) = m.content.split_at(bp);
                        if !prefix.trim().is_empty() {
                            sent.cache_control = true;
                            let mut blocks = vec![json!({
                                "type": "text",
                                "text": prefix,
                                "cache_control": {"type": "ephemeral"},
                            })];
                            if !suffix.is_empty() {
                                blocks.push(json!({"type": "text", "text": suffix}));
                            }
                            return json!({"role": m.role, "content": blocks});
                        }
                    }
                    json!({"role": m.role, "content": m.content})
                })
                .collect();
            let mut body = json!({
                "model": conn.model,
                "max_tokens": request.max_tokens.unwrap_or(ANTHROPIC_MAX_TOKENS),
                "messages": messages,
                "stream": true,
            });
            if let Some(object) = body.as_object_mut() {
                if let Some(system) = &request.system {
                    object.insert("system".to_owned(), json!(system));
                }
                if let Some(t) = request.temperature {
                    object.insert("temperature".to_owned(), json!(t));
                }
                // 思考量（T4-28）と構造化出力（T6-03）は同一の `output_config` へ統合する。
                let mut output_config = Map::new();
                if let Some(effort) = conn.effort {
                    output_config.insert("effort".to_owned(), json!(effort.name()));
                    object.insert("thinking".to_owned(), json!({"type": "adaptive"}));
                }
                if conn.structured_output
                    && let Some(schema) = &request.schema
                    && let Some(anth) = anthropic_schema(&schema.schema)
                {
                    output_config.insert(
                        "format".to_owned(),
                        json!({
                            "type": "json_schema",
                            "schema": anth,
                        }),
                    );
                    sent.schema = true;
                }
                if !output_config.is_empty() {
                    object.insert("output_config".to_owned(), Value::Object(output_config));
                }
            }
            (body, sent)
        }
    }
}

/// 送る本文（JSON）。送る前に画面で見せるのにも使う。構造化出力は OpenAI 互換 API・Anthropic API とも、
/// 接続先で有効にし、依頼に返す形があるときだけ付ける（T4-2・T6-01・T6-03）。
pub fn request_body(conn: &Connection, request: &ChatRequest) -> Value {
    build_request_body(
        conn,
        request,
        load_compat_flags(conn),
        supports_openai_prompt_cache_key(conn),
    )
    .0
}

/// 送信内容を人が読める形で（URL、キー以外のヘッダー、本文）。
pub fn request_preview(conn: &Connection, request: &ChatRequest) -> String {
    match conn.via {
        Via::Api => {}
        Via::ClaudeCode => return super::claude_code::preview(conn, request),
        Via::Codex => return super::codex::preview(conn, request),
        Via::Agy => return super::agy::preview(conn, request),
    }
    let body = serde_json::to_string_pretty(&request_body(conn, request)).unwrap_or_default();
    let auth = match conn.provider {
        Provider::OpenaiCompatible => "Authorization: Bearer （キー。保存してあれば）",
        Provider::Anthropic => "x-api-key: （キー）",
    };
    format!("POST {}\n{auth}\n\n{body}", request_url(conn))
}

/// 「接続を試す」の返す長さの上限（人の確認 H33 の報告で 32 から上げた。32 では推論モデルが回答の前に使い切った）。
pub const TEST_MAX_TOKENS: u32 = 1024;

/// 環境設定の「接続を試す」で送る内容（作品の内容は送らない）。
pub fn test_request() -> ChatRequest {
    ChatRequest {
        system: Some("接続の確認です。".to_owned()),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "「はい」とだけ答えてください。".to_owned(),
        }],
        // 推論モデルが思考を終えて回答まで届くだけの上限（答えは「はい」なので、費用はほとんど変わらない）。
        max_tokens: Some(TEST_MAX_TOKENS),
        temperature: None,
        schema: None,
        cache_breakpoint: None,
        prompt_cache_key: None,
    }
}

/// 文字数からトークン数を見積もる（英数字は4文字で1、それ以外は1文字で1。多めに見積もる）。
pub fn estimate_tokens(text: &str) -> u64 {
    let mut ascii = 0u64;
    let mut other = 0u64;
    for c in text.chars() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    other + ascii.div_ceil(4)
}

/// 思考量を送ったときに拒否されたら添える通知（T4-28）。送っていなければ空。
fn effort_hint(conn: &Connection) -> String {
    match (conn.effort, conn.provider) {
        (None, _) => String::new(),
        (Some(_), Provider::OpenaiCompatible) => "。接続先かモデルが思考量（reasoning_effort）に対応していないかもしれません。環境設定で、この接続先の「思考量」を既定にします".to_owned(),
        (Some(_), Provider::Anthropic) => "。モデルが思考量（effort）に対応していないかもしれません。環境設定で、この接続先の「思考量」を既定にします".to_owned(),
    }
}

/// 呼び出す。届いた文字は `on_text` に順に渡す。`cancel` が真になったら、次のデータの合間で止める。
pub fn complete(
    conn: &Connection,
    key: Option<&str>,
    request: &ChatRequest,
    options: &CallOptions,
    cancel: &AtomicBool,
    on_text: &mut dyn FnMut(Received<'_>),
) -> Result<Completion, AiError> {
    let mut ignored = None;
    complete_observing_usage(conn, key, request, options, cancel, on_text, &mut ignored)
}

/// [`complete`] と同じだが、ストリーム途中で失敗した場合でも既に受信済みの `Usage` を `observed_usage` へ返す（T6-02・T6-04）。
pub fn complete_observing_usage(
    conn: &Connection,
    key: Option<&str>,
    request: &ChatRequest,
    options: &CallOptions,
    cancel: &AtomicBool,
    on_text: &mut dyn FnMut(Received<'_>),
    observed_usage: &mut Option<Usage>,
) -> Result<Completion, AiError> {
    let key = key.map(str::trim).filter(|k| !k.is_empty());
    let redact = |text: String| match key {
        Some(key) => text.replace(key, "（キー）"),
        None => text,
    };
    let result = call(conn, key, request, options, cancel, on_text, observed_usage);
    let hint = |text: String| match missing_path_hint(conn) {
        Some(hint) => format!("{text}。{hint}"),
        None => text,
    };
    // 構造化出力を実際に付けて送り、拒否されたときだけヒントを添える（T4-2・T6-03）。
    let structured = conn.via == Via::Api
        && conn.structured_output
        && request
            .schema
            .as_ref()
            .is_some_and(|s| match conn.provider {
                Provider::OpenaiCompatible => true,
                Provider::Anthropic => anthropic_schema(&s.schema).is_some(),
            });
    let structured_field = match conn.provider {
        Provider::OpenaiCompatible => "response_format",
        Provider::Anthropic => "output_config.format",
    };
    result.map_err(|e| match e {
        AiError::Connect(m) => AiError::Connect(redact(m)),
        AiError::Auth { status, message } => AiError::Auth {
            status,
            message: redact(message),
        },
        AiError::Http { status, message } if status == 404 || status == 405 => AiError::Http {
            status,
            message: hint(redact(message)),
        },
        AiError::Http { status, message } if structured && (status == 400 || status == 422) => {
            AiError::Http {
                status,
                message: format!(
                    "{}。接続先が構造化出力（{structured_field}）に対応していないかもしれません。環境設定で、この接続先の「構造化出力」をオフにします{}",
                    redact(message),
                    effort_hint(conn)
                ),
            }
        }
        AiError::Http { status, message } if conn.effort.is_some() && (status == 400 || status == 422) => {
            AiError::Http {
                status,
                message: format!("{}{}", redact(message), effort_hint(conn)),
            }
        }
        AiError::Http { status, message } => AiError::Http {
            status,
            message: redact(message),
        },
        AiError::Server(m) => AiError::Server(hint(redact(m))),
        AiError::Protocol(m) => AiError::Protocol(redact(m)),
        other => other,
    })
}

/// 接続先に入っているモデルの一覧（`<base_url>/models`。OpenAI 互換（ローカル・クラウド）と Anthropic API。
/// T4-23、D093）。名前の順に、重ねずに返す。別の URL へ移るよう返されても、従わない。
pub fn list_models(
    conn: &Connection,
    key: Option<&str>,
    options: &CallOptions,
) -> Result<Vec<String>, AiError> {
    if conn.cloud && !conn.allowed {
        return Err(AiError::CloudNotAllowed(conn.name.clone()));
    }
    match conn.via {
        Via::Api => {}
        Via::ClaudeCode => {
            return Err(AiError::Protocol(
                "Claude Code（CLI）ではモデルの一覧を読めません。モデル名を直接入れるか、空のまま CLI の既定モデルを使います（例：sonnet・opus）"
                    .to_owned(),
            ));
        }
        Via::Codex => {
            return Err(AiError::Protocol(
                "Codex（CLI）ではモデルの一覧を読めません。モデル名を直接入れるか、空のまま CLI の既定モデルを使います"
                    .to_owned(),
            ));
        }
        Via::Agy => return super::agy::list_models(conn, options),
    }
    let key = key.map(str::trim).filter(|k| !k.is_empty());
    if conn.provider == Provider::Anthropic && key.is_none() {
        return Err(AiError::NoKey(conn.name.clone()));
    }
    let redact = |text: String| match key {
        Some(key) => text.replace(key, "（キー）"),
        None => text,
    };
    fetch_models(conn, key, options).map_err(|e| match e {
        AiError::Connect(m) => AiError::Connect(redact(m)),
        AiError::Auth { status, message } => AiError::Auth {
            status,
            message: redact(message),
        },
        AiError::Http { status, message } if status == 404 || status == 405 => {
            let message = redact(message);
            AiError::Http {
                status,
                message: match missing_path_hint(conn) {
                    Some(hint) => format!("{message}。{hint}"),
                    None => message,
                },
            }
        }
        AiError::Http { status, message } => AiError::Http {
            status,
            message: redact(message),
        },
        AiError::Protocol(m) => AiError::Protocol(redact(m)),
        other => other,
    })
}

/// Anthropic のモデル一覧ページングの上限（無限ループを防ぐ）。
const MAX_MODEL_PAGES: usize = 10;

/// OS のプロキシ設定を飛ばすか。ローカルの接続（`!conn.cloud`）と、クラウド扱いでもループバック宛て
/// （この端末上の模擬サーバーやローカル中継）だけは OS のプロキシを通さない。
/// LAN 内や `*.local` の企業ゲートウェイ（`conn.cloud == true`）は OS のプロキシを尊重する。
fn bypasses_os_proxy(conn: &Connection, url: &reqwest::Url) -> bool {
    !conn.cloud || url.host().is_some_and(|h| super::is_loopback_host(&h))
}

fn fetch_models(
    conn: &Connection,
    key: Option<&str>,
    options: &CallOptions,
) -> Result<Vec<String>, AiError> {
    let base_url = reqwest::Url::parse(&format!("{}/models", conn.base_url))
        .map_err(|e| AiError::Connect(format!("URL を読めません：{e}")))?;
    if key.is_some() && conn.cloud && base_url.scheme() != "https" {
        return Err(AiError::Insecure);
    }
    let mut builder = reqwest::blocking::Client::builder()
        .connect_timeout(options.connect_timeout)
        .timeout(options.idle_timeout)
        .redirect(reqwest::redirect::Policy::none());
    if bypasses_os_proxy(conn, &base_url) {
        builder = builder.no_proxy();
    }
    let client = builder
        .build()
        .map_err(|e| AiError::Connect(error_text(&e)))?;
    let mut names: Vec<String> = Vec::new();
    let mut after_id: Option<String> = None;
    for _ in 0..MAX_MODEL_PAGES {
        let mut url = base_url.clone();
        if conn.provider == Provider::Anthropic {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("limit", "100");
            if let Some(after) = after_id.as_deref() {
                pairs.append_pair("after_id", after);
            }
        }
        let mut http = client.get(url).header("accept", "application/json");
        match conn.provider {
            Provider::OpenaiCompatible => {
                if let Some(key) = key {
                    http = http.bearer_auth(key);
                }
            }
            Provider::Anthropic => {
                http = http
                    .header("x-api-key", key.unwrap_or_default())
                    .header("anthropic-version", ANTHROPIC_VERSION);
            }
        }
        let response = http.send().map_err(|e| {
            if e.is_timeout() {
                AiError::Timeout
            } else {
                AiError::Connect(error_text(&e))
            }
        })?;
        let status = response.status();
        if status.is_redirection() {
            return Err(AiError::Http {
                status: status.as_u16(),
                message:
                    "別の URL へ移るよう返されました。移り先へは依頼しません。base_url を確認します"
                        .to_owned(),
            });
        }
        if !status.is_success() {
            let mut text = String::new();
            let _ = response.take(MAX_ERROR_BYTES).read_to_string(&mut text);
            let message = error_message(&text);
            let code = status.as_u16();
            return Err(if code == 401 || code == 403 {
                AiError::Auth {
                    status: code,
                    message,
                }
            } else {
                AiError::Http {
                    status: code,
                    message,
                }
            });
        }
        let mut text = String::new();
        response
            .take(MAX_LIST_BYTES)
            .read_to_string(&mut text)
            .map_err(|e| io_error(&e))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| AiError::Protocol(format!("JSON ではありません（{e}）")))?;
        let data = value
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| AiError::Protocol("モデルの一覧（data）がありません".to_owned()))?;
        names.extend(
            data.iter()
                .filter_map(|m| m.get("id").and_then(Value::as_str))
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned),
        );
        if conn.provider != Provider::Anthropic {
            break;
        }
        let has_more = value
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let next = value
            .get("last_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        if !has_more || next.is_none() || next == after_id {
            break;
        }
        after_id = next;
    }
    names.sort();
    names.dedup();
    Ok(names)
}

/// 400/422 応答から構造化エラー詳細（param・code・message）を読む。
#[derive(Debug)]
struct HttpErrorDetail {
    param: Option<String>,
    code: Option<String>,
    message: String,
}

fn parse_http_error_detail(body: &str) -> HttpErrorDetail {
    let mut param = None;
    let mut code = None;
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        let error = value.get("error");
        param = error
            .and_then(|e| e.get("param"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        code = error
            .and_then(|e| e.get("code").or_else(|| e.get("type")))
            .and_then(Value::as_str)
            .map(str::to_owned);
    }
    HttpErrorDetail {
        param,
        code,
        message: error_message(body),
    }
}

/// ASCII 単語境界でキーワード `word` が含まれるか（`"restricted"` に `"strict"` が誤一致しないようにする）。
fn has_ascii_word(haystack: &str, word: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack.get(start..).and_then(|s| s.find(word)) {
        let abs = start + pos;
        let end = abs + word.len();
        let before_ok = abs == 0
            || bytes
                .get(abs - 1)
                .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_');
        let after_ok = bytes
            .get(end)
            .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_');
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// 400/422 がキャッシュ／strict 降格で直らない無関係なエラーか判定する（T6-01・T6-03、D102）。
fn is_unrelated_4xx(detail: &HttpErrorDetail) -> bool {
    let param = detail.param.as_deref().unwrap_or("").to_ascii_lowercase();
    let param_tail = param.rsplit('.').next().unwrap_or("");
    let code = detail.code.as_deref().unwrap_or("").to_ascii_lowercase();
    let msg = detail.message.to_ascii_lowercase();
    if matches!(
        param_tail,
        "max_tokens"
            | "max_completion_tokens"
            | "model"
            | "reasoning_effort"
            | "effort"
            | "thinking"
            | "temperature"
    ) || param.contains("thinking")
        || param.contains("effort")
    {
        return true;
    }
    if code.contains("context_length")
        || code.contains("model_not_found")
        || code.contains("invalid_model")
        || code.contains("invalid_prompt")
        || code.contains("content_filter")
        || code.contains("rate_limit")
        || code.contains("insufficient_quota")
        || code.contains("billing")
        || code.contains("credit")
        || code.contains("authentication")
    {
        return true;
    }
    msg.contains("context length")
        || msg.contains("context_length")
        || msg.contains("context window")
        || msg.contains("context size")
        || msg.contains("maximum context")
        || msg.contains("too many tokens")
        || msg.contains("token limit")
        || msg.contains("prompt is too long")
        || msg.contains("max_tokens")
        || msg.contains("max_completion_tokens")
        || msg.contains("reasoning_effort")
        || msg.contains("output_config.effort")
        || has_ascii_word(&msg, "effort")
        || has_ascii_word(&msg, "thinking")
        || has_ascii_word(&msg, "adaptive")
        || msg.contains("model_not_found")
        || msg.contains("invalid_model")
        || msg.contains("invalid model")
        || msg.contains("content_filter")
        || msg.contains("content policy")
        || msg.contains("credit balance")
        || msg.contains("insufficient_quota")
        || (msg.contains("model") && (msg.contains("does not exist") || msg.contains("not found")))
}

fn blames_schema_format(param: &str, msg: &str) -> bool {
    param.contains("response_format")
        || param.contains("output_config.format")
        || (param == "output_config" && !has_ascii_word(msg, "effort"))
        || param.contains("json_schema")
        || msg.contains("response_format")
        || msg.contains("output_config.format")
        || msg.contains("json_schema")
        || msg.contains("additionalproperties")
        || msg.contains("anyof")
        || has_ascii_word(msg, "schema")
}

fn looks_like_param_or_format_rejection(detail: &HttpErrorDetail) -> bool {
    if detail.param.is_some() {
        return true;
    }
    let msg = detail.message.to_ascii_lowercase();
    msg.is_empty()
        || msg.contains("unsupported")
        || msg.contains("not supported")
        || msg.contains("unknown")
        || msg.contains("unrecognized")
        || msg.contains("unexpected")
        || msg.contains("extra_forbidden")
        || msg.contains("extra inputs")
        || msg.contains("additional")
        || msg.contains("not allowed")
        || msg.contains("must be")
        || msg.contains("should be")
        || msg.contains("invalid")
        || msg.contains("parameter")
        || msg.contains("field")
}

/// 400/422 に対して単調に次の降格フラグを選ぶ（該当しなければ `None`）。
fn next_downgrade(
    flags: DowngradeFlags,
    sent: SentFeatures,
    detail: &HttpErrorDetail,
) -> Option<DowngradeFlags> {
    let param = detail.param.as_deref().unwrap_or("").to_ascii_lowercase();
    let msg = detail.message.to_ascii_lowercase();

    // 1. エラーに降格対象パラメータが明示されているときは最優先でその機能だけを外す。
    if sent.prompt_cache_key
        && !flags.disable_prompt_cache_key
        && (param == "prompt_cache_key" || msg.contains("prompt_cache_key"))
    {
        return Some(DowngradeFlags {
            disable_prompt_cache_key: true,
            ..flags
        });
    }
    if sent.cache_control
        && !flags.disable_cache_control
        && (param.contains("cache_control")
            || msg.contains("cache_control")
            || (param.contains("messages") && param.contains("content"))
            || msg.contains("messages.0.content"))
    {
        return Some(DowngradeFlags {
            disable_cache_control: true,
            ..flags
        });
    }
    if sent.strict_schema
        && !flags.disable_strict_schema
        && (param.contains("strict")
            || has_ascii_word(&msg, "strict")
            || blames_schema_format(&param, &msg))
    {
        return Some(DowngradeFlags {
            disable_strict_schema: true,
            ..flags
        });
    }

    // 2. 無関係な 400/422（モデル不正・文脈超過・effort・課金・安全フィルタ等）は絶対に再送しない。
    if is_unrelated_4xx(detail) || !looks_like_param_or_format_rejection(detail) {
        return None;
    }

    // 3. 原因が曖昧なパラメータ／形式拒否のときは、キャッシュ補助 → strict の順で単調降格する。
    //    ただし明示的に schema/response_format/output_config.format を指している場合はキャッシュ補助を外さない。
    let schema_blamed = blames_schema_format(&param, &msg);
    if !schema_blamed && sent.prompt_cache_key && !flags.disable_prompt_cache_key {
        return Some(DowngradeFlags {
            disable_prompt_cache_key: true,
            ..flags
        });
    }
    if !schema_blamed && sent.cache_control && !flags.disable_cache_control {
        return Some(DowngradeFlags {
            disable_cache_control: true,
            ..flags
        });
    }
    if sent.strict_schema && !flags.disable_strict_schema {
        return Some(DowngradeFlags {
            disable_strict_schema: true,
            ..flags
        });
    }
    None
}

fn call(
    conn: &Connection,
    key: Option<&str>,
    request: &ChatRequest,
    options: &CallOptions,
    cancel: &AtomicBool,
    on_text: &mut dyn FnMut(Received<'_>),
    observed_usage: &mut Option<Usage>,
) -> Result<Completion, AiError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    if conn.cloud && !conn.allowed {
        return Err(AiError::CloudNotAllowed(conn.name.clone()));
    }
    // この端末では外部 CLI で呼ぶ（キーは使わない。T4-26、D094）。
    match conn.via {
        Via::Api => {}
        Via::ClaudeCode => {
            return super::claude_code::complete(conn, request, options, cancel, on_text);
        }
        Via::Codex => {
            return super::codex::complete(conn, request, options, cancel, on_text);
        }
        Via::Agy => {
            return super::agy::complete(conn, request, options, cancel, on_text);
        }
    }
    if conn.provider == Provider::Anthropic && key.is_none() {
        return Err(AiError::NoKey(conn.name.clone()));
    }
    let url = reqwest::Url::parse(&request_url(conn))
        .map_err(|e| AiError::Connect(format!("URL を読めません：{e}")))?;
    if key.is_some() && conn.cloud && url.scheme() != "https" {
        return Err(AiError::Insecure);
    }
    // 別の URL へ移るよう返されても、従わない（許可していないエンドポイントや http へ、キーと本文を送らないため）。
    let mut builder = reqwest::blocking::Client::builder()
        .connect_timeout(options.connect_timeout)
        .timeout(options.idle_timeout)
        .redirect(reqwest::redirect::Policy::none());
    if bypasses_os_proxy(conn, &url) {
        builder = builder.no_proxy();
    }
    let client = builder
        .build()
        .map_err(|e| AiError::Connect(error_text(&e)))?;

    let allow_cache_key = supports_openai_prompt_cache_key(conn);
    let mut flags = load_compat_flags(conn);
    let mut first_http_error: Option<AiError> = None;
    let mut downgraded = false;

    // 統一された有限 400/422 降格ループ（初回＋最大 2 回。T6-01・T6-03、D102）。
    let (response, sent) = 'attempt: {
        for attempt in 0..3u8 {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            let (body_val, sent) = build_request_body(conn, request, flags, allow_cache_key);
            let body =
                serde_json::to_vec(&body_val).map_err(|e| AiError::Protocol(e.to_string()))?;
            let mut http = client
                .post(url.clone())
                .header("content-type", "application/json")
                .header("accept", "text/event-stream, application/json")
                .body(body);
            match conn.provider {
                Provider::OpenaiCompatible => {
                    if let Some(key) = key {
                        http = http.bearer_auth(key);
                    }
                }
                Provider::Anthropic => {
                    http = http
                        .header("x-api-key", key.unwrap_or_default())
                        .header("anthropic-version", ANTHROPIC_VERSION);
                }
            }
            let response = match http.send() {
                Ok(r) => r,
                Err(e) => {
                    if let Some(orig) = first_http_error {
                        return Err(orig);
                    }
                    return Err(if e.is_timeout() {
                        AiError::Timeout
                    } else {
                        AiError::Connect(error_text(&e))
                    });
                }
            };
            let status = response.status();
            if status.is_redirection() {
                let to = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("（なし）")
                    .to_owned();
                return Err(AiError::Http {
                    status: status.as_u16(),
                    message: format!(
                        "別の URL（{to}）へ移るよう返されました。移り先へは送りません。base_url を確認します"
                    ),
                });
            }
            if status.is_success() {
                break 'attempt (response, sent);
            }
            let mut text = String::new();
            let _ = response.take(MAX_ERROR_BYTES).read_to_string(&mut text);
            let detail = parse_http_error_detail(&text);
            let code = status.as_u16();
            if code == 401 || code == 403 {
                return Err(AiError::Auth {
                    status: code,
                    message: detail.message,
                });
            }
            let err = AiError::Http {
                status: code,
                message: detail.message.clone(),
            };
            if attempt < 2
                && (code == 400 || code == 422)
                && let Some(next) = next_downgrade(flags, sent, &detail)
            {
                first_http_error.get_or_insert(err);
                flags = next;
                downgraded = true;
                continue;
            }
            return Err(err);
        }
        return Err(first_http_error
            .unwrap_or_else(|| AiError::Protocol("降格リトライが上限に達しました".to_owned())));
    };

    let streaming = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().starts_with("text/event-stream"));
    let decoded = if streaming {
        let mut reader = SseReader::new(BufReader::new(response));
        match conn.provider {
            Provider::OpenaiCompatible => {
                openai_stream(&mut reader, sent.schema, cancel, on_text, observed_usage)
            }
            Provider::Anthropic => {
                anthropic_stream(&mut reader, sent.schema, cancel, on_text, observed_usage)
            }
        }
    } else {
        let mut text = String::new();
        match response
            .take(MAX_RESPONSE_BYTES as u64)
            .read_to_string(&mut text)
        {
            Ok(_) => match serde_json::from_str::<Value>(&text) {
                Ok(value) => match conn.provider {
                    Provider::OpenaiCompatible => openai_whole(&value),
                    Provider::Anthropic => anthropic_whole(&value),
                },
                Err(e) => Err(AiError::Protocol(format!("JSON ではありません（{e}）"))),
            },
            Err(e) => Err(io_error(&e)),
        }
    };
    let (mut completion, has_usage) = match decoded {
        Ok(pair) => pair,
        Err(AiError::Cancelled) => return Err(AiError::Cancelled),
        Err(err @ (AiError::Connect(_) | AiError::Timeout)) => {
            if let Some(orig) = first_http_error {
                return Err(orig);
            }
            return Err(err);
        }
        Err(err) => return Err(err),
    };
    // 応答のデコードまで正常完了した後にのみ降格結果をプロセス内記憶する（HTTP 200 内エラーでのキャッシュ汚染を防ぐ）。
    if downgraded {
        save_compat_flags(conn, flags);
    }
    if !has_usage {
        let mut sent_text = request.system.clone().unwrap_or_default();
        for m in &request.messages {
            sent_text.push_str(&m.content);
        }
        completion.usage = Usage {
            input_tokens: estimate_tokens(&sent_text),
            output_tokens: estimate_tokens(&completion.text),
            cached_input_tokens: 0,
            cache_creation_input_tokens: 0,
            estimated: true,
        };
    }
    *observed_usage = Some(completion.usage);
    // 構造化出力で妥当な JSON（コードフェンス付き含む）が返っている場合は自由文用の `<think>` 除去を掛けない（T6-03）。
    let skip_strip = sent.schema && is_valid_json_or_fenced_json(&completion.text);
    if !skip_strip {
        let (text, thought) = strip_thinking(&completion.text);
        completion.text = text;
        completion.thinking_chars = completion.thinking_chars.saturating_add(thought);
    }
    if !streaming && !completion.text.is_empty() {
        on_text(Received::Text(&completion.text));
    }
    Ok(completion)
}

/// reqwest の誤りの文（原因をたどって、いちばん詳しいものを添える）。
fn error_text(e: &reqwest::Error) -> String {
    let mut text = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(inner) = source {
        text = format!("{text}（{inner}）");
        source = inner.source();
    }
    text
}

fn io_error(e: &std::io::Error) -> AiError {
    let timed_out = e.kind() == std::io::ErrorKind::TimedOut
        || e.get_ref()
            .and_then(|inner| inner.downcast_ref::<reqwest::Error>())
            .is_some_and(reqwest::Error::is_timeout);
    if timed_out {
        AiError::Timeout
    } else {
        AiError::Protocol(e.to_string())
    }
}

/// 誤りの応答の本文から、通知する文を取る（`error.message`、`error` の文字列、`message`、なければ本文の先頭）。
fn error_message(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        let error = value.get("error");
        let found = error
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .or_else(|| error.and_then(Value::as_str))
            .or_else(|| value.get("message").and_then(Value::as_str));
        if let Some(message) = found {
            return message.to_owned();
        }
    }
    let body = body.trim();
    if body.is_empty() {
        return "（本文なし）".to_owned();
    }
    body.chars().take(300).collect()
}

/// SSE の1つの出来事。
#[derive(Debug, Default)]
struct SseEvent {
    event: Option<String>,
    data: String,
}

/// SSE を行ごとに読む。
struct SseReader<R> {
    reader: R,
    read: usize,
}

impl<R: BufRead> SseReader<R> {
    fn new(reader: R) -> Self {
        Self { reader, read: 0 }
    }

    /// 次の出来事。終わりなら `None`。
    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<SseEvent>, AiError> {
        let mut event = SseEvent::default();
        let mut has_data = false;
        let mut line = Vec::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            line.clear();
            let n = self
                .reader
                .read_until(b'\n', &mut line)
                .map_err(|e| io_error(&e))?;
            self.read = self.read.saturating_add(n);
            if self.read > MAX_RESPONSE_BYTES {
                return Err(AiError::Protocol("応答が大きすぎます".to_owned()));
            }
            if n == 0 {
                return Ok((has_data || event.event.is_some()).then_some(event));
            }
            let text = std::str::from_utf8(&line)
                .map_err(|_| AiError::Protocol("UTF-8 ではありません".to_owned()))?;
            let text = text.trim_end_matches(['\n', '\r']);
            if text.is_empty() {
                if has_data || event.event.is_some() {
                    return Ok(Some(event));
                }
                continue;
            }
            if text.starts_with(':') {
                continue;
            }
            let (field, value) = text.split_once(':').unwrap_or((text, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => event.event = Some(value.to_owned()),
                "data" => {
                    if has_data {
                        event.data.push('\n');
                    }
                    event.data.push_str(value);
                    has_data = true;
                }
                _ => {}
            }
        }
    }
}

/// OpenAI 互換の思考内容（`reasoning_content`、無ければ `reasoning`）。
fn reasoning_of(value: Option<&Value>) -> Option<&str> {
    ["reasoning_content", "reasoning"]
        .iter()
        .find_map(|key| value.and_then(|v| v.get(*key)).and_then(Value::as_str))
}

fn chars_of(text: &str) -> u64 {
    u64::try_from(text.chars().count()).unwrap_or(u64::MAX)
}

fn json_data(data: &str) -> Result<Value, AiError> {
    serde_json::from_str(data).map_err(|e| AiError::Protocol(format!("JSON ではありません（{e}）")))
}

fn u64_at(value: &Value, path: &[&str]) -> Option<u64> {
    let mut v = value;
    for key in path {
        v = v.get(key)?;
    }
    v.as_u64()
}

/// OpenAI 互換 API の生トークンカウンタをチャンク単位で個別保持し、完了時に 1 回だけ正規化する（T6-02、D102）。
/// 分割チャンクや末尾の空／0 チャンクで直前の有効な `prompt_tokens` や `cached_tokens` が消えないようにする。
#[derive(Default)]
struct OpenaiUsageAcc {
    prompt: Option<u64>,
    completion: Option<u64>,
    cached: Option<u64>,
    cache_creation: Option<u64>,
}

impl OpenaiUsageAcc {
    fn merge(&mut self, value: &Value) -> bool {
        let Some(usage) = value.get("usage").filter(|u| u.is_object()) else {
            return false;
        };
        let prompt = u64_at(usage, &["prompt_tokens"]);
        let completion = u64_at(usage, &["completion_tokens"]);
        let cached = u64_at(usage, &["prompt_tokens_details", "cached_tokens"])
            .or_else(|| u64_at(usage, &["prompt_cache_hit_tokens"]))
            .or_else(|| u64_at(usage, &["cached_tokens"]));
        let cache_creation = u64_at(usage, &["prompt_tokens_details", "cache_write_tokens"]);
        if prompt.is_none() && completion.is_none() && cached.is_none() && cache_creation.is_none()
        {
            return false;
        }
        // すでに正のカウンタを受信済みの場合は、末尾の全 0 プレースホルダチャンクで上書きしない。
        let incoming_all_zero = prompt.unwrap_or(0) == 0
            && completion.unwrap_or(0) == 0
            && cached.unwrap_or(0) == 0
            && cache_creation.unwrap_or(0) == 0;
        let has_nonzero = self.prompt.unwrap_or(0) > 0
            || self.completion.unwrap_or(0) > 0
            || self.cached.unwrap_or(0) > 0
            || self.cache_creation.unwrap_or(0) > 0;
        if incoming_all_zero && has_nonzero {
            return false;
        }
        if let Some(v) = prompt {
            self.prompt = Some(v);
        }
        if let Some(v) = completion {
            self.completion = Some(v);
        }
        if let Some(v) = cached {
            self.cached = Some(v);
        }
        if let Some(v) = cache_creation {
            self.cache_creation = Some(v);
        }
        true
    }

    fn has_any(&self) -> bool {
        self.prompt.is_some() || self.completion.is_some()
    }

    fn finish(&self) -> Usage {
        if !self.has_any() {
            return Usage::default();
        }
        let input_tokens = self.prompt.unwrap_or(0);
        let output_tokens = self.completion.unwrap_or(0);
        let cached = self.cached.unwrap_or(0).min(input_tokens);
        let cache_creation = self
            .cache_creation
            .unwrap_or(0)
            .min(input_tokens.saturating_sub(cached));
        Usage {
            input_tokens,
            output_tokens,
            cached_input_tokens: cached,
            cache_creation_input_tokens: cache_creation,
            estimated: false,
        }
    }
}

fn openai_error(value: &Value) -> Option<String> {
    let error = value.get("error")?;
    Some(
        error
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| error.as_str())
            .unwrap_or("（内容なし）")
            .to_owned(),
    )
}

fn openai_stream<R: BufRead>(
    reader: &mut SseReader<R>,
    structured: bool,
    cancel: &AtomicBool,
    on_text: &mut dyn FnMut(Received<'_>),
    observed_usage: &mut Option<Usage>,
) -> Result<(Completion, bool), AiError> {
    let mut out = Completion::default();
    let mut usage_acc = OpenaiUsageAcc::default();
    let mut done = false;
    let mut tracker = ThinkTracker::new(structured);
    while let Some(event) = reader.next(cancel)? {
        let data = event.data.trim();
        if data == "[DONE]" {
            done = true;
            break;
        }
        if data.is_empty() {
            continue;
        }
        let value = json_data(data)?;
        if usage_acc.merge(&value) && usage_acc.has_any() {
            *observed_usage = Some(usage_acc.finish());
        }
        if let Some(message) = openai_error(&value) {
            return Err(AiError::Server(message));
        }
        if let Some(choice) = value
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
        {
            let delta = choice.get("delta");
            // 思考内容（`reasoning_content`、無ければ `reasoning`）は本文に入れない（T4-2。両方に同じ内容を
            // 入れるサーバーで二重に数えない）。
            if let Some(thought) = reasoning_of(delta)
                && !thought.is_empty()
            {
                out.thinking_chars = out.thinking_chars.saturating_add(chars_of(thought));
                on_text(Received::Thinking(thought));
            }
            if let Some(text) = delta.and_then(|d| d.get("content")).and_then(Value::as_str)
                && !text.is_empty()
            {
                out.text.push_str(text);
                tracker.push(text, on_text);
            }
            if let Some(refusal) = delta.and_then(|d| d.get("refusal")).and_then(Value::as_str)
                && !refusal.is_empty()
            {
                out.refusal
                    .get_or_insert_with(String::new)
                    .push_str(refusal);
            }
            if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
                out.stop_reason = Some(reason.to_owned());
            }
        }
    }
    if !done && out.stop_reason.is_none() {
        return Err(AiError::Protocol("応答が途中で切れました".to_owned()));
    }
    tracker.flush(on_text);
    let has_usage = usage_acc.has_any();
    out.usage = usage_acc.finish();
    Ok((out, has_usage))
}

fn openai_whole(value: &Value) -> Result<(Completion, bool), AiError> {
    if let Some(message) = openai_error(value) {
        return Err(AiError::Server(message));
    }
    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .ok_or_else(|| AiError::Protocol("choices がありません".to_owned()))?;
    let message = choice.get("message");
    let thinking_chars = reasoning_of(message).map_or(0, chars_of);
    let refusal = message
        .and_then(|m| m.get("refusal"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut usage_acc = OpenaiUsageAcc::default();
    usage_acc.merge(value);
    let has_usage = usage_acc.has_any();
    Ok((
        Completion {
            text: message
                .and_then(|m| m.get("content"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            usage: usage_acc.finish(),
            stop_reason: choice
                .get("finish_reason")
                .and_then(Value::as_str)
                .map(str::to_owned),
            thinking_chars,
            refusal,
        },
        has_usage,
    ))
}

fn anthropic_error(value: &Value) -> Option<String> {
    if value.get("type").and_then(Value::as_str) != Some("error") {
        return None;
    }
    Some(
        value
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("（内容なし）")
            .to_owned(),
    )
}

/// Anthropic Messages API の生トークンカウンタを個別に保持し、完了時に 1 回だけ正規化する（T6-02、D102）。
#[derive(Default)]
struct AnthropicUsageAcc {
    input: Option<u64>,
    cache_creation: Option<u64>,
    cache_read: Option<u64>,
    output: Option<u64>,
}

impl AnthropicUsageAcc {
    fn merge(&mut self, usage: &Value) {
        if let Some(v) = u64_at(usage, &["input_tokens"]) {
            self.input = Some(v);
        }
        if let Some(v) = u64_at(usage, &["cache_creation_input_tokens"]) {
            self.cache_creation = Some(v);
        }
        if let Some(v) = u64_at(usage, &["cache_read_input_tokens"]) {
            self.cache_read = Some(v);
        }
        if let Some(v) = u64_at(usage, &["output_tokens"]) {
            self.output = Some(v);
        }
    }

    fn has_any(&self) -> bool {
        self.input.is_some()
            || self.cache_creation.is_some()
            || self.cache_read.is_some()
            || self.output.is_some()
    }

    fn finish(&self) -> Usage {
        if !self.has_any() {
            return Usage::default();
        }
        let raw_input = self.input.unwrap_or(0);
        let cache_creation = self.cache_creation.unwrap_or(0);
        let cache_read = self.cache_read.unwrap_or(0);
        Usage {
            input_tokens: raw_input
                .saturating_add(cache_creation)
                .saturating_add(cache_read),
            output_tokens: self.output.unwrap_or(0),
            cached_input_tokens: cache_read,
            cache_creation_input_tokens: cache_creation,
            estimated: false,
        }
    }
}

fn anthropic_stream<R: BufRead>(
    reader: &mut SseReader<R>,
    structured: bool,
    cancel: &AtomicBool,
    on_text: &mut dyn FnMut(Received<'_>),
    observed_usage: &mut Option<Usage>,
) -> Result<(Completion, bool), AiError> {
    let mut out = Completion::default();
    let mut usage_acc = AnthropicUsageAcc::default();
    let mut tracker = ThinkTracker::new(structured);
    let mut done = false;
    while let Some(event) = reader.next(cancel)? {
        let data = event.data.trim();
        if data.is_empty() {
            continue;
        }
        let value = json_data(data)?;
        if let Some(message) = anthropic_error(&value) {
            return Err(AiError::Server(message));
        }
        match value.get("type").and_then(Value::as_str) {
            Some("message_start") => {
                if let Some(usage) = value.get("message").and_then(|m| m.get("usage")) {
                    usage_acc.merge(usage);
                    if usage_acc.has_any() {
                        *observed_usage = Some(usage_acc.finish());
                    }
                }
            }
            Some("content_block_delta") => {
                let delta = value.get("delta");
                match delta.and_then(|d| d.get("type")).and_then(Value::as_str) {
                    Some("text_delta") => {
                        if let Some(text) =
                            delta.and_then(|d| d.get("text")).and_then(Value::as_str)
                            && !text.is_empty()
                        {
                            out.text.push_str(text);
                            tracker.push(text, on_text);
                        }
                    }
                    // 思考内容は本文に入れない（T4-2）。
                    Some("thinking_delta") => {
                        if let Some(thought) = delta
                            .and_then(|d| d.get("thinking"))
                            .and_then(Value::as_str)
                            && !thought.is_empty()
                        {
                            out.thinking_chars =
                                out.thinking_chars.saturating_add(chars_of(thought));
                            on_text(Received::Thinking(thought));
                        }
                    }
                    _ => {}
                }
            }
            Some("message_delta") => {
                if let Some(reason) = value
                    .get("delta")
                    .and_then(|d| d.get("stop_reason"))
                    .and_then(Value::as_str)
                {
                    out.stop_reason = Some(reason.to_owned());
                }
                if let Some(usage) = value.get("usage") {
                    usage_acc.merge(usage);
                    if usage_acc.has_any() {
                        *observed_usage = Some(usage_acc.finish());
                    }
                }
            }
            Some("message_stop") => {
                done = true;
                break;
            }
            _ => {}
        }
    }
    if !done && out.stop_reason.is_none() {
        return Err(AiError::Protocol("応答が途中で切れました".to_owned()));
    }
    tracker.flush(on_text);
    let has_usage = usage_acc.has_any();
    out.usage = usage_acc.finish();
    Ok((out, has_usage))
}

fn anthropic_whole(value: &Value) -> Result<(Completion, bool), AiError> {
    if let Some(message) = anthropic_error(value) {
        return Err(AiError::Server(message));
    }
    let content = value
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::Protocol("content がありません".to_owned()))?;
    let text: String = content
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect();
    let mut usage_acc = AnthropicUsageAcc::default();
    if let Some(usage) = value.get("usage") {
        usage_acc.merge(usage);
    }
    let has_usage = usage_acc.has_any();
    Ok((
        Completion {
            text,
            usage: usage_acc.finish(),
            stop_reason: value
                .get("stop_reason")
                .and_then(Value::as_str)
                .map(str::to_owned),
            thinking_chars: 0,
            refusal: None,
        },
        has_usage,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(text: &str) -> Vec<(Option<String>, String)> {
        let cancel = AtomicBool::new(false);
        let mut reader = SseReader::new(BufReader::new(text.as_bytes()));
        let mut out = Vec::new();
        while let Some(e) = reader.next(&cancel).unwrap() {
            out.push((e.event, e.data));
        }
        out
    }

    #[test]
    fn sse_lines() {
        let got = events(
            ": ping\r\nevent: a\r\ndata: {\"x\":1}\r\n\r\ndata: 1\ndata: 2\n\n\n\ndata: last",
        );
        assert_eq!(
            got,
            vec![
                (Some("a".to_owned()), "{\"x\":1}".to_owned()),
                (None, "1\n2".to_owned()),
                (None, "last".to_owned()),
            ]
        );
    }

    #[test]
    fn estimates() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert_eq!(estimate_tokens("灯「やあ」"), 5);
    }

    #[test]
    fn error_messages() {
        assert_eq!(
            error_message(r#"{"error":{"message":"bad key","type":"x"}}"#),
            "bad key"
        );
        assert_eq!(
            error_message(r#"{"error":"model not found"}"#),
            "model not found"
        );
        assert_eq!(error_message("  "), "（本文なし）");
        assert_eq!(error_message("plain"), "plain");
    }

    #[test]
    fn os_proxy_bypass_only_applies_to_local_connections_and_loopback() {
        let make = |cloud: bool, base_url: &str| {
            let conn = Connection {
                name: "test".to_owned(),
                provider: if cloud {
                    Provider::Anthropic
                } else {
                    Provider::OpenaiCompatible
                },
                base_url: base_url.to_owned(),
                model: "m".to_owned(),
                cloud,
                endpoint: format!("e {base_url}"),
                allowed: true,
                confirm_before_send: false,
                context_tokens: 8192,
                output_tokens: None,
                structured_output: false,
                effort: None,
                via: Via::Api,
                cli: None,
            };
            let url = reqwest::Url::parse(base_url).unwrap();
            bypasses_os_proxy(&conn, &url)
        };

        // ローカル扱いの接続（!conn.cloud）はループバックも LAN も OS プロキシを通さない。
        assert!(make(false, "http://127.0.0.1:11434/v1"));
        assert!(make(false, "http://192.168.1.5:11434/v1"));
        assert!(make(false, "http://lmstudio.local:1234/v1"));

        // クラウド扱いの接続でもループバック宛てだけは OS プロキシを飛ばす（模擬サーバー・ローカル中継）。
        assert!(make(true, "https://127.0.0.1:8443/v1"));
        assert!(make(true, "https://localhost:8443/v1"));
        assert!(make(true, "https://localhost.:8443/v1"));
        assert!(make(true, "https://api.localhost:8443/v1"));
        assert!(make(true, "https://[::1]:8443/v1"));
        assert!(make(true, "https://[::ffff:127.0.0.1]:8443/v1"));

        // クラウド扱いで非ループバック（LAN 内企業ゲートウェイ・*.local・リンクローカル・公開ホスト）は OS プロキシを尊重する。
        assert!(!make(true, "https://10.0.0.5/v1"));
        assert!(!make(true, "https://192.168.0.2/v1"));
        assert!(!make(true, "https://172.16.0.1/v1"));
        assert!(!make(true, "https://gateway.local/v1"));
        assert!(!make(true, "https://169.254.1.1/v1"));
        assert!(!make(true, "https://[fe80::1]/v1"));
        assert!(!make(true, "https://[fd00::1]/v1"));
        assert!(!make(true, "https://0.0.0.0/v1"));
        assert!(!make(true, "https://[::]/v1"));
        assert!(!make(true, "https://[::ffff:8.8.8.8]/v1"));
        assert!(!make(true, "https://api.anthropic.com/v1"));
    }

    #[test]
    fn downgrade_state_machine_handles_combined_cache_key_strict_and_unrelated_errors() {
        let both = SentFeatures {
            prompt_cache_key: true,
            cache_control: false,
            strict_schema: true,
            schema: true,
        };
        // 1. 原因が曖昧なパラメータ拒否で prompt_cache_key + strict が同時有効なときは
        //    prompt_cache_key -> strict の順に 2 段階で単調降格する。
        let ambig = HttpErrorDetail {
            param: None,
            code: None,
            message: "Unsupported parameter in request".to_owned(),
        };
        let step1 = next_downgrade(DowngradeFlags::default(), both, &ambig).unwrap();
        assert!(step1.disable_prompt_cache_key && !step1.disable_strict_schema);
        let sent_after_1 = SentFeatures {
            prompt_cache_key: false,
            ..both
        };
        let step2 = next_downgrade(step1, sent_after_1, &ambig).unwrap();
        assert!(step2.disable_prompt_cache_key && step2.disable_strict_schema);
        let sent_after_2 = SentFeatures {
            strict_schema: false,
            ..sent_after_1
        };
        assert!(next_downgrade(step2, sent_after_2, &ambig).is_none());

        // 2. "does not exist" が明示的に prompt_cache_key を指すときは降格できる（モデル不在と混同しない）。
        let cache_key_dne = HttpErrorDetail {
            param: None,
            code: None,
            message: "Field 'prompt_cache_key' does not exist".to_owned(),
        };
        let d_ck = next_downgrade(DowngradeFlags::default(), both, &cache_key_dne).unwrap();
        assert!(d_ck.disable_prompt_cache_key && !d_ck.disable_strict_schema);

        // 3. Anthropic で schema=true かつ cache_control=true のとき messages.0.content 形式拒否は
        //    cache_control を外して降格できる。
        let anth_both = SentFeatures {
            prompt_cache_key: false,
            cache_control: true,
            strict_schema: false,
            schema: true,
        };
        let msg_content_err = HttpErrorDetail {
            param: None,
            code: None,
            message: "messages.0.content: Input should be a valid string".to_owned(),
        };
        let d_cc = next_downgrade(DowngradeFlags::default(), anth_both, &msg_content_err).unwrap();
        assert!(d_cc.disable_cache_control);

        // 4. 明示的に response_format を責める 400 で strict が既にオフなら prompt_cache_key を無駄に外さない。
        let rf_only = SentFeatures {
            prompt_cache_key: true,
            cache_control: false,
            strict_schema: false,
            schema: true,
        };
        let rf_err = HttpErrorDetail {
            param: Some("response_format".to_owned()),
            code: None,
            message: "response_format is not supported".to_owned(),
        };
        assert!(next_downgrade(DowngradeFlags::default(), rf_only, &rf_err).is_none());

        // 5. 無関係な 400（invalid_model / effort / thinking / content_filter / billing / "restricted"）は
        //    一切降格・再送しない。
        for detail in [
            HttpErrorDetail {
                param: None,
                code: Some("invalid_model".to_owned()),
                message: "Invalid model".to_owned(),
            },
            HttpErrorDetail {
                param: Some("output_config.effort".to_owned()),
                code: None,
                message: "effort is not supported".to_owned(),
            },
            HttpErrorDetail {
                param: None,
                code: None,
                message: "This model does not support the effort parameter".to_owned(),
            },
            HttpErrorDetail {
                param: None,
                code: None,
                message: "thinking.type: adaptive is not supported".to_owned(),
            },
            HttpErrorDetail {
                param: None,
                code: Some("content_filter".to_owned()),
                message: "The prompt was restricted by policy".to_owned(),
            },
            HttpErrorDetail {
                param: None,
                code: None,
                message: "Your credit balance is too low".to_owned(),
            },
            HttpErrorDetail {
                param: None,
                code: None,
                message: "model 'foo' not found".to_owned(),
            },
        ] {
            assert!(
                next_downgrade(DowngradeFlags::default(), both, &detail).is_none(),
                "must not downgrade for {detail:?}"
            );
            assert!(
                next_downgrade(DowngradeFlags::default(), anth_both, &detail).is_none(),
                "must not downgrade anthropic for {detail:?}"
            );
        }
    }

    #[test]
    fn think_tracker_splits_chunks_handles_fake_tags_orphan_close_and_structured_json() {
        #[derive(Debug, PartialEq, Eq)]
        enum Ev {
            Think(String),
            Text(String),
            Replace(String),
        }
        let feed_chunks = |structured: bool, chunks: &[&str]| -> Vec<Ev> {
            let mut tracker = ThinkTracker::new(structured);
            let mut out = Vec::new();
            let mut cb = |r: Received<'_>| match r {
                Received::Thinking(s) => out.push(Ev::Think(s.to_owned())),
                Received::Text(s) => out.push(Ev::Text(s.to_owned())),
                Received::Replace(s) => out.push(Ev::Replace(s.to_owned())),
            };
            for chunk in chunks {
                tracker.push(chunk, &mut cb);
            }
            tracker.flush(&mut cb);
            out
        };

        // 1. 分割チャンク `</think>answer` で冒頭が欠落せず、思考と本文が正確に分離される。
        let evs = feed_chunks(false, &["<thi", "nk>思考", "中</thi", "nk>本文です"]);
        let think_text: String = evs
            .iter()
            .filter_map(|e| match e {
                Ev::Think(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        let body_text: String = evs
            .iter()
            .filter_map(|e| match e {
                Ev::Text(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert!(think_text.contains("思考中"), "{think_text}");
        assert_eq!(body_text, "本文です");
        assert!(!evs.iter().any(|e| matches!(e, Ev::Replace(_))));

        // 2. 偽タグ（`<tag>` や `<thinkfoo>`）は思考に誤認せず本文としてそのまま流れる。
        let fake = feed_chunks(false, &["前<tag>中</tag><th", "inkfoo>後"]);
        let fake_body: String = fake
            .iter()
            .filter_map(|e| match e {
                Ev::Text(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(fake_body, "前<tag>中</tag><thinkfoo>後");
        assert!(!fake.iter().any(|e| matches!(e, Ev::Think(_))));

        // 3. 開きタグ無しの単独 `</think>` は直前の出力を Replace で清浄化する。
        let orphan = feed_chunks(false, &["先に漏れた思考", "</think>本物の回答"]);
        assert!(
            orphan
                .iter()
                .any(|e| matches!(e, Ev::Replace(s) if s == "本物の回答")),
            "{orphan:?}"
        );

        // 4. 構造化 JSON 出力中のリテラル `</think>` はそのまま本文として保持する。
        let json_evs = feed_chunks(true, &[r#"{"text":"説明</think>続き"}"#]);
        let json_body: String = json_evs
            .iter()
            .filter_map(|e| match e {
                Ev::Text(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(json_body, r#"{"text":"説明</think>続き"}"#);
        assert!(
            !json_evs
                .iter()
                .any(|e| matches!(e, Ev::Replace(_) | Ev::Think(_)))
        );

        // 5. 非構造化モードでも JSON 本体（`{` や ```` ```json ```` で開始）中のリテラル `</think>` で出力を消さない。
        let unstructured_json =
            feed_chunks(false, &[r#"{"proposals":[{"after":"記号</think>あり"}]}"#]);
        let uj_body: String = unstructured_json
            .iter()
            .filter_map(|e| match e {
                Ev::Text(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(uj_body, r#"{"proposals":[{"after":"記号</think>あり"}]}"#);
        assert!(
            !unstructured_json
                .iter()
                .any(|e| matches!(e, Ev::Replace(_) | Ev::Think(_))),
            "{unstructured_json:?}"
        );

        // 6. ストリーム末尾に部分タグ `<thi` が残っても `flush()` で取りこぼさない。
        let tail = feed_chunks(false, &["末尾<thi"]);
        let tail_body: String = tail
            .iter()
            .filter_map(|e| match e {
                Ev::Text(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(tail_body, "末尾<thi");
    }
}
