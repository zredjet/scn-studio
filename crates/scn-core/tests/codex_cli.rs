//! Codex（CLI）で呼ぶ（D094）：模擬の CLI で確認する。実際の CLI もログインも使わない。
//!
//! このテストの実行ファイルを `codex` という名前でつなぎ、その名前で起動されたときは模擬の CLI として動く
//! （`harness = false`。Windows と macOS で同じに動く）。

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use scn_core::ai::{
    self, AiError, CallOptions, ChatMessage, ChatRequest, Connection, Effort, MemoryKeys, Provider,
    Received, Role, TaskOutput, Via,
};
use serde_json::{Value, json};

type Case = (&'static str, fn(&Path));

fn fake_cli_dir_with_path(
    argv0: Option<&Path>,
    exe: &Path,
    path_var: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let is_codex = |p: &Path| p.file_stem().and_then(|s| s.to_str()) == Some("codex");
    let non_empty_parent = |p: &Path| {
        p.parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map(Path::to_path_buf)
    };
    if let Some(p) = argv0.filter(|p| is_codex(p)) {
        if let Some(dir) = non_empty_parent(p) {
            return Some(dir);
        }
        if let Some(path_var) = path_var {
            for dir in std::env::split_paths(path_var) {
                let candidate = dir.join(p);
                if candidate.exists()
                    || (!std::env::consts::EXE_SUFFIX.is_empty()
                        && p.extension().is_none()
                        && dir
                            .join(format!("{}{}", p.display(), std::env::consts::EXE_SUFFIX))
                            .exists())
                {
                    return Some(dir);
                }
            }
        }
    }
    is_codex(exe).then(|| non_empty_parent(exe)).flatten()
}

fn fake_cli_dir(argv0: Option<&Path>, exe: &Path) -> Option<PathBuf> {
    fake_cli_dir_with_path(argv0, exe, std::env::var_os("PATH").as_deref())
}

fn main() {
    let argv0 = std::env::args_os().next().map(PathBuf::from);
    let exe = std::env::current_exe().unwrap();
    if let Some(dir) = fake_cli_dir(argv0.as_deref(), &exe) {
        fake(&dir);
        return;
    }
    let tests: [Case; 13] = [
        ("streams_text_and_thinking", streams_text_and_thinking),
        (
            "default_model_and_effort_flag",
            default_model_and_effort_flag,
        ),
        (
            "structured_output_strict_schema",
            structured_output_strict_schema,
        ),
        (
            "revised_shortened_anonymous_and_empty",
            revised_shortened_anonymous_and_empty,
        ),
        (
            "login_turn_failed_crash_and_linger",
            login_turn_failed_crash_and_linger,
        ),
        (
            "pipes_heartbeats_stdin_and_isolation",
            pipes_heartbeats_stdin_and_isolation,
        ),
        (
            "timeout_cancel_and_process_group",
            timeout_cancel_and_process_group,
        ),
        ("missing_cli_and_cloud_rules", missing_cli_and_cloud_rules),
        (
            "model_validation_and_digest_drift",
            model_validation_and_digest_drift,
        ),
        ("version_and_login_status", version_and_login_status),
        ("preview_and_machine_settings", preview_and_machine_settings),
        ("relative_cli_path", relative_cli_path),
        ("find_written_cli", find_written_cli),
    ];
    let dir = std::env::temp_dir().join(format!("scn-core-codex-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cli = dir.join(format!("codex{}", std::env::consts::EXE_SUFFIX));
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&exe, &cli);
    #[cfg(not(unix))]
    let linked = fs::hard_link(&exe, &cli);
    if linked.is_err() {
        fs::copy(&exe, &cli).unwrap();
    }
    for (name, test) in tests {
        print!("test {name} ... ");
        test(&cli);
        println!("ok");
    }
    let _ = fs::remove_dir_all(&dir);
    println!(
        "\ntest result: ok. {} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out",
        tests.len()
    );
}

// ---- 模擬の CLI ----

fn fake(dir: &Path) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("codex-cli 0.180.0");
        return;
    }
    if args.first().map(String::as_str) == Some("login")
        && args.get(1).map(String::as_str) == Some("status")
    {
        let status_mode =
            fs::read_to_string(dir.join("login_mode.txt")).unwrap_or_else(|_| "in".to_owned());
        match status_mode.trim() {
            "in" => {
                println!("Logged in using ChatGPT");
                return;
            }
            "out" => {
                eprintln!("Not logged in");
                std::process::exit(1);
            }
            "unknown_subcmd" => {
                eprintln!("error: unrecognized subcommand 'login'");
                std::process::exit(2);
            }
            _ => {
                println!("unknown status");
                return;
            }
        }
    }
    let mode = fs::read_to_string(dir.join("mode.txt")).unwrap();
    // unread_stdin モードでは標準入力を読まずに閉じる（配送失敗の回帰テスト用）。
    if mode.trim() != "unread_stdin" {
        let mut input = String::new();
        std::io::stdin().read_to_string(&mut input).unwrap();
        fs::write(dir.join("stdin.txt"), &input).unwrap();
    }
    fs::write(dir.join("args.txt"), args.join("\n")).unwrap();
    let cwd = std::env::current_dir().unwrap();
    fs::write(dir.join("cwd.txt"), cwd.display().to_string()).unwrap();
    fs::write(
        dir.join("path.txt"),
        std::env::var("PATH").unwrap_or_default(),
    )
    .unwrap();
    fs::write(
        dir.join("leaked_env.txt"),
        std::env::var("ANTHROPIC_API_KEY").unwrap_or_default(),
    )
    .unwrap();
    // 実行間の作業フォルダ隔離テスト：既存ファイルがあれば記録し、新しくファイルを作る。
    let prev_marker = cwd.join("leaked.txt").exists();
    fs::write(
        dir.join("had_leaked_file.txt"),
        if prev_marker { "1" } else { "0" },
    )
    .unwrap();
    let _ = fs::write(cwd.join("leaked.txt"), "secret");
    if let Some(at) = args.iter().position(|a| a == "--output-schema") {
        let schema = fs::read_to_string(&args[at + 1]).unwrap();
        fs::write(dir.join("schema.txt"), schema).unwrap();
    }
    let mut out = std::io::stdout();
    let mut line = |text: &str| {
        writeln!(out, "{text}").unwrap();
        out.flush().unwrap();
    };
    match mode.trim() {
        "stream" => {
            line(r#"{"type":"thread.started","thread_id":"t1"}"#);
            line(r#"{"type":"turn.started"}"#);
            line(r#"{"type":"item.updated","item":{"id":"r1","type":"reasoning","text":"考え"}}"#);
            line(
                r#"{"type":"item.completed","item":{"id":"r1","type":"reasoning","text":"考え中"}}"#,
            );
            line(
                r#"{"type":"item.completed","item":{"id":"c1","type":"agent_message","text":"前置き","phase":"commentary"}}"#,
            );
            line(
                r#"{"type":"item.updated","item":{"id":"m1","type":"agent_message","text":"は","phase":"final_answer"}}"#,
            );
            line(
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"はい","phase":"final_answer"}}"#,
            );
            line("壊れた行");
            line(
                r#"{"type":"turn.completed","usage":{"input_tokens":100,"cached_input_tokens":60,"output_tokens":5}}"#,
            );
        }
        "structured" => {
            line(r#"{"type":"thread.started","thread_id":"t2"}"#);
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"{\"findings\":[{\"line\":null,\"scene\":null,\"severity\":\"info\",\"message\":\"OK\"}]}","phase":"final_answer"}}"#,
            );
            line(r#"{"type":"turn.completed","usage":{"input_tokens":50,"output_tokens":12}}"#);
        }
        "structured_with_think_tag" => {
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"{\"findings\":[{\"line\":null,\"scene\":null,\"severity\":\"info\",\"message\":\"literal </think> marker\"}]}","phase":"final_answer"}}"#,
            );
            line(r#"{"type":"turn.completed","usage":{"input_tokens":50,"output_tokens":12}}"#);
        }
        "revised" => {
            // 途中更新から確定時に書き換わったケース（`猫` -> `犬`）と短縮（`はい ` -> `はい`）。
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.updated","item":{"id":"m1","type":"agent_message","text":"猫","phase":"final_answer"}}"#,
            );
            line(
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"犬","phase":"final_answer"}}"#,
            );
            line(
                r#"{"type":"item.updated","item":{"id":"m2","type":"agent_message","text":"はい ","phase":"final_answer"}}"#,
            );
            line(
                r#"{"type":"item.completed","item":{"id":"m2","type":"agent_message","text":"はい","phase":"final_answer"}}"#,
            );
            line(r#"{"type":"turn.completed","usage":{"input_tokens":20,"output_tokens":4}}"#);
        }
        "anonymous" => {
            // ID 無しの複数項目が衝突せず連結される。
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.completed","item":{"type":"agent_message","text":"一行目です"}}"#,
            );
            line(
                r#"{"type":"item.completed","item":{"type":"agent_message","text":"二行目です"}}"#,
            );
            line(r#"{"type":"turn.completed","usage":{"input_tokens":20,"output_tokens":6}}"#);
        }
        "empty" => {
            line(r#"{"type":"turn.started"}"#);
            line(r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":0}}"#);
        }
        "whole_think" => {
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"<think>内緒</think>答え"}}"#,
            );
            line(r#"{"type":"turn.completed"}"#);
        }
        "big_stderr" => {
            // 64 KiB を超える stderr を書き込んでも EPIPE / SIGPIPE で落ちないことを検証。
            let mut err = std::io::stderr();
            let chunk = [b'e'; 4096];
            for _ in 0..32 {
                err.write_all(&chunk).unwrap();
            }
            err.flush().unwrap();
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"はい","phase":"final_answer"}}"#,
            );
            line(r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":2}}"#);
        }
        "heartbeat_after_done" => {
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"はい","phase":"final_answer"}}"#,
            );
            line(r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":2}}"#);
            for _ in 0..100 {
                thread::sleep(Duration::from_millis(80));
                if writeln!(out, "heartbeat").is_err() || out.flush().is_err() {
                    break;
                }
            }
        }
        "unread_stdin" => {
            // 標準入力をまったく読まずに成功の行だけ出して即終了する。
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"ok","phase":"final_answer"}}"#,
            );
            line(r#"{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":1}}"#);
        }
        "login" => {
            line(r#"{"type":"turn.started"}"#);
            line(r#"{"type":"turn.failed","error":{"message":"Not logged in. Run codex login"}}"#);
            std::process::exit(1);
        }
        "turn_failed_json" => {
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.completed","item":{"id":"w1","type":"error","message":"fallback warning","severity":"warning"}}"#,
            );
            line(
                r#"{"type":"turn.failed","error":{"message":"{\"type\":\"error\",\"error\":{\"message\":\"Invalid schema for response_format\"}}"}}"#,
            );
            std::process::exit(1);
        }
        "crash" => {
            eprintln!("こわれました");
            std::process::exit(2);
        }
        "slow" => {
            line(r#"{"type":"turn.started"}"#);
            thread::sleep(Duration::from_secs(5));
        }
        "slow_with_grandchild" => {
            line(r#"{"type":"turn.started"}"#);
            #[cfg(unix)]
            {
                let marker = dir.join("grandchild_survived.txt");
                let _ = std::process::Command::new("/bin/sh")
                    .args([
                        "-c",
                        &format!("sleep 1.2 && echo alive > \"{}\"", marker.display()),
                    ])
                    .spawn();
            }
            thread::sleep(Duration::from_secs(5));
        }
        "linger" => {
            line(r#"{"type":"turn.started"}"#);
            line(
                r#"{"type":"item.completed","item":{"id":"m1","type":"agent_message","text":"はい","phase":"final_answer"}}"#,
            );
            line(r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":2}}"#);
            thread::sleep(Duration::from_secs(5));
        }
        other => panic!("知らない返し方：{other}"),
    }
}

// ---- テスト ----

fn connection(cli: &Path) -> Connection {
    Connection {
        name: "cloud".to_owned(),
        provider: Provider::Anthropic,
        base_url: String::new(),
        model: "gpt-5.4".to_owned(),
        cloud: true,
        endpoint: "cli codex".to_owned(),
        allowed: true,
        confirm_before_send: false,
        context_tokens: 200_000,
        output_tokens: None,
        structured_output: false,
        effort: None,
        via: Via::Codex,
        cli: Some(cli.display().to_string()),
    }
}

fn request() -> ChatRequest {
    ChatRequest {
        system: Some("指示の文。\n2行目".to_owned()),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "「はい」とだけ答えてください。".to_owned(),
        }],
        max_tokens: Some(1024),
        temperature: None,
        schema: None,
        cache_breakpoint: None,
        prompt_cache_key: None,
    }
}

fn normal() -> CallOptions {
    CallOptions {
        connect_timeout: Duration::from_secs(5),
        idle_timeout: Duration::from_secs(10),
    }
}

fn short_timeout() -> CallOptions {
    CallOptions {
        connect_timeout: Duration::from_secs(2),
        idle_timeout: Duration::from_millis(600),
    }
}

fn mode(cli: &Path, mode: &str) -> PathBuf {
    let dir = cli.parent().unwrap().to_owned();
    for name in [
        "args.txt",
        "stdin.txt",
        "cwd.txt",
        "schema.txt",
        "path.txt",
        "leaked_env.txt",
        "had_leaked_file.txt",
        "grandchild_survived.txt",
    ] {
        let _ = fs::remove_file(dir.join(name));
    }
    fs::write(dir.join("mode.txt"), mode).unwrap();
    dir
}

fn call_with(
    conn: &Connection,
    req: &ChatRequest,
    options: &CallOptions,
) -> (Result<ai::Completion, AiError>, Vec<(bool, String)>) {
    let cancel = AtomicBool::new(false);
    let mut received = Vec::new();
    let result = ai::complete(conn, None, req, options, &cancel, &mut |r: Received<'_>| {
        received.push((r.thinking(), r.text().to_owned()));
    });
    (result, received)
}

