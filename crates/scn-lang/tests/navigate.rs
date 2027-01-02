//! 言語サーバーのためのコアの言語サービス（T3-15）：定義へ移動・参照・ホバー（`navigate`）と補完（`complete`）。
//! 入力は houkago のサンプル。位置は本文の中の文字列から探す。

use std::path::{Path, PathBuf};

use scn_lang::complete::{
    CompleteOptions, CompletionAction, CompletionKind, complete_at, complete_line,
    suggest_scene_ids, utf8_to_utf16, utf16_to_utf8,
};
use scn_lang::navigate::{
    DefinitionTarget, HoverKind, Place, definition, definition_target_in_source, hover,
    hover_info_in_source, references,
};
use scn_lang::{Ir, Project, Span, analyze, load_project};

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(name)
}

const CHAPTER: &str = "story/chapter01.scn";

fn houkago() -> (Project, Ir) {
    let project = load_project(&sample("houkago")).unwrap();
    let ir = analyze(&project);
    (project, ir)
}

fn text<'p>(project: &'p Project, file: &str) -> &'p str {
    &project.files.iter().find(|f| f.path == file).unwrap().text
}

/// `needle` の始まり（`skip` 文字目から）のバイト位置。
fn at(project: &Project, needle: &str, skip: usize) -> usize {
    let source = text(project, CHAPTER);
    let start = source
        .find(needle)
        .unwrap_or_else(|| panic!("{needle} が無い"));
    start + needle.chars().take(skip).map(char::len_utf8).sum::<usize>()
}

fn slice<'p>(project: &'p Project, place: &Place) -> &'p str {
    text(project, &place.file)
        .get(place.span.start..place.span.end)
        .unwrap()
}

#[test]
fn definitions() {
    let (project, ir) = houkago();
    // ジャンプの行き先から、シーンの見出しへ。
    let def = definition(&project, &ir, CHAPTER, at(&project, "-> s013a", 4)).unwrap();
    assert_eq!(def.file, "story/chapter01.scn");
    assert!(
        slice(&project, &def).starts_with("## 打ち明ける #s013a"),
        "{def:?}"
    );
    // 話者から、設定DBのエントリの name の項目へ。
    let def = definition(&project, &ir, CHAPTER, at(&project, "灯「やっと来た", 0)).unwrap();
    assert_eq!(def.file, "bible/entries/character/akari.md");
    // 変数（名前空間がキャラクター）から、variables.yaml の宣言へ。
    let def = definition(&project, &ir, CHAPTER, at(&project, "灯.好感度 >= 3", 3)).unwrap();
    assert_eq!(def.file, "variables.yaml");
    let variables = std::fs::read_to_string(sample("houkago").join("variables.yaml")).unwrap();
    assert!(
        variables
            .get(def.span.start..def.span.end)
            .is_some_and(|k| k.contains("好感度")),
        "{def:?}"
    );
    // 変数の名前空間のところは、キャラクター。
    let def = definition(&project, &ir, CHAPTER, at(&project, "灯.好感度 >= 3", 0)).unwrap();
    assert_eq!(def.file, "bible/entries/character/akari.md");
    // 地の文の中は何も無い。
    assert!(definition(&project, &ir, CHAPTER, at(&project, "坂道の途中", 1)).is_none());
}

#[test]
fn reference_lists() {
    let (project, ir) = houkago();
    let with = references(&project, &ir, CHAPTER, at(&project, "-> s012", 3), true);
    let texts: Vec<&str> = with.iter().map(|p| slice(&project, p)).collect();
    assert!(texts.iter().all(|t| *t == "s012"), "{texts:?}");
    assert!(with.len() >= 2, "見出しとジャンプ：{with:?}");
    // 定義を含めないときは、見出しのIDを除く。
    let without = references(&project, &ir, CHAPTER, at(&project, "-> s012", 3), false);
    assert_eq!(without.len(), with.len() - 1);
    // キャラクター：話者・立ち絵・変数の名前空間（書き方によらない）。定義を含めるとエントリが先頭。
    let refs = references(
        &project,
        &ir,
        CHAPTER,
        at(&project, "灯「やっと来た", 0),
        true,
    );
    assert_eq!(
        refs.first().map(|p| p.file.as_str()),
        Some("bible/entries/character/akari.md")
    );
    let rest: Vec<&str> = refs.iter().skip(1).map(|p| slice(&project, p)).collect();
    assert!(rest.iter().all(|t| *t == "灯"), "{rest:?}");
    assert!(rest.len() >= 5, "{rest:?}");
    // 変数：書いた変数全体。
    let refs = references(
        &project,
        &ir,
        CHAPTER,
        at(&project, "灯.好感度 += 2", 3),
        false,
    );
    let texts: Vec<&str> = refs.iter().map(|p| slice(&project, p)).collect();
    assert!(texts.contains(&"灯.好感度"), "{texts:?}");
}

