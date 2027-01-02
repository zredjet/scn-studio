//! あらすじ（`plot/*.md`。T4-36、D092。`docs/spec/project-files.md` の16節）：読み方、作るときの名前、書き方
//! （seen で比べる、フロントマターを変えない、出自）、未配置のメモを挿入位置へ置く昇格、文脈の項目 `plot`。

use std::fs;
use std::path::{Path, PathBuf};

use scn_ai::{self as ai, ContextItem};
use scn_lang::flowedit::StubPlace;
use scn_lang::ideas::Promotion;
use scn_lang::provenance::{BODY_KEY, Record, append_provenance, read_provenance};
use scn_lang::synopsis::{is_plot_path, new_synopsis_file, new_synopsis_text, read_synopses};
use scn_lang::{analyze, load_project};
use scn_workspace::workspace::{FileChange, Promoted, SynopsisWritten, Workspace};

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(name)
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn copy_sample(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scn-core-plot-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir(&sample("houkago"), &dir);
    dir
}

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// 読み方：直下の `*.md` をファイル名の順に。`route` で結ぶ（無ければルートの無い列）。同じルートは先のものを
/// 使い、後のもの・読めないものは通知して読み飛ばす。下のフォルダと `.` で始まるファイルは読まない。
#[test]
fn read_synopses_by_route() {
    let root = copy_sample("read");
    let _ = fs::remove_dir_all(root.join("plot"));
    write(&root, "plot/a-akari.md", "---\nroute: 灯\n---\n灯の筋。\n");
    write(&root, "plot/b-common.md", "全体の筋。\n");
    write(
        &root,
        "plot/c-dup.md",
        "---\nroute: 灯\n---\n別の灯の筋。\n",
    );
    write(&root, "plot/d-bad.md", "---\nroute: [灯]\n---\n");
    write(&root, "plot/e-broken.md", "---\nroute: \"灯\n---\n");
    write(&root, "plot/sub/x.md", "---\nroute: 紬\n---\n");
    write(&root, "plot/.hidden.md", "---\nroute: 紬\n---\n");
    write(&root, "plot/note.txt", "---\nroute: 紬\n---\n");
    let read = read_synopses(&root);
    assert_eq!(
        read.synopses
            .iter()
            .map(|s| (s.file.as_str(), s.route.as_deref(), s.body.as_str()))
            .collect::<Vec<_>>(),
        [
            ("plot/a-akari.md", Some("灯"), "灯の筋。\n"),
            ("plot/b-common.md", None, "全体の筋。\n"),
        ]
    );
    assert_eq!(read.problems.len(), 3, "{:?}", read.problems);
    assert!(read.problems[0].contains("plot/c-dup.md"));
    assert!(read.for_route(Some("灯")).is_some());
    assert!(read.for_route(Some("紬")).is_none());
    assert!(is_plot_path("plot/灯.md"));
    assert!(!is_plot_path("plot/sub/x.md"));
    assert!(!is_plot_path("plot/../x.md"));
    let _ = fs::remove_dir_all(&root);
}

/// 作るときの名前と内容：ルートの名前をそのまま使えれば `plot/<ルート>.md`、ほかは `plot/route-NNN.md`。
#[test]
fn new_synopsis_names() {
    let root = copy_sample("names");
    let _ = fs::remove_dir_all(root.join("plot"));
    assert_eq!(new_synopsis_file(&root, Some("灯")), "plot/灯.md");
    assert_eq!(new_synopsis_file(&root, Some("a/b")), "plot/route-001.md");
    assert_eq!(new_synopsis_file(&root, Some(".x")), "plot/route-001.md");
    assert_eq!(new_synopsis_file(&root, None), "plot/route-001.md");
    write(&root, "plot/灯.md", "");
    write(&root, "plot/route-001.md", "");
    assert_eq!(new_synopsis_file(&root, Some("灯")), "plot/route-002.md");
    assert_eq!(
        new_synopsis_text(Some("灯"), "筋"),
        "---\nroute: 灯\n---\n筋\n"
    );
    assert_eq!(new_synopsis_text(None, "筋\n\n"), "筋\n");
    assert_eq!(new_synopsis_text(None, "---\n筋"), "---\n---\n---\n筋\n");
    assert_eq!(new_synopsis_text(Some("灯"), ""), "---\nroute: 灯\n---\n");
    let _ = fs::remove_dir_all(&root);
}