fn call(
    conn: &Connection,
    req: &ChatRequest,
) -> (Result<ai::Completion, AiError>, Vec<(bool, String)>) {
    call_with(conn, req, &normal())
}

fn streams_text_and_thinking(cli: &Path) {
    let dir = mode(cli, "stream");
    let (result, received) = call(&connection(cli), &request());
    let done = result.unwrap();
    assert_eq!(done.text, "はい");
    // 思考中（3字）+ 前置き（3字）= 6字。item.updated と item.completed で重複しない。
    assert_eq!(done.thinking_chars, 6);
    // input_tokens は cached_input_tokens を二重加算しない。
    assert_eq!(
        (done.usage.input_tokens, done.usage.output_tokens),
        (100, 5)
    );
    assert_eq!(done.usage.cached_input_tokens, 60);
    assert_eq!(done.usage.cache_creation_input_tokens, 0);
    assert!(!done.usage.estimated);
    assert_eq!(
        received,
        [
            (true, "考え".to_owned()),
            (true, "中".to_owned()),
            (true, "前置き".to_owned()),
            (false, "は".to_owned()),
            (false, "い".to_owned()),
        ]
    );
    let args = fs::read_to_string(dir.join("args.txt")).unwrap();
    let args: Vec<&str> = args.split('\n').collect();
    for expected in [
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
        "--sandbox",
        "read-only",
        "--color",
        "never",
        "-c",
        "mcp_servers={}",
        "-",
    ] {
        assert!(args.contains(&expected), "{args:?}");
    }
    for disabled in ["shell_tool", "apps", "browser_use", "computer_use"] {
        assert!(
            args.windows(2)
                .any(|w| w[0] == "--disable" && w[1] == disabled),
            "missing --disable {disabled}: {args:?}"
        );
    }
    let at = |flag: &str| args.iter().position(|a| *a == flag).unwrap();
    assert_eq!(args[at("--model") + 1], "gpt-5.4");
    assert!(!args.contains(&"--effort"));
    assert!(!args.contains(&"--output-schema"));
    assert_eq!(args.last().copied(), Some("-"));
    let stdin = fs::read_to_string(dir.join("stdin.txt")).unwrap();
    assert!(stdin.contains("【指示】\n指示の文。\n2行目"), "{stdin}");
    assert!(
        stdin.contains("【依頼】\n「はい」とだけ答えてください。"),
        "{stdin}"
    );
    // 呼び出しごとに新規作成した空の作業フォルダを使い、完了後に削除されている。
    let cwd = PathBuf::from(fs::read_to_string(dir.join("cwd.txt")).unwrap());
    assert_eq!(cwd.file_name().unwrap(), "scn-studio-codex-work");
    assert!(!cwd.exists());
    let arg_c = PathBuf::from(args[at("-C") + 1]);
    assert_eq!(arg_c.file_name(), cwd.file_name());
    let path = fs::read_to_string(dir.join("path.txt")).unwrap();
    let first = std::env::split_paths(&path).next().unwrap();
    assert_eq!(first, cli.parent().unwrap());

    // <think> タグの除去とトークン見積もりも共通で動く。
    mode(cli, "whole_think");
    let done = call(&connection(cli), &request()).0.unwrap();
    assert_eq!(done.text, "答え");
    assert_eq!(done.thinking_chars, 2);
    assert!(done.usage.estimated);
}

