//! プロットとフローへの AI 支援（T3-10）：模擬のサーバーで、発散（提案ノードの採用でスタブと選択肢が書き足され、
//! 出自が記録される）、生成（ルートの骨格のスタブが足され、人の行が変わらない）、レビュー（文脈にコアの計算結果が
//! 入る）、同期（要約のずれが差分の形で出る）、問い返し（質問と分類案を読める）を確認する。実際の LLM は呼ばない。

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use scn_core::ai::{self, CallOptions, Connection, Provider, RunOutcome};
use scn_core::line_id::LineIdGenerator;
use scn_core::provenance::read_provenance;
use scn_core::workspace::{PlotDraft, SynopsisWritten, Workspace};
use scn_core::{Project, analyze, load_project};

/// 1回だけ応答する模擬の OpenAI 互換サーバー。受け取った依頼（本文）を覚える。
fn serve(body: &str) -> (String, Arc<Mutex<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let received = Arc::new(Mutex::new(String::new()));
    let slot = Arc::clone(&received);
    let body = body.to_owned();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap();
            }
        }
        let mut request = vec![0; length];
        reader.read_exact(&mut request).unwrap();
        *slot.lock().unwrap() = String::from_utf8(request).unwrap();
        let reply = serde_json::json!({
            "choices": [{"message": {"content": body}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 900, "completion_tokens": 40}
        })
        .to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        );
    });
    (format!("http://{addr}/v1"), received)
}

fn connection(base_url: String) -> Connection {
    Connection {
        name: "local".to_owned(),
        provider: Provider::OpenaiCompatible,
        endpoint: format!("openai-compatible {base_url}"),
        base_url,
        model: "test-model".to_owned(),
        cloud: false,
        allowed: true,
        confirm_before_send: false,
        context_tokens: 200_000,
        output_tokens: None,
        structured_output: false,
        effort: None,
        via: scn_core::ai::Via::Api,
        cli: None,
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

fn houkago_copy(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scn-plot-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago"),
        &dir,
    );
    dir
}

/// タスクを模擬のサーバーで実行する。
fn run(
    root: &Path,
    project: &Project,
    task: &ai::AiTask,
    scene: Option<&str>,
    reply: &str,
) -> (RunOutcome, String) {
    let ir = analyze(project);
    let sources = ai::read_sources(root);
    let (url, received) = serve(reply);
    let outcome = ai::run_task(
        project,
        &ir,
        &sources,
        task,
        scene,
        &connection(url),
        None,
        None,
        &CallOptions {
            connect_timeout: Duration::from_secs(2),
            idle_timeout: Duration::from_secs(5),
        },
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    let request = received.lock().unwrap().clone();
    (outcome, request)
}

fn task(project: &Project, id: &str) -> ai::AiTask {
    project
        .ai_tasks
        .iter()
        .find(|t| t.id == id)
        .unwrap()
        .clone()
}

/// 前の本文の行が、順も変えずに残っている（保存で付いた行IDと、`except` の行を除く）。
fn keeps_lines(before: &str, after: &str, except: &dyn Fn(&str, &str) -> bool) {
    let mut rest = after.lines();
    for line in before.lines() {
        let found = rest.by_ref().any(|l| {
            l == line
                || (l.starts_with(line) && l.get(line.len()..).is_some_and(|t| t.starts_with(" ^")))
                || except(line, l)
        });
        assert!(found, "前の行が無くなった：{line}");
    }
}

/// 発散：分岐案の応答を提案ノードとして読み、採用するとスタブ（`ai-draft`）と選択肢が書き足され、選択肢の行の
/// 出自が `ai` と記録される。採用した後に検証する。採用できない案は拒否する。
#[test]
fn branch_proposals_are_adopted() {
    let root = houkago_copy("branch");
    let file = "story/chapter01.scn";
    let before = fs::read_to_string(root.join(file)).unwrap();
    let mut ws = Workspace::open(&root).unwrap();
    let project = ws.project().clone();
    let reply = "分岐案です。

### 提案 1：灯を追いかける
- 灯を追いかける
  @設定 灯.好感度 += 1
  -> s013a
理由：灯の葛藤に向き合わせる

### 提案 2：その場に残る
- その場に残る -> s015
## 紬と会う #s015
---
summary: 紬と図書室で会う
---
紬「あ、湊くん」

### 提案 3：行き先の無い案
- どこかへ行く -> s999
";
    let (outcome, request) = run(
        &root,
        &project,
        &task(&project, "branch_ideas"),
        Some("s014"),
        reply,
    );
    assert!(request.contains("### 提案 1：案の名前"), "{request}");
    let b = &outcome.branches;
    assert_eq!(b.len(), 3, "{b:?}");
    let first = b.first().unwrap();
    assert_eq!(
        (
            first.name.as_str(),
            first.label.as_str(),
            first.target.as_str()
        ),
        ("灯を追いかける", "灯を追いかける", "s013a")
    );
    assert_eq!(first.effects, ["@設定 灯.好感度 += 1"]);
    assert_eq!(first.reason.as_deref(), Some("灯の葛藤に向き合わせる"));
    assert!(first.problems.is_empty());
    let second = b.get(1).unwrap();
    assert_eq!(second.target, "s015");
    assert_eq!(second.stubs.len(), 1);
    assert_eq!(
        second.stubs.first().unwrap().summary.as_deref(),
        Some("紬と図書室で会う")
    );
    let third = b.get(2).unwrap();
    assert!(
        third.problems.iter().any(|p| p.contains("s999")),
        "{third:?}"
    );

    // 案2を採用：スタブを章の末尾に足し、s014 に選択ブロックを足す。
    let mut generator = LineIdGenerator::with_seed(11);
    let adopted = ws
        .adopt_branch(second, "branch_ideas", "test-model", &mut generator)
        .unwrap();
    assert_eq!(adopted.written.refused, None);
    assert_eq!(adopted.file, file);
    // `@選択` の行と選択肢の行に行IDが付き、出自が ai になる。
    assert_eq!(adopted.written.ids.len(), 2, "{adopted:?}");
    let after = fs::read_to_string(root.join(file)).unwrap();
    keeps_lines(&before, &after, &|_, _| false);
    assert!(
        after.contains(
            "\n\n## 紬と会う #s015\n---\nsummary: 紬と図書室で会う\nstatus: ai-draft\n---\n"
        ),
        "{after}"
    );
    assert!(!after.contains("紬「あ、湊くん」"), "本文は書かない");
    let option = format!(
        "- その場に残る -> s015 ^{}",
        adopted.written.ids.get(1).unwrap()
    );
    assert!(after.contains(&option), "{after}");
    let provenance = read_provenance(&root).unwrap();
    for id in &adopted.written.ids {
        let r = provenance
            .records
            .iter()
            .rev()
            .find(|r| &r.line == id)
            .unwrap();
        assert_eq!((r.origin.as_str(), r.task.as_str()), ("ai", "branch_ideas"));
    }
    let ir = analyze(ws.project());
    assert!(
        ir.edges
            .iter()
            .any(|e| e.from == "s014" && e.to == "s015" && e.via == "choice")
    );
    assert!(
        ir.scenes
            .iter()
            .any(|s| s.id == "s015" && s.meta.status.as_deref() == Some("ai-draft"))
    );
    // 検証の結果（足したシーンと s014 の誤りと警告）。誤り（E）は無い。
    assert!(
        adopted.checks.iter().all(|c| !c.starts_with('E')),
        "{:?}",
        adopted.checks
    );

    // 案1を採用：s014 の最後の選択ブロックに、`@設定` つきの選択肢を足す。
    let adopted = ws
        .adopt_branch(first, "branch_ideas", "test-model", &mut generator)
        .unwrap();
    assert_eq!(adopted.written.refused, None);
    assert_eq!(adopted.written.ids.len(), 1);
    let after = fs::read_to_string(root.join(file)).unwrap();
    let option = format!(
        "- 灯を追いかける ^{}\n  @設定 灯.好感度 += 1\n  -> s013a\n@end",
        adopted.written.ids.first().unwrap()
    );
    assert!(after.contains(&option), "{after}");

    // 採用できない案、もう使われたシーンIDのスタブは拒否する（書かない）。
    let refused = ws
        .adopt_branch(third, "branch_ideas", "test-model", &mut generator)
        .unwrap();
    assert!(refused.written.refused.unwrap().contains("s999"));
    let again = ws
        .adopt_branch(second, "branch_ideas", "test-model", &mut generator)
        .unwrap();
    assert!(
        again.written.refused.unwrap().contains("s015"),
        "同じスタブは2度足さない"
    );
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), after);
    // 保存していない変更のある章には書き足さない。
    ws.set_buffer(file, &format!("{after}// メモ\n"));
    let dirty = ws
        .adopt_branch(
            &ai::BranchProposal {
                stubs: Vec::new(),
                target: "s013b".to_owned(),
                ..first.clone()
            },
            "branch_ideas",
            "test-model",
            &mut generator,
        )
        .unwrap();
    assert!(dirty.written.refused.unwrap().contains("保存していない"));
    let _ = fs::remove_dir_all(&root);
}

