//! Claude Code（CLI）で呼ぶ（T4-26、N3、D094）：この端末では `claude -p`（ログイン済みの CLI）で呼ぶ。
//! キーはこのアプリに置かない。
//!
//! - ツールは使わせない（`--tools ""`）。人の Claude Code の設定（`~/.claude/CLAUDE.md`、フック、プラグイン、MCP
//!   など）を読まない（`--safe-mode`・`--strict-mcp-config`。ログインとモデルの選び方はそのまま）。会話を残さない
//!   （`--no-session-persistence`）。作品フォルダの外の、呼び出しごとに新規作成する空の非公開フォルダで動かす。
//!   始まりの行（`system`・`init`）にツールか MCP のサーバーがあれば、送信内容が見せたものと違いうるので止める。
//! - 指示はファイル（`--system-prompt-file`）、依頼は標準入力で渡す（長さと文字の引数の制限を避ける）。
//! - 応答は `--output-format stream-json --verbose --include-partial-messages` で行ごとに読み、届いた文字と考えた
//!   内容を順に渡す（今の呼び出しにそろえる）。取り消しと、次のデータが届くまでの時間の区切りで CLI を止める。
//! - 出力トークンの上限（`max_tokens`）・温度・構造化出力は CLI に渡さない。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

pub use super::cli_common::cli_prompt;
use super::cli_common::{
    LineAction, MAX_STDERR_BYTES, TempDir, WorkDir, find_cli_named, preview_arg, run_output,
    run_version, stream_lines, validate_cli_model,
};
use super::client::{
    AiError, CallOptions, ChatRequest, Completion, Received, ThinkTracker, Usage, estimate_tokens,
    strip_thinking,
};
use super::connection::{Connection, Effort, Via};

/// CLI の名前。
pub const CLI_NAME: &str = "claude";
const LABEL: &str = "Claude Code";

/// CLI の場所：書いた場所があればそこ（無ければ見つからない）、無ければ PATH とよく入る場所を探す。
pub fn find_cli(written: Option<&str>) -> Option<PathBuf> {
    find_cli_named(written, CLI_NAME, &["claude.exe", "claude.cmd"])
}

fn cli_of(conn: &Connection) -> Result<PathBuf, AiError> {
    find_cli(conn.cli.as_deref()).ok_or_else(|| {
        AiError::Connect(
            match conn.cli.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                Some(path) => format!(
                    "Claude Code の CLI（{path}）が見つかりません。環境設定で CLI の場所を確認します"
                ),
                None => "Claude Code の CLI（claude）が見つかりません。インストールするか、環境設定で CLI の場所を書きます"
                    .to_owned(),
            },
        )
    })
}

/// CLI のバージョン（`claude --version`）。見つかるか・動くかを確認する（ログインは [`cli_logged_in`]）。
pub fn cli_version(cli: &Path, timeout: Duration) -> Result<String, AiError> {
    run_version(cli, Via::ClaudeCode, LABEL, timeout)
}

/// ログインしているか（`claude auth status --json` の `loggedIn`。LLM は呼ばない）。分からなければ `None`
/// （古い CLI など。そのときは「接続を試す」で確認する）。
pub fn cli_logged_in(cli: &Path, timeout: Duration) -> Option<bool> {
    let output = run_output(
        cli,
        Via::ClaudeCode,
        &["auth", "status", "--json"],
        LABEL,
        timeout,
        MAX_STDERR_BYTES,
    )
    .ok()?;
    serde_json::from_str::<Value>(&output.stdout)
        .ok()?
        .get("loggedIn")
        .and_then(Value::as_bool)
}

/// CLI に渡す引数（指示のファイルの場所を除く）。`model` が空なら `--model` を省き CLI の既定モデルを使う。
pub fn cli_args(model: &str, effort: Option<Effort>) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--safe-mode",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--tools",
        "",
        "--strict-mcp-config",
        "--no-session-persistence",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let model = model.trim();
    if !model.is_empty() {
        args.push("--model".to_owned());
        args.push(model.to_owned());
    }
    // 思考量（T4-28）。
    if let Some(effort) = effort {
        args.push("--effort".to_owned());
        args.push(effort.name().to_owned());
    }
    args
}

