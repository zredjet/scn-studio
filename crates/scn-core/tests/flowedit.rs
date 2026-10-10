//! フロー図からの編集（`flowedit`、T2-9、D060）：スタブのシーン、ジャンプ、選択肢の書き足し。
//! 完了条件：書き足しのテスト（ほかの行が変わらない）。

use std::fs;
use std::path::{Path, PathBuf};

use scn_core::analyze;
use scn_core::flowedit::{FlowEdge, StubPlace, set_heading_title};
use scn_core::ir::Op;
use scn_core::workspace::Workspace;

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

fn copy_sample(name: &str, tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scn-core-flow-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir(&sample(name), &dir);
    dir
}

fn temp_project(tag: &str, story: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scn-core-flow-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("story")).unwrap();
    fs::write(dir.join("project.toml"), "format_version = 0\n").unwrap();
    fs::write(dir.join("story/a.scn"), story).unwrap();
    dir
}

/// `after` は `before` に行を足しただけ（足した行を除くと、前の行が同じ順に並ぶ）。足した行を返す。
fn added_lines(before: &str, after: &str) -> Vec<String> {
    let old: Vec<&str> = before.split_inclusive('\n').collect();
    let new: Vec<&str> = after.split_inclusive('\n').collect();
    let mut added = Vec::new();
    let mut i = 0;
    for line in new {
        if old.get(i) == Some(&line) {
            i += 1;
        } else {
            added.push(line.to_owned());
        }
    }
    assert_eq!(i, old.len(), "前の行が残っていない：{after}");
    added
}

fn edges(root: &Path) -> Vec<(String, String)> {
    let ws = Workspace::open(root).unwrap();
    analyze(ws.project())
        .edges
        .iter()
        .map(|e| (e.from.clone(), e.to.clone()))
        .collect()
}

/// ジャンプ：シーンの最後の中身の行の後ろに `-> 行き先` を足す。ほかの行は変わらない。
#[test]
fn add_jump() {
    let root = copy_sample("houkago", "jump");
    let before = fs::read_to_string(root.join("story/chapter01.scn")).unwrap();
    let mut ws = Workspace::open(&root).unwrap();
    let written = ws
        .add_edge(&FlowEdge::Jump {
            from: "s014".to_owned(),
            to: "s040".to_owned(),
        })
        .unwrap();
    assert_eq!(written.file, "story/chapter01.scn");
    let after = fs::read_to_string(root.join("story/chapter01.scn")).unwrap();
    assert_eq!(after, written.text);
    assert_eq!(added_lines(&before, &after), ["-> s040\n"]);
    // スタブ（メタ情報だけ）の閉じの `---` の後ろ。
    assert!(after.contains("route: 灯\n---\n-> s040\n"), "{after}");
    assert!(edges(&root).contains(&("s014".to_owned(), "s040".to_owned())));
    assert_eq!(ws.text("story/chapter01.scn"), Some(after.as_str()));
    // 行き先の決まった終わり方のシーン（どの枝もジャンプする @if）、無いシーンには足さない。
    for edge in [
        FlowEdge::Jump {
            from: "s012".to_owned(),
            to: "s040".to_owned(),
        },
        FlowEdge::Jump {
            from: "s014".to_owned(),
            to: "s999".to_owned(),
        },
        FlowEdge::Jump {
            from: "s999".to_owned(),
            to: "s040".to_owned(),
        },
    ] {
        assert!(ws.add_edge(&edge).is_err(), "{edge:?}");
    }
    let _ = fs::remove_dir_all(&root);
}

