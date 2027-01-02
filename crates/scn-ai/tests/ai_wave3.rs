//! Phase 6 Wave 3（T6-11 多言語翻訳・T6-12 収録演技メモ、D105）のコア結合テスト。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use scn_ai::{
    self as ai, ActingNotesRequest, ActingNotesScope, AssembleOptions, Connection, HistoryPayload,
    HistoryRecordKind, HistoryTarget, ModelRole, PrefixMode, ProductionPlanOutcome,
    ProductionSnapshot, Provider, RepairPolicy, RunError, RunOptions, RunOutcome,
    TranslateBatchCheckpoint, TranslateBatchHost, TranslateBatchProgress, TranslateBatchScope,
    TranslateBatchStatus, TranslateChunkStatus, TranslateMode, TranslateProposalResolution,
    TranslateRequest, Via, append_history_record, assemble_with_options, build_history_record,
    clear_translate_batch_checkpoint, clear_translate_batch_checkpoint_checked,
    effective_output_schema, entry_context, list_translate_batch_languages,
    mark_translate_batch_proposals, mark_translate_batch_proposals_checked,
    parse_acting_notes_report, parse_translations_report, plan_acting_notes_task,
    plan_translate_batch, plan_translation_task, read_history_entry, read_history_list,
    read_sources, read_translate_batch_checkpoint, run_translate_batch,
    save_translate_batch_checkpoint_checked, split_lines_into_chunks,
    verify_acting_note_items_live, verify_translation_items_live,
};
use scn_ext::script::{ScriptFormat, apply_comments, script};
use scn_lang::comments::{
    COMMENTS_FILE, CommentAdoptMode, format_acting_note, merge_append_comment, read_comments,
    set_comment,
};
use scn_lang::i18n::{
    TranslationLineState, classify_translation_line, collect_project_lines, ensure_canonical_lang,
    read_translations, translation_status, validate_translation_text,
};
use scn_lang::provenance::{
    AI, AI_EDITED, HUMAN, is_field_file, is_production_file, provenance_production_rows,
    read_provenance,
};
use scn_lang::{analyze, load_project};
use scn_workspace::workspace::{
    Change, CommentAdoptItem, PriorFieldProvenance, TranslationAdoptItem, Workspace,
};

fn temp_wave3_project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "scn-core-wave3-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("story")).unwrap();
    fs::create_dir_all(dir.join("bible/types")).unwrap();
    fs::create_dir_all(dir.join("bible/entries/character")).unwrap();
    fs::create_dir_all(dir.join("bible/entries/relationship")).unwrap();
    fs::create_dir_all(dir.join("bible/entries/term")).unwrap();
    fs::write(
        dir.join("project.toml"),
        "format_version = 0\n\n[project]\ntitle = \"夕焼けのテスト\"\nstart = \"s01\"\n",
    )
    .unwrap();
    fs::write(dir.join("concept.md"), "---\nlogline: 放課後の物語\n---\n").unwrap();
    fs::write(dir.join("style.md"), "自然な会話体で書く。\n").unwrap();
    fs::write(
        dir.join("bible/types/character.yaml"),
        "name: キャラクター\nfields:\n  - key: first_person\n    label: 一人称\n    type: text\n  - key: speech\n    label: 口調\n    type: text\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/types/relationship.yaml"),
        "name: 関係\nfields:\n  - key: from\n    label: 誰から\n    type: ref<character>\n  - key: to\n    label: 誰へ\n    type: ref<character>\n  - key: summary\n    label: 関係性\n    type: text\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/entries/character/akari.md"),
        "---\nid: akari\nname: 灯\nfirst_person: わたし\nspeech: 明るく砕けた敬語なし\n---\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/entries/character/tsumugi.md"),
        "---\nid: tsumugi\nname: 紬\nfirst_person: 僕\nspeech: 丁寧で少し遠慮がち\n---\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/entries/relationship/akari_tsumugi.md"),
        "---\nid: akari_tsumugi\nname: 灯と紬\nfrom: akari\nto: tsumugi\nsummary: 幼なじみ。灯が引っ張り紬が支える\n---\n",
    )
    .unwrap();
    fs::write(
        dir.join("bible/entries/term/rooftop.md"),
        "---\nid: rooftop\nname: 旧校舎の屋上\n---\n夕日がよく見える秘密の場所。\n",
    )
    .unwrap();
    fs::write(
        dir.join("story/ch01.scn"),
        "## 放課後の屋上 #s01\n夕暮れの旧校舎の屋上。 ^n001\n灯「おはよう、{=akari.名前}！」 ^a001\n紬「また遅刻だよ{w 0.5}、急ごう」 ^t001\n@選択 どうする？ ^c001\n- 屋上に残る ^o001\n  灯「もう少しここにいよう」 ^a002\n- 帰る ^o002\n  紬「じゃあ帰ろうか」 ^t002\n@end\n",
    )
    .unwrap();
    dir
}

fn dummy_conn(via: Via, provider: Provider, structured_output: bool) -> Connection {
    Connection {
        name: "test".to_owned(),
        provider,
        endpoint: "http://127.0.0.1:11434".to_owned(),
        base_url: "http://127.0.0.1:11434".to_owned(),
        model: "test-model".to_owned(),
        cloud: false,
        allowed: true,
        confirm_before_send: false,
        context_tokens: 16_384,
        output_tokens: Some(4096),
        structured_output,
        effort: None,
        via,
        cli: None,
    }
}

