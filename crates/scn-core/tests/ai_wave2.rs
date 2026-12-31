//! Phase 6 Wave 2（T6-07〜T6-10、D104）の Rust コア結合テスト。
//!
//! - T6-07：役割別プロファイル（不変オーバーレイ・3 状態 `EffortOverride`・`expected_via`/`expected_provider` 保護・
//!   優先順位・送信無効クラウド×仮モデル非フォールバック・`execution_signature`）
//! - T6-08：`.cache/` 安全トランザクション（作品内シンボリックリンク拒否・`upsert_summary` 並列ロストゼロ・
//!   `ai-history.json` ローテーション・256 KiB 超非切り詰め省略・破損保護・`resolve_stored_findings` 陳腐化検知）
//! - T6-10：`SceneJob`/`ProjectJob` 分離・`Summary` 先行・`input_digest` 再開検証（設定DB変更検知）・
//!   読取不能 `Failed` 扱い・致命停止＆連続 3 回サーキットブレーカー・履歴差分集計

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use scn_core::ai::{
    self, AiHistoryRecord, BatchCheckpoint, BatchHost, BatchItemStatus, BatchOptions,
    BatchProgressEvent, BatchScope, BatchTaskEligibility, CallOptions, Connection, ContextSources,
    Effort, EffortOverride, Finding, FindingSeverity, HistoryPayload, HistoryRecordKind,
    HistoryTarget, KeyError, KeyStore, MachineSettings, ModelRole, Override, Provider, RoleProfile,
    RunTargetOverride, TaskConnectionSource, TaskLevel, TaskOutput, Usage, Via,
    append_history_record, build_history_record, classify_batch_task, clear_batch_checkpoint,
    clear_history, default_role_for_task, delete_history_entry, plan_batch, read_batch_checkpoint,
    read_history_entry, read_history_list, read_machine_settings, resolve_batch_findings,
    resolve_stored_findings, resolve_target_override, restore_summary_entry, role_statuses_for,
    run_batch_plan, save_batch_checkpoint, task_connection_detailed_with_keys,
    task_connection_name, upsert_summary, write_machine_settings,
};
use scn_core::project::{AiConnectionDecl, Project, Settings};
use scn_core::{analyze, load_project};
use serde_json::json;

#[derive(Default)]
struct MemoryKeys {
    map: BTreeMap<String, String>,
    fail: bool,
}

impl KeyStore for MemoryKeys {
    fn get(&self, account: &str) -> Result<Option<String>, KeyError> {
        if self.fail {
            return Err(KeyError::new("keychain unavailable"));
        }
        Ok(self.map.get(account).cloned())
    }
    fn set(&self, _account: &str, _key: &str) -> Result<(), KeyError> {
        Ok(())
    }
    fn delete(&self, _account: &str) -> Result<(), KeyError> {
        Ok(())
    }
}

fn temp_dir(name: &str) -> PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("scn-wave2-{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct MockServer {
    base_url: String,
    handle: Option<thread::JoinHandle<Vec<String>>>,
}