/// 書き方：新しく作る（同じルートがあれば拒否する）、本文だけを差し替える（フロントマターはそのまま）、画面が読んだ
/// 後に外部で変わっていれば書かない。AI が書いた本文を人が直すと `ai-edited`。
#[test]
fn write_synopsis_keeps_front_matter() {
    let root = copy_sample("write");
    let _ = fs::remove_dir_all(root.join("plot"));
    let mut ws = Workspace::open(&root).unwrap();
    let written = ws
        .write_synopsis(None, Some("紬"), None, "紬の筋。")
        .unwrap();
    let SynopsisWritten::Saved {
        file, before, text, ..
    } = written
    else {
        panic!("書けない");
    };
    assert_eq!((file.as_str(), before), ("plot/紬.md", None));
    assert_eq!(text, "---\nroute: 紬\n---\n紬の筋。\n");
    assert!(ws.write_synopsis(None, Some("紬"), None, "二つ目").is_err());

    // 本文だけを差し替える（フロントマターのほかのキーとコメントは残す）。
    write(
        &root,
        "plot/紬.md",
        "---\nroute: 紬  # 紬の\nmemo: x\n---\n古い筋。\n",
    );
    let seen = fs::read_to_string(root.join("plot/紬.md")).unwrap();
    let written = ws
        .write_synopsis(
            Some("plot/紬.md"),
            None,
            Some(&seen),
            "新しい筋。\n二行目。\n",
        )
        .unwrap();
    assert!(matches!(written, SynopsisWritten::Saved { .. }));
    assert_eq!(
        fs::read_to_string(root.join("plot/紬.md")).unwrap(),
        "---\nroute: 紬  # 紬の\nmemo: x\n---\n新しい筋。\n二行目。\n"
    );
    // 読んだ後に外部で変わっていたら書かず、今の内容を返す。
    let written = ws
        .write_synopsis(Some("plot/紬.md"), None, Some(&seen), "上書き")
        .unwrap();
    let SynopsisWritten::Conflict { text, .. } = written else {
        panic!("競合のはず");
    };
    assert!(text.unwrap().contains("新しい筋。"));
    // あらすじのほかのパスには書かない。
    assert!(
        ws.write_synopsis(Some("ideas/x.md"), None, Some(""), "x")
            .is_err()
    );

    // AI が書いた本文（出自 ai）を人が直すと ai-edited。
    append_provenance(
        &root,
        &[Record {
            file: Some("plot/紬.md".to_owned()),
            key: Some(BODY_KEY.to_owned()),
            origin: "ai".to_owned(),
            task: "draft_plot".to_owned(),
            ..Record::default()
        }],
    )
    .unwrap();
    let seen = fs::read_to_string(root.join("plot/紬.md")).unwrap();
    ws.write_synopsis(Some("plot/紬.md"), None, Some(&seen), "人が直した筋。")
        .unwrap();
    let provenance = read_provenance(&root).unwrap();
    let latest = provenance.latest_fields();
    assert_eq!(
        latest
            .get(&("plot/紬.md", BODY_KEY))
            .map(|r| r.origin.as_str()),
        Some("ai-edited")
    );
    let _ = fs::remove_dir_all(&root);
}

/// 未配置のメモを挿入位置へ置く（T4-36）：その位置に、列のルートでスタブを足し、メモを採用・昇格先つきにする。
#[test]
fn promote_idea_to_place_with_route() {
    let root = copy_sample("promote");
    let mut ws = Workspace::open(&root).unwrap();
    let memo = "ideas/rooftop-key.md";
    let seen = fs::read_to_string(root.join(memo)).unwrap();
    let before = fs::read_to_string(root.join("story/chapter01.scn")).unwrap();
    let promoted = ws
        .promote_idea(
            memo,
            &seen,
            &Promotion::Scene {
                file: "story/chapter01.scn".to_owned(),
                id: "s099".to_owned(),
                title: "屋上の鍵".to_owned(),
                place: StubPlace::After {
                    scene: "s013a".to_owned(),
                },
                route: Some("灯".to_owned()),
            },
        )
        .unwrap();
    let Promoted::Saved { scene, .. } = promoted else {
        panic!("昇格できない");
    };
    let scene = scene.unwrap();
    assert!(scene.text.contains("## 屋上の鍵 #s099\n---\nsummary: "));
    assert!(scene.text.contains("route: 灯\n---\n"));
    let ir = analyze(ws.project());
    let order: Vec<&str> = ir
        .scenes
        .iter()
        .filter(|s| s.file == "story/chapter01.scn")
        .map(|s| s.id.as_str())
        .collect();
    let at = order.iter().position(|id| *id == "s013a").unwrap();
    assert_eq!(order.get(at + 1), Some(&"s099"));
    // 取り消し（T4-35）でメモも章も戻せる（あらすじとメモは本文と同じに扱う）。
    let after_memo = fs::read_to_string(root.join(memo)).unwrap();
    assert!(after_memo.contains("promoted_to: scene/s099"));
    let changes = [
        FileChange {
            path: memo.to_owned(),
            before: Some(seen.clone()),
            after: Some(after_memo),
        },
        FileChange {
            path: "story/chapter01.scn".to_owned(),
            before: Some(before.clone()),
            after: Some(scene.text),
        },
    ];
    ws.restore_files(&changes).unwrap();
    assert_eq!(fs::read_to_string(root.join(memo)).unwrap(), seen);
    assert_eq!(
        fs::read_to_string(root.join("story/chapter01.scn")).unwrap(),
        before
    );
    let _ = fs::remove_dir_all(&root);
}