/// 送信内容の見せ方（クラウドへ送る前の確認）。
pub fn preview(conn: &Connection, request: &ChatRequest) -> String {
    let cli = conn.cli.as_deref().unwrap_or(CLI_NAME);
    let args: Vec<String> = cli_args(&conn.model, conn.effort)
        .iter()
        .map(|a| preview_arg(a))
        .collect();
    format!(
        "{cli} {} --system-prompt-file （指示のファイル）\n（Claude Code の CLI のログインで、CLI に設定されたエンドポイントへ送ります。送ることの許可は {} のもの。max_tokens・温度・構造化出力は渡しません）\n\n【指示】\n{}\n\n【依頼（標準入力）】\n{}",
        args.join(" "),
        conn.endpoint,
        request.system.as_deref().unwrap_or("（なし）"),
        cli_prompt(request)
    )
}

/// Claude Code で呼ぶ。届いた文字は `on_text` に順に渡す。`cancel` が真になったら CLI を止める。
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
    let work = WorkDir::new("scn-studio-claude-work")?;
    let prompt_dir = TempDir::new("scn-studio-claude")?;
    let mut args = cli_args(&conn.model, conn.effort);
    if let Some(system) = request.system.as_deref().filter(|s| !s.is_empty()) {
        let file = prompt_dir.0.join("system.md");
        std::fs::write(&file, system)
            .map_err(|e| AiError::Connect(format!("指示のファイルを書けません：{e}")))?;
        args.push("--system-prompt-file".to_owned());
        args.push(file.display().to_string());
    }
    let mut stream = Stream {
        tracker: ThinkTracker::new(request.schema.is_some()),
        ..Stream::default()
    };
    let done = stream_lines(
        &cli,
        Via::ClaudeCode,
        LABEL,
        &args,
        work.path(),
        cli_prompt(request).into_bytes(),
        options,
        cancel,
        &mut |line| stream.line(line, on_text),
    )?;
    stream.tracker.flush(on_text);
    stream.finish(
        request,
        done.success,
        &done.status,
        &done.stderr,
        done.stdin_error.as_deref(),
    )
}

/// 応答の行を読んだもの。
#[derive(Default)]
struct Stream {
    out: Completion,
    /// 少しずつの文字が届いた（まとまった返事の文字を重ねない）。
    deltas: bool,
    /// 終わりの行（`type: result`）。
    result: Option<Value>,
    tracker: ThinkTracker,
}

impl Stream {
    fn line(&mut self, line: &str, on_text: &mut dyn FnMut(Received<'_>)) -> LineAction {
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            return LineAction::Continue;
        };
        match value.get("type").and_then(Value::as_str) {
            Some("system") if value.get("subtype").and_then(Value::as_str) == Some("init") => {
                let present = |key: &str| {
                    value
                        .get(key)
                        .and_then(Value::as_array)
                        .is_some_and(|items| !items.is_empty())
                };
                // プラグイン（`plugins`）は見ない：CLI の組み込みのもの（`builtin`）がいつも並び、入れたものも
                // 並ぶ。ツールが無ければ、プラグインのスキル・エージェント・コマンドは動かず、MCP のサーバーは
                // `mcp_servers` で、フックは `--safe-mode` で止まる。
                if let Some(key) = ["tools", "mcp_servers"].into_iter().find(|k| present(k)) {
                    return LineAction::Refuse(format!(
                        "Claude Code の CLI が {key} を使える状態で始まったので、止めました（送信内容が見せたものと違いうるため）。CLI を更新します（claude update）"
                    ));
                }
            }
            Some("stream_event") => self.event(value.get("event"), on_text),
            Some("assistant") => {
                let message = value.get("message");
                if !self.deltas {
                    for block in content_blocks(message) {
                        if block.get("type").and_then(Value::as_str) == Some("text")
                            && let Some(text) = block.get("text").and_then(Value::as_str)
                        {
                            self.out.text.push_str(text);
                            self.tracker.push(text, on_text);
                        }
                    }
                }
                if let Some(reason) = message
                    .and_then(|m| m.get("stop_reason"))
                    .and_then(Value::as_str)
                {
                    self.out.stop_reason = Some(reason.to_owned());
                }
            }
            Some("result") => {
                self.result = Some(value);
                return LineAction::Terminal;
            }
            _ => {}
        }
        LineAction::Continue
    }

