//! Antigravity（AGY CLI）で呼ぶ（D094）：この端末では `agy --input-format stream-json --output-format stream-json`
//! （ログイン済みの CLI）で呼ぶ。API キーはこのアプリに置かない。
//!
//! - 隔離（実バイナリ `agy 1.6.5` で検証済み）：
//!   - 作品フォルダ外の、呼び出しごとに新規作成する空の非公開フォルダで実行し、作品の `GEMINI.md` 等を読ませず、
//!     実行間でファイルも残さない。
//!   - `--disable-slash-commands`（print モードでのスラッシュコマンド／スキル展開を無効化）・`--sandbox`（端末制限を有効化）。
//!   - `--dangerously-skip-permissions` や `--mode auto` は付けず、`init.permission_mode` が `"request-review"` である
//!     ことを実行時に検証し、それ以外（個人設定で自動承認になっている等）なら即時停止する。
//!   - 注意：`agy` には組み込みツール・MCP・個人設定・会話履歴を完全に遮断する専用フラグ（`--tools ""` や
//!     `--ephemeral` 相当）がない。実行履歴が `agy conversations` に残る場合がある点を含め、UI とドキュメントに明記する。
//! - 入力は `--input-format stream-json` で標準入力へ 1 行の NDJSON（`{"event":"user","message":{"content":...}}`）
//!   を送る（コマンドライン長の上限を避け、指示と依頼をまとめて渡す）。
//! - 構造化出力：有効時は `--json-schema <ファイル>` を渡し、最終結果の `result.structured_output` を優先して採る。
//! - モデル一覧：`agy models` の標準出力（`<model-id>\t<display-name>`）から取得できる。
//! - 出力トークンの上限（`max_tokens`）と温度は CLI に渡せないため渡さない。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::cli_common::{
    LineAction, MAX_STDERR_BYTES, TempDir, WorkDir, combined_prompt, find_cli_named, preview_arg,
    run_output, run_version, stream_lines, validate_cli_model,
};
use super::client::{
    AiError, CallOptions, ChatRequest, Completion, Received, ThinkTracker, Usage, estimate_tokens,
    strip_thinking,
};
use super::connection::{Connection, Effort, Via};

/// CLI の名前。
pub const CLI_NAME: &str = "agy";
const LABEL: &str = "AGY";
/// モデル一覧の出力の上限。
const MAX_MODELS_BYTES: usize = 4 * 1024 * 1024;

/// CLI の場所：書いた場所があればそこ（無ければ見つからない）、無ければ PATH とよく入る場所を探す。
pub fn find_cli(written: Option<&str>) -> Option<PathBuf> {
    find_cli_named(written, CLI_NAME, &["agy.exe", "agy.cmd"])
}

fn cli_of(conn: &Connection) -> Result<PathBuf, AiError> {
    find_cli(conn.cli.as_deref()).ok_or_else(|| {
        AiError::Connect(
            match conn.cli.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                Some(path) => format!(
                    "AGY の CLI（{path}）が見つかりません。環境設定で CLI の場所を確認します"
                ),
                None => "AGY の CLI（agy）が見つかりません。インストールするか、環境設定で CLI の場所を書きます"
                    .to_owned(),
            },
        )
    })
}

/// CLI のバージョン（`agy --version`）。
pub fn cli_version(cli: &Path, timeout: Duration) -> Result<String, AiError> {
    run_version(cli, Via::Agy, LABEL, timeout)
}

/// ログインしているか（`agy login --status`。LLM は呼ばない）。不明・未対応コマンドや通信エラーなら `None`。
pub fn cli_logged_in(cli: &Path, timeout: Duration) -> Option<bool> {
    let output = run_output(
        cli,
        Via::Agy,
        &["login", "--status"],
        LABEL,
        timeout,
        MAX_STDERR_BYTES,
    )
    .ok()?;
    let combined = format!("{}\n{}", output.stdout, output.stderr).to_ascii_lowercase();
    if is_unknown_flag(&combined)
        || combined.contains("unknown command")
        || combined.contains("unrecognized")
    {
        return None;
    }
    if combined.contains("not signed in")
        || combined.contains("not logged in")
        || combined.contains("unauthenticated")
    {
        return Some(false);
    }
    if output.success {
        return Some(true);
    }
    None
}