impl MockServer {
    fn start(responses: Vec<(u16, String)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut queue: VecDeque<(u16, String)> = responses.into();
        let handle = thread::spawn(move || {
            let mut bodies = Vec::new();
            while let Some((status, body)) = queue.pop_front() {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let mut content_len = 0usize;
                let mut header_end = None;
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if header_end.is_none()
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                header_end = Some(pos + 4);
                                let headers = String::from_utf8_lossy(&buf[..pos]);
                                for line in headers.lines() {
                                    if let Some((k, v)) = line.split_once(':')
                                        && k.eq_ignore_ascii_case("content-length")
                                    {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                            if let Some(end) = header_end
                                && buf.len() >= end + content_len
                            {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                if let Some(end) = header_end {
                    let req_body = String::from_utf8_lossy(&buf[end..]).into_owned();
                    bodies.push(req_body);
                }
                let reason = match status {
                    200 => "OK",
                    401 => "Unauthorized",
                    _ => "Internal Server Error",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
            bodies
        });
        Self {
            base_url: format!("http://{addr}/v1"),
            handle: Some(handle),
        }
    }

    fn finish(mut self) -> Vec<String> {
        self.handle
            .take()
            .map(|h| h.join().unwrap())
            .unwrap_or_default()
    }
}

fn openai_json_reply(content: &str, prompt_tokens: u64, cached_tokens: u64) -> (u16, String) {
    (
        200,
        json!({
            "id": "chatcmpl-wave2",
            "choices": [{
                "index": 0,
                "message": { "role": "assistant", "content": content },
                "finish_reason": "stop"
            }],
            "usage": {
                "prompt_tokens": prompt_tokens,
                "completion_tokens": 40,
                "prompt_tokens_details": { "cached_tokens": cached_tokens }
            }
        })
        .to_string(),
    )
}

fn sample_batch_project(base_url: &str) -> (PathBuf, Project) {
    let dir = temp_dir("batch");
    fs::create_dir_all(dir.join("story")).unwrap();
    fs::create_dir_all(dir.join("bible/types")).unwrap();
    fs::create_dir_all(dir.join("bible/entries/character")).unwrap();
    fs::write(
        dir.join("project.toml"),
        format!(
            "format_version = 0\ntitle = \"バッチ検証\"\nstart_scene = \"s010\"\n\n[ai.local]\nprovider = \"openai-compatible\"\nbase_url = \"{base_url}\"\nmodel = \"test-local\"\ncontext_tokens = 32768\n"
        ),
    )
    .unwrap();
    fs::write(dir.join("concept.md"), "企画書の本文です。\n").unwrap();
    fs::write(dir.join("style.md"), "文体の見本です。\n").unwrap();
    fs::write(
        dir.join("bible/types/character.yaml"),
        "name: キャラクター\nbuiltin: character\nfields:\n  - key: name\n    label: 名前\n    type: string\n  - key: speech\n    label: 口調\n    type: text\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/entries/character/akari.md"),
        "---\nid: akari\nname: 灯\nspeech: 元気でくだけた口調\n---\n幼なじみ。\n",
    )
    .unwrap();
    fs::write(
        dir.join("story/chapter01.scn"),
        "# 第1章\n\n## 導入 #s010\n---\nroute: common\n---\n灯「おはよう！」 ^aa01\n-> s020\n\n## 屋上 #s020\n---\nroute: akari\n---\n灯「いい天気だね」 ^bb01\n-> s030\n\n## 未執筆スタブ #s030\n---\nroute: akari\nstatus: stub\n---\n@エンディング normal\n",
    )
    .unwrap();
    let project = load_project(&dir).unwrap();
    (dir, project)
}

#[test]
fn t6_07_role_profiles_overlay_priority_via_isolation_and_blocked_cloud_guards() {
    let dir = temp_dir("roles");
    let toml_path = dir.join("ai.toml");

    // 1. 全 31 組み込みタスクの既定役割分類が意図どおりに分かれる。
    let builtins = ai::builtin_tasks();
    assert_eq!(builtins.len(), 31);
    let role_of = |id: &str| {
        let t = builtins.iter().find(|t| t.id == id).unwrap();
        default_role_for_task(t)
    };
    assert_eq!(role_of("scene_summary"), ModelRole::Fast);
    assert_eq!(role_of("wording_check"), ModelRole::Fast);
    assert_eq!(role_of("rephrase"), ModelRole::Fast);
    assert_eq!(role_of("draft_stub"), ModelRole::Writing);
    assert_eq!(role_of("continue_scene"), ModelRole::Writing);
    assert_eq!(role_of("tone_check"), ModelRole::Precise);
    assert_eq!(role_of("setting_check"), ModelRole::Precise);
    assert_eq!(role_of("finding_fix_scene"), ModelRole::Precise);

    // 2. 共有接続先 `cloud` に 3 役割のオーバーレイ（model・EffortOverride::Off/Medium/High・予算）を割り当てても互いに干渉しない。
    let mut machine = MachineSettings::default();
    machine.set_override(
        "cloud",
        Override {
            provider: Some(Provider::Anthropic),
            model: Some("claude-sonnet-4-6".to_owned()),
            effort: Some(Effort::High),
            ..Override::default()
        },
    );
    machine.set_override(
        "local",
        Override {
            model: Some("qwen3".to_owned()),
            ..Override::default()
        },
    );
    machine.set_role_profile(
        ModelRole::Fast,
        RoleProfile {
            connection: Some("cloud".to_owned()),
            model: Some("claude-haiku-4-5".to_owned()),
            expected_via: Some(Via::Api),
            expected_provider: Some(Provider::Anthropic),
            effort: EffortOverride::Off,
            context_tokens: Some(64_000),
            output_tokens: Some(2_048),
        },
    );
    machine.set_role_profile(
        ModelRole::Precise,
        RoleProfile {
            connection: Some("cloud".to_owned()),
            model: Some("claude-opus-4-6".to_owned()),
            expected_via: Some(Via::Api),
            expected_provider: Some(Provider::Anthropic),
            effort: EffortOverride::High,
            context_tokens: None,
            output_tokens: None,
        },
    );
    write_machine_settings(&toml_path, &machine).unwrap();
    let (loaded, problem) = read_machine_settings(&toml_path);
    assert_eq!(problem, None);
    assert_eq!(loaded, machine);

    // 未知の役割キーが ai.toml にあっても全体読込を壊さない。
    let raw = fs::read_to_string(&toml_path).unwrap();
    fs::write(
        &toml_path,
        format!("{raw}\n[roles.future_role]\nconnection = \"cloud\"\n"),
    )
    .unwrap();
    let (loaded_future, problem_future) = read_machine_settings(&toml_path);
    assert_eq!(problem_future, None);
    assert_eq!(loaded_future.roles.len(), 2);

    // 同一タスクへ model と role を同時指定した手編集 TOML は fail-closed。
    fs::write(
        &toml_path,
        "[tasks.tone_check]\nmodel = \"local\"\nrole = \"precise\"\n",
    )
    .unwrap();
    let (_, dual_problem) = read_machine_settings(&toml_path);
    assert!(
        dual_problem
            .as_deref()
            .is_some_and(|m| m.contains("同時に書かれています")),
        "{dual_problem:?}"
    );

    let mut keys = MemoryKeys::default();
    keys.map.insert(
        "anthropic https://api.anthropic.com/v1".to_owned(),
        "sk-test".to_owned(),
    );
    let settings = Settings::default();
    let summary_task = builtins.iter().find(|t| t.id == "scene_summary").unwrap();
    let tone_task = builtins.iter().find(|t| t.id == "tone_check").unwrap();
    let draft_task = builtins.iter().find(|t| t.id == "draft_stub").unwrap();

    // Fast 役割は Off で effort=None・haiku・64K、Precise 役割は High・opus・200K。Writing は未割当のため従来どおり。
    let fast_res =
        task_connection_detailed_with_keys(&settings, &machine, &keys, None, summary_task);
    assert_eq!(fast_res.source, Some(TaskConnectionSource::Role));
    assert_eq!(fast_res.effective_role, Some(ModelRole::Fast));
    let fast_conn = fast_res.connection.unwrap();
    assert_eq!(fast_conn.model, "claude-haiku-4-5");
    assert_eq!(fast_conn.effort, None);
    assert_eq!(fast_conn.context_tokens, 64_000);

    let precise_res =
        task_connection_detailed_with_keys(&settings, &machine, &keys, None, tone_task);
    assert_eq!(precise_res.source, Some(TaskConnectionSource::Role));
    let precise_conn = precise_res.connection.unwrap();
    assert_eq!(precise_conn.model, "claude-opus-4-6");
    assert_eq!(precise_conn.effort, Some(Effort::High));
    assert_ne!(
        fast_conn.execution_signature(),
        precise_conn.execution_signature()
    );

    let writing_res =
        task_connection_detailed_with_keys(&settings, &machine, &keys, None, draft_task);
    assert_eq!(writing_res.source, Some(TaskConnectionSource::Task));
    assert_eq!(writing_res.effective_role, None);

    // 3. 優先順位：個別役割上書き > 一括接続先 > 役割プロファイル。
    let mut prio = machine.clone();
    prio.set_active_connection(Some("local"));
    let under_global = task_connection_detailed_with_keys(&settings, &prio, &keys, None, tone_task);
    assert_eq!(under_global.source, Some(TaskConnectionSource::Global));
    assert_eq!(under_global.connection.unwrap().name, "local");

    prio.set_task_role("tone_check", Some(ModelRole::Fast));
    assert_eq!(prio.task_override_count(), 1);
    let under_task_role =
        task_connection_detailed_with_keys(&settings, &prio, &keys, None, tone_task);
    assert_eq!(under_task_role.source, Some(TaskConnectionSource::Machine));
    assert_eq!(under_task_role.effective_role, Some(ModelRole::Fast));
    assert_eq!(
        under_task_role.connection.unwrap().model,
        "claude-haiku-4-5"
    );
    assert_eq!(
        task_connection_name(&[], &prio, tone_task),
        Some(("cloud".to_owned(), TaskConnectionSource::Machine))
    );

    // 4. API⇔CLI 切替（expected_via 不一致）時は fail-closed で誤送信を阻止する。
    let mut switched = machine.clone();
    switched.set_via("cloud", Via::Codex, None);
    let mismatch = task_connection_detailed_with_keys(&settings, &switched, &keys, None, tone_task);
    assert!(
        mismatch
            .connection
            .as_ref()
            .is_err_and(|e| e.contains("呼び方")),
        "{:?}",
        mismatch.connection
    );

    // 5. 既存の送信無効クラウド×仮モデル複合ケースで別クラウドへ絶対フォールバックしない。
    let blocked_settings = Settings {
        ai: vec![
            AiConnectionDecl {
                name: "cloud".to_owned(),
                provider: Some("anthropic".to_owned()),
                model: Some("[未設定]".to_owned()),
                ..AiConnectionDecl::default()
            },
            AiConnectionDecl {
                name: "cloud2".to_owned(),
                provider: Some("openai-compatible".to_owned()),
                base_url: Some("https://api.openai.com/v1".to_owned()),
                model: Some("gpt-4.1".to_owned()),
                ..AiConnectionDecl::default()
            },
        ],
        ..Settings::default()
    };
    let mut blocked_machine = MachineSettings::default();
    blocked_machine.set_cloud_allowed("anthropic https://api.anthropic.com/v1", false);
    let cloud_only_task = builtins.iter().find(|t| t.id == "thin_branches").unwrap();
    let blocked_res = task_connection_detailed_with_keys(
        &blocked_settings,
        &blocked_machine,
        &keys,
        None,
        cloud_only_task,
    );
    // local が無いので別クラウド `cloud2` へ逃げずエラーになる。
    assert!(
        blocked_res.connection.is_err(),
        "blocked cloud must never fall back to another cloud: {:?}",
        blocked_res.connection
    );

    // 6. resolve_target_override：未割当役割はエラー、role_statuses_for は local_task_names を含む。
    assert!(
        resolve_target_override(
            &settings,
            &machine,
            Some(&keys),
            &RunTargetOverride::Role {
                role: ModelRole::Writing
            }
        )
        .is_err()
    );
    let (statuses, key_prob) = role_statuses_for(&settings, &machine, &keys, &builtins);
    assert_eq!(key_prob, None);
    let fast_status = statuses.iter().find(|s| s.role == ModelRole::Fast).unwrap();
    assert_eq!(
        fast_status.effective_model.as_deref(),
        Some("claude-haiku-4-5")
    );
    assert!(
        fast_status
            .local_task_names
            .iter()
            .any(|n| n.contains("要約"))
    );
}

#[test]
fn t6_08_cache_symlink_rejection_transactional_upsert_summary_and_history_lifecycle() {
    let dir = temp_dir("history");
    let concept = dir.join("concept.md");
    fs::write(&concept, "大切な企画書\n").unwrap();

    // 1. 作品内シンボリックリンク別名を拒否し、リンク先（concept.md）を絶対に上書きしない。
    #[cfg(unix)]
    {
        fs::create_dir_all(dir.join(".cache")).unwrap();
        std::os::unix::fs::symlink(&concept, dir.join(".cache/ai-history.json")).unwrap();
        let rec = AiHistoryRecord {
            id: "h-sym".to_owned(),
            at: "2026-12-30T00:00:00Z".to_owned(),
            group_id: None,
            task_id: "tone_check".to_owned(),
            task_name: "口調チェック".to_owned(),
            task_level: TaskLevel::Review,
            task_output: TaskOutput::Findings,
            target: HistoryTarget::Project,
            target_label: None,
            connection: "local".to_owned(),
            model: "m".to_owned(),
            role: None,
            via: Some(Via::Api),
            effort: None,
            kind: HistoryRecordKind::Normal,
            status: "指摘なし".to_owned(),
            usage: Usage::default(),
            elapsed_ms: 10,
            repaired: false,
            error: None,
            payload_omitted: false,
            payload: None,
        };
        let err = append_history_record(&dir, rec).unwrap_err();
        assert!(err.contains("シンボリックリンク"), "{err}");
        assert_eq!(fs::read_to_string(&concept).unwrap(), "大切な企画書\n");
        fs::remove_file(dir.join(".cache/ai-history.json")).unwrap();
    }

    // 2. 複数スレッドからの同時 upsert_summary で 1 件も更新ロストしない。
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let root = dir.clone();
            thread::spawn(move || {
                upsert_summary(
                    &root,
                    &format!("s{i:03}"),
                    &format!("## シーン {i} #s{i:03}\n本文 {i}"),
                    &format!("要約 {i}"),
                )
                .unwrap();
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let sources = ai::read_sources(&dir);
    assert_eq!(sources.summaries.scenes.len(), 8);
    // restore_summary_entry で 1 件削除できる。
    let after_restore = restore_summary_entry(&dir, "s000", None).unwrap();
    assert_eq!(after_restore.scenes.len(), 7);

    // 3. 256 KiB 超の単一ペイロードは途中切り詰めせず payload_omitted=true のメタ専用にする。
    let giant = "あ".repeat(120_000); // > 360 KiB UTF-8
    let big_rec = AiHistoryRecord {
        id: "h-big".to_owned(),
        at: "2026-12-30T00:00:01Z".to_owned(),
        group_id: None,
        task_id: "draft_plot".to_owned(),
        task_name: "あらすじ".to_owned(),
        task_level: TaskLevel::Propose,
        task_output: TaskOutput::Plot,
        target: HistoryTarget::Plot {
            route: Some("akari".to_owned()),
            at: None,
        },
        target_label: Some("ルート：akari".to_owned()),
        connection: "cloud".to_owned(),
        model: "claude-sonnet".to_owned(),
        role: Some(ModelRole::Writing),
        via: Some(Via::Api),
        effort: Some(Effort::Medium),
        kind: HistoryRecordKind::Normal,
        status: "あらすじ案あり".to_owned(),
        usage: Usage {
            input_tokens: 1000,
            output_tokens: 500,
            cached_input_tokens: 800,
            cache_creation_input_tokens: 0,
            estimated: false,
        },
        elapsed_ms: 1200,
        repaired: false,
        error: None,
        payload_omitted: false,
        payload: Some(HistoryPayload::Plot {
            text: giant,
            route: Some("akari".to_owned()),
        }),
    };
    append_history_record(&dir, big_rec).unwrap();
    let fetched_big = read_history_entry(&dir, "h-big").unwrap().unwrap();
    assert!(fetched_big.payload_omitted);
    assert!(fetched_big.payload.is_none());

    // 4. 105 件追加して 100 件上限へローテーションされ、軽量一覧と統計・削除・破損保護＆クリアが正しく動く。
    for i in 0..105usize {
        let rec = AiHistoryRecord {
            id: format!("h-{i:03}"),
            at: "2026-12-30T00:00:02Z".to_owned(),
            group_id: None,
            task_id: "tone_check".to_owned(),
            task_name: "口調チェック".to_owned(),
            task_level: TaskLevel::Review,
            task_output: TaskOutput::Findings,
            target: HistoryTarget::Scene {
                scene: "s010".to_owned(),
                file: Some("story/chapter01.scn".to_owned()),
                lang: None,
            },
            target_label: Some("導入（s010）".to_owned()),
            connection: "local".to_owned(),
            model: "qwen3".to_owned(),
            role: Some(ModelRole::Precise),
            via: Some(Via::Api),
            effort: None,
            kind: HistoryRecordKind::Normal,
            status: "指摘なし".to_owned(),
            usage: Usage {
                input_tokens: 100,
                output_tokens: 20,
                cached_input_tokens: 50,
                cache_creation_input_tokens: 0,
                estimated: false,
            },
            elapsed_ms: 100,
            repaired: false,
            error: None,
            payload_omitted: false,
            payload: Some(HistoryPayload::Findings { findings: vec![] }),
        };
        append_history_record(&dir, rec).unwrap();
    }
    let list = read_history_list(&dir);
    assert_eq!(list.problem, None);
    assert_eq!(list.entries.len(), 100);
    assert_eq!(list.entries[0].id, "h-104");
    assert_eq!(list.stats.input_tokens, 10_000);
    assert_eq!(list.stats.cached_input_tokens, 5_000);
    assert!(delete_history_entry(&dir, "h-104").unwrap());
    assert_eq!(read_history_list(&dir).entries.len(), 99);

    // 破損ファイルは上書きせず fail-closed、clear_history は安全に削除できる。
    fs::write(dir.join(".cache/ai-history.json"), "{broken json").unwrap();
    let corrupt_list = read_history_list(&dir);
    assert!(corrupt_list.problem.is_some());
    assert!(append_history_record(&dir, fetched_big).is_err());
    clear_history(&dir).unwrap();
    assert_eq!(read_history_list(&dir).problem, None);

    // 5. resolve_stored_findings が本文変更・シーン移動・欠落を陳腐化として検知する。
    let (pdir, project) = sample_batch_project("http://127.0.0.1:9/v1");
    let ir = analyze(&project);
    let stored = ai::capture_stored_findings(
        &project,
        &ir,
        &[Finding {
            line: Some("aa01".to_owned()),
            scene: Some("s010".to_owned()),
            severity: FindingSeverity::Warning,
            message: "口調の違和感".to_owned(),
            file: Some("story/chapter01.scn".to_owned()),
            span: Some(
                scn_core::index::build_index(&project, &ir)
                    .line_ids
                    .iter()
                    .find(|l| l.id == "aa01")
                    .unwrap()
                    .location
                    .span,
            ),
            unresolved: false,
        }],
    );
    let fresh_res = resolve_stored_findings(&project, &ir, &stored);
    assert!(!fresh_res[0].stale);
    // 対象行の本文を書き換えると stale=true になる。
    let mut edited = project.clone();
    edited.files[0].text = edited.files[0]
        .text
        .replace("灯「おはよう！」 ^aa01", "灯「こんばんは」 ^aa01");
    let edited_ir = analyze(&edited);
    let stale_res = resolve_stored_findings(&edited, &edited_ir, &stored);
    assert!(stale_res[0].stale);
    assert!(stale_res[0].stale_reason.as_deref().is_some());
    let _ = fs::remove_dir_all(&pdir);
    let _ = fs::remove_dir_all(&dir);
}

struct TestBatchHost {
    root: PathBuf,
    project: Project,
    machine: MachineSettings,
    keys: MemoryKeys,
    events: Vec<BatchProgressEvent>,
    batch_id: Option<String>,
}

impl BatchHost for TestBatchHost {
    fn resolve_and_verify_connection(
        &mut self,
        task: &ai::AiTask,
        expected_signature: &str,
    ) -> Result<(Connection, Option<String>, Option<ModelRole>), String> {
        let detailed = task_connection_detailed_with_keys(
            &self.project.settings,
            &self.machine,
            &self.keys,
            None,
            task,
        );
        let conn = detailed.connection?;
        if conn.execution_signature() != expected_signature {
            return Err("実行中に接続先が変わりました".to_owned());
        }
        Ok((conn, None, detailed.effective_role))
    }

    fn persist_summary(
        &mut self,
        scene_id: &str,
        source: &str,
        summary: &str,
    ) -> Result<(), String> {
        upsert_summary(&self.root, scene_id, source, summary).map(|_| ())
    }

    fn reload_sources(&mut self) -> ContextSources {
        ai::read_sources(&self.root)
    }

    fn save_checkpoint(&mut self, checkpoint: &BatchCheckpoint) -> Result<(), String> {
        let res = save_batch_checkpoint(&self.root, checkpoint, self.batch_id.as_deref());
        if res.is_ok() {
            self.batch_id = Some(checkpoint.batch_id.clone());
        }
        res
    }

    fn emit_progress(&mut self, event: BatchProgressEvent) {
        self.events.push(event);
    }
}

#[test]
fn t6_10_batch_plan_summary_first_resume_digest_unreadable_and_circuit_breaker() {
    // 1. classify_batch_task：SceneBatch vs ProjectBatch（thin_branches）vs NotEligible。
    let builtins = ai::builtin_tasks();
    let elig = |id: &str| classify_batch_task(builtins.iter().find(|t| t.id == id).unwrap());
    assert_eq!(elig("tone_check"), BatchTaskEligibility::SceneBatch);
    assert_eq!(elig("setting_check"), BatchTaskEligibility::SceneBatch);
    assert_eq!(elig("wording_check"), BatchTaskEligibility::SceneBatch);
    assert_eq!(elig("scene_summary"), BatchTaskEligibility::SceneBatch);
    assert_eq!(elig("thin_branches"), BatchTaskEligibility::ProjectBatch);
    assert_eq!(elig("finding_fix_scene"), BatchTaskEligibility::NotEligible);
    assert_eq!(elig("draft_stub"), BatchTaskEligibility::NotEligible);

    // 2. 実モックサーバーで Summary 先行 → tone_check（2 シーン：うち 1 件は読取不能→Failed）→ thin_branches（1 回）を検証。
    let server = MockServer::start(vec![
        // scene_summary s010, s020
        openai_json_reply("朝の導入シーン。", 200, 0),
        openai_json_reply("屋上で天気を話す。", 200, 150),
        // tone_check s010（正常指摘 1 件）, s020（読取不能応答 → 修復でも読取不能）
        openai_json_reply(
            &json!({"findings": [{"line": "aa01", "severity": "warning", "message": "語尾が強い"}]}).to_string(),
            300,
            200,
        ),
        openai_json_reply("これは壊れた出力です", 300, 200),
        openai_json_reply("まだ壊れた出力です", 100, 0),
        // thin_branches（ProjectJob 1 回）
        openai_json_reply(&json!({"findings": []}).to_string(), 400, 0),
    ]);
    let (dir, project) = sample_batch_project(&server.base_url);
    let ir = analyze(&project);
    let sources = ai::read_sources(&dir);
    let machine = MachineSettings::default();
    let keys = MemoryKeys::default();

    // thin_branches は Chapter 範囲では拒否される。
    let bad_scope = plan_batch(
        &project,
        &ir,
        &sources,
        &machine,
        &keys,
        BatchScope::Chapter {
            file: "story/chapter01.scn".to_owned(),
        },
        &["thin_branches".to_owned()],
        BatchOptions::default(),
        None,
    );
    assert!(bad_scope.is_err());

    // 意図的に tone_check → thin_branches → scene_summary の順で渡しても、Summary 先行 → Scene Findings → ProjectJob へ整列される。
    let plan = plan_batch(
        &project,
        &ir,
        &sources,
        &machine,
        &keys,
        BatchScope::Project,
        &[
            "tone_check".to_owned(),
            "thin_branches".to_owned(),
            "scene_summary".to_owned(),
        ],
        BatchOptions::default(),
        None,
    )
    .unwrap();
    assert_eq!(
        plan.task_ids,
        vec!["scene_summary", "tone_check", "thin_branches"]
    );
    // s030 はスタブのため skip_stubs=true で除外され、2 + 2 + 1 = 5 ジョブ。
    assert_eq!(plan.total_jobs, 5);
    assert_eq!(plan.run_jobs, 5);

    let cancel = AtomicBool::new(false);
    let mut host = TestBatchHost {
        root: dir.clone(),
        project: project.clone(),
        machine: machine.clone(),
        keys: MemoryKeys::default(),
        events: Vec::new(),
        batch_id: None,
    };
    let outcome = run_batch_plan(
        &project,
        &ir,
        sources,
        &plan,
        None,
        &CallOptions::default(),
        &cancel,
        &mut host,
    );
    let _reqs = server.finish();
    assert_eq!(outcome.stopped, None);
    // 要約 2 件は .cache/summaries.json へ永続化済み。
    let fresh_sources = ai::read_sources(&dir);
    assert_eq!(fresh_sources.summaries.scenes.len(), 2);
    // s010 tone_check は Done（指摘 1 件）、s020 tone_check は読取不能なので Failed（絶対に Done にしない！）。
    assert_eq!(
        outcome.checkpoint.items["tone_check\ts010"].status,
        BatchItemStatus::Done
    );
    assert!(matches!(
        outcome.checkpoint.items["tone_check\ts020"].status,
        BatchItemStatus::Failed { ref code, .. } if code == "unreadable"
    ));
    let resolved = resolve_batch_findings(&project, &ir, &outcome.checkpoint);
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].resolved.finding.message, "語尾が強い");

    // 3. 再開計画：未変更 Done（4 件）は再利用スキップ、Failed（s020 tone_check）だけ再実行される。
    let loaded_cp = read_batch_checkpoint(&dir).unwrap().unwrap();
    let resume_plan = plan_batch(
        &project,
        &ir,
        &fresh_sources,
        &machine,
        &keys,
        BatchScope::Project,
        &plan.task_ids,
        BatchOptions::default(),
        Some(&loaded_cp),
    )
    .unwrap();
    assert_eq!(resume_plan.reused_jobs, 4);
    assert_eq!(resume_plan.run_jobs, 1);

    // 4. キャラの口調設定（bible）を変更すると、シーン本文の scene_hash は同じでも input_digest が変わり tone_check が再実行対象になる。
    fs::write(
        dir.join("bible/entries/character/akari.md"),
        "---\nid: akari\nname: 灯\nspeech: 丁寧な敬語口調\n---\n幼なじみ。\n",
    )
    .unwrap();
    let edited_project = load_project(&dir).unwrap();
    let edited_ir = analyze(&edited_project);
    let resume_after_bible = plan_batch(
        &edited_project,
        &edited_ir,
        &fresh_sources,
        &machine,
        &keys,
        BatchScope::Project,
        &["tone_check".to_owned()],
        BatchOptions::default(),
        Some(&loaded_cp),
    )
    .unwrap();
    assert_eq!(
        resume_after_bible.run_jobs, 2,
        "changing character speech must invalidate tone_check input_digest"
    );

    // 5. 履歴投影ヘルパーが正常に動作し、チェックポイント削除も成功する。
    let sample_task = builtins.iter().find(|t| t.id == "tone_check").unwrap();
    let dummy_conn = Connection {
        name: "local".to_owned(),
        provider: Provider::OpenaiCompatible,
        base_url: "http://127.0.0.1:11434/v1".to_owned(),
        model: "qwen3".to_owned(),
        cloud: false,
        endpoint: "openai-compatible http://127.0.0.1:11434/v1".to_owned(),
        allowed: true,
        confirm_before_send: false,
        context_tokens: 32_768,
        output_tokens: None,
        structured_output: true,
        effort: None,
        via: Via::Api,
        cli: None,
    };
    let dummy_outcome = ai::RunOutcome {
        task: "tone_check".to_owned(),
        scene: Some("s010".to_owned()),
        connection: "local".to_owned(),
        model: "qwen3".to_owned(),
        findings: vec![],
        summary: None,
        proposals: vec![],
        draft: vec![],
        branches: vec![],
        skeleton: vec![],
        ideas: vec![],
        idea_candidates: vec![],
        concept: None,
        entries: None,
        plot: None,
        plot_candidates: vec![],
        field_candidates: vec![],
        entry_questions: vec![],
        dialogue: None,
        impact_findings: vec![],
        continuation_candidates: vec![],
        translations: vec![],
        missing_line_ids: vec![],
        acting_notes: vec![],
        unread: vec![],
        text: String::new(),
        completion: ai::Completion::default(),
        repaired: false,
        repair_attempted: false,
        fixed_prefix: false,
        input_digest: String::new(),
    };
    let projected = build_history_record(
        &project,
        &ir,
        sample_task,
        &dummy_conn,
        Some(ModelRole::Precise),
        HistoryRecordKind::Normal,
        None,
        &dummy_outcome,
        42,
    );
    assert_eq!(projected.role, Some(ModelRole::Precise));
    assert_eq!(projected.status, "指摘なし");

    // 6. 致命エラー（HTTP 401）は 1 回目で即停止する。
    let auth_server = MockServer::start(vec![(
        401,
        r#"{"error":{"message":"invalid key"}}"#.to_owned(),
    )]);
    let (auth_dir, auth_project) = sample_batch_project(&auth_server.base_url);
    let auth_ir = analyze(&auth_project);
    let auth_sources = ai::read_sources(&auth_dir);
    let auth_plan = plan_batch(
        &auth_project,
        &auth_ir,
        &auth_sources,
        &machine,
        &keys,
        BatchScope::Project,
        &["tone_check".to_owned()],
        BatchOptions::default(),
        None,
    )
    .unwrap();
    let mut auth_host = TestBatchHost {
        root: auth_dir.clone(),
        project: auth_project.clone(),
        machine,
        keys,
        events: Vec::new(),
        batch_id: None,
    };
    let auth_out = run_batch_plan(
        &auth_project,
        &auth_ir,
        auth_sources,
        &auth_plan,
        None,
        &CallOptions::default(),
        &cancel,
        &mut auth_host,
    );
    let auth_reqs = auth_server.finish();
    assert_eq!(auth_reqs.len(), 1, "HTTP 401 must stop batch immediately");
    assert!(auth_out.stopped.is_some());

    clear_batch_checkpoint(&dir).unwrap();
    assert!(read_batch_checkpoint(&dir).unwrap().is_none());
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&auth_dir);
}

#[test]
fn t6_07_tri_review_regressions_roles_signatures_and_enforce_digest() {
    // 1. 全 31 組み込みタスクの既定役割分類を網羅検証する。
    let builtins = ai::builtin_tasks();
    assert_eq!(builtins.len(), 31);
    let expected_fast = [
        "scene_summary",
        "wording_check",
        "idea_sort",
        "rephrase",
        "concept_questions",
        "character_questions",
    ];
    let expected_precise = [
        "tone_check",
        "setting_check",
        "thin_branches",
        "plot_review",
        "character_impact_scan",
        "character_overhaul",
        "impact_fix_scene",
        "finding_fix_scene",
    ];
    let expected_writing = [
        "draft_stub",
        "draft_chapter",
        "continue_scene",
        "draft_plot",
        "plot_sync",
        "plot_alternatives",
        "route_skeleton",
        "branch_ideas",
        "idea_brainstorm",
        "character_dialogue",
        "character_candidates",
        "character_from_answers",
        "character_dialogue_reflect",
        "draft_concept",
        "draft_entries",
        "translate_scene",
        "acting_notes",
    ];
    assert_eq!(
        expected_fast.len() + expected_precise.len() + expected_writing.len(),
        31
    );
    for id in expected_fast {
        let t = builtins.iter().find(|t| t.id == id).unwrap();
        assert_eq!(default_role_for_task(t), ModelRole::Fast, "task {id}");
    }
    for id in expected_precise {
        let t = builtins.iter().find(|t| t.id == id).unwrap();
        assert_eq!(default_role_for_task(t), ModelRole::Precise, "task {id}");
    }
    for id in expected_writing {
        let t = builtins.iter().find(|t| t.id == id).unwrap();
        assert_eq!(default_role_for_task(t), ModelRole::Writing, "task {id}");
    }

    // 2. 未知の将来役割に未知列挙値があっても ai.toml 全体読込を壊さない。
    let dir = temp_dir("roles-future");
    let toml_path = dir.join("ai.toml");
    fs::write(
        &toml_path,
        "[roles.fast]\nconnection = \"local\"\n\n[roles.future_v99]\nconnection = \"cloud\"\neffort = \"ultra_future\"\nexpected_via = \"quantum-cli\"\n",
    )
    .unwrap();
    let (loaded, problem) = read_machine_settings(&toml_path);
    assert_eq!(problem, None);
    assert!(loaded.roles.contains_key(&ModelRole::Fast));
    assert_eq!(loaded.roles.len(), 1);

    // 3. model 上書きがあるのに expected_via / expected_provider が欠けている場合は fail-closed 拒否する。
    let settings = Settings::default();
    let keys = MemoryKeys::default();
    let mut bad_machine = MachineSettings::default();
    bad_machine.set_override(
        "local",
        Override {
            model: Some("base-model".to_owned()),
            ..Override::default()
        },
    );
    bad_machine.set_role_profile(
        ModelRole::Fast,
        RoleProfile {
            connection: Some("local".to_owned()),
            model: Some("override-model".to_owned()),
            expected_via: None,
            expected_provider: None,
            effort: EffortOverride::Inherit,
            context_tokens: None,
            output_tokens: None,
        },
    );
    let summary_task = builtins.iter().find(|t| t.id == "scene_summary").unwrap();
    let res_no_via =
        task_connection_detailed_with_keys(&settings, &bad_machine, &keys, None, summary_task);
    assert!(
        res_no_via
            .connection
            .as_ref()
            .is_err_and(|e| e.contains("expected_via")),
        "{:?}",
        res_no_via.connection
    );
    bad_machine.set_role_profile(
        ModelRole::Fast,
        RoleProfile {
            connection: Some("local".to_owned()),
            model: Some("override-model".to_owned()),
            expected_via: Some(Via::Api),
            expected_provider: None,
            effort: EffortOverride::Inherit,
            context_tokens: None,
            output_tokens: None,
        },
    );
    let res_no_prov =
        task_connection_detailed_with_keys(&settings, &bad_machine, &keys, None, summary_task);
    assert!(
        res_no_prov
            .connection
            .as_ref()
            .is_err_and(|e| e.contains("expected_provider")),
        "{:?}",
        res_no_prov.connection
    );

    // 4. execution_signature は base_url / provider / via / cloud / effort / context_tokens / output_tokens / structured_output で必ず変化する。
    let base = Connection {
        name: "local".to_owned(),
        provider: Provider::OpenaiCompatible,
        base_url: "http://127.0.0.1:11434/v1".to_owned(),
        model: "qwen3".to_owned(),
        cloud: false,
        endpoint: "openai-compatible http://127.0.0.1:11434/v1".to_owned(),
        allowed: true,
        confirm_before_send: false,
        context_tokens: 32_768,
        output_tokens: Some(4_096),
        structured_output: true,
        effort: None,
        via: Via::Api,
        cli: None,
    };
    let base_sig = base.execution_signature();
    let mut c1 = base.clone();
    c1.base_url = "http://127.0.0.1:11434/v2".to_owned();
    assert_ne!(base_sig, c1.execution_signature());
    let mut c2 = base.clone();
    c2.provider = Provider::Anthropic;
    assert_ne!(base_sig, c2.execution_signature());
    let mut c3 = base.clone();
    c3.cloud = true;
    assert_ne!(base_sig, c3.execution_signature());
    let mut c4 = base.clone();
    c4.effort = Some(Effort::Low);
    assert_ne!(base_sig, c4.execution_signature());
    let mut c5 = base.clone();
    c5.context_tokens = 65_536;
    assert_ne!(base_sig, c5.execution_signature());
    let mut c6 = base.clone();
    c6.output_tokens = Some(2_048);
    assert_ne!(base_sig, c6.execution_signature());
    let mut c7 = base.clone();
    c7.structured_output = false;
    assert_ne!(base_sig, c7.execution_signature());

    // 5. RunOptions.enforce_digest=true で confirmed=None ならローカル接続でも Unconfirmed になる。
    let (pdir, project) = sample_batch_project("http://127.0.0.1:9/v1");
    let ir = analyze(&project);
    let sources = ai::read_sources(&pdir);
    let cancel = AtomicBool::new(false);
    let run_err = ai::run_task_with_options(
        &project,
        &ir,
        &sources,
        summary_task,
        Some("s010"),
        &base,
        None,
        None,
        &CallOptions::default(),
        ai::RunOptions {
            enforce_digest: true,
            ..ai::RunOptions::default()
        },
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(run_err, ai::RunError::Unconfirmed), "{run_err:?}");

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&pdir);
}

#[test]
fn t6_08_tri_review_regressions_sanitization_long_line_scene_stale_corrupt_and_summary_cas() {
    // 1. エラーサニタイズ：思考ブロック・URL 認証情報/クエリ・Unix/Windows 絶対パスを除去する。
    let raw = "<think>内密の思考</think>接続エラー: https://alice:secret@api.example.com:8443/v1/chat?api_key=sk-123#frag /Users/alice/.local/bin/claude と C:\\Users\\bob\\bin\\codex.exe が失敗しました";
    let clean = ai::sanitize_persisted_error(raw);
    assert!(!clean.contains("内密の思考"), "{clean}");
    assert!(!clean.contains("alice:secret"), "{clean}");
    assert!(!clean.contains("sk-123"), "{clean}");
    assert!(!clean.contains("/Users/alice"), "{clean}");
    assert!(!clean.contains("C:\\Users\\bob"), "{clean}");
    assert!(clean.contains("https://api.example.com:8443"), "{clean}");
    assert!(clean.contains("<path>/claude"), "{clean}");
    assert!(clean.contains("<path>/codex.exe"), "{clean}");

    // 2. 240 文字超の行の末尾変更・シーン単位指摘のシーン変更・<think> 混入メッセージの除去を検証する。
    let (pdir, mut project) = sample_batch_project("http://127.0.0.1:9/v1");
    let long_prefix = "あ".repeat(260);
    project.files[0].text = format!(
        "# 第1章\n\n## 導入 #s010\n---\nroute: common\n---\n灯「{long_prefix}前半」 ^aa01\n-> s020\n\n## 屋上 #s020\n---\nroute: akari\n---\n灯「屋上です」 ^bb01\n"
    );
    let ir = analyze(&project);
    let idx = scn_core::index::build_index(&project, &ir);
    let aa01_span = idx
        .line_ids
        .iter()
        .find(|l| l.id == "aa01")
        .unwrap()
        .location
        .span;
    let s020_span = ir.scenes.iter().find(|s| s.id == "s020").unwrap().span;
    let stored = ai::capture_stored_findings(
        &project,
        &ir,
        &[
            Finding {
                line: Some("aa01".to_owned()),
                scene: Some("s010".to_owned()),
                severity: FindingSeverity::Warning,
                message: "<think>思考漏れ</think>語尾を確認".to_owned(),
                file: Some("story/chapter01.scn".to_owned()),
                span: Some(aa01_span),
                unresolved: false,
            },
            Finding {
                line: None,
                scene: Some("s020".to_owned()),
                severity: FindingSeverity::Info,
                message: "シーン全体の構成案".to_owned(),
                file: Some("story/chapter01.scn".to_owned()),
                span: Some(s020_span),
                unresolved: false,
            },
        ],
    );
    assert_eq!(stored[0].message, "語尾を確認");
    assert!(stored[0].line_hash.is_some());
    assert!(stored[1].scene_hash.is_some());

    // 240 文字以降の文字だけ書き換えた場合も stale=true、s020 の本文を変えた場合もシーン単位指摘が stale=true。
    let mut edited = project.clone();
    edited.files[0].text = edited.files[0]
        .text
        .replace("前半」 ^aa01", "後半」 ^aa01")
        .replace("屋上です", "屋上で風が強い");
    let edited_ir = analyze(&edited);
    let resolved = resolve_stored_findings(&edited, &edited_ir, &stored);
    assert!(
        resolved[0].stale,
        "edit after 240 chars must be detected stale"
    );
    assert!(
        resolved[1].stale,
        "scene-level finding must be detected stale after scene edit"
    );

    // 3. 構造欠落した `{}` ファイルや未知のバージョンを破損として拒否し、通知なしに上書きしない。
    let dir = temp_dir("hist-corrupt");
    fs::create_dir_all(dir.join(".cache")).unwrap();
    fs::write(dir.join(".cache/ai-history.json"), "{}\n").unwrap();
    assert!(read_history_list(&dir).problem.is_some());
    let sample_rec = AiHistoryRecord {
        id: "h-c1".to_owned(),
        at: "2026-12-30T00:00:00Z".to_owned(),
        group_id: None,
        task_id: "tone_check".to_owned(),
        task_name: "口調チェック".to_owned(),
        task_level: TaskLevel::Review,
        task_output: TaskOutput::Findings,
        target: HistoryTarget::Project,
        target_label: None,
        connection: "local".to_owned(),
        model: "m".to_owned(),
        role: None,
        via: Some(Via::Api),
        effort: None,
        kind: HistoryRecordKind::Normal,
        status: "指摘なし".to_owned(),
        usage: Usage::default(),
        elapsed_ms: 1,
        repaired: false,
        error: None,
        payload_omitted: false,
        payload: None,
    };
    assert!(append_history_record(&dir, sample_rec.clone()).is_err());
    assert_eq!(
        fs::read_to_string(dir.join(".cache/ai-history.json")).unwrap(),
        "{}\n"
    );
    clear_history(&dir).unwrap();

    // 4. 4 MiB ローテーションが実際の pretty-printed ファイルサイズ（末尾改行込み）を上限以下に抑える。
    let payload_text = "x".repeat(200_000); // ~200 KiB (< 256 KiB single limit)
    for i in 0..28usize {
        let mut r = sample_rec.clone();
        r.id = format!("h-size-{i:02}");
        r.task_output = TaskOutput::Plot;
        r.payload = Some(HistoryPayload::Plot {
            text: payload_text.clone(),
            route: None,
        });
        append_history_record(&dir, r).unwrap();
    }
    let disk_len = fs::metadata(dir.join(".cache/ai-history.json"))
        .unwrap()
        .len() as usize;
    assert!(
        disk_len <= ai::MAX_HISTORY_BYTES,
        "disk file {disk_len} exceeded MAX_HISTORY_BYTES"
    );

    // 5. upsert_summary_with_prior + restore_summary_entry_if_matches の CAS 保護。
    let (_, prior1, written1) =
        ai::upsert_summary_with_prior(&dir, "s010", "src1", "初回の要約").unwrap();
    assert!(prior1.is_none());
    let (_, prior2, written2) =
        ai::upsert_summary_with_prior(&dir, "s010", "src1", "新しい要約").unwrap();
    assert_eq!(prior2.as_ref(), Some(&written1));
    // 古い written1 を期待した Undo は新しい要約を壊さず restored=false でスキップする。
    let (restored_stale, cache_after_stale) =
        ai::restore_summary_entry_if_matches(&dir, "s010", &written1, prior1).unwrap();
    assert!(!restored_stale);
    assert_eq!(cache_after_stale.scenes["s010"], written2);
    // 現行 written2 と一致する Undo は prior2（written1）へ正確に巻き戻す。
    let (restored_ok, cache_after_ok) =
        ai::restore_summary_entry_if_matches(&dir, "s010", &written2, prior2).unwrap();
    assert!(restored_ok);
    assert_eq!(cache_after_ok.scenes["s010"], written1);

    let _ = fs::remove_dir_all(&pdir);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t6_10_tri_review_regressions_empty_truncated_circuit_breaker_resume_and_revision() {
    // 1. classify_batch_task：concept_questions / plot_review / scene 付与 thin_branches はすべて NotEligible。
    let builtins = ai::builtin_tasks();
    let elig = |id: &str| classify_batch_task(builtins.iter().find(|t| t.id == id).unwrap());
    assert_eq!(elig("concept_questions"), BatchTaskEligibility::NotEligible);
    assert_eq!(elig("plot_review"), BatchTaskEligibility::NotEligible);
    let mut mutated_thin = builtins
        .iter()
        .find(|t| t.id == "thin_branches")
        .unwrap()
        .clone();
    mutated_thin.context.push(ai::ContextItem::Scene);
    assert_eq!(
        classify_batch_task(&mutated_thin),
        BatchTaskEligibility::NotEligible
    );

    // 2. 空応答・途中切れ（finish_reason=length）は Done ではなく Failed になる。
    let reply_with_finish = |content: &str, finish: &str| -> (u16, String) {
        (
            200,
            json!({
                "id": "chatcmpl-edge",
                "choices": [{
                    "index": 0,
                    "message": { "role": "assistant", "content": content },
                    "finish_reason": finish
                }],
                "usage": { "prompt_tokens": 100, "completion_tokens": 10 }
            })
            .to_string(),
        )
    };
    let edge_server = MockServer::start(vec![
        // s010: 空応答（ParseKind::ExplicitEmpty のため修復は発火せず 1 リクエストのみで Failed[empty] になる）
        reply_with_finish("", "stop"),
        // s020: 有効 JSON だが finish_reason=length で途中切れ（1 リクエストのみで Failed[truncated] になる）
        reply_with_finish(&json!({"findings": []}).to_string(), "length"),
    ]);
    let (edge_dir, edge_project) = sample_batch_project(&edge_server.base_url);
    let edge_ir = analyze(&edge_project);
    let edge_sources = ai::read_sources(&edge_dir);
    let machine = MachineSettings::default();
    let keys = MemoryKeys::default();
    let edge_plan = plan_batch(
        &edge_project,
        &edge_ir,
        &edge_sources,
        &machine,
        &keys,
        BatchScope::Project,
        &["tone_check".to_owned()],
        BatchOptions::default(),
        None,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    let mut edge_host = TestBatchHost {
        root: edge_dir.clone(),
        project: edge_project.clone(),
        machine: machine.clone(),
        keys: MemoryKeys::default(),
        events: Vec::new(),
        batch_id: None,
    };
    let edge_out = run_batch_plan(
        &edge_project,
        &edge_ir,
        edge_sources,
        &edge_plan,
        None,
        &CallOptions::default(),
        &cancel,
        &mut edge_host,
    );
    let _ = edge_server.finish();
    assert!(matches!(
        edge_out.checkpoint.items["tone_check\ts010"].status,
        BatchItemStatus::Failed { ref code, .. } if code == "empty" || code == "unreadable"
    ));
    assert!(matches!(
        edge_out.checkpoint.items["tone_check\ts020"].status,
        BatchItemStatus::Failed { ref code, .. } if code == "truncated"
    ));

    // 3. 修復リクエストで HTTP 401 が返った場合は unreadable に握り潰さずバッチを即停止する。
    let rep401_server = MockServer::start(vec![
        openai_json_reply("壊れた初回応答", 100, 0),
        (401, r#"{"error":{"message":"expired token"}}"#.to_owned()),
    ]);
    let (rep401_dir, rep401_project) = sample_batch_project(&rep401_server.base_url);
    let rep401_ir = analyze(&rep401_project);
    let rep401_sources = ai::read_sources(&rep401_dir);
    let rep401_plan = plan_batch(
        &rep401_project,
        &rep401_ir,
        &rep401_sources,
        &machine,
        &keys,
        BatchScope::Project,
        &["tone_check".to_owned()],
        BatchOptions::default(),
        None,
    )
    .unwrap();
    let mut rep401_host = TestBatchHost {
        root: rep401_dir.clone(),
        project: rep401_project.clone(),
        machine: machine.clone(),
        keys: MemoryKeys::default(),
        events: Vec::new(),
        batch_id: None,
    };
    let rep401_out = run_batch_plan(
        &rep401_project,
        &rep401_ir,
        rep401_sources,
        &rep401_plan,
        None,
        &CallOptions::default(),
        &cancel,
        &mut rep401_host,
    );
    let rep401_reqs = rep401_server.finish();
    assert_eq!(
        rep401_reqs.len(),
        2,
        "must stop right after repair 401 without calling s020"
    );
    assert!(rep401_out.stopped.is_some());

    // 4. サーキットブレーカー：HTTP 500 が 3 回連続したら中断、間に非一時失敗（unreadable）が挟まればカウンタがリセットされる。
    let cb_server = MockServer::start(vec![
        // s010: HTTP 500 (#1)
        (500, r#"{"error":{"message":"err1"}}"#.to_owned()),
        // s020: HTTP 500 (#2)
        (500, r#"{"error":{"message":"err2"}}"#.to_owned()),
        // s030: unreadable（初回 + 修復の 2 回）→ 非一時なので consecutive_transient = 0 へリセット
        openai_json_reply("bad1", 50, 0),
        openai_json_reply("bad2", 50, 0),
        // s040: HTTP 500 (#1)
        (500, r#"{"error":{"message":"err3"}}"#.to_owned()),
        // s050: HTTP 500 (#2)
        (500, r#"{"error":{"message":"err4"}}"#.to_owned()),
        // s060: HTTP 500 (#3) → ここでサーキットブレーカー発動（s070 は呼ばれない）
        (500, r#"{"error":{"message":"err5"}}"#.to_owned()),
    ]);
    let (cb_dir, mut cb_project) = sample_batch_project(&cb_server.base_url);
    cb_project.files[0].text = [
        "# 第1章",
        "## S1 #s010\n灯「1」 ^a001",
        "## S2 #s020\n灯「2」 ^a002",
        "## S3 #s030\n灯「3」 ^a003",
        "## S4 #s040\n灯「4」 ^a004",
        "## S5 #s050\n灯「5」 ^a005",
        "## S6 #s060\n灯「6」 ^a006",
        "## S7 #s070\n灯「7」 ^a007",
    ]
    .join("\n\n");
    let cb_ir = analyze(&cb_project);
    let cb_sources = ai::read_sources(&cb_dir);
    let cb_plan = plan_batch(
        &cb_project,
        &cb_ir,
        &cb_sources,
        &machine,
        &keys,
        BatchScope::Project,
        &["tone_check".to_owned()],
        BatchOptions {
            skip_stubs: false,
            skip_fresh_summaries: true,
        },
        None,
    )
    .unwrap();
    assert_eq!(cb_plan.total_jobs, 7);
    let mut cb_host = TestBatchHost {
        root: cb_dir.clone(),
        project: cb_project.clone(),
        machine: machine.clone(),
        keys: MemoryKeys::default(),
        events: Vec::new(),
        batch_id: None,
    };
    let cb_out = run_batch_plan(
        &cb_project,
        &cb_ir,
        cb_sources,
        &cb_plan,
        None,
        &CallOptions::default(),
        &cancel,
        &mut cb_host,
    );
    let cb_reqs = cb_server.finish();
    assert_eq!(
        cb_reqs.len(),
        7,
        "s070 must not be called after 3 consecutive 500s"
    );
    assert!(
        cb_out
            .stopped
            .as_deref()
            .is_some_and(|s| s.contains("3 回連続")),
        "{:?}",
        cb_out.stopped
    );
    assert!(!cb_out.checkpoint.items.contains_key("tone_check\ts070"));

    // 5. チェックポイント revision 単調増加と古い revision による巻き戻し拒否、および 0 実行キャンセル時の既存チェックポイント保護。
    let loaded_cb = read_batch_checkpoint(&cb_dir).unwrap().unwrap();
    assert!(loaded_cb.revision > 0);
    let stale_save = ai::save_batch_checkpoint_checked(
        &cb_dir,
        &loaded_cb,
        Some(&loaded_cb.batch_id),
        Some(loaded_cb.revision.saturating_sub(1)),
    );
    assert!(stale_save.is_err(), "stale revision must be rejected");

    let cancelled_flag = AtomicBool::new(true);
    let fresh_plan = plan_batch(
        &cb_project,
        &cb_ir,
        &ai::read_sources(&cb_dir),
        &machine,
        &keys,
        BatchScope::Project,
        &["tone_check".to_owned()],
        BatchOptions {
            skip_stubs: false,
            skip_fresh_summaries: true,
        },
        None,
    )
    .unwrap();
    let mut noop_host = TestBatchHost {
        root: cb_dir.clone(),
        project: cb_project.clone(),
        machine: machine.clone(),
        keys: MemoryKeys::default(),
        events: Vec::new(),
        batch_id: None,
    };
    let cancel_out = run_batch_plan(
        &cb_project,
        &cb_ir,
        ai::read_sources(&cb_dir),
        &fresh_plan,
        None,
        &CallOptions::default(),
        &cancelled_flag,
        &mut noop_host,
    );
    assert!(cancel_out.stopped.is_some());
    let still_loaded = read_batch_checkpoint(&cb_dir).unwrap().unwrap();
    assert_eq!(
        still_loaded.batch_id, loaded_cb.batch_id,
        "0-job cancelled new batch must not overwrite existing checkpoint"
    );

    // 6. 実マルチパス再開：1 回目で s020 失敗 → 2 回目再開で s020 のみ実行し、deltas が 2 回目差分のみ計上する。
    //    また、モデル／URL 変更後の再開では skip_fresh_summaries でも scene_summary をスキップせず再実行する。
    let resume_server = MockServer::start(vec![
        // pass 1: scene_summary s010, s020, tone_check s010 (ok), s020 (500)
        openai_json_reply("要約1", 100, 0),
        openai_json_reply("要約2", 100, 0),
        openai_json_reply(&json!({"findings": []}).to_string(), 200, 100),
        (500, r#"{"error":{"message":"tmp"}}"#.to_owned()),
        // pass 2: tone_check s020 のみ再実行される！
        openai_json_reply(
            &json!({"findings": [{"line": "bb01", "severity": "info", "message": "再実行で検出"}]})
                .to_string(),
            180,
            90,
        ),
    ]);
    let (res_dir, res_project) = sample_batch_project(&resume_server.base_url);
    let res_ir = analyze(&res_project);
    let res_plan1 = plan_batch(
        &res_project,
        &res_ir,
        &ai::read_sources(&res_dir),
        &machine,
        &keys,
        BatchScope::Project,
        &["scene_summary".to_owned(), "tone_check".to_owned()],
        BatchOptions::default(),
        None,
    )
    .unwrap();
    let mut res_host1 = TestBatchHost {
        root: res_dir.clone(),
        project: res_project.clone(),
        machine: machine.clone(),
        keys: MemoryKeys::default(),
        events: Vec::new(),
        batch_id: None,
    };
    let res_out1 = run_batch_plan(
        &res_project,
        &res_ir,
        ai::read_sources(&res_dir),
        &res_plan1,
        None,
        &CallOptions::default(),
        &cancel,
        &mut res_host1,
    );
    assert_eq!(res_out1.checkpoint.totals.input_tokens, 400);

    // 同一設定での 2 回目再開：3 件再利用され、失敗した tone_check\ts020 だけ再実行される。
    let cp1 = read_batch_checkpoint(&res_dir).unwrap().unwrap();
    let res_plan2 = plan_batch(
        &res_project,
        &res_ir,
        &ai::read_sources(&res_dir),
        &machine,
        &keys,
        BatchScope::Project,
        &cp1.task_ids,
        cp1.options,
        Some(&cp1),
    )
    .unwrap();
    assert_eq!(res_plan2.reused_jobs, 3);
    assert_eq!(res_plan2.run_jobs, 1);
    let mut res_host2 = TestBatchHost {
        root: res_dir.clone(),
        project: res_project.clone(),
        machine: machine.clone(),
        keys: MemoryKeys::default(),
        events: Vec::new(),
        batch_id: Some(cp1.batch_id.clone()),
    };
    let res_out2 = run_batch_plan(
        &res_project,
        &res_ir,
        ai::read_sources(&res_dir),
        &res_plan2,
        Some(cp1),
        &CallOptions::default(),
        &cancel,
        &mut res_host2,
    );
    let resume_reqs = resume_server.finish();
    assert_eq!(resume_reqs.len(), 5, "pass1=4 reqs + pass2=1 req");
    assert_eq!(res_out2.deltas.len(), 1);
    assert_eq!(res_out2.deltas[0].task.id, "tone_check");
    assert_eq!(
        res_out2.deltas[0].usage.input_tokens, 180,
        "resume delta must count ONLY pass2 usage without double-counting pass1"
    );
    assert_eq!(res_out2.checkpoint.totals.input_tokens, 580);

    // base_url が変わった場合は execution_signature 不一致となり、skip_fresh_summaries=true でも scene_summary 2 件を含め全 4 件が再実行対象になる！
    let cp2 = read_batch_checkpoint(&res_dir).unwrap().unwrap();
    let mut res_project_changed = res_project.clone();
    res_project_changed.settings.ai[0].base_url = Some("http://127.0.0.1:9999/v1".to_owned());
    let plan_after_url_change = plan_batch(
        &res_project_changed,
        &res_ir,
        &ai::read_sources(&res_dir),
        &machine,
        &keys,
        BatchScope::Project,
        &cp2.task_ids,
        cp2.options,
        Some(&cp2),
    )
    .unwrap();
    assert_eq!(
        plan_after_url_change.run_jobs, 4,
        "signature change on resume must not let skip_fresh_summaries bypass re-running summaries"
    );

    let _ = fs::remove_dir_all(&edge_dir);
    let _ = fs::remove_dir_all(&rep401_dir);
    let _ = fs::remove_dir_all(&cb_dir);
    let _ = fs::remove_dir_all(&res_dir);
}