fn default_model_and_effort_flag(cli: &Path) {
    let dir = mode(cli, "stream");
    let mut conn = connection(cli);
    conn.model.clear();
    conn.effort = Some(Effort::Medium);
    assert_eq!(conn.model_label(), "codex（既定）");
    call(&conn, &request()).0.unwrap();
    let args = fs::read_to_string(dir.join("args.txt")).unwrap();
    let args: Vec<&str> = args.split('\n').collect();
    assert!(!args.contains(&"--model"), "{args:?}");
    let at = args.iter().position(|a| *a == "--effort").unwrap();
    assert_eq!(args[at + 1], "medium");
    assert!(ai::request_preview(&conn, &request()).contains("--effort medium"));
}

fn structured_output_strict_schema(cli: &Path) {
    let dir = mode(cli, "structured");
    let mut conn = connection(cli);
    conn.structured_output = true;
    assert!(conn.sends_structured_output(TaskOutput::Findings));
    // T6-03（D102）：Entries も閉じた配列スキーマになったため Codex でも構造化出力が通る。
    assert!(conn.sends_structured_output(TaskOutput::Entries));

    let req = ChatRequest {
        schema: ai::output_schema(TaskOutput::Findings),
        ..request()
    };
    let done = call(&conn, &req).0.unwrap();
    let (findings, unread) = ai::parse_findings(&done.text);
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].message, "OK");

    let args = fs::read_to_string(dir.join("args.txt")).unwrap();
    let args: Vec<&str> = args.split('\n').collect();
    let at = args.iter().position(|a| *a == "--output-schema").unwrap();
    let schema_path = PathBuf::from(args[at + 1]);
    assert!(!schema_path.parent().unwrap().exists());
    let written: Value =
        serde_json::from_str(&fs::read_to_string(dir.join("schema.txt")).unwrap()).unwrap();
    assert_eq!(written["additionalProperties"], json!(false));
    let item = &written["properties"]["findings"]["items"];
    assert_eq!(item["additionalProperties"], json!(false));
    assert_eq!(
        item["properties"]["line"]["type"],
        json!(["string", "null"])
    );
    assert_eq!(item["properties"]["message"]["type"], json!("string"));
    assert_eq!(item["required"].as_array().unwrap().len(), 4);

    // 構造化出力の JSON 文字列中に `</think>` が含まれても切断されない（回帰テスト）。
    mode(cli, "structured_with_think_tag");
    let done = call(&conn, &req).0.unwrap();
    let (findings, unread) = ai::parse_findings(&done.text);
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(findings[0].message, "literal </think> marker");

    // Ideas（任意 enum）・Concept（入れ子オブジェクト）・array-typed nullable も strict 化できる。
    let ideas =
        ai::codex_strict_schema(&ai::output_schema(TaskOutput::Ideas).unwrap().schema).unwrap();
    let status_enum = ideas["properties"]["ideas"]["items"]["properties"]["status"]["enum"]
        .as_array()
        .unwrap();
    assert!(status_enum.contains(&Value::Null), "{status_enum:?}");

    let concept =
        ai::codex_strict_schema(&ai::output_schema(TaskOutput::Concept).unwrap().schema).unwrap();
    assert_eq!(concept["additionalProperties"], json!(false));
    assert_eq!(
        concept["properties"]["volume"]["additionalProperties"],
        json!(false)
    );
    assert_eq!(
        concept["properties"]["volume"]["type"],
        json!(["object", "null"])
    );
    // すでに nullable 配列型（["object", "null"]）のノードも再帰処理し、additionalProperties: true は拒否する。
    let pre_nullable = json!({
        "type": ["object", "null"],
        "properties": {"a": {"type": "string"}}
    });
    let converted = ai::codex_strict_schema(&pre_nullable).unwrap();
    assert_eq!(converted["additionalProperties"], json!(false));
    assert_eq!(
        converted["properties"]["a"]["type"],
        json!(["string", "null"])
    );
    assert!(
        ai::codex_strict_schema(&json!({
            "type": "object",
            "additionalProperties": true,
            "properties": {"a": {"type": "string"}}
        }))
        .is_none()
    );

    // Concept の strict 出力（任意項目が null）も警告なしで読める。
    let (concept, notes) = ai::parse_concept_draft(
        r#"{"logline":"一文","theme":null,"tone":null,"volume":{"chars":10000,"routes":null},"main_characters":null,"endings":[{"id":"e1","name":null,"intent":null}],"body":null}"#,
    );
    assert!(concept.is_some());
    assert!(notes.is_empty(), "{notes:?}");

    // Entries（T6-03、D102）も閉じた配列スキーマになったため strict 化でき、--output-schema が付く。
    let strict_entries =
        ai::codex_strict_schema(&ai::output_schema(TaskOutput::Entries).unwrap().schema).unwrap();
    assert_eq!(strict_entries["additionalProperties"], json!(false));
    let dir = mode(cli, "stream");
    let entries_req = ChatRequest {
        schema: ai::output_schema(TaskOutput::Entries),
        ..request()
    };
    call(&conn, &entries_req).0.unwrap();
    let args = fs::read_to_string(dir.join("args.txt")).unwrap();
    assert!(args.contains("--output-schema"), "{args}");

    // 一方で明示的な open object は引き続き strict 化不可として --output-schema を省略する。
    let open_schema = ai::OutputSchema {
        name: "open".to_owned(),
        schema: json!({"type": "object", "properties": {"x": {"type": "object"}}}),
    };
    assert!(ai::codex_strict_schema(&open_schema.schema).is_none());
    let dir = mode(cli, "stream");
    let open_req = ChatRequest {
        schema: Some(open_schema),
        ..request()
    };
    call(&conn, &open_req).0.unwrap();
    let args = fs::read_to_string(dir.join("args.txt")).unwrap();
    assert!(!args.contains("--output-schema"), "{args}");
}