#[test]
fn hovers() {
    let (project, ir) = houkago();
    let (text, span) = hover(&project, &ir, CHAPTER, at(&project, "-> s012", 4)).unwrap();
    assert!(text.starts_with("**放課後の屋上** `#s012`"), "{text}");
    assert!(text.contains("灯が転校を打ち明けかける"), "{text}");
    assert_eq!(
        slice(
            &project,
            &Place {
                file: CHAPTER.to_owned(),
                span
            }
        ),
        "s012"
    );
    let (text, _) = hover(&project, &ir, CHAPTER, at(&project, "灯「やっと来た", 0)).unwrap();
    assert!(text.starts_with("**灯** `akari`"), "{text}");
    let (text, _) = hover(&project, &ir, CHAPTER, at(&project, "勇気 += 1", 0)).unwrap();
    assert!(text.starts_with("**flag.勇気**"), "{text}");
    assert!(text.contains("型：int"), "{text}");
}

/// 本文の `line` の行末に `typed` を足したものとして補完する（カーソルは足した文字の後ろ）。
fn complete(project: &Project, ir: &Ir, typed: &str) -> Vec<(String, String, Option<usize>)> {
    let mut source = text(project, CHAPTER).to_owned();
    if !source.ends_with('\n') {
        source.push('\n');
    }
    source.push_str(typed);
    let offset = source.len();
    complete_at(project, ir, &source, offset)
        .into_iter()
        .map(|c| {
            assert_eq!(c.span.end, offset);
            (c.label, c.insert, c.cursor)
        })
        .collect()
}

fn labels(items: &[(String, String, Option<usize>)]) -> Vec<&str> {
    items.iter().map(|(l, _, _)| l.as_str()).collect()
}

#[test]
fn completions() {
    let (project, ir) = houkago();
    let items = complete(&project, &ir, "@背");
    assert_eq!(labels(&items), ["@背景"]);
    assert_eq!(items[0].1, "@背景 ");
    // 全角の ＠ も受ける。英語名でも引ける。
    assert_eq!(labels(&complete(&project, &ir, "＠bg")), ["@背景", "@BGM"]);
    let bgs = complete(&project, &ir, "@背景 屋");
    assert!(labels(&bgs).iter().all(|l| l.starts_with('屋')), "{bgs:?}");
    assert!(!bgs.is_empty());
    let exprs = complete(&project, &ir, "@立ち絵 灯 ");
    assert!(labels(&exprs).contains(&"笑顔"), "{exprs:?}");
    let positions = complete(&project, &ir, "@立ち絵 灯 笑顔　");
    assert_eq!(labels(&positions), ["左", "中", "右"]);
    let scenes = complete(&project, &ir, "-> s01");
    assert!(labels(&scenes).contains(&"s013a"), "{scenes:?}");
    assert!(labels(&scenes).iter().all(|l| l.starts_with("s01")));
    let vars = complete(&project, &ir, "@if 灯.好");
    assert_eq!(labels(&vars), ["灯.好感度"]);
    let ses = complete(&project, &ir, "風が{se ");
    assert!(labels(&ses).contains(&"風"), "{ses:?}");
    let ids = complete(&project, &ir, "## 新しい場面 #");
    assert!(!ids.is_empty());
    // 題名の無い見出し（`## ` の空白の後ろの `#`）では出さない（アプリと同じ）。
    assert!(complete(&project, &ir, "## #s0").is_empty());
    // `{se ` の後ろの全角の空白で止める。
    assert!(complete(&project, &ir, "{se 風　").is_empty());
    // 行頭のキャラ名：`名前「」`、カーソルは括弧の中。1文字の前方一致では出さない。
    let speaker = complete(&project, &ir, "灯");
    assert_eq!(
        speaker,
        [("灯".to_owned(), "灯「」".to_owned(), Some("灯「".len()))]
    );
    assert!(complete(&project, &ir, "あ").is_empty());
    assert_eq!(
        labels(&complete(&project, &ir, "あか")),
        ["灯"],
        "呼び名の前方一致"
    );
    let kinds: Vec<CompletionKind> = complete_at(&project, &ir, "@", 1)
        .into_iter()
        .map(|c| c.kind)
        .collect();
    assert!(kinds.iter().all(|k| *k == CompletionKind::Directive));
}