/// 選択肢：シーンの最後が選択ブロックなら `@end` の前に足し（字下げをそろえる）、そうでなければブロックを足す。
#[test]
fn add_choice() {
    let story = "## a #s1\r\n灯「どうする？」 ^aaaa\r\n@選択\r\n  - 行く -> s2 ^aaab\r\n@end\r\n\r\n## b #s2\r\n　b。 ^aaac\r\n\r\n## c #s3\r\n　c。 ^aaad\r\n";
    let root = temp_project("choice", story);
    let mut ws = Workspace::open(&root).unwrap();
    let written = ws
        .add_edge(&FlowEdge::Choice {
            from: "s1".to_owned(),
            to: "s3".to_owned(),
            label: "行かない".to_owned(),
        })
        .unwrap();
    assert_eq!(
        added_lines(story, &written.text),
        ["  - 行かない -> s3\r\n"]
    );
    assert!(written.text.contains("  - 行かない -> s3\r\n@end\r\n"));
    let ir = analyze(ws.project());
    let options = ir
        .scenes
        .iter()
        .find(|s| s.id == "s1")
        .unwrap()
        .ops
        .iter()
        .find_map(|op| match op {
            Op::Choice { options, .. } => Some(options.len()),
            _ => None,
        });
    assert_eq!(options, Some(2));
    // 選択ブロックで終わらないシーン：ブロックを足す（空行の前、次の見出しより前）。
    let before = written.text.clone();
    let written = ws
        .add_edge(&FlowEdge::Choice {
            from: "s2".to_owned(),
            to: "s3".to_owned(),
            label: "進む".to_owned(),
        })
        .unwrap();
    assert_eq!(
        added_lines(&before, &written.text),
        ["@選択\r\n", "- 進む -> s3\r\n", "@end\r\n"]
    );
    assert!(written.text.contains("　b。 ^aaac\r\n@選択\r\n"));
    // 表示文の誤り。
    for label in ["", "a -> b", "a if x", "a\nb"] {
        assert!(
            ws.add_edge(&FlowEdge::Choice {
                from: "s3".to_owned(),
                to: "s1".to_owned(),
                label: label.to_owned(),
            })
            .is_err(),
            "{label:?}"
        );
    }
    let _ = fs::remove_dir_all(&root);
}

/// スタブ：章の末尾に見出しと要約。保存していない変更のある章には、辺もスタブも足さない。
#[test]
fn add_stub_and_dirty() {
    let story = "## a #s1\n　a。 ^aaaa\n";
    let root = temp_project("stub", story);
    let mut ws = Workspace::open(&root).unwrap();
    let written = ws
        .add_stub(
            "story/a.scn",
            "s2",
            "雨の日",
            Some("  二人が図書室で会う  "),
            None,
            &StubPlace::End,
        )
        .unwrap();
    assert_eq!(
        written.text,
        "## a #s1\n　a。 ^aaaa\n\n## 雨の日 #s2\n---\nsummary: 二人が図書室で会う\n---\n"
    );
    let ir = analyze(ws.project());
    assert!(ir.scenes.iter().any(|s| s.id == "s2" && s.is_stub));
    // 終わりの改行の無い章、要約なし。
    assert!(ws.set_buffer("story/a.scn", &format!("{}x", written.text)));
    assert!(
        ws.add_stub("story/a.scn", "s3", "題", None, None, &StubPlace::End)
            .is_err()
    );
    assert!(
        ws.add_edge(&FlowEdge::Jump {
            from: "s1".to_owned(),
            to: "s2".to_owned(),
        })
        .is_err()
    );
    let _ = fs::remove_dir_all(&root);
}