fn revised_shortened_anonymous_and_empty(cli: &Path) {
    // 途中更新から確定時に書き換え（猫 -> 犬）や短縮（"はい " -> "はい"）が起きても確定スナップショットを正本にする。
    mode(cli, "revised");
    let done = call(&connection(cli), &request()).0.unwrap();
    assert_eq!(done.text, "犬\nはい");

    // 匿名項目（id 無し）が複数届いても先頭が欠けず連結される。
    mode(cli, "anonymous");
    let done = call(&connection(cli), &request()).0.unwrap();
    assert_eq!(done.text, "一行目です\n二行目です");

    // 本文も思考も空の turn.completed は成功扱いせず Protocol エラーにする。
    mode(cli, "empty");
    let err = call(&connection(cli), &request()).0.unwrap_err();
    assert!(matches!(err, AiError::Protocol(_)), "{err:?}");
}

fn login_turn_failed_crash_and_linger(cli: &Path) {
    mode(cli, "login");
    let error = call(&connection(cli), &request()).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Auth { message, .. } if message.contains("codex login")),
        "{error:?}"
    );

    mode(cli, "turn_failed_json");
    let mut conn = connection(cli);
    conn.structured_output = true;
    let req = ChatRequest {
        schema: ai::output_schema(TaskOutput::Findings),
        ..request()
    };
    let error = call(&conn, &req).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Server(m) if m.contains("Invalid schema") && m.contains("構造化出力")),
        "{error:?}"
    );

    mode(cli, "crash");
    let error = call(&connection(cli), &request()).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Server(m) if m.contains("こわれました")),
        "{error:?}"
    );

    // turn.completed 後にプロセスが居残っても止めて成功にする。
    mode(cli, "linger");
    let started = Instant::now();
    assert_eq!(
        call_with(&connection(cli), &request(), &short_timeout())
            .0
            .unwrap()
            .text,
        "はい"
    );
    assert!(started.elapsed() < Duration::from_secs(3));
}