/// 生成：ルートの骨格の応答から、スタブのシーン（見出し、summary・route、流れの行）だけを読み、章の末尾に足す。
/// 人の行は変わらず、足したシーンは `ai-draft`、選択肢の行の出自は `ai`。行き先の無い骨格・重なるIDは書かない。
#[test]
fn skeleton_adds_stub_scenes() {
    let root = houkago_copy("skeleton");
    let file = "story/chapter02.scn";
    let before = fs::read_to_string(root.join(file)).unwrap();
    let mut ws = Workspace::open(&root).unwrap();
    let project = ws.project().clone();
    let skeleton_task = ai::with_route(&task(&project, "route_skeleton"), "紬");
    assert!(ai::is_skeleton(&skeleton_task));
    let reply = "骨格を作りました。
```scn
## 図書室の約束 #s070
---
summary: 紬と図書室で約束をする
route: 紬
---
紬「また明日ね」
@背景 図書室
@選択 どうする
- 約束する -> s071
- 拒否する
  @設定 紬.好感度 -= 1
  -> s060
@end

## 約束の日 #s071
---
summary: 約束の日、紬が待っている
---
-> s060
## 見出しだけ
```
";
    let (outcome, request) = run(&root, &project, &skeleton_task, None, reply);
    assert!(request.contains("対象のルート：紬"), "{request}");
    let scenes = &outcome.skeleton;
    assert_eq!(scenes.len(), 2, "{scenes:?}");
    let s070 = scenes.first().unwrap();
    assert_eq!(
        s070.lines,
        [
            "@選択 どうする",
            "- 約束する -> s071",
            "- 拒否する",
            "  @設定 紬.好感度 -= 1",
            "  -> s060",
            "@end"
        ]
    );
    assert_eq!(s070.route.as_deref(), Some("紬"));
    assert!(outcome.unread.iter().any(|u| u.contains("見出しだけ")));

    let mut generator = LineIdGenerator::with_seed(5);
    let written = ws
        .write_skeleton(
            file,
            scenes,
            Some("紬"),
            "route_skeleton",
            "test-model",
            &mut generator,
        )
        .unwrap();
    assert_eq!(written.written.refused, None, "{written:?}");
    // `@選択` と2つの選択肢の行。
    assert_eq!(written.written.ids.len(), 3);
    let after = fs::read_to_string(root.join(file)).unwrap();
    keeps_lines(&before, &after, &|_, _| false);
    assert!(after.contains("## 約束の日 #s071\n---\nsummary: 約束の日、紬が待っている\nroute: 紬\nstatus: ai-draft\n---\n-> s060\n"), "{after}");
    assert!(!after.contains("紬「また明日ね」"));
    let ir = analyze(ws.project());
    for id in ["s070", "s071"] {
        let s = ir.scenes.iter().find(|s| s.id == id).unwrap();
        assert_eq!(s.meta.status.as_deref(), Some("ai-draft"));
        assert!(s.is_stub);
    }
    assert!(ir.edges.iter().any(|e| e.from == "s070" && e.to == "s071"));
    let provenance = read_provenance(&root).unwrap();
    for id in &written.written.ids {
        let r = provenance
            .records
            .iter()
            .rev()
            .find(|r| &r.line == id)
            .unwrap();
        assert_eq!(
            (r.origin.as_str(), r.task.as_str()),
            ("ai", "route_skeleton")
        );
    }

    // 行き先の無い骨格、もう使われたID は書かない。
    let disk = fs::read_to_string(root.join(file)).unwrap();
    let broken = vec![ai::SkeletonScene {
        id: "s080".to_owned(),
        title: "迷子".to_owned(),
        summary: None,
        route: None,
        lines: vec!["-> s999".to_owned()],
    }];
    let refused = ws
        .write_skeleton(
            file,
            &broken,
            None,
            "route_skeleton",
            "test-model",
            &mut generator,
        )
        .unwrap();
    assert!(refused.written.refused.unwrap().contains("s999"));
    let refused = ws
        .write_skeleton(
            file,
            scenes,
            None,
            "route_skeleton",
            "test-model",
            &mut generator,
        )
        .unwrap();
    assert!(
        refused
            .written
            .refused
            .unwrap()
            .contains("もう使われています")
    );
    // 足すと誤り（閉じていないブロック E103 など）が出る骨格は書かない。
    let unclosed = vec![ai::SkeletonScene {
        id: "s081".to_owned(),
        title: "閉じない".to_owned(),
        summary: None,
        route: None,
        lines: vec!["@選択".to_owned(), "- 行く -> s060".to_owned()],
    }];
    let refused = ws
        .write_skeleton(
            file,
            &unclosed,
            None,
            "route_skeleton",
            "test-model",
            &mut generator,
        )
        .unwrap();
    assert!(refused.written.refused.unwrap().contains("誤り"));
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), disk);
    let _ = fs::remove_dir_all(&root);
}