/// 書き込む行の見せ方（T4-20）：足す前に、足すときと同じ中身と行番号を返し、書かない。足せないときは同じ誤り。
#[test]
fn write_previews() {
    let story = "## a #s1\n　a。 ^aaaa\n## b #s2\n　b。 ^bbbb\n";
    let root = temp_project("preview", story);
    let mut ws = Workspace::open(&root).unwrap();
    let stub = ws
        .stub_preview(
            "story/a.scn",
            "s3",
            "雨の日",
            Some("二人が会う"),
            None,
            &StubPlace::End,
        )
        .unwrap();
    assert_eq!(stub.file, "story/a.scn");
    // 区切りの空行（5行目）を除き、6行目から。
    assert_eq!(stub.line, 6);
    assert_eq!(
        stub.lines,
        ["## 雨の日 #s3", "---", "summary: 二人が会う", "---"]
    );
    let edge = FlowEdge::Jump {
        from: "s1".to_owned(),
        to: "s2".to_owned(),
    };
    let jump = ws.edge_preview(&edge).unwrap();
    assert_eq!(
        (jump.line, jump.lines.clone()),
        (3, vec!["-> s2".to_owned()])
    );
    // 見せただけでは書かない。足すと、見せた行が見せた場所に入る。
    assert_eq!(ws.project().files[0].text, story);
    let written = ws.add_edge(&edge).unwrap();
    assert_eq!(written.text.lines().nth(jump.line - 1), Some("-> s2"));
    // 足せないもの（使われているID、保存していない変更のある章）は、足すときと同じに断る。
    assert!(
        ws.stub_preview("story/a.scn", "s1", "題", None, None, &StubPlace::End)
            .is_err()
    );
    assert!(ws.set_buffer("story/a.scn", &format!("{}x", written.text)));
    assert!(
        ws.stub_preview("story/a.scn", "s9", "題", None, None, &StubPlace::End)
            .is_err()
    );
    assert!(ws.edge_preview(&edge).is_err());
    let _ = fs::remove_dir_all(&root);
}

/// 終わりの改行の無い章のシーンにジャンプを足す。
#[test]
fn add_jump_without_final_newline() {
    let root = temp_project("eof", "## a #s1\n　a。 ^aaaa\n## b #s2\n　b。");
    let mut ws = Workspace::open(&root).unwrap();
    let written = ws
        .add_edge(&FlowEdge::Jump {
            from: "s2".to_owned(),
            to: "s1".to_owned(),
        })
        .unwrap();
    assert_eq!(
        written.text,
        "## a #s1\n　a。 ^aaaa\n## b #s2\n　b。\n-> s1\n"
    );
    let written = ws
        .add_edge(&FlowEdge::Jump {
            from: "s1".to_owned(),
            to: "s2".to_owned(),
        })
        .unwrap();
    assert_eq!(
        written.text,
        "## a #s1\n　a。 ^aaaa\n-> s2\n## b #s2\n　b。\n-> s1\n"
    );
    let _ = fs::remove_dir_all(&root);
}

/// 行き先の決まった文が途中にあるシーン（後ろの行は実行されない）、最後のブロックが閉じていないシーン、`if ` で
/// 始まる表示文には足さない。シーンの末尾のコメントの行の前に足す。
#[test]
fn edge_refusals_and_comments() {
    let story = "## a #s1\n-> s2\n　dead。\n\n## b #s2\n　b。\n// 次は第2部\n\n## c #s3\n　c。\n@raw renpy\n  $ x = 1\n\n## d #s4\n　d。\n@選択\n- 行く -> s1\n";
    let root = temp_project("refuse", story);
    let mut ws = Workspace::open(&root).unwrap();
    for edge in [
        FlowEdge::Jump {
            from: "s1".to_owned(),
            to: "s2".to_owned(),
        },
        FlowEdge::Jump {
            from: "s3".to_owned(),
            to: "s1".to_owned(),
        },
        FlowEdge::Choice {
            from: "s4".to_owned(),
            to: "s2".to_owned(),
            label: "戻る".to_owned(),
        },
        FlowEdge::Choice {
            from: "s2".to_owned(),
            to: "s1".to_owned(),
            label: "if x".to_owned(),
        },
    ] {
        assert!(ws.add_edge(&edge).is_err(), "{edge:?}");
    }
    assert_eq!(fs::read_to_string(root.join("story/a.scn")).unwrap(), story);
    // 末尾のコメントの前に足す。
    let written = ws
        .add_edge(&FlowEdge::Jump {
            from: "s2".to_owned(),
            to: "s1".to_owned(),
        })
        .unwrap();
    assert!(
        written.text.contains("　b。\n-> s1\n// 次は第2部\n"),
        "{}",
        written.text
    );
    assert_eq!(added_lines(story, &written.text), ["-> s1\n"]);
    let _ = fs::remove_dir_all(&root);
}

fn after(scene: &str) -> StubPlace {
    StubPlace::After {
        scene: scene.to_owned(),
    }
}

