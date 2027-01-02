//! AIの接続（T3-5）：模擬のサーバー（標準ライブラリの `TcpListener`）で、OpenAI 互換と Messages API の呼び出し、
//! 誤り（つなげない、認証、タイムアウト、途中の誤り）、取り消し、トークン数、クラウドの規則、キーの保存場所を確認する。
//! 実際の LLM は呼ばない。

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use scn_core::ai::{
    self, AiError, CallOptions, ChatRequest, Completion, Connection, KeyStore, MachineSettings,
    MemoryKeys, Provider,
};
use scn_core::load_project;
use scn_core::project::AiConnectionDecl;
use serde_json::Value;

/// 模擬のサーバーが受け取った依頼。
#[derive(Debug, Clone, Default)]
struct Received {
    /// 1行目（`POST /v1/chat/completions HTTP/1.1`）。
    line: String,
    /// ヘッダー（名前は小文字）。
    headers: Vec<(String, String)>,
    body: String,
}

impl Received {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

/// 返し方。
enum Reply {
    /// ヘッダーと本文を、分けて書く（間に `delay` を置く）。
    Chunks(Vec<Vec<u8>>, Duration),
    /// 依頼を読んだ後、何も返さずに待つ。
    Silent(Duration),
}

struct Mock {
    addr: SocketAddr,
    received: Arc<Mutex<Option<Received>>>,
}

impl Mock {
    fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    /// 依頼が届いていれば、その内容（少し待つ）。
    fn try_received(&self, wait: Duration) -> Option<Received> {
        let until = Instant::now() + wait;
        loop {
            if let Some(r) = self.received.lock().unwrap().clone() {
                return Some(r);
            }
            if Instant::now() > until {
                return None;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn received(&self) -> Received {
        for _ in 0..200 {
            if let Some(r) = self.received.lock().unwrap().clone() {
                return r;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("模擬のサーバーに依頼が届いていない");
    }
}

fn read_request(stream: &mut TcpStream) -> Received {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut headers = Vec::new();
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).unwrap();
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        let (name, value) = h.split_once(':').unwrap();
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
    }
    let length: usize = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .map_or(0, |(_, v)| v.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    Received {
        line: line.trim_end().to_owned(),
        headers,
        body: String::from_utf8(body).unwrap(),
    }
}

fn serve(reply: Reply) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let received = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&received);
    thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let request = read_request(&mut stream);
        *slot.lock().unwrap() = Some(request);
        match reply {
            Reply::Chunks(chunks, delay) => {
                for (i, chunk) in chunks.iter().enumerate() {
                    if i > 0 {
                        thread::sleep(delay);
                    }
                    if stream.write_all(chunk).is_err() {
                        return;
                    }
                    let _ = stream.flush();
                }
            }
            Reply::Silent(wait) => thread::sleep(wait),
        }
    });
    Mock { addr, received }
}

fn sse_head() -> Vec<u8> {
    b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n".to_vec()
}

/// SSE の応答（ヘッダーと、出来事ごとの書き込み）。
fn sse(events: &[&str], delay: Duration) -> Reply {
    let mut chunks = vec![sse_head()];
    chunks.extend(events.iter().map(|e| e.as_bytes().to_vec()));
    Reply::Chunks(chunks, delay)
}

fn json_reply(status: &str, body: &str) -> Reply {
    let text = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    Reply::Chunks(vec![text.into_bytes()], Duration::ZERO)
}

/// 模擬のサーバーにつなぐ接続先（テストでは、どの種類もローカルとして扱う）。
fn local(provider: Provider, base_url: String) -> Connection {
    Connection {
        name: "test".to_owned(),
        provider,
        endpoint: format!("{} {base_url}", provider.name()),
        base_url,
        model: "test-model".to_owned(),
        cloud: false,
        allowed: true,
        confirm_before_send: false,
        context_tokens: ai::DEFAULT_CONTEXT_TOKENS,
        output_tokens: None,
        structured_output: false,
        effort: None,
        via: scn_core::ai::Via::Api,
        cli: None,
    }
}

fn request() -> ChatRequest {
    ai::test_request()
}

fn quick() -> CallOptions {
    CallOptions {
        connect_timeout: Duration::from_secs(2),
        idle_timeout: Duration::from_millis(400),
    }
}

fn normal() -> CallOptions {
    CallOptions {
        connect_timeout: Duration::from_secs(2),
        idle_timeout: Duration::from_secs(5),
    }
}

fn call(
    conn: &Connection,
    key: Option<&str>,
    req: &ChatRequest,
) -> (Result<Completion, AiError>, Vec<String>) {
    let (result, received) = call_all(conn, key, req);
    let deltas = received
        .into_iter()
        .filter(|(_, thinking)| !thinking)
        .map(|(text, _)| text)
        .collect();
    (result, deltas)
}

fn call_with(
    conn: &Connection,
    key: Option<&str>,
    req: &ChatRequest,
    options: &CallOptions,
) -> (Result<Completion, AiError>, Vec<String>) {
    let cancel = AtomicBool::new(false);
    let mut deltas = Vec::new();
    let result = ai::complete(conn, key, req, options, &cancel, &mut |r| {
        if !r.thinking() {
            deltas.push(r.text().to_owned());
        }
    });
    (result, deltas)
}

/// 届いた文字と、思考内容か（T4-2）。
fn call_all(
    conn: &Connection,
    key: Option<&str>,
    req: &ChatRequest,
) -> (Result<Completion, AiError>, Vec<(String, bool)>) {
    let cancel = AtomicBool::new(false);
    let mut received = Vec::new();
    let result = ai::complete(conn, key, req, &normal(), &cancel, &mut |r| {
        received.push((r.text().to_owned(), r.thinking()));
    });
    (result, received)
}

/// OpenAI 互換の SSE の差分（`delta` の内容）。
fn delta_event(delta: &str) -> String {
    format!("data: {{\"choices\":[{{\"delta\":{delta}}}]}}\n\n")
}

#[test]
fn openai_streaming() {
    // 「は」の UTF-8 の途中で書き込みを分ける。
    let ha = "は".as_bytes();
    let mut chunks = vec![sse_head()];
    chunks.push(b"data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n".to_vec());
    let mut part = b"data: {\"choices\":[{\"delta\":{\"content\":\"".to_vec();
    part.push(ha[0]);
    chunks.push(part);
    let mut rest = ha[1..].to_vec();
    rest.extend_from_slice(b"\"}}]}\n\n");
    chunks.push(rest);
    chunks.push(
        b"data: {\"choices\":[{\"delta\":{\"content\":\"\xe3\x81\x84\"},\"finish_reason\":\"stop\"}]}\r\n\r\n"
            .to_vec(),
    );
    chunks.push(
        b": keep-alive\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n"
            .to_vec(),
    );
    let mock = serve(Reply::Chunks(chunks, Duration::from_millis(20)));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let (result, deltas) = call(&conn, Some("sk-test"), &request());
    let done = result.unwrap();
    assert_eq!(done.text, "はい");
    assert_eq!(deltas, ["は", "い"]);
    assert_eq!(done.stop_reason.as_deref(), Some("stop"));
    assert_eq!(
        (
            done.usage.input_tokens,
            done.usage.output_tokens,
            done.usage.estimated
        ),
        (12, 2, false)
    );

    let got = mock.received();
    assert_eq!(got.line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(got.header("authorization"), Some("Bearer sk-test"));
    let body = got.json();
    assert_eq!(body["model"], "test-model");
    assert_eq!(body["stream"], true);
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(body["max_tokens"], ai::TEST_MAX_TOKENS);
    assert_eq!(ai::TEST_MAX_TOKENS, 1024);
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][1]["role"], "user");
    assert_eq!(
        body["messages"][1]["content"],
        "「はい」とだけ答えてください。"
    );
    assert!(body.get("temperature").is_none());
}

/// キーが無ければ Authorization を送らない（ローカルのサーバー）。ストリーミングで返さないサーバーは、まとめて読む。
/// 応答に数が無ければ、文字数から見積もる。
#[test]
fn openai_whole_and_estimated() {
    let mock = serve(json_reply(
        "200 OK",
        r#"{"choices":[{"message":{"role":"assistant","content":"はい"},"finish_reason":"stop"}],"usage":{"prompt_tokens":7,"completion_tokens":1}}"#,
    ));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let (result, deltas) = call(&conn, None, &request());
    let done = result.unwrap();
    assert_eq!(done.text, "はい");
    assert_eq!(deltas, ["はい"]);
    assert_eq!((done.usage.input_tokens, done.usage.output_tokens), (7, 1));
    assert!(!done.usage.estimated);
    assert_eq!(mock.received().header("authorization"), None);

    let mock = serve(sse(
        &[
            "data: {\"choices\":[{\"delta\":{\"content\":\"はい\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        ],
        Duration::ZERO,
    ));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let done = call(&conn, None, &request()).0.unwrap();
    assert!(done.usage.estimated);
    // 「接続の確認です。」8字 ＋「「はい」とだけ答えてください。」15字、「はい」2字。
    assert_eq!((done.usage.input_tokens, done.usage.output_tokens), (23, 2));
}

#[test]
fn anthropic_streaming() {
    let mock = serve(sse(
        &[
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":25,\"output_tokens\":1}}}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: ping\ndata: {\"type\":\"ping\"}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"は\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"い\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":5}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        ],
        Duration::from_millis(5),
    ));
    let conn = local(Provider::Anthropic, mock.base_url());
    let mut req = request();
    req.max_tokens = None;
    let (result, deltas) = call(&conn, Some("ak-test"), &req);
    let done = result.unwrap();
    assert_eq!(done.text, "はい");
    assert_eq!(deltas, ["は", "い"]);
    assert_eq!(done.stop_reason.as_deref(), Some("end_turn"));
    assert_eq!((done.usage.input_tokens, done.usage.output_tokens), (25, 5));
    assert!(!done.usage.estimated);

    let got = mock.received();
    assert_eq!(got.line, "POST /v1/messages HTTP/1.1");
    assert_eq!(got.header("x-api-key"), Some("ak-test"));
    assert_eq!(got.header("anthropic-version"), Some(ai::ANTHROPIC_VERSION));
    assert_eq!(got.header("authorization"), None);
    let body = got.json();
    assert_eq!(body["system"], "接続の確認です。");
    assert_eq!(body["max_tokens"], ai::ANTHROPIC_MAX_TOKENS);
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    assert_eq!(body["messages"][0]["role"], "user");

    // まとめての応答。
    let mock = serve(json_reply(
        "200 OK",
        r#"{"content":[{"type":"text","text":"は"},{"type":"text","text":"い"}],"stop_reason":"end_turn","usage":{"input_tokens":9,"output_tokens":2}}"#,
    ));
    let conn = local(Provider::Anthropic, mock.base_url());
    let done = call(&conn, Some("ak-test"), &request()).0.unwrap();
    assert_eq!(done.text, "はい");
    assert_eq!((done.usage.input_tokens, done.usage.output_tokens), (9, 2));
}