    fn event(&mut self, event: Option<&Value>, on_text: &mut dyn FnMut(Received<'_>)) {
        let Some(event) = event else { return };
        match event.get("type").and_then(Value::as_str) {
            Some("content_block_delta") => {
                let delta = event.get("delta");
                match delta.and_then(|d| d.get("type")).and_then(Value::as_str) {
                    Some("text_delta") => {
                        if let Some(text) =
                            delta.and_then(|d| d.get("text")).and_then(Value::as_str)
                        {
                            self.deltas = true;
                            self.out.text.push_str(text);
                            self.tracker.push(text, on_text);
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(thought) = delta
                            .and_then(|d| d.get("thinking"))
                            .and_then(Value::as_str)
                        {
                            self.out.thinking_chars = self
                                .out
                                .thinking_chars
                                .saturating_add(thought.chars().count() as u64);
                            on_text(Received::Thinking(thought));
                        }
                    }
                    _ => {}
                }
            }
            Some("message_delta") => {
                if let Some(reason) = event
                    .get("delta")
                    .and_then(|d| d.get("stop_reason"))
                    .and_then(Value::as_str)
                {
                    self.out.stop_reason = Some(reason.to_owned());
                }
            }
            _ => {}
        }
    }

    /// 終わりの行と終了の様子から、応答か誤りにする。
    fn finish(
        mut self,
        request: &ChatRequest,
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
                    "Claude Code の CLI が終わりの行（result）を返しませんでした：{detail}"
                ))
            } else if detail.to_ascii_lowercase().contains("unknown option") {
                AiError::Server(format!(
                    "Claude Code の CLI が知らない引数がありました。CLI を更新します（claude update）：{detail}"
                ))
            } else {
                login_or_server(format!(
                    "Claude Code の CLI が止まりました（{status}）：{detail}"
                ))
            });
        };
        let text = result
            .get("result")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if result.get("is_error").and_then(Value::as_bool) == Some(true)
            || result
                .get("subtype")
                .and_then(Value::as_str)
                .is_some_and(|s| s != "success")
        {
            let subtype = result
                .get("subtype")
                .and_then(Value::as_str)
                .unwrap_or("error");
            let message = if text.is_empty() { subtype } else { text };
            return Err(login_or_server(format!(
                "Claude Code が誤りを返しました：{message}"
            )));
        }
        if let Some(err) = stdin_error {
            return Err(AiError::Server(format!(
                "Claude Code の CLI へ依頼を送り切れませんでした：{err}"
            )));
        }
        if !self.deltas && self.out.text.is_empty() {
            self.out.text = text.to_owned();
        }
        let mut has_usage = false;
        if let Some(usage) = result.get("usage").filter(|u| u.is_object()) {
            let input_opt = usage.get("input_tokens").and_then(Value::as_u64);
            let output_opt = usage.get("output_tokens").and_then(Value::as_u64);
            let cache_creation_opt = usage
                .get("cache_creation_input_tokens")
                .and_then(Value::as_u64);
            let cache_read_opt = usage.get("cache_read_input_tokens").and_then(Value::as_u64);
            if input_opt.is_some()
                || output_opt.is_some()
                || cache_creation_opt.is_some()
                || cache_read_opt.is_some()
            {
                has_usage = true;
                let cache_creation = cache_creation_opt.unwrap_or(0);
                let cache_read = cache_read_opt.unwrap_or(0);
                self.out.usage = Usage {
                    input_tokens: input_opt
                        .unwrap_or(0)
                        .saturating_add(cache_creation)
                        .saturating_add(cache_read),
                    output_tokens: output_opt.unwrap_or(0),
                    cached_input_tokens: cache_read,
                    cache_creation_input_tokens: cache_creation,
                    estimated: false,
                };
            }
        }
        if !has_usage {
            let mut sent = request.system.clone().unwrap_or_default();
            sent.push_str(&cli_prompt(request));
            self.out.usage = Usage {
                input_tokens: estimate_tokens(&sent),
                output_tokens: estimate_tokens(&self.out.text),
                cached_input_tokens: 0,
                cache_creation_input_tokens: 0,
                estimated: true,
            };
        }
        // 思考内容（`<think>`）を除く（今の呼び出しにそろえる）。
        let (text, thought) = strip_thinking(&self.out.text);
        self.out.text = text;
        self.out.thinking_chars = self.out.thinking_chars.saturating_add(thought);
        Ok(self.out)
    }
}

fn content_blocks(message: Option<&Value>) -> impl Iterator<Item = &Value> {
    message
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// ログインしていない（`/login` を求める）なら認証の誤り、ほかは途中の誤り。
fn login_or_server(message: String) -> AiError {
    let lower = message.to_ascii_lowercase();
    if lower.contains("/login")
        || lower.contains("not logged in")
        || lower.contains("invalid api key")
    {
        AiError::Auth {
            status: 401,
            message: format!(
                "{message}。ターミナルで claude を起動してログインしてから、もう一度試します"
            ),
        }
    } else {
        AiError::Server(message)
    }
}