fn pipes_heartbeats_stdin_and_isolation(cli: &Path) {
    // 1. 64 KiB を超える stderr を書いてもパイプが途中で閉じず正常完了する。
    mode(cli, "big_stderr");
    assert_eq!(call(&connection(cli), &request()).0.unwrap().text, "はい");

    // 2. turn.completed 後に連続ハートビートが来ても固定期限で停止する。
    mode(cli, "heartbeat_after_done");
    let started = Instant::now();
    assert_eq!(
        call_with(&connection(cli), &request(), &short_timeout())
            .0
            .unwrap()
            .text,
        "はい"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "elapsed={:?}",
        started.elapsed()
    );

    // 3. 大きな標準入力を読まずに閉じた CLI は成功扱いにしない。
    mode(cli, "unread_stdin");
    let huge = ChatRequest {
        messages: vec![ChatMessage {
            role: Role::User,
            content: "x".repeat(4 * 1024 * 1024),
        }],
        ..request()
    };
    let err = call(&connection(cli), &huge).0.unwrap_err();
    assert!(matches!(err, AiError::Server(_)), "{err:?}");

    // 4. 実行ごとに新しい空フォルダが作られ、前の実行が書いたファイルが見えない。
    let dir = mode(cli, "stream");
    call(&connection(cli), &request()).0.unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("had_leaked_file.txt")).unwrap(),
        "0"
    );
    call(&connection(cli), &request()).0.unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("had_leaked_file.txt")).unwrap(),
        "0"
    );

    // 5. 他プロバイダの API キー環境変数（ANTHROPIC_API_KEY）は Codex 子プロセスへ渡されない。
    // SAFETY: テストは自前ハーネスで単一スレッド実行。
    unsafe {
        std::env::set_var("ANTHROPIC_API_KEY", "sk-ant-should-not-leak");
    }
    let dir = mode(cli, "stream");
    call(&connection(cli), &request()).0.unwrap();
    assert_eq!(fs::read_to_string(dir.join("leaked_env.txt")).unwrap(), "");
    unsafe {
        std::env::remove_var("ANTHROPIC_API_KEY");
    }
}

