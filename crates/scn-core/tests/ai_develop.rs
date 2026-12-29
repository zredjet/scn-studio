//! キャラクター深掘りAI（T4-39、D095）の結合テストと `/tri-review` 回帰テスト：
//! - 組み込み5タスクの自動補完（サンプル作品に YAML 無しでも有効）
//! - 保護された文脈 `target_entry` と削れる `target_related`（8K ローカル予算でも対象が落ちない・重複送信しない）
//! - 構造化出力スキーマの OpenAI / Codex strict JSON Schema・AGY 互換性
//! - 応答パーサの正規化・単一候補オブジェクト・負数/中黒/JSON配列文字列・カスタム `body` 項目・未解決参照の検証
//! - 模擬 HTTP サーバーでの5タスク実行
//! - 原子的なモード付き採用（`adopt_field_proposals`：置き換え・追記・リスト重複除去・衝突・無変更時出自非記録・
//!   未終端 `---`・偽フロントマター注入・未トリムキー・型/モード/別名重複/シンボリックリンク検証）

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::thread;

use scn_core::ai::{
    self, CallOptions, Connection, DialogueReflectRequest, DialogueRequest, EntryAnswerItem,
    EntryAnswersRequest, EntryCandidatesRequest, EntryOverhaulRequest, EntryQuestionsRequest,
    FieldCandidatesRequest, ImpactScanRequest, ImpactTargetKind, Provider, TaskOutput, TokenBudget,
    Via,
};
use scn_core::bible::{front_fields, has_front};
use scn_core::provenance::{AI, BODY_KEY, HUMAN, read_provenance};
use scn_core::workspace::{AdoptEdit, FieldAdoptItem, FieldAdoptMode, Workspace};
use scn_core::{analyze, load_project};
use serde_json::json;

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let to = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir_all(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

fn houkago_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago")
}

fn task_of(project: &scn_core::Project, id: &str) -> ai::AiTask {
    ai::effective_tasks_for(project)
        .into_iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("組み込みタスク {id} が見つかりません"))
}

fn start_mock_openai_server(response_content: &str) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let body = json!({
        "choices": [{
            "message": { "role": "assistant", "content": response_content },
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 120, "completion_tokens": 80 }
    })
    .to_string();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut content_len = 0usize;
        let mut header_end = None;
        loop {
            let n = stream.read(&mut chunk).unwrap_or(0);
            if n == 0 {
                break;
            }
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
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(reply.as_bytes());
        let _ = stream.flush();
        String::from_utf8_lossy(&buf).into_owned()
    });
    (format!("http://{addr}/v1"), handle)
}

fn local_conn(url: &str) -> Connection {
    Connection {
        name: "local".to_owned(),
        provider: Provider::OpenaiCompatible,
        base_url: url.to_owned(),
        endpoint: format!("openai-compatible {url}"),
        model: "test-local".to_owned(),
        context_tokens: 16_384,
        output_tokens: Some(2_048),
        structured_output: true,
        effort: None,
        via: Via::Api,
        cli: None,
        cloud: false,
        allowed: true,
        confirm_before_send: false,
    }
}

#[test]
fn schemas_are_strict_compatible_across_api_codex_and_agy() {
    for output in [TaskOutput::FieldCandidates, TaskOutput::EntryQuestions] {
        let schema = ai::output_schema(output).expect("schema present");
        let strict = ai::codex_strict_schema(&schema.schema)
            .expect("must pass Codex strict JSON Schema conversion");
        assert_eq!(strict["additionalProperties"], false);
        let mut codex = local_conn("http://localhost:11434/v1");
        codex.via = Via::Codex;
        codex.cloud = true;
        assert!(codex.sends_structured_output(output));
        let mut agy = codex.clone();
        agy.via = Via::Agy;
        assert!(agy.sends_structured_output(output));
        assert!(local_conn("http://localhost:11434/v1").sends_structured_output(output));
    }
    assert!(ai::output_schema(TaskOutput::Dialogue).is_none());
    assert!(!local_conn("http://localhost:11434/v1").sends_structured_output(TaskOutput::Dialogue));
}

