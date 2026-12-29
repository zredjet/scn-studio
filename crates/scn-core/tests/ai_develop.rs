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
    EntryAnswersRequest, EntryCandidatesRequest, EntryQuestionsRequest, FieldCandidatesRequest,
    Provider, TaskOutput, TokenBudget, Via,
};
use scn_core::bible::{front_fields, has_front};
use scn_core::provenance::{AI, BODY_KEY, read_provenance};
use scn_core::workspace::{EntryEdit, FieldAdoptItem, FieldAdoptMode, Workspace};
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
        EntryEdit::Saved { text } => text,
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
    assert!(matches!(noop, EntryEdit::Saved { .. }));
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
    assert!(matches!(conflict, EntryEdit::Conflict { .. }));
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
    assert!(matches!(broken_res, EntryEdit::Conflict { .. }));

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
        EntryEdit::Saved { text } => text,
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
    assert!(matches!(inject, EntryEdit::Unsupported { .. }));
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
