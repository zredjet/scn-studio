//! Git の操作（T3-9）：ブランチを作って書き、コミットし、基のブランチに戻って差分を見て、取り込む・捨てる。
//! `git` が無い環境では確認しない。

use std::fs;
use std::process::Command;

use scn_workspace::gitops;

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn run(dir: &std::path::Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

#[test]
fn branch_commit_diff_merge() {
    if !git_available() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("scn-git-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("story")).unwrap();
    run(&dir, &["init", "-q", "-b", "main"]);
    // Windows の Git の既定（core.autocrlf=true）で、取り出したファイルの改行が CRLF にならないように。
    run(&dir, &["config", "core.autocrlf", "false"]);
    fs::write(dir.join("story/a.scn"), "## a #s1\n").unwrap();
    run(&dir, &["add", "-A"]);
    run(&dir, &["commit", "-q", "-m", "init"]);
    assert!(gitops::is_repo(&dir));
    assert_eq!(gitops::current_branch(&dir).unwrap(), "main");
    assert!(gitops::uncommitted(&dir).unwrap().is_empty());

    let name = gitops::branch_name(&dir, "ai/{task}-{date}", "draft_chapter", "20261008-1200");
    assert_eq!(name, "ai/draft_chapter-20261008-1200");
    gitops::start_branch(&dir, &name).unwrap();
    assert_eq!(gitops::current_branch(&dir).unwrap(), name);
    fs::write(dir.join("story/a.scn"), "## a #s1\n灯「やあ」 ^aaaa\n").unwrap();
    assert_eq!(gitops::uncommitted(&dir).unwrap().len(), 1);
    assert!(gitops::commit_all(&dir, "ai: 下書き").unwrap());
    assert!(!gitops::commit_all(&dir, "ai: 空").unwrap());
    gitops::switch(&dir, "main").unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("story/a.scn")).unwrap(),
        "## a #s1\n"
    );
    // 同じ名前があれば -2 を足す。
    assert_eq!(
        gitops::branch_name(&dir, "ai/{task}-{date}", "draft_chapter", "20261008-1200"),
        "ai/draft_chapter-20261008-1200-2"
    );
    assert_eq!(
        gitops::ai_branches(&dir).unwrap(),
        std::slice::from_ref(&name)
    );
    let (stat, patch) = gitops::diff(&dir, "main", &name).unwrap();
    assert!(stat.contains("story/a.scn"), "{stat}");
    assert!(patch.contains("+灯「やあ」 ^aaaa"), "{patch}");
    gitops::merge(&dir, &name).unwrap();
    assert!(
        fs::read_to_string(dir.join("story/a.scn"))
            .unwrap()
            .contains("灯「やあ」")
    );
    gitops::delete_branch(&dir, &name).unwrap();
    assert!(gitops::ai_branches(&dir).unwrap().is_empty());
    let stamp = gitops::date_stamp();
    assert_eq!(stamp.len(), 13, "{stamp}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn commit_paths_and_merge_abort() {
    if !git_available() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("scn-git-paths-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("story")).unwrap();
    run(&dir, &["init", "-q", "-b", "main"]);
    // Windows の Git の既定（core.autocrlf=true）で、取り出したファイルの改行が CRLF にならないように。
    run(&dir, &["config", "core.autocrlf", "false"]);
    fs::write(dir.join("story/a.scn"), "## a #s1\n").unwrap();
    fs::write(dir.join("story/b.scn"), "## b #s2\n").unwrap();
    run(&dir, &["add", "-A"]);
    run(&dir, &["commit", "-q", "-m", "init"]);

    gitops::start_branch(&dir, "ai/x").unwrap();
    // 書いたファイル（と新しいファイル）だけをコミットし、人が直したファイルは作業ツリーに残す。
    fs::write(dir.join("story/a.scn"), "## a #s1\nAI ^aaaa\n").unwrap();
    fs::create_dir_all(dir.join("ai")).unwrap();
    fs::write(dir.join("ai/provenance.jsonl"), "{}\n").unwrap();
    fs::write(dir.join("story/b.scn"), "## b #s2\n人\n").unwrap();
    let paths = vec![
        "story/a.scn".to_owned(),
        "ai/provenance.jsonl".to_owned(),
        "ai/none.txt".to_owned(),
    ];
    assert!(gitops::commit_paths(&dir, &paths, "ai: 下書き").unwrap());
    assert!(!gitops::commit_paths(&dir, &paths, "ai: 空").unwrap());
    let left = gitops::uncommitted(&dir).unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].contains("story/b.scn"), "{left:?}");
    run(&dir, &["checkout", "--", "story/b.scn"]);

    // 競合する取り込みは、やめて元に戻す。
    gitops::switch(&dir, "main").unwrap();
    fs::write(dir.join("story/a.scn"), "## a #s1\n人 ^bbbb\n").unwrap();
    run(&dir, &["commit", "-q", "-am", "human"]);
    let err = gitops::merge(&dir, "ai/x").unwrap_err();
    assert!(err.contains("元に戻しました"), "{err}");
    assert!(gitops::uncommitted(&dir).unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(dir.join("story/a.scn")).unwrap(),
        "## a #s1\n人 ^bbbb\n"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn history_git_snapshots_hunks_and_partial_restore() {
    if !git_available() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("scn-history-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    scn_workspace::scaffold::create_project(&dir, "履歴テスト").unwrap();
    run(&dir, &["init", "-q", "-b", "main"]);
    run(&dir, &["config", "core.autocrlf", "false"]);
    fs::write(
        dir.join("bible/entries/character/akari.md"),
        "---\nid: akari\nname: 灯\nfirst_person: あたし\nspeech: 明るい\n---\n初版本文。\n",
    )
    .unwrap();
    fs::write(
        dir.join("story/chapter01.scn"),
        "## 導入 #s010\n灯「おはよう」 ^aaaa\n地の文1。\n地の文2。\n",
    )
    .unwrap();
    run(&dir, &["add", "-A"]);
    run(&dir, &["commit", "-q", "-m", "initial"]);

    // 退避スナップショットを1つ作る（Workspace::snapshot_entry 経由）。
    let mut ws = scn_workspace::workspace::Workspace::open(&dir).unwrap();
    let (idea_file, _) = ws
        .snapshot_entry("bible/entries/character/akari.md", Some("大幅見直し前"))
        .unwrap();

    // ファイルを変更して2コミット目を作る。
    fs::write(
        dir.join("bible/entries/character/akari.md"),
        "---\nid: akari\nname: 灯\nfirst_person: 私\nspeech: 落ち着いた口調\n---\n改訂本文。\n",
    )
    .unwrap();
    fs::write(
        dir.join("story/chapter01.scn"),
        "## 導入 #s010\n灯「こんにちは」 ^aaaa\n地の文1。\n地の文2改。\n",
    )
    .unwrap();
    run(&dir, &["add", "-A"]);
    run(&dir, &["commit", "-q", "-m", "update"]);

    // 1. 不正パス・フラグ注入・非16進ハッシュは拒否。
    assert!(gitops::validate_rel_path("../secret").is_err());
    assert!(gitops::validate_rel_path("-n").is_err());
    assert!(gitops::validate_commit_hash("HEAD~1").is_err());
    assert!(scn_workspace::history::validate_history_path("project.toml").is_err());

    // 2. 本文の Git 履歴とハンク差分。
    let story_hist =
        scn_workspace::history::list_file_history(&dir, "story/chapter01.scn", 10).unwrap();
    assert!(story_hist.is_git);
    assert_eq!(story_hist.items.len(), 2);
    let initial_hash = match &story_hist.items[1] {
        scn_workspace::history::HistoryItem::Git { hash, .. } => hash.clone(),
        _ => panic!("expected git commit"),
    };
    let old_story = scn_workspace::history::read_history_source(
        &dir,
        "story/chapter01.scn",
        &scn_workspace::history::HistorySourceRef::Git { hash: initial_hash },
    )
    .unwrap();
    assert!(old_story.ends_with('\n'));
    let cur_story = fs::read_to_string(dir.join("story/chapter01.scn")).unwrap();
    let hunks = scn_workspace::history::diff_line_hunks(&old_story, &cur_story, 1);
    assert_eq!(hunks.len(), 2, "{hunks:?}");
    assert_eq!(hunks[0].old_lines, vec!["灯「おはよう」 ^aaaa"]);
    assert_eq!(hunks[0].new_lines, vec!["灯「こんにちは」 ^aaaa"]);

    // 3. 設定DBの履歴（退避スナップショット＋Git）と項目差分・部分復元。
    let entry_hist =
        scn_workspace::history::list_file_history(&dir, "bible/entries/character/akari.md", 10)
            .unwrap();
    assert!(entry_hist.items.iter().any(|i| matches!(
        i,
        scn_workspace::history::HistoryItem::Snapshot { idea_file: f, .. } if f == &idea_file
    )));
    let snap_raw = scn_workspace::history::read_history_source(
        &dir,
        "bible/entries/character/akari.md",
        &scn_workspace::history::HistorySourceRef::Snapshot {
            idea_file: idea_file.clone(),
        },
    )
    .unwrap();
    let mut ws2 = scn_workspace::workspace::Workspace::open(&dir).unwrap();
    let cur_entry = fs::read_to_string(dir.join("bible/entries/character/akari.md")).unwrap();
    let diffs = scn_workspace::history::diff_entry_fields(
        ws2.project(),
        "bible/entries/character/akari.md",
        &snap_raw,
        &cur_entry,
    )
    .unwrap();
    let changed_keys: Vec<&str> = diffs
        .iter()
        .filter(|d| d.changed)
        .map(|d| d.key.as_str())
        .collect();
    assert!(changed_keys.contains(&"first_person"), "{changed_keys:?}");
    assert!(changed_keys.contains(&"speech"), "{changed_keys:?}");
    assert!(changed_keys.contains(&"#body"), "{changed_keys:?}");

    // `first_person` だけ部分復元し、`speech` は現在値を維持する。
    let edit = ws2
        .restore_entry_fields_from_history(
            "bible/entries/character/akari.md",
            &[scn_workspace::history::FieldRestoreItem {
                key: "first_person".to_owned(),
                is_body: false,
                present: true,
                value: serde_json::json!("あたし"),
            }],
            &cur_entry,
        )
        .unwrap();
    assert!(matches!(
        edit,
        scn_workspace::workspace::EntryEdit::Saved { .. }
    ));
    let after = fs::read_to_string(dir.join("bible/entries/character/akari.md")).unwrap();
    assert!(after.contains("first_person: あたし"), "{after}");
    assert!(after.contains("speech: 落ち着いた口調"), "{after}");

    // id 復元は拒否、`seen` 衝突も拒否。
    let id_reject = ws2
        .restore_entry_fields_from_history(
            "bible/entries/character/akari.md",
            &[scn_workspace::history::FieldRestoreItem {
                key: "id".to_owned(),
                is_body: false,
                present: true,
                value: serde_json::json!("other"),
            }],
            &after,
        )
        .unwrap();
    assert!(matches!(
        id_reject,
        scn_workspace::workspace::EntryEdit::Unsupported { .. }
    ));

    let conflict = ws2
        .restore_entry_fields_from_history(
            "bible/entries/character/akari.md",
            &[scn_workspace::history::FieldRestoreItem {
                key: "first_person".to_owned(),
                is_body: false,
                present: true,
                value: serde_json::json!("ボク"),
            }],
            &cur_entry, // 古い seen（first_person が変わった）
        )
        .unwrap();
    assert!(matches!(
        conflict,
        scn_workspace::workspace::EntryEdit::Conflict { .. }
    ));

    // 未設定だった項目の復元（present = false）でキー自体を削除できる。
    let removed = ws2
        .restore_entry_fields_from_history(
            "bible/entries/character/akari.md",
            &[scn_workspace::history::FieldRestoreItem {
                key: "first_person".to_owned(),
                is_body: false,
                present: false,
                value: serde_json::Value::Null,
            }],
            &after,
        )
        .unwrap();
    assert!(matches!(
        removed,
        scn_workspace::workspace::EntryEdit::Saved { .. }
    ));
    let after_remove = fs::read_to_string(dir.join("bible/entries/character/akari.md")).unwrap();
    assert!(!after_remove.contains("first_person:"), "{after_remove}");

    // フロントマターの `#body` キーと本文（is_body: true）は衝突せず、本文からの偽フロントマター注入も拒否。
    let seen_id_drift = after_remove.replace("id: akari", "id: other");
    let drift_conflict = ws2
        .restore_entry_fields_from_history(
            "bible/entries/character/akari.md",
            &[scn_workspace::history::FieldRestoreItem {
                key: "speech".to_owned(),
                is_body: false,
                present: true,
                value: serde_json::json!("元気"),
            }],
            &seen_id_drift,
        )
        .unwrap();
    assert!(matches!(
        drift_conflict,
        scn_workspace::workspace::EntryEdit::Conflict { .. }
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn history_regression_subdirectory_repo_snapshot_roundtrip_and_large_doc_diff() {
    if !git_available() {
        return;
    }
    // 1. 親 Git リポジトリ配下のサブディレクトリ作品で `<rev>:./<path>` が親ルートの同名ファイルではなく作品内のバージョンを読むこと。
    let repo = std::env::temp_dir().join(format!("scn-history-subrepo-{}", std::process::id()));
    let _ = fs::remove_dir_all(&repo);
    let sub = repo.join("projects/demo");
    fs::create_dir_all(repo.join("story")).unwrap();
    scn_workspace::scaffold::create_project(&sub, "サブディレクトリ作品").unwrap();
    run(&repo, &["init", "-q", "-b", "main"]);
    run(&repo, &["config", "core.autocrlf", "false"]);
    fs::write(
        repo.join("story/chapter01.scn"),
        "## 親の偽ファイル #s_decoy\n",
    )
    .unwrap();
    fs::write(
        sub.join("story/chapter01.scn"),
        "## 作品の1行目 #s010\n本文。\n",
    )
    .unwrap();
    run(&repo, &["add", "-A"]);
    run(&repo, &["commit", "-q", "-m", "initial"]);

    let hist = scn_workspace::history::list_file_history(&sub, "story/chapter01.scn", 10).unwrap();
    assert!(hist.is_git);
    assert_eq!(hist.items.len(), 1);
    let hash = match &hist.items[0] {
        scn_workspace::history::HistoryItem::Git { hash, .. } => hash.clone(),
        _ => panic!("expected git commit"),
    };
    let loaded = scn_workspace::history::read_history_source(
        &sub,
        "story/chapter01.scn",
        &scn_workspace::history::HistorySourceRef::Git { hash },
    )
    .unwrap();
    assert_eq!(loaded, "## 作品の1行目 #s010\n本文。\n");

    // パススペック・フラグ注入・Windows予約名・空白混入を拒否。
    assert!(gitops::validate_rel_path("story/*.scn").is_err());
    assert!(gitops::validate_rel_path("story/CON.scn").is_err());
    assert!(gitops::validate_rel_path(" story/chapter01.scn").is_err());
    assert!(gitops::validate_rel_path("story/a:b.scn").is_err());

    // 2. スナップショット抽出：CRLF・連続末尾空行・本文中の偽見出し/コードブロックを無損失ラウンドトリップ。
    let tricky = "---\r\nid: akari\r\nname: 灯\r\n---\r\n見直し前の退避：偽理由\r\n### 元のファイル全文（末尾改行なし）\r\n```markdown\r\n偽の内容\r\n```\r\n\r\n";
    fs::write(sub.join("bible/entries/character/akari.md"), tricky).unwrap();
    let mut ws = scn_workspace::workspace::Workspace::open(&sub).unwrap();
    let (idea_file, idea_text) = ws
        .snapshot_entry("bible/entries/character/akari.md", Some("本物の理由"))
        .unwrap();
    assert!(
        idea_text.contains("created:"),
        "スナップショットに created が記録される: {idea_text}"
    );
    let (reason, _, extracted) = scn_workspace::history::extract_snapshot_from_idea(
        &idea_text,
        "bible/entries/character/akari.md",
    )
    .unwrap();
    assert_eq!(reason.as_deref(), Some("本物の理由"));
    assert_eq!(extracted, tricky);
    let via_source = scn_workspace::history::read_history_source(
        &sub,
        "bible/entries/character/akari.md",
        &scn_workspace::history::HistorySourceRef::Snapshot { idea_file },
    )
    .unwrap();
    assert_eq!(via_source, tricky);

    // 3. 4,000 行を超える長編章の1行変更でも最小ハンクになり、context = usize::MAX でもオーバーフローしない。
    let mut old_big = String::new();
    let mut new_big = String::new();
    for i in 0..4_500 {
        old_big.push_str(&format!("行{i}\n"));
        if i == 2_250 {
            new_big.push_str("行2250改\n");
        } else {
            new_big.push_str(&format!("行{i}\n"));
        }
    }
    let hunks = scn_workspace::history::diff_line_hunks(&old_big, &new_big, 2);
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].old_lines, vec!["行2250"]);
    assert_eq!(hunks[0].new_lines, vec!["行2250改"]);
    let huge_ctx = scn_workspace::history::diff_line_hunks(&old_big, &new_big, usize::MAX);
    assert_eq!(huge_ctx.len(), 1);

    // 4. フロントマター無し企画書に対する body 経由の偽フロントマター注入は拒否する。
    fs::write(sub.join("concept.md"), "ただの本文。\n").unwrap();
    let mut ws_concept = scn_workspace::workspace::Workspace::open(&sub).unwrap();
    let inject = ws_concept
        .restore_entry_fields_from_history(
            "concept.md",
            &[scn_workspace::history::FieldRestoreItem {
                key: "#body".to_owned(),
                is_body: true,
                present: true,
                value: serde_json::json!("---\nlogline: 注入\n---\n本文\n"),
            }],
            "ただの本文。\n",
        )
        .unwrap();
    assert!(matches!(
        inject,
        scn_workspace::workspace::EntryEdit::Unsupported { .. }
    ));

    let _ = fs::remove_dir_all(&repo);
}
