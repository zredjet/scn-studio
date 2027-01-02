//! Codex（CLI）で呼ぶ（D094）：この端末では `codex exec --json`（ログイン済みの CLI）で呼ぶ。
//! API キーはこのアプリに置かない。
//!
//! - 隔離（実バイナリ `codex-cli 0.180.0` で検証済み）：
//!   - 作品フォルダ外の、呼び出しごとに新規作成する空の非公開フォルダ（`-C` とカレントディレクトリ）で実行し、
//!     作品の `AGENTS.md` 等を読ませず、実行間でファイルも残さない。
//!   - `--ephemeral`（会話履歴を残さない）・`--ignore-user-config`（`~/.codex/config.toml` を無視、認証は維持）・
//!     `--ignore-rules`・`--no-read-memories`・`--no-subagents`・`--web-search disabled`・`--sandbox read-only`・
//!     `--disable shell_tool --disable apps --disable browser_use --disable computer_use`・`-c mcp_servers={}`。
//! - 指示（system prompt）専用の引数がないため、指示と依頼を標準入力（`-`）へまとめて渡す。
//! - 構造化出力：有効時は OpenAI strict JSON Schema（全 object に `additionalProperties: false`、全プロパティを
//!   `required` 化し任意項目を nullable 化）へ変換し、`--output-schema <ファイル>` で渡す。`entries` のような
//!   open object（`properties` の無い `object` や `additionalProperties: true`）を含むスキーマでは省略する。
//! - 出力トークンの上限（`max_tokens`）と温度は CLI に渡せないため渡さない。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use super::cli_common::{
    LineAction, MAX_STDERR_BYTES, TempDir, WorkDir, combined_prompt, find_cli_named, preview_arg,
    run_output, run_version, stream_lines, validate_cli_model,
};
use super::client::{
    AiError, CallOptions, ChatRequest, Completion, Received, ThinkTracker, Usage, estimate_tokens,
    strip_thinking,
};
use super::connection::{Connection, Effort, Via};
pub use super::schema::strict_schema;

/// CLI の名前。
pub const CLI_NAME: &str = "codex";
const LABEL: &str = "Codex";

/// CLI の場所：書いた場所があればそこ（無ければ見つからない）、無ければ PATH とよく入る場所を探す。
pub fn find_cli(written: Option<&str>) -> Option<PathBuf> {
    find_cli_named(written, CLI_NAME, &["codex.exe", "codex.cmd"])
}

fn cli_of(conn: &Connection) -> Result<PathBuf, AiError> {
    find_cli(conn.cli.as_deref()).ok_or_else(|| {
        AiError::Connect(
            match conn.cli.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                Some(path) => format!(
                    "Codex の CLI（{path}）が見つかりません。環境設定で CLI の場所を確認します"
                ),
                None => "Codex の CLI（codex）が見つかりません。インストールするか、環境設定で CLI の場所を書きます"
                    .to_owned(),
            },
        )
    })
}

/// CLI のバージョン（`codex --version`）。
pub fn cli_version(cli: &Path, timeout: Duration) -> Result<String, AiError> {
    run_version(cli, Via::Codex, LABEL, timeout)
}

/// ログインしているか（`codex login status`。LLM は呼ばない）。不明・未対応コマンドなら `None`。
pub fn cli_logged_in(cli: &Path, timeout: Duration) -> Option<bool> {
    let output = run_output(
        cli,
        Via::Codex,
        &["login", "status"],
        LABEL,
        timeout,
        MAX_STDERR_BYTES,
    )
    .ok()?;
    let combined = format!("{}\n{}", output.stdout, output.stderr).to_ascii_lowercase();
    if is_unknown_flag(&combined)
        || combined.contains("unrecognized subcommand")
        || combined.contains("unknown command")
    {
        return None;
    }
    if combined.contains("not logged in") {
        return Some(false);
    }
    if output.success && combined.contains("logged in") {
        return Some(true);
    }
    if !output.success
        && (combined.contains("not authenticated")
            || combined.contains("unauthenticated")
            || combined.contains("unauthorized"))
    {
        return Some(false);
    }
    None
}

