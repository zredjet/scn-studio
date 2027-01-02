//! Wave 4 T5-15（行コメント・多言語翻訳・収録ボイス解決・台本絞り込み）のコア結合テスト。

use std::fs;
use std::path::PathBuf;

use scn_ext::plaintext::plain_text_with_translations;
use scn_ext::script::{
    RetakeKind, ScriptFilter, ScriptFormat, ScriptRow, ScriptSheet, apply_comments, attach_voices,
    baseline_of, filter_script, mark_retakes, script, write_script_split_by_character,
};
use scn_lang::comments::{COMMENTS_FILE, read_comments, remove_comment, set_comment};
use scn_lang::i18n::{
    create_language, is_valid_lang, list_languages, read_existing_translations, read_translations,
    set_translation, translation_status,
};
use scn_lang::preview::preview_data;
use scn_lang::route::{ReadingTarget, Variables, read as read_route};
use scn_lang::voice::{collect_voices_for_ir, resolve_voice_file};
use scn_lang::{analyze, load_project};
use scn_workspace::workspace::{Change, Workspace};

fn temp_project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "scn-core-prod-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("story")).unwrap();
    fs::create_dir_all(dir.join("bible/entries/character")).unwrap();
    fs::write(
        dir.join("project.toml"),
        "format_version = 0\n\n[project]\ntitle = \"テスト作品\"\nstart = \"s01\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/entries/character/akari.md"),
        "---\nid: akari\nname: 灯\n---\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/entries/character/tsumugi.md"),
        "---\nid: tsumugi\nname: 紬\n---\n",
    )
    .unwrap();
    fs::write(
        dir.join("story/ch01.scn"),
        "## 屋上 #s01\n夕暮れの屋上。 ^n001\n灯「おはよう」 ^a001\n紬「また遅刻だよ」 ^t001\n灯「ごめん！」 ^a002\n",
    )
    .unwrap();
    dir
}

