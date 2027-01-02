//! Phase 6 Wave 0（T6-01〜T6-04、D102）の結合テスト：
//! - T6-01：固定プレフィックス構成・自動 Compact フォールバック・Anthropic `cache_control`・OpenAI `prompt_cache_key` ガード
//! - T6-02：Anthropic/OpenAI SSE・非ストリームのキャッシュトークン統一取得・空 `usage: {}` 防御・自律の課金相当トークン上限判定
//! - T6-03：全 11 種 JSON スキーマの strict/Anthropic 再帰不変条件・統一 HTTP 400/422 降格状態機械・`entries` 互換・重複例示整理・`</think>` 保護
//! - T6-04：JSON パース失敗時の 1 回軽量自動修復リトライ・fail-closed（空配列化拒否）・非発動条件・自律の安全境界

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use scn_ai::{
    self as ai, AiError, AiTask, AssembleOptions, AutoEvent, AutoHost, AutoStages, CallOptions,
    ChatMessage, ChatRequest, Completion, Connection, ContextSources, DiffScope, Effort,
    EntryTarget, PrefixMode, Provider, RepairPolicy, Role, RunOptions, TaskOutput, TokenBudget,
    Usage, Via,
};
use scn_lang::line_id::LineIdGenerator;
use scn_lang::{Project, analyze, load_project};
use scn_workspace::workspace::Workspace;
use serde_json::{Value, json};

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("scn-wave0-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn houkago_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago")
}

fn quick() -> CallOptions {
    CallOptions {
        connect_timeout: Duration::from_secs(2),
        idle_timeout: Duration::from_secs(5),
    }
}

fn local_conn(provider: Provider, base_url: String) -> Connection {
    Connection {
        name: "local".to_owned(),
        provider,
        endpoint: format!("{} {base_url}", provider.name()),
        base_url,
        model: "test-model".to_owned(),
        cloud: false,
        allowed: true,
        confirm_before_send: false,
        context_tokens: 32_768,
        output_tokens: None,
        structured_output: false,
        effort: None,
        via: Via::Api,
        cli: None,
    }
}

enum MockReply {
    Http {
        status: &'static str,
        content_type: &'static str,
        body: String,
    },
    DropConnection,
}

impl MockReply {
    fn json(status: &'static str, body: Value) -> Self {
        Self::Http {
            status,
            content_type: "application/json",
            body: body.to_string(),
        }
    }

    fn sse(body: impl Into<String>) -> Self {
        Self::Http {
            status: "200 OK",
            content_type: "text/event-stream",
            body: body.into(),
        }
    }
}

struct MultiMock {
    base_url: String,
    received: Arc<Mutex<Vec<Value>>>,
}

impl MultiMock {
    fn start(replies: Vec<MockReply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let received = Arc::new(Mutex::new(Vec::new()));
        let slot = Arc::clone(&received);
        let mut queue = VecDeque::from(replies);
        thread::spawn(move || {
            while let Some(reply) = queue.pop_front() {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut buf = vec![0u8; length];
                if length > 0 {
                    let _ = reader.read_exact(&mut buf);
                }
                if let Ok(json) = serde_json::from_slice::<Value>(&buf) {
                    slot.lock().unwrap().push(json);
                }
                match reply {
                    MockReply::Http {
                        status,
                        content_type,
                        body,
                    } => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.flush();
                    }
                    MockReply::DropConnection => {
                        drop(stream);
                    }
                }
            }
        });
        Self {
            base_url: format!("http://{addr}/v1"),
            received,
        }
    }

    fn requests(&self) -> Vec<Value> {
        self.received.lock().unwrap().clone()
    }
}

fn openai_ok(content: &str, prompt: u64, completion: u64) -> MockReply {
    MockReply::json(
        "200 OK",
        json!({
            "choices": [{"message": {"content": content}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": prompt, "completion_tokens": completion}
        }),
    )
}

fn openai_ok_cached(content: &str, prompt: u64, cached: u64, completion: u64) -> MockReply {
    MockReply::json(
        "200 OK",
        json!({
            "choices": [{"message": {"content": content}, "finish_reason": "stop"}],
            "usage": {
                "prompt_tokens": prompt,
                "completion_tokens": completion,
                "prompt_tokens_details": {"cached_tokens": cached}
            }
        }),
    )
}

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_all(&src_path, &dst_path);
        } else {
            fs::copy(&src_path, &dst_path).unwrap();
        }
    }
}

struct TestAutoHost {
    root: PathBuf,
    ws: Workspace,
    conn: Connection,
    task: String,
    generator: LineIdGenerator,
    events: Vec<AutoEvent>,
    cancel: bool,
    cancel_on_write_step: bool,
    cancel_after_calls: Option<usize>,
    calls: usize,
}

impl TestAutoHost {
    fn new(root: &Path, conn: Connection, task: &str) -> Self {
        Self {
            root: root.to_owned(),
            ws: Workspace::open(root).unwrap(),
            conn,
            task: task.to_owned(),
            generator: LineIdGenerator::with_seed(7),
            events: Vec::new(),
            cancel: false,
            cancel_on_write_step: false,
            cancel_after_calls: None,
            calls: 0,
        }
    }
}

impl AutoHost for TestAutoHost {
    fn project(&mut self) -> Result<Project, String> {
        Ok(self.ws.project().clone())
    }
    fn sources(&mut self) -> ContextSources {
        ai::read_sources(&self.root)
    }
    fn connection(&mut self, _task: &AiTask) -> Result<(Connection, Option<String>), String> {
        Ok((self.conn.clone(), None))
    }
    fn complete(
        &mut self,
        conn: &Connection,
        key: Option<&str>,
        request: &ChatRequest,
    ) -> Result<Completion, AiError> {
        let mut ignored = None;
        self.complete_observing_usage(conn, key, request, &mut ignored)
    }
    fn complete_observing_usage(
        &mut self,
        conn: &Connection,
        key: Option<&str>,
        request: &ChatRequest,
        observed_usage: &mut Option<Usage>,
    ) -> Result<Completion, AiError> {
        self.calls += 1;
        let res = ai::complete_observing_usage(
            conn,
            key,
            request,
            &quick(),
            &AtomicBool::new(false),
            &mut |_| {},
            observed_usage,
        );
        if self.cancel_after_calls.is_some_and(|n| self.calls >= n) {
            self.cancel = true;
        }
        res
    }
    fn write(&mut self, file: &str, scene: &str, body: &[String]) -> Result<Vec<String>, String> {
        let disk = fs::read_to_string(self.root.join(file)).ok();
        let written = self
            .ws
            .write_draft(
                file,
                scene,
                body,
                &self.task,
                "test-model",
                disk.as_deref(),
                &mut self.generator,
            )
            .map_err(|e| e.to_string())?;
        match written.refused {
            Some(why) => Err(why),
            None => Ok(written.ids),
        }
    }
    fn write_concept(
        &mut self,
        draft: &ai::ConceptDraft,
        task: &str,
        model: &str,
    ) -> Result<scn_workspace::workspace::FieldsWritten, String> {
        self.ws
            .write_concept_draft(draft, task, model)
            .map_err(|e| e.to_string())
    }
    fn write_entries(
        &mut self,
        draft: &ai::EntriesDraft,
        task: &str,
        model: &str,
    ) -> Result<scn_workspace::workspace::EntriesWritten, String> {
        self.ws
            .write_entries_draft(draft, task, model, None)
            .map_err(|e| e.to_string())
    }
    fn preview_concept(
        &mut self,
        draft: &ai::ConceptDraft,
    ) -> Result<scn_workspace::workspace::FieldsWritten, String> {
        self.ws
            .preview_concept_draft(draft)
            .map_err(|e| e.to_string())
    }
    fn preview_entries(
        &mut self,
        draft: &ai::EntriesDraft,
    ) -> Result<
        (
            scn_workspace::workspace::EntriesWritten,
            Vec<ai::EntryDraft>,
        ),
        String,
    > {
        self.ws
            .preview_entries_draft(draft, None)
            .map_err(|e| e.to_string())
    }
    fn event(&mut self, event: AutoEvent) {
        if self.cancel_on_write_step && matches!(event, AutoEvent::Step { step: "write", .. }) {
            self.cancel = true;
        }
        self.events.push(event);
    }
    fn cancelled(&self) -> bool {
        self.cancel
    }
}

// ---- T6-01: 固定プレフィックス構成・自動フォールバック・キャッシュ制御 ----