#[test]
fn http_errors() {
    // 認証の誤り。サーバーが文にキーを入れて返しても、通知する文にはキーを出さない。
    let mock = serve(json_reply(
        "401 Unauthorized",
        r#"{"error":{"message":"Incorrect API key provided: sk-secret-123","type":"invalid_request_error"}}"#,
    ));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let error = call(&conn, Some("sk-secret-123"), &request())
        .0
        .unwrap_err();
    assert!(
        matches!(&error, AiError::Auth { status: 401, .. }),
        "{error:?}"
    );
    assert!(!error.to_string().contains("sk-secret-123"), "{error}");
    assert!(error.to_string().contains("Incorrect API key"), "{error}");

    let mock = serve(json_reply(
        "401 Unauthorized",
        r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
    ));
    let conn = local(Provider::Anthropic, mock.base_url());
    let error = call(&conn, Some("ak"), &request()).0.unwrap_err();
    assert_eq!(
        error,
        AiError::Auth {
            status: 401,
            message: "invalid x-api-key".to_owned()
        }
    );

    // Ollama の形（`error` が文字列）。
    let mock = serve(json_reply(
        "404 Not Found",
        r#"{"error":"model \"test-model\" not found, try pulling it first"}"#,
    ));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let error = call(&conn, None, &request()).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Http { status: 404, message } if message.contains("not found")),
        "{error:?}"
    );

    // 途中の誤り（Messages API の error の出来事）。
    let mock = serve(sse(
        &[
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":3}}}\n\n",
            "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n",
        ],
        Duration::ZERO,
    ));
    let conn = local(Provider::Anthropic, mock.base_url());
    assert_eq!(
        call(&conn, Some("ak"), &request()).0.unwrap_err(),
        AiError::Server("Overloaded".to_owned())
    );

    // 終わりのマークが無いまま切れた。
    let mock = serve(sse(
        &["data: {\"choices\":[{\"delta\":{\"content\":\"は\"}}]}\n\n"],
        Duration::ZERO,
    ));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    assert!(matches!(
        call(&conn, None, &request()).0.unwrap_err(),
        AiError::Protocol(_)
    ));

    // JSON でない。
    let mock = serve(sse(&["data: {broken\n\n"], Duration::ZERO));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    assert!(matches!(
        call(&conn, None, &request()).0.unwrap_err(),
        AiError::Protocol(_)
    ));
}

/// URL にパス（`/v1` など）が無いまま「その場所は無い」と返されたら、`/v1` を足すよう通知する（LM Studio の
/// 「Reachable at」をそのまま貼ったときなど。T3-1）。パスがあれば通知しない。
#[test]
fn hint_missing_v1() {
    let lm_studio = r#"{"error":"Unexpected endpoint or method. (POST /chat/completions)"}"#;
    for status in ["200 OK", "404 Not Found"] {
        let mock = serve(json_reply(status, lm_studio));
        let root = format!("http://{}", mock.addr);
        let conn = local(Provider::OpenaiCompatible, root);
        let error = call(&conn, None, &request()).0.unwrap_err();
        assert!(error.to_string().contains("Unexpected endpoint"), "{error}");
        assert!(error.to_string().contains("/v1 まで"), "{error}");
    }
    let mock = serve(json_reply("404 Not Found", lm_studio));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let error = call(&conn, None, &request()).0.unwrap_err();
    assert!(!error.to_string().contains("/v1 まで"), "{error}");
}

/// 別の URL へ移るよう返されても、従わない（キーと本文を移り先へ送らない）。
#[test]
fn redirects_are_not_followed() {
    let target = serve(json_reply(
        "200 OK",
        r#"{"choices":[{"message":{"content":"はい"},"finish_reason":"stop"}]}"#,
    ));
    let location = format!("{}/chat/completions", target.base_url());
    let text = format!(
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let mock = serve(Reply::Chunks(vec![text.into_bytes()], Duration::ZERO));
    let conn = local(Provider::Anthropic, mock.base_url());
    let error = call(&conn, Some("ak-secret"), &request()).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Http { status: 307, message } if message.contains(&location)),
        "{error:?}"
    );
    assert!(target.try_received(Duration::from_millis(300)).is_none());
}

#[test]
fn cannot_connect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let conn = local(Provider::OpenaiCompatible, format!("http://{addr}/v1"));
    // Windows は閉じたポートへの接続を拒否するまでに2秒ほどかかる（SYN を送り直す）。待つ時間（つなぐまでと、
    // つなぐ間も数える次のデータまで）は本番と同じにする（短いと、拒否される前に時間切れになる）。
    let options = CallOptions::default();
    let cancel = AtomicBool::new(false);
    let error = ai::complete(&conn, None, &request(), &options, &cancel, &mut |_| {}).unwrap_err();
    assert!(matches!(error, AiError::Connect(_)), "{error:?}");
}