fn before(scene: &str) -> StubPlace {
    StubPlace::Before {
        scene: scene.to_owned(),
    }
}

/// プロット表示の溝（T4-34）：前のカードの直後・先頭のカードの直前・章の末尾に、見出しとメタ情報（要約と
/// ルート）を書く。ほかの行は1バイトも変えず、見せた行が見せた場所に入る。
#[test]
fn add_stub_at_places() {
    let story = "# 第1章\n## a #s1\n---\nroute: 灯\n---\n　a。 ^aaaa\n\n## b #s2\n　b。 ^bbbb\n";
    let root = temp_project("place", story);
    let mut ws = Workspace::open(&root).unwrap();

    // カード s1 の後ろ：s1 の塊（次の見出しの手前の空行まで）の後ろに、次の見出しと空行で分けて書く。
    let place = after("s1");
    let preview = ws
        .stub_preview(
            "story/a.scn",
            "s3",
            "雨の日",
            Some("二人が会う"),
            Some("灯"),
            &place,
        )
        .unwrap();
    assert_eq!(preview.line, 8);
    assert_eq!(
        preview.lines,
        [
            "## 雨の日 #s3",
            "---",
            "summary: 二人が会う",
            "route: 灯",
            "---"
        ]
    );
    let written = ws
        .add_stub(
            "story/a.scn",
            "s3",
            "雨の日",
            Some("二人が会う"),
            Some("灯"),
            &place,
        )
        .unwrap();
    assert_eq!(
        written.text,
        "# 第1章\n## a #s1\n---\nroute: 灯\n---\n　a。 ^aaaa\n\n## 雨の日 #s3\n---\nsummary: 二人が会う\nroute: 灯\n---\n\n## b #s2\n　b。 ^bbbb\n"
    );
    let lines: Vec<&str> = written.text.lines().collect();
    assert_eq!(
        lines[preview.line - 1..preview.line - 1 + preview.lines.len()],
        preview.lines[..]
    );
    added_lines(story, &written.text);

    // 先頭のカード s1 の前：章見出しの後ろ。要約もルートも無ければメタ情報を書かない。
    let current = written.text.clone();
    let place = before("s1");
    let preview = ws
        .stub_preview("story/a.scn", "s4", "朝", None, None, &place)
        .unwrap();
    assert_eq!(
        (preview.line, preview.lines.clone()),
        (3, vec!["## 朝 #s4".to_owned()])
    );
    let written = ws
        .add_stub("story/a.scn", "s4", "朝", None, None, &place)
        .unwrap();
    assert!(
        written
            .text
            .starts_with("# 第1章\n\n## 朝 #s4\n\n## a #s1\n")
    );
    added_lines(&current, &written.text);

    // 最後のカードの後ろは、章の末尾と同じ。
    let current = written.text.clone();
    let written = ws
        .add_stub("story/a.scn", "s5", "夜", None, None, &after("s2"))
        .unwrap();
    assert_eq!(written.text, format!("{current}\n## 夜 #s5\n"));

    // 足したスタブは、ルートの値を持つスタブとして読める。
    let ir = analyze(ws.project());
    let s3 = ir.scenes.iter().find(|s| s.id == "s3").unwrap();
    assert!(s3.is_stub);
    assert_eq!(s3.meta.route.as_deref(), Some("灯"));
    let order: Vec<&str> = ir.scenes.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(order, ["s4", "s1", "s3", "s2", "s5"]);
    let _ = fs::remove_dir_all(&root);
}