fn timeout_cancel_and_process_group(cli: &Path) {
    mode(cli, "slow");
    let started = Instant::now();
    assert_eq!(
        call_with(&connection(cli), &request(), &short_timeout())
            .0
            .unwrap_err(),
        AiError::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(3));

    // Unix ではラッパー配下の孫プロセスごとプロセスグループ停止される（マーカーが書かれない）。
    #[cfg(unix)]
    {
        let dir = mode(cli, "slow_with_grandchild");
        assert_eq!(
            call_with(&connection(cli), &request(), &short_timeout())
                .0
                .unwrap_err(),
            AiError::Timeout
        );
        thread::sleep(Duration::from_millis(1500));
        assert!(
            !dir.join("grandchild_survived.txt").exists(),
            "grandchild survived process-group kill"
        );
    }

    mode(cli, "slow");
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::Relaxed);
    });
    let started = Instant::now();
    let error = ai::complete(
        &connection(cli),
        None,
        &request(),
        &normal(),
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(error, AiError::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(3));
}

fn missing_cli_and_cloud_rules(cli: &Path) {
    let dir = mode(cli, "stream");
    let mut conn = connection(cli);
    conn.cli = Some(dir.join("no-such-codex").display().to_string());
    let error = call(&conn, &request()).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Connect(m) if m.contains("見つかりません")),
        "{error:?}"
    );

    let mut conn = connection(cli);
    conn.allowed = false;
    assert!(matches!(
        call(&conn, &request()).0.unwrap_err(),
        AiError::CloudNotAllowed(_)
    ));
    assert!(!dir.join("args.txt").exists());

    let error = ai::list_models(&connection(cli), None, &normal()).unwrap_err();
    assert!(
        matches!(&error, AiError::Protocol(m) if m.contains("Codex")),
        "{error:?}"
    );
    assert!(!dir.join("args.txt").exists());
}

