//! 俯瞰ダッシュボード（`overview`、T5-13、D100）のテストと `/tri-review` 回帰テスト。

use std::fs;
use std::path::{Path, PathBuf};

use scn_lang::analyze_with_chapters;
use scn_lang::load_project;
use scn_lang::overview::{ForeshadowStatus, TrackKind, build_overview};
use scn_lang::route::Value;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scn-core-overview-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_file(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

/// 出番マトリクス・伏線タイムライン（各状態＋未仕込み回収）・ルート／エンディング別変数推移を検証する。
#[test]
fn overview_matrix_foreshadows_and_variable_tracks() {
    let dir = temp_dir("full");
    write_file(
        &dir,
        "project.toml",
        "format_version = 0\ntitle = \"検証作品\"\nstart_scene = \"s010\"\n",
    );
    write_file(
        &dir,
        "concept.md",
        "---\nendings:\n  - { id: good_end, name: ハッピーエンド, intent: 良い結末 }\n  - { id: bad_end, name: バッドエンド, intent: 悪い結末 }\n---\n",
    );
    write_file(
        &dir,
        "variables.yaml",
        concat!(
            "akari.好感度:\n",
            "  type: int\n",
            "  default: 0\n",
            "  range: [0, 10]\n",
            "  desc: 灯の好感度\n",
            "flag.鍵入手:\n",
            "  type: bool\n",
            "  default: false\n",
        ),
    );
    write_file(
        &dir,
        "bible/types/character.yaml",
        "name: キャラクター\nbuiltin: character\nfields:\n  - { key: name, label: 名前, type: text }\n",
    );
    write_file(
        &dir,
        "bible/types/foreshadow.yaml",
        concat!(
            "name: 伏線\n",
            "fields:\n",
            "  - { key: name, label: 名前, type: text }\n",
            "  - { key: setup, label: 仕込み, type: list<ref<scene>> }\n",
            "  - { key: payoff, label: 回収, type: ref<scene> }\n",
            "  - { key: hint, label: 仕込む内容, type: longtext }\n",
            "  - { key: truth, label: 明かすこと, type: longtext }\n",
            "  - { key: related, label: 関わる人物, type: list<ref<character>> }\n",
        ),
    );
    write_file(
        &dir,
        "bible/entries/character/akari.md",
        "---\nid: akari\nname: 灯\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/character/tsumugi.md",
        "---\nid: tsumugi\nname: 紬\n---\n",
    );
    // 登場ゼロの登録キャラもマトリクス行に出ることを確認する。
    write_file(
        &dir,
        "bible/entries/character/silent.md",
        "---\nid: silent\nname: 影人\n---\n",
    );

    // 伏線 6 パターン：正常（バイパス可能）、未回収、仕込みなし、逆転、壊れた参照、空。
    write_file(
        &dir,
        "bible/entries/foreshadow/key.md",
        "---\nid: key\nname: 古い鍵\nsetup: [s011]\npayoff: s020\nhint: 鍵を検出する\ntruth: 屋上を開ける\nrelated: [akari]\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/foreshadow/unpaid.md",
        "---\nid: unpaid\nname: 謎のメモ\nsetup: [s010]\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/foreshadow/nosetup.md",
        "---\nid: nosetup\nname: 突然の回収\npayoff: s020\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/foreshadow/reversed.md",
        "---\nid: reversed\nname: 逆転伏線\nsetup: [s020]\npayoff: s010\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/foreshadow/broken.md",
        "---\nid: broken\nname: 欠損伏線\nsetup: [s010]\npayoff: s999\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/foreshadow/empty.md",
        "---\nid: empty\nname: 未配置伏線\n---\n",
    );

    write_file(
        &dir,
        "story/ch01.scn",
        concat!(
            "# 第1章 出会い\n",
            "## 導入 #s010\n",
            "---\n",
            "route: 共通\n",
            "---\n",
            "@立ち絵 akari 笑顔\n",
            "@立ち絵 zebra 通常\n",
            "@立ち絵 apple 通常\n",
            "灯「おはよう」\n",
            "@設定 akari.好感度 += 2\n",
            "@選択\n",
            "- 鍵を探す -> s011\n",
            "- そのまま屋上へ -> s020\n",
            "@end\n",
            "\n",
            "## 鍵発見 #s011\n",
            "---\n",
            "route: 灯\n",
            "---\n",
            "@設定 flag.鍵入手 = true\n",
            "@設定 akari.好感度 += 3\n",
            "灯「見つけた！」\n",
            "-> s020\n",
        ),
    );
    write_file(
        &dir,
        "story/ch02.scn",
        concat!(
            "# 第2章 決着\n",
            "## 屋上 #s020\n",
            "---\n",
            "route: 灯\n",
            "---\n",
            "@立ち絵 tsumugi 通常\n",
            "紬「来たね」\n",
            "@if akari.好感度 >= 5 and flag.鍵入手\n",
            "  灯「ありがとう」\n",
            "  @エンディング good_end\n",
            "@else\n",
            "  @エンディング bad_end\n",
            "@end\n",
        ),
    );

    let project = load_project(&dir).unwrap();
    let (ir, chapters) = analyze_with_chapters(&project);
    let overview = build_overview(&project, &ir, &chapters, Some(&dir));

    // 章一覧とルート一覧。
    assert_eq!(overview.chapters.len(), 2);
    assert_eq!(overview.chapters[0].title.as_deref(), Some("第1章 出会い"));
    assert_eq!(overview.chapters[0].dialogue_lines, 2);
    assert_eq!(overview.chapters[1].dialogue_lines, 2);
    assert_eq!(overview.routes, vec!["共通", "灯"]);

    // 未登録登場人物は辞書順ではなく初出順（zebra → apple）。
    let unregs: Vec<&str> = overview
        .appearances
        .characters
        .iter()
        .filter(|c| !c.registered)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(unregs, vec!["zebra", "apple"]);

    // 伏線タイムラインの状態とバイパス検知。
    assert!(overview.foreshadows.complete);
    let fs_by_id = |id: &str| {
        overview
            .foreshadows
            .items
            .iter()
            .find(|f| f.id == id)
            .unwrap()
    };
    let key = fs_by_id("key");
    assert_eq!(key.status, ForeshadowStatus::Resolved);
    assert_eq!(key.span_scenes, Some(1));
    assert!(key.bypassable);
    assert_eq!(
        key.bypass_example.as_deref(),
        Some(&["そのまま屋上へ".to_owned()][..])
    );
    assert_eq!(fs_by_id("unpaid").status, ForeshadowStatus::Unpaid);
    assert_eq!(fs_by_id("nosetup").status, ForeshadowStatus::NoSetup);
    assert_eq!(fs_by_id("reversed").status, ForeshadowStatus::OutOfOrder);
    assert_eq!(fs_by_id("broken").status, ForeshadowStatus::BrokenRef);
    assert_eq!(fs_by_id("empty").status, ForeshadowStatus::Empty);

    // 変数推移（エンディング2件＋ルート2件の全4トラックを厳密検証）。
    assert!(overview.variables.complete);
    let ids: Vec<&str> = overview
        .variables
        .tracks
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec![
            "ending:good_end",
            "ending:bad_end",
            "route:共通",
            "route:灯"
        ]
    );

    let good = overview
        .variables
        .tracks
        .iter()
        .find(|t| t.id == "ending:good_end")
        .unwrap();
    assert_eq!(good.kind, TrackKind::Ending);
    assert!(good.reached);
    assert!(good.label.contains("ハッピーエンド"));
    assert_eq!(good.final_values.get("akari.好感度"), Some(&Value::Int(5)));
    assert_eq!(
        good.final_values.get("flag.鍵入手"),
        Some(&Value::Bool(true))
    );
    assert_eq!(good.changes.len(), 3);

    // ルート「共通」は s010 で止まり、ルート「灯」の変更（flag.鍵入手・+3）を混ぜない。
    let common_route = overview
        .variables
        .tracks
        .iter()
        .find(|t| t.id == "route:共通")
        .unwrap();
    assert_eq!(common_route.kind, TrackKind::Route);
    assert!(common_route.reached);
    assert_eq!(
        common_route
            .scenes
            .iter()
            .map(|s| s.scene_id.as_str())
            .collect::<Vec<_>>(),
        vec!["s010"]
    );
    assert_eq!(
        common_route.final_values.get("akari.好感度"),
        Some(&Value::Int(2))
    );
    assert_eq!(
        common_route.final_values.get("flag.鍵入手"),
        Some(&Value::Bool(false))
    );

    // ルート「灯」は s020 のエンディングまで到達して akari.好感度 = 5 になる。
    let akari_route = overview
        .variables
        .tracks
        .iter()
        .find(|t| t.id == "route:灯")
        .unwrap();
    assert!(akari_route.reached);
    assert_eq!(
        akari_route.final_values.get("akari.好感度"),
        Some(&Value::Int(5))
    );

    let _ = fs::remove_dir_all(&dir);
}

