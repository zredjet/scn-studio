//! Antigravity（AGY CLI）で呼ぶ（D094）：模擬の CLI で確認する。実際の CLI もログインも使わない。
//!
//! このテストの実行ファイルを `agy` という名前でつなぎ、その名前で起動されたときは模擬の CLI として動く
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
use serde_json::Value;

type Case = (&'static str, fn(&Path));

fn fake_cli_dir_with_path(
    argv0: Option<&Path>,
    exe: &Path,
    path_var: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let is_agy = |p: &Path| p.file_stem().and_then(|s| s.to_str()) == Some("agy");
    let non_empty_parent = |p: &Path| {
        p.parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map(Path::to_path_buf)
    };
    if let Some(p) = argv0.filter(|p| is_agy(p)) {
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
    is_agy(exe).then(|| non_empty_parent(exe)).flatten()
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
    let tests: [Case; 12] = [
        ("streams_text_and_thinking", streams_text_and_thinking),
        (
            "default_model_and_effort_flag",
            default_model_and_effort_flag,
        ),
        (
            "structured_output_prefers_result_field",
            structured_output_prefers_result_field,
        ),
        (
            "refuses_non_review_permission_mode",
            refuses_non_review_permission_mode,
        ),
        (
            "authoritative_response_null_and_empty",
            authoritative_response_null_and_empty,
        ),
        ("list_models_and_errors", list_models_and_errors),
        ("login_error_crash_and_linger", login_error_crash_and_linger),
        ("timeout_and_cancel", timeout_and_cancel),
        ("missing_cli_and_cloud_rules", missing_cli_and_cloud_rules),
        ("version_and_login_status", version_and_login_status),
        ("preview_and_machine_settings", preview_and_machine_settings),
        ("find_written_cli", find_written_cli),
    ];
    let dir = std::env::temp_dir().join(format!("scn-core-agy-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cli = dir.join(format!("agy{}", std::env::consts::EXE_SUFFIX));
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
        println!("1.6.5");
        return;
    }
    if args.first().map(String::as_str) == Some("login") && args.iter().any(|a| a == "--status") {
        let status_mode =
            fs::read_to_string(dir.join("login_mode.txt")).unwrap_or_else(|_| "in".to_owned());
        match status_mode.trim() {
            "in" => {
                println!("Signed in as writer@example.com (Google OAuth).");
                return;
            }
            "out" => {
                eprintln!("Not signed in. Run `agy login`.");
                std::process::exit(1);
            }
            "network_err" => {
                eprintln!("network unreachable");
                std::process::exit(1);
            }
            "unknown_flag" => {
                eprintln!("flag provided but not defined: -status");
                std::process::exit(2);
            }
            _ => {
                std::process::exit(2);
            }
        }
    }
    if args.first().map(String::as_str) == Some("models") {
        let models_mode =
            fs::read_to_string(dir.join("models_mode.txt")).unwrap_or_else(|_| "ok".to_owned());
        match models_mode.trim() {
            "ok" => {
                eprintln!("Fetching available models...");
                println!("Fetching available models...");
                println!("Available models:");
                println!("\x1b[1mgemini-4-neon-high\x1b[0m\tGemini Neon (High)");
                println!("gemini-4-hydrogen-low\tGemini Hydrogen (Low)");
                println!("gemini-4-neon-high\tGemini Neon (High)");
                println!("--bad-flag\tBad");
                println!();
                return;
            }
            "auth" => {
                eprintln!("Not signed in. Run agy login");
                std::process::exit(1);
            }
            _ => {
                eprintln!("server unreachable");
                std::process::exit(1);
            }
        }
    }
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    fs::write(dir.join("args.txt"), args.join("\n")).unwrap();
    fs::write(dir.join("stdin.txt"), &input).unwrap();
    fs::write(
        dir.join("cwd.txt"),
        std::env::current_dir().unwrap().display().to_string(),
    )
    .unwrap();
    fs::write(
        dir.join("path.txt"),
        std::env::var("PATH").unwrap_or_default(),
    )
    .unwrap();
    fs::write(
        dir.join("leaked_env.txt"),
        std::env::var("OPENAI_API_KEY").unwrap_or_default(),
    )
    .unwrap();
    if let Some(at) = args.iter().position(|a| a == "--json-schema") {
        let schema = fs::read_to_string(&args[at + 1]).unwrap();
        fs::write(dir.join("schema.txt"), schema).unwrap();
    }
    let mode = fs::read_to_string(dir.join("mode.txt")).unwrap();
    let mut out = std::io::stdout();
    let mut line = |text: &str| {
        writeln!(out, "{text}").unwrap();
        out.flush().unwrap();
    };
    match mode.trim() {
        "stream" => {
            line(
                r#"{"event":"init","conversation_id":"c1","init":{"model":"gemini-4-hydrogen-low","cwd":"/tmp","tools":["view_file"],"permission_mode":"request-review"}}"#,
            );
            line(
                r#"{"event":"step_update","step_update":{"step_index":0,"state":"DONE","step_type":"user_input"}}"#,
            );
            line(
                r#"{"event":"step_update","step_update":{"step_index":1,"state":"ACTIVE","step_type":"agent_response","thinking_delta":"考え中","text_delta":"は"}}"#,
            );
            line(
                r#"{"event":"step_update","step_update":{"step_index":1,"state":"DONE","step_type":"agent_response","text_delta":"い"}}"#,
            );
            line("壊れた行");
            line(
                r#"{"event":"result","result":{"conversation_id":"c1","status":"SUCCESS","response":"はい","finished_reason":"stop","usage":{"input_tokens":120,"cache_read_tokens":80,"output_tokens":4,"thinking_tokens":10,"total_tokens":124}}}"#,
            );
        }
        "structured_retry" => {
            line(
                r#"{"event":"init","conversation_id":"c2","init":{"model":"gemini-4-hydrogen-low","permission_mode":"request-review"}}"#,
            );
            line(
                r#"{"event":"step_update","step_update":{"step_index":1,"state":"DONE","step_type":"agent_response","text_delta":"```json\n{\"findings\":[]}\n```\n"}}"#,
            );
            line(
                r#"{"event":"step_update","step_update":{"step_index":3,"state":"DONE","step_type":"agent_response","text_delta":"{\"findings\":[{\"severity\":\"info\",\"message\":\"OK\"}]}"}}"#,
            );
            line(
                r#"{"event":"result","result":{"conversation_id":"c2","status":"SUCCESS","response":"```json\n{\"findings\":[]}\n```\n{\"findings\":[{\"severity\":\"info\",\"message\":\"OK\"}]}","structured_output":{"findings":[{"severity":"info","message":"literal </think> marker"}]},"usage":{"input_tokens":200,"output_tokens":30}}}"#,
            );
        }
        "bad_permission" => {
            line(
                r#"{"event":"init","conversation_id":"c3","init":{"model":"m","permission_mode":"auto"}}"#,
            );
            thread::sleep(Duration::from_secs(5));
        }
        "missing_permission" => {
            line(r#"{"event":"init","conversation_id":"c4","init":{"model":"m"}}"#);
            thread::sleep(Duration::from_secs(5));
        }
        "partial_delta_full_response" => {
            line(
                r#"{"event":"init","conversation_id":"c5","init":{"permission_mode":"request-review"}}"#,
            );
            line(
                r#"{"event":"step_update","step_update":{"step_index":1,"state":"ACTIVE","step_type":"agent_response","text_delta":"は"}}"#,
            );
            line(
                r#"{"event":"result","result":{"status":"SUCCESS","response":"はい","usage":{"input_tokens":10,"output_tokens":2}}}"#,
            );
        }
        "null_result" => {
            line(r#"{"event":"result","result":null}"#);
            std::process::exit(1);
        }
        "empty_success" => {
            line(
                r#"{"event":"init","conversation_id":"c6","init":{"permission_mode":"request-review"}}"#,
            );
            line(r#"{"event":"result","result":{"status":"SUCCESS","response":""}}"#);
        }
        "whole_think" => {
            line(
                r#"{"event":"result","result":{"status":"SUCCESS","response":"<think>内緒</think>まとめて"}}"#,
            );
        }
        "login" => {
            line(
                r#"{"event":"result","result":{"status":"ERROR","error":"Not signed in. Run agy login","finished_reason":"error"}}"#,
            );
            std::process::exit(1);
        }
        "invalid_model" => {
            line(
                r#"{"event":"result","result":{"status":"ERROR","error":"invalid model selection: unknown","finished_reason":"error"}}"#,
            );
            std::process::exit(1);
        }
        "crash" => {
            eprintln!("こわれました");
            std::process::exit(2);
        }
        "slow" => {
            line(
                r#"{"event":"init","conversation_id":"c7","init":{"permission_mode":"request-review"}}"#,
            );
            thread::sleep(Duration::from_secs(5));
        }
        "linger" => {
            line(
                r#"{"event":"result","result":{"status":"SUCCESS","response":"はい","usage":{"input_tokens":10,"output_tokens":2}}}"#,
            );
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
        model: "gemini-4-hydrogen-low".to_owned(),
        cloud: true,
        endpoint: "cli agy".to_owned(),
        allowed: true,
        confirm_before_send: false,
        context_tokens: 200_000,
        output_tokens: None,
        structured_output: false,
        effort: None,
        via: Via::Agy,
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
    // 他プロバイダの API キー環境変数（OPENAI_API_KEY）は AGY 子プロセスへ渡されない。
    unsafe {
        std::env::set_var("OPENAI_API_KEY", "sk-openai-should-not-leak");
    }
    let dir = mode(cli, "stream");
    let (result, received) = call(&connection(cli), &request());
    unsafe {
        std::env::remove_var("OPENAI_API_KEY");
    }
    let done = result.unwrap();
    assert_eq!(done.text, "はい");
    assert_eq!(done.thinking_chars, 3);
    assert_eq!(done.stop_reason.as_deref(), Some("stop"));
    assert_eq!(
        (done.usage.input_tokens, done.usage.output_tokens),
        (120, 4)
    );
    assert_eq!(done.usage.cached_input_tokens, 80);
    assert_eq!(done.usage.cache_creation_input_tokens, 0);
    assert!(!done.usage.estimated);
    assert_eq!(fs::read_to_string(dir.join("leaked_env.txt")).unwrap(), "");
    assert_eq!(
        received,
        [
            (true, "考え中".to_owned()),
            (false, "は".to_owned()),
            (false, "い".to_owned()),
        ]
    );
    let args = fs::read_to_string(dir.join("args.txt")).unwrap();
    let args: Vec<&str> = args.split('\n').collect();
    for expected in [
        "--input-format",
        "--output-format",
        "stream-json",
        "--disable-slash-commands",
        "--sandbox",
    ] {
        assert!(args.contains(&expected), "{args:?}");
    }
    assert!(!args.contains(&"--dangerously-skip-permissions"));
    assert!(!args.contains(&"--mode"));
    let at = |flag: &str| args.iter().position(|a| *a == flag).unwrap();
    assert_eq!(args[at("--model") + 1], "gemini-4-hydrogen-low");
    assert!(!args.contains(&"--effort"));
    assert!(!args.contains(&"--json-schema"));

    let stdin = fs::read_to_string(dir.join("stdin.txt")).unwrap();
    let parsed: Value = serde_json::from_str(stdin.trim()).unwrap();
    assert_eq!(parsed["event"], "user");
    let content = parsed["message"]["content"].as_str().unwrap();
    assert!(content.contains("【指示】\n指示の文。\n2行目"), "{content}");
    assert!(
        content.contains("【依頼】\n「はい」とだけ答えてください。"),
        "{content}"
    );
    let cwd = PathBuf::from(fs::read_to_string(dir.join("cwd.txt")).unwrap());
    assert_eq!(cwd.file_name().unwrap(), "scn-studio-agy-work");
    assert!(!cwd.exists());
    let path = fs::read_to_string(dir.join("path.txt")).unwrap();
    let first = std::env::split_paths(&path).next().unwrap();
    assert_eq!(first, cli.parent().unwrap());

    mode(cli, "whole_think");
    let done = call(&connection(cli), &request()).0.unwrap();
    assert_eq!(done.text, "まとめて");
    assert_eq!(done.thinking_chars, 2);
    assert!(done.usage.estimated);
}

fn default_model_and_effort_flag(cli: &Path) {
    let dir = mode(cli, "stream");
    let mut conn = connection(cli);
    conn.model.clear();
    conn.effort = Some(Effort::High);
    assert_eq!(conn.model_label(), "agy（既定）");
    call(&conn, &request()).0.unwrap();
    let args = fs::read_to_string(dir.join("args.txt")).unwrap();
    let args: Vec<&str> = args.split('\n').collect();
    assert!(!args.contains(&"--model"), "{args:?}");
    let at = args.iter().position(|a| *a == "--effort").unwrap();
    assert_eq!(args[at + 1], "high");
    assert!(ai::request_preview(&conn, &request()).contains("--effort high"));
}

fn structured_output_prefers_result_field(cli: &Path) {
    let dir = mode(cli, "structured_retry");
    let mut conn = connection(cli);
    conn.structured_output = true;
    assert!(conn.sends_structured_output(TaskOutput::Findings));
    assert!(conn.sends_structured_output(TaskOutput::Entries));
    let req = ChatRequest {
        schema: ai::output_schema(TaskOutput::Findings),
        ..request()
    };
    let done = call(&conn, &req).0.unwrap();
    // 2 ターン連結された response ではなく result.structured_output を採り、値中の `</think>` も壊れない。
    let (findings, unread) = ai::parse_findings(&done.text);
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].message, "literal </think> marker");

    let args = fs::read_to_string(dir.join("args.txt")).unwrap();
    let args: Vec<&str> = args.split('\n').collect();
    let at = args.iter().position(|a| *a == "--json-schema").unwrap();
    let schema_path = PathBuf::from(args[at + 1]);
    assert!(!schema_path.parent().unwrap().exists());
    let written: Value =
        serde_json::from_str(&fs::read_to_string(dir.join("schema.txt")).unwrap()).unwrap();
    assert_eq!(written["required"], serde_json::json!(["findings"]));
}

fn refuses_non_review_permission_mode(cli: &Path) {
    // 個人設定等で承認必須モード以外（auto 等）になっていれば即時停止する。
    mode(cli, "bad_permission");
    let started = Instant::now();
    let err = call(&connection(cli), &request()).0.unwrap_err();
    assert!(
        matches!(&err, AiError::Server(m) if m.contains("request-review") && m.contains("auto")),
        "{err:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(3));

    // permission_mode 自体が欠けている init も安全側で拒否する。
    mode(cli, "missing_permission");
    let started = Instant::now();
    let err = call(&connection(cli), &request()).0.unwrap_err();
    assert!(
        matches!(&err, AiError::Server(m) if m.contains("request-review")),
        "{err:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(3));
}

fn authoritative_response_null_and_empty(cli: &Path) {
    // デルタが欠けても最終 result.response を正本として採る。
    mode(cli, "partial_delta_full_response");
    assert_eq!(call(&connection(cli), &request()).0.unwrap().text, "はい");

    // result: null + exit 1 を成功と誤認しない。
    mode(cli, "null_result");
    let err = call(&connection(cli), &request()).0.unwrap_err();
    assert!(matches!(err, AiError::Server(_)), "{err:?}");

    // 本文も思考も空の SUCCESS は Protocol エラーにする。
    mode(cli, "empty_success");
    let err = call(&connection(cli), &request()).0.unwrap_err();
    assert!(matches!(err, AiError::Protocol(_)), "{err:?}");
}

fn list_models_and_errors(cli: &Path) {
    let dir = cli.parent().unwrap();
    fs::write(dir.join("models_mode.txt"), "ok").unwrap();
    let names = ai::list_models(&connection(cli), None, &normal()).unwrap();
    // ANSI カラーを除去し、診断行・見出し・`-` 始まりの不正行を除外して、タブ区切りの正規モデル ID だけを返す。
    assert_eq!(names, ["gemini-4-hydrogen-low", "gemini-4-neon-high"]);

    fs::write(dir.join("models_mode.txt"), "auth").unwrap();
    let error = ai::list_models(&connection(cli), None, &normal()).unwrap_err();
    assert!(
        matches!(&error, AiError::Auth { message, .. } if message.contains("agy login")),
        "{error:?}"
    );

    fs::write(dir.join("models_mode.txt"), "ok").unwrap();
    let mut blocked = connection(cli);
    blocked.allowed = false;
    assert!(matches!(
        ai::list_models(&blocked, None, &normal()).unwrap_err(),
        AiError::CloudNotAllowed(_)
    ));
}

fn login_error_crash_and_linger(cli: &Path) {
    mode(cli, "login");
    let error = call(&connection(cli), &request()).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Auth { message, .. } if message.contains("agy login")),
        "{error:?}"
    );

    mode(cli, "invalid_model");
    let error = call(&connection(cli), &request()).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Server(m) if m.contains("invalid model")),
        "{error:?}"
    );

    mode(cli, "crash");
    let error = call(&connection(cli), &request()).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Server(m) if m.contains("こわれました")),
        "{error:?}"
    );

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

fn timeout_and_cancel(cli: &Path) {
    mode(cli, "slow");
    let started = Instant::now();
    assert_eq!(
        call_with(&connection(cli), &request(), &short_timeout())
            .0
            .unwrap_err(),
        AiError::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(3));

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
    conn.cli = Some(dir.join("no-such-agy").display().to_string());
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
}

fn version_and_login_status(cli: &Path) {
    let dir = cli.parent().unwrap();
    assert_eq!(
        ai::cli_version_for(Via::Agy, cli, Duration::from_secs(10)).unwrap(),
        "1.6.5"
    );
    fs::write(dir.join("login_mode.txt"), "in").unwrap();
    assert_eq!(
        ai::cli_logged_in_for(Via::Agy, cli, Duration::from_secs(10)),
        Some(true)
    );
    fs::write(dir.join("login_mode.txt"), "out").unwrap();
    assert_eq!(
        ai::cli_logged_in_for(Via::Agy, cli, Duration::from_secs(10)),
        Some(false)
    );
    // 通信失敗や未対応フラグを「未ログイン」と誤認せず None にする。
    fs::write(dir.join("login_mode.txt"), "network_err").unwrap();
    assert_eq!(
        ai::cli_logged_in_for(Via::Agy, cli, Duration::from_secs(10)),
        None
    );
    fs::write(dir.join("login_mode.txt"), "unknown_flag").unwrap();
    assert_eq!(
        ai::cli_logged_in_for(Via::Agy, cli, Duration::from_secs(10)),
        None
    );
}

fn preview_and_machine_settings(cli: &Path) {
    let preview = ai::request_preview(&connection(cli), &request());
    assert!(
        preview.contains("--input-format stream-json --output-format stream-json"),
        "{preview}"
    );
    assert!(
        preview.contains("--disable-slash-commands --sandbox"),
        "{preview}"
    );
    assert!(preview.contains("完全遮断フラグはなく"), "{preview}");
    assert!(preview.contains("指示の文。") && preview.contains("「はい」とだけ"));
    assert!(!preview.contains("x-api-key") && !preview.contains("Authorization"));

    let mut machine = ai::MachineSettings::default();
    machine.set_via("cloud", Via::Agy, Some(" /opt/agy "));
    let decls = ai::effective_decls(&[]);
    let cloud_decl = decls.iter().find(|d| d.name == "cloud").unwrap();
    let conn = ai::resolve(cloud_decl, &machine).unwrap();
    assert_eq!(conn.via, Via::Agy);
    assert_eq!(conn.endpoint, "cli agy");
    assert!(conn.cloud);
    assert!(conn.allowed);
    assert!(!conn.needs_key());
    assert_eq!(conn.cli.as_deref(), Some("/opt/agy"));
    assert_eq!(conn.model, "");
    assert_eq!(conn.model_label(), "agy（既定）");
    assert!(conn.destination().ends_with("agy"));

    let (statuses, _) = ai::connection_statuses(&[], &machine, &MemoryKeys::default());
    let cloud = statuses.iter().find(|s| s.name == "cloud").unwrap();
    assert_eq!(cloud.via, Via::Agy);
    assert_eq!(cloud.cli.as_deref(), Some("/opt/agy"));
    assert_eq!(
        cloud.cli_paths.get(&Via::Agy).map(String::as_str),
        Some("/opt/agy")
    );
    assert!(cloud.cli_supported);
    assert_eq!(cloud.model, None);
    assert_eq!(cloud.problem, None);
    assert!(cloud.destination.as_deref().unwrap().ends_with("agy"));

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
    let d_agy = ai::content_digest(&conn, &assembled);
    let mut as_codex = conn.clone();
    as_codex.via = Via::Codex;
    as_codex.endpoint = "cli codex".to_owned();
    assert_ne!(d_agy, ai::content_digest(&as_codex, &assembled));
}

fn find_written_cli(cli: &Path) {
    assert_eq!(
        ai::find_cli_for(Via::Agy, Some(&cli.display().to_string())).as_deref(),
        Some(cli)
    );
    assert!(ai::find_cli_for(Via::Agy, Some("/no/such/agy-bin")).is_none());
}