fn model_validation_and_digest_drift(cli: &Path) {
    // `-` 始まりや改行入りのモデル名は起動前に拒否する（オプション注入対策）。
    let dir = mode(cli, "stream");
    let mut bad = connection(cli);
    bad.model = "--dangerously-bypass-approvals-and-sandbox".to_owned();
    assert!(matches!(
        call(&bad, &request()).0.unwrap_err(),
        AiError::Protocol(_)
    ));
    assert!(!dir.join("args.txt").exists());

    // CLI パスが変わると destination() も content_digest() も変わる（確認・ドリフト監視の抜け穴防止）。
    let mut a = connection(cli);
    a.cli = Some("/a/codex".to_owned());
    let mut b = connection(cli);
    b.cli = Some("/b/codex".to_owned());
    assert_ne!(a.destination(), b.destination());
    let assembled = ai::Assembled {
        task: "t".to_owned(),
        scene: None,
        context_tokens: 200_000,
        output_tokens: 4096,
        limit: 195_904,
        sections: Vec::new(),
        trimmed: Vec::new(),
        notes: Vec::new(),
        system: "s".to_owned(),
        user: "u".to_owned(),
        stable_prefix_bytes: None,
        fixed_prefix: false,
        structured: false,
        cache_eligible: false,
        tokens: 10,
        problem: None,
    };
    assert_ne!(
        ai::content_digest(&a, &assembled),
        ai::content_digest(&b, &assembled)
    );
}

fn version_and_login_status(cli: &Path) {
    let dir = cli.parent().unwrap();
    assert_eq!(
        ai::cli_version_for(Via::Codex, cli, Duration::from_secs(10)).unwrap(),
        "codex-cli 0.180.0"
    );
    fs::write(dir.join("login_mode.txt"), "in").unwrap();
    assert_eq!(
        ai::cli_logged_in_for(Via::Codex, cli, Duration::from_secs(10)),
        Some(true)
    );
    fs::write(dir.join("login_mode.txt"), "out").unwrap();
    assert_eq!(
        ai::cli_logged_in_for(Via::Codex, cli, Duration::from_secs(10)),
        Some(false)
    );
    // 未対応サブコマンドエラーを「未ログイン」と誤認せず None にする。
    fs::write(dir.join("login_mode.txt"), "unknown_subcmd").unwrap();
    assert_eq!(
        ai::cli_logged_in_for(Via::Codex, cli, Duration::from_secs(10)),
        None
    );
}