/// 回帰テスト（H1/H2）：
/// 1) ルート A から直ジャンプでルート B へ移るとき、ルート A のトラックがルート B のシーン・変数を漏らさない。
/// 2) ルート最終シーン内の `@選択` の後に同シーン内で `@設定` と `@エンディング` が続く場合も取りこぼさない。
#[test]
fn route_tracks_respect_boundaries_and_in_scene_choices() {
    let dir = temp_dir("route-boundary");
    write_file(
        &dir,
        "project.toml",
        "format_version = 0\nstart_scene = \"s1\"\n",
    );
    write_file(
        &dir,
        "variables.yaml",
        "flag.x:\n  type: int\n  default: 0\n",
    );
    write_file(
        &dir,
        "story/ch01.scn",
        concat!(
            "## ルートA導入 #s1\n",
            "---\n",
            "route: A\n",
            "---\n",
            "@設定 flag.x = 1\n",
            "-> s2\n",
            "\n",
            "## ルートB終点 #s2\n",
            "---\n",
            "route: B\n",
            "---\n",
            "@選択\n",
            "- 進む\n",
            "  @設定 flag.x = 10\n",
            "  @エンディング end_b\n",
            "- 留まる\n",
            "  @設定 flag.x = 20\n",
            "  @エンディング end_b2\n",
            "@end\n",
        ),
    );
    let project = load_project(&dir).unwrap();
    let (ir, chapters) = analyze_with_chapters(&project);
    let overview = build_overview(&project, &ir, &chapters, None);

    let route_a = overview
        .variables
        .tracks
        .iter()
        .find(|t| t.id == "route:A")
        .unwrap();
    assert!(route_a.reached);
    assert_eq!(
        route_a
            .scenes
            .iter()
            .map(|s| s.scene_id.as_str())
            .collect::<Vec<_>>(),
        vec!["s1"]
    );
    assert_eq!(route_a.final_values.get("flag.x"), Some(&Value::Int(1)));

    let route_b = overview
        .variables
        .tracks
        .iter()
        .find(|t| t.id == "route:B")
        .unwrap();
    assert!(route_b.reached);
    assert_eq!(route_b.choices, vec!["進む"]);
    assert_eq!(route_b.final_values.get("flag.x"), Some(&Value::Int(10)));

    let _ = fs::remove_dir_all(&dir);
}