/// カーソルの直前が `\r` のときは、後ろに `\n` が続くかによらず候補を出さない。
#[test]
fn no_completions_right_after_cr() {
    let (project, ir) = houkago();
    for (source, offset) in [
        ("@\ra", 2),           // 単独の `\r`
        ("@\r", 2),            // 本文の終わりの `\r`
        ("@\r\ra", 3),         // 続けて2つ
        ("@if 灯\ra", 8),      // 引数の途中
        ("@\r\n", 2),          // `\r\n` の途中
        ("@背景\r\n@\ra", 11), // 2行目以降
    ] {
        assert_eq!(source.as_bytes()[offset - 1], b'\r', "{source:?}");
        let items = complete_at(&project, &ir, source, offset);
        assert!(items.is_empty(), "{source:?} の {offset}：{items:?}");
    }
    // 行単位の入口（アプリのエディタの IPC）も同じ。
    assert!(complete_line(&project, &[], "@\r", "a", 0, CompleteOptions::default()).is_empty());

    // `\r` の前と、`\r\n` の次の行では、これまでどおり出す。
    for (source, offset) in [("@\ra", 1), ("@\r\n", 1), ("@\r\n@", 4)] {
        let items = complete_at(&project, &ir, source, offset);
        assert!(!items.is_empty(), "{source:?} の {offset}");
        assert!(
            items
                .iter()
                .all(|c| c.span == Span::new(offset - 1, offset)),
            "{source:?} の {offset}：{items:?}"
        );
    }
}

#[test]
fn scene_id_suggestions() {
    let used = ["s010", "s011", "s012", "s013a"].into_iter().collect();
    assert_eq!(suggest_scene_ids(&used, Some("s011")), ["s013"]);
    assert_eq!(suggest_scene_ids(&used, None), ["s013"]);
    assert_eq!(suggest_scene_ids(&used, Some("a7")), ["a8", "s013"]);
}

#[test]
fn complete_line_create_stub_and_utf16_offsets() {
    let (project, ir) = houkago();
    let scenes: Vec<(&str, &str)> = ir
        .scenes
        .iter()
        .map(|s| (s.id.as_str(), s.title.as_str()))
        .collect();
    // LSP 既定（allow_create_stub = false）では無いシーンIDにスタブ候補を出さない。
    let lsp_missing = complete_line(
        &project,
        &scenes,
        "-> s999",
        "",
        0,
        CompleteOptions {
            allow_create_stub: false,
        },
    );
    assert!(lsp_missing.is_empty());
    // アプリ（allow_create_stub = true）では章末尾スタブ作成候補を出す。
    let app_missing = complete_line(
        &project,
        &scenes,
        "-> s999",
        "",
        0,
        CompleteOptions {
            allow_create_stub: true,
        },
    );
    assert_eq!(app_missing.len(), 1);
    assert_eq!(app_missing[0].label, "s999");
    assert_eq!(
        app_missing[0].action,
        CompletionAction::CreateStub {
            scene_id: "s999".to_owned()
        }
    );
    // 既存シーンIDに前方一致する途中入力ではスタブ作成候補を出さない。
    let partial = complete_line(
        &project,
        &scenes,
        "-> s01",
        "",
        0,
        CompleteOptions {
            allow_create_stub: true,
        },
    );
    assert!(partial.iter().all(|c| c.action == CompletionAction::Insert));
    // UTF-8 ↔ UTF-16 変換（日本語＋サロゲートペア絵文字を含む行）。
    let sample_line = "🌸灯「テスト」";
    let byte_after_akari = "🌸灯".len();
    assert_eq!(utf8_to_utf16(sample_line, byte_after_akari), 3);
    assert_eq!(utf16_to_utf8(sample_line, 3), byte_after_akari);
}