/// CLI に渡す引数。`model` が空なら `--model` を省き CLI の既定モデルを使う。
pub fn cli_args(
    model: &str,
    effort: Option<Effort>,
    work_dir: &Path,
    schema_file: Option<&Path>,
) -> Vec<String> {
    let mut args: Vec<String> = [
        "exec",
        "--json",
        "--ephemeral",
        "--ignore-user-config",
        "--ignore-rules",
        "--skip-git-repo-check",
        "--no-read-memories",
        "--no-subagents",
        "--web-search",
        "disabled",
        "--disable",
        "shell_tool",
        "--disable",
        "apps",
        "--disable",
        "browser_use",
        "--disable",
        "computer_use",
        "--sandbox",
        "read-only",
        "--color",
        "never",
        "-c",
        "mcp_servers={}",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    args.push("-C".to_owned());
    args.push(work_dir.display().to_string());
    let model = model.trim();
    if !model.is_empty() {
        args.push("--model".to_owned());
        args.push(model.to_owned());
    }
    if let Some(effort) = effort {
        args.push("--effort".to_owned());
        args.push(effort.name().to_owned());
    }
    if let Some(schema) = schema_file {
        args.push("--output-schema".to_owned());
        args.push(schema.display().to_string());
    }
    args.push("-".to_owned());
    args
}

/// 送信内容の見せ方（クラウドへ送る前の確認）。
pub fn preview(conn: &Connection, request: &ChatRequest) -> String {
    let cli = conn.cli.as_deref().unwrap_or(CLI_NAME);
    let schema_placeholder = (conn.structured_output
        && request
            .schema
            .as_ref()
            .and_then(|s| strict_schema(&s.schema))
            .is_some())
    .then(|| Path::new("（返す形のファイル）"));
    let args: Vec<String> = cli_args(
        &conn.model,
        conn.effort,
        Path::new("（作業用の空のフォルダ）"),
        schema_placeholder,
    )
    .iter()
    .map(|a| preview_arg(a))
    .collect();
    format!(
        "{cli} {}\n（Codex の CLI のログインで、CLI に設定されたエンドポイントへ送ります。送ることの許可は {} のもの。指示は標準入力へまとめて渡します。max_tokens・温度は渡しません）\n\n【標準入力】\n{}",
        args.join(" "),
        conn.endpoint,
        combined_prompt(request)
    )
}

/// Codex で呼ぶ。届いた文字は `on_text` に順に渡す。`cancel` が真になったら CLI を止める。
pub fn complete(
    conn: &Connection,
    request: &ChatRequest,
    options: &CallOptions,
    cancel: &AtomicBool,
    on_text: &mut dyn FnMut(Received<'_>),
) -> Result<Completion, AiError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    if conn.cloud && !conn.allowed {
        return Err(AiError::CloudNotAllowed(conn.name.clone()));
    }
    validate_cli_model(&conn.model)?;
    let cli = cli_of(conn)?;
    let work = WorkDir::new("scn-studio-codex-work")?;
    let _temp_dir: Option<TempDir>;
    let schema_file: Option<PathBuf>;
    if conn.structured_output
        && let Some(schema) = request.schema.as_ref()
        && let Some(strict) = strict_schema(&schema.schema)
    {
        let dir = TempDir::new("scn-studio-codex")?;
        let file = dir.0.join("schema.json");
        let body = serde_json::to_vec(&strict)
            .map_err(|e| AiError::Protocol(format!("構造化出力のスキーマを作れません：{e}")))?;
        std::fs::write(&file, body)
            .map_err(|e| AiError::Connect(format!("スキーマのファイルを書けません：{e}")))?;
        schema_file = Some(file);
        _temp_dir = Some(dir);
    } else {
        schema_file = None;
        _temp_dir = None;
    }
    let args = cli_args(
        &conn.model,
        conn.effort,
        work.path(),
        schema_file.as_deref(),
    );
    let prompt = combined_prompt(request);
    let schema_sent = schema_file.is_some();
    let mut stream = Stream {
        schema_sent,
        tracker: ThinkTracker::new(schema_sent),
        ..Stream::default()
    };
    let done = stream_lines(
        &cli,
        Via::Codex,
        LABEL,
        &args,
        work.path(),
        prompt.as_bytes().to_vec(),
        options,
        cancel,
        &mut |line| stream.line(line, on_text),
    )?;
    stream.tracker.flush(on_text);
    stream.finish(
        conn,
        &prompt,
        schema_sent,
        done.success,
        &done.status,
        &done.stderr,
        done.stdin_error.as_deref(),
    )
}

#[derive(Default)]
struct Stream {
    out: Completion,
    /// 各 item ID について直前に見たスナップショット文字列（prefix 判定で重複・破壊を防ぐ）。
    prev_text: BTreeMap<String, String>,
    /// 非 commentary の `agent_message` 項目を出現順に保持（途中書き直し時の全文再構築用。T6-05）。
    answer_items: Vec<(String, String)>,
    /// `id` を持たない匿名項目の種別ごとの現在 ID（`item.completed` で切り替える）。
    anon_active: BTreeMap<String, String>,
    anon_seq: u64,
    /// 確定した `final_answer` 項目（ID ごとに最新の確定スナップショットを保持）。
    final_answers: Vec<(String, String)>,
    /// ストリーム中に送った本文の直前項目 ID。
    last_stream_answer_id: Option<String>,
    schema_sent: bool,
    tracker: ThinkTracker,
    has_usage: bool,
    completed: bool,
    failed: Option<String>,
    last_error: Option<String>,
}

impl Stream {
    fn line(&mut self, line: &str, on_text: &mut dyn FnMut(Received<'_>)) -> LineAction {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            return LineAction::Continue;
        };
        match value.get("type").and_then(Value::as_str) {
            Some(ev @ ("item.started" | "item.updated" | "item.completed")) => {
                if let Some(item) = value.get("item") {
                    self.handle_item(ev, item, on_text);
                }
            }
            Some("turn.completed") => {
                self.completed = true;
                if let Some(usage) = value.get("usage").filter(|u| u.is_object()) {
                    let input_opt = usage.get("input_tokens").and_then(Value::as_u64);
                    let output_opt = usage.get("output_tokens").and_then(Value::as_u64);
                    if input_opt.is_some() || output_opt.is_some() {
                        self.has_usage = true;
                        // Codex の input_tokens には cached_input_tokens がすでに含まれる（T6-02）。
                        let input_tokens = input_opt.unwrap_or(0);
                        let cached_input_tokens = usage
                            .get("cached_input_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                            .min(input_tokens);
                        self.out.usage = Usage {
                            input_tokens,
                            output_tokens: output_opt.unwrap_or(0),
                            cached_input_tokens,
                            cache_creation_input_tokens: 0,
                            estimated: false,
                        };
                    }
                }
                return LineAction::Terminal;
            }
            Some("turn.failed") => {
                let raw = value
                    .get("error")
                    .and_then(|e| {
                        e.get("message")
                            .and_then(Value::as_str)
                            .or_else(|| e.as_str())
                    })
                    .unwrap_or("不明なエラー");
                self.failed = Some(extract_error_message(raw));
                return LineAction::Terminal;
            }
            Some("error") => {
                if let Some(raw) = value.get("message").and_then(Value::as_str) {
                    self.last_error = Some(extract_error_message(raw));
                }
            }
            _ => {}
        }
        LineAction::Continue
    }

    fn resolve_item_id(&mut self, event: &str, kind: &str, item: &Value) -> String {
        if let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            return id.to_owned();
        }
        match event {
            "item.started" => {
                self.anon_seq += 1;
                let fresh = format!("__anon_{kind}_{}", self.anon_seq);
                self.anon_active.insert(kind.to_owned(), fresh.clone());
                fresh
            }
            "item.updated" => self
                .anon_active
                .entry(kind.to_owned())
                .or_insert_with(|| {
                    self.anon_seq += 1;
                    format!("__anon_{kind}_{}", self.anon_seq)
                })
                .clone(),
            _ => self.anon_active.remove(kind).unwrap_or_else(|| {
                self.anon_seq += 1;
                format!("__anon_{kind}_{}", self.anon_seq)
            }),
        }
    }

    fn handle_item(&mut self, event: &str, item: &Value, on_text: &mut dyn FnMut(Received<'_>)) {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
        let id = self.resolve_item_id(event, kind, item);
        let is_completed = event == "item.completed";
        match kind {
            "agent_message" => {
                let Some(text) = item.get("text").and_then(Value::as_str) else {
                    return;
                };
                let is_commentary = item.get("phase").and_then(Value::as_str) == Some("commentary");
                if is_commentary {
                    let (delta, _) = self.next_delta(&id, text);
                    if !delta.is_empty() {
                        self.out.thinking_chars = self
                            .out
                            .thinking_chars
                            .saturating_add(delta.chars().count() as u64);
                        on_text(Received::Thinking(&delta));
                    }
                } else {
                    let (delta, revised) = self.next_delta(&id, text);
                    self.record_stream_answer(&id, text);
                    let is_tail_item = self
                        .answer_items
                        .last()
                        .is_some_and(|(last_id, _)| last_id == &id);
                    if revised || (!delta.is_empty() && !is_tail_item) {
                        // prefix 連続性が切れた書き直し・短縮時、または末尾以外の項目への追記時は、
                        // 全項目の正本を再構成して ThinkTracker 状態ごと再構築し置換通知する（T6-05、D103）。
                        let combined = join_answer_items(&self.answer_items);
                        self.out.text = combined.clone();
                        self.last_stream_answer_id =
                            self.answer_items.last().map(|(item_id, _)| item_id.clone());
                        let preview = self.replay_preview(&combined);
                        on_text(Received::Replace(&preview));
                    } else if !delta.is_empty() {
                        if self.last_stream_answer_id.as_deref() != Some(id.as_str()) {
                            if !self.out.text.is_empty()
                                && !self.out.text.ends_with('\n')
                                && !delta.starts_with('\n')
                            {
                                self.out.text.push('\n');
                                self.tracker.push("\n", on_text);
                            }
                            self.last_stream_answer_id = Some(id.clone());
                        }
                        self.out.text.push_str(&delta);
                        self.tracker.push(&delta, on_text);
                    }
                    if is_completed {
                        self.record_final_answer(id, text);
                    }
                }
            }
            "reasoning" => {
                let text = reasoning_text(item);
                if text.is_empty() {
                    return;
                }
                let (delta, _) = self.next_delta(&id, &text);
                if !delta.is_empty() {
                    self.out.thinking_chars = self
                        .out
                        .thinking_chars
                        .saturating_add(delta.chars().count() as u64);
                    on_text(Received::Thinking(&delta));
                }
            }
            "error" => {
                if item.get("severity").and_then(Value::as_str) != Some("warning")
                    && let Some(raw) = item.get("message").and_then(Value::as_str)
                {
                    self.last_error = Some(extract_error_message(raw));
                }
            }
            _ => {}
        }
    }

    fn replay_preview(&mut self, combined: &str) -> String {
        let mut tracker = ThinkTracker::new(self.schema_sent);
        let mut preview = String::new();
        tracker.push(combined, &mut |r| match r {
            Received::Thinking(_) => {}
            Received::Text(t) => preview.push_str(t),
            Received::Replace(t) => {
                preview.clear();
                preview.push_str(t);
            }
        });
        self.tracker = tracker;
        preview
    }

    fn record_stream_answer(&mut self, id: &str, text: &str) {
        if let Some((_, existing)) = self.answer_items.iter_mut().find(|(k, _)| k == id) {
            *existing = text.to_owned();
        } else {
            self.answer_items.push((id.to_owned(), text.to_owned()));
        }
    }

    fn record_final_answer(&mut self, id: String, text: &str) {
        if let Some((_, existing)) = self.final_answers.iter_mut().find(|(k, _)| *k == id) {
            *existing = text.to_owned();
        } else {
            self.final_answers.push((id, text.to_owned()));
        }
    }

    /// 前回スナップショットとの prefix 連続性を確認したうえで `(増分, 書き直し有無)` を返す。
    /// 途中書き換え・短縮時は `revised == true` とし、呼び出し側で正本全文の `Received::Replace` を通知する。
    fn next_delta(&mut self, id: &str, full: &str) -> (String, bool) {
        let (delta, revised) = match self.prev_text.get(id) {
            None => (full.to_owned(), false),
            Some(prev) => match full.strip_prefix(prev.as_str()) {
                Some(suffix) => (suffix.to_owned(), false),
                None => (String::new(), true),
            },
        };
        self.prev_text.insert(id.to_owned(), full.to_owned());
        (delta, revised)
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        mut self,
        conn: &Connection,
        prompt: &str,
        schema_sent: bool,
        success: bool,
        status: &str,
        stderr: &str,
        stdin_error: Option<&str>,
    ) -> Result<Completion, AiError> {
        if let Some(msg) = self.failed.take() {
            return Err(format_codex_error(conn, schema_sent, msg));
        }
        if !self.completed {
            if let Some(msg) = self.last_error.take() {
                return Err(format_codex_error(conn, schema_sent, msg));
            }
            let detail = if stderr.is_empty() {
                "（標準エラーなし）"
            } else {
                stderr
            };
            return Err(if success {
                AiError::Protocol(format!(
                    "Codex の CLI が終わりの行（turn.completed）を返しませんでした：{detail}"
                ))
            } else if is_unknown_flag(detail) {
                AiError::Server(format!(
                    "Codex の CLI が知らない引数がありました。CLI を更新します：{detail}"
                ))
            } else {
                login_or_server(format!("Codex の CLI が止まりました（{status}）：{detail}"))
            });
        }
        if let Some(err) = stdin_error {
            return Err(AiError::Server(format!(
                "Codex の CLI へ依頼を送り切れませんでした：{err}"
            )));
        }
        // `item.completed` が 1 件以上届いていれば、確定スナップショットから本文を再構成する（途中書き換え・短縮に強い）。
        if !self.final_answers.is_empty() {
            let mut combined = String::new();
            for (_, part) in &self.final_answers {
                if !combined.is_empty() && !combined.ends_with('\n') && !part.starts_with('\n') {
                    combined.push('\n');
                }
                combined.push_str(part);
            }
            self.out.text = combined;
        }
        if !self.has_usage {
            self.out.usage = Usage {
                input_tokens: estimate_tokens(prompt),
                output_tokens: estimate_tokens(&self.out.text),
                cached_input_tokens: 0,
                cache_creation_input_tokens: 0,
                estimated: true,
            };
        }
        // 構造化出力で妥当な JSON（コードフェンス付き含む）が返っている場合は自由文用の `<think>` 除去を掛けない。
        let skip_strip = schema_sent && super::client::is_valid_json_or_fenced_json(&self.out.text);
        if !skip_strip {
            let (text, thought) = strip_thinking(&self.out.text);
            self.out.text = text;
            self.out.thinking_chars = self.out.thinking_chars.saturating_add(thought);
        }
        if self.out.text.trim().is_empty() && self.out.thinking_chars == 0 {
            return Err(AiError::Protocol(
                "Codex の CLI から空の応答が返りました".to_owned(),
            ));
        }
        Ok(self.out)
    }
}

fn join_answer_items(items: &[(String, String)]) -> String {
    let mut joined = String::new();
    for (_, text) in items {
        if text.is_empty() {
            continue;
        }
        if !joined.is_empty() && !joined.ends_with('\n') && !text.starts_with('\n') {
            joined.push('\n');
        }
        joined.push_str(text);
    }
    joined
}

fn reasoning_text(item: &Value) -> String {
    if let Some(text) = item.get("text").and_then(Value::as_str)
        && !text.is_empty()
    {
        return text.to_owned();
    }
    item.get("summary")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().or_else(|| v.get("text").and_then(Value::as_str)))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn extract_error_message(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed)
        && let Some(msg) = value
            .get("error")
            .and_then(|e| {
                e.get("message")
                    .and_then(Value::as_str)
                    .or_else(|| e.as_str())
            })
            .or_else(|| value.get("message").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return msg.to_owned();
    }
    trimmed.to_owned()
}

fn is_unknown_flag(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    lower.contains("unexpected argument")
        || lower.contains("unknown option")
        || lower.contains("unrecognized")
}

fn format_codex_error(conn: &Connection, schema_sent: bool, message: String) -> AiError {
    let mut text = format!("Codex が誤りを返しました：{message}");
    let lower = message.to_ascii_lowercase();
    if schema_sent && (lower.contains("schema") || lower.contains("response_format")) {
        text.push_str("。環境設定で、この接続先の「構造化出力」をオフにします");
    } else if conn.effort.is_some() && lower.contains("effort") {
        text.push_str("。環境設定で、この接続先の「思考量」を既定にします");
    }
    login_or_server(text)
}

fn login_or_server(message: String) -> AiError {
    let lower = message.to_ascii_lowercase();
    if lower.contains("not logged in")
        || lower.contains("codex login")
        || lower.contains("unauthorized")
        || lower.contains("unauthenticated")
        || lower.contains("invalid api key")
        || lower.contains("authentication")
    {
        AiError::Auth {
            status: 401,
            message: format!(
                "{message}。ターミナルで codex login を実行してログインしてから、もう一度試します"
            ),
        }
    } else {
        AiError::Server(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_stream_emits_replace_on_revision_or_shortening() {
        let mut state = Stream {
            tracker: ThinkTracker::new(false),
            ..Stream::default()
        };
        let feed = |state: &mut Stream, line: &str| -> Vec<(u8, String)> {
            let mut out = Vec::new();
            state.line(line, &mut |r| match r {
                Received::Thinking(s) => out.push((0, s.to_owned())),
                Received::Text(s) => out.push((1, s.to_owned())),
                Received::Replace(s) => out.push((2, s.to_owned())),
            });
            out
        };

        // 1. 通常の前方一致追記は増分 Text。
        assert_eq!(
            feed(
                &mut state,
                r#"{"type":"item.updated","item":{"id":"m1","type":"agent_message","text":"灯「おはよ"}}"#
            ),
            vec![(1, "灯「おはよ".to_owned())]
        );
        assert_eq!(
            feed(
                &mut state,
                r#"{"type":"item.updated","item":{"id":"m1","type":"agent_message","text":"灯「おはよ、湊」"}}"#
            ),
            vec![(1, "、湊」".to_owned())]
        );

        // 2. 途中書き換え・短縮（prefix 不一致）は正本全文で Replace を通知する。
        assert_eq!(
            feed(
                &mut state,
                r#"{"type":"item.updated","item":{"id":"m1","type":"agent_message","text":"灯「遅いよ」"}}"#
            ),
            vec![(2, "灯「遅いよ」".to_owned())]
        );

        // 3. item.completed で確定した別文面も Replace として整合する。
        assert_eq!(
            feed(
                &mut state,
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"灯「やっと来た」"}}"#
            ),
            vec![(2, "灯「やっと来た」".to_owned())]
        );
    }

    #[test]
    fn codex_stream_preserves_unclosed_think_on_revision_and_replaces_on_non_tail_update() {
        let mut state = Stream {
            tracker: ThinkTracker::new(false),
            ..Stream::default()
        };
        let feed = |state: &mut Stream, line: &str| -> Vec<(u8, String)> {
            let mut out = Vec::new();
            state.line(line, &mut |r| match r {
                Received::Thinking(s) => out.push((0, s.to_owned())),
                Received::Text(s) => out.push((1, s.to_owned())),
                Received::Replace(s) => out.push((2, s.to_owned())),
            });
            out
        };

        // 1. 途中修正で未閉鎖の `<think>` を含む文面に書き換わっても思考本文を回答へ漏らさない。
        let _ = feed(
            &mut state,
            r#"{"type":"item.updated","item":{"id":"m1","type":"agent_message","text":"下書き"}}"#,
        );
        let rev = feed(
            &mut state,
            r#"{"type":"item.updated","item":{"id":"m1","type":"agent_message","text":"<think>内心の推論"}}"#,
        );
        assert!(
            !rev.iter()
                .any(|(kind, s)| *kind != 0 && s.contains("内心の推論")),
            "unclosed think must not leak into answer preview: {rev:?}"
        );
        let done = feed(
            &mut state,
            r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"<think>内心の推論</think>最終回答"}}"#,
        );
        assert!(
            done.iter()
                .any(|(kind, s)| (*kind == 1 || *kind == 2) && s == "最終回答"),
            "expected final answer after </think>: {done:?}"
        );

        // 2. 複数 agent_message のうち末尾以外（m1）が後から更新された場合も Replace で整合する。
        let _ = feed(
            &mut state,
            r#"{"type":"item.updated","item":{"id":"m2","type":"agent_message","text":"二段落目"}}"#,
        );
        let non_tail = feed(
            &mut state,
            r#"{"type":"item.updated","item":{"id":"m1","type":"agent_message","text":"一段落目（追記）"}}"#,
        );
        assert!(
            non_tail.iter().any(|(kind, s)| *kind == 2
                && s.contains("一段落目（追記）")
                && s.contains("二段落目")),
            "expected Replace with combined items on non-tail update: {non_tail:?}"
        );
    }
}