#[test]
fn t6_11_source_hash_states_validation_and_provenance_boundary() {
    let dir = temp_wave3_project("hash_states");

    // is_field_file と is_production_file の厳格分離（MCP・Markdown 境界を守りつつ実制作ファイルを分類）
    assert!(!is_field_file("i18n/en.yaml"));
    assert!(!is_field_file(COMMENTS_FILE));
    assert!(is_production_file("i18n/en.yaml"));
    assert!(is_production_file("i18n/zh-CN.yaml"));
    assert!(is_production_file(COMMENTS_FILE));
    assert!(!is_production_file("i18n/../project.toml"));
    assert!(!is_production_file("i18n/con.yaml"));
    assert!(!is_production_file("concept.md"));

    // 演出専用インライン（{w 0.5} / {se ...} / {p}）の変更では line_source_hash が変わらない。
    let p1 = load_project(&dir).unwrap();
    let ir1 = analyze(&p1);
    let lines1 = collect_project_lines(&ir1);
    assert_eq!(lines1.lines.len(), 8);
    let t001_before = lines1.get("t001").unwrap().source_hash.clone();
    let a001_line = lines1.get("a001").unwrap().clone();
    assert_eq!(a001_line.interpolations, vec!["{=akari.名前}".to_owned()]);

    // {w 0.5} を {w 1.2}{p} に変えてもハッシュ不変
    let ch01 = fs::read_to_string(dir.join("story/ch01.scn")).unwrap();
    fs::write(
        dir.join("story/ch01.scn"),
        ch01.replace("{w 0.5}", "{w 1.2}{p}"),
    )
    .unwrap();
    let p2 = load_project(&dir).unwrap();
    let ir2 = analyze(&p2);
    let lines2 = collect_project_lines(&ir2);
    assert_eq!(lines2.get("t001").unwrap().source_hash, t001_before);

    // 話者や本文が変われば確実にハッシュが変化する
    fs::write(
        dir.join("story/ch01.scn"),
        ch01.replace("また遅刻だよ", "今日も遅刻だよ"),
    )
    .unwrap();
    let p3 = load_project(&dir).unwrap();
    let ir3 = analyze(&p3);
    let lines3 = collect_project_lines(&ir3);
    assert_ne!(lines3.get("t001").unwrap().source_hash, t001_before);
    // 元に戻す
    fs::write(dir.join("story/ch01.scn"), &ch01).unwrap();

    // {=式} 多重集合検証と演出命令・ルビ記号混入警告
    assert!(validate_translation_text(&a001_line, "Good morning, {=akari.名前}!").is_empty());
    let missing_w = validate_translation_text(&a001_line, "Good morning, Akari!");
    assert!(missing_w.iter().any(|w| w.contains("{=akari.名前}")));
    let stray_w = validate_translation_text(
        &a001_line,
        "Good morning, {=akari.名前}{w 0.5}《emphasis》!",
    );
    assert!(stray_w.iter().any(|w| w.contains("{w ...}")));
    assert!(stray_w.iter().any(|w| w.contains("《》")));

    // 4 状態分類（Untranslated / Fresh / Stale / Unmeasured）＋ invalid_hash_ids ＋ has_comments
    fs::create_dir_all(dir.join("i18n")).unwrap();
    fs::write(
        dir.join("i18n/en.yaml"),
        format!(
            "# hand comment\nn001:\n  text: Dusk rooftop.\n  source_hash: {}\na001:\n  text: Old morning\n  source_hash: 0123456789abcdef\nt001: Late again\na002:\n  text: Stay here\n  source_hash: not_a_valid_hash\n",
            lines1.get("n001").unwrap().source_hash
        ),
    )
    .unwrap();
    let tr = read_translations(&dir, "en").unwrap();
    assert!(tr.has_comments);
    assert_eq!(tr.invalid_hash_ids, vec!["a002".to_owned()]);
    assert_eq!(
        classify_translation_line(lines1.get("n001").unwrap(), &tr, &lines1.duplicate_ids),
        TranslationLineState::Fresh
    );
    assert_eq!(
        classify_translation_line(lines1.get("a001").unwrap(), &tr, &lines1.duplicate_ids),
        TranslationLineState::Stale
    );
    assert_eq!(
        classify_translation_line(lines1.get("t001").unwrap(), &tr, &lines1.duplicate_ids),
        TranslationLineState::Unmeasured
    );
    assert_eq!(
        classify_translation_line(lines1.get("a002").unwrap(), &tr, &lines1.duplicate_ids),
        TranslationLineState::Unmeasured
    );
    assert_eq!(
        classify_translation_line(lines1.get("t002").unwrap(), &tr, &lines1.duplicate_ids),
        TranslationLineState::Untranslated
    );

    let status = translation_status(&ir1, &dir, "en").unwrap();
    assert_eq!(status.stale_lines, 1);
    assert_eq!(status.stale_ids, vec!["a001".to_owned()]);
    assert_eq!(status.unmeasured_lines, 2);
    assert_eq!(
        status.unmeasured_ids,
        vec!["t001".to_owned(), "a002".to_owned()]
    );

    // 作品内シンボリックリンクは拒否（Unix）
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.join("project.toml"), dir.join("i18n/ja.yaml")).unwrap();
        assert!(read_translations(&dir, "ja").is_err());
        assert!(scn_lang::i18n::set_translation(&dir, "ja", "a001", "evil").is_err());
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t6_11_workspace_adopt_human_protection_dirty_guard_rollback_and_undo() {
    let dir = temp_wave3_project("adopt_tr");
    let mut ws = Workspace::open(&dir).unwrap();
    let ir = analyze(ws.project());
    let lines = collect_project_lines(&ir);

    // 1. まず人手で a001 を翻訳保存（クリーンな章なので source_hash が記録される）
    let manual = ws
        .set_translation_checked(
            "en",
            "a001",
            "Human morning, {=akari.名前}!",
            Some(&ir),
            Some(None),
        )
        .unwrap();
    assert!(manual.measured);
    assert!(!manual.dirty_chapter);
    assert_eq!(ws.external_change(&dir.join("i18n/en.yaml")), Change::None);

    // 楽観的競合検知：古い期待値での手動保存は拒否
    assert!(
        ws.set_translation_checked(
            "en",
            "a001",
            "Overwrite!",
            Some(&ir),
            Some(Some("wrong baseline")),
        )
        .is_err()
    );

    // 2. 原文変更を模擬するため a001 の source_hash だけ古くして Stale な人手訳にする
    let raw = fs::read_to_string(dir.join("i18n/en.yaml")).unwrap();
    let hash_a001 = &lines.get("a001").unwrap().source_hash;
    fs::write(
        dir.join("i18n/en.yaml"),
        raw.replace(hash_a001, "0000000000000000"),
    )
    .unwrap();

    // 3. 既定一括採用（allow_replace_protected: false）では、未訳 n001 は採用されるが、
    //    Stale でも人手出自の a001 は保護されてスキップされる（C2）。
    let report = ws
        .adopt_translations(
            &ir,
            "en",
            &[
                TranslationAdoptItem {
                    line_id: "n001".to_owned(),
                    text: "Rooftop at dusk.".to_owned(),
                    expected_source_hash: lines.get("n001").unwrap().source_hash.clone(),
                    expected_current_text: None,
                    expected_origin: None,
                    allow_replace_protected: false,
                    edited_by_user: false,
                },
                TranslationAdoptItem {
                    line_id: "a001".to_owned(),
                    text: "AI replacement".to_owned(),
                    expected_source_hash: hash_a001.clone(),
                    expected_current_text: Some("Human morning, {=akari.名前}!".to_owned()),
                    expected_origin: None,
                    allow_replace_protected: false,
                    edited_by_user: false,
                },
            ],
            "translate_scene",
            "test-model",
        )
        .unwrap();
    assert_eq!(report.applied, vec!["n001".to_owned()]);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].code, "protected_translation");

    // 出自が provenance_production_rows へ正しく載る（is_field_file ではなく is_production_file 経由）
    let prov = read_provenance(&dir).unwrap();
    let (prod_rows, prod_counts) = provenance_production_rows(&dir, &prov);
    assert_eq!(prod_counts.ai, 1);
    assert_eq!(prod_rows.len(), 1);
    assert_eq!(prod_rows[0].file, "i18n/en.yaml");
    assert_eq!(prod_rows[0].key, "n001");

    // 4. AI 訳 n001 を人が編集すると ai-edited に遷移し、空文字削除すると human になる
    ws.set_translation_checked(
        "en",
        "n001",
        "Dusk on the old rooftop.",
        Some(&ir),
        Some(Some("Rooftop at dusk.")),
    )
    .unwrap();
    let prov2 = read_provenance(&dir).unwrap();
    let (_, counts2) = provenance_production_rows(&dir, &prov2);
    assert_eq!(counts2.ai_edited, 1);
    assert_eq!(counts2.ai, 0);

    // 5. 未保存章がある間は AI 採用が dirty_chapter で拒否され、手動保存は Unmeasured で通る
    let orig_ch = ws.text("story/ch01.scn").unwrap().to_owned();
    assert!(ws.set_buffer("story/ch01.scn", &format!("{orig_ch}\n灯「追記」 ^x999\n")));
    let dirty_ir = analyze(ws.project());
    let dirty_lines = collect_project_lines(&dirty_ir);
    let dirty_adopt = ws
        .adopt_translations(
            &dirty_ir,
            "en",
            &[TranslationAdoptItem {
                line_id: "t001".to_owned(),
                text: "Late again".to_owned(),
                expected_source_hash: dirty_lines.get("t001").unwrap().source_hash.clone(),
                expected_current_text: None,
                expected_origin: None,
                allow_replace_protected: false,
                edited_by_user: false,
            }],
            "translate_scene",
            "test-model",
        )
        .unwrap();
    assert!(dirty_adopt.applied.is_empty());
    assert_eq!(dirty_adopt.skipped[0].code, "dirty_chapter");

    let dirty_manual = ws
        .set_translation_checked(
            "en",
            "t001",
            "Manual while dirty",
            Some(&dirty_ir),
            Some(None),
        )
        .unwrap();
    assert!(!dirty_manual.measured);
    assert!(dirty_manual.dirty_chapter);

    // バッファを元へ戻してクリーンにする
    assert!(ws.set_buffer("story/ch01.scn", &orig_ch));

    // 6. 新規言語 fr へ採用 → 1 手 Undo（ファイル削除＋自己削除監視抑制で Change::None＋偽造 prior_provenance 拒否）
    let fr_report = ws
        .adopt_translations(
            &ir,
            "fr",
            &[TranslationAdoptItem {
                line_id: "n001".to_owned(),
                text: "Toit au crépuscule.".to_owned(),
                expected_source_hash: lines.get("n001").unwrap().source_hash.clone(),
                expected_current_text: None,
                expected_origin: None,
                allow_replace_protected: false,
                edited_by_user: false,
            }],
            "translate_scene",
            "test-model",
        )
        .unwrap();
    let fr_change = fr_report.change.clone().unwrap();
    assert!(fr_change.before.is_none());
    assert!(dir.join("i18n/fr.yaml").exists());

    // 未変更キーの出自偽造は拒否
    let forged = vec![PriorFieldProvenance {
        file: "i18n/fr.yaml".to_owned(),
        key: "a001".to_owned(),
        origin: Some(AI.to_owned()),
        task: "evil".to_owned(),
        model: "evil".to_owned(),
        value_hash: None,
    }];
    assert!(ws.restore_production_file(&fr_change, &forged).is_err());

    // 正当な 1 手 Undo で新規ファイルが消え、watcher 通知も自己削除として抑制される
    ws.restore_production_file(&fr_change, &fr_report.prior_provenance)
        .unwrap();
    assert!(!dir.join("i18n/fr.yaml").exists());
    assert_eq!(ws.external_change(&dir.join("i18n/fr.yaml")), Change::None);

    // 7. プリフライト通過後（実 YAML 書込後）の出自追記失敗での本物の対称ロールバック検証：
    //    `ai/.provenance.lock` にシンボリックリンクを置くと preflight_provenance_writable は通り、
    //    YAML 書込後の append_provenance -> acquire_provenance_lock で即座に失敗してロールバック経路を踏む。
    #[cfg(unix)]
    {
        let prov_dir = dir
            .join(scn_lang::provenance::PROVENANCE_FILE)
            .parent()
            .unwrap()
            .to_path_buf();
        fs::create_dir_all(&prov_dir).unwrap();
        let lock_symlink = prov_dir.join(".provenance.lock");
        let _ = fs::remove_file(&lock_symlink);
        std::os::unix::fs::symlink(dir.join("project.toml"), &lock_symlink).unwrap();

        // 7a. 新規ファイル（i18n/de.yaml）：書込後に安全削除ロールバックされる
        let err_new = ws.adopt_translations(
            &ir,
            "de",
            &[TranslationAdoptItem {
                line_id: "n001".to_owned(),
                text: "Dach bei Sonnenuntergang.".to_owned(),
                expected_source_hash: lines.get("n001").unwrap().source_hash.clone(),
                expected_current_text: None,
                expected_origin: None,
                allow_replace_protected: false,
                edited_by_user: false,
            }],
            "translate_scene",
            "test-model",
        );
        assert!(err_new.is_err());
        assert!(!dir.join("i18n/de.yaml").exists());

        // 7b. 既存ファイル（i18n/en.yaml）：書込後にバイト完全一致で復元される
        let en_before = fs::read_to_string(dir.join("i18n/en.yaml")).unwrap();
        let err_existing = ws.adopt_translations(
            &ir,
            "en",
            &[TranslationAdoptItem {
                line_id: "c001".to_owned(),
                text: "What should we do?".to_owned(),
                expected_source_hash: lines.get("c001").unwrap().source_hash.clone(),
                expected_current_text: None,
                expected_origin: None,
                allow_replace_protected: false,
                edited_by_user: false,
            }],
            "translate_scene",
            "test-model",
        );
        assert!(err_existing.is_err());
        assert_eq!(
            fs::read_to_string(dir.join("i18n/en.yaml")).unwrap(),
            en_before
        );

        // 7c. 行コメント（notes/comments.yaml）：書込後に安全ロールバックされる
        let err_comment = ws.adopt_comments(
            &ir,
            &[CommentAdoptItem {
                line_id: "a001".to_owned(),
                text: "（明るく）元気に".to_owned(),
                kind: Some("収録".to_owned()),
                mode: CommentAdoptMode::SkipIfExists,
                expected_source_hash: lines.get("a001").unwrap().source_hash.clone(),
                expected_existing_text: None,
                expected_existing_kind: None,
                edited_by_user: false,
            }],
            "acting_notes",
            "test-model",
        );
        assert!(err_comment.is_err());
        assert!(!dir.join(COMMENTS_FILE).exists());

        fs::remove_file(&lock_symlink).unwrap();
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t6_12_comments_adopt_modes_idempotent_append_mixed_provenance_and_script_export() {
    let dir = temp_wave3_project("acting_notes");
    // 既存の人間演出メモ（a001: 演出）を配置
    set_comment(&dir, "a001", "少し遠くを見る感じで", Some("演出")).unwrap();

    // 整形は二重角括弧にならない丸括弧形式
    let formatted = format_acting_note(Some("明るく"), Some("テンポ良く"), "語尾を弾ませて");
    assert_eq!(formatted, "（明るく・テンポ良く）語尾を弾ませて");
    assert!(!formatted.starts_with('['));

    let mut ws = Workspace::open(&dir).unwrap();
    let ir = analyze(ws.project());
    let lines = collect_project_lines(&ir);

    // 1. SkipIfExists は既存メモ行を保護し、未記入行 t001 は採用する
    let r1 = ws
        .adopt_comments(
            &ir,
            &[
                CommentAdoptItem {
                    line_id: "a001".to_owned(),
                    text: formatted.clone(),
                    kind: Some("収録".to_owned()),
                    mode: CommentAdoptMode::SkipIfExists,
                    expected_source_hash: lines.get("a001").unwrap().source_hash.clone(),
                    expected_existing_text: Some("少し遠くを見る感じで".to_owned()),
                    expected_existing_kind: Some("演出".to_owned()),
                    edited_by_user: false,
                },
                CommentAdoptItem {
                    line_id: "t001".to_owned(),
                    text: "（呆れつつ優しく）少し間を置いて".to_owned(),
                    kind: Some("収録".to_owned()),
                    mode: CommentAdoptMode::SkipIfExists,
                    expected_source_hash: lines.get("t001").unwrap().source_hash.clone(),
                    expected_existing_text: None,
                    expected_existing_kind: None,
                    edited_by_user: false,
                },
            ],
            "acting_notes",
            "local-model",
        )
        .unwrap();
    assert_eq!(r1.applied, vec!["t001".to_owned()]);
    assert_eq!(r1.skipped[0].code, "already_has_comment");

    // 2. Append は既存 kind="演出" を維持しつつ改行＋【収録】追記し、出自は混合のため ai-edited とする
    let r2 = ws
        .adopt_comments(
            &ir,
            &[CommentAdoptItem {
                line_id: "a001".to_owned(),
                text: formatted.clone(),
                kind: Some("収録".to_owned()),
                mode: CommentAdoptMode::Append,
                expected_source_hash: lines.get("a001").unwrap().source_hash.clone(),
                expected_existing_text: Some("少し遠くを見る感じで".to_owned()),
                expected_existing_kind: Some("演出".to_owned()),
                edited_by_user: false,
            }],
            "acting_notes",
            "local-model",
        )
        .unwrap();
    assert_eq!(r2.applied, vec!["a001".to_owned()]);
    let saved_a001 = r2.comments_data.comments.get("a001").unwrap();
    assert_eq!(saved_a001.kind.as_deref(), Some("演出"));
    assert_eq!(
        saved_a001.text,
        "少し遠くを見る感じで\n【収録】（明るく・テンポ良く）語尾を弾ませて"
    );

    let prov = read_provenance(&dir).unwrap();
    let latest = prov.latest_fields();
    assert_eq!(
        latest.get(&(COMMENTS_FILE, "a001")).unwrap().origin,
        AI_EDITED
    );
    assert_eq!(latest.get(&(COMMENTS_FILE, "t001")).unwrap().origin, AI);

    // 3. 冪等 Append：同じ内容を再追記しようとしても AlreadyPresent でスキップ
    assert!(merge_append_comment(saved_a001, &formatted).is_none());
    let r3 = ws
        .adopt_comments(
            &ir,
            &[CommentAdoptItem {
                line_id: "a001".to_owned(),
                text: formatted.clone(),
                kind: Some("収録".to_owned()),
                mode: CommentAdoptMode::Append,
                expected_source_hash: lines.get("a001").unwrap().source_hash.clone(),
                expected_existing_text: Some(saved_a001.text.clone()),
                expected_existing_kind: Some("演出".to_owned()),
                edited_by_user: false,
            }],
            "acting_notes",
            "local-model",
        )
        .unwrap();
    assert!(r3.applied.is_empty());
    assert_eq!(r3.skipped[0].code, "already_present");

    // 4. 台本 CSV/XLSX 書き出し（--with-comments）で二重角括弧にならず、複数行追記も安全出力される
    let mut sheet = script(ws.project(), &ir);
    let comments_map = read_comments(&dir).comments;
    apply_comments(&mut sheet, &comments_map);
    let row_t001 = sheet.rows.iter().find(|r| r.line_id == "t001").unwrap();
    assert_eq!(row_t001.note, "[収録] （呆れつつ優しく）少し間を置いて");
    let row_a001 = sheet.rows.iter().find(|r| r.line_id == "a001").unwrap();
    assert!(
        row_a001
            .note
            .starts_with("[演出] 少し遠くを見る感じで\n【収録】（明るく")
    );
    assert!(ScriptFormat::Csv.bytes(&sheet).is_ok());
    assert!(ScriptFormat::Xlsx.bytes(&sheet).is_ok());

    // 5. 1 手 Undo で r2 前の状態へ完全復元し、出自も human へ戻る
    ws.restore_production_file(r2.change.as_ref().unwrap(), &r2.prior_provenance)
        .unwrap();
    let restored = read_comments(&dir);
    assert_eq!(
        restored.comments.get("a001").unwrap().text,
        "少し遠くを見る感じで"
    );
    let prov_after = read_provenance(&dir).unwrap();
    assert_eq!(
        prov_after
            .latest_fields()
            .get(&(COMMENTS_FILE, "a001"))
            .unwrap()
            .origin,
        HUMAN
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t6_11_t6_12_shared_planner_context_relationships_schemas_and_history() {
    let dir = temp_wave3_project("planner");
    // 既存コメントを a001 へ置く
    set_comment(&dir, "a001", "ここは明るく", Some("演出")).unwrap();
    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let mut sources = read_sources(&dir);
    sources.production = ProductionSnapshot::load(&dir, Some("en"), true);

    let tasks = ai::effective_tasks_for(&project);
    let tr_base = tasks.iter().find(|t| t.id == "translate_scene").unwrap();
    let an_base = tasks.iter().find(|t| t.id == "acting_notes").unwrap();

    // 1. entry_context が relationship エントリへ translate_scene と acting_notes の両方を開示する
    let rel_ctx = entry_context(&project, "bible/entries/relationship/akari_tsumugi.md").unwrap();
    assert!(rel_ctx.tasks.iter().any(|t| t.id == "translate_scene"));
    assert!(rel_ctx.tasks.iter().any(|t| t.id == "acting_notes"));

    // 2. acting_notes: only_uncommented: true で既存コメント行 a001 は参考節へ載るが出力対象からは厳格除外
    let an_req = ActingNotesRequest {
        kind: "acting_notes".to_owned(),
        scope: ActingNotesScope::DialogueOnly,
        only_uncommented: true,
        speakers: None,
        direction: Some("全体は夕暮れのノスタルジーを意識".to_owned()),
        line_ids: None,
    };
    let ProductionPlanOutcome::Ready(an_planned) =
        plan_acting_notes_task(&project, &ir, &sources, an_base, "s01", &an_req, 4096).unwrap()
    else {
        panic!("expected Ready");
    };
    assert!(!an_planned.target_line_ids.contains(&"a001".to_owned()));
    assert!(an_planned.target_line_ids.contains(&"t001".to_owned()));

    let an_conn = dummy_conn(Via::Api, Provider::OpenaiCompatible, true);
    let an_assembled = assemble_with_options(
        &project,
        &ir,
        &sources,
        &an_planned.task,
        Some("s01"),
        an_conn.budget(),
        AssembleOptions::for_connection(&an_conn, &an_planned.task, PrefixMode::Compact),
    );
    assert!(an_assembled.problem.is_none());
    assert!(
        an_assembled.user.contains("灯と紬"),
        "relationship must be injected for acting_notes"
    );
    assert!(
        an_assembled.user.contains("ここは明るく"),
        "existing comments must appear as reference context"
    );

    // パーサは only_uncommented: true で a001 への提案を厳格拒否する
    let (an_items, an_unread, _) = parse_acting_notes_report(
        r#"{"notes":[{"line":"a001","emotion":"笑顔","tempo":null,"note":"対象外"},{"line":"t001","emotion":"呆れ","tempo":"ゆっくり","note":"肩をすくめて"}]}"#,
        an_planned.task.production_context.as_deref(),
    );
    assert_eq!(an_items.len(), 1);
    assert_eq!(an_items[0].line, "t001");
    assert_eq!(an_items[0].formatted, "（呆れ・ゆっくり）肩をすくめて");
    assert!(an_unread.iter().any(|u| u.contains("a001")));

    // 3. translate_scene: FixedPrefix では terms に全関係性が入るため scene_relationships は重複添付しない
    let tr_req = TranslateRequest {
        kind: "translate_scene".to_owned(),
        lang: "en".to_owned(),
        lang_label: Some("English".to_owned()),
        mode: TranslateMode::UntranslatedAndStale,
        line_ids: None,
        instructions: None,
    };
    let ProductionPlanOutcome::Ready(tr_planned) =
        plan_translation_task(&project, &ir, &sources, tr_base, "s01", &tr_req, 4096).unwrap()
    else {
        panic!("expected Ready");
    };
    let tr_fixed = assemble_with_options(
        &project,
        &ir,
        &sources,
        &tr_planned.task,
        Some("s01"),
        an_conn.budget(),
        AssembleOptions::for_connection_batch(&an_conn, &tr_planned.task, PrefixMode::FixedPrefix),
    );
    assert!(tr_fixed.fixed_prefix);
    assert_eq!(
        tr_fixed.user.matches("灯と紬").count(),
        1,
        "relationship must not be duplicated in FixedPrefix"
    );

    // 4. parse_translations_report の missing_line_ids 算出と偽 ID 除外
    let (tr_items, missing, tr_unread, _) = parse_translations_report(
        r#"{"translations":[{"line":"a001","text":"Good morning, {=akari.名前}!","note":null},{"line":"fake99","text":"Bogus"}]}"#,
        tr_planned.task.production_context.as_deref(),
    );
    assert_eq!(tr_items.len(), 1);
    assert!(tr_items[0].warnings.is_empty());
    assert!(tr_unread.iter().any(|u| u.contains("fake99")));
    assert!(missing.contains(&"t001".to_owned()));

    // 5. 全 5 系統スキーマ変換の検証（OpenAI / Anthropic / Codex / AGY / ClaudeCode）
    for (via, prov, expect_some) in [
        (Via::Api, Provider::OpenaiCompatible, true),
        (Via::Api, Provider::Anthropic, true),
        (Via::Codex, Provider::OpenaiCompatible, true),
        (Via::Agy, Provider::OpenaiCompatible, true),
        (Via::ClaudeCode, Provider::Anthropic, false),
    ] {
        let c = dummy_conn(via, prov, true);
        assert_eq!(effective_output_schema(&c, tr_base).is_some(), expect_some);
        assert_eq!(effective_output_schema(&c, an_base).is_some(), expect_some);
    }

    // 6. 破損 YAML は fail-closed 拒否（空マップ扱いしない）
    fs::create_dir_all(dir.join("i18n")).unwrap();
    fs::write(dir.join("i18n/en.yaml"), "a001: [broken\n").unwrap();
    let mut broken_sources = read_sources(&dir);
    broken_sources.production = ProductionSnapshot::load(&dir, Some("en"), true);
    assert!(
        plan_translation_task(
            &project,
            &ir,
            &broken_sources,
            tr_base,
            "s01",
            &tr_req,
            4096
        )
        .is_err()
    );

    // 7. 履歴保存（<think> 除去＋target_lang＋ライブ再照合）
    fs::write(dir.join("i18n/en.yaml"), "{}\n").unwrap();
    let mut item_with_think = tr_items[0].clone();
    item_with_think.text = "<think>secret</think>Good morning, {=akari.名前}!".to_owned();
    let outcome = RunOutcome {
        task: "translate_scene".to_owned(),
        scene: Some("s01".to_owned()),
        connection: "test".to_owned(),
        model: "test-model".to_owned(),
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
        translations: vec![item_with_think],
        missing_line_ids: missing.clone(),
        acting_notes: vec![],
        unread: vec![],
        text: String::new(),
        completion: ai::Completion::default(),
        repaired: false,
        repair_attempted: false,
        fixed_prefix: false,
        input_digest: "abcd".to_owned(),
    };
    let rec = build_history_record(
        &project,
        &ir,
        &tr_planned.task,
        &an_conn,
        Some(ModelRole::Writing),
        HistoryRecordKind::Normal,
        None,
        &outcome,
        120,
    );
    assert!(matches!(
        &rec.target,
        HistoryTarget::Scene { lang: Some(l), .. } if l == "en"
    ));
    assert!(rec.target_label.as_deref().unwrap().contains("[en]"));
    let rec_id = rec.id.clone();
    append_history_record(&dir, rec).unwrap();
    let list = read_history_list(&dir);
    assert_eq!(list.entries.len(), 1);
    let loaded_rec = read_history_entry(&dir, &rec_id).unwrap().unwrap();
    let Some(HistoryPayload::Translations { items, .. }) = &loaded_rec.payload else {
        panic!("expected Translations payload");
    };
    assert_eq!(items[0].text, "Good morning, {=akari.名前}!");
    assert!(!items[0].text.contains("<think>"));

    let live_tr = verify_translation_items_live(
        &ir,
        "en",
        &read_translations(&dir, "en").unwrap(),
        &read_provenance(&dir).unwrap(),
        items,
    );
    assert!(live_tr[0].adoptable);
    let live_an = verify_acting_note_items_live(
        &ir,
        &read_comments(&dir),
        &read_provenance(&dir).unwrap(),
        &an_items,
    );
    assert!(live_an[0].adoptable);

    let _ = fs::remove_dir_all(&dir);
}

struct MockTranslateHost {
    root: PathBuf,
    responses: Vec<Result<Vec<(String, String)>, RunError>>,
    calls: usize,
    progress_events: Vec<TranslateBatchProgress>,
}

impl TranslateBatchHost for MockTranslateHost {
    fn run_chunk(
        &mut self,
        task: &ai::AiTask,
        scene_id: &str,
        conn: &Connection,
        _options: RunOptions,
        _confirmed_digest: Option<&str>,
        _cancel: &AtomicBool,
    ) -> Result<RunOutcome, RunError> {
        let idx = self.calls;
        self.calls += 1;
        let next = self
            .responses
            .get(idx)
            .cloned()
            .unwrap_or_else(|| Ok(Vec::new()));
        let pairs = next?;
        let json_items: Vec<serde_json::Value> = pairs
            .into_iter()
            .map(|(line, text)| serde_json::json!({"line": line, "text": text, "note": null}))
            .collect();
        let raw = serde_json::json!({"translations": json_items}).to_string();
        let (translations, missing_line_ids, unread, _) =
            parse_translations_report(&raw, task.production_context.as_deref());
        Ok(RunOutcome {
            task: task.id.clone(),
            scene: Some(scene_id.to_owned()),
            connection: conn.name.clone(),
            model: conn.model_label().to_owned(),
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
            translations,
            missing_line_ids,
            acting_notes: vec![],
            unread,
            text: raw,
            completion: ai::Completion::default(),
            repaired: false,
            repair_attempted: false,
            fixed_prefix: true,
            input_digest: "mock-digest".to_owned(),
        })
    }

    fn save_checkpoint(
        &mut self,
        checkpoint: &TranslateBatchCheckpoint,
        expected_batch_id: Option<&str>,
        expected_revision: Option<u64>,
        allow_discard_pending: bool,
    ) -> Result<(), String> {
        save_translate_batch_checkpoint_checked(
            &self.root,
            checkpoint,
            expected_batch_id,
            expected_revision,
            allow_discard_pending,
        )
    }

    fn on_progress(&mut self, progress: &TranslateBatchProgress) {
        self.progress_events.push(progress.clone());
    }
}

#[test]
fn t6_11_translate_batch_per_language_isolation_partial_retry_and_zero_autowrite() {
    let dir = temp_wave3_project("batch_tr");
    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let mut sources = read_sources(&dir);
    sources.production = ProductionSnapshot::load(&dir, Some("en"), false);
    let conn = dummy_conn(Via::Api, Provider::OpenaiCompatible, true);
    let tasks = ai::effective_tasks_for(&project);
    let tr_base = tasks.iter().find(|t| t.id == "translate_scene").unwrap();
    let cancel = AtomicBool::new(false);

    // 1. 初回バッチ：全 8 行のうち 2 行だけ返す → Partial（残り 6 行が missing_line_ids）
    let plan1 = plan_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        "en",
        Some("English"),
        &TranslateBatchScope::Scene {
            scene_id: "s01".to_owned(),
        },
        TranslateMode::UntranslatedAndStale,
        true,
        None,
        false,
        None,
    )
    .unwrap();
    assert_eq!(plan1.total_chunks, 1);
    assert_eq!(plan1.total_target_lines, 8);

    let mut host1 = MockTranslateHost {
        root: dir.clone(),
        responses: vec![Ok(vec![
            ("n001".to_owned(), "Dusk rooftop.".to_owned()),
            ("a001".to_owned(), "Morning, {=akari.名前}!".to_owned()),
        ])],
        calls: 0,
        progress_events: Vec::new(),
    };
    let out1 = run_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        Some(ModelRole::Writing),
        &plan1,
        None,
        None,
        false,
        &cancel,
        &mut host1,
    );
    assert_eq!(out1.checkpoint.status, TranslateBatchStatus::Completed);
    // ゼロ自動書込：i18n/en.yaml は作成・更新されていない！
    assert!(!dir.join("i18n/en.yaml").exists());
    assert!(matches!(
        &out1.checkpoint.jobs[0].status,
        TranslateChunkStatus::Partial { missing_line_ids } if missing_line_ids.len() == 6
    ));
    assert_eq!(out1.checkpoint.jobs[0].proposals.len(), 2);

    // 2. 未採用の en 提案が残った状態で zh-CN の別言語バッチを開始しても en チェックポイントは破壊されない
    sources.production = ProductionSnapshot::load(&dir, Some("zh-CN"), false);
    let plan_zh = plan_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        "zh-CN",
        Some("简体中文"),
        &TranslateBatchScope::Scene {
            scene_id: "s01".to_owned(),
        },
        TranslateMode::UntranslatedAndStale,
        true,
        None,
        false,
        None,
    )
    .unwrap();
    let mut host_zh = MockTranslateHost {
        root: dir.clone(),
        responses: vec![Ok(vec![("n001".to_owned(), "黄昏的天台。".to_owned())])],
        calls: 0,
        progress_events: Vec::new(),
    };
    let _ = run_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        Some(ModelRole::Writing),
        &plan_zh,
        None,
        None,
        false,
        &cancel,
        &mut host_zh,
    );
    assert_eq!(
        list_translate_batch_languages(&dir).unwrap(),
        vec!["en".to_owned(), "zh-CN".to_owned()]
    );
    // en の未採用案を allow_discard_pending=false で新規上書きしようとすると fail-closed 拒否！
    assert!(
        save_translate_batch_checkpoint_checked(&dir, &out1.checkpoint, None, None, false).is_err()
    );

    // 3. Partial 再開：欠落していた 6 行だけを要求し、既存 2 行の提案は保持したまま Done に到達する
    sources.production = ProductionSnapshot::load(&dir, Some("en"), false);
    let saved_en = read_translate_batch_checkpoint(&dir, "en")
        .unwrap()
        .unwrap();
    let plan2 = plan_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        "en",
        Some("English"),
        &TranslateBatchScope::Scene {
            scene_id: "s01".to_owned(),
        },
        TranslateMode::UntranslatedAndStale,
        true,
        None,
        true,
        Some(&saved_en),
    )
    .unwrap();
    assert_eq!(plan2.partial_retry_chunks, 1);
    assert_eq!(plan2.total_target_lines, 6);

    let mut host2 = MockTranslateHost {
        root: dir.clone(),
        responses: vec![Ok(vec![
            ("t001".to_owned(), "Late again, hurry!".to_owned()),
            ("c001".to_owned(), "What to do?".to_owned()),
            ("o001".to_owned(), "Stay here".to_owned()),
            ("a002".to_owned(), "Let's stay a bit.".to_owned()),
            ("o002".to_owned(), "Go home".to_owned()),
            ("t002".to_owned(), "Let's head back.".to_owned()),
        ])],
        calls: 0,
        progress_events: Vec::new(),
    };
    let out2 = run_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        Some(ModelRole::Writing),
        &plan2,
        None,
        Some(saved_en),
        false,
        &cancel,
        &mut host2,
    );
    assert_eq!(out2.checkpoint.jobs[0].status, TranslateChunkStatus::Done);
    assert_eq!(out2.checkpoint.jobs[0].proposals.len(), 8);

    // 4. mark_translate_batch_proposals で採用済み状態を永続化
    let marked = mark_translate_batch_proposals(
        &dir,
        "en",
        &["n001".to_owned()],
        TranslateProposalResolution::Adopted,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        marked.jobs[0]
            .proposals
            .iter()
            .find(|p| p.item.line == "n001")
            .unwrap()
            .resolution,
        TranslateProposalResolution::Adopted
    );

    // 5. 長大シーンのチャンク分割（100 行 → 40 / 40 / 20 行）
    let many: Vec<_> = (0..100)
        .map(|i| scn_lang::i18n::TranslatableLine {
            line_id: format!("l{i:03}"),
            scene_id: "s99".to_owned(),
            file: "story/ch99.scn".to_owned(),
            kind: scn_lang::i18n::TranslatableLineKind::Narrate,
            speaker: None,
            display_name: None,
            style: None,
            text: format!("短文{i}"),
            source_hash: format!("{i:016x}"),
            interpolations: vec![],
        })
        .collect();
    let chunks = split_lines_into_chunks(&many, 40, 2400);
    assert_eq!(chunks.len(), 3);
    assert_eq!(chunks[0].len(), 40);
    assert_eq!(chunks[1].len(), 40);
    assert_eq!(chunks[2].len(), 20);

    clear_translate_batch_checkpoint(&dir, "en").unwrap();
    clear_translate_batch_checkpoint(&dir, "zh-CN").unwrap();
    assert!(
        read_translate_batch_checkpoint(&dir, "en")
            .unwrap()
            .is_none()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t6_11_repair_policy_and_explicit_empty_fail_closed_in_batch() {
    let dir = temp_wave3_project("empty_fail");
    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let mut sources = read_sources(&dir);
    sources.production = ProductionSnapshot::load(&dir, Some("en"), false);
    let conn = dummy_conn(Via::Api, Provider::OpenaiCompatible, true);
    let tasks = ai::effective_tasks_for(&project);
    let tr_base = tasks.iter().find(|t| t.id == "translate_scene").unwrap();
    let cancel = AtomicBool::new(false);

    let plan = plan_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        "en",
        None,
        &TranslateBatchScope::Scene {
            scene_id: "s01".to_owned(),
        },
        TranslateMode::UntranslatedAndStale,
        true,
        None,
        false,
        None,
    )
    .unwrap();
    let mut host = MockTranslateHost {
        root: dir.clone(),
        responses: vec![Ok(vec![])], // ExplicitEmpty `{"translations": []}`
        calls: 0,
        progress_events: Vec::new(),
    };
    let out = run_translate_batch(
        &project, &ir, &sources, tr_base, &conn, None, &plan, None, None, false, &cancel, &mut host,
    );
    assert!(matches!(
        &out.checkpoint.jobs[0].status,
        TranslateChunkStatus::Failed { code, .. } if code == "empty_or_unreadable"
    ));

    // 未使用 import 警告防止確認
    let _ = Path::new(".");
    let _ = RepairPolicy::Once;
    let _ = fs::remove_dir_all(&dir);
}