/// 同期：シーン要約（キャッシュ）とメタ情報の summary のずれを、差分の形（今の summary、案、文字の差分）で出す。
/// 採用すると summary の1行だけが変わる。
#[test]
fn summary_drift_as_proposal() {
    let root = houkago_copy("drift");
    let file = "story/chapter01.scn";
    let mut ws = Workspace::open(&root).unwrap();
    let project = ws.project().clone();
    let summary = "灯が転校を告げ、主人公は黙って受け止める。";
    let (outcome, _) = run(
        &root,
        &project,
        &task(&project, "scene_summary"),
        Some("s013a"),
        summary,
    );
    assert_eq!(outcome.summary.as_deref(), Some(summary));
    let ir = analyze(&project);
    let mut cache = ai::read_sources(&root).summaries;
    ai::store_summary(
        &root,
        &mut cache,
        "s013a",
        ai::scene_source(&project, &ir, "s013a").unwrap(),
        summary,
    )
    .unwrap();
    let drift = ai::summary_drift(&project, &ir, &cache);
    let d = drift.iter().find(|d| d.scene == "s013a").unwrap();
    assert_eq!(
        d.current.as_deref(),
        Some("灯が転校を打ち明ける。主人公は受け止める")
    );
    assert_eq!(d.proposed, summary);
    assert!(d.diff.iter().any(|p| p.kind == "insert"));
    assert!(d.diff.iter().any(|p| p.kind == "equal"));
    // キャッシュの無いシーン、同じ要約のシーンは出さない。
    assert!(drift.iter().all(|d| d.scene == "s013a"));

    let before = fs::read_to_string(root.join(file)).unwrap();
    let written = ws
        .set_scene_summary(
            file,
            "s013a",
            &d.proposed,
            Some(&before),
            &mut LineIdGenerator::with_seed(2),
        )
        .unwrap();
    assert_eq!(written.refused, None);
    let after = fs::read_to_string(root.join(file)).unwrap();
    keeps_lines(&before, &after, &|old, new| {
        old == "summary: 灯が転校を打ち明ける。主人公は受け止める"
            && new == format!("summary: {summary}")
    });
    assert!(after.contains(&format!("## 打ち明ける #s013a\n---\nsummary: {summary}\n")));
    // メタ情報の無いシーンには作る。
    let made = ai::set_meta_line("## a #s1\n灯「x」\n", "summary", "要約").unwrap();
    assert_eq!(made, "## a #s1\n---\nsummary: 要約\n---\n灯「x」\n");
    let added =
        ai::set_meta_line("## a #s1\r\n---\r\nroute: 灯\r\n---\r\n", "summary", "要約").unwrap();
    assert_eq!(
        added,
        "## a #s1\r\n---\r\nroute: 灯\r\nsummary: 要約\r\n---\r\n"
    );
    assert!(ai::set_meta_line("## a #s1\n---\nroute: 灯\n", "summary", "x").is_err());
    let _ = fs::remove_dir_all(&root);
}

/// 問い返し：企画書とメモへの質問（指摘の形。行もシーンも無い）と、メモの分類案（無いメモへの案は読まない）。
#[test]
fn questions_and_idea_suggestions() {
    let root = houkago_copy("questions");
    let project = load_project(&root).unwrap();
    let (outcome, request) = run(
        &root,
        &project,
        &task(&project, "concept_questions"),
        None,
        "{\"severity\": \"info\", \"message\": \"灯の転校はいつ決まったのですか？\"}\n{\"message\": \"屋上の鍵を主人公が使える理由は？\"}",
    );
    assert!(request.contains("## アイデアメモ"), "{request}");
    let questions: Vec<&str> = outcome
        .findings
        .iter()
        .map(|f| f.message.as_str())
        .collect();
    assert_eq!(
        questions,
        [
            "灯の転校はいつ決まったのですか？",
            "屋上の鍵を主人公が使える理由は？"
        ]
    );
    assert!(
        outcome
            .findings
            .iter()
            .all(|f| f.line.is_none() && f.scene.is_none())
    );

    let (outcome, _) = run(
        &root,
        &project,
        &task(&project, "idea_sort"),
        None,
        "{\"file\": \"ideas/rooftop-key.md\", \"status\": \"保留\", \"tags\": [\"伏線候補\"], \"reason\": \"屋上の謎として残す\"}\n{\"file\": \"ideas/none.md\", \"status\": \"没\"}\n{\"file\": \"ideas/tsumugi-knows.md\", \"status\": \"たぶん\"}",
    );
    assert_eq!(outcome.ideas.len(), 1, "{:?}", outcome.ideas);
    let s = outcome.ideas.first().unwrap();
    assert_eq!(
        (s.file.as_str(), s.status.as_deref(), s.tags.as_slice()),
        (
            "ideas/rooftop-key.md",
            Some("保留"),
            &["伏線候補".to_owned()][..]
        )
    );
    assert!(outcome.unread.iter().any(|u| u.contains("ideas/none.md")));
    let _ = fs::remove_dir_all(&root);
}

/// レビュー：分岐の薄さの指摘の文脈に、コアが計算した構造の検証の結果（ルートの分量、エンディングへの到達、
/// カバレッジ、着かないシーンなど）が入る。
#[test]
fn review_context_has_core_results() {
    let root = houkago_copy("review");
    let project = load_project(&root).unwrap();
    let (_, request) = run(
        &root,
        &project,
        &task(&project, "thin_branches"),
        None,
        "{\"scene\": \"s012\", \"message\": \"x\"}",
    );
    for expected in [
        "構造の検証の結果",
        "灯ルート：",
        "bad_end（s061）：着かない",
        "akari_end（s040）：着く",
        "シーン 11/13",
        "W509 s061",
    ] {
        assert!(request.contains(expected), "{expected}：{request}");
    }
    let _ = fs::remove_dir_all(&root);
}