#[test]
fn comments_roundtrip_and_broken_yaml_protection() {
    let dir = temp_project("comments");
    assert!(read_comments(&dir).comments.is_empty());
    assert!(read_comments(&dir).problem.is_none());

    // 先頭 ^ 付きでも正規化され、演出メモが保存される。
    let data = set_comment(&dir, "^a001", "少し息を吸ってから", Some("収録")).unwrap();
    assert_eq!(data.comments.len(), 1);
    let saved = data.comments.get("a001").unwrap();
    assert_eq!(saved.text, "少し息を吸ってから");
    assert_eq!(saved.kind.as_deref(), Some("収録"));

    // 再読込で一致。
    let reloaded = read_comments(&dir);
    assert_eq!(
        reloaded.comments.get("a001").unwrap().text,
        "少し息を吸ってから"
    );

    // 削除。
    let after = remove_comment(&dir, "a001").unwrap();
    assert!(after.comments.is_empty());

    // 手書き短縮形 YAML も読める。
    fs::write(dir.join(COMMENTS_FILE), "a001: 明るめに\n").unwrap();
    let short = read_comments(&dir);
    assert_eq!(short.comments.get("a001").unwrap().text, "明るめに");
    assert!(short.problem.is_none());

    // 壊れた YAML は problem を返し、上書き書き込みは拒否する。
    fs::write(dir.join(COMMENTS_FILE), "a001: [unclosed\n").unwrap();
    assert!(read_comments(&dir).problem.is_some());
    assert!(set_comment(&dir, "a001", "上書き", None).is_err());

    // 不正行IDは拒否。
    assert!(set_comment(&dir, "../evil", "x", None).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn i18n_roundtrip_status_and_plain_text() {
    let dir = temp_project("i18n");
    assert!(is_valid_lang("en"));
    assert!(is_valid_lang("zh-CN"));
    assert!(!is_valid_lang("../en"));
    assert!(!is_valid_lang("con"));
    assert!(!is_valid_lang(""));

    assert!(list_languages(&dir).unwrap().is_empty());
    create_language(&dir, "en").unwrap();
    assert_eq!(list_languages(&dir).unwrap(), vec!["en".to_owned()]);

    set_translation(&dir, "en", "n001", "Rooftop at dusk.").unwrap();
    set_translation(&dir, "en", "^a001", "Good morning.").unwrap();
    set_translation(&dir, "en", "gone9", "Orphan line.").unwrap();

    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let status = translation_status(&ir, &dir, "en").unwrap();
    assert_eq!(status.total_lines, 4);
    assert_eq!(status.translated_lines, 2);
    assert_eq!(status.untranslated_lines, 2);
    assert_eq!(status.orphan_ids, vec!["gone9".to_owned()]);

    // 翻訳を適用した通読テキスト：訳文がある行は差し替えられ、未訳行は原文のまま残る。
    let reading = read_route(&project, &ir, &ReadingTarget::Common, &Variables::new());
    let tr = read_translations(&dir, "en").unwrap();
    let text = plain_text_with_translations(&project, &reading, "通し", true, Some(&tr.entries));
    assert!(text.contains("Rooftop at dusk."));
    assert!(text.contains("「Good morning.」"));
    assert!(text.contains("「また遅刻だよ」"));

    // 壊れた翻訳 YAML は上書き拒否。
    fs::write(dir.join("i18n/en.yaml"), "a001: [broken\n").unwrap();
    assert!(read_translations(&dir, "en").unwrap().problem.is_some());
    assert!(set_translation(&dir, "en", "a002", "Sorry!").is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn voice_resolution_priority_and_security() {
    let dir = temp_project("voice");
    fs::create_dir_all(dir.join("assets/voice/tsumugi")).unwrap();
    fs::create_dir_all(dir.join("assets/custom")).unwrap();
    fs::write(dir.join("assets/voice/akari_a001.wav"), b"RIFF").unwrap();
    fs::write(dir.join("assets/voice/tsumugi/tsumugi_t001.ogg"), b"OggS").unwrap();
    fs::write(dir.join("assets/custom/special.mp3"), b"ID3").unwrap();
    fs::write(
        dir.join("assets/catalog.yaml"),
        "voices:\n  akari_a002: custom/special.mp3\n  evil_id: ../project.toml\n",
    )
    .unwrap();

    // 既定直下、キャラ別サブフォルダ、カタログ優先、パス脱出拒否。
    assert!(
        resolve_voice_file(&dir, "akari", "a001")
            .unwrap()
            .ends_with("akari_a001.wav")
    );
    assert!(
        resolve_voice_file(&dir, "tsumugi", "t001")
            .unwrap()
            .ends_with("tsumugi_t001.ogg")
    );
    assert!(
        resolve_voice_file(&dir, "akari", "a002")
            .unwrap()
            .ends_with("special.mp3")
    );
    assert!(resolve_voice_file(&dir, "evil", "id").is_none());
    assert!(resolve_voice_file(&dir, "../akari", "a001").is_none());

    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let voices = collect_voices_for_ir(&dir, &ir);
    assert_eq!(voices.len(), 3);
    assert!(voices.contains_key("akari_a001"));
    assert!(voices.contains_key("akari_a002"));
    assert!(voices.contains_key("tsumugi_t001"));

    // PreviewAssets にも voices が入る。
    let pdata = preview_data(&project, &dir, &ir);
    assert_eq!(pdata.assets.voices.len(), 3);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn script_filter_comments_voices_and_split_by_character() {
    let dir = temp_project("script-filter");
    fs::create_dir_all(dir.join("assets/voice")).unwrap();
    fs::write(dir.join("assets/voice/akari_a001.wav"), b"RIFF").unwrap();
    set_comment(&dir, "a001", "元気よく", Some("演出")).unwrap();

    let project1 = load_project(&dir).unwrap();
    let ir1 = analyze(&project1);
    let base_sheet = script(&project1, &ir1);
    let baseline = baseline_of(&base_sheet);

    // 基準なしの retakes_only は拒否。
    assert!(
        filter_script(
            &base_sheet,
            &ScriptFilter {
                retakes_only: true,
                ..ScriptFilter::default()
            }
        )
        .is_err()
    );

    // a002 を書き換え、新行 t002 を追加。
    fs::write(
        dir.join("story/ch01.scn"),
        "## 屋上 #s01\n夕暮れの屋上。 ^n001\n灯「おはよう」 ^a001\n紬「また遅刻だよ」 ^t001\n灯「ほんとごめん！」 ^a002\n紬「次はないよ」 ^t002\n",
    )
    .unwrap();
    let project2 = load_project(&dir).unwrap();
    let ir2 = analyze(&project2);
    let mut sheet = script(&project2, &ir2);
    mark_retakes(&mut sheet, &baseline);
    apply_comments(&mut sheet, &read_comments(&dir).comments);
    attach_voices(&dir, &mut sheet);

    assert_eq!(
        sheet.rows[0]
            .voice_file
            .as_deref()
            .map(|p| p.ends_with("akari_a001.wav")),
        Some(true)
    );
    assert!(sheet.rows[0].note.contains("[演出] 元気よく"));
    assert_eq!(sheet.rows[2].retake, Some(RetakeKind::Changed));
    assert_eq!(sheet.rows[3].retake, Some(RetakeKind::Added));

    // キャラ絞り込み（ID または名前）＋再収録候補のみ。
    let filtered = filter_script(
        &sheet,
        &ScriptFilter {
            characters: vec!["akari".to_owned()],
            retakes_only: true,
            with_comments: true,
        },
    )
    .unwrap();
    assert_eq!(filtered.rows.len(), 1);
    assert_eq!(filtered.rows[0].line_id, "a002");

    // キャラ別分割出力。
    let files = write_script_split_by_character(&dir, &sheet, ScriptFormat::Csv).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].path, "export/script_akari.csv");
    assert_eq!(files[0].rows, 2);
    assert_eq!(files[1].path, "export/script_tsumugi.csv");
    assert_eq!(files[1].rows, 2);
    assert!(dir.join(&files[0].path).is_file());
    assert!(dir.join(&files[1].path).is_file());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn comments_and_i18n_yaml_coercion_preservation_and_workspace_self_write() {
    let dir = temp_project("yaml-edge");

    // 存在しないファイルの削除は空ファイルを作らない。
    let empty_rm = remove_comment(&dir, "a001").unwrap();
    assert!(empty_rm.comments.is_empty());
    assert!(!dir.join(COMMENTS_FILE).exists());

    // コメントのみ・null の YAML は破損ではなく空として読む。
    fs::create_dir_all(dir.join("notes")).unwrap();
    fs::write(dir.join(COMMENTS_FILE), "# comment only\n").unwrap();
    let comment_only = read_comments(&dir);
    assert!(comment_only.problem.is_none());
    assert!(comment_only.comments.is_empty());

    // YAML スカラー変換されやすいキー（0x1a2b, 0012, 12e4, true）と BOM / CRLF / 未知キー / |+ 末尾改行を保持する。
    let raw_comments = "\u{feff}0x1a2b:\r\n  text: |+\r\n    一行目\r\n    二行目\r\n\r\n  kind: 演出\r\n  author: taro\r\n0012: ゼロ埋め\r\n12e4: 指数表記\r\n";
    fs::write(dir.join(COMMENTS_FILE), raw_comments).unwrap();
    let loaded = read_comments(&dir);
    assert!(loaded.problem.is_none(), "{:?}", loaded.problem);
    assert_eq!(
        loaded.comments.get("0x1a2b").unwrap().text,
        "一行目\n二行目\n\n"
    );
    assert_eq!(loaded.comments.get("0012").unwrap().text, "ゼロ埋め");
    assert_eq!(loaded.comments.get("12e4").unwrap().text, "指数表記");

    // 別キーを更新しても BOM / CRLF / author / 0x1a2b の末尾改行が失われない。
    set_comment(&dir, "a001", "追加メモ", Some("メモ")).unwrap();
    let after_raw = fs::read_to_string(dir.join(COMMENTS_FILE)).unwrap();
    assert!(after_raw.starts_with('\u{feff}'));
    assert!(after_raw.contains("\r\n"));
    assert!(after_raw.contains("author: taro"));
    let reloaded = read_comments(&dir);
    assert_eq!(
        reloaded.comments.get("0x1a2b").unwrap().text,
        "一行目\n二行目\n\n"
    );
    assert_eq!(reloaded.comments.get("a001").unwrap().text, "追加メモ");

    // 正規化後に重複するキー（a001 と ^a001）はエラー扱いにし上書きしない。
    fs::write(dir.join(COMMENTS_FILE), "a001: one\n'^a001': two\n").unwrap();
    assert!(read_comments(&dir).problem.is_some());
    assert!(set_comment(&dir, "a002", "x", None).is_err());

    // i18n: source_hash・null プレースホルダ・スカラー風キーの保持。
    fs::create_dir_all(dir.join("i18n")).unwrap();
    let raw_i18n =
        "\u{feff}0012:\r\n  text: Zero padded\r\n  source_hash: deadbeef\r\na002: null\r\n";
    fs::write(dir.join("i18n/en.yaml"), raw_i18n).unwrap();
    set_translation(&dir, "en", "a001", "Hello").unwrap();
    let after_i18n = fs::read_to_string(dir.join("i18n/en.yaml")).unwrap();
    assert!(after_i18n.starts_with('\u{feff}'));
    assert!(after_i18n.contains("\r\n"));
    assert!(after_i18n.contains("source_hash: deadbeef"));
    assert!(after_i18n.contains("a002: null"));
    let tr = read_existing_translations(&dir, "en").unwrap();
    assert_eq!(tr.get("0012").map(String::as_str), Some("Zero padded"));
    assert_eq!(tr.get("a001").map(String::as_str), Some("Hello"));
    assert!(!tr.contains_key("a002"));

    // 存在しない言語ファイル・予約名・不正コードは read_existing_translations で拒否。
    assert!(read_existing_translations(&dir, "fr").is_err());
    assert!(read_existing_translations(&dir, "CON").is_err());
    assert!(read_existing_translations(&dir, "../en").is_err());

    // Workspace 経由の書き込みは自己変更通知を抑止し、外部変更は Change::Notes になる。
    fs::write(dir.join(COMMENTS_FILE), "{}\n").unwrap();
    let mut ws = Workspace::open(&dir).unwrap();
    ws.set_comment("a001", "自己書き込み", Some("収録"))
        .unwrap();
    assert_eq!(ws.external_change(&dir.join(COMMENTS_FILE)), Change::None);
    ws.create_language("ja-alt").unwrap();
    assert_eq!(
        ws.external_change(&dir.join("i18n/ja-alt.yaml")),
        Change::None
    );
    ws.set_translation("ja-alt", "a001", "別訳").unwrap();
    assert_eq!(
        ws.external_change(&dir.join("i18n/ja-alt.yaml")),
        Change::None
    );
    fs::write(dir.join(COMMENTS_FILE), "a001: 外部変更\n").unwrap();
    assert_eq!(ws.external_change(&dir.join(COMMENTS_FILE)), Change::Notes);

    // 選択肢の問いかけ行と選んだ選択肢の翻訳適用・翻訳進捗カウント。
    fs::write(
        dir.join("story/ch01.scn"),
        "## 屋上 #s01\n灯「どうする？」 ^a001\n@選択 どちらを選ぶ？ ^c001\n- 屋上に残る ^o001\n  灯「残ろう」 ^a002\n- 帰る ^o002\n  灯「帰ろう」 ^a003\n@end\n",
    )
    .unwrap();
    set_translation(&dir, "en", "c001", "Which one?").unwrap();
    set_translation(&dir, "en", "o001", "Stay on rooftop").unwrap();
    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let status = translation_status(&ir, &dir, "en").unwrap();
    assert!(status.total_lines >= 6);
    assert!(status.translated_lines >= 3);
    let reading = read_route(&project, &ir, &ReadingTarget::Common, &Variables::new());
    let entries = read_existing_translations(&dir, "en").unwrap();
    let plain = plain_text_with_translations(&project, &reading, "通し", true, Some(&entries));
    assert!(plain.contains("〔選択：Stay on rooftop〕"), "{plain}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn voice_symlink_and_script_edge_cases() {
    let dir = temp_project("script-edges");

    // キャラ絞り込み：一致しないキャラ指定はエラー。
    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let sheet = script(&project, &ir);
    assert!(
        filter_script(
            &sheet,
            &ScriptFilter {
                characters: vec!["nobody".to_owned()],
                ..ScriptFilter::default()
            }
        )
        .is_err()
    );

    // retakes_only でも missing_line_ids（元台本の未付与行数）が保たれる。
    fs::write(
        dir.join("story/ch01.scn"),
        "## 屋上 #s01\n灯「おはよう」 ^a001\n灯「行IDなしの台詞」\n",
    )
    .unwrap();
    let p_missing = load_project(&dir).unwrap();
    let ir_missing = analyze(&p_missing);
    let mut sheet_missing = script(&p_missing, &ir_missing);
    assert_eq!(sheet_missing.missing_line_ids, 1);
    let base = baseline_of(&sheet);
    mark_retakes(&mut sheet_missing, &base);
    let retakes = filter_script(
        &sheet_missing,
        &ScriptFilter {
            retakes_only: true,
            ..ScriptFilter::default()
        },
    )
    .unwrap();
    assert_eq!(retakes.missing_line_ids, 1);

    // 決定的な Unicode・大文字小文字衝突回避のキャラ分割ファイル名（順序非依存）。
    let make_row = |id: &str, spk: &str, name: &str| ScriptRow {
        line_id: id.to_owned(),
        scene: "s01".to_owned(),
        character: name.to_owned(),
        speaker_id: spk.to_owned(),
        text: "テスト".to_owned(),
        narration: String::new(),
        voice: format!("{spk}_{id}"),
        voice_file: None,
        note: String::new(),
        retake: None,
    };
    let forward = ScriptSheet {
        rows: vec![
            make_row("a001", "Å", "Å"),
            make_row("a002", "å", "å"),
            make_row("a003", "Hero", "Hero"),
            make_row("a004", "hero", "hero"),
        ],
        missing_line_ids: 0,
        retakes: None,
    };
    let reverse = ScriptSheet {
        rows: forward.rows.iter().rev().cloned().collect(),
        missing_line_ids: 0,
        retakes: None,
    };
    let split_fwd = write_script_split_by_character(&dir, &forward, ScriptFormat::Csv).unwrap();
    let split_rev = write_script_split_by_character(&dir, &reverse, ScriptFormat::Csv).unwrap();
    assert_eq!(split_fwd.len(), 4);
    let lower_paths: std::collections::BTreeSet<String> =
        split_fwd.iter().map(|f| f.path.to_lowercase()).collect();
    assert_eq!(lower_paths.len(), 4);
    let map_fwd: std::collections::BTreeMap<&str, &str> = split_fwd
        .iter()
        .map(|f| (f.speaker_id.as_str(), f.path.as_str()))
        .collect();
    let map_rev: std::collections::BTreeMap<&str, &str> = split_rev
        .iter()
        .map(|f| (f.speaker_id.as_str(), f.path.as_str()))
        .collect();
    assert_eq!(map_fwd, map_rev);

    #[cfg(unix)]
    {
        use scn_ext::plaintext::write_plain_text;
        use scn_ext::script::{read_baseline, write_script};
        use scn_lang::provenance::write_provenance_csv;
        use std::os::unix::fs::symlink;
        // assets 内の非音声ファイルへの symlink はボイス解決で拒否される。
        fs::create_dir_all(dir.join("assets/voice")).unwrap();
        fs::write(dir.join("assets/secret.txt"), "not audio").unwrap();
        symlink(
            dir.join("assets/secret.txt"),
            dir.join("assets/voice/akari_a001.wav"),
        )
        .unwrap();
        assert!(resolve_voice_file(&dir, "akari", "a001").is_none());

        // export が外部ディレクトリへの symlink なら各種書き出し・読込を拒否する。
        let outside =
            std::env::temp_dir().join(format!("scn-core-prod-outside-{}", std::process::id()));
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        let _ = fs::remove_dir_all(dir.join("export"));
        symlink(&outside, dir.join("export")).unwrap();
        assert!(write_script(&dir, &sheet, ScriptFormat::Csv).is_err());
        assert!(write_script_split_by_character(&dir, &sheet, ScriptFormat::Csv).is_err());
        assert!(write_plain_text(&dir, "通し", "body").is_err());
        assert!(read_baseline(&dir).is_err());
        assert!(write_provenance_csv(&dir, &[]).is_err());
        let _ = fs::remove_dir_all(&outside);
    }

    let _ = fs::remove_dir_all(&dir);
}