/// 溝から書けないとき：位置のシーンが無い・別の章にある、ルートが1行の値でない。改行は章にそろえる。
#[test]
fn stub_place_refusals_and_crlf() {
    let story = "## a #s1\r\n　a。 ^aaaa\r\n## b #s2\r\n　b。 ^bbbb\r\n";
    let root = temp_project("place-crlf", story);
    fs::write(root.join("story/b.scn"), "## c #s9\n　c。 ^cccc\n").unwrap();
    let mut ws = Workspace::open(&root).unwrap();
    assert!(
        ws.stub_preview("story/a.scn", "s3", "題", None, None, &after("s8"))
            .is_err()
    );
    assert!(
        ws.add_stub("story/a.scn", "s3", "題", None, None, &before("s9"))
            .is_err()
    );
    assert!(
        ws.add_stub(
            "story/a.scn",
            "s3",
            "題",
            None,
            Some("[灯, 紬]"),
            &after("s1")
        )
        .is_err()
    );
    assert!(
        ws.add_stub(
            "story/a.scn",
            "s3",
            "題",
            None,
            Some("灯\n紬"),
            &after("s1")
        )
        .is_err()
    );
    assert_eq!(
        ws.project()
            .files
            .iter()
            .find(|f| f.path == "story/a.scn")
            .unwrap()
            .text,
        story
    );
    let written = ws
        .add_stub(
            "story/a.scn",
            "s3",
            "題",
            Some("要約"),
            Some("紬"),
            &before("s2"),
        )
        .unwrap();
    assert_eq!(
        written.text,
        "## a #s1\r\n　a。 ^aaaa\r\n\r\n## 題 #s3\r\n---\r\nsummary: 要約\r\nroute: 紬\r\n---\r\n\r\n## b #s2\r\n　b。 ^bbbb\r\n"
    );
    let _ = fs::remove_dir_all(&root);
}

/// カードの題名と要約を直す（T4-34）：見出しの題名と `summary` の行だけを差し替え、ほかの行は1バイトも
/// 変えない。メタ情報が無ければ作り、要約を空にすると行を消す（メタ情報が空になれば `---` も）。
#[test]
fn edit_scene_card_lines() {
    let story = "## a #s1\n---\nsummary: 前の要約\nstatus: draft\n---\n　a。 ^aaaa\n\n## b #s2\n　b。 ^bbbb\n\n## c #s3\n---\nsummary: 消す\n---\n-> s1\n";
    let root = temp_project("card", story);
    let mut ws = Workspace::open(&root).unwrap();

    let written = ws
        .edit_scene_card("story/a.scn", "s1", Some(" 屋上で "), Some("新しい要約"))
        .unwrap();
    assert_eq!(
        written.text,
        story
            .replace("## a #s1", "## 屋上で #s1")
            .replace("summary: 前の要約", "summary: 新しい要約")
    );
    // 要約だけ（メタ情報の無いシーンには作る）。
    let current = written.text.clone();
    let written = ws
        .edit_scene_card("story/a.scn", "s2", None, Some("会う"))
        .unwrap();
    assert_eq!(
        written.text,
        current.replace("## b #s2\n", "## b #s2\n---\nsummary: 会う\n---\n")
    );
    // 要約を空にすると消える。ほかのキーが残れば `---` は残す。
    let current = written.text.clone();
    let written = ws
        .edit_scene_card("story/a.scn", "s3", None, Some(""))
        .unwrap();
    assert_eq!(
        written.text,
        current.replace("## c #s3\n---\nsummary: 消す\n---\n", "## c #s3\n")
    );
    let current = written.text.clone();
    let written = ws
        .edit_scene_card("story/a.scn", "s1", None, Some("  "))
        .unwrap();
    assert_eq!(written.text, current.replace("summary: 新しい要約\n", ""));
    let ir = analyze(ws.project());
    let s1 = ir.scenes.iter().find(|s| s.id == "s1").unwrap();
    assert_eq!(
        (s1.title.as_str(), s1.meta.summary.as_deref()),
        ("屋上で", None)
    );
    assert_eq!(s1.meta.status.as_deref(), Some("draft"));
    let _ = fs::remove_dir_all(&root);
}