#[test]
fn target_entry_context_deduplicates_trims_related_and_discloses_usage() {
    let dir = std::env::temp_dir().join(format!("scn-dev-ctx-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir_all(&houkago_dir(), &dir);
    fs::write(
        dir.join("bible/types/relationship.yaml"),
        include_str!("../templates/types/relationship.yaml"),
    )
    .unwrap();
    fs::create_dir_all(dir.join("bible/entries/relationship")).unwrap();
    // 大容量の関係性エントリを追加し、target_related が 8K 相当の予算で削られても target_entry が残ることを確かめる。
    fs::write(
        dir.join("bible/entries/relationship/akari_tsumugi.md"),
        format!(
            "---\nid: akari_tsumugi\nname: 灯と紬\nfrom: akari\nto: tsumugi\nkind: 親友\nfrom_view: 大切な相手\n---\n\n{}\n",
            "関係詳細".repeat(800)
        ),
    )
    .unwrap();
    // 関連キャラ（湊）を akari.related に設定して重複送信されないことも確かめる。
    fs::write(
        dir.join("bible/types/character.yaml"),
        include_str!("../templates/types/character.yaml"),
    )
    .unwrap();
    let akari_path = dir.join("bible/entries/character/akari.md");
    let akari_text = fs::read_to_string(&akari_path).unwrap();
    let akari_with_rel =
        scn_core::bible::set_field(&akari_text, "related", &json!(["minato"])).unwrap();
    fs::write(&akari_path, akari_with_rel).unwrap();

    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&dir);
    let base = task_of(&project, "character_dialogue");

    // 対象未指定はエラー。
    let missing = ai::assemble(&project, &ir, &sources, &base, None, 16_384);
    assert!(missing.problem.is_some());

    // 自己掛け合い・非キャラ対象は拒否。
    assert!(
        ai::with_dialogue_request(
            &base,
            &project,
            &DialogueRequest {
                entry: "bible/entries/character/akari.md".to_owned(),
                partner_entry: Some("bible/entries/character/akari.md".to_owned()),
                ..Default::default()
            },
        )
        .is_err()
    );
    assert!(
        ai::with_dialogue_request(
            &base,
            &project,
            &DialogueRequest {
                entry: "bible/entries/organization/kitakaze_high.md".to_owned(),
                ..Default::default()
            },
        )
        .is_err()
    );

    let task = ai::with_dialogue_request(
        &base,
        &project,
        &DialogueRequest {
            entry: "bible/entries/character/akari.md".to_owned(),
            partner_entry: Some("bible/entries/character/tsumugi.md".to_owned()),
            partner_name: None,
            topic: Some("帰り道で秘密を隠しながら話す".to_owned()),
            lines: Some(8),
        },
    )
    .unwrap();

    // 1. 十分な予算では target_entry・target_related が入り、重複エントリ（灯・紬・湊）は characters から除かれる。
    let generous = ai::assemble(&project, &ir, &sources, &task, None, 64_000);
    assert_eq!(generous.problem, None);
    let target_sec = generous
        .sections
        .iter()
        .find(|s| s.item == "target_entry")
        .unwrap();
    assert!(target_sec.text.contains("灯（akari"));
    assert!(target_sec.text.contains("掛け合い相手：紬（tsumugi"));
    let rel_sec = generous
        .sections
        .iter()
        .find(|s| s.item == "target_related")
        .unwrap();
    assert!(rel_sec.text.contains("関係性：灯と紬"));
    assert!(rel_sec.text.contains("北風高校"));
    assert!(rel_sec.text.contains("湊（minato"));
    // 残りの他キャラだけが characters 節に入り、target_entry / target_related に含めた灯・紬・湊は重複しない。
    let chars_sec = generous
        .sections
        .iter()
        .find(|s| s.item == "characters")
        .expect("other characters must still be present");
    assert!(!chars_sec.text.contains("### 灯（akari）"));
    assert!(!chars_sec.text.contains("### 紬（tsumugi）"));
    assert!(!chars_sec.text.contains("### 湊（minato）"));

    // 2. 狭い予算（4096）では target_related が削られて target_entry（本体＋相手）は必ず残る。
    let tight = ai::assemble(
        &project,
        &ir,
        &sources,
        &task,
        None,
        TokenBudget {
            context_tokens: 4_096,
            output_tokens: Some(1_024),
        },
    );
    assert_eq!(tight.problem, None, "{:?}", tight.problem);
    assert!(tight.sections.iter().any(|s| s.item == "target_entry"));
    assert!(tight.trimmed.iter().any(|t| t.item == "target_related"));

    // 3. target_entry すら入らない極小予算では「短いシーン」ではなく対象エントリ向けの案内を出す。
    let tiny = ai::assemble(
        &project,
        &ir,
        &sources,
        &task,
        None,
        TokenBudget {
            context_tokens: 300,
            output_tokens: Some(50),
        },
    );
    let msg = tiny.problem.expect("must overflow");
    assert!(msg.contains("対象エントリ"), "{msg}");
    assert!(!msg.contains("短いシーン"), "{msg}");
    assert!(!msg.contains("返す分の上限 50 を減らしても"), "{msg}");

    // 4. `entry_context`（「AIに渡す内容」）に、関連組織エントリでも character_* タスクが開示される。
    let school_ctx =
        ai::entry_context(&project, "bible/entries/organization/kitakaze_high.md").unwrap();
    assert!(
        school_ctx
            .tasks
            .iter()
            .any(|t| t.id == "character_questions"),
        "{:?}",
        school_ctx.tasks
    );

    // 5. prompt: None の破損カスタムタスクに with_*_request しても勝手に実行可能にならない。
    let mut promptless = task_of(&project, "character_questions");
    promptless.prompt = None;
    let built = ai::with_entry_questions_request(
        &promptless,
        &project,
        &EntryQuestionsRequest {
            entry: "bible/entries/character/akari.md".to_owned(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(built.prompt, None);
    let asm = ai::assemble(&project, &ir, &sources, &built, None, 16_384);
    assert!(asm.problem.is_some());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_field_candidates_handles_local_quirks_single_object_lists_and_refs() {
    let dir = std::env::temp_dir().join(format!("scn-dev-parse-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir_all(&houkago_dir(), &dir);
    // 30項目の標準 character.yaml に加え、負数リスト・スラッシュ含む multiselect・独自 `body` 項目を検証する。
    let extra_type = format!(
        "{}\n  - {{ key: scores, label: 数値リスト, type: list<number> }}\n  - {{ key: genres, label: ジャンル, type: multiselect, options: [\"SF/ファンタジー\", \"学園\", \"日常\"] }}\n",
        include_str!("../templates/types/character.yaml")
    );
    fs::write(dir.join("bible/types/character.yaml"), extra_type).unwrap();
    // 中黒を含む名前のキャラクターを追加（アリス・カーター）。
    fs::write(
        dir.join("bible/entries/character/alice.md"),
        "---\nid: alice\nname: アリス・カーター\n---\n",
    )
    .unwrap();
    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let akari = "bible/entries/character/akari.md";

    // 1. 前置き＋コードブロック＋wrapped JSON：notes に `{` や `}` が漏れないこと！
    let raw = r##"提案をまとめました。
```json
{
  "candidates": [
    {
      "label": "表の明るさと裏の焦り",
      "reason": "企画書のテーマと対比させる",
      "fields": [
        { "key": "欲求", "value": "今の日常を1日でも長く続けたい" },
        { "key": "catchphrase", "value": "- まあ、なんとかなるって\n- ・・・そうだね" },
        { "key": "role", "value": "ヒロイン" },
        { "key": "org", "value": "北風高校（kitakaze_high）" },
        { "key": "related", "value": "アリス・カーター" },
        { "key": "first_scene", "value": "#s012" },
        { "key": "scores", "value": "-5\n-10" },
        { "key": "genres", "value": "SF/ファンタジー" },
        { "key": "aliases", "value": "[\"あかりん\", \"灯ちゃん\"]" },
        { "key": "body", "value": "笑顔の裏に不安を隠している。" },
        { "key": "unknown_key", "value": "無視される" },
        { "key": "id", "value": "evil" }
      ]
    },
    {
      "label": "不正参照と無効選択肢",
      "fields": {
        "conflict": "本音を言えば相手を困らせると思っている",
        "role": "存在しない役割",
        "org": "架空の学校",
        "first_scene": "s999_missing"
      }
    }
  ]
}
```
以上です。"##;

    let (candidates, notes) =
        ai::parse_field_candidates(raw, &project, Some(&ir), Some(akari), None);
    assert_eq!(candidates.len(), 2, "notes={notes:?}");
    assert!(
        !notes
            .iter()
            .any(|n| n == "{" || n == "}" || n.contains("\"candidates\"")),
        "JSON fragments leaked into notes: {notes:?}"
    );
    let map0: std::collections::BTreeMap<_, _> = candidates[0]
        .fields
        .iter()
        .map(|f| (f.key.as_str(), &f.value))
        .collect();
    assert_eq!(
        map0.get("want"),
        Some(&&json!("今の日常を1日でも長く続けたい"))
    );
    // 箇条書き接頭辞 `- ` は外れつつ、`・・・そうだね` の三点リーダ代用は壊れない！
    assert_eq!(
        map0.get("catchphrase"),
        Some(&&json!(["まあ、なんとかなるって", "・・・そうだね"]))
    );
    assert_eq!(map0.get("role"), Some(&&json!("ヒロイン")));
    assert_eq!(map0.get("org"), Some(&&json!("kitakaze_high")));
    // 中黒を含むキャラ名 `アリス・カーター` が分割されず `alice` へ解決される！
    assert_eq!(map0.get("related"), Some(&&json!(["alice"])));
    // `#s012` の先頭 `#` が除かれ実在シーンIDとして解決される！
    assert_eq!(map0.get("first_scene"), Some(&&json!("s012")));
    // 負数リストのマイナス符号が維持される！
    assert_eq!(map0.get("scores"), Some(&&json!([-5, -10])));
    // スラッシュを含む multiselect 選択肢が分割されず通る！
    assert_eq!(map0.get("genres"), Some(&&json!(["SF/ファンタジー"])));
    // JSON 配列文字列もリストとして読める！
    assert_eq!(map0.get("aliases"), Some(&&json!(["あかりん", "灯ちゃん"])));
    assert_eq!(
        map0.get(BODY_KEY),
        Some(&&json!("笑顔の裏に不安を隠している。"))
    );

    // 2案目：無効選択肢・未解決組織・未解決シーンはすべて弾かれる。
    assert_eq!(candidates[1].fields.len(), 1);
    assert_eq!(candidates[1].fields[0].key, "conflict");
    assert!(notes.iter().any(|n| n.contains("架空の学校")));
    assert!(notes.iter().any(|n| n.contains("s999_missing")));

    // 2. 単一候補オブジェクト（`"candidates"` ラッパーなし）と `{"candidates": {...}}` の両方が読める！
    let single = r#"はい、案です。
{"label":"掛け合いから抽出","reason":null,"fields":[{"key":"speech","value":"語尾を伸ばす"}]}"#;
    let (s_cands, s_notes) =
        ai::parse_field_candidates(single, &project, Some(&ir), Some(akari), None);
    assert_eq!(s_cands.len(), 1, "notes={s_notes:?}");
    assert_eq!(s_cands[0].fields[0].key, "speech");

    let wrapped_single =
        r#"{"candidates":{"label":"単一ラップ","fields":[{"key":"want","value":"勝ちたい"}]}}"#;
    let (ws_cands, _) =
        ai::parse_field_candidates(wrapped_single, &project, Some(&ir), Some(akari), None);
    assert_eq!(ws_cands.len(), 1);
    assert_eq!(ws_cands[0].fields[0].key, "want");

    // 3. カスタム項目 `body` が宣言されている型では `"body"` が `#body` に奪われない！
    let body_type = format!(
        "{}\n  - {{ key: body, label: 体格, type: text }}\n",
        include_str!("../templates/types/character.yaml")
    );
    fs::write(dir.join("bible/types/character.yaml"), body_type).unwrap();
    let project_body = load_project(&dir).unwrap();
    let (b_cands, _) = ai::parse_field_candidates(
        r##"{"candidates":[{"label":"体格","fields":[{"key":"body","value":"小柄"},{"key":"#body","value":"Markdown本文"}]}]}"##,
        &project_body,
        Some(&ir),
        Some(akari),
        None,
    );
    assert_eq!(b_cands[0].fields.len(), 2);
    assert_eq!(b_cands[0].fields[0].key, "body");
    assert_eq!(b_cands[0].fields[1].key, BODY_KEY);

    // 4. 明示指定した keys がすべて型に存在しないときは無制限へ広げずエラーにする。
    let orig = load_project(&houkago_dir()).unwrap();
    let base = task_of(&orig, "character_candidates");
    assert!(
        ai::with_field_candidates_request(
            &base,
            &orig,
            &FieldCandidatesRequest::Candidates(EntryCandidatesRequest {
                entry: akari.to_owned(),
                keys: vec!["status".to_owned(), "nonexistent".to_owned()],
                ..Default::default()
            }),
        )
        .is_err()
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mock_server_runs_all_five_character_deepening_tasks() {
    let project = load_project(&houkago_dir()).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&houkago_dir());
    let cancel = AtomicBool::new(false);
    let akari = "bible/entries/character/akari.md".to_owned();
    let tsumugi = "bible/entries/character/tsumugi.md".to_owned();

    // 1. character_candidates
    let (url, h) = start_mock_openai_server(
        r#"{"candidates":[{"label":"本音を隠す方向","reason":"切なさを強める","fields":[{"key":"want","value":"廃部前に1曲残したい"},{"key":"conflict","value":"仲間を巻き込みたくない"}]}]}"#,
    );
    let task = ai::with_field_candidates_request(
        &task_of(&project, "character_candidates"),
        &project,
        &FieldCandidatesRequest::Candidates(EntryCandidatesRequest {
            entry: akari.clone(),
            aspect: Some("核".to_owned()),
            keys: vec!["want".to_owned(), "conflict".to_owned()],
            direction: Some("少し切ない方向に".to_owned()),
            count: Some(2),
        }),
    )
    .unwrap();
    let out = ai::run_task(
        &project,
        &ir,
        &sources,
        &task,
        None,
        &local_conn(&url),
        None,
        None,
        &CallOptions::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let req_body = h.join().unwrap();
    assert!(req_body.contains("response_format"));
    assert_eq!(out.field_candidates.len(), 1);
    assert_eq!(out.field_candidates[0].fields.len(), 2);

    // 2. character_questions（strict schema の null 許容も検証）
    let (url, h) = start_mock_openai_server(
        r#"{"questions":[{"question":"灯が一番隠したい弱みは何ですか？","intent":"葛藤に奥行きが出る","keys":["conflict","unknown"]},{"question":"なぜ廃部を止めたいのですか？","intent":null,"keys":null}]}"#,
    );
    let task = ai::with_entry_questions_request(
        &task_of(&project, "character_questions"),
        &project,
        &EntryQuestionsRequest {
            entry: akari.clone(),
            focus: Some("葛藤の背景".to_owned()),
            count: Some(3),
        },
    )
    .unwrap();
    let out = ai::run_task(
        &project,
        &ir,
        &sources,
        &task,
        None,
        &local_conn(&url),
        None,
        None,
        &CallOptions::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let _ = h.join().unwrap();
    assert_eq!(out.entry_questions.len(), 2);
    assert_eq!(out.entry_questions[0].keys, vec!["conflict"]);
    assert_eq!(out.entry_questions[1].intent, None);
    assert!(out.entry_questions[1].keys.is_empty());

    // 3. character_from_answers
    let (url, h) = start_mock_openai_server(
        r#"{"candidates":[{"label":"回答を反映","reason":"弱みの具体化","fields":[{"key":"conflict","value":"期待に応えられない自分が怖い"}]}]}"#,
    );
    let task = ai::with_field_candidates_request(
        &task_of(&project, "character_from_answers"),
        &project,
        &FieldCandidatesRequest::Answers(EntryAnswersRequest {
            entry: akari.clone(),
            answers: vec![EntryAnswerItem {
                question: "灯が一番隠したい弱みは何ですか？".to_owned(),
                answer: "周りに期待されると断れず、裏切るのが怖い".to_owned(),
                keys: vec!["conflict".to_owned()],
            }],
            memo: Some("少し強がりな言い回しにしたい".to_owned()),
            count: Some(1),
        }),
    )
    .unwrap();
    let out = ai::run_task(
        &project,
        &ir,
        &sources,
        &task,
        None,
        &local_conn(&url),
        None,
        None,
        &CallOptions::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let _ = h.join().unwrap();
    assert_eq!(out.field_candidates.len(), 1);
    assert_eq!(out.field_candidates[0].fields[0].key, "conflict");

    // 4. character_dialogue
    let (url, h) = start_mock_openai_server(
        "```scn\n灯「ねえ、放課後ちょっとだけ付き合ってくれない？」\n紬「また何か企んでる顔だね」\n灯「ちがうって、ほんとにちょっとだけ！」\n```",
    );
    let task = ai::with_dialogue_request(
        &task_of(&project, "character_dialogue"),
        &project,
        &DialogueRequest {
            entry: akari.clone(),
            partner_entry: Some(tsumugi),
            partner_name: None,
            topic: Some("放課後に相談を持ちかける".to_owned()),
            lines: Some(6),
        },
    )
    .unwrap();
    let out = ai::run_task(
        &project,
        &ir,
        &sources,
        &task,
        None,
        &local_conn(&url),
        None,
        None,
        &CallOptions::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let req_body = h.join().unwrap();
    assert!(!req_body.contains("response_format"));
    let dialogue = out.dialogue.expect("dialogue parsed");
    assert!(dialogue.starts_with("灯「ねえ"));
    assert!(!dialogue.contains("```"));

    // 5. character_dialogue_reflect
    let (url, h) = start_mock_openai_server(
        r#"{"candidates":[{"label":"掛け合いから抽出","fields":[{"key":"speech","value":"語尾を伸ばしつつ『ちがうって』と照れ隠しに否定する"}]}]}"#,
    );
    let task = ai::with_field_candidates_request(
        &task_of(&project, "character_dialogue_reflect"),
        &project,
        &FieldCandidatesRequest::DialogueReflect(DialogueReflectRequest {
            entry: akari,
            dialogue,
            keys: Vec::new(),
            direction: None,
        }),
    )
    .unwrap();
    let out = ai::run_task(
        &project,
        &ir,
        &sources,
        &task,
        None,
        &local_conn(&url),
        None,
        None,
        &CallOptions::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let _ = h.join().unwrap();
    assert_eq!(out.field_candidates.len(), 1);
    assert_eq!(out.field_candidates[0].fields[0].key, "speech");
}

#[test]
fn adopt_field_proposals_guards_modes_noop_conflicts_and_integrity() {
    let dir = std::env::temp_dir().join(format!("scn-dev-adopt-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir_all(&houkago_dir(), &dir);
    let mut ws = Workspace::open(&dir).unwrap();
    let akari = "bible/entries/character/akari.md";
    let initial = fs::read_to_string(dir.join(akari)).unwrap();

    // 1. 置き換え・追記・リスト重複除去・本文追記を1回で原子的に適用する。
    let edit = ws
        .adopt_field_proposals(
            akari,
            &[
                FieldAdoptItem {
                    key: "want".to_owned(),
                    value: json!("廃部前に文化祭で最高の発表をしたい"),
                    mode: FieldAdoptMode::Replace,
                },
                FieldAdoptItem {
                    key: "speech".to_owned(),
                    value: json!("焦ると『ちがうって』と語尾が早くなる"),
                    mode: FieldAdoptMode::Append,
                },
                FieldAdoptItem {
                    key: "aliases".to_owned(),
                    value: json!(["あかり", "アカリっち"]),
                    mode: FieldAdoptMode::AddUnique,
                },
                FieldAdoptItem {
                    key: BODY_KEY.to_owned(),
                    value: json!("深掘りメモ：姉への複雑な憧れがある。"),
                    mode: FieldAdoptMode::Append,
                },
            ],
            &initial,
            "character_candidates",
            "test-local",
        )
        .unwrap();
    let saved_text = match edit {
        AdoptEdit::Saved {
            text,
            changes,
            diffs,
            prior_provenance,
        } => {
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].path, akari);
            assert_eq!(changes[0].before.as_deref(), Some(initial.as_str()));
            assert_eq!(changes[0].after.as_deref(), Some(text.as_str()));
            assert_eq!(diffs.len(), 4);
            assert_eq!(prior_provenance.len(), 4);
            text
        }
        other => panic!("expected Saved, got {other:?}"),
    };
    let entry = ws
        .project()
        .bible
        .entries
        .iter()
        .find(|e| e.path == akari)
        .unwrap();
    assert_eq!(
        entry.fields.get("want"),
        Some(&json!("廃部前に文化祭で最高の発表をしたい"))
    );
    let aliases = entry.fields.get("aliases").unwrap().as_array().unwrap();
    assert_eq!(aliases.iter().filter(|v| **v == json!("あかり")).count(), 1);
    assert!(aliases.contains(&json!("アカリっち")));
    let prov = read_provenance(&dir).unwrap();
    for key in ["want", "speech", "aliases", BODY_KEY] {
        assert!(
            prov.records.iter().any(|r| {
                r.field() == Some((akari, key))
                    && r.origin == AI
                    && r.task == "character_candidates"
            }),
            "provenance missing for {key}: {:?}",
            prov.records
        );
    }

    // 2. 無変更（すでに含まれる alias のみの AddUnique）はファイルも出自も更新しない！
    let prov_before = prov.records.len();
    let noop = ws
        .adopt_field_proposals(
            akari,
            &[FieldAdoptItem {
                key: "aliases".to_owned(),
                value: json!(["あかり"]),
                mode: FieldAdoptMode::AddUnique,
            }],
            &saved_text,
            "noop_task",
            "m",
        )
        .unwrap();
    assert!(matches!(
        noop,
        AdoptEdit::Saved {
            changes,
            diffs,
            prior_provenance,
            ..
        } if changes.is_empty() && diffs.is_empty() && prior_provenance.is_empty()
    ));
    assert_eq!(
        read_provenance(&dir).unwrap().records.len(),
        prov_before,
        "no-op AddUnique must not record AI provenance"
    );

    // 3. 他キャラと重複する呼び名（紬の別名「つむぎ」）は話者解決を壊すため拒否。
    assert!(
        ws.adopt_field_proposals(
            akari,
            &[FieldAdoptItem {
                key: "aliases".to_owned(),
                value: json!(["つむぎ"]),
                mode: FieldAdoptMode::AddUnique,
            }],
            &saved_text,
            "t",
            "m",
        )
        .is_err()
    );

    // 4. 保護キー（id / name / status）、未トリムキー、型不一致、モード不一致は拒否。
    for bad in [
        FieldAdoptItem {
            key: "id".to_owned(),
            value: json!("x"),
            mode: FieldAdoptMode::Replace,
        },
        FieldAdoptItem {
            key: "name".to_owned(),
            value: json!(["bad"]),
            mode: FieldAdoptMode::Replace,
        },
        FieldAdoptItem {
            key: " #body ".to_owned(),
            value: json!("x"),
            mode: FieldAdoptMode::Replace,
        },
        FieldAdoptItem {
            key: " want ".to_owned(),
            value: json!("x"),
            mode: FieldAdoptMode::Replace,
        },
        FieldAdoptItem {
            key: "want".to_owned(),
            value: json!(["not_a_list"]),
            mode: FieldAdoptMode::AddUnique,
        },
        FieldAdoptItem {
            key: "org".to_owned(),
            value: json!("extra"),
            mode: FieldAdoptMode::Append,
        },
        FieldAdoptItem {
            key: "removed_field".to_owned(),
            value: json!("x"),
            mode: FieldAdoptMode::Replace,
        },
    ] {
        assert!(
            ws.adopt_field_proposals(akari, std::slice::from_ref(&bad), &saved_text, "t", "m")
                .is_err(),
            "must reject {bad:?}"
        );
    }

    // 5. 外部編集衝突時は無変更かつ project() も最新へリロードされる。
    let external =
        scn_core::bible::set_field(&saved_text, "conflict", &json!("外で書き換えた")).unwrap();
    fs::write(dir.join(akari), &external).unwrap();
    let conflict = ws
        .adopt_field_proposals(
            akari,
            &[FieldAdoptItem {
                key: "conflict".to_owned(),
                value: json!("衝突する案"),
                mode: FieldAdoptMode::Replace,
            }],
            &saved_text,
            "t",
            "m",
        )
        .unwrap();
    assert!(matches!(conflict, AdoptEdit::Conflict { .. }));
    assert_eq!(
        ws.project()
            .bible
            .entries
            .iter()
            .find(|e| e.path == akari)
            .unwrap()
            .fields
            .get("conflict"),
        Some(&json!("外で書き換えた")),
        "conflict must reload workspace.project() to match disk"
    );

    // 6. 壊れた YAML フロントマターや id 変更は必ず Conflict になる。
    let broken_yaml = "---\nid: akari\nbad: [\n---\n";
    let broken_res = ws
        .adopt_field_proposals(
            akari,
            &[FieldAdoptItem {
                key: "want".to_owned(),
                value: json!("x"),
                mode: FieldAdoptMode::Replace,
            }],
            broken_yaml,
            "t",
            "m",
        )
        .unwrap();
    assert!(matches!(broken_res, AdoptEdit::Conflict { .. }));

    // 7. 閉じ `---` の後ろに改行が無いファイルに `#body` を書いてもフロントマターが壊れない！
    let unterminated = "---\r\nid: akari\r\nname: 灯\r\n---";
    fs::write(dir.join(akari), unterminated).unwrap();
    ws.reload_settings().unwrap();
    let unterm_res = ws
        .adopt_field_proposals(
            akari,
            &[
                FieldAdoptItem {
                    key: "want".to_owned(),
                    value: json!("OK"),
                    mode: FieldAdoptMode::Replace,
                },
                FieldAdoptItem {
                    key: BODY_KEY.to_owned(),
                    value: json!("hi"),
                    mode: FieldAdoptMode::Replace,
                },
            ],
            unterminated,
            "t",
            "m",
        )
        .unwrap();
    let unterm_saved = match unterm_res {
        AdoptEdit::Saved { text, .. } => text,
        other => panic!("expected Saved, got {other:?}"),
    };
    assert!(has_front(&unterm_saved));
    let fields_after = front_fields(&unterm_saved).unwrap();
    assert_eq!(fields_after.get("id"), Some(&json!("akari")));
    assert_eq!(fields_after.get("want"), Some(&json!("OK")));

    // 8. フロントマター無しのファイルへ `#body` 経由で偽フロントマターを注入できない。
    let no_front_path = dir.join("concept.md");
    fs::write(&no_front_path, "ただの本文\n").unwrap();
    let inject = ws
        .adopt_field_proposals(
            "concept.md",
            &[FieldAdoptItem {
                key: BODY_KEY.to_owned(),
                value: json!("---\nid: bad\nstatus: ok\n---\nhi"),
                mode: FieldAdoptMode::Replace,
            }],
            "ただの本文\n",
            "t",
            "m",
        )
        .unwrap();
    assert!(matches!(inject, AdoptEdit::Unsupported { .. }));
    assert_eq!(fs::read_to_string(&no_front_path).unwrap(), "ただの本文\n");

    // 9. Unix: 作品フォルダの外を指すシンボリックリンクには書き込まない。
    #[cfg(unix)]
    {
        let outside =
            std::env::temp_dir().join(format!("scn-dev-outside-{}.md", std::process::id()));
        fs::write(&outside, "---\nid: ext\nname: 外部\n---\n").unwrap();
        let link = dir.join("bible/entries/character/ext.md");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let _ = ws.reload_settings();
        let res = ws.adopt_field_proposals(
            "bible/entries/character/ext.md",
            &[FieldAdoptItem {
                key: "want".to_owned(),
                value: json!("書き換え試行"),
                mode: FieldAdoptMode::Replace,
            }],
            "---\nid: ext\nname: 外部\n---\n",
            "t",
            "m",
        );
        assert!(res.is_err(), "symlink escape must be rejected");
        assert_eq!(
            fs::read_to_string(&outside).unwrap(),
            "---\nid: ext\nname: 外部\n---\n"
        );
        let _ = fs::remove_file(&outside);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn overhaul_mock_server_and_keep_keys_enforcement() {
    let project = load_project(&houkago_dir()).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&houkago_dir());
    let akari = "bible/entries/character/akari.md";

    let base = task_of(&project, "character_overhaul");
    assert_eq!(base.output, TaskOutput::FieldCandidates);

    // 方針転換の指示が空なら拒否、非キャラクターエントリも拒否。
    assert!(
        ai::with_field_candidates_request(
            &base,
            &project,
            &FieldCandidatesRequest::Overhaul(EntryOverhaulRequest {
                entry: akari.to_owned(),
                direction: "   ".to_owned(),
                ..Default::default()
            }),
        )
        .is_err()
    );
    assert!(
        ai::with_field_candidates_request(
            &base,
            &project,
            &FieldCandidatesRequest::Overhaul(EntryOverhaulRequest {
                entry: "bible/entries/foreshadow/hairpin.md".to_owned(),
                direction: "変更".to_owned(),
                ..Default::default()
            }),
        )
        .is_err()
    );

    // keep_keys で守った項目（first_person）はプロンプトにも明記され、応答に含まれても強制除外される。
    let task = ai::with_field_candidates_request(
        &base,
        &project,
        &FieldCandidatesRequest::Overhaul(EntryOverhaulRequest {
            entry: akari.to_owned(),
            direction: "臆病な優等生から、罪悪感を抱えた皮肉屋へ路線変更する".to_owned(),
            keep_keys: vec!["first_person".to_owned()],
            keys: Vec::new(),
            count: Some(1),
        }),
    )
    .unwrap();
    assert!(
        task.prompt
            .as_deref()
            .unwrap()
            .contains("守る項目（変えてはいけない制約）：first_person")
    );
    assert!(
        !task
            .target_keys
            .as_ref()
            .unwrap()
            .contains(&"first_person".to_owned())
    );

    let reply = json!({
        "candidates": [{
            "label": "罪悪感を隠す皮肉屋へ転換",
            "reason": "一人称は保ちつつ、欲求・葛藤・口調を皮肉な防衛機制へ揃えた",
            "fields": [
                {"key": "first_person", "value": "俺"},
                {"key": "want", "value": "過去の過ちを誰にも知られずに部室を畳みたい"},
                {"key": "conflict", "value": "本音を隠して突き放すほど、紬を傷つけてしまう"},
                {"key": "speech", "value": "丁寧語を崩さず、皮肉を混ぜて距離を取る"}
            ]
        }]
    })
    .to_string();
    let (url, h) = start_mock_openai_server(&reply);
    let out = ai::run_task(
        &project,
        &ir,
        &sources,
        &task,
        None,
        &local_conn(&url),
        None,
        None,
        &CallOptions::default(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    let _ = h.join().unwrap();
    assert_eq!(out.field_candidates.len(), 1);
    let keys: Vec<&str> = out.field_candidates[0]
        .fields
        .iter()
        .map(|f| f.key.as_str())
        .collect();
    assert_eq!(keys, vec!["want", "conflict", "speech"]);
    assert!(
        out.unread.iter().any(|n| n.contains("first_person")),
        "kept field returned by LLM must be reported as skipped: {:?}",
        out.unread
    );
}

#[test]
fn snapshot_entry_and_adopt_undo_roundtrip_with_provenance() {
    let dir = std::env::temp_dir().join(format!("scn-dev-undo-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir_all(&houkago_dir(), &dir);
    let mut ws = Workspace::open(&dir).unwrap();
    let akari = "bible/entries/character/akari.md";

    // 本文にバッククォート3連を含めても、スナップショット退避のコードフェンスが壊れない。
    let initial_raw = fs::read_to_string(dir.join(akari)).unwrap();
    let with_fence = format!("{initial_raw}\n```note\nメモ\n```\n");
    fs::write(dir.join(akari), &with_fence).unwrap();
    ws.reload_settings().unwrap();

    // 1. 先に conflict だけ AI 出自にしておき、Undo 時に human と ai の両方が正確に復元されることを確かめる。
    let first_adopt = ws
        .adopt_field_proposals(
            akari,
            &[FieldAdoptItem {
                key: "conflict".to_owned(),
                value: json!("以前のAI案の葛藤"),
                mode: FieldAdoptMode::Replace,
            }],
            &with_fence,
            "character_candidates",
            "old-model",
        )
        .unwrap();
    let pre_overhaul_text = match first_adopt {
        AdoptEdit::Saved { text, .. } => text,
        other => panic!("expected Saved, got {other:?}"),
    };

    // 2. 見直し前スナップショットを退避（status: 保留、タグに「設定スナップショット」、人手出自）。
    let (snap_file, snap_text) = ws
        .snapshot_entry(akari, Some("皮肉屋への大幅見直し前"))
        .unwrap();
    assert!(snap_file.starts_with("ideas/"));
    assert!(snap_text.contains("status: 保留"), "{snap_text}");
    assert!(snap_text.contains("設定スナップショット"), "{snap_text}");
    assert!(snap_text.contains("皮肉屋への大幅見直し前"), "{snap_text}");
    assert!(snap_text.contains("````markdown"), "{snap_text}");
    assert!(snap_text.contains("```note"), "{snap_text}");
    let prov_after_snap = read_provenance(&dir).unwrap();
    assert!(
        !prov_after_snap
            .latest_fields()
            .get(&(snap_file.as_str(), BODY_KEY))
            .is_some_and(|r| r.origin == AI),
        "snapshot must not be marked AI provenance"
    );
    // 非設定ファイルは退避拒否。
    assert!(ws.snapshot_entry("story/chapter01.scn", None).is_err());

    // 3. 大幅見直しの一括採用（want は元が human、conflict は元が old-model の AI）。
    let overhaul_edit = ws
        .adopt_field_proposals(
            akari,
            &[
                FieldAdoptItem {
                    key: "want".to_owned(),
                    value: json!("見直し後の欲求"),
                    mode: FieldAdoptMode::Replace,
                },
                FieldAdoptItem {
                    key: "conflict".to_owned(),
                    value: json!("見直し後の葛藤"),
                    mode: FieldAdoptMode::Replace,
                },
            ],
            &pre_overhaul_text,
            "character_overhaul",
            "new-model",
        )
        .unwrap();
    let (after_text, changes, diffs, prior_provenance) = match overhaul_edit {
        AdoptEdit::Saved {
            text,
            changes,
            diffs,
            prior_provenance,
        } => (text, changes, diffs, prior_provenance),
        other => panic!("expected Saved, got {other:?}"),
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(diffs.len(), 2);
    assert!(diffs.iter().any(|d| d.key == "want"));
    assert!(diffs.iter().any(|d| d.key == "conflict"));
    assert_eq!(prior_provenance.len(), 2);

    // 4. 一括 Undo（restore_entry_files）：ファイル内容と出自が元の状態へ戻り、退避メモは残る。
    ws.restore_entry_files(&changes, &prior_provenance).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join(akari)).unwrap(),
        pre_overhaul_text
    );
    assert!(
        dir.join(&snap_file).exists(),
        "snapshot memo must stay on disk"
    );
    let prov_after_undo = read_provenance(&dir).unwrap();
    let latest = prov_after_undo.latest_fields();
    assert_eq!(
        latest.get(&(akari, "want")).map(|r| r.origin.as_str()),
        Some(HUMAN),
        "want must revert to human origin"
    );
    let restored_conflict = latest.get(&(akari, "conflict")).unwrap();
    assert_eq!(restored_conflict.origin, AI);
    assert_eq!(restored_conflict.task, "character_candidates");
    assert_eq!(restored_conflict.model, "old-model");

    // 5. すでに元に戻した（ディスクが `after` と違う）状態での再 Undo は拒否される。
    assert!(ws.restore_entry_files(&changes, &prior_provenance).is_err());

    // 6. 採用後にディスクで手編集された場合も Undo は拒否し、手編集を上書きしない。
    fs::write(dir.join(akari), format!("{after_text}\n手動追記\n")).unwrap();
    assert!(ws.restore_entry_files(&changes, &prior_provenance).is_err());
    assert!(
        fs::read_to_string(dir.join(akari))
            .unwrap()
            .contains("手動追記")
    );

    // 7. 非設定ファイル（章ファイル）や不正な origin は拒否される。
    assert!(
        ws.restore_entry_files(
            &[scn_core::workspace::FileChange {
                path: "story/chapter01.scn".to_owned(),
                before: Some("a".to_owned()),
                after: Some("b".to_owned()),
            }],
            &[],
        )
        .is_err()
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn impact_scope_diff_and_mock_scan_with_strict_schema_and_8k_budget() {
    let project = load_project(&houkago_dir()).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&houkago_dir());
    let akari = "bible/entries/character/akari.md";

    // 1. impact_findings_schema は OpenAI / Codex strict JSON Schema 互換。
    let schema = ai::output_schema(TaskOutput::ImpactFindings).unwrap();
    let strict = ai::codex_strict_schema(&schema.schema).unwrap();
    assert_eq!(strict["additionalProperties"], json!(false));

    // 2. diff_entry_texts：変更前後の差分抽出、CRLF 無視、壊れた YAML 拒否。
    let before = fs::read_to_string(houkago_dir().join(akari)).unwrap();
    let crlf_same = before.replace('\n', "\r\n");
    assert!(
        ai::diff_entry_texts(&project, akari, &before, &crlf_same)
            .unwrap()
            .is_empty()
    );
    let after_changed = scn_core::bible::set_field(&before, "first_person", &json!("僕")).unwrap();
    let diffs = ai::diff_entry_texts(&project, akari, &before, &after_changed).unwrap();
    assert_eq!(diffs.len(), 1);
    assert_eq!(diffs[0].key, "first_person");
    assert_eq!(diffs[0].after, Some(json!("僕")));
    assert!(ai::diff_entry_texts(&project, akari, "---\nbad: [\n---\n", &before).is_err());

    // 3. compute_impact_scope：逆引きで登場シーン・あらすじ・関連設定（伏線・他キャラ）・変数を取得。
    let scope = ai::compute_impact_scope(&project, &ir, &sources, akari, diffs.clone()).unwrap();
    assert!(!scope.scenes.is_empty(), "akari must have appearing scenes");
    assert!(
        !scope.synopses.is_empty(),
        "houkago must have matching synopses"
    );
    assert!(
        scope
            .related_entries
            .iter()
            .any(|r| r.target_kind == ImpactTargetKind::Foreshadow),
        "shared-scene or referencing foreshadow must be discovered: {:?}",
        scope.related_entries
    );

    // 4. 8K ローカル予算でも target_entry（差分込み）が保護され、impact_excerpts が優先的に削られる。
    let base = task_of(&project, "character_impact_scan");
    let task = ai::with_impact_scan_request(
        &base,
        &project,
        &ImpactScanRequest {
            entry: akari.to_owned(),
            diffs: diffs.clone(),
            before_text: None,
            change_summary: Some("一人称を僕に変え、防衛的な口調にする".to_owned()),
            focus: Some("既存シーンの台詞と伏線".to_owned()),
        },
    )
    .unwrap();
    let assembled_full = ai::assemble(&project, &ir, &sources, &task, None, 200_000);
    assert!(
        assembled_full.problem.is_none(),
        "{:?}",
        assembled_full.problem
    );
    assert!(
        assembled_full
            .sections
            .iter()
            .any(|s| s.item == "target_entry" && s.text.contains("設定の変更差分")),
        "diff must live inside protected target_entry"
    );
    assert!(
        assembled_full
            .sections
            .iter()
            .any(|s| s.item == "impact_scope")
    );
    assert!(
        assembled_full
            .sections
            .iter()
            .any(|s| s.item == "impact_excerpts")
    );
    // 狭い予算では concept・impact_excerpts が削られ、target_entry と impact_scope は残る。
    let tight_limit = assembled_full.tokens.saturating_sub(420);
    let assembled_tight = ai::assemble(
        &project,
        &ir,
        &sources,
        &task,
        None,
        TokenBudget {
            context_tokens: tight_limit + 500,
            output_tokens: Some(500),
        },
    );
    assert!(
        assembled_tight.problem.is_none(),
        "tight local budget should succeed by trimming concept/excerpts: {:?}",
        assembled_tight.problem
    );
    assert!(
        assembled_tight
            .sections
            .iter()
            .any(|s| s.item == "target_entry")
    );
    assert!(
        assembled_tight
            .sections
            .iter()
            .any(|s| s.item == "impact_scope")
    );
    assert!(
        assembled_tight
            .trimmed
            .iter()
            .any(|t| t.item == "impact_excerpts"),
        "impact_excerpts should trim before target_entry/impact_scope: {:?}",
        assembled_tight.trimmed
    );

    // 5. 模擬 HTTP サーバーで全種別の指摘解決と架空対象の unresolved 判定を検証。
    let first_scene = &scope.scenes[0].scene;
    let first_syn = &scope.synopses[0].file;
    let first_line_id = scn_core::index::build_index(&project, &ir)
        .line_ids
        .iter()
        .find(|l| l.location.scene == *first_scene)
        .unwrap()
        .id
        .clone();
    let reply = json!({
        "findings": [
            {
                "target_kind": "scene",
                "target": first_scene,
                "line": format!("^{first_line_id}"),
                "severity": "error",
                "message": "台詞の一人称が旧設定のままです",
                "suggestion": "一人称を「僕」へ直す"
            },
            {
                "target_kind": "scene",
                "target": first_scene,
                "line": "zzzz99",
                "severity": "warning",
                "message": "架空の行IDを含むシーン指摘",
                "suggestion": null
            },
            {
                "target_kind": "synopsis",
                "target": first_syn,
                "line": null,
                "severity": "warning",
                "message": "あらすじの性格描写が旧設定のまま",
                "suggestion": "あらすじの記述を合わせる"
            },
            {
                "target_kind": "foreshadow",
                "target": "hairpin",
                "line": null,
                "severity": "info",
                "message": "伏線の動機を見直す余地あり",
                "suggestion": "truth を更新する"
            },
            {
                "target_kind": "character",
                "target": "tsumugi",
                "line": null,
                "severity": "warning",
                "message": "紬との関係温度差が変わる",
                "suggestion": "紬側の口調・印象を調整"
            },
            {
                "target_kind": "scene",
                "target": "s999_ghost",
                "line": null,
                "severity": "error",
                "message": "存在しないシーンへのハルシネーション指摘",
                "suggestion": null
            }
        ]
    })
    .to_string();
    let (url, h) = start_mock_openai_server(&reply);
    let out = ai::run_task(
        &project,
        &ir,
        &sources,
        &task,
        None,
        &local_conn(&url),
        None,
        None,
        &CallOptions::default(),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    let _ = h.join().unwrap();
    assert!(out.unread.is_empty(), "{:?}", out.unread);
    assert_eq!(out.impact_findings.len(), 6);
    // 1. 実在行IDで解決。
    assert_eq!(out.impact_findings[0].target_kind, ImpactTargetKind::Scene);
    assert!(!out.impact_findings[0].unresolved);
    assert!(out.impact_findings[0].file.is_some());
    assert!(out.impact_findings[0].span.is_some());
    assert_eq!(
        out.impact_findings[0].line.as_deref(),
        Some(first_line_id.as_str())
    );
    // 2. 実在シーン＋架空行IDは unresolved: true（シーン位置は案内できる）。
    assert!(out.impact_findings[1].unresolved);
    assert!(out.impact_findings[1].file.is_some());
    // 3. 実在あらすじへ解決。
    assert_eq!(
        out.impact_findings[2].target_kind,
        ImpactTargetKind::Synopsis
    );
    assert!(!out.impact_findings[2].unresolved);
    assert_eq!(
        out.impact_findings[2].file.as_deref(),
        Some(first_syn.as_str())
    );
    // 4. 実在伏線へ解決。
    assert_eq!(
        out.impact_findings[3].target_kind,
        ImpactTargetKind::Foreshadow
    );
    assert!(!out.impact_findings[3].unresolved);
    assert_eq!(
        out.impact_findings[3].file.as_deref(),
        Some("bible/entries/foreshadow/hairpin.md")
    );
    // 5. 実在キャラへ解決。
    assert_eq!(
        out.impact_findings[4].target_kind,
        ImpactTargetKind::Character
    );
    assert!(!out.impact_findings[4].unresolved);
    assert_eq!(
        out.impact_findings[4].file.as_deref(),
        Some("bible/entries/character/tsumugi.md")
    );
    // 6. 架空シーンは unresolved: true かつ file: None。
    assert!(out.impact_findings[5].unresolved);
    assert!(out.impact_findings[5].file.is_none());

    // 変更差分も変更概要も空なら拒否。
    assert!(
        ai::with_impact_scan_request(
            &base,
            &project,
            &ImpactScanRequest {
                entry: akari.to_owned(),
                diffs: Vec::new(),
                before_text: None,
                change_summary: None,
                focus: None,
            },
        )
        .is_err()
    );
}

#[test]
fn tri_review_regressions_impact_scope_8k_mentions_and_strict_resolution() {
    let dir = std::env::temp_dir().join(format!("scn-dev-tri-impact-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir_all(&houkago_dir(), &dir);

    let akari = "bible/entries/character/akari.md";

    // 0. まずサンプルそのままの houkago で言及のみシーン s011 が必ず拾われることを検証。
    let base_project = load_project(&dir).unwrap();
    let base_ir = analyze(&base_project);
    let base_sources = ai::read_sources(&dir);
    let base_scope =
        ai::compute_impact_scope(&base_project, &base_ir, &base_sources, akari, Vec::new())
            .unwrap();
    let s011 = base_scope
        .scenes
        .iter()
        .find(|s| s.scene == "s011")
        .expect("mention-only scene s011 must be discovered for akari");
    assert!(s011.mention_only, "s011 must be flagged mention_only");

    // 1. 複合語誤爆防止（街灯・点灯）、ID話者（akari「…」）、旧呼び名言及、遅い位置のあらすじ言及、
    //    関係性・汎用エントリ・13本の長文あらすじ・2000文字本文差分を仕込む。
    let extra_chapter = r#"## 街灯だけのシーン #s901
街灯の下で点灯を確認しただけ。 ^z901
-> s902

## ID話者シーン #s902
akari「だれ？ ID話者テスト」 ^z902
-> s903

## 旧あだ名シーン #s903
紬「旧あだ名の頃を覚えてる？」 ^z903
-> s010
"#;
    fs::write(dir.join("story/chapter99_extra.scn"), extra_chapter).unwrap();

    // 関係性エントリと汎用場所エントリを追加。
    fs::create_dir_all(dir.join("bible/entries/relationship")).unwrap();
    fs::write(
        dir.join("bible/entries/relationship/minato_akari.md"),
        "---\nid: minato_akari\nname: 湊と灯\nfrom: minato\nto: akari\nsummary: 放課後に屋上で話す間柄\n---\n静かな信頼関係。\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("bible/entries/place")).unwrap();
    fs::write(
        dir.join("bible/entries/place/rooftop_ext.md"),
        "---\nid: rooftop_ext\nname: 旧校舎の屋上\n---\n夕日が差す。\n",
    )
    .unwrap();
    // 13本の長文あらすじ（700文字超の後半にだけ「灯」が出るあらすじを含む）とルート未設定あらすじを作成。
    fs::write(
        dir.join("plot/unnamed.md"),
        "---\n---\nルート未設定の共通あらすじで灯が言及される。\n",
    )
    .unwrap();
    let filler = "物語の背景説明が静かに続く。".repeat(55); // ~715 chars
    for i in 1..=13 {
        let body = format!(
            "---\nroute: extra_{i}\n---\n{filler}\n後半の重要段落：灯が転校の真意を語る（あらすじ{i}）。\n"
        );
        fs::write(dir.join(format!("plot/extra_{i:02}.md")), body).unwrap();
    }

    // 2,000文字の本文を書き込んだうえで #body 差分と旧呼び名・削除済み独自キーを組み立てる。
    let orig_akari = fs::read_to_string(dir.join(akari)).unwrap();
    let long_before_body = "変更前の長文メモ。".repeat(220);
    let long_after_body = format!("{long_before_body}\nここだけ新しく変わった方針転換の結論。");
    let akari_after = format!("{orig_akari}\n{long_after_body}\n");
    fs::write(dir.join(akari), &akari_after).unwrap();

    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&dir);

    let diffs = vec![
        ai::FieldDiffItem {
            key: "aliases".to_owned(),
            before: Some(json!(["あかり", "灯ちゃん", "旧あだ名"])),
            after: Some(json!(["あかり", "灯ちゃん"])),
        },
        ai::FieldDiffItem {
            key: "notes_private".to_owned(),
            before: Some(json!("削除された独自メモ")),
            after: None,
        },
        ai::FieldDiffItem {
            key: BODY_KEY.to_owned(),
            before: Some(json!(long_before_body)),
            after: Some(json!(long_after_body)),
        },
    ];

    // 2. 逆引き検証：街灯は誤爆せず、ID話者と旧あだ名は拾われ、削除済み独自キーも保持される。
    let scope = ai::compute_impact_scope(&project, &ir, &sources, akari, diffs.clone()).unwrap();
    assert!(
        !scope.scenes.iter().any(|s| s.scene == "s901"),
        "compound words 街灯/点灯 must not match single-char name 灯"
    );
    assert!(
        scope
            .scenes
            .iter()
            .any(|s| s.scene == "s902" && !s.mention_only),
        "ID speaker scene s902 must be discovered as appearance"
    );
    assert!(
        scope
            .scenes
            .iter()
            .any(|s| s.scene == "s903" && s.mention_only),
        "removed alias scene s903 must be discovered via diffs"
    );

    let base = task_of(&project, "character_impact_scan");
    let task = ai::with_impact_scan_request(
        &base,
        &project,
        &ImpactScanRequest {
            entry: akari.to_owned(),
            diffs,
            before_text: None,
            change_summary: None,
            focus: None,
        },
    )
    .unwrap();
    // 削除された独自キー `notes_private` が消えずに残っている。
    assert!(
        task.target_diffs
            .as_ref()
            .unwrap()
            .iter()
            .any(|d| d.key == "notes_private"),
        "deleted custom field diff must survive normalization"
    );

    // 3. 十分な予算で ID 話者の ^z902 が抜粋に入り、700文字超の後半あらすじ文も窓抜き出しされる。
    let full = ai::assemble(&project, &ir, &sources, &task, None, 200_000);
    assert!(full.problem.is_none(), "{:?}", full.problem);
    let excerpts = full
        .sections
        .iter()
        .find(|s| s.item == "impact_excerpts")
        .expect("impact_excerpts must exist");
    assert!(
        excerpts.text.contains("^z902"),
        "ID speaker line ^z902 must appear in excerpts: {}",
        excerpts.text
    );
    let scope_sec = full
        .sections
        .iter()
        .find(|s| s.item == "impact_scope")
        .unwrap();
    assert!(
        scope_sec
            .text
            .contains("後半の重要段落：灯が転校の真意を語る"),
        "late synopsis match past 600 chars must be windowed into impact_scope"
    );

    // 4. 実固定の 8K 予算（8192 / 2048 -> 入力上限 6144）で 13 長文あらすじ＋2000字本文差分でも
    //    impact_scope が段階短縮で必ず生き残り、根拠ゼロの偽クリーンにならない！
    let budget_8k = TokenBudget {
        context_tokens: 8192,
        output_tokens: Some(2048),
    };
    let at_8k = ai::assemble(&project, &ir, &sources, &task, None, budget_8k);
    assert!(
        at_8k.problem.is_none(),
        "8K budget with 13 synopses and 2000-char body diff must fit via shortening: {:?}",
        at_8k.problem
    );
    assert!(at_8k.tokens <= 6144, "tokens={}", at_8k.tokens);
    assert!(
        at_8k.sections.iter().any(|s| s.item == "impact_scope"),
        "impact_scope MUST NOT be removed on 8K"
    );
    assert!(
        at_8k
            .trimmed
            .iter()
            .any(|t| t.item == "impact_scope" && t.how == "shortened"),
        "impact_scope should be shortened rather than removed: {:?}",
        at_8k.trimmed
    );
    // 極小予算では impact_scope を削って通すのではなく problem で実行拒否する。
    let too_small = ai::assemble(
        &project,
        &ir,
        &sources,
        &task,
        None,
        TokenBudget {
            context_tokens: 500,
            output_tokens: Some(100),
        },
    );
    assert!(
        too_small.problem.is_some(),
        "impossibly tiny budget must refuse rather than running without impact_scope"
    );
    assert!(too_small.sections.iter().any(|s| s.item == "impact_scope"));

    // 5. カスタムタスク（context: [impact_scope] のみ、target_entry 無し）でも差分ブロックが消えない。
    let mut custom_task = task.clone();
    custom_task.context = vec![scn_core::ai::ContextItem::ImpactScope];
    let custom_asm = ai::assemble(&project, &ir, &sources, &custom_task, None, 200_000);
    let custom_scope = custom_asm
        .sections
        .iter()
        .find(|s| s.item == "impact_scope")
        .unwrap();
    assert!(
        custom_scope.text.contains("設定の変更差分"),
        "custom impact_scope-only task must still include diff values"
    );

    // 6. 生の impact_findings_schema() が closed かつ nullable で、codex_strict_schema とも整合する。
    let raw_schema = ai::impact_findings_schema().schema;
    assert_eq!(raw_schema["additionalProperties"], json!(false));
    let item_schema = &raw_schema["properties"]["findings"]["items"];
    assert_eq!(item_schema["additionalProperties"], json!(false));
    assert_eq!(
        item_schema["properties"]["line"]["type"],
        json!(["string", "null"])
    );
    assert_eq!(
        item_schema["properties"]["suggestion"]["type"],
        json!(["string", "null"])
    );
    assert!(ai::codex_strict_schema(&raw_schema).is_some());

    // 7. ターゲット解決の厳密性・全6種別・矛盾行ID・型不一致・空/途中切れ応答の検証。
    let idx = scn_core::index::build_index(&project, &ir);
    let s010_line = idx
        .line_ids
        .iter()
        .find(|l| l.location.scene == "s010")
        .unwrap()
        .id
        .clone();
    let cases = json!({
        "findings": [
            // 別シーンの行IDは s012 のまま unresolved: true（s010 へ勝手に書き換えない）
            { "target_kind": "scene", "target": "s012", "line": format!("^{s010_line}"), "severity": "error", "message": "別シーン行ID" },
            // あらすじにシーン行IDが付いても Scene へ乗っ取らず unresolved: true
            { "target_kind": "synopsis", "target": "plot/akari.md（ルート：灯）", "line": &s010_line, "severity": "warning", "message": "あらすじ+行ID" },
            // キャラに架空行IDが付いたら unresolved: true（黙って捨てない）
            { "target_kind": "character", "target": "akari", "line": "absent99", "severity": "warning", "message": "キャラ+架空行ID" },
            // 型不一致：character 指定で伏線 hairpin を渡しても解決しない
            { "target_kind": "character", "target": "hairpin", "line": null, "severity": "warning", "message": "型不一致" },
            // 全6種別のうち未テストだった relationship と汎用 entry（見出し表記も含む）
            { "target_kind": "relationship", "target": "[relationship] 湊と灯（minato_akari、bible/entries/relationship/minato_akari.md / 参照）", "line": null, "severity": "critical", "message": "関係性" },
            { "target_kind": "entry", "target": "rooftop_ext", "line": null, "severity": "info", "message": "汎用場所" },
            // ルートの無いシーンのあらすじ表現も解決する
            { "target_kind": "synopsis", "target": "ルートの無いシーン", "line": null, "severity": "info", "message": "共通あらすじ" }
        ]
    })
    .to_string();
    let (resolved, unread) = ai::parse_and_resolve_impact_findings(&cases, &project, &ir, &sources);
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(resolved.len(), 7);
    assert_eq!(resolved[0].target_id.as_deref(), Some("s012"));
    assert!(resolved[0].unresolved);
    assert_eq!(resolved[1].target_kind, ImpactTargetKind::Synopsis);
    assert!(resolved[1].unresolved);
    assert_eq!(resolved[2].target_kind, ImpactTargetKind::Character);
    assert!(resolved[2].unresolved);
    assert!(resolved[3].unresolved && resolved[3].file.is_none());
    assert_eq!(resolved[4].target_kind, ImpactTargetKind::Relationship);
    assert!(!resolved[4].unresolved);
    assert_eq!(resolved[4].severity, ai::FindingSeverity::Error);
    assert_eq!(resolved[5].target_kind, ImpactTargetKind::Entry);
    assert!(!resolved[5].unresolved);
    assert_eq!(
        resolved[5].file.as_deref(),
        Some("bible/entries/place/rooftop_ext.md")
    );
    assert_eq!(resolved[6].target_kind, ImpactTargetKind::Synopsis);
    assert!(!resolved[6].unresolved);

    // 単一オブジェクトラッパー `{"findings": {...}}` も読める。
    let single = json!({
        "findings": {
            "target_kind": "scene",
            "target": "s010",
            "line": null,
            "severity": "重大",
            "message": "単一オブジェクト"
        }
    })
    .to_string();
    let (single_f, single_u) =
        ai::parse_and_resolve_impact_findings(&single, &project, &ir, &sources);
    assert!(single_u.is_empty());
    assert_eq!(single_f.len(), 1);
    assert_eq!(single_f[0].severity, ai::FindingSeverity::Error);

    // 空応答・途中切れ JSON は必ず unread に残し、偽の「矛盾なし」にしない。
    for broken in [
        "",
        "   \n",
        "[",
        "]",
        "{\"findings\": [{\"target\": \"s010\"",
    ] {
        let (f, u) = ai::parse_and_resolve_impact_findings(broken, &project, &ir, &sources);
        assert!(f.is_empty());
        assert!(
            !u.is_empty(),
            "broken reply {broken:?} must populate unread"
        );
    }
    // 明示的な空配列・空 findings はクリーン。
    for clean in [
        r#"{"findings": []}"#,
        "[]",
        "```json\n{\"findings\": []}\n```",
    ] {
        let (f, u) = ai::parse_and_resolve_impact_findings(clean, &project, &ir, &sources);
        assert!(f.is_empty() && u.is_empty(), "clean={clean:?} u={u:?}");
    }
    // 前置き文 + `{"findings": []}` ではラッパー本体を unread に落とさない。
    let (pf, pu) = ai::parse_and_resolve_impact_findings(
        "確認しました。\n{\"findings\": []}",
        &project,
        &ir,
        &sources,
    );
    assert!(pf.is_empty());
    assert_eq!(pu, vec!["確認しました。".to_owned()]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tri_review_regressions_workspace_atomicity_symlinks_and_keep_keys() {
    let dir = std::env::temp_dir().join(format!("scn-dev-tri-ws-{}", std::process::id()));
    let outside = std::env::temp_dir().join(format!("scn-dev-tri-out-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&outside);
    copy_dir_all(&houkago_dir(), &dir);
    fs::create_dir_all(&outside).unwrap();

    let akari = "bible/entries/character/akari.md";
    let tsumugi = "bible/entries/character/tsumugi.md";
    let mut ws = Workspace::open(&dir).unwrap();

    // 1. keep_keys の未知キー・曖昧な重複ラベルを fail-closed で拒否する。
    let overhaul_task = task_of(ws.project(), "character_overhaul");
    let unknown_keep = ai::with_field_candidates_request(
        &overhaul_task,
        ws.project(),
        &FieldCandidatesRequest::Overhaul(EntryOverhaulRequest {
            entry: akari.to_owned(),
            direction: "方針転換".to_owned(),
            keep_keys: vec!["no_such_key".to_owned()],
            keys: Vec::new(),
            count: Some(1),
        }),
    );
    assert!(unknown_keep.is_err(), "unknown keep_key must be rejected");
    let mut dup_project = ws.project().clone();
    if let Some(ch_type) = dup_project
        .bible
        .types
        .iter_mut()
        .find(|t| t.id == "character")
    {
        for f in &mut ch_type.fields {
            if f.key == "want" || f.key == "conflict" {
                f.label = "同じ表示名".to_owned();
            }
        }
    }
    let dup_keep = ai::with_field_candidates_request(
        &overhaul_task,
        &dup_project,
        &FieldCandidatesRequest::Overhaul(EntryOverhaulRequest {
            entry: akari.to_owned(),
            direction: "方針転換".to_owned(),
            keep_keys: vec!["同じ表示名".to_owned()],
            keys: Vec::new(),
            count: Some(1),
        }),
    );
    assert!(
        dup_keep.is_err(),
        "ambiguous keep_key label must be rejected"
    );

    // 2. 未終端フロントマターへの本文採用と diff_entry_texts を拒否する。
    let unterm_path = dir.join(tsumugi);
    let orig_tsumugi = fs::read_to_string(&unterm_path).unwrap();
    let unterm_text = "---\nid: tsumugi\nname: 紬\nwant: keep\n";
    fs::write(&unterm_path, unterm_text).unwrap();
    let unterm_res = ws
        .adopt_field_proposals(
            tsumugi,
            &[FieldAdoptItem {
                key: BODY_KEY.to_owned(),
                value: json!("replacement"),
                mode: FieldAdoptMode::Replace,
            }],
            unterm_text,
            "character_overhaul",
            "m",
        )
        .unwrap();
    assert!(matches!(unterm_res, AdoptEdit::Unsupported { .. }));
    assert_eq!(fs::read_to_string(&unterm_path).unwrap(), unterm_text);
    assert!(ai::diff_entry_texts(ws.project(), tsumugi, unterm_text, &orig_tsumugi).is_err());
    fs::write(&unterm_path, &orig_tsumugi).unwrap();
    ws.reload_settings().unwrap();

    // 3. スナップショットはディスク上の最新内容から要約を作り、末尾改行なし／空行を区別する。
    let orig_akari = fs::read_to_string(dir.join(akari)).unwrap();
    let updated_no_nl = scn_core::bible::set_field(&orig_akari, "first_person", &json!("あたし"))
        .unwrap()
        .trim_end_matches('\n')
        .to_owned();
    // reload_settings を呼ばずに外部変更されたディスク状態からスナップショットを撮る。
    fs::write(dir.join(akari), &updated_no_nl).unwrap();
    let (_, snap_text) = ws.snapshot_entry(akari, Some("整合確認")).unwrap();
    assert!(
        snap_text.contains("一人称：あたし"),
        "snapshot summary must reflect current disk revision: {snap_text}"
    );
    assert!(
        snap_text.contains("末尾改行なし"),
        "snapshot must distinguish missing trailing newline: {snap_text}"
    );
    fs::write(dir.join(akari), &orig_akari).unwrap();
    ws.reload_settings().unwrap();

    // 4. 2ファイル一括 Undo での途中失敗ロールバック・不正出自/未変更キー拒否・汎用 restore_files の設定拒否。
    let akari_after = scn_core::bible::set_field(&orig_akari, "want", &json!("新欲求A")).unwrap();
    let tsumugi_after =
        scn_core::bible::set_field(&orig_tsumugi, "want", &json!("新欲求T")).unwrap();
    fs::write(dir.join(akari), &akari_after).unwrap();
    fs::write(dir.join(tsumugi), &tsumugi_after).unwrap();
    ws.reload_settings().unwrap();

    let two_changes = vec![
        scn_core::workspace::FileChange {
            path: akari.to_owned(),
            before: Some(orig_akari.clone()),
            after: Some(akari_after.clone()),
        },
        scn_core::workspace::FileChange {
            path: tsumugi.to_owned(),
            before: Some(orig_tsumugi.clone()),
            after: Some(tsumugi_after.clone()),
        },
    ];
    // 汎用 restore_files は設定ファイルを拒否する。
    assert!(ws.restore_files(&two_changes).is_err());
    // 不正な origin、未変更キー speech への出自偽造、壊れた YAML before を拒否する。
    assert!(
        ws.restore_entry_files(
            &two_changes,
            &[scn_core::workspace::PriorFieldProvenance {
                file: akari.to_owned(),
                key: "want".to_owned(),
                origin: Some("bogus".to_owned()),
                task: String::new(),
                model: String::new(),
            }],
        )
        .is_err()
    );
    assert!(
        ws.restore_entry_files(
            &two_changes,
            &[scn_core::workspace::PriorFieldProvenance {
                file: akari.to_owned(),
                key: "speech".to_owned(),
                origin: Some(AI.to_owned()),
                task: "forged".to_owned(),
                model: "forged".to_owned(),
            }],
        )
        .is_err()
    );
    assert!(
        ws.restore_entry_files(
            &[scn_core::workspace::FileChange {
                path: akari.to_owned(),
                before: Some("---\nbad: [\n---\n".to_owned()),
                after: Some(akari_after.clone()),
            }],
            &[],
        )
        .is_err()
    );

    // 片方が読み取り専用のときは 2 ファイルとも変更されず、書き込み可に戻せば再試行できる。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let akari_full = dir.join(akari);
        let orig_perm = fs::metadata(&akari_full).unwrap().permissions();
        fs::set_permissions(&akari_full, fs::Permissions::from_mode(0o444)).unwrap();
        let err = ws.restore_entry_files(&two_changes, &[]);
        assert!(err.is_err(), "read-only entry must fail restore");
        assert_eq!(
            fs::read_to_string(dir.join(tsumugi)).unwrap(),
            tsumugi_after,
            "tsumugi must remain unmodified when akari cannot be restored"
        );
        fs::set_permissions(&akari_full, orig_perm).unwrap();

        // provenance が読み取り専用のときもファイル巻き戻し＋エラー（出自不整合のまま成功にしない）。
        let prov_full = dir.join("ai/provenance.jsonl");
        let prov_perm = fs::metadata(&prov_full).unwrap().permissions();
        fs::set_permissions(&prov_full, fs::Permissions::from_mode(0o444)).unwrap();
        let prov_err = ws.restore_entry_files(
            &two_changes,
            &[scn_core::workspace::PriorFieldProvenance {
                file: akari.to_owned(),
                key: "want".to_owned(),
                origin: None,
                task: String::new(),
                model: String::new(),
            }],
        );
        assert!(prov_err.is_err(), "read-only provenance must fail restore");
        assert_eq!(
            fs::read_to_string(dir.join(akari)).unwrap(),
            akari_after,
            "akari must stay at after when provenance cannot be written"
        );
        fs::set_permissions(&prov_full, prov_perm).unwrap();
    }

    // 権限を戻せば同じ two_changes で正常に復元できる。
    ws.restore_entry_files(
        &two_changes,
        &[scn_core::workspace::PriorFieldProvenance {
            file: akari.to_owned(),
            key: "want".to_owned(),
            origin: None,
            task: String::new(),
            model: String::new(),
        }],
    )
    .unwrap();
    assert_eq!(fs::read_to_string(dir.join(akari)).unwrap(), orig_akari);
    assert_eq!(fs::read_to_string(dir.join(tsumugi)).unwrap(), orig_tsumugi);

    // 5. 壊れた provenance.jsonl があるときは adopt_field_proposals が fail-closed で中止する。
    let prov_full = dir.join("ai/provenance.jsonl");
    let orig_prov = fs::read_to_string(&prov_full).unwrap();
    fs::write(&prov_full, format!("{orig_prov}\n{{壊れたJSON\n")).unwrap();
    let corrupt_res = ws.adopt_field_proposals(
        akari,
        &[FieldAdoptItem {
            key: "want".to_owned(),
            value: json!("変更"),
            mode: FieldAdoptMode::Replace,
        }],
        &orig_akari,
        "character_overhaul",
        "m",
    );
    assert!(
        corrupt_res.is_err(),
        "corrupt provenance.jsonl must abort adoption rather than fabricating human prior"
    );
    assert_eq!(fs::read_to_string(dir.join(akari)).unwrap(), orig_akari);
    fs::write(&prov_full, &orig_prov).unwrap();

    // 6. ideas/ が作品フォルダ外へのシンボリックリンクならスナップショット退避を拒否する。
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let ideas_dir = dir.join("ideas");
        let _ = fs::remove_dir_all(&ideas_dir);
        symlink(&outside, &ideas_dir).unwrap();
        let sym_res = ws.snapshot_entry(akari, Some("脱出テスト"));
        assert!(
            sym_res.is_err(),
            "symlinked ideas/ outside root must be rejected"
        );
        assert!(
            fs::read_dir(&outside).unwrap().next().is_none(),
            "nothing may be written outside project root"
        );
    }

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&outside);
}