fn preview_and_machine_settings(cli: &Path) {
    let preview = ai::request_preview(&connection(cli), &request());
    assert!(preview.contains("exec --json --ephemeral"), "{preview}");
    assert!(preview.contains("--sandbox read-only"), "{preview}");
    assert!(preview.contains("指示の文。") && preview.contains("「はい」とだけ"));
    assert!(!preview.contains("x-api-key") && !preview.contains("Authorization"));

    // 定義ファイルなしで API / Claude Code / Codex を切り替えても、各呼び方の model・tokens・cli_paths が分離される。
    let mut machine = ai::MachineSettings::default();
    machine.set_override(
        "cloud",
        ai::Override {
            model: Some("claude-api-model".to_owned()),
            context_tokens: Some(16_384),
            ..ai::Override::default()
        },
    );
    machine.set_via("cloud", Via::ClaudeCode, Some("/opt/claude"));
    machine.set_via("cloud", Via::Codex, Some(" /opt/codex "));
    let decls = ai::effective_decls(&[]);
    let cloud_decl = decls.iter().find(|d| d.name == "cloud").unwrap();
    let conn = ai::resolve(cloud_decl, &machine).unwrap();
    assert_eq!(conn.via, Via::Codex);
    assert_eq!(conn.endpoint, "cli codex");
    assert!(conn.cloud);
    assert!(conn.allowed);
    assert!(!conn.needs_key());
    assert_eq!(conn.cli.as_deref(), Some("/opt/codex"));
    // API の `claude-api-model` や `16_384` は Codex に漏れ出さない。
    assert_eq!(conn.model, "");
    assert_eq!(conn.model_label(), "codex（既定）");
    assert_eq!(conn.context_tokens, ai::CLI_CONTEXT_TOKENS);
    assert!(conn.destination().ends_with("codex"));

    // Codex 専用の構造化出力・モデル上書きを設定する。
    machine.set_override(
        "cloud",
        ai::Override {
            model: Some("gpt-5.4".to_owned()),
            structured_output: Some(true),
            ..ai::Override::default()
        },
    );
    let conn = ai::resolve(cloud_decl, &machine).unwrap();
    assert!(conn.structured_output);
    assert_eq!(conn.model, "gpt-5.4");
    assert_eq!(conn.cli.as_deref(), Some("/opt/codex"));

    // local 接続先に Codex を指定しても、クラウド扱い（`cli codex`）と送信ブロックが効く。
    machine.set_via("local", Via::Codex, None);
    let local_decl = decls.iter().find(|d| d.name == "local").unwrap();
    let local_as_codex = ai::resolve(local_decl, &machine).unwrap();
    assert!(local_as_codex.cloud);
    assert_eq!(local_as_codex.endpoint, "cli codex");
    assert_eq!(local_as_codex.cli, None);
    machine.set_cloud_allowed("cli codex", false);
    assert!(!ai::resolve(local_decl, &machine).unwrap().allowed);

    // 呼び方ごとの cli_paths をそのまま読み戻し、Claude Code の `/opt/claude` が消えていないことを検証する。
    let (statuses, _) = ai::connection_statuses(&[], &machine, &MemoryKeys::default());
    let cloud_status = statuses.iter().find(|s| s.name == "cloud").unwrap();
    let saved_claude = cloud_status
        .cli_paths
        .get(&Via::ClaudeCode)
        .cloned()
        .unwrap();
    assert_eq!(saved_claude, "/opt/claude");
    machine.set_via("cloud", Via::ClaudeCode, Some(&saved_claude));
    assert_eq!(
        ai::resolve(cloud_decl, &machine).unwrap().cli.as_deref(),
        Some("/opt/claude")
    );
    // API に戻せば最初の `claude-api-model` と `16_384` がそのまま残っている。
    machine.set_via("cloud", Via::Api, None);
    let api_conn = ai::resolve(cloud_decl, &machine).unwrap();
    assert_eq!(api_conn.model, "claude-api-model");
    assert_eq!(api_conn.context_tokens, 16_384);

    // ready_connections はキーチェーンに頼らず Codex CLI を設定済みとみなす。
    let mut ready_machine = ai::MachineSettings::default();
    ready_machine.set_via("cloud", Via::Codex, None);
    let ready = ai::ready_connections(&[], &ready_machine, Some(&MemoryKeys::default()));
    assert!(ready.contains("cloud"), "{ready:?}");

    // ai.toml の往復で cli_paths・via_overrides が壊れない。
    let toml_text = toml::to_string(&machine).unwrap();
    let parsed: ai::MachineSettings = toml::from_str(&toml_text).unwrap();
    assert_eq!(parsed, machine);
}

fn relative_cli_path(cli: &Path) {
    // 相対パスで指定した CLI も `find_cli_for` で絶対化され、`complete`（作業フォルダ切替後）でも見つかる。
    let prev = std::env::current_dir().unwrap();
    std::env::set_current_dir(cli.parent().unwrap()).unwrap();
    let rel = format!("./{}", cli.file_name().unwrap().to_string_lossy());
    let found = ai::find_cli_for(Via::Codex, Some(&rel)).unwrap();
    assert!(found.is_absolute(), "{found:?}");
    mode(cli, "stream");
    let mut conn = connection(cli);
    conn.cli = Some(rel);
    let res = call(&conn, &request()).0;
    std::env::set_current_dir(prev).unwrap();
    assert_eq!(res.unwrap().text, "はい");
}

fn find_written_cli(cli: &Path) {
    assert_eq!(
        ai::find_cli_for(Via::Codex, Some(&cli.display().to_string())).as_deref(),
        Some(cli)
    );
    assert!(ai::find_cli_for(Via::Codex, Some("/no/such/codex-bin")).is_none());
}