#[test]
fn t6_01_fixed_prefix_cross_scene_stability_and_fallback() {
    let root = houkago_root();
    let project = load_project(&root).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&root);
    let task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "setting_check")
            .unwrap(),
    );
    let scene_a = &ir.scenes[0].id;
    let scene_b = &ir.scenes[1].id;
    assert_ne!(scene_a, scene_b);

    let budget = TokenBudget {
        context_tokens: 200_000,
        output_tokens: None,
    };
    assert!(ai::can_use_fixed_prefix(
        &project, &ir, &sources, task, budget
    ));
    let fixed_opts = AssembleOptions {
        prefix_mode: PrefixMode::FixedPrefix,
        structured: true,
        cache_prefix: true,
    };
    let a = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        task,
        Some(scene_a),
        budget,
        fixed_opts,
    );
    let b = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        task,
        Some(scene_b),
        budget,
        fixed_opts,
    );
    assert!(a.problem.is_none(), "{:?}", a.problem);
    assert!(b.problem.is_none(), "{:?}", b.problem);
    assert!(a.fixed_prefix);
    assert!(b.fixed_prefix);
    assert_eq!(a.system, b.system);
    let bp_a = a.stable_prefix_bytes.expect("static prefix breakpoint");
    let bp_b = b.stable_prefix_bytes.expect("static prefix breakpoint");
    assert_eq!(bp_a, bp_b);
    assert_eq!(&a.user[..bp_a], &b.user[..bp_b]);
    // 動的サフィックス（対象シーン）はブレークポイントより後ろにある。
    assert_ne!(&a.user[bp_a..], &b.user[bp_b..]);
    assert!(a.user[bp_a..].contains(scene_a));
    assert!(b.user[bp_b..].contains(scene_b));

    // 単発既定（Compact）は fixed_prefix == false で、シーン依存の characters/terms を静的プレフィックスへ入れない。
    let compact_a = ai::assemble(&project, &ir, &sources, task, Some(scene_a), budget);
    let compact_b = ai::assemble(&project, &ir, &sources, task, Some(scene_b), budget);
    assert!(!compact_a.fixed_prefix);
    assert!(
        compact_a.stable_prefix_bytes.is_none(),
        "Compact setting_check has only scene-varying characters/terms"
    );
    assert_eq!(compact_a.stable_prefix_bytes, compact_b.stable_prefix_bytes);
    // 単発 Compact では静的節が 1,024 トークンを超えても Anthropic cache_breakpoint を付与しない（1.25x 割増回避）。
    let concept_task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "draft_concept")
            .unwrap(),
    );
    let mut big_sources = sources.clone();
    big_sources.concept = Some("あ".repeat(1_500));
    let single_compact = ai::assemble(&project, &ir, &big_sources, concept_task, None, budget);
    assert!(single_compact.stable_prefix_bytes.is_some());
    assert!(
        ai::chat_request(concept_task, &single_compact)
            .cache_breakpoint
            .is_none()
    );
    let batch_compact = ai::assemble_with_options(
        &project,
        &ir,
        &big_sources,
        concept_task,
        None,
        budget,
        AssembleOptions {
            prefix_mode: PrefixMode::Compact,
            structured: false,
            cache_prefix: true,
        },
    );
    assert!(
        ai::chat_request(concept_task, &batch_compact)
            .cache_breakpoint
            .is_some()
    );

    // 狭い予算（静的節が削られる場合）は FixedPrefix が自動で Compact へフォールバックする。
    let tight = TokenBudget {
        context_tokens: 1_200,
        output_tokens: Some(400),
    };
    assert!(!ai::can_use_fixed_prefix(
        &project, &ir, &sources, task, tight
    ));
    let fallback = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        task,
        Some(scene_a),
        tight,
        fixed_opts,
    );
    assert!(!fallback.fixed_prefix);

    // 静的節が 0 件のタスクでは stable_prefix_bytes == None。
    let mut scene_only = task.clone();
    scene_only.context = vec![ai::ContextItem::Scene];
    let no_static = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        &scene_only,
        Some(scene_a),
        budget,
        fixed_opts,
    );
    assert!(no_static.stable_prefix_bytes.is_none());

    // target_entry 除外が働くタスクでは characters/terms を静的プレフィックスへ入れない。
    let char_entry = project
        .bible
        .entries
        .iter()
        .find(|e| e.type_id == "character")
        .unwrap();
    let mut dev_task = ai::effective_tasks_for(&project)
        .into_iter()
        .find(|t| {
            t.context.contains(&ai::ContextItem::TargetEntry)
                && t.context
                    .iter()
                    .any(|c| matches!(c, ai::ContextItem::Characters { .. }))
        })
        .unwrap();
    dev_task.target_entry = Some(EntryTarget {
        path: char_entry.path.clone(),
        partner: None,
        extra: Vec::new(),
    });
    let dev_assembled = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        &dev_task,
        None,
        budget,
        AssembleOptions::default(),
    );
    let dev_bp = dev_assembled
        .stable_prefix_bytes
        .expect("character_deepen has static concept/style prefix before characters");
    assert!(
        !dev_assembled.user[..dev_bp].contains("## キャラクター"),
        "characters with target_entry exclusion must stay outside stable prefix"
    );
    assert!(
        dev_assembled.user[dev_bp..].contains("## キャラクター"),
        "excluded characters section must appear after stable prefix"
    );

    // impact_scope 単独タスク（対象エントリに関連エントリが無い hairpin.md 等）でも対象エントリを静的プレフィックスへ漏らさない。
    let hairpin = project
        .bible
        .entries
        .iter()
        .find(|e| e.path.ends_with("hairpin.md"))
        .unwrap();
    let mut impact_only = dev_task.clone();
    impact_only.context = vec![
        ai::ContextItem::Characters { fields: None },
        ai::ContextItem::Terms,
        ai::ContextItem::ImpactScope,
    ];
    impact_only.target_entry = Some(EntryTarget {
        path: hairpin.path.clone(),
        partner: None,
        extra: Vec::new(),
    });
    let impact_asm = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        &impact_only,
        None,
        budget,
        AssembleOptions::default(),
    );
    assert!(
        impact_asm.stable_prefix_bytes.is_none(),
        "impact_scope-only task must not place characters/terms in stable prefix"
    );

    // draft_entries の missing_entries は動的サフィックス側（ブレークポイント後）に置かれる。
    let entries_task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "draft_entries")
            .unwrap(),
    );
    let entries_asm = ai::assemble(&project, &ir, &sources, entries_task, None, budget);
    let entries_bp = entries_asm
        .stable_prefix_bytes
        .expect("draft_entries has static prefix");
    assert!(!entries_asm.user[..entries_bp].contains("## 不足している設定"));
    assert!(entries_asm.user[entries_bp..].contains("## 不足している設定"));

    // plot_alternatives の plot_order は動的サフィックス側（ブレークポイント後）に置かれる。
    let plot_alt = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "plot_alternatives")
            .unwrap(),
    );
    let plot_alt_asm = ai::assemble(&project, &ir, &sources, plot_alt, None, budget);
    let plot_alt_bp = plot_alt_asm
        .stable_prefix_bytes
        .expect("plot_alternatives has static prefix");
    assert!(!plot_alt_asm.user[..plot_alt_bp].contains("## プロットの並び"));
    assert!(plot_alt_asm.user[plot_alt_bp..].contains("## プロットの並び"));

    // FixedPrefix が Compact より動的節（previous_summaries）を多く削る予算では Compact へ安全フォールバックする。
    let dir_fb = temp_dir("fixed-prefix-dynamic-trim-fallback");
    copy_dir_all(&houkago_root(), &dir_fb);
    for idx in 0..8 {
        let extra = format!(
            "---\nid: extra_{idx}\nname: 追加人物{idx}\nfirst_person: わたし\n---\n{}\n",
            "設定の長い補足説明テキスト。".repeat(30)
        );
        fs::write(
            dir_fb.join(format!("bible/entries/character/extra_{idx}.md")),
            extra,
        )
        .unwrap();
    }
    let fb_proj = load_project(&dir_fb).unwrap();
    let fb_ir = analyze(&fb_proj);
    let fb_sources = ai::read_sources(&dir_fb);
    let fb_task = &ai::AiTask::from(
        fb_proj
            .ai_tasks
            .iter()
            .find(|t| t.id == "setting_check")
            .unwrap(),
    );
    let fb_scene = "s012"; // previous_summaries あり・登場キャラは少数
    let compact_full = ai::assemble_with_options(
        &fb_proj,
        &fb_ir,
        &fb_sources,
        fb_task,
        Some(fb_scene),
        TokenBudget {
            context_tokens: 200_000,
            output_tokens: Some(4_096),
        },
        AssembleOptions::default(),
    );
    assert!(
        compact_full
            .sections
            .iter()
            .any(|s| s.item == "previous_summaries"),
        "setting_check on s012 should include previous_summaries"
    );
    // Compact の全量（previous_summaries 含む）は収まるが、全キャラ入りの FixedPrefix では previous_summaries が押し出される上限。
    let tight_limit = compact_full.tokens + 32;
    let tight_budget = TokenBudget {
        context_tokens: tight_limit + 512,
        output_tokens: Some(512),
    };
    let compact_tight = ai::assemble_with_options(
        &fb_proj,
        &fb_ir,
        &fb_sources,
        fb_task,
        Some(fb_scene),
        tight_budget,
        AssembleOptions::default(),
    );
    assert!(
        compact_tight
            .sections
            .iter()
            .any(|s| s.item == "previous_summaries")
    );
    let fallback_asm = ai::assemble_with_options(
        &fb_proj,
        &fb_ir,
        &fb_sources,
        fb_task,
        Some(fb_scene),
        tight_budget,
        AssembleOptions {
            prefix_mode: PrefixMode::FixedPrefix,
            ..AssembleOptions::default()
        },
    );
    assert!(
        !fallback_asm.fixed_prefix,
        "must fall back to Compact when FixedPrefix trims dynamic previous_summaries"
    );
    assert!(
        fallback_asm
            .sections
            .iter()
            .any(|s| s.item == "previous_summaries"),
        "fallback Compact assembly must retain previous_summaries"
    );
    let _ = fs::remove_dir_all(&dir_fb);
}