/// ANSI CSI エスケープシーケンス（色付け等）を取り除く。
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// `agy models` の標準出力（`<id>\t<display name>`）からモデル ID の一覧を読む。
/// ANSI カラー制御文字を除き、タブ区切り＋モデル ID 形式（ハイフン始まりや空白を含まない）だけを採り、
/// 名前の順に重ねずに返す。
pub fn parse_models_output(stdout: &str) -> Vec<String> {
    let mut names: Vec<String> = stdout
        .lines()
        .filter_map(|line| {
            let clean = strip_ansi(line);
            let trimmed = clean.trim();
            let (left, right) = trimmed.split_once('\t')?;
            let id = left.trim();
            if id.is_empty()
                || right.trim().is_empty()
                || id.starts_with('-')
                || !id.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/')
                })
            {
                return None;
            }
            Some(id.to_owned())
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// `agy models` で利用できるモデルの一覧を取得する（API キー不要）。
pub fn list_models(conn: &Connection, options: &CallOptions) -> Result<Vec<String>, AiError> {
    if conn.cloud && !conn.allowed {
        return Err(AiError::CloudNotAllowed(conn.name.clone()));
    }
    let cli = cli_of(conn)?;
    let output = run_output(
        &cli,
        Via::Agy,
        &["models"],
        LABEL,
        options.idle_timeout,
        MAX_MODELS_BYTES,
    )?;
    if !output.success {
        let detail = output.stderr.trim();
        let detail = if detail.is_empty() {
            output.stdout.trim()
        } else {
            detail
        };
        let detail = if detail.is_empty() {
            "（標準エラーなし）"
        } else {
            detail
        };
        return Err(login_or_server(format!(
            "AGY のモデル一覧を読めませんでした（{}）：{detail}",
            output.status
        )));
    }
    Ok(parse_models_output(&output.stdout))
}

/// CLI に渡す引数。`model` が空なら `--model` を省き CLI の既定モデルを使う。
pub fn cli_args(model: &str, effort: Option<Effort>, schema_file: Option<&Path>) -> Vec<String> {
    let mut args: Vec<String> = [
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--disable-slash-commands",
        "--sandbox",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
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
        args.push("--json-schema".to_owned());
        args.push(schema.display().to_string());
    }
    args
}

/// `--input-format stream-json` へ送る NDJSON 1 行。
pub fn stdin_payload(request: &ChatRequest) -> String {
    let mut line = serde_json::to_string(&json!({
        "event": "user",
        "message": {"content": combined_prompt(request)},
    }))
    .unwrap_or_default();
    line.push('\n');
    line
}

/// 送信内容の見せ方（クラウドへ送る前の確認）。
pub fn preview(conn: &Connection, request: &ChatRequest) -> String {
    let cli = conn.cli.as_deref().unwrap_or(CLI_NAME);
    let schema_placeholder = (conn.structured_output && request.schema.is_some())
        .then(|| Path::new("（返す形のファイル）"));
    let args: Vec<String> = cli_args(&conn.model, conn.effort, schema_placeholder)
        .iter()
        .map(|a| preview_arg(a))
        .collect();
    format!(
        "{cli} {}\n（AGY の CLI のログインで、CLI に設定されたエンドポイントへ送ります。送ることの許可は {} のもの。指示は標準入力（stream-json）へまとめて渡します。max_tokens・温度は渡しません。仕様上ツール一覧・MCP・個人設定・会話履歴の完全遮断フラグはなく、空フォルダ・--sandbox・--disable-slash-commands・承認必須モード（request-review 検証付き）で隔離します）\n\n【標準入力】\n{}",
        args.join(" "),
        conn.endpoint,
        combined_prompt(request)
    )
}

/// AGY で呼ぶ。届いた文字は `on_text` に順に渡す。`cancel` が真になったら CLI を止める。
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
    let work = WorkDir::new("scn-studio-agy-work")?;
    let _temp_dir: Option<TempDir>;
    let schema_file: Option<PathBuf>;
    if conn.structured_output
        && let Some(schema) = request.schema.as_ref()
    {
        let dir = TempDir::new("scn-studio-agy")?;
        let file = dir.0.join("schema.json");
        let body = serde_json::to_vec(&schema.schema)
            .map_err(|e| AiError::Protocol(format!("構造化出力のスキーマを作れません：{e}")))?;
        std::fs::write(&file, body)
            .map_err(|e| AiError::Connect(format!("スキーマのファイルを書けません：{e}")))?;
        schema_file = Some(file);
        _temp_dir = Some(dir);
    } else {
        schema_file = None;
        _temp_dir = None;
    }
    let args = cli_args(&conn.model, conn.effort, schema_file.as_deref());
    let prompt = combined_prompt(request);
    let payload = stdin_payload(request);
    let schema_sent = schema_file.is_some();
    let mut stream = Stream {
        tracker: ThinkTracker::new(schema_sent),
        ..Stream::default()
    };
    let done = stream_lines(
        &cli,
        Via::Agy,
        LABEL,
        &args,
        work.path(),
        payload.into_bytes(),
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
    result: Option<Value>,
    tracker: ThinkTracker,
}

impl Stream {
    fn line(&mut self, line: &str, on_text: &mut dyn FnMut(Received<'_>)) -> LineAction {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            return LineAction::Continue;
        };
        match value.get("event").and_then(Value::as_str) {
            Some("init") => {
                // AGY は個人設定で自動承認へ上書きされうるため、init の permission_mode が
                // 承認必須（request-review）であることを検証し、違えば即時停止する。
                let mode = value
                    .get("init")
                    .and_then(|i| i.get("permission_mode"))
                    .and_then(Value::as_str);
                if mode != Some("request-review") {
                    let shown = mode.unwrap_or("（未指定）");
                    return LineAction::Refuse(format!(
                        "AGY の CLI が承認必須モード（request-review）以外（{shown}）で始まったため、安全のため止めました。AGY の個人設定を確認してください"
                    ));
                }
            }
            Some("step_update") => {
                if let Some(su) = value.get("step_update") {
                    self.handle_step(su, on_text);
                }
            }
            Some("result") => {
                if let Some(obj) = value.get("result").filter(|v| v.is_object()) {
                    self.result = Some(obj.clone());
                }
                return LineAction::Terminal;
            }
            _ => {}
        }
        LineAction::Continue
    }

    fn handle_step(&mut self, su: &Value, on_text: &mut dyn FnMut(Received<'_>)) {
        let step_type = su.get("step_type").and_then(Value::as_str);
        for key in ["thinking_delta", "thought_delta"] {
            if let Some(thought) = su.get(key).and_then(Value::as_str)
                && !thought.is_empty()
            {
                self.out.thinking_chars = self
                    .out
                    .thinking_chars
                    .saturating_add(thought.chars().count() as u64);
                on_text(Received::Thinking(thought));
            }
        }
        match step_type {
            Some("thinking" | "thought") => {
                if let Some(thought) = su.get("text_delta").and_then(Value::as_str)
                    && !thought.is_empty()
                {
                    self.out.thinking_chars = self
                        .out
                        .thinking_chars
                        .saturating_add(thought.chars().count() as u64);
                    on_text(Received::Thinking(thought));
                }
            }
            Some("agent_response") => {
                if let Some(delta) = su.get("text_delta").and_then(Value::as_str)
                    && !delta.is_empty()
                {
                    self.out.text.push_str(delta);
                    self.tracker.push(delta, on_text);
                }
            }
            _ => {}
        }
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
        let Some(result) = self.result.take() else {
            let detail = if stderr.is_empty() {
                "（標準エラーなし）"
            } else {
                stderr
            };
            return Err(if success {
                AiError::Protocol(format!(
                    "AGY の CLI が終わりの行（result）を返しませんでした：{detail}"
                ))
            } else if is_unknown_flag(detail) {
                AiError::Server(format!(
                    "AGY の CLI が知らない引数がありました。CLI を更新します（agy update）：{detail}"
                ))
            } else {
                login_or_server(format!("AGY の CLI が止まりました（{status}）：{detail}"))
            });
        };
        let status_str = result.get("status").and_then(Value::as_str);
        let err_str = result
            .get("error")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if !status_str.is_some_and(|s| s.eq_ignore_ascii_case("SUCCESS")) || err_str.is_some() {
            let msg = err_str
                .or_else(|| {
                    result
                        .get("finished_reason")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                })
                .or(status_str)
                .unwrap_or("error");
            return Err(format_agy_error(conn, schema_sent, msg.to_owned()));
        }
        if let Some(err) = stdin_error {
            return Err(AiError::Server(format!(
                "AGY の CLI へ依頼を送り切れませんでした：{err}"
            )));
        }
        // `--json-schema` 指定時は、AGY が再整形して検証した `structured_output` を優先し、
        // 自由文用の `<think>` 除去を掛けない（JSON 値中の `</think>` 誤切断を防ぐ）。
        let mut used_structured = false;
        if schema_sent
            && let Some(structured) = result.get("structured_output").filter(|v| !v.is_null())
        {
            self.out.text = serde_json::to_string(structured).unwrap_or_default();
            used_structured = true;
        } else if let Some(response) = result
            .get("response")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            // 最終 `result.response` を正本として採る（デルタ欠落時にも完全な本文を保証）。
            self.out.text = response.to_owned();
        }
        if let Some(reason) = result
            .get("finished_reason")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.out.stop_reason = Some(reason.to_owned());
        }
        let mut has_usage = false;
        if let Some(usage) = result.get("usage").filter(|u| u.is_object()) {
            let input_opt = usage.get("input_tokens").and_then(Value::as_u64);
            let output_opt = usage.get("output_tokens").and_then(Value::as_u64);
            if input_opt.is_some() || output_opt.is_some() {
                has_usage = true;
                // AGY の input_tokens には cache_read_tokens がすでに含まれる（T6-02）。
                let input_tokens = input_opt.unwrap_or(0);
                let output_tokens = output_opt.unwrap_or(0);
                let cached_input_tokens = usage
                    .get("cache_read_tokens")
                    .and_then(Value::as_u64)
                    .or_else(|| usage.get("cached_input_tokens").and_then(Value::as_u64))
                    .unwrap_or(0)
                    .min(input_tokens);
                self.out.usage = Usage {
                    input_tokens,
                    output_tokens,
                    cached_input_tokens,
                    cache_creation_input_tokens: 0,
                    estimated: false,
                };
            }
        }
        if !has_usage {
            self.out.usage = Usage {
                input_tokens: estimate_tokens(prompt),
                output_tokens: estimate_tokens(&self.out.text),
                cached_input_tokens: 0,
                cache_creation_input_tokens: 0,
                estimated: true,
            };
        }
        let skip_strip = used_structured
            || (schema_sent && super::client::is_valid_json_or_fenced_json(&self.out.text));
        if !skip_strip {
            let (text, thought) = strip_thinking(&self.out.text);
            self.out.text = text;
            self.out.thinking_chars = self.out.thinking_chars.saturating_add(thought);
        }
        if self.out.text.trim().is_empty() && self.out.thinking_chars == 0 {
            return Err(AiError::Protocol(
                "AGY の CLI から空の応答が返りました".to_owned(),
            ));
        }
        Ok(self.out)
    }
}

fn is_unknown_flag(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    lower.contains("flag provided but not defined")
        || lower.contains("unknown flag")
        || lower.contains("unknown option")
}

fn format_agy_error(conn: &Connection, schema_sent: bool, message: String) -> AiError {
    let mut text = format!("AGY が誤りを返しました：{message}");
    let lower = message.to_ascii_lowercase();
    if schema_sent && lower.contains("schema") {
        text.push_str("。環境設定で、この接続先の「構造化出力」をオフにします");
    } else if conn.effort.is_some() && lower.contains("effort") {
        text.push_str("。環境設定で、この接続先の「思考量」を既定にします");
    }
    login_or_server(text)
}

fn login_or_server(message: String) -> AiError {
    let lower = message.to_ascii_lowercase();
    if lower.contains("not signed in")
        || lower.contains("not logged in")
        || lower.contains("agy login")
        || lower.contains("unauthenticated")
        || lower.contains("unauthorized")
    {
        AiError::Auth {
            status: 401,
            message: format!(
                "{message}。ターミナルで agy login を実行してログインしてから、もう一度試します"
            ),
        }
    } else {
        AiError::Server(message)
    }
}