/// 結果が同じになる選択：どれを選んでも、行き先と変数の書き込みが同じ選択だけ。
#[test]
fn same_outcome_choices() {
    let dir = std::env::temp_dir().join(format!("scn-plot-same-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("story")).unwrap();
    fs::write(
        dir.join("project.toml"),
        "format_version = 0\nstart_scene = \"s1\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("story/a.scn"),
        "## a #s1\n@選択 ^aaaa\n- 右 -> s2 ^aaab\n- 左 -> s2 ^aaac\n@end\n\n## b #s2\n@選択 ^bbba\n- 右 ^bbbb\n  @設定 x += 1\n  -> s3\n- 左 -> s3 ^bbbc\n@end\n\n## c #s3\n@エンディング end\n",
    )
    .unwrap();
    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    assert_eq!(
        ai::same_outcome_choices(&ir),
        [(
            "s1".to_owned(),
            Some("aaaa".to_owned()),
            Some("s2".to_owned())
        )]
    );
    let text = ai::structure_text(&project, &ir);
    assert!(
        text.contains("- s1 の選択（^aaaa）：どれを選んでも s2 へ進み、変数の書き込みも同じ"),
        "{text}"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// 案ごとに .scn をコードブロックで囲み、見出しと理由をブロックの外に書く応答も読む。選択肢もスタブも無い節
/// （`### まとめ`）は案にしない。
#[test]
fn proposals_with_fences_per_section() {
    let project =
        load_project(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago"))
            .unwrap();
    let ir = analyze(&project);
    let text = "### 提案 1：灯を追いかける
```scn
- 灯を追いかける
  -> s013a
```
理由：葛藤に向き合う

### 提案 2：その場に残る
```scn
- その場に残る -> s015
## 紬と会う #s015
---
summary: 紬と会う
---
```

### まとめ
どちらも灯の葛藤に結びつきます。
";
    let found = ai::parse_branch_proposals(text, &ir, "s014");
    let names: Vec<&str> = found.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["灯を追いかける", "その場に残る"], "{found:?}");
    let first = found.first().unwrap();
    assert_eq!(
        (first.target.as_str(), first.reason.as_deref()),
        ("s013a", Some("葛藤に向き合う"))
    );
    assert!(first.problems.is_empty(), "{first:?}");
    let second = found.get(1).unwrap();
    assert_eq!(second.stubs.first().unwrap().id, "s015");
    assert!(second.problems.is_empty(), "{second:?}");
    // 骨格も、ブロックの外のシーンの見出しを読む。
    let (scenes, _) =
        ai::parse_skeleton("## 約束 #s070\n```scn\n---\nsummary: x\n---\n-> s060\n```\n");
    assert_eq!(scenes.len(), 1);
    assert_eq!(scenes.first().unwrap().lines, ["-> s060"]);
    // 同じ見出しをブロックの外と中にくり返しても、1つのシーン。
    let (scenes, _) = ai::parse_skeleton(
        "## 約束 #s070\n```scn\n## 約束 #s070\n---\nsummary: x\n---\n-> s060\n```\n",
    );
    assert_eq!(scenes.len(), 1, "{scenes:?}");
    assert_eq!(scenes.first().unwrap().summary.as_deref(), Some("x"));
}

/// 複数行の要約は、1行にした案にする（キャッシュの要約は変えない）。要約を作り直すシーン。
#[test]
fn drift_of_multiline_summary() {
    let root = houkago_copy("multiline");
    let project = load_project(&root).unwrap();
    let ir = analyze(&project);
    let mut cache = ai::SummaryCache::default();
    ai::store_summary(
        &root,
        &mut cache,
        "s013a",
        ai::scene_source(&project, &ir, "s013a").unwrap(),
        "灯が転校を告げる。\n主人公は黙って受け止める。",
    )
    .unwrap();
    let drift = ai::summary_drift(&project, &ir, &cache);
    let d = drift.first().unwrap();
    assert_eq!(d.proposed, "灯が転校を告げる。主人公は黙って受け止める。");
    // 今の本文から作った要約（キャッシュの要約のまま）。本文が変われば無い。
    assert_eq!(
        ai::fresh_summary(&project, &ir, &cache, "s013a").as_deref(),
        Some("灯が転校を告げる。\n主人公は黙って受け止める。")
    );
    let mut changed = project.clone();
    let f = changed
        .files
        .iter_mut()
        .find(|f| f.path == "story/chapter01.scn")
        .unwrap();
    f.text = f.text.replace(
        "summary: 灯が転校を打ち明ける。主人公は受け止める",
        "summary: 直した",
    );
    let changed_ir = analyze(&changed);
    assert_eq!(
        ai::fresh_summary(&changed, &changed_ir, &cache, "s013a"),
        None
    );
    assert_eq!(ai::one_line("A summary\nof x"), "A summary of x");
    // 要約を作り直すシーン：キャッシュに無いか本文が変わったもの（s013a は要約がある）。
    let refresh = ai::summaries_to_refresh(&project, &ir, &cache, Some("story/chapter01.scn"));
    assert!(!refresh.contains(&"s013a".to_owned()));
    assert!(refresh.contains(&"s010".to_owned()), "{refresh:?}");
    assert!(refresh.iter().all(|id| {
        ir.scenes
            .iter()
            .any(|s| &s.id == id && s.file == "story/chapter01.scn")
    }));
    let _ = fs::remove_dir_all(&root);
}

/// アイデアのネタ出し（T4-29）：方向性と数を依頼に書き足し、候補を読み、選んだ候補をメモにして出自を ai と記録する。
#[test]
fn idea_brainstorm_candidates_become_memos() {
    let root = houkago_copy("brainstorm");
    let project = load_project(&root).unwrap();
    let definition = task(&project, "idea_brainstorm");
    assert_eq!(definition.output, ai::TaskOutput::IdeaCandidates);
    let task = ai::with_idea_request(
        &definition,
        &ai::IdeaRequest {
            direction: "紬が主人公を試す展開".to_owned(),
            count: 3,
            ..Default::default()
        },
    );
    let (outcome, request) = run(
        &root,
        &project,
        &task,
        None,
        "{\"ideas\": [{\"title\": \"鍵の試験\", \"body\": \"紬が屋上の鍵をわざと置き忘れる。\", \"tags\": [\"紬\"]}, {\"body\": \"文化祭の準備で、紬が主人公にだけ嘘を言う。\", \"tags\": \"嘘\"}, {\"title\": \"空\", \"body\": \"\"}]}",
    );
    assert!(
        request.contains("今回の方向性：紬が主人公を試す展開"),
        "{request}"
    );
    assert!(request.contains("候補の数：3"), "{request}");
    assert!(request.contains("## アイデアメモ"), "{request}");
    // 本文の無い候補は読まない。タグは1つの文字列でも読む。
    assert_eq!(
        outcome.idea_candidates.len(),
        2,
        "{:?}",
        outcome.idea_candidates
    );
    let first = &outcome.idea_candidates[0];
    assert_eq!(
        first.memo_body(),
        "鍵の試験\n\n紬が屋上の鍵をわざと置き忘れる。"
    );
    assert_eq!(outcome.idea_candidates[1].tags, ["嘘"]);

    // 選んだ候補だけをメモにする（未整理、タグ、本文の出自は ai）。
    let mut ws = Workspace::open(&root).unwrap();
    let (added, failed) = ws.add_ai_ideas(
        &outcome.idea_candidates[..1],
        "idea_brainstorm",
        "test-model",
        false,
    );
    assert_eq!(failed, None);
    assert_eq!(added.len(), 1);
    let (file, text) = &added[0];
    assert!(
        file.starts_with("ideas/idea-") && file.ends_with(".md"),
        "{file}"
    );
    assert!(
        text.contains("status: 未整理") && text.contains("紬"),
        "{text}"
    );
    assert!(
        text.contains("鍵の試験\n\n紬が屋上の鍵をわざと置き忘れる。"),
        "{text}"
    );
    let provenance = read_provenance(&root).unwrap();
    let record = provenance.latest_fields()[&(file.as_str(), "#body")].clone();
    assert_eq!(
        (
            record.origin.as_str(),
            record.task.as_str(),
            record.model.as_str()
        ),
        ("ai", "idea_brainstorm", "test-model")
    );
    // 人が本文を直すと ai-edited。
    ws.set_entry_body(file, "人が書き直した本文", text).unwrap();
    let provenance = read_provenance(&root).unwrap();
    assert_eq!(
        provenance.latest_fields()[&(file.as_str(), "#body")].origin,
        "ai-edited"
    );
    // 消したメモの名前に人がメモを作り直したら、前の AI の記録は打ち消す。
    fs::remove_file(root.join(file)).unwrap();
    let (again, _) = ws.create_idea("人のメモ", &[]).unwrap();
    assert_eq!(&again, file);
    let provenance = read_provenance(&root).unwrap();
    assert!(
        provenance
            .latest_fields()
            .get(&(file.as_str(), "#body"))
            .is_none_or(|r| r.origin != "ai" && r.origin != "ai-edited"),
        "{:?}",
        provenance.latest_fields().get(&(file.as_str(), "#body"))
    );
    let _ = fs::remove_dir_all(&root);
}

/// ネタ出しの数は1〜10に収め、書かなければ5。方向性が無ければそう書く（T4-29）。
#[test]
fn idea_request_defaults() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago");
    let project = load_project(&root).unwrap();
    let task = task(&project, "idea_brainstorm");
    let with = |count, direction: &str| {
        ai::with_idea_request(
            &task,
            &ai::IdeaRequest {
                direction: direction.to_owned(),
                count,
                ..Default::default()
            },
        )
        .prompt
        .unwrap()
    };
    assert!(with(0, "").contains("候補の数：5"));
    assert!(with(0, "").contains("今回の方向性：（指定なし"));
    assert!(with(99, "x").contains("候補の数：10"));
    // 1行に1つの JSON でも読む。
    let (found, _) = ai::parse_idea_candidates(
        "{\"title\": \"a\", \"body\": \"本文1\"}\n{\"body\": \"本文2\", \"tags\": [\"t\"]}",
    );
    assert_eq!(found.len(), 2);
}

/// 前に作った作品に、組み込みのタスクの定義をひな形から足す（T4-29）。あれば拒否する。
#[test]
fn add_task_template_to_older_work() {
    let root = houkago_copy("template");
    fs::remove_file(root.join("ai/idea_brainstorm.yaml")).unwrap();
    let mut ws = Workspace::open(&root).unwrap();
    assert!(
        !ws.project()
            .ai_tasks
            .iter()
            .any(|t| t.id == "idea_brainstorm")
    );
    assert_eq!(
        ws.add_task_template("idea_brainstorm").unwrap(),
        "ai/idea_brainstorm.yaml"
    );
    assert_eq!(
        fs::read_to_string(root.join("ai/idea_brainstorm.yaml")).unwrap(),
        scn_core::scaffold::task_template("idea_brainstorm").unwrap()
    );
    assert!(
        ws.project()
            .ai_tasks
            .iter()
            .any(|t| t.id == "idea_brainstorm")
    );
    assert!(ws.add_task_template("idea_brainstorm").is_err());
    assert!(ws.add_task_template("no_such_task").is_err());
    let _ = fs::remove_dir_all(&root);
}

/// メモを足す途中で失敗したら、そこで止め、追加した項目と、理由を返す（T4-29。追加した項目を画面に出して二重に足さない）。
#[test]
fn add_ai_ideas_stops_at_failure() {
    let root = houkago_copy("partial");
    let mut ws = Workspace::open(&root).unwrap();
    let candidate = |body: &str| ai::IdeaCandidate {
        title: String::new(),
        body: body.to_owned(),
        tags: Vec::new(),
    };
    let (added, failed) = ws.add_ai_ideas(
        &[candidate("一つ目"), candidate("  "), candidate("三つ目")],
        "idea_brainstorm",
        "m",
        false,
    );
    assert_eq!(added.len(), 1);
    assert!(failed.unwrap().starts_with("2件目のメモを足せませんでした"));
    let _ = fs::remove_dir_all(&root);
}

/// あらすじの下書き（T4-37）：対象のルートと方向性を依頼に書き足し、文脈のあらすじはそのルートのもの。応答（コード
/// ブロックの中）をあらすじとして読む。空いていれば書いて出自を ai、あれば案にし、採用すると書いて ai。
#[test]
fn draft_plot_writes_empty_and_proposes_otherwise() {
    let root = houkago_copy("draft-plot");
    let project = load_project(&root).unwrap();
    let definition = task(&project, "draft_plot");
    assert_eq!(definition.output, ai::TaskOutput::Plot);
    let task = ai::with_plot_request(
        &definition,
        &ai::PlotRequest {
            route: Some("紬".to_owned()),
            direction: "紬の嘘を軸に".to_owned(),
            ..Default::default()
        },
    );
    let (outcome, request) = run(
        &root,
        &project,
        &task,
        None,
        "あらすじです。\n```markdown\n紬は灯の転校を先に知っていた。\n\n紬は主人公に嘘をつく。\n```\n",
    );
    assert!(
        request.contains("対象のルート：紬（あらすじを書くルート）"),
        "{request}"
    );
    assert!(request.contains("今回の方向性：紬の嘘を軸に"), "{request}");
    // 文脈のあらすじは対象のルート（紬）のもの。サンプルのあらすじは灯だけなので入らない。
    assert!(!request.contains("plot/akari.md"), "{request}");
    let plot = outcome.plot.clone().unwrap();
    assert_eq!(
        plot,
        "紬は灯の転校を先に知っていた。\n\n紬は主人公に嘘をつく。\n"
    );

    // 空いている（紬のあらすじが無い）ので書く。
    let mut ws = Workspace::open(&root).unwrap();
    let written = ws
        .write_plot_draft(Some("紬"), &plot, false, "draft_plot", "test-model")
        .unwrap();
    let PlotDraft::Written { file, before, .. } = &written else {
        panic!("{written:?}");
    };
    assert_eq!((file.as_str(), before.as_ref()), ("plot/紬.md", None));
    let origin = |file: &str| {
        read_provenance(&root).unwrap().latest_fields()[&(file, "#body")]
            .origin
            .clone()
    };
    assert_eq!(origin("plot/紬.md"), "ai");

    // 本文がある（灯）ので案にする。提案の段階（カードからあらすじへ）はいつも案。
    let proposed = ws
        .write_plot_draft(
            Some("灯"),
            "新しい灯の筋。\n",
            false,
            "draft_plot",
            "test-model",
        )
        .unwrap();
    let PlotDraft::Proposed {
        file,
        current,
        proposed,
        seen,
        ..
    } = &proposed
    else {
        panic!("{proposed:?}");
    };
    assert_eq!(file.as_deref(), Some("plot/akari.md"));
    assert!(current.contains("屋上で、灯は転校"));
    assert_eq!(proposed, "新しい灯の筋。\n");
    let akari = fs::read_to_string(root.join("plot/akari.md")).unwrap();
    assert_eq!(seen.as_deref(), Some(akari.as_str()));
    assert!(matches!(
        ws.write_plot_draft(Some("湊"), "x\n", true, "plot_sync", "m")
            .unwrap(),
        PlotDraft::Proposed { file: None, .. }
    ));

    // 採用（人の操作）：本文を置き換え、出自を ai。見せた後に外部で変わっていたら書かない。
    let adopted = ws
        .adopt_plot_draft(
            Some("灯"),
            Some("plot/akari.md"),
            Some(&akari),
            "新しい灯の筋。\n",
            "draft_plot",
            "test-model",
        )
        .unwrap();
    assert!(
        matches!(adopted, SynopsisWritten::Saved { .. }),
        "{adopted:?}"
    );
    assert_eq!(
        fs::read_to_string(root.join("plot/akari.md")).unwrap(),
        "---\nroute: 灯\n---\n新しい灯の筋。\n"
    );
    assert_eq!(origin("plot/akari.md"), "ai");
    let stale = ws
        .adopt_plot_draft(None, Some("plot/akari.md"), Some(&akari), "x", "t", "m")
        .unwrap();
    assert!(matches!(stale, SynopsisWritten::Conflict { .. }));
    // 無いあらすじの案を採用すると作る。
    ws.adopt_plot_draft(Some("湊"), None, None, "湊の筋。\n", "plot_sync", "m")
        .unwrap();
    assert_eq!(origin("plot/湊.md"), "ai");
    let _ = fs::remove_dir_all(&root);
}

/// カードからあらすじへ（T4-37）：提案の段階で実行でき、応答をあらすじとして読む。空の応答は読めなかった文にする。
#[test]
fn plot_sync_reads_plot() {
    let root = houkago_copy("plot-sync");
    let project = load_project(&root).unwrap();
    let definition = task(&project, "plot_sync");
    assert_eq!(
        (definition.level, definition.output),
        (ai::TaskLevel::Propose, ai::TaskOutput::Plot)
    );
    let task = ai::with_plot_request(
        &definition,
        &ai::PlotRequest {
            route: Some("灯".to_owned()),
            direction: String::new(),
            ..Default::default()
        },
    );
    let (outcome, request) = run(&root, &project, &task, None, "  灯の筋を並べ直した。  \n");
    assert!(request.contains("plot/akari.md"), "{request}");
    assert!(request.contains("## ルートの要約"), "{request}");
    assert!(!request.contains("今回の方向性"), "{request}");
    assert_eq!(outcome.plot.as_deref(), Some("灯の筋を並べ直した。\n"));
    let (outcome, _) = run(&root, &project, &task, None, "```\n\n```");
    assert_eq!(outcome.plot, None);
    let _ = fs::remove_dir_all(&root);
}

/// あらすじをカードに分割する（T4-37）：採用しなかった候補へのジャンプは除き、選択肢は行き先を除いて残す。
#[test]
fn adopted_skeleton_drops_jumps_to_unadopted() {
    let scene = |id: &str, lines: &[&str]| ai::SkeletonScene {
        id: id.to_owned(),
        title: id.to_owned(),
        summary: None,
        route: None,
        lines: lines.iter().map(|l| (*l).to_owned()).collect(),
    };
    let scenes = [
        scene(
            "a1",
            &["@選択", "- 行く -> a2", "- 待つ if x == 1 -> a3", "@end"],
        ),
        scene("a2", &["-> s010"]),
        scene("a3", &["-> a1"]),
    ];
    let known: std::collections::BTreeSet<String> = ["s010", "a1", "a2"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let adopted = ai::adopted_skeleton(&scenes[..2], &known);
    assert_eq!(
        adopted[0].lines,
        ["@選択", "- 行く -> a2", "- 待つ if x == 1", "@end"]
    );
    assert_eq!(adopted[1].lines, ["-> s010"]);
    let only_a3: std::collections::BTreeSet<String> =
        ["a3"].iter().map(|s| (*s).to_owned()).collect();
    assert!(
        ai::adopted_skeleton(&scenes[2..], &only_a3)[0]
            .lines
            .is_empty()
    );
}

/// あらすじのファイルはあるが本文が空（空白だけ）なら、空いているとみなして書く（フロントマターは残す）。
#[test]
fn draft_plot_fills_empty_synopsis_file() {
    let root = houkago_copy("draft-plot-empty");
    fs::write(
        root.join("plot/minato.md"),
        "---\nroute: 湊\nmemo: x\n---\n  \n",
    )
    .unwrap();
    let mut ws = Workspace::open(&root).unwrap();
    let written = ws
        .write_plot_draft(Some("湊"), "湊の筋。\n", false, "draft_plot", "m")
        .unwrap();
    let PlotDraft::Written {
        file, before, text, ..
    } = written
    else {
        panic!("書くはず");
    };
    assert_eq!(file, "plot/minato.md");
    assert_eq!(
        before.as_deref(),
        Some("---\nroute: 湊\nmemo: x\n---\n  \n")
    );
    assert_eq!(text, "---\nroute: 湊\nmemo: x\n---\n湊の筋。\n");
    let provenance = read_provenance(&root).unwrap();
    assert_eq!(
        provenance.latest_fields()[&("plot/minato.md", "#body")].origin,
        "ai"
    );
    let _ = fs::remove_dir_all(&root);
}

/// カード案（T4-38）：対象のルートの列だけをプロットの並びに入れ、案を出す位置にマークを付け、位置と数を依頼に書く。
/// 応答から題名と要約を読む（複数行の要約は1行に、題名か要約の無い案は読まない）。
#[test]
fn plot_alternatives_mark_position_and_read_candidates() {
    let root = houkago_copy("plot-alternatives");
    let project = load_project(&root).unwrap();
    let definition = task(&project, "plot_alternatives");
    assert_eq!(
        (definition.level, definition.output),
        (ai::TaskLevel::Propose, ai::TaskOutput::PlotCandidates)
    );
    let task = ai::with_plot_request(
        &definition,
        &ai::PlotRequest {
            route: Some("灯".to_owned()),
            direction: "雨の場面を増やす".to_owned(),
            at: Some(ai::PlotAt::After {
                scene: "s021".to_owned(),
            }),
            count: 2,
        },
    );
    let (outcome, request) = run(
        &root,
        &project,
        &task,
        None,
        "```json\n{\"candidates\": [{\"title\": \"鍵を預ける\", \"summary\": \"灯が屋上の鍵を\\n主人公に預ける\", \"reason\": \"あらすじの残りの筋\"}, {\"title\": \"\", \"summary\": \"題名が無い\"}, {\"title\": \"夕立\", \"summary\": \"夕立の屋上で、二人が黙って雨宿りする\"}]}\n```",
    );
    assert!(
        request.contains("案を出す位置：s021 のカードの直後"),
        "{request}"
    );
    assert!(request.contains("案の数：2"), "{request}");
    assert!(
        request.contains("今回の方向性：雨の場面を増やす"),
        "{request}"
    );
    assert!(request.contains("## プロットの並び"), "{request}");
    assert!(request.contains("### 灯"), "{request}");
    assert!(!request.contains("### 紬\\n"), "{request}");
    assert!(
        request.contains(
            "4. s021「屋上の約束」［AI下書き・36字］夏休みまで、屋上で毎日会う約束をする（出口：→ s022）\\n   ★ ここに入る筋の案を出す（s021 の直後）\\n5. s022"
        ),
        "{request}"
    );
    assert!(
        request.contains("髪留め（hairpin）：仕込み s021（灯の4番目）、回収 s040（灯の6番目）"),
        "{request}"
    );
    assert!(request.contains("plot/akari.md"), "{request}");
    assert_eq!(
        outcome
            .plot_candidates
            .iter()
            .map(|c| (c.title.as_str(), c.summary.as_str(), c.reason.as_str()))
            .collect::<Vec<_>>(),
        [
            (
                "鍵を預ける",
                "灯が屋上の鍵を主人公に預ける",
                "あらすじの残りの筋"
            ),
            ("夕立", "夕立の屋上で、二人が黙って雨宿りする", ""),
        ]
    );
    // 数は1〜5に収め、書かなければ3。
    let count = |n| ai::PlotRequest {
        count: n,
        ..Default::default()
    };
    assert_eq!(
        (count(0).count(), count(1).count(), count(99).count()),
        (3, 1, 5)
    );
    let _ = fs::remove_dir_all(&root);
}

/// プロットの並び（T4-38）：差し替えるカードと直前のマーク、ルートの無いシーンの列、まだカードの無いルート、同じ列で回収が
/// 仕込みより前の伏線。
#[test]
fn plot_order_marks_and_facts() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago");
    let mut project = load_project(&root).unwrap();
    let ir = analyze(&project);
    let replace = ai::plot_order_text(
        &project,
        &ir,
        Some(Some("灯")),
        Some(&ai::PlotAt::Replace {
            scene: "s014".to_owned(),
        }),
    );
    assert!(
        replace.contains(
            "（出口：なし）\n   ★ 差し替えるカード（このカードの代わりに入る筋の案を出す）\n3. s020"
        ),
        "{replace}"
    );
    assert!(
        replace.contains("カード 6（スタブ 2・AI下書き 1）、本文 109字"),
        "{replace}"
    );
    let before = ai::plot_order_text(
        &project,
        &ir,
        Some(Some("灯")),
        Some(&ai::PlotAt::Before {
            scene: "s013a".to_owned(),
        }),
    );
    assert!(
        before.contains("### 灯\nカード 6（スタブ 2・AI下書き 1）、本文 109字\n   ★ ここに入る筋の案を出す（s013a の直前）\n1. s013a"),
        "{before}"
    );
    // 開始シーンのルート（共通）の列。伏線はこの列に無い。
    let common = ai::plot_order_text(&project, &ir, Some(Some("共通")), None);
    assert!(
        common.contains("### 共通（開始シーンの列）\nカード 4"),
        "{common}"
    );
    assert!(!common.contains("### 灯"), "{common}");
    assert!(!common.contains("伏線"), "{common}");
    // 開始シーンにルートがあるので、ルートの無いシーンの列は「ルート未設定」（houkago には無い）。
    let none = ai::plot_order_text(&project, &ir, Some(None), None);
    assert!(
        none.contains("### ルート未設定\n（まだカードがありません）"),
        "{none}"
    );
    let empty = ai::plot_order_text(&project, &ir, Some(Some("湊")), None);
    assert!(
        empty.contains("### 湊\n（まだカードがありません）"),
        "{empty}"
    );
    // 全部の列（開始シーンの列が先、ほかは本文に初めて現れた順）。
    let all = ai::plot_order_text(&project, &ir, None, None);
    let at = |s: &str| all.find(s).unwrap();
    assert!(
        at("### 共通") < at("### 灯") && at("### 灯") < at("### 紬"),
        "{all}"
    );
    assert!(
        all.contains("3. s012「放課後の屋上」［下書き・161字］灯が転校を打ち明けかける（出口：選択肢 2、→ s014・s013a・s013b）"),
        "{all}"
    );
    assert!(all.contains("（出口：エンディング tsumugi_end）"), "{all}");
    // 回収が仕込みより前（同じ列）。
    let hairpin = project
        .bible
        .entries
        .iter_mut()
        .find(|e| e.id == "hairpin")
        .unwrap();
    hairpin
        .fields
        .insert("setup".to_owned(), serde_json::json!(["s040"]));
    hairpin
        .fields
        .insert("payoff".to_owned(), serde_json::json!("s021"));
    let early = ai::plot_order_text(&project, &ir, Some(Some("灯")), None);
    assert!(
        early.contains(
            "仕込み s040（灯の6番目）、回収 s021（灯の4番目）。同じ列で、回収が仕込みより前にある"
        ),
        "{early}"
    );
}

/// カード案を挿入位置へ足す（T4-38）：位置とルートつきのスタブを `status: ai-draft` で書く。書く前に見せる行も同じ。
#[test]
fn candidate_becomes_ai_draft_stub() {
    let root = houkago_copy("candidate-stub");
    let mut ws = Workspace::open(&root).unwrap();
    let meta = scn_core::flowedit::StubMeta {
        summary: Some("灯が屋上の鍵を主人公に預ける"),
        route: Some("灯"),
        ai_draft: true,
    };
    let place = scn_core::flowedit::StubPlace::After {
        scene: "s021".to_owned(),
    };
    let preview = ws
        .stub_preview_with("story/chapter02.scn", "s021b", "鍵を預ける", &meta, &place)
        .unwrap();
    assert_eq!(
        preview.lines,
        [
            "## 鍵を預ける #s021b",
            "---",
            "summary: 灯が屋上の鍵を主人公に預ける",
            "route: 灯",
            "status: ai-draft",
            "---",
        ]
        .map(str::to_owned)
    );
    let written = ws
        .add_stub_with("story/chapter02.scn", "s021b", "鍵を預ける", &meta, &place)
        .unwrap();
    assert!(
        written.text.contains(
            "-> s022\n\n## 鍵を預ける #s021b\n---\nsummary: 灯が屋上の鍵を主人公に預ける\nroute: 灯\nstatus: ai-draft\n---\n\n## 雨の図書室 #s022"
        ),
        "{}",
        written.text
    );
    let ir = analyze(ws.project());
    let added = ir.scenes.iter().find(|s| s.id == "s021b").unwrap();
    assert!(added.is_stub);
    assert_eq!(added.meta.status.as_deref(), Some("ai-draft"));
    // プロットの並びでは、本文の無い AI下書きを「AI下書き」に数え、スタブに数えない（内訳と行のラベルがそろう）。
    let order = ai::plot_order_text(ws.project(), &ir, Some(Some("灯")), None);
    assert!(
        order.contains("カード 7（スタブ 2・AI下書き 2）"),
        "{order}"
    );
    assert!(
        order.contains("5. s021b「鍵を預ける」［AI下書き］灯が屋上の鍵を主人公に預ける"),
        "{order}"
    );
    let _ = fs::remove_dir_all(&root);
}

/// プロットの点検（T4-38）：文脈にすべての列のプロットの並びが入り、指摘はシーンIDから位置を引く。
#[test]
fn plot_review_findings_point_to_scenes() {
    let root = houkago_copy("plot-review");
    let project = load_project(&root).unwrap();
    let task = task(&project, "plot_review");
    assert_eq!(
        (task.level, task.output),
        (ai::TaskLevel::Review, ai::TaskOutput::Findings)
    );
    let (outcome, request) = run(
        &root,
        &project,
        &task,
        None,
        "{\"scene\": \"s030\", \"severity\": \"warning\", \"message\": \"紬の列はカードが3つで、灯の半分しかない\"}\n{\"scene\": \"s999\", \"severity\": \"info\", \"message\": \"無いカード\"}",
    );
    assert!(request.contains("### 共通（開始シーンの列）"), "{request}");
    assert!(request.contains("### 灯"), "{request}");
    assert!(request.contains("### 紬\\nカード"), "{request}");
    assert!(
        request.contains("### 伏線（仕込みと回収の、並びでの位置）"),
        "{request}"
    );
    assert_eq!(outcome.findings.len(), 2);
    let first = &outcome.findings[0];
    assert_eq!(
        (
            first.scene.as_deref(),
            first.file.as_deref(),
            first.unresolved
        ),
        (Some("s030"), Some("story/chapter03.scn"), false)
    );
    assert!(outcome.findings[1].unresolved);
    let _ = fs::remove_dir_all(&root);
}

/// ルートを指定したネタ出し（T4-38）：依頼に対象のルートを書き、文脈のあらすじはそのルートのものだけ。プロット表示
/// から足すメモは採用（未配置に出る）。
#[test]
fn brainstorm_by_route_adds_adopted_memos() {
    let root = houkago_copy("brainstorm-route");
    fs::write(
        root.join("plot/tsumugi.md"),
        "---\nroute: 紬\n---\n紬のあらすじ。\n",
    )
    .unwrap();
    let project = load_project(&root).unwrap();
    let task = ai::with_idea_request(
        &task(&project, "idea_brainstorm"),
        &ai::IdeaRequest {
            route: Some("灯".to_owned()),
            ..Default::default()
        },
    );
    let (outcome, request) = run(
        &root,
        &project,
        &task,
        None,
        "{\"ideas\": [{\"title\": \"鍵\", \"body\": \"灯が屋上の鍵を預ける。\", \"tags\": [\"灯\"]}]}",
    );
    assert!(request.contains("対象のルート：灯"), "{request}");
    assert!(request.contains("plot/akari.md"), "{request}");
    assert!(!request.contains("紬のあらすじ"), "{request}");
    let mut ws = Workspace::open(&root).unwrap();
    let (added, failed) = ws.add_ai_ideas(
        &outcome.idea_candidates,
        "idea_brainstorm",
        "test-model",
        true,
    );
    assert_eq!(failed, None);
    let (file, text) = &added[0];
    assert!(text.contains("status: 採用"), "{text}");
    let ir = analyze(ws.project());
    let idea = scn_core::ideas::ideas(&root, ws.project(), &ir)
        .into_iter()
        .find(|i| &i.file == file)
        .unwrap();
    assert_eq!((idea.status.as_str(), idea.promoted_to), ("採用", None));
    let _ = fs::remove_dir_all(&root);
}