#[test]
fn definition_target_covers_scene_entry_variable_and_unresolved() {
    let (project, ir) = houkago();
    let source = text(&project, CHAPTER);
    // シーン参照
    let target =
        definition_target_in_source(&project, &ir, source, at(&project, "-> s013a", 4)).unwrap();
    assert!(matches!(
        target,
        DefinitionTarget::Scene { ref id, .. } if id == "s013a"
    ));
    // 話者（キャラクター）
    let target =
        definition_target_in_source(&project, &ir, source, at(&project, "灯「やっと来た", 0))
            .unwrap();
    assert!(matches!(
        target,
        DefinitionTarget::Entry { ref id, ref path, .. }
            if id == "akari" && path == "bible/entries/character/akari.md"
    ));
    // @立ち絵 のキャラクター引数（T5-02 でアプリ側も対応）
    let target =
        definition_target_in_source(&project, &ir, source, at(&project, "@立ち絵 灯 ", 5)).unwrap();
    assert!(matches!(
        target,
        DefinitionTarget::Entry { ref id, .. } if id == "akari"
    ));
    // 宣言済み変数
    let target =
        definition_target_in_source(&project, &ir, source, at(&project, "灯.好感度 >= 3", 3))
            .unwrap();
    assert!(matches!(
        target,
        DefinitionTarget::Variable { ref key, declared: true, .. } if key == "akari.好感度"
    ));
    // 未保存バッファ上の未宣言変数・存在しないシーン・未登録キャラ
    let draft = "## テスト #s_tmp\n@設定 未知フラグ = 1\n未登録「こんにちは」\n-> s_missing\n";
    let var_off = draft.find("未知フラグ").unwrap();
    assert!(matches!(
        definition_target_in_source(&project, &ir, draft, var_off),
        Some(DefinitionTarget::Variable {
            ref key,
            declared: false,
            ..
        }) if key == "flag.未知フラグ"
    ));
    let char_off = draft.find("未登録").unwrap();
    assert!(matches!(
        definition_target_in_source(&project, &ir, draft, char_off),
        Some(DefinitionTarget::Unresolved { ref symbol, .. }) if symbol == "未登録"
    ));
    let miss_off = draft.find("s_missing").unwrap();
    assert!(matches!(
        definition_target_in_source(&project, &ir, draft, miss_off),
        Some(DefinitionTarget::Unresolved { ref symbol, .. }) if symbol == "s_missing"
    ));
    // キャラクター以外の設定DBエントリ（伏線「髪留め」）も F12 で設定DBへ移動できる（D097）。
    let ch2 = text(&project, "story/chapter02.scn");
    let hairpin_off = ch2.find("髪留め").unwrap();
    assert!(matches!(
        definition_target_in_source(&project, &ir, ch2, hairpin_off),
        Some(DefinitionTarget::Entry { ref type_id, ref id, ref path, .. })
            if type_id == "foreshadow" && id == "hairpin" && path == "bible/entries/foreshadow/hairpin.md"
    ));
}