#[test]
fn t6_01_anthropic_cache_control_openai_cache_key_and_digest() {
    // OpenAI prompt_cache_key ガード（HTTPS + 公式 OpenAI / Azure OpenAI ホストのみ）。
    let mut openai_cloud = local_conn(
        Provider::OpenaiCompatible,
        "https://api.openai.com/v1".to_owned(),
    );
    openai_cloud.cloud = true;
    assert!(ai::supports_openai_prompt_cache_key(&openai_cloud));

    let mut sub_openai = openai_cloud.clone();
    sub_openai.base_url = "https://us.api.openai.com/v1".to_owned();
    assert!(ai::supports_openai_prompt_cache_key(&sub_openai));

    let mut azure = openai_cloud.clone();
    azure.base_url = "https://my-org.openai.azure.com/openai/v1".to_owned();
    assert!(ai::supports_openai_prompt_cache_key(&azure));

    for disallowed in [
        "https://evilopenai.com/v1",
        "https://openai.com.attacker.test/v1",
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "https://user:pass@api.openai.com/v1",
        "https://api.openai.com:8443/v1",
        "https://.openai.com/v1",
        "https://api.openai.com../v1",
        "http://api.openai.com/v1",
        "http://localhost:11434/v1",
    ] {
        let mut c = openai_cloud.clone();
        c.base_url = disallowed.to_owned();
        assert!(
            !ai::supports_openai_prompt_cache_key(&c),
            "must reject {disallowed}"
        );
    }
    let mut local_openai = openai_cloud.clone();
    local_openai.cloud = false;
    assert!(!ai::supports_openai_prompt_cache_key(&local_openai));

    let prefix = "静的な前提テキスト";
    let user = format!("{prefix}\n\n# 依頼\nチェックしてください");
    let req = ChatRequest {
        system: Some("あなたは共作者です。".to_owned()),
        messages: vec![ChatMessage {
            role: Role::User,
            content: user,
        }],
        max_tokens: Some(1024),
        temperature: None,
        schema: None,
        cache_breakpoint: Some(prefix.len()),
        prompt_cache_key: Some("scn-0123456789abcdef".to_owned()),
    };

    // OpenAI 公式クラウドプレビューには prompt_cache_key が含まれ、ローカルには含まれない。
    let preview_cloud = ai::request_preview(&openai_cloud, &req);
    assert!(preview_cloud.contains("prompt_cache_key"));
    assert!(preview_cloud.contains("scn-0123456789abcdef"));
    let preview_local = ai::request_preview(&local_openai, &req);
    assert!(!preview_local.contains("prompt_cache_key"));

    // Anthropic API では system は文字列のまま保ち、messages[0].content の先頭ブロックへ
    // cache_control: ephemeral を付けて system＋静的プレフィックス全体を 1 ブレークポイントでキャッシュする。
    let mut anthropic = local_conn(
        Provider::Anthropic,
        "https://api.anthropic.com/v1".to_owned(),
    );
    anthropic.cloud = true;
    let body_anth = ai::request_body(&anthropic, &req);
    assert!(body_anth["system"].is_string());
    let blocks = body_anth["messages"][0]["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0]["text"], json!(prefix));
    assert_eq!(blocks[0]["cache_control"]["type"], json!("ephemeral"));
    assert!(blocks[1].get("cache_control").is_none());
    let preview_anth = ai::request_preview(&anthropic, &req);
    assert!(preview_anth.contains("\"cache_control\""));
    assert!(preview_anth.contains("\"ephemeral\""));

    // cache_breakpoint == None では cache_control を付けない。
    let req_no_bp = ChatRequest {
        cache_breakpoint: None,
        ..req
    };
    assert!(!ai::request_preview(&anthropic, &req_no_bp).contains("cache_control"));

    // content_digest は実効 structured / effort / output_tokens / fixed_prefix / stable_prefix_bytes を検知する。
    // また scene_summary（非 JSON タスク）では structured_output トグルで実効値が変わらないためダイジェストも変わらない。
    let root = houkago_root();
    let project = load_project(&root).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&root);
    let task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "setting_check")
            .unwrap(),
    );
    let base_asm = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        task,
        Some(&ir.scenes[0].id),
        openai_cloud.budget(),
        AssembleOptions::for_connection(&openai_cloud, task, PrefixMode::Compact),
    );
    let d0 = ai::content_digest(&openai_cloud, &base_asm);

    let mut c_struct = openai_cloud.clone();
    c_struct.structured_output = true;
    let struct_asm = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        task,
        Some(&ir.scenes[0].id),
        c_struct.budget(),
        AssembleOptions::for_connection(&c_struct, task, PrefixMode::Compact),
    );
    assert_ne!(d0, ai::content_digest(&c_struct, &struct_asm));

    // 非 JSON タスク（scene_summary）では structured_output 設定差分で不要な Unconfirmed にならない。
    let summary_task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "scene_summary")
            .unwrap(),
    );
    let sum_a = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        summary_task,
        Some(&ir.scenes[0].id),
        openai_cloud.budget(),
        AssembleOptions::for_connection(&openai_cloud, summary_task, PrefixMode::Compact),
    );
    let sum_b = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        summary_task,
        Some(&ir.scenes[0].id),
        c_struct.budget(),
        AssembleOptions::for_connection(&c_struct, summary_task, PrefixMode::Compact),
    );
    assert_eq!(
        ai::content_digest(&openai_cloud, &sum_a),
        ai::content_digest(&c_struct, &sum_b)
    );

    let mut c_effort = openai_cloud.clone();
    c_effort.effort = Some(Effort::High);
    assert_ne!(d0, ai::content_digest(&c_effort, &base_asm));

    let mut asm_out = base_asm.clone();
    asm_out.output_tokens += 100;
    assert_ne!(d0, ai::content_digest(&openai_cloud, &asm_out));

    let mut asm_bp = base_asm.clone();
    asm_bp.stable_prefix_bytes = Some(4);
    assert_ne!(d0, ai::content_digest(&openai_cloud, &asm_bp));

    let mut asm_fp = base_asm;
    asm_fp.fixed_prefix = true;
    assert_ne!(d0, ai::content_digest(&openai_cloud, &asm_fp));

    // prepare -> run_task_with_options の FixedPrefix ダイジェスト一致・不一致エンドツーエンド検証。
    let mock_digest = MultiMock::start(vec![openai_ok(r#"{"findings":[]}"#, 100, 10)]);
    let mut cloud_confirm = local_conn(Provider::OpenaiCompatible, mock_digest.base_url.clone());
    cloud_confirm.cloud = true;
    cloud_confirm.confirm_before_send = true;
    cloud_confirm.structured_output = true;
    let prep_fixed = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        task,
        Some(&ir.scenes[0].id),
        cloud_confirm.budget(),
        AssembleOptions::for_connection(&cloud_confirm, task, PrefixMode::FixedPrefix),
    );
    let fixed_digest = ai::content_digest(&cloud_confirm, &prep_fixed);
    // モードがずれると Unconfirmed で拒否される。
    let err_mismatch = ai::run_task_with_options(
        &project,
        &ir,
        &sources,
        task,
        Some(&ir.scenes[0].id),
        &cloud_confirm,
        None,
        Some(&fixed_digest),
        &quick(),
        RunOptions {
            prefix_mode: PrefixMode::Compact,
            repair: RepairPolicy::Once,
            ..RunOptions::default()
        },
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(err_mismatch, ai::RunError::Unconfirmed));
    // モードが一致すれば送信成功する。
    let ok_match = ai::run_task_with_options(
        &project,
        &ir,
        &sources,
        task,
        Some(&ir.scenes[0].id),
        &cloud_confirm,
        None,
        Some(&fixed_digest),
        &quick(),
        RunOptions {
            prefix_mode: PrefixMode::FixedPrefix,
            repair: RepairPolicy::Once,
            ..RunOptions::default()
        },
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(ok_match.findings.is_empty());
}

// ---- T6-02: Anthropic/OpenAI キャッシュ Usage と自律の課金相当上限 ----

#[test]
fn t6_02_anthropic_and_openai_cache_usage_streaming_and_non_streaming() {
    let req = ChatRequest {
        system: Some("指示".to_owned()),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "はい".to_owned(),
        }],
        max_tokens: Some(128),
        temperature: None,
        schema: None,
        cache_breakpoint: None,
        prompt_cache_key: None,
    };

    // 1. Anthropic SSE: message_start に cache 情報、message_delta に output_tokens のみ。
    let sse_delta_output_only = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":100,\"cache_creation_input_tokens\":500,\"cache_read_input_tokens\":1000,\"output_tokens\":0}}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"はい\"}}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":40}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    );
    // 2. Anthropic SSE: message_delta に全4項目が累積で再送されても二重加算しない。
    let sse_delta_all_four = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":100,\"cache_read_input_tokens\":1000,\"output_tokens\":0}}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"はい\"}}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"input_tokens\":100,\"cache_creation_input_tokens\":200,\"cache_read_input_tokens\":1000,\"output_tokens\":40}}\n\n",
    );
    // 3. Anthropic 非ストリーム JSON。
    let anth_whole = MockReply::json(
        "200 OK",
        json!({
            "content": [{"type": "text", "text": "はい"}],
            "stop_reason": "end_turn",
            "usage": {
                "input_tokens": 20,
                "cache_creation_input_tokens": 30,
                "cache_read_input_tokens": 50,
                "output_tokens": 10
            }
        }),
    );

    let anth_mock = MultiMock::start(vec![
        MockReply::sse(sse_delta_output_only),
        MockReply::sse(sse_delta_all_four),
        anth_whole,
    ]);
    let anth_conn = local_conn(Provider::Anthropic, anth_mock.base_url.clone());

    let done1 = ai::complete(
        &anth_conn,
        Some("sk-ant"),
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(done1.usage.input_tokens, 1600);
    assert_eq!(done1.usage.cached_input_tokens, 1000);
    assert_eq!(done1.usage.cache_creation_input_tokens, 500);
    assert_eq!(done1.usage.output_tokens, 40);
    assert_eq!(done1.usage.billable_tokens(), 640);
    assert!(!done1.usage.estimated);

    let done2 = ai::complete(
        &anth_conn,
        Some("sk-ant"),
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(done2.usage.input_tokens, 1300);
    assert_eq!(done2.usage.cached_input_tokens, 1000);
    assert_eq!(done2.usage.cache_creation_input_tokens, 200);
    assert_eq!(done2.usage.output_tokens, 40);

    let done3 = ai::complete(
        &anth_conn,
        Some("sk-ant"),
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(done3.usage.input_tokens, 100);
    assert_eq!(done3.usage.cached_input_tokens, 50);
    assert_eq!(done3.usage.cache_creation_input_tokens, 30);
    assert_eq!(done3.usage.output_tokens, 10);

    // 4. OpenAI SSE: 有効な usage の後に空 `usage: {}` チャンクが来ても消えない。
    let openai_sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"はい\"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":50,\"prompt_tokens_details\":{\"cached_tokens\":700,\"cache_write_tokens\":100}}}\n\n",
        "data: {\"choices\":[],\"usage\":{}}\n\n",
        "data: [DONE]\n\n",
    );
    // 5. OpenAI 非ストリーム: prompt_cache_hit_tokens フォールバックと入力超過クランプ。
    let openai_clamped = MockReply::json(
        "200 OK",
        json!({
            "choices": [{"message": {"content": "はい"}, "finish_reason": "stop"}],
            "usage": {
                "prompt_tokens": 500,
                "completion_tokens": 20,
                "prompt_cache_hit_tokens": 999
            }
        }),
    );
    // 6. OpenAI SSE: 分割された usage チャンク（先チャンクに prompt+cached、次チャンクに completion）＋末尾ゼロ usage チャンク。
    let openai_split_sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"分割\"},\"finish_reason\":null}],\"usage\":{\"prompt_tokens\":600,\"prompt_tokens_details\":{\"cached_tokens\":450}}}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"completion_tokens\":35}}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":0,\"completion_tokens\":0}}\n\n",
        "data: [DONE]\n\n",
    );
    // 7. OpenAI SSE: 明示的なゼロ usage を受け取った場合は estimated にフォールバックしない。
    let openai_explicit_zero = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"ゼロ\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":0,\"completion_tokens\":0}}\n\n",
        "data: [DONE]\n\n",
    );

    let oa_mock = MultiMock::start(vec![
        MockReply::sse(openai_sse),
        openai_clamped,
        MockReply::sse(openai_split_sse),
        MockReply::sse(openai_explicit_zero),
    ]);
    let oa_conn = local_conn(Provider::OpenaiCompatible, oa_mock.base_url.clone());

    let o1 = ai::complete(
        &oa_conn,
        None,
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(o1.usage.input_tokens, 1000);
    assert_eq!(o1.usage.cached_input_tokens, 700);
    assert_eq!(o1.usage.cache_creation_input_tokens, 100);
    assert_eq!(o1.usage.output_tokens, 50);
    assert_eq!(o1.usage.billable_tokens(), 350);

    let o2 = ai::complete(
        &oa_conn,
        None,
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(o2.usage.input_tokens, 500);
    assert_eq!(o2.usage.cached_input_tokens, 500); // clamped to input_tokens
    assert_eq!(o2.usage.billable_tokens(), 20);

    let o3 = ai::complete(
        &oa_conn,
        None,
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(o3.usage.input_tokens, 600);
    assert_eq!(o3.usage.cached_input_tokens, 450);
    assert_eq!(o3.usage.output_tokens, 35);
    assert!(!o3.usage.estimated);

    let o4 = ai::complete(
        &oa_conn,
        None,
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(o4.usage.input_tokens, 0);
    assert_eq!(o4.usage.output_tokens, 0);
    assert!(!o4.usage.estimated);

    // Usage::accumulate の合算と estimated 保持。
    let mut acc = Usage::default();
    acc.accumulate(o1.usage);
    acc.accumulate(o2.usage);
    assert_eq!(acc.input_tokens, 1500);
    assert_eq!(acc.cached_input_tokens, 1200);
    assert_eq!(acc.cache_creation_input_tokens, 100);
    assert_eq!(acc.output_tokens, 70);
}

#[test]
fn t6_02_auto_billable_budget_and_cached_tokens() {
    let dir = temp_dir("auto-billable");
    copy_dir_all(&houkago_root(), &dir);
    // スタブシーンだけの短い章を作成。
    let file = "story/chapter99.scn";
    fs::write(
        dir.join(file),
        "# テスト章\n\n## 仮1 #s901\n---\nsummary: 屋上で話す\nstatus: stub\n---\n-> s902\n\n## 仮2 #s902\n---\nsummary: 帰る\nstatus: stub\n---\n@エンディング normal\n",
    )
    .unwrap();
    let project = load_project(&dir).unwrap();
    let all_tasks = ai::project_tasks(&project);
    let mut task = all_tasks
        .iter()
        .find(|t| t.id == "draft_chapter")
        .unwrap()
        .clone();
    // 1シーンにつき beats + draft + tone_check + setting_check の4呼び出し（2シーンで計8呼び出し）。
    // 各呼び出しが総計 1050 トークン（うち cached 900 → 課金相当 150）。
    // 2シーン合計：総計 8400・cached 7200・課金相当 1200。
    // budget_tokens = 2000 なら総計 8400 > 2000 でも課金相当 1200 < 2000 のため完走する！
    task.budget_tokens = Some(2_000);
    task.max_iterations = Some(1);
    let beats = "- 屋上で少し話す";
    let draft1 = "灯「今日もいい天気だね」\n　風が頬をなでた。";
    let draft2 = "灯「じゃあ、また明日」\n　夕陽が校舎を赤く染めた。";
    let no_findings = r#"{"findings":[]}"#;
    let mock = MultiMock::start(vec![
        openai_ok_cached(beats, 1000, 900, 50),
        openai_ok_cached(draft1, 1000, 900, 50),
        openai_ok_cached(no_findings, 1000, 900, 50),
        openai_ok_cached(no_findings, 1000, 900, 50),
        openai_ok_cached(beats, 1000, 900, 50),
        openai_ok_cached(draft2, 1000, 900, 50),
        openai_ok_cached(no_findings, 1000, 900, 50),
        openai_ok_cached(no_findings, 1000, 900, 50),
    ]);
    let mut conn = local_conn(Provider::OpenaiCompatible, mock.base_url.clone());
    conn.context_tokens = 200_000;
    let mut h = TestAutoHost::new(&dir, conn, "draft_chapter");
    let outcome = ai::run_auto(&mut h, &task, file, &all_tasks, &AutoStages::default());

    assert_eq!(outcome.stopped, None, "{outcome:?}");
    assert_eq!(
        outcome
            .scenes
            .iter()
            .filter(|s| s.status == "written")
            .count(),
        2
    );
    assert_eq!(outcome.tokens, 8_400);
    assert_eq!(outcome.cached_tokens, 7_200);
    assert!(h.events.iter().any(|e| matches!(
        e,
        AutoEvent::Tokens {
            used: 8_400,
            cached: 7_200
        }
    )));

    // 同じ条件で課金相当予算を 200 に絞ると途中で上限停止しつつ cached_tokens を正しく返す。
    let dir2 = temp_dir("auto-billable-halt");
    copy_dir_all(&houkago_root(), &dir2);
    fs::write(
        dir2.join(file),
        "# テスト章\n\n## 仮1 #s901\n---\nsummary: 屋上で話す\nstatus: stub\n---\n-> s902\n\n## 仮2 #s902\n---\nsummary: 帰る\nstatus: stub\n---\n@エンディング normal\n",
    )
    .unwrap();
    let mut task2 = task.clone();
    task2.budget_tokens = Some(200);
    let mock2 = MultiMock::start(vec![
        openai_ok_cached(beats, 1000, 900, 50),  // billable 150 < 200
        openai_ok_cached(draft1, 1000, 900, 50), // billable 300 >= 200 -> halt
    ]);
    let mut conn2 = local_conn(Provider::OpenaiCompatible, mock2.base_url.clone());
    conn2.context_tokens = 200_000;
    let mut h2 = TestAutoHost::new(&dir2, conn2, "draft_chapter");
    let outcome2 = ai::run_auto(&mut h2, &task2, file, &all_tasks, &AutoStages::default());
    assert!(
        outcome2
            .stopped
            .as_deref()
            .is_some_and(|s| s.contains("上限")),
        "{:?}",
        outcome2.stopped
    );
    assert_eq!(outcome2.tokens, 2_100);
    assert_eq!(outcome2.cached_tokens, 1_800);

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir2);
}

// ---- T6-03: 構造化出力（全 11 種・Anthropic・統一 400/422 状態機械・重複例示整理） ----

fn assert_strict_invariants(node: &Value, path: &str) {
    let Some(obj) = node.as_object() else {
        return;
    };
    let is_object_type = obj.get("type").is_some_and(|t| {
        t == "object"
            || t.as_array()
                .is_some_and(|a| a.iter().any(|v| v == "object"))
    });
    if is_object_type {
        assert_eq!(
            obj.get("additionalProperties"),
            Some(&json!(false)),
            "strict missing additionalProperties:false at {path}"
        );
        let props = obj
            .get("properties")
            .and_then(Value::as_object)
            .unwrap_or_else(|| panic!("strict open object at {path}"));
        let req = obj
            .get("required")
            .and_then(Value::as_array)
            .unwrap_or_else(|| panic!("strict missing required at {path}"));
        for k in props.keys() {
            assert!(
                req.iter().any(|r| r.as_str() == Some(k.as_str())),
                "strict missing required key {k} at {path}"
            );
            assert_strict_invariants(&props[k], &format!("{path}.{k}"));
        }
    }
    if let Some(items) = obj.get("items") {
        assert_strict_invariants(items, &format!("{path}[]"));
    }
    if let Some(branches) = obj.get("anyOf").and_then(Value::as_array) {
        for (i, b) in branches.iter().enumerate() {
            assert_strict_invariants(b, &format!("{path}|anyOf[{i}]"));
        }
    }
}

fn assert_anthropic_invariants(node: &Value, path: &str) {
    let Some(obj) = node.as_object() else {
        return;
    };
    if obj.contains_key("anyOf") {
        for forbidden in ["type", "items", "properties", "enum", "required"] {
            assert!(
                !obj.contains_key(forbidden),
                "anthropic schema must not mix anyOf with {forbidden} at {path}: {node}"
            );
        }
    }
    let is_object_type = obj.get("type").is_some_and(|t| t == "object");
    if is_object_type {
        assert_eq!(
            obj.get("additionalProperties"),
            Some(&json!(false)),
            "anthropic missing additionalProperties:false at {path}"
        );
        let props = obj
            .get("properties")
            .and_then(Value::as_object)
            .unwrap_or_else(|| panic!("anthropic open object at {path}"));
        for (k, v) in props {
            assert_anthropic_invariants(v, &format!("{path}.{k}"));
        }
    }
    if let Some(items) = obj.get("items") {
        assert_anthropic_invariants(items, &format!("{path}[]"));
    }
    if let Some(branches) = obj.get("anyOf").and_then(Value::as_array) {
        for (i, b) in branches.iter().enumerate() {
            assert_anthropic_invariants(b, &format!("{path}|anyOf[{i}]"));
        }
    }
}

#[test]
fn t6_03_all_eleven_json_schemas_satisfy_strict_and_anthropic_invariants() {
    let all_json_outputs = [
        TaskOutput::Findings,
        TaskOutput::Diff,
        TaskOutput::Ideas,
        TaskOutput::IdeaCandidates,
        TaskOutput::PlotCandidates,
        TaskOutput::Concept,
        TaskOutput::Entries,
        TaskOutput::FieldCandidates,
        TaskOutput::EntryQuestions,
        TaskOutput::ImpactFindings,
        TaskOutput::ContinuationCandidates,
        TaskOutput::Translations,
        TaskOutput::ActingNotes,
    ];
    for output in all_json_outputs {
        let base = ai::output_schema(output).unwrap_or_else(|| panic!("missing schema {output:?}"));
        let strict = ai::strict_schema(&base.schema)
            .unwrap_or_else(|| panic!("strict_schema returned None for {output:?}"));
        assert_strict_invariants(&strict, &format!("{output:?}"));

        let anth = ai::anthropic_schema(&base.schema)
            .unwrap_or_else(|| panic!("anthropic_schema returned None for {output:?}"));
        assert_anthropic_invariants(&anth, &format!("{output:?}"));
    }

    // Diff の before は非 null 必須。
    let diff_strict =
        ai::strict_schema(&ai::output_schema(TaskOutput::Diff).unwrap().schema).unwrap();
    assert_eq!(
        diff_strict["properties"]["proposals"]["items"]["properties"]["before"]["type"],
        json!("string")
    );

    // DiffScope::Selection 専用スキーマでは line が ["selection"] に固定される。
    let root = houkago_root();
    let project = load_project(&root).unwrap();
    let mut sel_task = ai::effective_tasks_for(&project)
        .into_iter()
        .find(|t| {
            t.output == TaskOutput::Diff
                && !t.context.contains(&ai::ContextItem::TargetEntry)
                && !t.context.contains(&ai::ContextItem::ImpactScope)
        })
        .unwrap();
    sel_task.diff_scope = Some(DiffScope::Selection);
    let sel_schema = ai::output_schema_for_task(&sel_task).unwrap();
    let sel_strict = ai::strict_schema(&sel_schema.schema).unwrap();
    assert_eq!(
        sel_strict["properties"]["proposals"]["items"]["properties"]["line"]["enum"],
        json!(["selection"])
    );
    let sel_anth = ai::anthropic_schema(&sel_schema.schema).unwrap();
    assert_anthropic_invariants(&sel_anth, "DiffScope::Selection");

    // 配列型 nullable（["array", "null"] + items）と enum nullable（["string", "null"] + enum）の
    // キーワード巻き上げを直接検証する。
    let hoisted = ai::anthropic_schema(&json!({
        "type": "object",
        "properties": {
            "tags": {"type": ["array", "null"], "items": {"type": "string"}},
            "status": {"type": ["string", "null"], "enum": ["a", "b", null]}
        }
    }))
    .unwrap();
    assert_anthropic_invariants(&hoisted, "hoisted");
    let tags_any = hoisted["properties"]["tags"]["anyOf"].as_array().unwrap();
    assert_eq!(tags_any[0]["type"], json!("array"));
    assert_eq!(tags_any[0]["items"]["type"], json!("string"));
    assert_eq!(tags_any[1]["type"], json!("null"));
    let status_any = hoisted["properties"]["status"]["anyOf"].as_array().unwrap();
    assert_eq!(status_any[0]["enum"], json!(["a", "b"]));
    assert_eq!(status_any[1]["type"], json!("null"));
    // Anthropic の Findings スキーマは line / scene の null を許可する（プロンプト指示と整合）。
    let findings_anth =
        ai::anthropic_schema(&ai::output_schema(TaskOutput::Findings).unwrap().schema).unwrap();
    assert_eq!(
        findings_anth["properties"]["findings"]["items"]["properties"]["line"]["anyOf"][1]["type"],
        json!("null")
    );
    // 不正スキーマ（anyOf + additionalProperties: true・空 anyOf・空 type・null のみの enum）を拒否する。
    assert!(
        ai::strict_schema(&json!({
            "type": "object",
            "additionalProperties": true,
            "anyOf": [{"type": "object", "properties": {"x": {"type": "string"}}}]
        }))
        .is_none()
    );
    assert!(ai::anthropic_schema(&json!({"type": []})).is_none());
    assert!(ai::anthropic_schema(&json!({"anyOf": []})).is_none());
}

#[test]
fn t6_03_anthropic_effort_plus_structured_output_and_think_tag_protection() {
    let json_with_think = r#"{"findings":[{"line":null,"scene":"s001","severity":"info","message":"タグ </think> を保持"}]}"#;
    let fenced_with_think = format!("```json\n{json_with_think}\n```");
    let mock = MultiMock::start(vec![
        MockReply::json(
            "200 OK",
            json!({
                "content": [{"type": "text", "text": json_with_think}],
                "stop_reason": "end_turn",
                "usage": {"input_tokens": 100, "output_tokens": 25}
            }),
        ),
        MockReply::json(
            "200 OK",
            json!({
                "content": [{"type": "text", "text": fenced_with_think}],
                "stop_reason": "end_turn",
                "usage": {"input_tokens": 100, "output_tokens": 25}
            }),
        ),
    ]);
    let mut conn = local_conn(Provider::Anthropic, mock.base_url.clone());
    conn.structured_output = true;
    conn.effort = Some(Effort::High);
    assert!(conn.sends_structured_output(TaskOutput::Findings));

    let req = ChatRequest {
        system: Some("指示".to_owned()),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "確認".to_owned(),
        }],
        max_tokens: Some(512),
        temperature: None,
        schema: ai::output_schema(TaskOutput::Findings),
        cache_breakpoint: None,
        prompt_cache_key: None,
    };
    let done = ai::complete(
        &conn,
        Some("sk-ant"),
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    // リテラル </think> が含まれる妥当 JSON が strip_thinking で誤切断されない。
    let (findings, unread) = ai::parse_findings(&done.text);
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].message, "タグ </think> を保持");

    // コードフェンス付き JSON 内のリテラル </think> も保護される。
    let done_fenced = ai::complete(
        &conn,
        Some("sk-ant"),
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    let (findings_f, unread_f) = ai::parse_findings(&done_fenced.text);
    assert!(unread_f.is_empty(), "{unread_f:?}");
    assert_eq!(findings_f.len(), 1);
    assert_eq!(findings_f[0].message, "タグ </think> を保持");

    let sent = &mock.requests()[0];
    // effort と format が単一の output_config に同居する。
    assert_eq!(sent["output_config"]["effort"], json!("high"));
    assert_eq!(
        sent["output_config"]["format"]["type"],
        json!("json_schema")
    );
    assert!(sent["output_config"]["format"]["schema"].is_object());
    assert!(sent.get("response_format").is_none());
}