// =============================================================================
// /tri-review 回帰テスト群（Wave 3 セキュリティ・整合性・状態遷移・パーサ・YAML）
// =============================================================================

#[test]
fn tri_review_value_hash_external_edit_noop_and_strict_undo_coverage() {
    let dir = temp_wave3_project("tri_value_hash");
    let mut ws = Workspace::open(&dir).unwrap();
    let ir = analyze(ws.project());
    let lines = collect_project_lines(&ir);

    // 1. edited_by_user: true で採用すると ai-edited として記録される
    let rep_edited = ws
        .adopt_translations(
            &ir,
            "en",
            &[TranslationAdoptItem {
                line_id: "n001".to_owned(),
                text: "Twilight rooftop (edited).".to_owned(),
                expected_source_hash: lines.get("n001").unwrap().source_hash.clone(),
                expected_current_text: None,
                expected_origin: None,
                allow_replace_protected: false,
                edited_by_user: true,
            }],
            "translate_scene",
            "test-model",
        )
        .unwrap();
    assert_eq!(rep_edited.applied, vec!["n001".to_owned()]);
    let prov1 = read_provenance(&dir).unwrap();
    let (_, counts1) = provenance_production_rows(&dir, &prov1);
    assert_eq!(counts1.ai_edited, 1);
    assert_eq!(counts1.ai, 0);

    // 2. 同一内容の no-op 採用は code="unchanged" でスキップされ、出自も破壊しない
    let noop = ws
        .adopt_translations(
            &ir,
            "en",
            &[TranslationAdoptItem {
                line_id: "n001".to_owned(),
                text: "Twilight rooftop (edited).".to_owned(),
                expected_source_hash: lines.get("n001").unwrap().source_hash.clone(),
                expected_current_text: Some("Twilight rooftop (edited).".to_owned()),
                expected_origin: Some(AI_EDITED.to_owned()),
                allow_replace_protected: true,
                edited_by_user: false,
            }],
            "translate_scene",
            "test-model",
        )
        .unwrap();
    assert!(noop.applied.is_empty());
    assert!(noop.change.is_none());
    assert_eq!(noop.skipped[0].code, "unchanged");

    // 3. 純 AI 訳を採用したあと外部エディタで YAML を書き換えると value_hash 不一致で自動保護される
    let rep_ai = ws
        .adopt_translations(
            &ir,
            "en",
            &[TranslationAdoptItem {
                line_id: "a001".to_owned(),
                text: "Good morning, {=akari.名前}!".to_owned(),
                expected_source_hash: lines.get("a001").unwrap().source_hash.clone(),
                expected_current_text: None,
                expected_origin: None,
                allow_replace_protected: false,
                edited_by_user: false,
            }],
            "translate_scene",
            "test-model",
        )
        .unwrap();
    assert_eq!(rep_ai.applied, vec!["a001".to_owned()]);

    // 外部編集＋source_hash 古化（Stale になっても外部編集済みなので保護対象になるべき）
    let raw = fs::read_to_string(dir.join("i18n/en.yaml")).unwrap();
    let hash_a001 = &lines.get("a001").unwrap().source_hash;
    let edited_yaml = raw
        .replace(
            "Good morning, {=akari.名前}!",
            "Externally polished morning, {=akari.名前}!",
        )
        .replace(hash_a001, "0000000000000000");
    fs::write(dir.join("i18n/en.yaml"), edited_yaml).unwrap();

    // provenance_production_rows が外部編集を ai-edited と分類する
    let prov2 = read_provenance(&dir).unwrap();
    let (rows2, counts2) = provenance_production_rows(&dir, &prov2);
    assert_eq!(counts2.ai, 0);
    assert_eq!(counts2.ai_edited, 2);
    assert_eq!(
        rows2.iter().find(|r| r.key == "a001").unwrap().origin,
        AI_EDITED
    );

    // allow_replace_protected: false では外部編集済み Stale AI 訳を上書きできない
    let blocked = ws
        .adopt_translations(
            &ir,
            "en",
            &[TranslationAdoptItem {
                line_id: "a001".to_owned(),
                text: "New AI draft".to_owned(),
                expected_source_hash: hash_a001.clone(),
                expected_current_text: Some(
                    "Externally polished morning, {=akari.名前}!".to_owned(),
                ),
                expected_origin: None,
                allow_replace_protected: false,
                edited_by_user: false,
            }],
            "translate_scene",
            "test-model",
        )
        .unwrap();
    assert!(blocked.applied.is_empty());
    assert_eq!(blocked.skipped[0].code, "protected_translation");

    // 4. restore_production_file は欠落・重複した prior_provenance を拒否する
    let two_rep = ws
        .adopt_translations(
            &ir,
            "ko",
            &[
                TranslationAdoptItem {
                    line_id: "n001".to_owned(),
                    text: "옥상".to_owned(),
                    expected_source_hash: lines.get("n001").unwrap().source_hash.clone(),
                    expected_current_text: None,
                    expected_origin: None,
                    allow_replace_protected: false,
                    edited_by_user: false,
                },
                TranslationAdoptItem {
                    line_id: "t001".to_owned(),
                    text: "또 지각이야".to_owned(),
                    expected_source_hash: lines.get("t001").unwrap().source_hash.clone(),
                    expected_current_text: None,
                    expected_origin: None,
                    allow_replace_protected: false,
                    edited_by_user: false,
                },
            ],
            "translate_scene",
            "test-model",
        )
        .unwrap();
    let ch = two_rep.change.as_ref().unwrap();
    // 1 件欠落 → 拒否
    assert!(
        ws.restore_production_file(ch, &two_rep.prior_provenance[..1])
            .is_err()
    );
    // 重複キー → 拒否
    let dup = vec![
        two_rep.prior_provenance[0].clone(),
        two_rep.prior_provenance[0].clone(),
    ];
    assert!(ws.restore_production_file(ch, &dup).is_err());
    // 正当な全件指定 → 成功
    ws.restore_production_file(ch, &two_rep.prior_provenance)
        .unwrap();
    assert!(!dir.join("i18n/ko.yaml").exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tri_review_yaml_edge_cases_comments_roundtrip_and_lang_case_collision() {
    let dir = temp_wave3_project("tri_yaml");
    fs::create_dir_all(dir.join("i18n")).unwrap();
    fs::create_dir_all(dir.join("notes")).unwrap();

    // 1. 大文字小文字違いの言語コード衝突（en がある状態で EN を拒否）
    fs::write(dir.join("i18n/en.yaml"), "n001: Dusk.\n").unwrap();
    assert_eq!(ensure_canonical_lang(&dir, "en").unwrap(), "en");
    assert!(ensure_canonical_lang(&dir, "EN").is_err());

    // 2. 重複構造化キーは fail-closed で problem を立てる
    fs::write(
        dir.join("i18n/dup.yaml"),
        "n001:\n  text: first\n  text: second\n",
    )
    .unwrap();
    let dup_tr = read_translations(&dir, "dup").unwrap();
    assert!(dup_tr.problem.is_some());

    fs::write(
        dir.join(COMMENTS_FILE),
        "a001:\n  text: first\n  text: second\n",
    )
    .unwrap();
    let dup_cm = read_comments(&dir);
    assert!(dup_cm.problem.is_some());

    // 3. アポストロフィを含む非引用文字列の行末 `#` コメントを誤って引用扱いせず検知する
    fs::write(
        dir.join(COMMENTS_FILE),
        "a001: Don't go # reviewer note\na002:\nt001:\n  text: keep custom\n  owner: director\n",
    )
    .unwrap();
    let cm = read_comments(&dir);
    assert!(cm.problem.is_none());
    assert!(
        cm.has_comments,
        "apostrophe before # must not mask YAML comment"
    );

    // 4. 別行を更新しても null プレースホルダ（a002:）や独自キー（owner: director）が往復保持される
    set_comment(&dir, "n001", "夕景のモノローグ", Some("収録")).unwrap();
    let saved_raw = fs::read_to_string(dir.join(COMMENTS_FILE)).unwrap();
    assert!(saved_raw.contains("a002:"), "null entry must be preserved");
    assert!(
        saved_raw.contains("owner: director"),
        "custom fields must be preserved"
    );

    // 5. merge_append_comment の部分文字列誤判定修正（「強くしない」に「強く」を追記できる）
    let existing = scn_lang::comments::LineComment {
        text: "強くしない".to_owned(),
        kind: Some("演出".to_owned()),
        updated_at: None,
    };
    let (merged_text, merged_kind) =
        merge_append_comment(&existing, "強く").expect("substring must not suppress append");
    assert_eq!(merged_text, "強くしない\n【収録】強く");
    assert_eq!(merged_kind.as_deref(), Some("演出"));
    // 完全一致行なら冪等にスキップ
    let existing2 = scn_lang::comments::LineComment {
        text: merged_text,
        kind: merged_kind,
        updated_at: None,
    };
    assert!(merge_append_comment(&existing2, "強く").is_none());

    // 6. 全角空白を含む演出命令（{w　0.5}）も警告検知する
    let p = load_project(&dir).unwrap();
    let ir = analyze(&p);
    let lines = collect_project_lines(&ir);
    let w = validate_translation_text(lines.get("n001").unwrap(), "Dusk{w\u{3000}0.5} rooftop.");
    assert!(
        w.iter().any(|m| m.contains("演出命令")),
        "full-width whitespace stage command must trigger warning"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tri_review_source_hash_coalesce_promptless_choice_dup_and_dup_scene_rejection() {
    let dir = temp_wave3_project("tri_ir_edges");

    // 1. {w 0.5} の完全削除（隣接テキストの結合）でも source_hash が変わらない
    let p1 = load_project(&dir).unwrap();
    let ir1 = analyze(&p1);
    let lines1 = collect_project_lines(&ir1);
    let hash_with_wait = lines1.get("t001").unwrap().source_hash.clone();

    let ch01 = fs::read_to_string(dir.join("story/ch01.scn")).unwrap();
    fs::write(dir.join("story/ch01.scn"), ch01.replace("{w 0.5}", "")).unwrap();
    let p2 = load_project(&dir).unwrap();
    let ir2 = analyze(&p2);
    let lines2 = collect_project_lines(&ir2);
    assert_eq!(
        lines2.get("t001").unwrap().source_hash,
        hash_with_wait,
        "removing stage command completely must coalesce adjacent text segments"
    );

    // 2. プロンプト無し @選択 の行ID重複も duplicate_ids に計上される
    fs::write(
        dir.join("story/ch01.scn"),
        "## シーン1 #s01\n灯「おはよう」 ^dup1\n@選択 ^dup1\n- 進む ^opt1\n@end\n",
    )
    .unwrap();
    let p3 = load_project(&dir).unwrap();
    let ir3 = analyze(&p3);
    let lines3 = collect_project_lines(&ir3);
    assert!(lines3.duplicate_ids.contains("dup1"));

    // 3. 重複シーン ID（#s01 が 2 つ）はプランナ・バッチ計画で fail-closed 拒否し、status も二重計上しない
    fs::write(
        dir.join("story/ch01.scn"),
        "## シーン1A #s01\n灯「最初」 ^l001\n\n## シーン1B #s01\n紬「重複」 ^l002\n",
    )
    .unwrap();
    let p4 = load_project(&dir).unwrap();
    let ir4 = analyze(&p4);
    let lines4 = collect_project_lines(&ir4);
    assert!(lines4.duplicate_scene_ids.contains("s01"));
    let st = translation_status(&ir4, &dir, "en").unwrap();
    assert_eq!(st.total_lines, 2);
    assert_eq!(st.scenes.len(), 2);
    assert_eq!(st.scenes[0].total, 1);
    assert_eq!(st.scenes[1].total, 1);

    let mut sources = read_sources(&dir);
    sources.production = ProductionSnapshot::load(&dir, Some("en"), true);
    let tasks = ai::effective_tasks_for(&p4);
    let tr_base = tasks.iter().find(|t| t.id == "translate_scene").unwrap();
    let an_base = tasks.iter().find(|t| t.id == "acting_notes").unwrap();
    let conn = dummy_conn(Via::Api, Provider::OpenaiCompatible, true);

    assert!(
        plan_translation_task(
            &p4,
            &ir4,
            &sources,
            tr_base,
            "s01",
            &TranslateRequest {
                kind: "translate_scene".to_owned(),
                lang: "en".to_owned(),
                lang_label: None,
                mode: TranslateMode::UntranslatedAndStale,
                line_ids: None,
                instructions: None,
            },
            4096,
        )
        .is_err()
    );
    let default_an_req = ActingNotesRequest {
        kind: "acting_notes".to_owned(),
        scope: ActingNotesScope::DialogueOnly,
        only_uncommented: true,
        speakers: None,
        direction: None,
        line_ids: None,
    };
    assert!(
        plan_acting_notes_task(&p4, &ir4, &sources, an_base, "s01", &default_an_req, 4096,)
            .is_err()
    );
    assert!(
        plan_translate_batch(
            &p4,
            &ir4,
            &sources,
            tr_base,
            &conn,
            "en",
            None,
            &TranslateBatchScope::Project,
            TranslateMode::UntranslatedAndStale,
            true,
            None,
            false,
            None,
        )
        .is_err()
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tri_review_chunking_explicit_ids_thinking_strip_corrupt_live_check_and_schemas() {
    let dir = temp_wave3_project("tri_planner");

    // 100 行シーンを作成して >80 行時の next_chunk_line_ids・explicit line_ids 再分割・Fresh 除外を検証
    let mut big_scene = String::from("## 大規模シーン #s01\n");
    for i in 0..100 {
        big_scene.push_str(&format!("灯「セリフ番号{i}です。」 ^ln{i:03}\n"));
    }
    fs::write(dir.join("story/ch01.scn"), &big_scene).unwrap();
    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let lines = collect_project_lines(&ir);

    // ln000 を Fresh 訳にしておく
    fs::create_dir_all(dir.join("i18n")).unwrap();
    fs::write(
        dir.join("i18n/en.yaml"),
        format!(
            "ln000:\n  text: Line 0.\n  source_hash: {}\n",
            lines.get("ln000").unwrap().source_hash
        ),
    )
    .unwrap();

    let mut sources = read_sources(&dir);
    sources.production = ProductionSnapshot::load(&dir, Some("en"), true);
    let tasks = ai::effective_tasks_for(&project);
    let tr_base = tasks.iter().find(|t| t.id == "translate_scene").unwrap();
    let an_base = tasks.iter().find(|t| t.id == "acting_notes").unwrap();

    // 1. 99 件対象 → target=40, remaining=59, next_chunk_line_ids=40
    let ProductionPlanOutcome::Ready(p1) = plan_translation_task(
        &project,
        &ir,
        &sources,
        tr_base,
        "s01",
        &TranslateRequest {
            kind: "translate_scene".to_owned(),
            lang: "en".to_owned(),
            lang_label: None,
            mode: TranslateMode::UntranslatedAndStale,
            line_ids: None,
            instructions: None,
        },
        4096,
    )
    .unwrap() else {
        panic!("expected Ready");
    };
    assert_eq!(p1.target_line_ids.len(), 40);
    assert_eq!(p1.remaining_line_ids.len(), 59);
    assert_eq!(p1.next_chunk_line_ids.len(), 40);
    assert_eq!(p1.next_chunk_line_ids, p1.remaining_line_ids[..40]);

    // 2. explicit line_ids に 59 行＋Fresh 行 ln000 を渡しても：
    //    (a) UntranslatedAndStale で Fresh 行 ln000 は除外
    //    (b) 59 行を丸ごと送らず 40 + 19 に再分割
    let mut explicit = vec!["ln000".to_owned()];
    explicit.extend(p1.remaining_line_ids.clone());
    let ProductionPlanOutcome::Ready(p2) = plan_translation_task(
        &project,
        &ir,
        &sources,
        tr_base,
        "s01",
        &TranslateRequest {
            kind: "translate_scene".to_owned(),
            lang: "en".to_owned(),
            lang_label: None,
            mode: TranslateMode::UntranslatedAndStale,
            line_ids: Some(explicit),
            instructions: None,
        },
        4096,
    )
    .unwrap() else {
        panic!("expected Ready");
    };
    assert!(!p2.target_line_ids.contains(&"ln000".to_owned()));
    assert_eq!(p2.target_line_ids.len(), 40);
    assert_eq!(p2.remaining_line_ids.len(), 19);
    assert_eq!(p2.next_chunk_line_ids.len(), 19);

    // 3. strip_thinking_blocks がパーサ内で先に効き、<think> のみの回答は空扱い・<think> 内偽式は誤警告しない
    let (items_think_only, missing_t, _, _) = parse_translations_report(
        r#"{"translations":[{"line":"ln001","text":"<think>reasoning only</think>"}]}"#,
        p1.task.production_context.as_deref(),
    );
    assert!(items_think_only.is_empty());
    assert!(missing_t.contains(&"ln001".to_owned()));

    let (items_think_clean, _, _, _) = parse_translations_report(
        r#"{"translations":[{"line":"ln001","text":"<think>{=fake}{w 0.5}</think>Line 1."}]}"#,
        p1.task.production_context.as_deref(),
    );
    assert_eq!(items_think_clean.len(), 1);
    assert_eq!(items_think_clean[0].text, "Line 1.");
    assert!(items_think_clean[0].warnings.is_empty());

    // 4. 破損 YAML 時は verify_translation_items_live / verify_acting_note_items_live が全件 adoptable=false にする
    fs::write(dir.join("i18n/en.yaml"), "ln001: [corrupt\n").unwrap();
    let corrupt_tr = read_translations(&dir, "en").unwrap();
    assert!(corrupt_tr.problem.is_some());
    let live_tr = verify_translation_items_live(
        &ir,
        "en",
        &corrupt_tr,
        &read_provenance(&dir).unwrap(),
        &items_think_clean,
    );
    assert!(!live_tr[0].adoptable);

    fs::create_dir_all(dir.join("notes")).unwrap();
    fs::write(dir.join(COMMENTS_FILE), "ln001: [corrupt\n").unwrap();
    let corrupt_cm = read_comments(&dir);
    assert!(corrupt_cm.problem.is_some());
    let an_req_tri = ActingNotesRequest {
        kind: "acting_notes".to_owned(),
        scope: ActingNotesScope::DialogueOnly,
        only_uncommented: true,
        speakers: None,
        direction: None,
        line_ids: None,
    };
    let ProductionPlanOutcome::Ready(an_p) =
        plan_acting_notes_task(&project, &ir, &sources, an_base, "s01", &an_req_tri, 4096).unwrap()
    else {
        panic!("expected Ready");
    };
    let (an_items, _, _) = parse_acting_notes_report(
        r#"{"notes":[{"line":"ln001","emotion":"<think>thinking</think>明るく","tempo":null,"note":"元気に"}]}"#,
        an_p.task.production_context.as_deref(),
    );
    assert_eq!(an_items.len(), 1);
    assert_eq!(an_items[0].emotion.as_deref(), Some("明るく"));
    let live_an =
        verify_acting_note_items_live(&ir, &corrupt_cm, &read_provenance(&dir).unwrap(), &an_items);
    assert!(!live_an[0].adoptable);

    // 5. Translations 0 件応答（対象あり）では履歴レコードに error が記録される
    let empty_outcome = RunOutcome {
        task: "translate_scene".to_owned(),
        scene: Some("s01".to_owned()),
        connection: "test".to_owned(),
        model: "test-model".to_owned(),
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
        missing_line_ids: vec!["ln001".to_owned()],
        acting_notes: vec![],
        unread: vec!["parse failed".to_owned()],
        text: String::new(),
        completion: ai::Completion::default(),
        repaired: false,
        repair_attempted: false,
        fixed_prefix: false,
        input_digest: "abcd".to_owned(),
    };
    let rec = build_history_record(
        &project,
        &ir,
        &p1.task,
        &dummy_conn(Via::Api, Provider::OpenaiCompatible, true),
        None,
        HistoryRecordKind::Normal,
        None,
        &empty_outcome,
        50,
    );
    assert!(rec.error.is_some());

    // 6. Strict Schema 構造検証（additionalProperties: false + 全 properties が required に含まれる）
    fn assert_strict_objects(schema: &serde_json::Value) {
        if let Some(obj) = schema.as_object() {
            if obj.get("type").and_then(|v| v.as_str()) == Some("object") {
                assert_eq!(
                    obj.get("additionalProperties").and_then(|v| v.as_bool()),
                    Some(false)
                );
                if let Some(props) = obj.get("properties").and_then(|v| v.as_object()) {
                    let req: std::collections::BTreeSet<&str> = obj
                        .get("required")
                        .and_then(|v| v.as_array())
                        .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
                        .unwrap_or_default();
                    for k in props.keys() {
                        assert!(req.contains(k.as_str()), "missing required key {k}");
                    }
                    for v in props.values() {
                        assert_strict_objects(v);
                    }
                }
            }
            if let Some(items) = obj.get("items") {
                assert_strict_objects(items);
            }
        }
    }
    for (via, prov) in [
        (Via::Api, Provider::OpenaiCompatible),
        (Via::Codex, Provider::OpenaiCompatible),
    ] {
        let c = dummy_conn(via, prov, true);
        let tr_schema = effective_output_schema(&c, tr_base).unwrap();
        let an_schema = effective_output_schema(&c, an_base).unwrap();
        assert_strict_objects(&tr_schema.schema);
        assert_strict_objects(&an_schema.schema);
    }
    let anth = dummy_conn(Via::Api, Provider::Anthropic, true);
    let tr_anth = effective_output_schema(&anth, tr_base).unwrap();
    let an_anth = effective_output_schema(&anth, an_base).unwrap();
    assert_eq!(tr_anth.schema["additionalProperties"], false);
    assert_eq!(an_anth.schema["additionalProperties"], false);
    let agy = dummy_conn(Via::Agy, Provider::OpenaiCompatible, true);
    assert!(
        effective_output_schema(&agy, tr_base).unwrap().schema["properties"]["translations"]
            .is_object()
    );
    assert!(
        effective_output_schema(&agy, an_base).unwrap().schema["properties"]["notes"].is_object()
    );
    let cc = dummy_conn(Via::ClaudeCode, Provider::Anthropic, true);
    assert!(effective_output_schema(&cc, tr_base).is_none());
    assert!(effective_output_schema(&cc, an_base).is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tri_review_translate_batch_resume_if_stub_instructions_partial_cas_and_cancel() {
    let dir = temp_wave3_project("tri_batch_resume");
    // @もし 分岐の中にだけ台詞があるシーン s02 を追加（スタブ誤判定されてはいけない）
    fs::write(
        dir.join("story/ch01.scn"),
        "## 屋上 #s01\n灯「おはよう」 ^a001\n紬「またね」 ^t001\n\n## 分岐のみ #s02\n@もし flag\n  灯「分岐の台詞」 ^b001\n@end\n",
    )
    .unwrap();
    let project = load_project(&dir).unwrap();
    let ir = analyze(&project);
    let mut sources = read_sources(&dir);
    sources.production = ProductionSnapshot::load(&dir, Some("en"), false);
    let conn = dummy_conn(Via::Api, Provider::OpenaiCompatible, true);
    let tasks = ai::effective_tasks_for(&project);
    let tr_base = tasks.iter().find(|t| t.id == "translate_scene").unwrap();

    // 1. skip_stubs: true でも @もし 内台詞の s02 を含める（2 シーン 2 チャンク）
    let plan1 = plan_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        "en",
        Some("English"),
        &TranslateBatchScope::Project,
        TranslateMode::AllLines,
        true,
        Some("口語調で"),
        false,
        None,
    )
    .unwrap();
    assert_eq!(plan1.target_scenes, 2);
    assert_eq!(plan1.total_chunks, 2);
    assert!(
        plan1
            .disclosure_categories
            .iter()
            .any(|c| c.contains("関係性"))
    );

    // 2. s01 は Partial（a001 だけ返り t001 欠落）、s02 は Done
    let cancel = AtomicBool::new(false);
    let mut host1 = MockTranslateHost {
        root: dir.clone(),
        responses: vec![
            Ok(vec![("a001".to_owned(), "Morning!".to_owned())]),
            Ok(vec![("b001".to_owned(), "Branch line!".to_owned())]),
        ],
        calls: 0,
        progress_events: Vec::new(),
    };
    let out1 = run_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        Some(ModelRole::Writing),
        &plan1,
        plan1.effective_instructions.as_deref(),
        None,
        false,
        &cancel,
        &mut host1,
    );
    assert_eq!(out1.checkpoint.instructions.as_deref(), Some("口語調で"));
    assert_eq!(out1.checkpoint.jobs[1].status, TranslateChunkStatus::Done);

    // a001 を Rejected にマーク（CAS チェック付き）
    assert!(
        mark_translate_batch_proposals_checked(
            &dir,
            "en",
            &["a001".to_owned()],
            TranslateProposalResolution::Rejected,
            Some(&out1.checkpoint.batch_id),
            Some(9999),
        )
        .is_err()
    );
    let cp_marked = mark_translate_batch_proposals_checked(
        &dir,
        "en",
        &["a001".to_owned()],
        TranslateProposalResolution::Rejected,
        Some(&out1.checkpoint.batch_id),
        Some(out1.checkpoint.revision),
    )
    .unwrap()
    .unwrap();

    // 3. 空の指示で再開すると元の指示「口語調で」を引き継ぎ、完了済み s02 はスキップ・s01 は t001 のみ再試行！
    let plan_resume_same = plan_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        "en",
        Some("English"),
        &TranslateBatchScope::Project,
        TranslateMode::AllLines,
        true,
        None,
        true,
        Some(&cp_marked),
    )
    .unwrap();
    assert!(!plan_resume_same.instructions_changed);
    assert_eq!(plan_resume_same.regenerating_done_chunks, 0);
    assert_eq!(plan_resume_same.skipped_chunks, 1);
    assert_eq!(plan_resume_same.partial_retry_chunks, 1);
    assert_eq!(plan_resume_same.total_target_lines, 1);
    assert!(
        plan_resume_same
            .disclosure_categories
            .iter()
            .any(|c| c.contains("関係性")),
        "resumed plan must also disclose relationships"
    );

    // 4. 異なる指示で再開すると instructions_changed=true かつ regenerating_done_chunks=1 が立つ
    let plan_resume_diff = plan_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        "en",
        Some("English"),
        &TranslateBatchScope::Project,
        TranslateMode::AllLines,
        true,
        Some("文語調で"),
        true,
        Some(&cp_marked),
    )
    .unwrap();
    assert!(plan_resume_diff.instructions_changed);
    assert_eq!(plan_resume_diff.regenerating_done_chunks, 1);

    // 5. Partial 再開で一時失敗しても既存の a001 提案と Rejected 状態は保持される
    let mut host_fail = MockTranslateHost {
        root: dir.clone(),
        responses: vec![Err(RunError::Ai(ai::AiError::Timeout))],
        calls: 0,
        progress_events: Vec::new(),
    };
    let out_fail = run_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        Some(ModelRole::Writing),
        &plan_resume_same,
        plan_resume_same.effective_instructions.as_deref(),
        Some(cp_marked),
        false,
        &cancel,
        &mut host_fail,
    );
    assert_eq!(out_fail.checkpoint.jobs[0].proposals.len(), 1);
    assert_eq!(
        out_fail.checkpoint.jobs[0].proposals[0].resolution,
        TranslateProposalResolution::Rejected
    );

    // 6. clear_translate_batch_checkpoint_checked は未採用案あり＆未承認を拒否し、CAS 誤りも拒否する
    let cp_now = read_translate_batch_checkpoint(&dir, "en")
        .unwrap()
        .unwrap();
    assert!(
        clear_translate_batch_checkpoint_checked(
            &dir,
            "en",
            Some(&cp_now.batch_id),
            Some(cp_now.revision),
            false,
        )
        .is_err()
    );
    assert!(
        clear_translate_batch_checkpoint_checked(
            &dir,
            "en",
            Some(&cp_now.batch_id),
            Some(9999),
            true,
        )
        .is_err()
    );
    clear_translate_batch_checkpoint_checked(
        &dir,
        "en",
        Some(&cp_now.batch_id),
        Some(cp_now.revision),
        true,
    )
    .unwrap();
    assert!(
        read_translate_batch_checkpoint(&dir, "en")
            .unwrap()
            .is_none()
    );

    // 7. チャンク間キャンセル時に Cancelled 状態がチェックポイントへ永続化される
    let cancel_now = AtomicBool::new(true);
    let mut host_cancel = MockTranslateHost {
        root: dir.clone(),
        responses: vec![],
        calls: 0,
        progress_events: Vec::new(),
    };
    let out_cancel = run_translate_batch(
        &project,
        &ir,
        &sources,
        tr_base,
        &conn,
        None,
        &plan1,
        plan1.effective_instructions.as_deref(),
        None,
        true,
        &cancel_now,
        &mut host_cancel,
    );
    assert_eq!(
        out_cancel.checkpoint.status,
        TranslateBatchStatus::Cancelled
    );
    let persisted = read_translate_batch_checkpoint(&dir, "en")
        .unwrap()
        .unwrap();
    assert_eq!(persisted.status, TranslateBatchStatus::Cancelled);

    let _ = fs::remove_dir_all(&dir);
}