#[test]
fn complete_and_navigate_regression_edge_cases() {
    use scn_lang::complete::suggest_scene_ids;
    use std::collections::BTreeSet;

    let (mut project, ir) = houkago();
    let scenes: Vec<(&str, &str)> = ir
        .scenes
        .iter()
        .map(|s| (s.id.as_str(), s.title.as_str()))
        .collect();

    // 1. 巨大な0埋め幅のシーンIDや u64::MAX でもパニックせず占有IDを返さない。
    let giant = format!("s{}", "0".repeat(70_000));
    let mut used = BTreeSet::new();
    used.insert(giant.as_str());
    let ids = suggest_scene_ids(&used, Some(&giant));
    assert!(ids.iter().all(|id| !used.contains(id.as_str())));

    let max_id = format!("s{}", u64::MAX);
    let mut max_used = BTreeSet::new();
    max_used.insert(max_id.as_str());
    let max_ids = suggest_scene_ids(&max_used, Some(&max_id));
    assert!(max_ids.iter().all(|id| id != &max_id));

    // 2. CRLF（\r\n）の途中への complete_at は空を返し span.end == offset を破らない。
    let crlf = "@end\r\n";
    let mid_crlf = complete_at(&project, &ir, crlf, 5);
    assert!(mid_crlf.is_empty());

    // 3. utf16_to_utf8 はサロゲートペアの途中位置を文字の先頭へ丸める。
    assert_eq!(utf16_to_utf8("🌸灯", 1), 0);
    assert_eq!(utf16_to_utf8("🌸", 1), 0);
    assert_eq!(utf16_to_utf8("🌸灯", 2), "🌸".len());

    // 4. コメント行・未消費の後続語・_anon_ 予約IDでは CreateStub を出さず、全角空白ジャンプは補完できる。
    let opts = CompleteOptions {
        allow_create_stub: true,
    };
    assert!(complete_line(&project, &scenes, "// -> new_scene", "", 0, opts).is_empty());
    assert!(complete_line(&project, &scenes, "-> new_scene", "tail", 0, opts).is_empty());
    assert!(complete_line(&project, &scenes, "-> _anon_test", "", 0, opts).is_empty());
    let fullwidth = complete_line(&project, &scenes, "->　s01", "", 0, opts);
    assert!(fullwidth.iter().any(|c| c.label == "s010"));

    // 5. 曖昧なキャラ呼び名では @立ち絵 差分補完を抑止し、F12 では未登録でなく曖昧メッセージを出す。
    for c in &mut project.characters {
        c.aliases.push("共通呼び名".to_owned());
    }
    let exprs = complete_line(&project, &scenes, "@立ち絵 共通呼び名 ", "", 0, opts);
    assert!(exprs.is_empty());
    let ambig_doc = "## テスト #s_amb\n共通呼び名「やあ」\n";
    let ambig_off = ambig_doc.find("共通呼び名").unwrap();
    let ambig_target = definition_target_in_source(&project, &ir, ambig_doc, ambig_off).unwrap();
    assert!(matches!(
        ambig_target,
        DefinitionTarget::Unresolved { ref message, .. } if message.contains("2人以上")
    ));

    // 6. 生成された無名シーンIDへのジャンプは Unresolved になる（明示 #_anon_... は別扱い）。
    let mut anon_proj = project.clone();
    anon_proj.files[0].text = "## 無名シーン\n-> _anon_chapter01_1\n".to_owned();
    let anon_ir = analyze(&anon_proj);
    let jump_off = anon_proj.files[0].text.find("_anon_chapter01_1").unwrap();
    let anon_target =
        definition_target_in_source(&anon_proj, &anon_ir, &anon_proj.files[0].text, jump_off)
            .unwrap();
    assert!(matches!(
        anon_target,
        DefinitionTarget::Unresolved { ref symbol, .. } if symbol == "_anon_chapter01_1"
    ));
}