#[test]
fn t6_03_unified_400_422_downgrade_state_machine_and_compat_cache() {
    let req = ChatRequest {
        system: Some("指示".to_owned()),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "確認".to_owned(),
        }],
        max_tokens: Some(256),
        temperature: None,
        schema: ai::output_schema(TaskOutput::Findings),
        cache_breakpoint: None,
        prompt_cache_key: None,
    };

    // Case 1: OpenAI strict: true 拒否（422 も含む）-> 非 strict へ降格して成功し、同一 (endpoint, model) で記憶される。
    let mock1 = MultiMock::start(vec![
        MockReply::json(
            "422 Unprocessable Entity",
            json!({"error": {"message": "strict is not supported for json_schema", "param": "response_format.json_schema.strict"}}),
        ),
        openai_ok(r#"{"findings":[]}"#, 40, 10),
        openai_ok(r#"{"findings":[]}"#, 40, 10),
    ]);
    let mut conn1 = local_conn(Provider::OpenaiCompatible, mock1.base_url.clone());
    conn1.structured_output = true;

    let r1 = ai::complete(
        &conn1,
        None,
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(r1.text, r#"{"findings":[]}"#);
    // request_body() にも降格キャッシュが反映される。
    assert!(
        ai::request_body(&conn1, &req)["response_format"]["json_schema"]
            .get("strict")
            .is_none()
    );
    // 2回目呼び出しはキャッシュにより初回から strict なしで1往復で完了する。
    let r2 = ai::complete(
        &conn1,
        None,
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(r2.text, r#"{"findings":[]}"#);
    let sent1 = mock1.requests();
    assert_eq!(sent1.len(), 3);
    assert_eq!(
        sent1[0]["response_format"]["json_schema"]["strict"],
        json!(true)
    );
    assert!(
        sent1[1]["response_format"]["json_schema"]
            .get("strict")
            .is_none()
    );
    assert!(
        sent1[2]["response_format"]["json_schema"]
            .get("strict")
            .is_none()
    );

    // Case 1b: 降格先が HTTP 200 内のエラー JSON を返した場合はキャッシュを汚染しない。
    let mock_poison = MultiMock::start(vec![
        MockReply::json(
            "400 Bad Request",
            json!({"error": {"message": "strict unsupported"}}),
        ),
        MockReply::json("200 OK", json!({"error": {"message": "backend error"}})),
        openai_ok(r#"{"findings":[]}"#, 10, 5),
    ]);
    let mut conn_poison = local_conn(Provider::OpenaiCompatible, mock_poison.base_url.clone());
    conn_poison.structured_output = true;
    assert!(
        ai::complete(
            &conn_poison,
            None,
            &req,
            &quick(),
            &AtomicBool::new(false),
            &mut |_| {}
        )
        .is_err()
    );
    let _ = ai::complete(
        &conn_poison,
        None,
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        mock_poison.requests()[2]["response_format"]["json_schema"]["strict"],
        json!(true)
    );

    // Case 2: strict も非 strict も両方 400 -> サーバー文に項目名が無くてもプロバイダ別ヒントが付く。
    let mock2 = MultiMock::start(vec![
        MockReply::json(
            "400 Bad Request",
            json!({"error": {"message": "unsupported structured parameter"}}),
        ),
        MockReply::json(
            "400 Bad Request",
            json!({"error": {"message": "unsupported structured parameter"}}),
        ),
    ]);
    let mut conn2 = local_conn(Provider::OpenaiCompatible, mock2.base_url.clone());
    conn2.structured_output = true;
    let err2 = ai::complete(
        &conn2,
        None,
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(mock2.requests().len(), 2);
    assert!(err2.to_string().contains("response_format"), "{err2}");
    assert!(err2.to_string().contains("構造化出力"), "{err2}");

    let mock_anth_err = MultiMock::start(vec![
        MockReply::json(
            "400 Bad Request",
            json!({"error": {"message": "invalid schema parameter"}}),
        ),
        openai_ok("sentinel", 1, 1),
    ]);
    let mut conn_anth = local_conn(Provider::Anthropic, mock_anth_err.base_url.clone());
    conn_anth.structured_output = true;
    let err_anth = ai::complete(
        &conn_anth,
        Some("sk-ant"),
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(mock_anth_err.requests().len(), 1);
    assert!(
        err_anth.to_string().contains("output_config.format"),
        "{err_anth}"
    );
    assert!(
        !err_anth.to_string().contains("response_format"),
        "{err_anth}"
    );

    // Case 3: Anthropic で schema=true かつ cache_control=true のとき messages.0.content 400 でも降格成功する。
    let mock_anth_cc = MultiMock::start(vec![
        MockReply::json(
            "400 Bad Request",
            json!({"error": {"message": "messages.0.content: Input should be a valid string"}}),
        ),
        MockReply::json(
            "200 OK",
            json!({
                "content": [{"type": "text", "text": "{\"findings\":[]}"}],
                "stop_reason": "end_turn",
                "usage": {"input_tokens": 50, "output_tokens": 5}
            }),
        ),
    ]);
    let mut conn_anth_cc = local_conn(Provider::Anthropic, mock_anth_cc.base_url.clone());
    conn_anth_cc.structured_output = true;
    let req_cc = ChatRequest {
        system: Some("指示".to_owned()),
        messages: vec![ChatMessage {
            role: Role::User,
            content: "静的\n\n動的".to_owned(),
        }],
        max_tokens: Some(128),
        temperature: None,
        schema: ai::output_schema(TaskOutput::Findings),
        cache_breakpoint: Some("静的".len()),
        prompt_cache_key: None,
    };
    let ok_cc = ai::complete(
        &conn_anth_cc,
        Some("sk-ant"),
        &req_cc,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(ok_cc.text, r#"{"findings":[]}"#);
    let cc_reqs = mock_anth_cc.requests();
    assert_eq!(cc_reqs.len(), 2);
    assert!(cc_reqs[0]["messages"][0]["content"].is_array());
    assert_eq!(
        cc_reqs[0]["messages"][0]["content"][0]["cache_control"]["type"],
        json!("ephemeral")
    );
    assert!(cc_reqs[1]["messages"][0]["content"].is_string());

    // Case 4: 無関係な 400（context_length / effort / invalid_model / max_tokens / content_filter）や 401 は
    // 番兵 200 OK を置いてあっても絶対に再送しない。
    for (label, status, body) in [
        (
            "context_length",
            "400 Bad Request",
            json!({"error": {"message": "context_length_exceeded", "code": "context_length_exceeded"}}),
        ),
        (
            "invalid_model",
            "400 Bad Request",
            json!({"error": {"message": "Invalid model", "code": "invalid_model"}}),
        ),
        (
            "effort",
            "400 Bad Request",
            json!({"error": {"message": "This model does not support the effort parameter"}}),
        ),
        (
            "max_tokens",
            "400 Bad Request",
            json!({"error": {"message": "max_tokens exceeds limit", "param": "max_tokens"}}),
        ),
        (
            "content_filter",
            "400 Bad Request",
            json!({"error": {"message": "Prompt restricted by content policy", "code": "content_filter"}}),
        ),
        (
            "auth_401",
            "401 Unauthorized",
            json!({"error": {"message": "invalid api key"}}),
        ),
    ] {
        let m = MultiMock::start(vec![
            MockReply::json(status, body),
            openai_ok("SENTINEL_MUST_NOT_BE_REACHED", 1, 1),
        ]);
        let mut c = local_conn(Provider::OpenaiCompatible, m.base_url.clone());
        c.structured_output = true;
        let _ = ai::complete(
            &c,
            None,
            &req,
            &quick(),
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(m.requests().len(), 1, "must not retry for {label}");
    }

    // Case 5: 降格再送が接続切断（通信エラー）で落ちたときは 2 回送信した上で初回の 400 エラーを保持する。
    let mock_drop = MultiMock::start(vec![
        MockReply::json(
            "400 Bad Request",
            json!({"error": {"message": "strict schema unsupported"}}),
        ),
        MockReply::DropConnection,
    ]);
    let mut conn_drop = local_conn(Provider::OpenaiCompatible, mock_drop.base_url.clone());
    conn_drop.structured_output = true;
    let err_drop = ai::complete(
        &conn_drop,
        None,
        &req,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(mock_drop.requests().len(), 2);
    assert!(
        matches!(err_drop, ai::AiError::Http { status: 400, .. }),
        "expected preserved HTTP 400, got {err_drop:?}"
    );
}

#[test]
fn t6_03_entries_strict_array_legacy_object_null_duplicate_and_prompts() {
    let root = houkago_root();
    let project = load_project(&root).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&root);

    // 配列形式 + 重複キー（先勝ち＋警告）+ null + 従来オブジェクト形式 + FORESHADOW_PAYOFF 非文字列混入拒否。
    let reply = json!({
        "entries": [
            {
                "type": "character",
                "id": "sora",
                "name": "空",
                "fields": [
                    {"key": "first_person", "value": "ぼく"},
                    {"key": "first_person", "value": "おれ"},
                    {"key": "aliases", "value": ["そら"]}
                ],
                "body": "新キャラ"
            },
            {
                "type": "character",
                "id": "ren",
                "name": "蓮",
                "fields": {"first_person": "私"},
                "body": null
            },
            {
                "type": "character",
                "id": "haru",
                "name": "春",
                "fields": null,
                "body": "説明のみ"
            },
            {
                "type": "character",
                "id": "empty_dup",
                "name": "空先勝ち",
                "fields": [
                    {"key": "first_person", "value": ""},
                    {"key": "first_person", "value": "俺"}
                ],
                "body": null
            },
            {
                "type": "foreshadow",
                "id": "bad_payoff",
                "name": "壊れた伏線",
                "fields": [
                    {"key": "payoff", "value": ["s001", false]}
                ],
                "body": null
            }
        ]
    })
    .to_string();
    let (draft, notes) = ai::parse_entries_draft(&reply, &project);
    let draft = draft.unwrap();
    let sora = draft.entries.iter().find(|e| e.id == "sora").unwrap();
    assert_eq!(sora.fields.get("first_person"), Some(&json!("ぼく")));
    assert_eq!(sora.fields.get("aliases"), Some(&json!(["そら"])));
    assert!(
        notes
            .iter()
            .any(|n| n.contains("重なる") && n.contains("first_person")),
        "expected duplicate key note: {notes:?}"
    );
    // 先頭が空値でもキー重複として 2 つ目を除外する（first-wins 一貫性）。
    let empty_dup = draft.entries.iter().find(|e| e.id == "empty_dup").unwrap();
    assert!(!empty_dup.fields.contains_key("first_person"));
    assert!(
        notes
            .iter()
            .any(|n| n.contains("empty_dup") && n.contains("重なる")),
        "expected duplicate warning for empty-first key: {notes:?}"
    );
    let ren = draft.entries.iter().find(|e| e.id == "ren").unwrap();
    assert_eq!(ren.fields.get("first_person"), Some(&json!("私")));
    let haru = draft.entries.iter().find(|e| e.id == "haru").unwrap();
    assert!(haru.fields.is_empty());
    let bad_payoff = draft.entries.iter().find(|e| e.id == "bad_payoff").unwrap();
    assert!(
        !bad_payoff.fields.contains_key("payoff"),
        "mixed bool in payoff array must be rejected"
    );

    // 構造化出力オン時のプロンプト重複例示整理（DiffScope::Selection と concept_questions）。
    let budget = TokenBudget {
        context_tokens: 32_768,
        output_tokens: None,
    };
    let mut sel_task = ai::effective_tasks_for(&project)
        .into_iter()
        .find(|t| {
            t.output == TaskOutput::Diff
                && !t.context.contains(&ai::ContextItem::TargetEntry)
                && !t.context.contains(&ai::ContextItem::ImpactScope)
        })
        .unwrap();
    sel_task.diff_scope = Some(DiffScope::Selection);
    let sel_asm = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        &sel_task,
        Some(&ir.scenes[0].id),
        budget,
        AssembleOptions {
            prefix_mode: PrefixMode::Compact,
            structured: true,
            cache_prefix: false,
        },
    );
    assert!(sel_asm.system.contains("selection"));
    assert!(sel_asm.system.contains("proposals"));
    assert!(!sel_asm.system.contains("案は1つの JSON で返してください"));

    let cq_task = ai::effective_tasks_for(&project)
        .into_iter()
        .find(|t| t.id == "concept_questions")
        .unwrap();
    let cq_asm = ai::assemble_with_options(
        &project,
        &ir,
        &sources,
        &cq_task,
        None,
        budget,
        AssembleOptions {
            prefix_mode: PrefixMode::Compact,
            structured: true,
            cache_prefix: false,
        },
    );
    assert!(cq_asm.system.contains("優先します"));
    assert!(!cq_asm.system.contains("指摘は1行に1つの JSON で"));
}

// ---- T6-04: JSON パース失敗時の 1 回自動修復リトライ ----

#[test]
fn t6_04_json_auto_repair_rescues_broken_and_malformed_outputs() {
    let root = houkago_root();
    let project = load_project(&root).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&root);
    let findings_task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "setting_check")
            .unwrap(),
    );
    let scene_id = &ir.scenes[0].id;

    // Case A: 末尾カンマ＋閉じ括弧欠落 -> 軽量修復リトライ 1 回で救済・Usage 合算・repaired == true。
    let mock_a = MultiMock::start(vec![
        openai_ok(
            r#"{"findings":[{"severity":"warning","message":"口調ずれ",}"#,
            500,
            30,
        ),
        openai_ok(
            r#"{"findings":[{"severity":"warning","message":"口調ずれ"}]}"#,
            120,
            25,
        ),
    ]);
    let conn_a = local_conn(Provider::OpenaiCompatible, mock_a.base_url.clone());
    let mut streamed = String::new();
    let outcome_a = ai::run_task_with_options(
        &project,
        &ir,
        &sources,
        findings_task,
        Some(scene_id),
        &conn_a,
        None,
        None,
        &quick(),
        RunOptions {
            prefix_mode: PrefixMode::Compact,
            repair: RepairPolicy::default(),
            ..RunOptions::default()
        },
        &AtomicBool::new(false),
        &mut |r| {
            if !r.thinking() {
                streamed.push_str(r.text());
            }
        },
    )
    .unwrap();
    assert!(outcome_a.repaired);
    assert!(outcome_a.repair_attempted);
    assert_eq!(outcome_a.findings.len(), 1);
    assert_eq!(outcome_a.findings[0].message, "口調ずれ");
    assert_eq!(outcome_a.completion.usage.input_tokens, 620);
    assert_eq!(outcome_a.completion.usage.output_tokens, 55);
    let reqs_a = mock_a.requests();
    assert_eq!(reqs_a.len(), 2);
    // 1 回目にはシーン本文とキャラクターが含まれ、2 回目（軽量修復）にはそれらが再送されず <broken_output> だけが送られる。
    let first_user = reqs_a[0]["messages"][1]["content"].as_str().unwrap();
    let repair_user = reqs_a[1]["messages"][1]["content"].as_str().unwrap();
    assert!(first_user.contains("## シーン "));
    assert!(first_user.contains("## キャラクター"));
    assert!(repair_user.contains("<broken_output>"));
    assert!(!repair_user.contains("## シーン "));
    assert!(!repair_user.contains("## キャラクター"));
    // ストリーミングコールバックには修復応答が連結されない。
    assert!(streamed.contains(",}"));
    assert!(!streamed.contains("\"口調ずれ\"}]}"));

    // Case B: 誤キー名 `{"findings":[{"msg":"..."}]}` -> MalformedItems 判定で救済。
    let mock_b = MultiMock::start(vec![
        openai_ok(r#"{"findings":[{"msg":"誤キー"}]}"#, 300, 20),
        openai_ok(
            r#"{"findings":[{"severity":"info","message":"誤キー"}]}"#,
            80,
            15,
        ),
    ]);
    let conn_b = local_conn(Provider::OpenaiCompatible, mock_b.base_url.clone());
    let outcome_b = ai::run_task(
        &project,
        &ir,
        &sources,
        findings_task,
        Some(scene_id),
        &conn_b,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(outcome_b.repaired);
    assert_eq!(outcome_b.findings.len(), 1);
    assert_eq!(outcome_b.findings[0].message, "誤キー");

    // Case C: Concept が未知キーのみ -> MalformedItems で救済。
    let concept_task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "draft_concept")
            .unwrap(),
    );
    let mock_c = MultiMock::start(vec![
        openai_ok(r#"{"unknown_key":"値"}"#, 400, 20),
        openai_ok(r#"{"logline":"救済した一文"}"#, 90, 15),
    ]);
    let conn_c = local_conn(Provider::OpenaiCompatible, mock_c.base_url.clone());
    let outcome_c = ai::run_task(
        &project,
        &ir,
        &sources,
        concept_task,
        None,
        &conn_c,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(outcome_c.repaired);
    assert_eq!(
        outcome_c.concept.unwrap().values["logline"],
        json!("救済した一文")
    );

    // Case D: Entries が破損 JSON -> 1 回修復で救済され、repaired == true になる。
    let entries_task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "draft_entries")
            .unwrap(),
    );
    let mock_d = MultiMock::start(vec![
        openai_ok(
            r#"{"entries":[{"type":"character","id":"sora","name":"空",}"#,
            350,
            25,
        ),
        openai_ok(
            r#"{"entries":[{"type":"character","id":"sora","name":"空","fields":[{"key":"first_person","value":"ぼく"}],"body":"新キャラ"}]}"#,
            90,
            20,
        ),
    ]);
    let conn_d = local_conn(Provider::OpenaiCompatible, mock_d.base_url.clone());
    let outcome_d = ai::run_task(
        &project,
        &ir,
        &sources,
        entries_task,
        None,
        &conn_d,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(outcome_d.repaired);
    assert_eq!(outcome_d.entries.unwrap().entries[0].id, "sora");
}

#[test]
fn t6_04_fail_closed_and_non_trigger_guards() {
    let root = houkago_root();
    let project = load_project(&root).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&root);
    let findings_task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "setting_check")
            .unwrap(),
    );
    let scene_id = &ir.scenes[0].id;

    // 1. Fail-closed: 非空の壊れた応答が修復後に {"findings":[]} へ化けても絶対に採用しない。
    let mock_fc = MultiMock::start(vec![
        openai_ok("これはJSONではない壊れた指摘です {broken", 400, 30),
        openai_ok(r#"{"findings":[]}"#, 100, 10),
    ]);
    let conn_fc = local_conn(Provider::OpenaiCompatible, mock_fc.base_url.clone());
    let outcome_fc = ai::run_task(
        &project,
        &ir,
        &sources,
        findings_task,
        Some(scene_id),
        &conn_fc,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(!outcome_fc.repaired);
    assert!(outcome_fc.repair_attempted);
    assert!(outcome_fc.findings.is_empty());
    assert!(!outcome_fc.unread.is_empty());
    assert_eq!(outcome_fc.completion.usage.input_tokens, 500);
    assert_eq!(outcome_fc.completion.usage.output_tokens, 40);

    // 2. 絶対にリトライが発動しない条件（番兵応答を置き、リクエスト数 == 1 と unread 保持を検証）。
    let non_trigger_cases: Vec<(&str, MockReply, bool)> = vec![
        (
            "valid_empty_json",
            openai_ok(r#"{"findings":[]}"#, 200, 10),
            false,
        ),
        ("empty_response", openai_ok("", 200, 0), false),
        (
            "partial_success",
            openai_ok(
                "前置きです\n{\"severity\":\"info\",\"message\":\"有効1件\"}",
                200,
                20,
            ),
            false,
        ),
        (
            "openai_refusal_null_content",
            MockReply::json(
                "200 OK",
                json!({
                    "choices": [{"message": {"content": null, "refusal": "cannot assist"}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 200, "completion_tokens": 10}
                }),
            ),
            true,
        ),
        (
            "content_filter_empty",
            MockReply::json(
                "200 OK",
                json!({
                    "choices": [{"message": {"content": ""}, "finish_reason": "content_filter"}],
                    "usage": {"prompt_tokens": 200, "completion_tokens": 0}
                }),
            ),
            true,
        ),
        (
            "length_truncated",
            MockReply::json(
                "200 OK",
                json!({
                    "choices": [{"message": {"content": "{\"findings\":[{\"severity\":\"info\",\"message\":\"途中"}, "finish_reason": "length"}],
                    "usage": {"prompt_tokens": 200, "completion_tokens": 100}
                }),
            ),
            true,
        ),
        (
            "uppercase_max_tokens_truncated",
            MockReply::json(
                "200 OK",
                json!({
                    "choices": [{"message": {"content": "{\"findings\":[{\"severity\":\"info\""}, "finish_reason": "MAX_TOKENS"}],
                    "usage": {"prompt_tokens": 200, "completion_tokens": 100}
                }),
            ),
            true,
        ),
        (
            "anthropic_context_window_exceeded",
            MockReply::json(
                "200 OK",
                json!({
                    "choices": [{"message": {"content": "{\"findings\":[{\"severity\":\"info\""}, "finish_reason": "model_context_window_exceeded"}],
                    "usage": {"prompt_tokens": 200, "completion_tokens": 100}
                }),
            ),
            true,
        ),
    ];
    for (name, reply, expect_unread) in non_trigger_cases {
        let m = MultiMock::start(vec![reply, openai_ok("SENTINEL", 1, 1)]);
        let c = local_conn(Provider::OpenaiCompatible, m.base_url.clone());
        let out = ai::run_task(
            &project,
            &ir,
            &sources,
            findings_task,
            Some(scene_id),
            &c,
            None,
            None,
            &quick(),
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();
        assert!(!out.repair_attempted, "case {name} must not trigger repair");
        assert!(!out.repaired, "case {name} must not mark repaired");
        assert_eq!(m.requests().len(), 1, "case {name} sent extra request");
        if expect_unread {
            assert!(
                !out.unread.is_empty(),
                "case {name} must populate unread instead of silent no-issues"
            );
        }
    }

    // 2b. 空のコードフェンス（```json\n```）は ExplicitEmpty ではなく Unrecognized として扱い fail-closed を維持する。
    let m_fence = MultiMock::start(vec![
        openai_ok("```json\n```", 200, 5),
        openai_ok(r#"{"findings":[]}"#, 50, 5),
    ]);
    let c_fence = local_conn(Provider::OpenaiCompatible, m_fence.base_url.clone());
    let out_fence = ai::run_task(
        &project,
        &ir,
        &sources,
        findings_task,
        Some(scene_id),
        &c_fence,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(out_fence.repair_attempted);
    assert!(!out_fence.repaired);
    assert!(!out_fence.unread.is_empty());

    // 2c. 開きフェンスと同じ行に JSON がある応答も正しく読める。
    let (inline_findings, inline_unread) = ai::parse_findings(
        "```json {\"findings\":[{\"severity\":\"info\",\"message\":\"同行フェンス\"}]}\n```",
    );
    assert!(inline_unread.is_empty(), "{inline_unread:?}");
    assert_eq!(inline_findings.len(), 1);
    assert_eq!(inline_findings[0].message, "同行フェンス");

    // 2d. 空の volume オブジェクト {"volume":{"chars":null,"routes":null}} は Concept 修復を発動させない。
    let concept_task = &ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "draft_concept")
            .unwrap(),
    );
    let m_vol = MultiMock::start(vec![
        openai_ok(r#"{"volume":{"chars":null,"routes":null}}"#, 200, 10),
        openai_ok(r#"{"theme":"捏造"}"#, 50, 10),
    ]);
    let c_vol = local_conn(Provider::OpenaiCompatible, m_vol.base_url.clone());
    let out_vol = ai::run_task(
        &project,
        &ir,
        &sources,
        concept_task,
        None,
        &c_vol,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(!out_vol.repair_attempted);
    assert_eq!(m_vol.requests().len(), 1);

    // 2e. 修復応答がドメインフィルタ後に 0 件（before 欠落 Diff / 範囲外行 ID）なら採用しない。
    let m_bad_diff = MultiMock::start(vec![
        openai_ok("{broken diff", 200, 10),
        openai_ok(r#"{"proposals":[{"line":"a","after":"new"}]}"#, 80, 10),
    ]);
    let c_bad_diff = local_conn(Provider::OpenaiCompatible, m_bad_diff.base_url.clone());
    let mut plain_diff_task = ai::effective_tasks_for(&project)
        .into_iter()
        .find(|t| {
            t.output == TaskOutput::Diff
                && !t.context.contains(&ai::ContextItem::TargetEntry)
                && !t.context.contains(&ai::ContextItem::ImpactScope)
        })
        .unwrap();
    plain_diff_task.diff_scope = None;
    let out_bad_diff = ai::run_task(
        &project,
        &ir,
        &sources,
        &plain_diff_task,
        Some(scene_id),
        &c_bad_diff,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(out_bad_diff.repair_attempted);
    assert!(!out_bad_diff.repaired);
    assert!(!out_bad_diff.unread.is_empty());

    // 2f. SSE 修復呼び出しが途中で Server エラーになった場合も受信済みの課金トークンを合算する。
    let sse_repair_fail = concat!(
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":12}}\n\n",
        "data: {\"error\":{\"message\":\"stream aborted\"}}\n\n",
    );
    let m_sse_fail = MultiMock::start(vec![
        openai_ok("{broken", 10, 5),
        MockReply::sse(sse_repair_fail),
    ]);
    let c_sse_fail = local_conn(Provider::OpenaiCompatible, m_sse_fail.base_url.clone());
    let out_sse_fail = ai::run_task(
        &project,
        &ir,
        &sources,
        findings_task,
        Some(scene_id),
        &c_sse_fail,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(out_sse_fail.repair_attempted);
    assert!(!out_sse_fail.repaired);
    assert_eq!(out_sse_fail.completion.usage.input_tokens, 110);
    assert_eq!(out_sse_fail.completion.usage.output_tokens, 17);

    // 3. ドメインフィルタ後に 0 件になった場合（DiffScope::LineIds で範囲外行のみ返った場合）もリトライしない。
    let mut diff_task = ai::effective_tasks_for(&project)
        .into_iter()
        .find(|t| {
            t.output == TaskOutput::Diff
                && !t.context.contains(&ai::ContextItem::TargetEntry)
                && !t.context.contains(&ai::ContextItem::ImpactScope)
        })
        .unwrap();
    let index = scn_lang::index::build_index(&project, &ir);
    let first_line_id = index
        .line_ids
        .iter()
        .find(|l| l.location.scene == *scene_id)
        .unwrap()
        .id
        .clone();
    diff_task.diff_scope = Some(DiffScope::LineIds(vec![first_line_id]));
    let m_domain = MultiMock::start(vec![openai_ok(
        r#"{"proposals":[{"line":"zzzz","before":"a","after":"b","reason":"r"}]}"#,
        200,
        20,
    )]);
    let c_domain = local_conn(Provider::OpenaiCompatible, m_domain.base_url.clone());
    let out_domain = ai::run_task(
        &project,
        &ir,
        &sources,
        &diff_task,
        Some(scene_id),
        &c_domain,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(out_domain.proposals.is_empty());
    assert!(!out_domain.repair_attempted);
    assert_eq!(m_domain.requests().len(), 1);

    // 4. 元の壊れた応答が予算に収まらない場合は通知なしに切り詰めず修復を見送る。
    let huge_broken = format!("{{broken {}", "あ".repeat(12_000));
    let m_huge = MultiMock::start(vec![openai_ok(&huge_broken, 200, 1000)]);
    let mut c_huge = local_conn(Provider::OpenaiCompatible, m_huge.base_url.clone());
    c_huge.context_tokens = 8_192;
    let out_huge = ai::run_task(
        &project,
        &ir,
        &sources,
        findings_task,
        Some(scene_id),
        &c_huge,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(!out_huge.repair_attempted);
    assert_eq!(m_huge.requests().len(), 1);

    // 5. FieldCandidates の内側 fields が誤キー名のみなら MalformedItems で修復発動し、空 fields の修復案は不採用。
    let mut fc_task = ai::effective_tasks_for(&project)
        .into_iter()
        .find(|t| t.output == TaskOutput::FieldCandidates)
        .unwrap();
    let akari = project
        .bible
        .entries
        .iter()
        .find(|e| e.id == "akari")
        .unwrap();
    fc_task.target_entry = Some(EntryTarget {
        path: akari.path.clone(),
        partner: None,
        extra: Vec::new(),
    });
    let m_fc_ok = MultiMock::start(vec![
        openai_ok(
            r#"{"candidates":[{"title":"案1","fields":[{"name":"speech","val":"x"}]}]}"#,
            200,
            20,
        ),
        openai_ok(
            r#"{"candidates":[{"title":"案1","fields":[{"key":"speech","value":"語尾を明るくする"}]}]}"#,
            80,
            20,
        ),
    ]);
    let c_fc_ok = local_conn(Provider::OpenaiCompatible, m_fc_ok.base_url.clone());
    let out_fc_ok = ai::run_task(
        &project,
        &ir,
        &sources,
        &fc_task,
        None,
        &c_fc_ok,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(out_fc_ok.repair_attempted);
    assert!(out_fc_ok.repaired);
    assert_eq!(out_fc_ok.field_candidates.len(), 1);
    assert_eq!(out_fc_ok.field_candidates[0].fields.len(), 1);

    let m_fc_empty = MultiMock::start(vec![
        openai_ok(
            r#"{"candidates":[{"title":"案1","fields":[{"name":"speech"}]}]}"#,
            200,
            20,
        ),
        openai_ok(r#"{"candidates":[{"title":"案1","fields":[]}]}"#, 80, 10),
    ]);
    let c_fc_empty = local_conn(Provider::OpenaiCompatible, m_fc_empty.base_url.clone());
    let out_fc_empty = ai::run_task(
        &project,
        &ir,
        &sources,
        &fc_task,
        None,
        &c_fc_empty,
        None,
        None,
        &quick(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!(out_fc_empty.repair_attempted);
    assert!(!out_fc_empty.repaired);
    assert!(!out_fc_empty.unread.is_empty());
}

#[test]
fn t6_04_auto_mode_unreadable_inspect_and_repaired_stage_skip_autowrite() {
    let dir = temp_dir("auto-repair-safety");
    copy_dir_all(&houkago_root(), &dir);
    let file = "story/chapter99.scn";
    fs::write(
        dir.join(file),
        "# テスト章\n\n## 仮1 #s910\n---\nsummary: 屋上で話す\nstatus: stub\n---\n@エンディング normal\n",
    )
    .unwrap();
    let project = load_project(&dir).unwrap();
    let all_tasks = ai::project_tasks(&project);
    let mut task = all_tasks
        .iter()
        .find(|t| t.id == "draft_chapter")
        .unwrap()
        .clone();
    task.budget_tokens = Some(20_000);
    task.max_iterations = Some(2);

    // beats -> draft 成功 -> tone_check 壊れた応答 -> 修復も壊れた応答（fail-closed）-> setting_check は空配列。
    // max_iterations == 2 でも点検不能の通知で fix ループを回さず（全 5 呼び出しのまま）、
    // tone_check の読めなかった指摘が issues に明示記録され、消費トークンも合算される。
    let mock = MultiMock::start(vec![
        openai_ok("- 屋上で話す", 200, 20),
        openai_ok("灯「今日もいい天気だね」\n　風が吹いた。", 200, 40),
        openai_ok("壊れた指摘 {bad", 200, 20), // tone_check initial
        openai_ok("まだ壊れている {worse", 80, 10), // tone_check repair fail
        openai_ok(r#"{"findings":[]}"#, 200, 10), // setting_check ok
        openai_ok("SENTINEL_NO_FIX_LOOP", 1, 1),
    ]);
    let mut conn = local_conn(Provider::OpenaiCompatible, mock.base_url.clone());
    conn.context_tokens = 200_000;
    let mut h = TestAutoHost::new(&dir, conn, "draft_chapter");
    let outcome = ai::run_auto(&mut h, &task, file, &all_tasks, &AutoStages::default());
    assert_eq!(outcome.stopped, None, "{outcome:?}");
    assert_eq!(outcome.scenes.len(), 1);
    assert_eq!(outcome.scenes[0].iterations, 0);
    assert_eq!(
        mock.requests().len(),
        5,
        "unreadable check must not trigger fix loop"
    );
    // beats リクエストの system 指示は段階中立であり「書いた本文を .scn の形で返してください」と矛盾しない。
    let beats_sys = mock.requests()[0]["messages"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(beats_sys.contains("各段階の依頼に従って"), "{beats_sys}");
    // 読めなかった点検を通知なしに「問題なし」にしない。
    assert!(
        outcome.scenes[0]
            .issues
            .iter()
            .any(|i| i.contains("読めませんでした")),
        "expected explicit unreadable issue, got {:?}",
        outcome.scenes[0].issues
    );
    // 修復試行のトークン（80+10）も含めて全 5 呼び出しが合算されている。
    assert_eq!(
        outcome.tokens,
        (200 + 20) + (200 + 40) + (200 + 20) + (80 + 10) + (200 + 10)
    );

    // Concept と Entries の両段階が JSON 自動修復で救済された場合は、無人自動書き込みを行わず
    // stage.files（既存案）および stage.pending_entries（新規作成候補）へ残して確認へ回す。
    let dir2 = temp_dir("auto-repaired-stages-proposals");
    copy_dir_all(&houkago_root(), &dir2);
    fs::write(
        dir2.join("concept.md"),
        "---\nlogline: \"\"\ntheme: \"\"\n---\n",
    )
    .unwrap();
    fs::write(
        dir2.join(file),
        "# テスト章\n\n## 仮1 #s910\n---\nsummary: 屋上で話す\nstatus: stub\n---\n@エンディング normal\n",
    )
    .unwrap();
    let stages = AutoStages {
        concept: true,
        entries: true,
        entries_after: false,
    };

    let mock2 = MultiMock::start(vec![
        openai_ok(r#"{"unknown":"x"}"#, 200, 20), // draft_concept broken
        openai_ok(r#"{"logline":"修復案"}"#, 80, 15), // draft_concept repaired
        openai_ok(r#"{"entries":[{"bad":1}]}"#, 200, 20), // draft_entries broken
        openai_ok(
            r#"{"entries":[{"type":"character","id":"sora","name":"空","fields":[{"key":"first_person","value":"ぼく"}],"body":"新キャラ"}]}"#,
            80,
            20,
        ), // draft_entries repaired
        openai_ok("- 屋上で話す", 200, 20),       // beats s910
        openai_ok("灯「今日もいい天気だね」", 200, 30), // draft s910
        openai_ok(r#"{"findings":[]}"#, 200, 10), // tone_check
        openai_ok(r#"{"findings":[]}"#, 200, 10), // setting_check
    ]);
    let mut conn2 = local_conn(Provider::OpenaiCompatible, mock2.base_url.clone());
    conn2.context_tokens = 200_000;
    let mut h2 = TestAutoHost::new(&dir2, conn2, "draft_chapter");
    let outcome2 = ai::run_auto(&mut h2, &task, file, &all_tasks, &stages);
    assert_eq!(outcome2.stages.len(), 2);
    // Concept stage: written せず files[0].proposals に修復案が残る。
    assert_eq!(outcome2.stages[0].status, "skipped");
    assert_eq!(outcome2.stages[0].files.len(), 1);
    assert!(outcome2.stages[0].files[0].written.is_empty());
    assert_eq!(outcome2.stages[0].files[0].proposals.len(), 1);
    assert_eq!(outcome2.stages[0].files[0].proposals[0].key, "logline");
    assert!(
        outcome2.stages[0]
            .message
            .as_deref()
            .is_some_and(|m| m.contains("自動修復")),
        "expected repair skip message: {:?}",
        outcome2.stages[0].message
    );
    let concept_after = fs::read_to_string(dir2.join("concept.md")).unwrap();
    assert!(!concept_after.contains("修復案"));

    // Entries stage: 新規エントリは自動作成せず pending_entries に残る。
    assert_eq!(outcome2.stages[1].status, "skipped");
    assert!(outcome2.stages[1].created.is_empty());
    assert_eq!(outcome2.stages[1].pending_entries.len(), 1);
    assert_eq!(outcome2.stages[1].pending_entries[0].id, "sora");
    assert!(!dir2.join("bible/entries/character/sora.md").exists());

    // Step { step: "write" } 通知中のキャンセルでもファイルへの書き込みが起きない。
    let dir3 = temp_dir("auto-cancel-on-write-step");
    copy_dir_all(&houkago_root(), &dir3);
    let stub_before = "# テスト章\n\n## 仮1 #s910\n---\nsummary: 屋上で話す\nstatus: stub\n---\n@エンディング normal\n";
    fs::write(dir3.join(file), stub_before).unwrap();
    let mock3 = MultiMock::start(vec![
        openai_ok("- 屋上で話す", 100, 10),
        openai_ok("灯「今日もいい天気だね」", 100, 20),
        openai_ok(r#"{"findings":[]}"#, 100, 10),
        openai_ok(r#"{"findings":[]}"#, 100, 10),
    ]);
    let mut conn3 = local_conn(Provider::OpenaiCompatible, mock3.base_url.clone());
    conn3.context_tokens = 200_000;
    let mut h3 = TestAutoHost::new(&dir3, conn3, "draft_chapter");
    h3.cancel_on_write_step = true;
    let outcome3 = ai::run_auto(&mut h3, &task, file, &all_tasks, &AutoStages::default());
    assert_eq!(outcome3.stopped.as_deref(), Some("取り消しました"));
    assert_eq!(outcome3.scenes[0].status, "skipped");
    assert_eq!(fs::read_to_string(dir3.join(file)).unwrap(), stub_before);

    // Concept 段階の MalformedItems が修復失敗したとき、空下書きで status="written" にせず "failed" にする。
    let dir4 = temp_dir("auto-malformed-stage-fails");
    copy_dir_all(&houkago_root(), &dir4);
    fs::write(dir4.join(file), stub_before).unwrap();
    let mock4 = MultiMock::start(vec![
        openai_ok(r#"{"unknown":"x"}"#, 100, 10),
        openai_ok(r#"{"still_unknown":"y"}"#, 50, 10),
        openai_ok("- 屋上で話す", 100, 10),
        openai_ok("灯「今日もいい天気だね」", 100, 20),
        openai_ok(r#"{"findings":[]}"#, 100, 10),
        openai_ok(r#"{"findings":[]}"#, 100, 10),
    ]);
    let mut conn4 = local_conn(Provider::OpenaiCompatible, mock4.base_url.clone());
    conn4.context_tokens = 200_000;
    let mut h4 = TestAutoHost::new(&dir4, conn4, "draft_chapter");
    let outcome4 = ai::run_auto(
        &mut h4,
        &task,
        file,
        &all_tasks,
        &AutoStages {
            concept: true,
            entries: false,
            entries_after: false,
        },
    );
    assert_eq!(outcome4.stages[0].status, "failed");

    // 5. auto.rs: 修復された指摘に行ID（line）が 1 件も無ければ採用せず、点検不能の警告を issues に残す。
    let dir5 = temp_dir("auto-lineless-repair-rejected");
    copy_dir_all(&houkago_root(), &dir5);
    fs::write(dir5.join(file), stub_before).unwrap();
    let mock5 = MultiMock::start(vec![
        openai_ok("- 屋上で話す", 100, 10),
        openai_ok("灯「今日もいい天気だね」", 100, 20),
        openai_ok("壊れた指摘 {bad", 100, 15), // tone_check broken
        openai_ok(
            r#"{"findings":[{"severity":"warning","message":"行IDなしの修復指摘"}]}"#,
            60,
            15,
        ), // tone_check repair has no `line` -> must be rejected
        openai_ok(r#"{"findings":[]}"#, 100, 10), // setting_check ok
        openai_ok("SENTINEL_NO_FIX", 1, 1),
    ]);
    let mut conn5 = local_conn(Provider::OpenaiCompatible, mock5.base_url.clone());
    conn5.context_tokens = 200_000;
    let mut h5 = TestAutoHost::new(&dir5, conn5, "draft_chapter");
    let outcome5 = ai::run_auto(&mut h5, &task, file, &all_tasks, &AutoStages::default());
    assert_eq!(outcome5.stopped, None, "{outcome5:?}");
    assert_eq!(outcome5.scenes[0].iterations, 0);
    assert_eq!(mock5.requests().len(), 5);
    assert!(
        outcome5.scenes[0]
            .issues
            .iter()
            .any(|i| i.contains("読めませんでした")),
        "line-less repair must preserve unreadable check warning: {:?}",
        outcome5.scenes[0].issues
    );

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir2);
    let _ = fs::remove_dir_all(&dir3);
    let _ = fs::remove_dir_all(&dir4);
    let _ = fs::remove_dir_all(&dir5);
}
