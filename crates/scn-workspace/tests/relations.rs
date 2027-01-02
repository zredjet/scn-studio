//! キャラクター相関図（`relations`、T5-14、D100）のテストと `/tri-review` 回帰テスト。

use std::fs;
use std::path::{Path, PathBuf};

use scn_lang::analyze;
use scn_lang::check::check;
use scn_lang::index::build_index;
use scn_lang::load_project;
use scn_lang::relations::{RelationEdgeKind, build_relation_graph};
use scn_workspace::workspace::Workspace;

/// 最小の正当な PNG ヘッダ（マジックバイト検証を通す）。
const VALID_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("scn-core-relations-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_file(root: &Path, rel: &str, content: impl AsRef<[u8]>) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

/// `relationship`・`ref<character>` 参照・同一シーン共演・ポートレートマジックバイト検証・登場シーン一覧を確認する。
#[test]
fn relations_extracts_all_edge_kinds_and_portraits() {
    let dir = temp_dir("full");
    write_file(&dir, "project.toml", "format_version = 0\n");
    write_file(
        &dir,
        "bible/types/character.yaml",
        concat!(
            "name: キャラクター\n",
            "builtin: character\n",
            "fields:\n",
            "  - { key: name, label: 名前, type: text }\n",
            "  - { key: role, label: 立場, type: text }\n",
            "  - { key: mentor, label: 師匠, type: ref<character> }\n",
        ),
    );
    write_file(
        &dir,
        "bible/types/relationship.yaml",
        concat!(
            "name: 関係\n",
            "fields:\n",
            "  - { key: from, label: 人物, type: ref<character> }\n",
            "  - { key: to, label: 相手, type: ref<character> }\n",
            "  - { key: kind, label: 関係の種類, type: select, options: [幼なじみ, 師弟, ライバル] }\n",
            "  - { key: from_view, label: 人物から見た相手, type: longtext }\n",
            "  - { key: to_view, label: 相手から見た人物, type: longtext }\n",
            "  - { key: scenes, label: 大事なシーン, type: list<ref<scene>> }\n",
        ),
    );
    // リスト型端点を持つ型は関係型として誤検出されないことを確認する（M6 回帰）。
    write_file(
        &dir,
        "bible/types/mail.yaml",
        concat!(
            "name: 手紙\n",
            "fields:\n",
            "  - { key: from, label: 差出人, type: ref<character> }\n",
            "  - { key: to, label: 宛先, type: list<ref<character>> }\n",
        ),
    );
    write_file(
        &dir,
        "bible/entries/mail/m1.md",
        "---\nid: m1\nfrom: akari\nto: [tsumugi]\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/character/akari.md",
        "---\nid: akari\nname: 灯\nrole: 放送部員\nmentor: tsumugi\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/character/tsumugi.md",
        "---\nid: tsumugi\nname: 紬\nrole: 部長\nmentor: ghost\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/relationship/akari_tsumugi.md",
        concat!(
            "---\n",
            "id: akari_tsumugi\n",
            "from: akari\n",
            "to: tsumugi\n",
            "kind: 幼なじみ\n",
            "from_view: 頼りになる先輩\n",
            "to_view: 放っておけない後輩\n",
            "scenes: [s010, s999]\n",
            "---\n",
        ),
    );
    // 自己ループ関係。
    write_file(
        &dir,
        "bible/entries/relationship/akari_self.md",
        "---\nid: akari_self\nfrom: akari\nto: akari\nkind: ライバル\n---\n",
    );
    // 存在しない相手を指す壊れた関係エントリは警告と existing_relationship_ids に積まれる。
    write_file(
        &dir,
        "bible/entries/relationship/broken.md",
        "---\nid: broken\nfrom: akari\nto: ghost\nkind: ライバル\n---\n",
    );
    // 正当な PNG ヘッダは許可、偽装 SVG（.png に <svg/>）は拒否される（M8 回帰）。
    write_file(&dir, "assets/chara/akari/normal.png", VALID_PNG);
    write_file(&dir, "assets/chara/tsumugi/fake.png", "<svg/>");
    write_file(
        &dir,
        "assets/catalog.yaml",
        concat!(
            "characters:\n",
            "  akari:\n",
            "    dir: chara/akari\n",
            "    expressions:\n",
            "      通常: normal.png\n",
            "  tsumugi:\n",
            "    dir: chara/tsumugi\n",
            "    expressions:\n",
            "      通常: fake.png\n",
        ),
    );
    write_file(
        &dir,
        "story/ch01.scn",
        concat!(
            "## 放課後 #s010\n",
            "灯「おつかれ」\n",
            "紬「また明日ね」\n",
            "@エンディング end1\n",
        ),
    );

    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let index = build_index(&project, &ir);
    let graph = build_relation_graph(&project, &ir, &index, &dir);

    assert_eq!(graph.relationship_type_id.as_deref(), Some("relationship"));
    assert_eq!(
        graph.relationship_kinds,
        vec!["幼なじみ", "師弟", "ライバル"]
    );
    // 不完全エントリ broken も重複回避用 ID 一覧に含まれる。
    assert!(
        graph
            .existing_relationship_ids
            .contains(&"broken".to_owned())
    );
    assert_eq!(graph.nodes.len(), 2);

    let akari = graph.nodes.iter().find(|n| n.id == "akari").unwrap();
    assert_eq!(akari.role.as_deref(), Some("放送部員"));
    assert!(
        akari
            .portrait
            .as_deref()
            .is_some_and(|p| p.ends_with("normal.png"))
    );
    assert_eq!(akari.relation_count, 2); // akari_tsumugi + akari_self (1回)
    assert_eq!(akari.scene_count, 1);
    assert_eq!(akari.scenes.len(), 1);
    assert_eq!(akari.scenes[0].id, "s010");
    assert_eq!(akari.line_count, 1);

    let tsumugi = graph.nodes.iter().find(|n| n.id == "tsumugi").unwrap();
    // 偽装 PNG（内容が <svg/>）はマジックバイト検査で拒否される。
    assert_eq!(tsumugi.portrait, None);

    // エッジ3種すべて抽出されていること。
    let rel = graph
        .edges
        .iter()
        .find(|e| e.entry_id.as_deref() == Some("akari_tsumugi"))
        .unwrap();
    assert_eq!(rel.kind, RelationEdgeKind::Relationship);
    assert!(rel.bidirectional);
    assert_eq!(rel.scenes.len(), 2);
    assert!(rel.scenes[0].exists);
    assert!(!rel.scenes[1].exists);

    let reference = graph
        .edges
        .iter()
        .find(|e| e.kind == RelationEdgeKind::Reference)
        .unwrap();
    assert_eq!(reference.from, "akari");
    assert_eq!(reference.to, "tsumugi");
    assert_eq!(reference.label, "師匠");

    let co = graph
        .edges
        .iter()
        .find(|e| e.kind == RelationEdgeKind::CoAppearance)
        .unwrap();
    assert_eq!(co.weight, Some(1));
    assert_eq!(co.scenes.len(), 1);

    // broken 関係と tsumugi の未登録 mentor 参照（ghost）の 2 件が警告に出る（mail は誤検出されない）。
    assert_eq!(graph.warnings.len(), 2);
    assert!(graph.warnings.iter().any(|w| w.entry_id == "broken"));
    assert!(graph.warnings.iter().any(|w| w.entry_id == "tsumugi"));
    assert!(!graph.warnings.iter().any(|w| w.entry_id == "m1"));

    let _ = fs::remove_dir_all(&dir);
}

/// 回帰テスト（M7/H1）：カスタムキャラクター型（`builtin: character` = `actor`）の作品で
/// `Workspace::create_relationship` を呼ぶと、`ref<actor>` の関係型とエントリが原子的に作られ W806 が出ない。
#[test]
fn create_relationship_handles_custom_character_type_atomically() {
    let dir = temp_dir("custom-char");
    write_file(&dir, "project.toml", "format_version = 0\n");
    write_file(
        &dir,
        "bible/types/actor.yaml",
        "name: 登場人物\nbuiltin: character\nfields:\n  - { key: name, label: 名前, type: text }\n",
    );
    write_file(
        &dir,
        "bible/entries/actor/a.md",
        "---\nid: a\nname: アリス\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/actor/b.md",
        "---\nid: b\nname: ボブ\n---\n",
    );
    write_file(
        &dir,
        "story/ch01.scn",
        "## 導入 #s1\nアリス「こんにちは」\n@エンディング e1\n",
    );

    let mut ws = Workspace::open(&dir).unwrap();
    // 存在しない相手なら型ファイルすら作られず拒否される。
    assert!(
        ws.create_relationship("bad", "a", "ghost", "友人", None, None)
            .is_err()
    );
    assert!(!dir.join("bible/types/relationship.yaml").exists());

    // 正常作成：型とエントリが一括作成され、ref<actor> になっているため W806 ゼロ。
    let path = ws
        .create_relationship("a_b", "a", "b", "親友", Some("信頼"), Some("相棒"))
        .unwrap();
    assert_eq!(path, "bible/entries/relationship/a_b.md");
    assert!(dir.join("bible/types/relationship.yaml").exists());
    ws.reload_settings().unwrap();

    let project = ws.project();
    let ir = analyze(project);
    let index = build_index(project, &ir);
    let diags = check(project, &ir, &index);
    assert!(
        !diags.iter().any(|d| d.code == "W806"),
        "unexpected W806: {diags:?}"
    );
    let graph = build_relation_graph(project, &ir, &index, &dir);
    assert_eq!(graph.relationship_type_id.as_deref(), Some("relationship"));
    assert_eq!(
        graph
            .edges
            .iter()
            .filter(|e| e.kind == RelationEdgeKind::Relationship)
            .count(),
        1
    );

    let _ = fs::remove_dir_all(&dir);
}

/// 回帰テスト（M9）：別ファイルで重複するシーン ID `#s1` に別々のキャラがいても偽の共演エッジを作らない。
#[test]
fn duplicate_scene_ids_do_not_fabricate_co_appearance() {
    let dir = temp_dir("dup-co");
    write_file(&dir, "project.toml", "format_version = 0\n");
    write_file(
        &dir,
        "bible/types/character.yaml",
        "name: キャラクター\nbuiltin: character\nfields:\n  - { key: name, label: 名前, type: text }\n",
    );
    write_file(
        &dir,
        "bible/entries/character/a.md",
        "---\nid: a\nname: 灯\n---\n",
    );
    write_file(
        &dir,
        "bible/entries/character/b.md",
        "---\nid: b\nname: 紬\n---\n",
    );
    write_file(&dir, "story/ch01.scn", "## 朝 #s1\n灯「おはよう」\n");
    write_file(&dir, "story/ch02.scn", "## 夜 #s1\n紬「おやすみ」\n");

    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let index = build_index(&project, &ir);
    let graph = build_relation_graph(&project, &ir, &index, &dir);
    assert!(
        !graph
            .edges
            .iter()
            .any(|e| e.kind == RelationEdgeKind::CoAppearance)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// 実サンプル作品（houkago / amayadori）で相関図が破綻なく導出できることを確認する。
#[test]
fn relations_runs_on_samples() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    for sample in ["samples/houkago", "samples/amayadori"] {
        let root = manifest.join("../..").join(sample);
        let project = load_project(&root).unwrap();
        let ir = analyze(&project);
        let index = build_index(&project, &ir);
        let graph = build_relation_graph(&project, &ir, &index, &root);
        assert!(!graph.nodes.is_empty());
        assert!(!graph.relationship_kinds.is_empty());
    }
}