/// 文脈の項目 `plot`：対象のルート（ルートの骨格で選んだもの）、無ければ今のシーンのルートのあらすじ。どちらも
/// 無ければ、すべてを列の順（開始シーンのルートが先）に。企画書のすぐ後に置く。
#[test]
fn plot_context_section() {
    let root = copy_sample("context");
    let _ = fs::remove_dir_all(root.join("plot"));
    write(&root, "plot/a.md", "---\nroute: 紬\n---\n紬の筋。\n");
    write(&root, "plot/b.md", "---\nroute: 灯\n---\n灯の筋。\n");
    write(&root, "plot/c.md", "---\nroute: 共通\n---\n共通の筋。\n");
    let project = load_project(&root).unwrap();
    let ir = analyze(&project);
    let sources = ai::read_sources(&root);
    let mut task = ai::AiTask::from(
        project
            .ai_tasks
            .iter()
            .find(|t| t.id == "route_skeleton")
            .unwrap(),
    );
    task.context = vec![ContextItem::Concept, ContextItem::Plot];
    let section = |task: &ai::AiTask, scene: Option<&str>| {
        let a = ai::assemble(&project, &ir, &sources, task, scene, 32_000);
        // 企画書のすぐ後（ルートの骨格は本文を書くタスクなので、文体も後ろに入る）。
        let items: Vec<&str> = a.sections.iter().map(|s| s.item).collect();
        assert_eq!(items.get(..2), Some(&["concept", "plot"][..]), "{items:?}");
        a.sections[1].text.clone()
    };
    // すべて：列の順（共通 → 灯 → 紬）。
    let all = section(&task, None);
    let (c, a, t) = (
        all.find("共通の筋").unwrap(),
        all.find("灯の筋").unwrap(),
        all.find("紬の筋").unwrap(),
    );
    assert!(c < a && a < t, "{all}");
    // 対象のルート。
    let only = section(&ai::with_route(&task, "紬"), None);
    assert!(
        only.contains("紬の筋") && !only.contains("灯の筋"),
        "{only}"
    );
    // 今のシーンのルート（s013a は 灯）。
    task.context.push(ContextItem::Scene);
    let a = ai::assemble(&project, &ir, &sources, &task, Some("s013a"), 32_000);
    let plot = a.sections.iter().find(|s| s.item == "plot").unwrap();
    assert!(plot.text.contains("灯の筋") && !plot.text.contains("紬の筋"));
    let _ = fs::remove_dir_all(&root);
}

/// 先頭に BOM のあるあらすじ（Windows のメモ帳など）も読めて、画面が読んだ内容で書ける（BOM は残す）。
#[test]
fn synopsis_with_bom() {
    let root = copy_sample("bom");
    let _ = fs::remove_dir_all(root.join("plot"));
    write(
        &root,
        "plot/x.md",
        "\u{feff}---\nroute: 紬\n---\n古い筋。\n",
    );
    let mut ws = Workspace::open(&root).unwrap();
    let read = ws.synopses();
    let x = read.for_route(Some("紬")).unwrap();
    assert_eq!(x.body, "古い筋。\n");
    let written = ws
        .write_synopsis(
            Some("plot/x.md"),
            None,
            Some(&x.text.clone()),
            "新しい筋。\n",
        )
        .unwrap();
    assert!(
        matches!(written, SynopsisWritten::Saved { .. }),
        "{written:?}"
    );
    assert_eq!(
        fs::read_to_string(root.join("plot/x.md")).unwrap(),
        "\u{feff}---\nroute: 紬\n---\n新しい筋。\n"
    );
    let _ = fs::remove_dir_all(&root);
}