/// カードを直せないとき：空の題名、改行、メタ情報の値として読み違えるもの、閉じていないメタ情報（E102）、
/// 無いシーン、別の章、保存していない変更のある章。どれも書かない。
#[test]
fn edit_scene_card_refusals() {
    let story = "## a #s1\n　a。 ^aaaa\n## b #s2\n---\nsummary: x\n　b。 ^bbbb\n";
    let root = temp_project("card-refuse", story);
    fs::write(root.join("story/b.scn"), "## c #s9\n　c。 ^cccc\n").unwrap();
    let mut ws = Workspace::open(&root).unwrap();
    let refusals: [(&str, Option<&str>, Option<&str>); 7] = [
        ("s1", Some("  "), None),
        ("s1", Some("一\n二"), None),
        ("s1", None, Some("一\n二")),
        ("s1", None, Some("[一, 二]")),
        ("s1", None, Some("要約 ^abcd")),
        ("s2", None, Some("y")),
        ("s8", Some("題"), None),
    ];
    for (id, title, summary) in refusals {
        assert!(
            ws.edit_scene_card("story/a.scn", id, title, summary)
                .is_err(),
            "{id} {title:?} {summary:?}"
        );
    }
    assert!(
        ws.edit_scene_card("story/a.scn", "s9", Some("題"), None)
            .is_err()
    );
    assert!(ws.set_buffer("story/a.scn", &format!("{story}x")));
    assert!(
        ws.edit_scene_card("story/a.scn", "s1", Some("題"), None)
            .is_err()
    );
    assert_eq!(fs::read_to_string(root.join("story/a.scn")).unwrap(), story);
    let _ = fs::remove_dir_all(&root);
}

/// サンプルの写しで、題名と要約を直しても、その2行のほかは章も作品のほかのファイルも変わらない。
#[test]
fn edit_scene_card_keeps_sample() {
    let root = copy_sample("houkago", "card-sample");
    let mut ws = Workspace::open(&root).unwrap();
    let file = "story/chapter01.scn";
    let before_text = fs::read_to_string(root.join(file)).unwrap();
    let written = ws
        .edit_scene_card(
            file,
            "s012",
            Some("放課後の屋上（直し）"),
            Some("灯が転校を打ち明ける"),
        )
        .unwrap();
    let old: Vec<&str> = before_text.split_inclusive('\n').collect();
    let new: Vec<&str> = written.text.split_inclusive('\n').collect();
    assert_eq!(old.len(), new.len());
    let changed: Vec<(&str, &str)> = old
        .iter()
        .zip(&new)
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (*a, *b))
        .collect();
    assert_eq!(changed.len(), 2, "{changed:?}");
    assert!(changed[0].1.starts_with("## 放課後の屋上（直し） #s012"));
    assert!(changed[1].1.starts_with("summary: 灯が転校を打ち明ける"));
    assert_eq!(fs::read_to_string(root.join(file)).unwrap(), written.text);
    let _ = fs::remove_dir_all(&root);
}

/// 見出しの題名の書き換え（仕様書5節の読み方）：IDと字下げと `##` の後ろの空白は残す。題名が空の見出しにも
/// 書ける（`## #s01`）。` #` の無い見出し（W107）は行の終わりまでが題名。
#[test]
fn heading_title_keeps_id_and_spacing() {
    let cases = [
        ("## a #s1\n本文\n", "## 題 #s1\n本文\n"),
        ("## #s01\n本文\n", "## 題 #s01\n本文\n"),
        ("##   a #s1\r\n", "##   題 #s1\r\n"),
        ("  ## a #b #s1\n", "  ## 題 #s1\n"),
        ("## 題なし  \n", "## 題  \n"),
        ("## a #s-1\n", "## 題 #s-1\n"),
    ];
    for (before, after) in cases {
        assert_eq!(
            set_heading_title(before, "題").unwrap(),
            after,
            "{before:?}"
        );
    }
    assert!(set_heading_title("本文\n", "題").is_err());
    assert!(set_heading_title("##a #s1\n", "題").is_err());
    // 題名が空の見出しのカードも直せる。
    let root = temp_project("card-empty", "## #s1\n　a。 ^aaaa\n");
    let mut ws = Workspace::open(&root).unwrap();
    let written = ws
        .edit_scene_card("story/a.scn", "s1", Some("雨"), None)
        .unwrap();
    assert_eq!(written.text, "## 雨 #s1\n　a。 ^aaaa\n");
    let _ = fs::remove_dir_all(&root);
}