#[test]
fn hover_dictionary_covers_characters_entries_scenes_variables_and_unsaved_buffers() {
    let (mut project, ir) = houkago();

    // 1. キャラクター：呼び名・一人称・口調を含む構造化情報。
    let ch = hover_info_in_source(
        &project,
        &ir,
        text(&project, CHAPTER),
        at(&project, "灯「やっと来た", 0),
    )
    .unwrap();
    assert_eq!(ch.kind, HoverKind::Character);
    assert_eq!(ch.badge, "キャラクター");
    assert_eq!(ch.title, "灯");
    assert_eq!(ch.subtitle.as_deref(), Some("akari"));
    assert!(
        ch.facts
            .iter()
            .any(|f| f.contains("一人称：") || f.contains("口調：")),
        "キャラの口調・一人称が入る: {:?}",
        ch.facts
    );

    // 2. シーン：題名・#ID・ルート・要約。
    let sc = hover_info_in_source(
        &project,
        &ir,
        text(&project, CHAPTER),
        at(&project, "-> s012", 4),
    )
    .unwrap();
    assert_eq!(sc.kind, HoverKind::Scene);
    assert_eq!(sc.title, "放課後の屋上");
    assert_eq!(sc.subtitle.as_deref(), Some("#s012"));
    assert!(sc.summary.as_deref().is_some_and(|s| s.contains("転校")));

    // 3. 変数：型・範囲・説明。
    let v = hover_info_in_source(
        &project,
        &ir,
        text(&project, CHAPTER),
        at(&project, "勇気 += 1", 0),
    )
    .unwrap();
    assert_eq!(v.kind, HoverKind::Variable);
    assert_eq!(v.title, "flag.勇気");
    assert!(v.facts.iter().any(|f| f.contains("型：int")));

    // 4. 非キャラ設定DBエントリ（用語の避ける表記・説明）を未保存バッファ（CRLF）でも解決。
    let term_path = "bible/entries/term/test_term.md";
    project.bible.entries.push(scn_lang::project::Entry {
        type_id: "term".to_owned(),
        id: "test_term".to_owned(),
        path: term_path.to_owned(),
        fields: [
            ("name".to_owned(), serde_json::json!("夕焼け時計")),
            ("aliases".to_owned(), serde_json::json!(["赤い時計"])),
            ("avoid".to_owned(), serde_json::json!(["夕焼時計"])),
            (
                "meaning".to_owned(),
                serde_json::json!("校舎の屋上にある壊れた時計"),
            ),
        ]
        .into_iter()
        .collect(),
        body: String::new(),
        key_spans: Default::default(),
    });
    let unsaved = "## テスト #s010\r\n赤い時計を見上げた。\r\n";
    let term_off = unsaved.find("赤い時計").unwrap() + 3;
    let entry_hover = hover_info_in_source(&project, &ir, unsaved, term_off).unwrap();
    assert_eq!(entry_hover.kind, HoverKind::Entry);
    assert_eq!(entry_hover.title, "夕焼け時計");
    assert!(
        entry_hover
            .facts
            .iter()
            .any(|f| f.contains("避ける表記：夕焼時計"))
    );
    assert_eq!(
        entry_hover.summary.as_deref(),
        Some("校舎の屋上にある壊れた時計")
    );
    assert_eq!(
        &unsaved[entry_hover.span.start..entry_hover.span.end],
        "赤い時計"
    );

    // 5. 無名シーンID `_anon_*` のジャンプではホバーを出さない。
    let mut anon_proj = project.clone();
    anon_proj.files[0].text = "## 無名\n-> _anon_chapter01_1\n".to_owned();
    let anon_ir = analyze(&anon_proj);
    let anon_off = anon_proj.files[0].text.find("_anon_chapter01_1").unwrap();
    assert!(
        hover_info_in_source(&anon_proj, &anon_ir, &anon_proj.files[0].text, anon_off).is_none()
    );

    // 6. キャラクターID参照（`@立ち絵 akari 笑顔` -> EntryId）でも話者（CharacterName）と同じく Character ホバー（一人称・口調等）を返す。
    let show_line = "## テスト #s010\n@立ち絵 akari 笑顔\n";
    let show_off = show_line.find("akari").unwrap();
    let id_ch =
        scn_lang::navigate::hover_info_in_source_opt(&project, None, show_line, show_off).unwrap();
    assert_eq!(id_ch.kind, HoverKind::Character);
    assert_eq!(id_ch.title, "灯");
    assert!(
        id_ch
            .facts
            .iter()
            .any(|f| f.contains("一人称：") || f.contains("口調：")),
        "EntryId 参照でもキャラの口調・一人称が入る: {:?}",
        id_ch.facts
    );
    assert!(!scn_lang::navigate::hover_needs_ir(
        &project, show_line, show_off
    ));
    assert!(scn_lang::navigate::hover_needs_ir(
        &project,
        text(&project, CHAPTER),
        at(&project, "-> s012", 4)
    ));

    // 7. 隣接する同長用語の境界オフセットでも偽の曖昧さで消えず、先頭一致する後続用語へ解決される。
    project.bible.entries.push(scn_lang::project::Entry {
        type_id: "term".to_owned(),
        id: "term_a".to_owned(),
        path: "bible/entries/term/term_a.md".to_owned(),
        fields: [("name".to_owned(), serde_json::json!("星屑"))]
            .into_iter()
            .collect(),
        body: "A".to_owned(),
        key_spans: Default::default(),
    });
    project.bible.entries.push(scn_lang::project::Entry {
        type_id: "term".to_owned(),
        id: "term_b".to_owned(),
        path: "bible/entries/term/term_b.md".to_owned(),
        fields: [("name".to_owned(), serde_json::json!("月影"))]
            .into_iter()
            .collect(),
        body: "B".to_owned(),
        key_spans: Default::default(),
    });
    let adjacent = "## テスト #s010\n星屑月影が光る。\n";
    let boundary = adjacent.find("月影").unwrap();
    let adj_hover =
        scn_lang::navigate::hover_info_in_source_opt(&project, None, adjacent, boundary).unwrap();
    assert_eq!(adj_hover.title, "月影");
}