/// 回帰テスト（M2）：`@呼出` → `@戻る` の後に呼び出し元で実行した `@設定` の `scene_step` が呼び出し元を指す。
#[test]
fn call_return_attributes_post_return_assignment_to_caller() {
    let dir = temp_dir("call-return");
    write_file(
        &dir,
        "project.toml",
        "format_version = 0\nstart_scene = \"s1\"\n",
    );
    write_file(
        &dir,
        "variables.yaml",
        "flag.x:\n  type: int\n  default: 0\n",
    );
    write_file(
        &dir,
        "story/ch01.scn",
        concat!(
            "## 呼び出し元 #s1\n",
            "@設定 flag.x = 1\n",
            "@呼出 s2\n",
            "@設定 flag.x += 4\n",
            "@エンディング done\n",
            "\n",
            "## サブルーチン #s2\n",
            "@設定 flag.x = 3\n",
            "@戻る\n",
        ),
    );
    let project = load_project(&dir).unwrap();
    let (ir, chapters) = analyze_with_chapters(&project);
    let overview = build_overview(&project, &ir, &chapters, None);

    let track = overview
        .variables
        .tracks
        .iter()
        .find(|t| t.id == "ending:done")
        .unwrap();
    assert_eq!(
        track
            .scenes
            .iter()
            .map(|s| s.scene_id.as_str())
            .collect::<Vec<_>>(),
        vec!["s1", "s2", "s1"]
    );
    assert_eq!(track.changes.len(), 3);
    assert_eq!(track.changes[1].scene_id, "s2");
    assert_eq!(track.scenes[track.changes[1].scene_step].scene_id, "s2");
    assert_eq!(track.changes[2].scene_id, "s1");
    assert_eq!(track.scenes[track.changes[2].scene_step].scene_id, "s1");
    assert_eq!(track.changes[2].after, Value::Int(7));

    let _ = fs::remove_dir_all(&dir);
}