#[test]
fn timeouts() {
    // 応答の始まりが来ない。
    let mock = serve(Reply::Silent(Duration::from_secs(3)));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let started = Instant::now();
    assert_eq!(
        call_with(&conn, None, &request(), &quick()).0.unwrap_err(),
        AiError::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(2));

    // 途中で止まった（最初の出来事はヘッダーと一緒に書く）。
    let mut first = sse_head();
    first
        .extend_from_slice("data: {\"choices\":[{\"delta\":{\"content\":\"は\"}}]}\n\n".as_bytes());
    let mock = serve(Reply::Chunks(
        vec![first, b"data: [DONE]\n\n".to_vec()],
        Duration::from_secs(3),
    ));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let started = Instant::now();
    let (result, deltas) = call_with(&conn, None, &request(), &quick());
    assert_eq!(result.unwrap_err(), AiError::Timeout);
    assert_eq!(deltas, ["は"]);
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn cancel_between_data() {
    let mock = serve(sse(
        &[
            "data: {\"choices\":[{\"delta\":{\"content\":\"は\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"い\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
        ],
        Duration::from_millis(300),
    ));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let cancel = AtomicBool::new(false);
    let mut deltas = Vec::new();
    let options = CallOptions {
        connect_timeout: Duration::from_secs(2),
        idle_timeout: Duration::from_secs(5),
    };
    let result = ai::complete(&conn, None, &request(), &options, &cancel, &mut |r| {
        deltas.push(r.text().to_owned());
        cancel.store(true, Ordering::Relaxed);
    });
    assert_eq!(result.unwrap_err(), AiError::Cancelled);
    assert_eq!(deltas, ["は"]);

    // 始める前に取り消してあれば、送らない。
    let cancel = AtomicBool::new(true);
    let result = ai::complete(&conn, None, &request(), &options, &cancel, &mut |_| {});
    assert_eq!(result.unwrap_err(), AiError::Cancelled);
}

/// 端末の上書き（URL・モデル・コンテキスト長）。
fn over(base_url: Option<&str>, model: Option<&str>, context_tokens: Option<u64>) -> ai::Override {
    ai::Override {
        provider: None,
        base_url: base_url.map(str::to_owned),
        model: model.map(str::to_owned),
        context_tokens,
        output_tokens: None,
        structured_output: None,
        effort: None,
        via: None,
        cli: None,
        ..ai::Override::default()
    }
}

fn decl(
    name: &str,
    provider: Option<&str>,
    base_url: Option<&str>,
    model: Option<&str>,
) -> AiConnectionDecl {
    AiConnectionDecl {
        name: name.to_owned(),
        provider: provider.map(str::to_owned),
        base_url: base_url.map(str::to_owned),
        model: model.map(str::to_owned),
        context_tokens: None,
        output_tokens: None,
        structured_output: None,
    }
}

#[test]
fn resolve_connections() {
    let machine = MachineSettings::default();
    let conn = ai::resolve(
        &decl(
            "local",
            Some("openai-compatible"),
            Some("http://localhost:11434/v1/"),
            Some("qwen3"),
        ),
        &machine,
    )
    .unwrap();
    assert_eq!(conn.base_url, "http://localhost:11434/v1");
    assert_eq!(conn.endpoint, "openai-compatible http://localhost:11434/v1");
    assert!(!conn.cloud && conn.allowed);

    // provider を書かなければ OpenAI 互換。
    let conn = ai::resolve(
        &decl("x", None, Some("http://127.0.0.1:1234/v1"), Some("m")),
        &machine,
    )
    .unwrap();
    assert_eq!(conn.provider, Provider::OpenaiCompatible);

    // Messages API は、URL を書かなくてよく、いつもクラウド。既定で送信有効・確認なし（D093）。
    let conn = ai::resolve(
        &decl("cloud", Some("anthropic"), None, Some("claude")),
        &machine,
    )
    .unwrap();
    assert_eq!(conn.base_url, ai::ANTHROPIC_BASE_URL);
    assert!(conn.cloud && conn.allowed && !conn.confirm_before_send);

    for (decl, needle) in [
        (
            decl("a", Some("gemini"), Some("https://x/v1"), Some("m")),
            "gemini",
        ),
        (decl("a", None, None, Some("m")), "base_url"),
        (decl("a", None, Some("http://localhost/v1"), None), "model"),
        (
            decl("a", None, Some("http://localhost/v1"), Some("  ")),
            "model",
        ),
        (decl("a", None, Some("localhost:11434"), Some("m")), "http"),
        (
            decl("a", None, Some("ftp://localhost/v1"), Some("m")),
            "http",
        ),
    ] {
        let problem = ai::resolve(&decl, &machine).unwrap_err();
        assert!(problem.contains(needle), "{problem}");
    }

    // 端末の上書き（名前ごと）と、クラウドの無効化／許可（エンドポイントごと。D093）。
    let mut machine = MachineSettings::default();
    machine.set_override(
        "local",
        over(Some(" http://localhost:1234/v1 "), Some("gemma"), None),
    );
    machine.set_cloud_allowed("anthropic https://api.anthropic.com/v1", false);
    let conn = ai::resolve(
        &decl(
            "local",
            None,
            Some("http://localhost:11434/v1"),
            Some("qwen3"),
        ),
        &machine,
    )
    .unwrap();
    assert_eq!(
        (conn.base_url.as_str(), conn.model.as_str()),
        ("http://localhost:1234/v1", "gemma")
    );
    let conn = ai::resolve(
        &decl("cloud", Some("anthropic"), None, Some("claude")),
        &machine,
    )
    .unwrap();
    assert!(!conn.allowed);
    machine.set_cloud_allowed("anthropic https://api.anthropic.com/v1", true);
    let conn = ai::resolve(
        &decl("cloud", Some("anthropic"), None, Some("claude")),
        &machine,
    )
    .unwrap();
    assert!(conn.allowed);
    machine.set_override("local", over(Some(""), None, None));
    assert!(machine.connections.is_empty());
}

/// コンテキスト長（T3-6）：書いた値、無ければ接続の種類の既定。
#[test]
fn context_tokens() {
    let machine = MachineSettings::default();
    let mut local = decl("local", None, Some("http://localhost:11434/v1"), Some("m"));
    assert_eq!(
        ai::resolve(&local, &machine).unwrap().context_tokens,
        ai::DEFAULT_CONTEXT_TOKENS
    );
    local.context_tokens = Some(32_768);
    assert_eq!(
        ai::resolve(&local, &machine).unwrap().context_tokens,
        32_768
    );
    let cloud = decl("cloud", Some("anthropic"), None, Some("c"));
    assert_eq!(
        ai::resolve(&cloud, &machine).unwrap().context_tokens,
        ai::ANTHROPIC_CONTEXT_TOKENS
    );
    assert_eq!(ai::context_limit(8192), 6144);
    assert_eq!(ai::context_limit(200_000), 195_904);
}

/// 出力トークンの上限（T4-10）：端末の上書き → `project.toml` → 既定（コンテキスト長の4分の1、多くて4096）の順。0 は上書き
/// しない。コンテキスト長だけの組み立ては今までと同じ。
#[test]
fn output_tokens() {
    let mut machine = MachineSettings::default();
    let mut local = decl("local", None, Some("http://localhost:1234/v1"), Some("m"));
    local.context_tokens = Some(262_144);
    let conn = ai::resolve(&local, &machine).unwrap();
    assert_eq!(conn.output_tokens, None);
    assert_eq!(conn.budget().output(), 4096);
    assert_eq!(ai::TokenBudget::from(8192).output(), 2048);
    local.output_tokens = Some(8192);
    assert_eq!(
        ai::resolve(&local, &machine).unwrap().output_tokens,
        Some(8192)
    );
    machine.set_override(
        "local",
        ai::Override {
            output_tokens: Some(16384),
            ..ai::Override::default()
        },
    );
    let conn = ai::resolve(&local, &machine).unwrap();
    assert_eq!(conn.budget().output(), 16384);
    assert_eq!(
        conn.budget(),
        ai::TokenBudget {
            context_tokens: 262_144,
            output_tokens: Some(16384)
        }
    );
    // 0 は上書きにしない（上書きが無くなる）。
    machine.set_override(
        "local",
        ai::Override {
            output_tokens: Some(0),
            ..ai::Override::default()
        },
    );
    assert!(machine.connections.is_empty());
    assert_eq!(
        ai::resolve(&local, &machine).unwrap().output_tokens,
        Some(8192)
    );
    // 接続先の様子：解決した値（書かなければ既定から決めた値）、project.toml の値、端末の上書き。
    let (statuses, _) = ai::connection_statuses(
        std::slice::from_ref(&local),
        &machine,
        &ai::MemoryKeys::default(),
    );
    let s = statuses.first().unwrap();
    assert_eq!(
        (
            s.output_tokens,
            s.project_output_tokens,
            s.override_output_tokens
        ),
        (Some(8192), Some(8192), None)
    );
    local.output_tokens = None;
    let (statuses, _) = ai::connection_statuses(
        std::slice::from_ref(&local),
        &machine,
        &ai::MemoryKeys::default(),
    );
    assert_eq!(statuses.first().unwrap().output_tokens, Some(4096));
}

#[test]
fn local_or_cloud() {
    let machine = MachineSettings::default();
    for (url, cloud) in [
        ("http://localhost:11434/v1", false),
        ("http://LOCALHOST/v1", false),
        ("http://lm.localhost/v1", false),
        ("http://gpu-box.local:8080/v1", false),
        ("http://127.0.0.1:8080/v1", false),
        ("http://[::1]:11434/v1", false),
        ("http://10.0.0.2/v1", false),
        ("http://172.16.5.1/v1", false),
        ("http://192.168.1.5:1234/v1", false),
        ("http://169.254.0.9/v1", false),
        ("http://[fd00::1]/v1", false),
        ("http://172.32.0.1/v1", true),
        ("http://8.8.8.8/v1", true),
        ("https://api.openai.com/v1", true),
        ("https://localhost.example.com/v1", true),
    ] {
        let conn = ai::resolve(&decl("a", None, Some(url), Some("m")), &machine).unwrap();
        assert_eq!(conn.cloud, cloud, "{url}");
    }
}

/// クラウドへは、許可したエンドポイントにだけ送る。キーの要る接続でキーが無い、http でクラウドへキーを送る、は送る前に拒否する。
#[test]
fn cloud_rules() {
    // つなげないエンドポイント（送れば Connect の誤りになる）。
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let mut conn = local(Provider::OpenaiCompatible, format!("http://{addr}/v1"));
    conn.cloud = true;
    conn.allowed = false;
    assert_eq!(
        call(&conn, Some("k"), &request()).0.unwrap_err(),
        AiError::CloudNotAllowed("test".to_owned())
    );
    conn.allowed = true;
    assert_eq!(
        call(&conn, Some("k"), &request()).0.unwrap_err(),
        AiError::Insecure
    );

    let conn = local(Provider::Anthropic, format!("http://{addr}/v1"));
    assert_eq!(
        call(&conn, None, &request()).0.unwrap_err(),
        AiError::NoKey("test".to_owned())
    );

    // URL の書き方を変えても、http のクラウドへはキーを送らない（読んだ URL の書き方にそろえる）。
    for written in [
        "HTTP://api.example.com/v1",
        "http:/api.example.com/v1",
        "http:api.example.com/v1",
        "http:\\\\api.example.com\\v1",
    ] {
        let mut machine = MachineSettings::default();
        machine.set_cloud_allowed("openai-compatible http://api.example.com/v1", true);
        let conn = ai::resolve(&decl("c", None, Some(written), Some("m")), &machine).unwrap();
        assert_eq!(conn.base_url, "http://api.example.com/v1", "{written}");
        assert!(conn.cloud && conn.allowed, "{written}");
        assert_eq!(
            call(&conn, Some("k"), &request()).0.unwrap_err(),
            AiError::Insecure,
            "{written}"
        );
    }
    assert_eq!(
        call(&conn, Some("  "), &request()).0.unwrap_err(),
        AiError::NoKey("test".to_owned())
    );
}

#[test]
fn defaults_and_preview() {
    let machine = MachineSettings::default();
    let decls = [
        decl("cloud", Some("anthropic"), None, Some("c")),
        decl("lan", None, Some("http://192.168.0.2/v1"), Some("m")),
    ];
    assert_eq!(ai::default_connection(&decls, &machine), Some("lan"));
    let decls = [
        decl("cloud", Some("anthropic"), None, Some("c")),
        decl("local", None, None, None),
    ];
    assert_eq!(ai::default_connection(&decls, &machine), Some("local"));
    assert_eq!(ai::default_connection(&decls[..1], &machine), Some("cloud"));
    assert_eq!(ai::default_connection(&[], &machine), None);

    let conn = ai::resolve(&decls[0], &machine).unwrap();
    let preview = ai::request_preview(&conn, &request());
    assert!(
        preview.starts_with("POST https://api.anthropic.com/v1/messages\n"),
        "{preview}"
    );
    assert!(
        preview.contains("「はい」とだけ答えてください。"),
        "{preview}"
    );
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scn-ai-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn files_under(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files_under(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// キーは、キーの保存場所（キーチェーン）にだけ置く。画面に渡す様子にも、端末の設定にも、作品フォルダにも出ない。
#[test]
fn keys_stay_in_keystore() {
    let key = "sk-ant-secret-0123456789";
    let project = temp_dir("project");
    fs::write(
        project.join("project.toml"),
        "format_version = 0\n\n[ai.cloud]\nprovider = \"anthropic\"\nmodel = \"claude\"\n\n[ai.local]\nbase_url = \"http://localhost:11434/v1\"\nmodel = \"qwen3\"\n",
    )
    .unwrap();
    let loaded = load_project(&project).unwrap();
    let decls = &loaded.settings.ai;
    assert_eq!(decls.len(), 2);

    let keys = MemoryKeys::default();
    let mut machine = MachineSettings::default();
    let endpoint = ai::resolve(&decls[0], &machine).unwrap().endpoint;
    keys.set(&endpoint, &format!("  {key}\n")).unwrap();
    assert_eq!(keys.get(&endpoint).unwrap().as_deref(), Some(key));
    machine.set_cloud_allowed(&endpoint, true);
    machine.set_override("local", over(None, Some("gemma"), None));

    let (statuses, problem) = ai::connection_statuses(decls, &machine, &keys);
    assert_eq!(problem, None);
    let cloud = statuses.iter().find(|s| s.name == "cloud").unwrap();
    assert!(cloud.has_key && cloud.needs_key && cloud.cloud && cloud.allowed && !cloud.is_default);
    let local = statuses.iter().find(|s| s.name == "local").unwrap();
    assert!(!local.has_key && !local.needs_key && !local.cloud && local.is_default);
    assert_eq!(local.model.as_deref(), Some("gemma"));
    assert_eq!(local.project_model.as_deref(), Some("qwen3"));
    assert_eq!(cloud.url_hint, None);
    assert_eq!(local.url_hint, None);
    // 端末の上書きで、パスの無い URL（LM Studio の「Reachable at」）にすると通知する（T3-1）。
    let mut root_url = machine.clone();
    root_url.set_override("local", over(Some("http://127.0.0.1:1234/"), None, None));
    let (statuses, _) = ai::connection_statuses(decls, &root_url, &keys);
    let local = statuses.iter().find(|s| s.name == "local").unwrap();
    assert!(local.url_hint.as_deref().unwrap().contains("/v1 まで"));
    let json = serde_json::to_string(&statuses).unwrap();
    assert!(!json.contains(key));
    assert!(!json.contains("secret"));
    assert!(
        cloud
            .test_preview
            .as_deref()
            .unwrap()
            .contains("x-api-key: （キー）")
    );

    let settings_dir = temp_dir("machine");
    let path = settings_dir.join("app").join(ai::MACHINE_SETTINGS_FILE);
    // 無効化したクラウドエンドポイントは ai.toml に記録される（キーは書かない）。
    machine.set_cloud_allowed(&endpoint, false);
    ai::write_machine_settings(&path, &machine).unwrap();
    let written = fs::read_to_string(&path).unwrap();
    assert!(!written.contains(key));
    assert!(written.contains(&endpoint));
    assert_eq!(ai::read_machine_settings(&path), (machine.clone(), None));

    for file in files_under(&project) {
        let text = fs::read(&file).unwrap();
        assert!(
            !String::from_utf8_lossy(&text).contains(key),
            "{}",
            file.display()
        );
    }

    keys.delete(&endpoint).unwrap();
    keys.delete(&endpoint).unwrap();
    assert_eq!(keys.get(&endpoint).unwrap(), None);
    assert!(keys.set(&endpoint, "  ").is_err());
    assert!(keys.set(&endpoint, "a\nb").is_err());

    // 読めない端末の設定は、既定で読んで通知する。
    fs::write(&path, "cloud = 3\n").unwrap();
    let (read, problem) = ai::read_machine_settings(&path);
    assert_eq!(read, MachineSettings::default());
    assert!(problem.is_some());
    assert_eq!(
        ai::read_machine_settings(&settings_dir.join("none.toml")),
        (MachineSettings::default(), None)
    );
    let _ = fs::remove_dir_all(&project);
    let _ = fs::remove_dir_all(&settings_dir);
}

#[test]
fn sample_connections() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago");
    let project = load_project(&root).unwrap();
    let names: Vec<_> = project
        .settings
        .ai
        .iter()
        .map(|d| (d.name.as_str(), d.provider.as_deref()))
        .collect();
    assert_eq!(
        names,
        [
            ("cloud", Some("anthropic")),
            ("local", Some("openai-compatible"))
        ]
    );
    let machine = MachineSettings::default();
    assert_eq!(
        ai::default_connection(&project.settings.ai, &machine),
        Some("local")
    );
}

/// タスクの接続先の決め方（T4-1）：この端末の上書き、タスクの定義の `model`、既定の接続先の順。上書きの接続先が
/// 無ければ、定義へ戻さずに通知する。コンテキスト長も端末で上書きできる。
#[test]
fn task_connection_order() {
    let project = temp_dir("task-connection");
    fs::write(
        project.join("project.toml"),
        "format_version = 0\n\n[ai.local]\nbase_url = \"http://localhost:11434/v1\"\nmodel = \"qwen3\"\n\n[ai.lan]\nbase_url = \"http://192.168.1.5:1234/v1\"\nmodel = \"gemma\"\ncontext_tokens = 4096\n\n[ai.cloud]\nprovider = \"anthropic\"\nmodel = \"claude\"\n",
    )
    .unwrap();
    fs::create_dir_all(project.join("ai")).unwrap();
    fs::write(
        project.join("ai/concept_questions.yaml"),
        "name: 問い返し\nmodel: cloud\ncontext: [concept]\nprompt: 問う\n",
    )
    .unwrap();
    fs::write(
        project.join("ai/tone_check.yaml"),
        "name: 口調\ncontext: [scene]\nprompt: 見る\n",
    )
    .unwrap();
    let loaded = load_project(&project).unwrap();
    let decls = &loaded.settings.ai;
    let task = |id: &str| ai::AiTask::from(loaded.ai_tasks.iter().find(|t| t.id == id).unwrap());
    let questions = &task("concept_questions");
    let tone = &task("tone_check");

    let mut machine = MachineSettings::default();
    let conn = ai::task_connection(decls, &machine, questions).unwrap();
    assert_eq!(conn.name, "cloud");
    assert_eq!(
        ai::task_connection_name(decls, &machine, questions),
        Some(("cloud".to_owned(), ai::TaskConnectionSource::Task))
    );
    assert_eq!(
        ai::task_connection(decls, &machine, tone).unwrap().name,
        "local"
    );
    assert_eq!(
        ai::task_connection_name(decls, &machine, tone),
        Some(("local".to_owned(), ai::TaskConnectionSource::Default))
    );

    // この端末で、定義が cloud のタスクを local に切り替える。
    machine.set_task_connection("concept_questions", Some("local"));
    let conn = ai::task_connection(decls, &machine, questions).unwrap();
    assert_eq!((conn.name.as_str(), conn.cloud), ("local", false));
    assert_eq!(
        ai::task_connection_name(decls, &machine, questions),
        Some(("local".to_owned(), ai::TaskConnectionSource::Machine))
    );
    // 空の名前は上書きをやめる。
    machine.set_task_connection("tone_check", Some("  "));
    assert!(!machine.tasks.contains_key("tone_check"));

    // 作品に無い接続先を選んでいれば、定義の接続先（クラウド）へ戻さずに通知する。
    machine.set_task_connection("concept_questions", Some("gone"));
    let error = ai::task_connection(decls, &machine, questions).unwrap_err();
    assert!(error.contains("gone"), "{error}");
    assert!(error.contains("この端末"), "{error}");

    // コンテキスト長：宣言、端末の上書き、既定。
    machine.set_task_connection("concept_questions", None);
    assert!(machine.tasks.is_empty());
    let lan = decls.iter().find(|d| d.name == "lan").unwrap();
    let local = decls.iter().find(|d| d.name == "local").unwrap();
    assert_eq!(ai::resolve(lan, &machine).unwrap().context_tokens, 4096);
    assert_eq!(
        ai::resolve(local, &machine).unwrap().context_tokens,
        ai::DEFAULT_CONTEXT_TOKENS
    );
    machine.set_override("local", over(None, None, Some(32768)));
    machine.set_override("lan", over(None, Some("gemma3"), Some(16384)));
    assert_eq!(ai::resolve(local, &machine).unwrap().context_tokens, 32768);
    let lan_conn = ai::resolve(lan, &machine).unwrap();
    assert_eq!(
        (lan_conn.context_tokens, lan_conn.model.as_str()),
        (16384, "gemma3")
    );
    // 上書きしたコンテキスト長で文脈を組む（入りきらなければ拒否する）。
    machine.set_task_connection("concept_questions", Some("local"));
    let ir = scn_core::analyze(&loaded);
    let sources = ai::read_sources(&project);
    let conn = ai::task_connection(decls, &machine, questions).unwrap();
    let assembled = ai::assemble(&loaded, &ir, &sources, questions, None, conn.context_tokens);
    assert_eq!(assembled.context_tokens, 32768);
    assert_eq!(assembled.limit, ai::context_limit(32768));
    assert_eq!(assembled.problem, None);
    machine.set_override("local", over(None, None, Some(8)));
    let conn = ai::task_connection(decls, &machine, questions).unwrap();
    let assembled = ai::assemble(&loaded, &ir, &sources, questions, None, conn.context_tokens);
    assert_eq!(assembled.context_tokens, 8);
    assert!(
        assembled
            .problem
            .as_deref()
            .unwrap()
            .contains("入りきりません"),
        "{:?}",
        assembled.problem
    );
    machine.set_task_connection("concept_questions", None);
    // 0 は上書きにしない。
    machine.set_override("local", over(None, None, Some(0)));
    assert!(!machine.connections.contains_key("local"));

    let keys = MemoryKeys::default();
    let (statuses, _) = ai::connection_statuses(decls, &machine, &keys);
    let lan_status = statuses.iter().find(|s| s.name == "lan").unwrap();
    assert_eq!(lan_status.context_tokens, Some(16384));
    assert_eq!(lan_status.project_context_tokens, Some(4096));
    assert_eq!(lan_status.override_context_tokens, Some(16384));

    // 端末の設定のファイルに書いて読み直す（出力トークンの上限も。T4-10）。
    machine.set_task_connection("concept_questions", Some("lan"));
    machine.set_override(
        "lan",
        ai::Override {
            output_tokens: Some(8192),
            ..over(None, Some("gemma3"), Some(16384))
        },
    );
    let settings_dir = temp_dir("task-connection-machine");
    let path = settings_dir.join(ai::MACHINE_SETTINGS_FILE);
    ai::write_machine_settings(&path, &machine).unwrap();
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("[tasks.concept_questions]"), "{written}");
    assert!(written.contains("context_tokens = 16384"), "{written}");
    assert!(written.contains("output_tokens = 8192"), "{written}");
    assert_eq!(ai::read_machine_settings(&path), (machine, None));
    let _ = fs::remove_dir_all(&project);
    let _ = fs::remove_dir_all(&settings_dir);
}

/// 推論モデル（T4-2）：本文の初めの `<think>…</think>` を除いて読む（書き込みの途中でタグが分かれても）。
/// 進み具合では、思考中の文字を「思考内容」として通知する。
#[test]
fn thinking_removed_from_stream() {
    let mut events: Vec<String> = ["<thi", "nk>\n考え", "中</th", "ink>\n\nはい"]
        .iter()
        .map(|t| delta_event(&format!("{{\"content\":{}}}", serde_json::json!(t))))
        .collect();
    events.push(
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
            .to_owned(),
    );
    let events: Vec<&str> = events.iter().map(String::as_str).collect();
    let mock = serve(sse(&events, Duration::from_millis(5)));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let (result, received) = call_all(&conn, None, &request());
    let done = result.unwrap();
    assert_eq!(done.text, "はい");
    // 前後の空白（改行）は数えない。
    assert_eq!(done.thinking_chars, 3);
    let labels: Vec<bool> = received.iter().map(|(_, t)| *t).collect();
    assert_eq!(
        labels.get(..3),
        Some(&[true, true, true][..]),
        "{received:?}"
    );

    // 思考内容の無い応答は、そのまま（`<` で始まっても）。
    let events = [
        delta_event("{\"content\":\"<b>はい</b>\"}"),
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
            .to_owned(),
    ];
    let events: Vec<&str> = events.iter().map(String::as_str).collect();
    let mock = serve(sse(&events, Duration::ZERO));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let (result, received) = call_all(&conn, None, &request());
    let done = result.unwrap();
    assert_eq!(
        (done.text.as_str(), done.thinking_chars),
        ("<b>はい</b>", 0)
    );
    assert!(received.iter().all(|(_, t)| !t), "{received:?}");
}

/// 開きが無く `</think>` だけがある応答（テンプレートが `<think>` を足すモデル）と、`<thinking>`、まとめての応答。
#[test]
fn thinking_close_only_and_whole() {
    for (content, text, thinking) in [
        ("考えた\n</think>\n\nはい", "はい", 3),
        ("  <thinking>うーん</thinking>はい", "はい", 3),
        ("<think>閉じない", "", 4),
        // 思考を無効にしたモデルの空の思考（数えない）。
        ("<think>\n\n</think>\n\nはい", "はい", 0),
        // 閉じだけの `</thinking>`。
        ("うーん</thinking>はい", "はい", 3),
    ] {
        let body = serde_json::json!({
            "choices": [{"message": {"content": content}, "finish_reason": "stop"}]
        })
        .to_string();
        let mock = serve(json_reply("200 OK", &body));
        let conn = local(Provider::OpenaiCompatible, mock.base_url());
        let done = call(&conn, None, &request()).0.unwrap();
        assert_eq!(
            (done.text.as_str(), done.thinking_chars),
            (text, thinking),
            "{content}"
        );
    }
}

/// `reasoning_content`・`reasoning`（OpenAI 互換の拡張）は本文に入れず、思考内容として数える。
#[test]
fn reasoning_content_is_not_text() {
    let events = [
        delta_event("{\"reasoning_content\":\"考え\"}"),
        delta_event("{\"reasoning\":\"中\"}"),
        delta_event("{\"content\":\"はい\"}"),
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
            .to_owned(),
    ];
    let events: Vec<&str> = events.iter().map(String::as_str).collect();
    let mock = serve(sse(&events, Duration::ZERO));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let (result, received) = call_all(&conn, None, &request());
    let done = result.unwrap();
    assert_eq!((done.text.as_str(), done.thinking_chars), ("はい", 3));
    assert_eq!(
        received,
        [
            ("考え".to_owned(), true),
            ("中".to_owned(), true),
            ("はい".to_owned(), false)
        ]
    );
    // まとめての応答の `reasoning_content` も本文に入れない（`reasoning` と両方あっても二重に数えない）。
    let body = serde_json::json!({
        "choices": [{"message": {"content": "はい", "reasoning_content": "考えた", "reasoning": "考えた"}, "finish_reason": "stop"}]
    })
    .to_string();
    let mock = serve(json_reply("200 OK", &body));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let done = call(&conn, None, &request()).0.unwrap();
    assert_eq!((done.text.as_str(), done.thinking_chars), ("はい", 3));
}

/// 思考だけで長さの上限に達し、回答が空なら、タスクの実行では誤り（`ensure_answer`）。
#[test]
fn thinking_only_is_no_answer() {
    let events = [
        delta_event("{\"content\":\"<think>ずっと考える\"}"),
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n"
            .to_owned(),
    ];
    let events: Vec<&str> = events.iter().map(String::as_str).collect();
    let mock = serve(sse(&events, Duration::ZERO));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let done = call(&conn, None, &request()).0.unwrap();
    assert_eq!(done.text, "");
    assert_eq!(done.stop_reason.as_deref(), Some("length"));
    let error = ai::ensure_answer(&done, Some(4096)).unwrap_err();
    assert!(
        matches!(
            error,
            AiError::ThinkingOnly {
                chars: 6,
                max_tokens: Some(4096)
            }
        ),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .contains("出力トークンの上限（4096 トークン）に達し"),
        "{error}"
    );
    let error = ai::ensure_answer(&done, None).unwrap_err();
    assert!(
        error.to_string().contains("出力トークンの上限に達し"),
        "{error}"
    );
    // 回答があれば、空の答えでも考えていなければ誤りにしない。
    let ok = Completion {
        text: "はい".to_owned(),
        thinking_chars: 10,
        stop_reason: Some("length".to_owned()),
        ..Completion::default()
    };
    assert!(ai::ensure_answer(&ok, None).is_ok());
    assert!(ai::ensure_answer(&Completion::default(), None).is_ok());
}

fn schema_request() -> ChatRequest {
    ChatRequest {
        schema: ai::output_schema(ai::TaskOutput::Findings),
        ..request()
    }
}

/// 構造化出力（T4-2）：接続先で有効にし、返す形のあるタスクの依頼にだけ `response_format` を付ける（OpenAI 互換だけ）。
#[test]
fn structured_output_request() {
    let reply = || {
        json_reply(
            "200 OK",
            r#"{"choices":[{"message":{"content":"{\"findings\":[]}"},"finish_reason":"stop"}]}"#,
        )
    };
    let mock = serve(reply());
    let mut conn = local(Provider::OpenaiCompatible, mock.base_url());
    conn.structured_output = true;
    call(&conn, None, &schema_request()).0.unwrap();
    let body = mock.received().json();
    let format = &body["response_format"];
    assert_eq!(format["type"], "json_schema");
    assert_eq!(format["json_schema"]["name"], "findings");
    assert_eq!(
        format["json_schema"]["schema"]["properties"]["findings"]["type"],
        "array"
    );
    // 返す形の無い依頼（接続を試す、下書き）には付けない。
    let mock = serve(reply());
    let mut conn = local(Provider::OpenaiCompatible, mock.base_url());
    conn.structured_output = true;
    call(&conn, None, &request()).0.unwrap();
    assert!(mock.received().json().get("response_format").is_none());
    // 接続先で有効にしていなければ付けない。
    let mock = serve(reply());
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    call(&conn, None, &schema_request()).0.unwrap();
    assert!(mock.received().json().get("response_format").is_none());
    // 送信内容の見せ方にも出る。
    let mut shown = local(
        Provider::OpenaiCompatible,
        "http://localhost:1/v1".to_owned(),
    );
    shown.structured_output = true;
    assert!(ai::request_preview(&shown, &schema_request()).contains("response_format"));
    // Messages API は response_format ではなく output_config.format で構造化出力を送る（T6-03、D102）。
    let mut anthropic = local(Provider::Anthropic, "http://localhost:1/v1".to_owned());
    anthropic.structured_output = true;
    let preview = ai::request_preview(&anthropic, &schema_request());
    assert!(!preview.contains("response_format"), "{preview}");
    assert!(preview.contains("output_config"), "{preview}");
    assert!(preview.contains("json_schema"), "{preview}");
    // 返す形：指摘・提案・メモの分類案だけ。
    for output in [
        ai::TaskOutput::Findings,
        ai::TaskOutput::Diff,
        ai::TaskOutput::Ideas,
    ] {
        assert!(ai::output_schema(output).is_some(), "{output:?}");
    }
    for output in [
        ai::TaskOutput::Summary,
        ai::TaskOutput::Draft,
        ai::TaskOutput::Proposals,
    ] {
        assert!(ai::output_schema(output).is_none(), "{output:?}");
    }
}

/// 構造化出力を拒否されたら（400・422）、切るよう通知する。有効にしていなければ通知しない。
#[test]
fn structured_output_refused() {
    let refused =
        r#"{"error":{"message":"'response_format.type' must be 'json_schema' or 'text'"}}"#;
    for status in ["400 Bad Request", "422 Unprocessable Entity"] {
        let mock = serve(json_reply(status, refused));
        let mut conn = local(Provider::OpenaiCompatible, mock.base_url());
        conn.structured_output = true;
        let error = call(&conn, None, &schema_request()).0.unwrap_err();
        assert!(error.to_string().contains("構造化出力"), "{error}");
    }
    let mock = serve(json_reply("400 Bad Request", refused));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let error = call(&conn, None, &schema_request()).0.unwrap_err();
    assert!(!error.to_string().contains("構造化出力"), "{error}");
}

/// 構造化出力の決め方（T4-2・T6-03）：端末の上書き、`project.toml`、使わない（既定）の順。Anthropic API でも有効になる。
#[test]
fn structured_output_resolution() {
    let mut machine = MachineSettings::default();
    let mut local = decl("local", None, Some("http://localhost:1234/v1"), Some("m"));
    assert!(!ai::resolve(&local, &machine).unwrap().structured_output);
    local.structured_output = Some(true);
    assert!(ai::resolve(&local, &machine).unwrap().structured_output);
    machine.set_override(
        "local",
        ai::Override {
            structured_output: Some(false),
            ..ai::Override::default()
        },
    );
    assert!(!ai::resolve(&local, &machine).unwrap().structured_output);
    let mut cloud = decl("cloud", Some("anthropic"), None, Some("c"));
    cloud.structured_output = Some(true);
    assert!(ai::resolve(&cloud, &machine).unwrap().structured_output);

    let keys = MemoryKeys::default();
    let (statuses, _) = ai::connection_statuses(&[local, cloud], &machine, &keys);
    let local = statuses.iter().find(|s| s.name == "local").unwrap();
    assert_eq!(
        (
            local.structured_output,
            local.project_structured_output,
            local.override_structured_output
        ),
        (Some(false), Some(true), Some(false))
    );
    let cloud = statuses.iter().find(|s| s.name == "cloud").unwrap();
    assert_eq!(cloud.structured_output, Some(true));

    // 端末の設定のファイルに書いて読み直す（偽の上書きも残る）。
    let dir = temp_dir("structured-machine");
    let path = dir.join(ai::MACHINE_SETTINGS_FILE);
    ai::write_machine_settings(&path, &machine).unwrap();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("structured_output = false")
    );
    assert_eq!(ai::read_machine_settings(&path), (machine, None));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn list_models_reads_ids() {
    // 名前の順に、重ねずに返す（T4-23）。
    let mock = serve(json_reply(
        "200 OK",
        r#"{"object":"list","data":[{"id":"qwen3:8b","object":"model"},{"id":"gemma3:12b"},{"id":"qwen3:8b"},{"id":" "},{"name":"no-id"}]}"#,
    ));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let names = ai::list_models(&conn, Some("lm-key"), &quick()).unwrap();
    assert_eq!(names, ["gemma3:12b", "qwen3:8b"]);
    let received = mock.received();
    assert_eq!(received.line, "GET /v1/models HTTP/1.1");
    assert_eq!(received.header("authorization"), Some("Bearer lm-key"));
}

#[test]
fn list_models_supports_cloud_and_anthropic_with_guards() {
    // クラウド OpenAI 互換（キーなし・許可済み）と Messages API（キーあり）は一覧を読める（D093）。
    let mock = serve(json_reply(
        "200 OK",
        r#"{"data":[{"id":"gpt-4o"},{"id":"gpt-4o-mini"}]}"#,
    ));
    let mut cloud_openai = local(Provider::OpenaiCompatible, mock.base_url());
    cloud_openai.cloud = true;
    let names = ai::list_models(&cloud_openai, None, &quick()).unwrap();
    assert_eq!(names, ["gpt-4o", "gpt-4o-mini"]);

    let mock = serve(json_reply(
        "200 OK",
        r#"{"data":[{"id":"claude-sonnet-4-5"},{"id":"claude-haiku-4-5"}],"has_more":false}"#,
    ));
    let anthropic = local(Provider::Anthropic, mock.base_url());
    let names = ai::list_models(&anthropic, Some("ak-test"), &quick()).unwrap();
    assert_eq!(names, ["claude-haiku-4-5", "claude-sonnet-4-5"]);
    let received = mock.received();
    assert_eq!(received.line, "GET /v1/models?limit=100 HTTP/1.1");
    assert_eq!(received.header("x-api-key"), Some("ak-test"));
    assert_eq!(
        received.header("anthropic-version"),
        Some(ai::ANTHROPIC_VERSION)
    );

    // Anthropic のページング（has_more + last_id → after_id）で2ページ目も読む（D093）。
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_slot = Arc::clone(&seen_lines);
    thread::spawn(move || {
        for body in [
            r#"{"data":[{"id":"claude-sonnet-4-5"}],"has_more":true,"last_id":"claude-sonnet-4-5"}"#,
            r#"{"data":[{"id":"claude-opus-4-5"}],"has_more":false,"last_id":"claude-opus-4-5"}"#,
        ] {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let req = read_request(&mut stream);
            seen_slot.lock().unwrap().push(req.line);
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    let paged = local(Provider::Anthropic, format!("http://{addr}/v1"));
    let names = ai::list_models(&paged, Some("ak-test"), &quick()).unwrap();
    assert_eq!(names, ["claude-opus-4-5", "claude-sonnet-4-5"]);
    let lines = seen_lines.lock().unwrap().clone();
    assert_eq!(
        lines,
        [
            "GET /v1/models?limit=100 HTTP/1.1",
            "GET /v1/models?limit=100&after_id=claude-sonnet-4-5 HTTP/1.1"
        ]
    );

    // 無効化・http+キーのクラウド（OpenAI 互換・Anthropic とも）・キー無し Anthropic・Claude Code CLI は送らずに拒否する。
    let mock = serve(json_reply("200 OK", r#"{"data":[]}"#));
    let mut blocked = local(Provider::OpenaiCompatible, mock.base_url());
    blocked.cloud = true;
    blocked.allowed = false;
    assert_eq!(
        ai::list_models(&blocked, None, &quick()).unwrap_err(),
        AiError::CloudNotAllowed("test".to_owned())
    );
    let mut blocked_anthropic = local(Provider::Anthropic, mock.base_url());
    blocked_anthropic.cloud = true;
    blocked_anthropic.allowed = false;
    assert_eq!(
        ai::list_models(&blocked_anthropic, Some("ak-test"), &quick()).unwrap_err(),
        AiError::CloudNotAllowed("test".to_owned())
    );
    let mut insecure = local(Provider::OpenaiCompatible, mock.base_url());
    insecure.cloud = true;
    assert_eq!(
        ai::list_models(&insecure, Some("sk-secret"), &quick()).unwrap_err(),
        AiError::Insecure
    );
    let mut insecure_anthropic = local(Provider::Anthropic, mock.base_url());
    insecure_anthropic.cloud = true;
    assert_eq!(
        ai::list_models(&insecure_anthropic, Some("ak-secret"), &quick()).unwrap_err(),
        AiError::Insecure
    );
    let anthropic_no_key = local(Provider::Anthropic, mock.base_url());
    assert_eq!(
        ai::list_models(&anthropic_no_key, None, &quick()).unwrap_err(),
        AiError::NoKey("test".to_owned())
    );
    let mut cli = local(Provider::Anthropic, mock.base_url());
    cli.via = ai::Via::ClaudeCode;
    assert!(matches!(
        ai::list_models(&cli, Some("ak-test"), &quick()).unwrap_err(),
        AiError::Protocol(_)
    ));
    assert!(mock.try_received(Duration::from_millis(200)).is_none());
}

#[test]
fn list_models_errors() {
    // パスの無い URL で「無い」と返されたら、/v1 の通知を添える。
    let mock = serve(json_reply("404 Not Found", r#"{"error":"not found"}"#));
    let conn = local(Provider::OpenaiCompatible, format!("http://{}", mock.addr));
    let error = ai::list_models(&conn, None, &quick()).unwrap_err();
    assert!(
        matches!(&error, AiError::Http { status: 404, message } if message.contains("/v1")),
        "{error:?}"
    );

    // 認証の誤りの文にキーを含めない。
    let mock = serve(json_reply(
        "401 Unauthorized",
        r#"{"error":{"message":"bad key lm-secret"}}"#,
    ));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let error = ai::list_models(&conn, Some("lm-secret"), &quick()).unwrap_err();
    assert!(
        matches!(&error, AiError::Auth { status: 401, message } if !message.contains("lm-secret")),
        "{error:?}"
    );

    // 一覧の形でない。
    let mock = serve(json_reply("200 OK", r#"{"models":[]}"#));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let error = ai::list_models(&conn, None, &quick()).unwrap_err();
    assert!(matches!(error, AiError::Protocol(_)), "{error:?}");

    // 別の URL へ移るよう返されても、従わない。
    let target = serve(json_reply("200 OK", r#"{"data":[{"id":"x"}]}"#));
    let text = format!(
        "HTTP/1.1 302 Found\r\nLocation: {}/models\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        target.base_url()
    );
    let mock = serve(Reply::Chunks(vec![text.into_bytes()], Duration::ZERO));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let error = ai::list_models(&conn, None, &quick()).unwrap_err();
    assert!(
        matches!(error, AiError::Http { status: 302, .. }),
        "{error:?}"
    );
    assert!(target.try_received(Duration::from_millis(300)).is_none());

    // 応答が無い。
    let mock = serve(Reply::Silent(Duration::from_secs(3)));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    let started = Instant::now();
    assert_eq!(
        ai::list_models(&conn, None, &quick()).unwrap_err(),
        AiError::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn resolve_for_models_needs_no_model() {
    // model の無い接続先も、一覧を読むためには解決する（T4-23）。URL の書き方はそろえる。
    let machine = MachineSettings::default();
    let d = decl("local", None, Some("http://localhost:1234/v1/"), None);
    assert!(ai::resolve(&d, &machine).unwrap_err().contains("model"));
    let conn = ai::resolve_for_models(&d, &machine).unwrap();
    assert_eq!(conn.base_url, "http://localhost:1234/v1");
    assert_eq!(conn.model, "");
    assert!(!conn.cloud);
    // 状態の一覧も、整えた URL とローカルかどうかを返す（誤りは model が無いこと）。
    let (statuses, _) =
        ai::connection_statuses(std::slice::from_ref(&d), &machine, &MemoryKeys::default());
    let status = statuses.first().unwrap();
    assert_eq!(status.base_url.as_deref(), Some("http://localhost:1234/v1"));
    assert!(!status.cloud);
    assert!(status.problem.as_deref().unwrap().contains("model"));
    // URL を読めなければ、どちらも誤り。
    let bad = decl("local", None, Some("not a url"), None);
    assert!(ai::resolve_for_models(&bad, &machine).is_err());
}

#[test]
fn effort_is_sent_per_provider() {
    // OpenAI 互換は reasoning_effort、Messages API は output_config.effort（T4-28）。送らなければ書かない。
    let ok = r#"{"choices":[{"message":{"content":"はい"},"finish_reason":"stop"}]}"#;
    let mock = serve(json_reply("200 OK", ok));
    let mut conn = local(Provider::OpenaiCompatible, mock.base_url());
    conn.effort = Some(ai::Effort::High);
    call(&conn, None, &request()).0.unwrap();
    assert_eq!(mock.received().json()["reasoning_effort"], "high");
    let mock = serve(json_reply("200 OK", ok));
    let conn = local(Provider::OpenaiCompatible, mock.base_url());
    call(&conn, None, &request()).0.unwrap();
    assert!(mock.received().json().get("reasoning_effort").is_none());
    let mock = serve(json_reply(
        "200 OK",
        r#"{"content":[{"type":"text","text":"はい"}],"stop_reason":"end_turn"}"#,
    ));
    let conn = local(Provider::Anthropic, mock.base_url());
    call(&conn, Some("ak-test"), &request()).0.unwrap();
    let sent = mock.received().json();
    assert!(sent.get("output_config").is_none() && sent.get("thinking").is_none());

    let reply = r#"{"content":[{"type":"text","text":"はい"}],"stop_reason":"end_turn","usage":{"input_tokens":3,"output_tokens":1}}"#;
    let mock = serve(json_reply("200 OK", reply));
    let mut conn = local(Provider::Anthropic, mock.base_url());
    conn.effort = Some(ai::Effort::Low);
    call(&conn, Some("ak-test"), &request()).0.unwrap();
    let sent = mock.received().json();
    assert_eq!(sent["output_config"]["effort"], "low");
    // 思考機能も入れる（思考量を選んだときだけ）。
    assert_eq!(sent["thinking"]["type"], "adaptive");
    // 送信内容の確認にも出る。
    assert!(ai::request_preview(&conn, &request()).contains("\"effort\": \"low\""));

    // 拒否されたら、思考量を既定にするよう添える。
    let mock = serve(json_reply(
        "400 Bad Request",
        r#"{"error":{"message":"unknown field reasoning_effort"}}"#,
    ));
    let mut conn = local(Provider::OpenaiCompatible, mock.base_url());
    conn.effort = Some(ai::Effort::Medium);
    let error = call(&conn, None, &request()).0.unwrap_err();
    assert!(
        matches!(&error, AiError::Http { status: 400, message } if message.contains("思考量")),
        "{error:?}"
    );
}

#[test]
fn effort_in_machine_settings() {
    // 端末の上書きの思考量は、ほかの上書きと一緒に書き、呼び方と CLI の場所は残す（T4-28）。
    let mut machine = MachineSettings::default();
    machine.set_via("cloud", ai::Via::ClaudeCode, Some("/opt/claude"));
    machine.set_override(
        "cloud",
        ai::Override {
            effort: Some(ai::Effort::High),
            ..ai::Override::default()
        },
    );
    let d = decl("cloud", Some("anthropic"), None, Some("c"));
    let conn = ai::resolve(&d, &machine).unwrap();
    assert_eq!(conn.effort, Some(ai::Effort::High));
    assert_eq!(conn.via, ai::Via::ClaudeCode);
    let (statuses, _) =
        ai::connection_statuses(std::slice::from_ref(&d), &machine, &MemoryKeys::default());
    assert_eq!(statuses[0].effort, Some(ai::Effort::High));
    // 端末の設定のファイルに書いて読み直せる。
    let text = toml::to_string(&machine).unwrap();
    assert!(text.contains("effort = \"high\""), "{text}");
    let back: MachineSettings = toml::from_str(&text).unwrap();
    assert_eq!(back, machine);
    // 上書きをやめると、思考量も送らない。
    machine.set_override("cloud", ai::Override::default());
    assert_eq!(ai::resolve(&d, &machine).unwrap().effort, None);
}

/// 定義ファイル不要化（D093）：project.toml に [ai.*] が無くても組み込みの local と cloud が現れ、
/// モデル未設定のまま URL・キー・CLI の情報が取れる。
#[test]
fn builtin_connections_without_project_toml() {
    let machine = MachineSettings::default();
    let keys = MemoryKeys::default();
    let eff = ai::effective_decls(&[]);
    assert_eq!(
        eff.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
        ["local", "cloud"]
    );
    let (statuses, problem) = ai::connection_statuses(&[], &machine, &keys);
    assert_eq!(problem, None);
    assert_eq!(statuses.len(), 2);
    let local = statuses.iter().find(|s| s.name == "local").unwrap();
    assert!(!local.in_project && local.is_default && !local.cloud && local.allowed);
    assert_eq!(local.base_url.as_deref(), Some(ai::DEFAULT_LOCAL_BASE_URL));
    assert_eq!(
        local.endpoint.as_deref(),
        Some("openai-compatible http://localhost:11434/v1")
    );
    assert!(local.problem.as_deref().unwrap().contains("model"));

    let cloud = statuses.iter().find(|s| s.name == "cloud").unwrap();
    assert!(!cloud.in_project && !cloud.is_default && cloud.cloud && cloud.allowed);
    assert!(!cloud.confirm_before_send);
    assert!(cloud.needs_key && !cloud.has_key && cloud.cli_supported);
    assert_eq!(cloud.base_url.as_deref(), Some(ai::ANTHROPIC_BASE_URL));
    assert_eq!(
        cloud.endpoint.as_deref(),
        Some("anthropic https://api.anthropic.com/v1")
    );
    assert!(cloud.problem.as_deref().unwrap().contains("model"));
}

/// 端末での provider 上書きと、provider 変更時の安全な URL 解決（D093）。
#[test]
fn provider_override_and_safe_base_url() {
    let mut machine = MachineSettings::default();
    // 組み込み cloud（既定 anthropic）を OpenAI 互換へ上書き（URL 指定あり）。
    machine.set_override(
        "cloud",
        ai::Override {
            provider: Some(Provider::OpenaiCompatible),
            base_url: Some("https://api.openai.com/v1".to_owned()),
            model: Some("gpt-4o".to_owned()),
            ..ai::Override::default()
        },
    );
    let eff = ai::effective_decls(&[]);
    let cloud_decl = eff.iter().find(|d| d.name == "cloud").unwrap();
    let conn = ai::resolve(cloud_decl, &machine).unwrap();
    assert_eq!(conn.provider, Provider::OpenaiCompatible);
    assert_eq!(conn.base_url, "https://api.openai.com/v1");
    assert!(conn.cloud && conn.allowed);

    // URL 上書きなしで anthropic → openai-compatible に変えた場合、元の anthropic URL を誤流用せずエラーにする。
    machine.set_override(
        "cloud",
        ai::Override {
            provider: Some(Provider::OpenaiCompatible),
            model: Some("gpt-4o".to_owned()),
            ..ai::Override::default()
        },
    );
    let err = ai::resolve(cloud_decl, &machine).unwrap_err();
    assert!(err.contains("base_url"), "{err}");

    // project.toml の local（openai-compatible）を anthropic に上書きしたとき、旧プロバイダの URL・model・
    // context_tokens・output_tokens・structured_output は引き継がず、model 未設定エラー（URL は Anthropic 既定）になる。
    let mut local_decl = decl(
        "local",
        None,
        Some("http://localhost:11434/v1"),
        Some("qwen3"),
    );
    local_decl.context_tokens = Some(4096);
    local_decl.output_tokens = Some(1024);
    local_decl.structured_output = Some(true);
    machine.set_override(
        "local",
        ai::Override {
            provider: Some(Provider::Anthropic),
            ..ai::Override::default()
        },
    );
    let err = ai::resolve(&local_decl, &machine).unwrap_err();
    assert!(err.contains("model"), "{err}");
    let for_models = ai::resolve_for_models(&local_decl, &machine).unwrap();
    assert_eq!(for_models.provider, Provider::Anthropic);
    assert_eq!(for_models.base_url, ai::ANTHROPIC_BASE_URL);
    assert_eq!(for_models.context_tokens, ai::ANTHROPIC_CONTEXT_TOKENS);
    assert_eq!(for_models.output_tokens, None);
    assert!(!for_models.structured_output);
    assert!(for_models.cloud);
    // connection_statuses でも旧プロバイダの model は出さない。
    let (statuses, _) = ai::connection_statuses(
        std::slice::from_ref(&local_decl),
        &machine,
        &MemoryKeys::default(),
    );
    let st = statuses.iter().find(|s| s.name == "local").unwrap();
    assert_eq!(st.model, None);
    assert_eq!(st.base_url.as_deref(), Some(ai::ANTHROPIC_BASE_URL));
    assert_eq!(st.context_tokens, Some(ai::ANTHROPIC_CONTEXT_TOKENS));
    assert!(st.problem.as_deref().unwrap().contains("model"));

    // 新プロバイダのモデルも指定すれば解決する。
    machine.set_override(
        "local",
        ai::Override {
            provider: Some(Provider::Anthropic),
            model: Some("claude-sonnet-4-5".to_owned()),
            ..ai::Override::default()
        },
    );
    let conn = ai::resolve(&local_decl, &machine).unwrap();
    assert_eq!(conn.provider, Provider::Anthropic);
    assert_eq!(conn.base_url, ai::ANTHROPIC_BASE_URL);
    assert_eq!(conn.model, "claude-sonnet-4-5");
    assert_eq!(conn.context_tokens, ai::ANTHROPIC_CONTEXT_TOKENS);
    assert_eq!(conn.output_tokens, None);
    assert!(!conn.structured_output);
    assert!(conn.cloud);
}

/// 全タスク一括切替（active_connection）と未設定時の自動フォールバック（D093）。
#[test]
fn global_active_connection_and_auto_fallback() {
    let decls = [
        decl(
            "local",
            Some("openai-compatible"),
            Some("http://localhost:11434/v1"),
            Some("[ローカルモデル名]"),
        ),
        decl("cloud", Some("anthropic"), None, Some("[クラウドモデル名]")),
    ];
    let tasks = ai::effective_tasks(&[]);
    let cloud_task = tasks.iter().find(|t| t.id == "concept_questions").unwrap();
    let local_task = tasks.iter().find(|t| t.id == "tone_check").unwrap();
    assert_eq!(cloud_task.model.as_deref(), Some("cloud"));
    assert_eq!(local_task.model.as_deref(), Some("local"));

    let mut machine = MachineSettings::default();
    let keys = MemoryKeys::default();

    // local だけ実モデルを設定 → model: cloud のタスクも自動で local にフォールバックする。
    machine.set_override("local", over(None, Some("qwen3:8b"), None));
    let (conn, source) =
        ai::task_connection_with_keys(&decls, &machine, &keys, cloud_task).unwrap();
    assert_eq!(conn.name, "local");
    assert_eq!(source, ai::TaskConnectionSource::Fallback);
    // local 指定タスクはそのまま Task。
    let (conn, source) =
        ai::task_connection_with_keys(&decls, &machine, &keys, local_task).unwrap();
    assert_eq!(conn.name, "local");
    assert_eq!(source, ai::TaskConnectionSource::Task);

    // cloud に実モデルがあってもキーが無い間は local へフォールバック。キーを入れると本来の cloud に戻る。
    machine.set_override("cloud", over(None, Some("claude-sonnet-4-5"), None));
    let (conn, source) =
        ai::task_connection_with_keys(&decls, &machine, &keys, cloud_task).unwrap();
    assert_eq!(conn.name, "local");
    assert_eq!(source, ai::TaskConnectionSource::Fallback);

    keys.set("anthropic https://api.anthropic.com/v1", "ak-test")
        .unwrap();
    let (conn, source) =
        ai::task_connection_with_keys(&decls, &machine, &keys, cloud_task).unwrap();
    assert_eq!(conn.name, "cloud");
    assert_eq!(source, ai::TaskConnectionSource::Task);

    // local が未設定（プレースホルダ）で cloud だけ使えるときは、local タスクも自動で cloud へフォールバック。
    machine.set_override("local", ai::Override::default());
    let (conn, source) =
        ai::task_connection_with_keys(&decls, &machine, &keys, local_task).unwrap();
    assert_eq!(conn.name, "cloud");
    assert_eq!(source, ai::TaskConnectionSource::Fallback);

    // 全タスク一括で local を明示指定したら、仮モデル名のままでは暗黙フォールバックせず仮モデル名エラーにする。
    machine.set_active_connection(Some("local"));
    let err = ai::task_connection_with_keys(&decls, &machine, &keys, cloud_task).unwrap_err();
    assert!(err.contains("[ローカルモデル名]"), "{err}");
    // local に実モデルを入れれば Global として local を使う。
    machine.set_override("local", over(None, Some("qwen3:8b"), None));
    let (conn, source) =
        ai::task_connection_with_keys(&decls, &machine, &keys, cloud_task).unwrap();
    assert_eq!(conn.name, "local");
    assert_eq!(source, ai::TaskConnectionSource::Global);
    // local にモデルが無い（空）場合はエラー（勝手に cloud へ送らない）。
    machine.set_override("local", ai::Override::default());
    let empty_decls: &[AiConnectionDecl] = &[];
    let ready = ai::ready_connections(empty_decls, &machine, Some(&keys));
    let (res, source) = ai::task_connection_resolved(empty_decls, &machine, &ready, cloud_task);
    assert!(res.is_err());
    assert_eq!(source, Some(ai::TaskConnectionSource::Global));

    // タスク個別の上書きは一括設定より優先され、別の一括設定へ切り替えても個別上書きは消えない。
    machine.set_override("local", over(None, Some("qwen3:8b"), None));
    machine.set_task_connection("concept_questions", Some("cloud"));
    machine.set_task_connection("tone_check", Some("local"));
    let (conn, source) =
        ai::task_connection_with_keys(&decls, &machine, &keys, cloud_task).unwrap();
    assert_eq!(conn.name, "cloud");
    assert_eq!(source, ai::TaskConnectionSource::Machine);
    machine.set_active_connection(Some("local"));
    assert!(machine.tasks.contains_key("tone_check"));
    assert!(machine.tasks.contains_key("concept_questions"));
    // 一括を cloud に変えても tone_check の個別 local 指定は生き続ける。
    machine.set_active_connection(Some("cloud"));
    let (conn, source) =
        ai::task_connection_with_keys(&decls, &machine, &keys, local_task).unwrap();
    assert_eq!(conn.name, "local");
    assert_eq!(source, ai::TaskConnectionSource::Machine);
    machine.set_active_connection(Some("local"));
    machine.clear_task_connections();
    assert!(machine.tasks.is_empty());

    // ai.toml の往復（active_connection・provider・cloud.blocked・cloud.confirm_before_send）と旧形式の読み込み。
    machine.set_cloud_confirm(true);
    machine.set_cloud_allowed("anthropic https://api.anthropic.com/v1", false);
    machine.set_override(
        "cloud",
        ai::Override {
            provider: Some(Provider::OpenaiCompatible),
            base_url: Some("https://api.openai.com/v1".to_owned()),
            model: Some("gpt-4o".to_owned()),
            ..ai::Override::default()
        },
    );
    let dir = temp_dir("d093-machine");
    let path = dir.join(ai::MACHINE_SETTINGS_FILE);
    ai::write_machine_settings(&path, &machine).unwrap();
    let written = fs::read_to_string(&path).unwrap();
    assert!(
        written.contains("active_connection = \"local\""),
        "{written}"
    );
    assert!(written.contains("confirm_before_send = true"), "{written}");
    assert!(
        written.contains("provider = \"openai-compatible\""),
        "{written}"
    );
    assert_eq!(ai::read_machine_settings(&path), (machine, None));

    // 旧形式の [cloud] allowed = [...] を読んでもエラーにならない。
    fs::write(
        &path,
        "[cloud]\nallowed = [\"anthropic https://api.anthropic.com/v1\"]\n",
    )
    .unwrap();
    let (legacy, problem) = ai::read_machine_settings(&path);
    assert_eq!(problem, None);
    assert!(
        ai::resolve(&decl("cloud", Some("anthropic"), None, Some("c")), &legacy)
            .unwrap()
            .allowed
    );
    assert!(!legacy.cloud.confirm_before_send);
    let _ = fs::remove_dir_all(&dir);
}

/// 組み込み31タスクの自動補完（D093・D095・D096・D098・D103・D105）：ai/*.yaml が空でも全タスクが使え、作品側の定義があればそちらを優先する。
#[test]
fn builtin_tasks_auto_filled_without_ai_yaml() {
    let all = ai::effective_tasks(&[]);
    assert_eq!(all.len(), 31);
    assert!(all.iter().all(|t| t.prompt.is_some()));
    let ids: Vec<&str> = all.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "acting_notes",
            "branch_ideas",
            "character_candidates",
            "character_dialogue",
            "character_dialogue_reflect",
            "character_from_answers",
            "character_impact_scan",
            "character_overhaul",
            "character_questions",
            "concept_questions",
            "continue_scene",
            "draft_chapter",
            "draft_concept",
            "draft_entries",
            "draft_plot",
            "draft_stub",
            "finding_fix_scene",
            "idea_brainstorm",
            "idea_sort",
            "impact_fix_scene",
            "plot_alternatives",
            "plot_review",
            "plot_sync",
            "rephrase",
            "route_skeleton",
            "scene_summary",
            "setting_check",
            "thin_branches",
            "tone_check",
            "translate_scene",
            "wording_check",
        ]
    );
    // 作品側にカスタムの tone_check があればそれを優先しつつ残りも補完される。
    let custom = ai::parse_task(
        "tone_check",
        "ai/tone_check.yaml",
        &yaml_serde::from_str("name: カスタム口調\nmodel: cloud\ncontext: [scene]\nprompt: 独自\n")
            .unwrap(),
    )
    .0;
    let merged = ai::effective_tasks(&[custom]);
    assert_eq!(merged.len(), all.len());
    let tone = merged.iter().find(|t| t.id == "tone_check").unwrap();
    assert_eq!(tone.name, "カスタム口調");
    assert_eq!(tone.prompt.as_deref(), Some("独自"));
}

/// キーチェーン失敗を模擬し、問い合わせ先を記録する KeyStore（回帰テスト用）。
#[derive(Default)]
struct FailingKeys {
    queried: Mutex<Vec<String>>,
}

impl KeyStore for FailingKeys {
    fn get(&self, endpoint: &str) -> Result<Option<String>, ai::KeyError> {
        self.queried.lock().unwrap().push(endpoint.to_owned());
        Err(ai::KeyError::new("キーチェーンがロックされています"))
    }

    fn set(&self, _endpoint: &str, _key: &str) -> Result<(), ai::KeyError> {
        Err(ai::KeyError::new("locked"))
    }

    fn delete(&self, _endpoint: &str) -> Result<(), ai::KeyError> {
        Err(ai::KeyError::new("locked"))
    }
}

/// tri-review 回帰テスト：破損した ai/*.yaml と [ai.<名前>] を組み込みで通知なしに置き換えない。
#[test]
fn broken_project_ai_files_are_not_masked_by_builtins() {
    let dir = temp_dir("broken-ai");
    fs::write(
        dir.join("project.toml"),
        "format_version = 0\n\n[ai.cloud]\nprovider = 123\n\n[ai.local]\nbase_url = \"http://localhost:11434/v1\"\nmodel = \"qwen3\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("ai")).unwrap();
    // 壊れた YAML とマッピングでない YAML。
    fs::write(dir.join("ai/tone_check.yaml"), "name: [壊れた\n").unwrap();
    fs::write(dir.join("ai/concept_questions.yaml"), "- not-a-mapping\n").unwrap();
    let project = load_project(&dir).unwrap();
    assert!(project.settings.broken_ai.contains(&"cloud".to_owned()));
    assert!(project.broken_ai_tasks.contains(&"tone_check".to_owned()));
    assert!(
        project
            .broken_ai_tasks
            .contains(&"concept_questions".to_owned())
    );
    // 破損した組み込みタスクは effective_tasks_for で復活させない。
    let eff_tasks = ai::effective_tasks_for(&project);
    assert!(!eff_tasks.iter().any(|t| t.id == "tone_check"));
    assert!(!eff_tasks.iter().any(|t| t.id == "concept_questions"));
    assert!(eff_tasks.iter().any(|t| t.id == "setting_check"));
    // 破損した [ai.cloud] は effective_decls_for で組み込みにすり替えず、状態一覧では誤りとして見せる。
    let eff_decls = ai::effective_decls_for(&project.settings);
    assert!(!eff_decls.iter().any(|d| d.name == "cloud"));
    let machine = MachineSettings::default();
    let (statuses, _) =
        ai::connection_statuses_for(&project.settings, &machine, &MemoryKeys::default());
    let cloud_st = statuses.iter().find(|s| s.name == "cloud").unwrap();
    assert!(cloud_st.in_project);
    assert!(cloud_st.endpoint.is_none());
    assert!(
        cloud_st.problem.as_deref().unwrap().contains("誤り"),
        "{:?}",
        cloud_st.problem
    );
    // model: cloud を指すタスクも、破損した [ai.cloud] から通知なしに local へフォールバックせずエラーを返す。
    let cloud_task = eff_tasks.iter().find(|t| t.id == "draft_plot").unwrap();
    assert_eq!(cloud_task.model.as_deref(), Some("cloud"));
    let err = ai::task_connection_for(
        &project.settings,
        &machine,
        &MemoryKeys::default(),
        cloud_task,
    )
    .unwrap_err();
    assert!(err.contains("[ai.cloud]"), "{err}");
    let _ = fs::remove_dir_all(&dir);
}

/// tri-review 回帰テスト：自動フォールバック境界（未知名・不正 URL・キーチェーン失敗・ブロック済みクラウド・カスタム既定接続先・空白設定）。
#[test]
fn fallback_and_default_connection_safety_boundaries() {
    let tasks = ai::effective_tasks(&[]);
    let cloud_task = tasks.iter().find(|t| t.id == "concept_questions").unwrap();
    let local_task = tasks.iter().find(|t| t.id == "tone_check").unwrap();

    // 1. 作品が [ai.lmstudio] のみ宣言しているときは、組み込み local ではなく lmstudio が既定になる。
    let lmstudio_only = [decl(
        "lmstudio",
        Some("openai-compatible"),
        Some("http://127.0.0.1:1234/v1"),
        Some("qwen3-14b"),
    )];
    let machine = MachineSettings::default();
    let (statuses, _) = ai::connection_statuses(&lmstudio_only, &machine, &MemoryKeys::default());
    assert!(
        statuses
            .iter()
            .find(|s| s.name == "lmstudio")
            .unwrap()
            .is_default
    );
    assert!(
        !statuses
            .iter()
            .find(|s| s.name == "local")
            .unwrap()
            .is_default
    );
    let untargeted = ai::parse_task(
        "custom",
        "ai/custom.yaml",
        &yaml_serde::from_str("name: 既定\ncontext: [concept]\nprompt: p\n").unwrap(),
    )
    .0;
    let (conn, source) = ai::task_connection_with_keys(
        &lmstudio_only,
        &machine,
        &MemoryKeys::default(),
        &untargeted,
    )
    .unwrap();
    assert_eq!(conn.name, "lmstudio");
    assert_eq!(source, ai::TaskConnectionSource::Default);

    // 2. タスクが未知の接続先名（lan-private）を指すときは、通知なしに local へフォールバックせずエラーにする。
    let unknown_task = ai::parse_task(
        "private",
        "ai/private.yaml",
        &yaml_serde::from_str("name: 秘密\nmodel: lan-private\ncontext: [concept]\nprompt: p\n")
            .unwrap(),
    )
    .0;
    let err = ai::task_connection_with_keys(
        &lmstudio_only,
        &machine,
        &MemoryKeys::default(),
        &unknown_task,
    )
    .unwrap_err();
    assert!(err.contains("lan-private"), "{err}");

    // 3. キーチェーン読取エラー時は「キーなし」と混同せずフォールバックしない。
    // 一方、明示的なローカル接続先解決時はキーチェーンに触れない。
    let both = [
        decl(
            "local",
            None,
            Some("http://localhost:11434/v1"),
            Some("qwen3"),
        ),
        decl("cloud", Some("anthropic"), None, Some("claude-sonnet-4-5")),
    ];
    let failing = FailingKeys::default();
    let err = ai::task_connection_with_keys(&both, &machine, &failing, cloud_task).unwrap_err();
    assert!(err.contains("キーチェーン"), "{err}");
    let failing_local = FailingKeys::default();
    let mut local_global = MachineSettings::default();
    local_global.set_active_connection(Some("local"));
    let (conn, source) =
        ai::task_connection_with_keys(&both, &local_global, &failing_local, cloud_task).unwrap();
    assert_eq!(
        (conn.name.as_str(), source),
        ("local", ai::TaskConnectionSource::Global)
    );
    assert!(failing_local.queried.lock().unwrap().is_empty());
    // Claude Code 経由の cloud は connection_statuses でキーチェーンへ問い合わせない。
    let failing_cli = FailingKeys::default();
    let mut cli_machine = MachineSettings::default();
    cli_machine.set_via("cloud", ai::Via::ClaudeCode, None);
    let _ = ai::connection_statuses(&[both[1].clone()], &cli_machine, &failing_cli);
    assert!(
        !failing_cli
            .queried
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("anthropic ")),
        "{:?}",
        failing_cli.queried.lock().unwrap()
    );

    // 4. ブロックしたクラウドから別のクラウドへ勝手にフォールバックせず、ローカルのみ候補にする。
    let two_clouds = [
        decl("cloud", Some("anthropic"), None, Some("claude-sonnet-4-5")),
        decl(
            "openai",
            Some("openai-compatible"),
            Some("https://api.openai.com/v1"),
            Some("gpt-4o"),
        ),
    ];
    let mut blocked = MachineSettings::default();
    blocked.set_cloud_allowed("anthropic https://api.anthropic.com/v1", false);
    let keys = MemoryKeys::default();
    keys.set("anthropic https://api.anthropic.com/v1", "ak-test")
        .unwrap();
    // ローカルが未設定なら、別のクラウド（openai）へは逃げずにブロックされた cloud のまま返る（送信時に CloudNotAllowed）。
    let (conn, source) =
        ai::task_connection_with_keys(&two_clouds, &blocked, &keys, cloud_task).unwrap();
    assert_eq!(
        (conn.name.as_str(), conn.allowed, source),
        ("cloud", false, ai::TaskConnectionSource::Task)
    );
    // ローカルが設定されていれば、ブロックされたクラウドからローカルへフォールバックする。
    blocked.set_override("local", over(None, Some("qwen3"), None));
    let (conn, source) =
        ai::task_connection_with_keys(&two_clouds, &blocked, &keys, cloud_task).unwrap();
    assert_eq!(
        (conn.name.as_str(), source),
        ("local", ai::TaskConnectionSource::Fallback)
    );

    // 5. 全接続先が仮モデル名（プレースホルダ）のままなら、フォールバックが尽きても仮モデル名の実行を拒否する。
    let placeholders = [
        decl(
            "local",
            None,
            Some("http://localhost:11434/v1"),
            Some("[ローカルモデル名]"),
        ),
        decl("cloud", Some("anthropic"), None, Some("[クラウドモデル名]")),
    ];
    let err = ai::task_connection_with_keys(
        &placeholders,
        &MachineSettings::default(),
        &MemoryKeys::default(),
        local_task,
    )
    .unwrap_err();
    assert!(err.contains("[ローカルモデル名]"), "{err}");

    // 6. ai.toml に空白だけの active_connection / [tasks.*] model が手書きされていても無視される。
    let dir = temp_dir("whitespace-ai-toml");
    let path = dir.join(ai::MACHINE_SETTINGS_FILE);
    fs::write(
        &path,
        "active_connection = \"   \"\n[tasks.tone_check]\nmodel = \"  \"\n",
    )
    .unwrap();
    let (parsed, problem) = ai::read_machine_settings(&path);
    assert_eq!(problem, None);
    assert_eq!(parsed.active_connection(), None);
    assert_eq!(parsed.task_connection_override("tone_check"), None);
    assert_eq!(parsed.task_override_count(), 0);
    let (conn, source) = ai::task_connection_with_keys(&both, &parsed, &keys, local_task).unwrap();
    assert_eq!(
        (conn.name.as_str(), source),
        ("local", ai::TaskConnectionSource::Task)
    );
    let _ = fs::remove_dir_all(&dir);
}