/// 回帰テスト（M4/M9）：周回時の非永続変数リセットが `replay_resets` へ記録され、重複シーン ID でも
/// `total_scenes` と先勝ち解決が破綻しない。
#[test]
fn replay_resets_and_duplicate_scene_ids_are_consistent() {
    let dir = temp_dir("replay-dup");
    write_file(
        &dir,
        "project.toml",
        "format_version = 0\nstart_scene = \"s1\"\n",
    );
    write_file(
        &dir,
        "variables.yaml",
        concat!(
            "flag.temp:\n",
            "  type: int\n",
            "  default: 0\n",
            "  scope: save\n",
            "flag.loop:\n",
            "  type: bool\n",
            "  default: false\n",
            "  scope: persistent\n",
        ),
    );
    write_file(
        &dir,
        "story/ch01.scn",
        concat!(
            "## 始まり #s1\n",
            "---\n",
            "route: 共通\n",
            "---\n",
            "@if flag.loop\n",
            "  @エンディング true_end\n",
            "@else\n",
            "  @設定 flag.temp = 9\n",
            "  @設定 flag.loop = true\n",
            "  @エンディング lap1_end\n",
            "@end\n",
        ),
    );
    write_file(
        &dir,
        "story/ch02.scn",
        "## 重複シーン #s1\n---\nroute: 別ルート\n---\n## 末尾 #s2\n@エンディング never\n",
    );

    let project = load_project(&dir).unwrap();
    let (ir, chapters) = analyze_with_chapters(&project);
    let overview = build_overview(&project, &ir, &chapters, None);

    // 重複シーン ID があっても total_scenes は ir.scenes.len() と一致する。
    assert_eq!(overview.foreshadows.total_scenes, ir.scenes.len());

    // 2周目エンディングで非永続変数 flag.temp が 0 へ戻る replay_reset が記録され、
    // 変化のファイルは先勝ち（story/ch01.scn）に一致する。
    let true_end = overview
        .variables
        .tracks
        .iter()
        .find(|t| t.id == "ending:true_end")
        .unwrap();
    assert!(true_end.reached);
    assert_eq!(true_end.replay_resets.len(), 1);
    assert_eq!(
        true_end.replay_resets[0].values.get("flag.temp"),
        Some(&Value::Int(0))
    );
    assert_eq!(
        true_end.replay_resets[0].values.get("flag.loop"),
        Some(&Value::Bool(true))
    );
    assert_eq!(true_end.final_values.get("flag.temp"), Some(&Value::Int(0)));
    assert_eq!(true_end.changes[0].file, "story/ch01.scn");

    let _ = fs::remove_dir_all(&dir);
}

/// 実サンプル作品（houkago / amayadori）で俯瞰データが破綻なく生成でき、`houkago` の `route:共通` が
/// `紬` ルートのシーンを混入しないことを確認する。
#[test]
fn overview_runs_on_samples() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    for sample in ["samples/houkago", "samples/amayadori"] {
        let root = manifest.join("../..").join(sample);
        let project = load_project(&root).unwrap();
        let (ir, chapters) = analyze_with_chapters(&project);
        let overview = build_overview(&project, &ir, &chapters, Some(&root));
        assert!(!overview.chapters.is_empty());
        assert!(!overview.appearances.characters.is_empty());
        assert!(overview.variables.complete);
        assert!(overview.foreshadows.complete);
        assert!(!overview.variables.tracks.is_empty());
        if sample.ends_with("houkago") {
            let common = overview
                .variables
                .tracks
                .iter()
                .find(|t| t.id == "route:共通")
                .unwrap();
            assert!(common.reached);
            assert!(
                common
                    .scenes
                    .iter()
                    .all(|s| s.route.as_deref() == Some("共通"))
            );
        }
    }
}
