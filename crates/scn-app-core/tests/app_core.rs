//! `scn-app-core` の Tauri 非依存単体・結合テスト（T8-04〜T8-06 / D107）。
//!
//! GUI を起動せず、セッション隔離・二層単調リビジョン・2 段階 `LongTicket`・排他リース・
//! 準備済みプラン＆実制作 Undo 保管庫・実行取消・ファイル監視セッション照合の不変条件を検証する。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use scn_ai as ai;
use scn_app_core::{
    AI_WINDOW, AppCore, AutoTarget, BatchKind, BatchRunning, EditOutcome, EditRequest, EditScope,
    LongReadRequest, MAX_PREPARED_ITEMS, MAX_UNDO_TOKENS, PreparedBatchPlan, PreparedCompareSlot,
    PreparedCompareSnapshot, PreparedTranslateBatchPlan, RevisionBump, RevisionGuard,
    compute_file_fingerprint, compute_non_summary_sources_fingerprint, compute_project_fingerprint,
    next_prepared_seq, refuse_stale_ai_window_story_write,
};
use scn_workspace::workspace::{FileChange, SaveOutcome, Workspace};
use serde_json::json;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "scn-app-core-test-{}-{label}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn create_sample_project(dir: &Path, title: &str, ch1_body: &str) -> Workspace {
    fs::write(
        dir.join("project.toml"),
        format!("title = \"{title}\"\nstart_scene = \"opening\"\n"),
    )
    .unwrap();
    fs::create_dir_all(dir.join("story")).unwrap();
    fs::write(dir.join("story/01_intro.scn"), ch1_body).unwrap();
    fs::write(
        dir.join("story/02_next.scn"),
        "# 第二章\n\n=== next ===\n次の場面。\n",
    )
    .unwrap();
    Workspace::open(dir).unwrap()
}

fn default_ch1() -> &'static str {
    "# 第一章\n\n=== opening ===\n最初の行。\n"
}

fn open_core_with_project(dir: &TempDir) -> (AppCore, u64) {
    let core = AppCore::new();
    let ws = create_sample_project(dir.path(), "テスト作品", default_ch1());
    let switched = core.switch_workspace(ws).unwrap();
    (core, switched.session_id)
}

fn dummy_batch_plan(root: &Path, session_id: u64, owner: &str) -> PreparedBatchPlan {
    let project = Workspace::open(root).unwrap().project().clone();
    let sources = ai::ContextSources::default();
    let seq = next_prepared_seq();
    let plan = ai::BatchPlan {
        plan_id: format!("p-{seq}"),
        batch_id: format!("b-{seq}"),
        expected_checkpoint_revision: None,
        scope: ai::BatchScope::Project,
        task_ids: vec![],
        options: ai::BatchOptions::default(),
        resuming_batch_id: None,
        tasks: vec![],
        jobs: vec![],
        total_jobs: 0,
        run_jobs: 0,
        reused_jobs: 0,
        skipped_fresh_jobs: 0,
        cloud_confirm_tokens: vec![],
    };
    PreparedBatchPlan {
        created_seq: seq,
        session_id,
        root: root.to_owned(),
        owner: owner.to_owned(),
        project,
        sources,
        workspace_fingerprint: "fp".to_owned(),
        non_summary_sources_fingerprint: "src".to_owned(),
        plan,
        existing_checkpoint: None,
    }
}

fn dummy_translate_batch_plan(
    root: &Path,
    session_id: u64,
    owner: &str,
    lang: &str,
) -> PreparedTranslateBatchPlan {
    let project = Workspace::open(root).unwrap().project().clone();
    let base_task = ai::effective_tasks_for(&project)
        .into_iter()
        .next()
        .unwrap();
    let conn = ai::resolve(
        &ai::effective_decls_for(&project.settings)[0],
        &ai::MachineSettings::default(),
    )
    .unwrap_or_else(|_| ai::Connection {
        name: "local".to_owned(),
        provider: ai::Provider::OpenaiCompatible,
        via: ai::Via::Api,
        cli: None,
        base_url: "http://127.0.0.1:11434/v1".to_owned(),
        model: "test-model".to_owned(),
        endpoint: "http://127.0.0.1:11434/v1".to_owned(),
        cloud: false,
        allowed: true,
        confirm_before_send: false,
        context_tokens: 8192,
        output_tokens: Some(2048),
        structured_output: true,
        effort: None,
    });
    let seq = next_prepared_seq();
    let plan = ai::TranslateBatchPlan {
        batch_id: format!("tb-{seq}"),
        lang: lang.to_owned(),
        lang_label: None,
        scope: ai::TranslateBatchScope::Project,
        mode: ai::TranslateMode::UntranslatedAndStale,
        skip_stubs: true,
        resume: false,
        total_chunks: 0,
        pending_chunks: 0,
        skipped_chunks: 0,
        partial_retry_chunks: 0,
        total_target_lines: 0,
        target_scenes: 0,
        execution_signature: "sig".to_owned(),
        model_label: "test-model".to_owned(),
        destination: "local".to_owned(),
        cloud: false,
        confirm_before_send: false,
        has_existing_pending_proposals: false,
        has_yaml_comments: false,
        disclosure_categories: vec![],
        instructions_changed: false,
        regenerating_done_chunks: 0,
        effective_instructions: None,
        expected_existing_batch_id: None,
        expected_existing_revision: None,
        jobs: vec![],
        run_line_ids_by_key: std::collections::BTreeMap::new(),
    };
    PreparedTranslateBatchPlan {
        created_seq: seq,
        session_id,
        root: root.to_owned(),
        owner: owner.to_owned(),
        lang: lang.to_owned(),
        instructions: None,
        project,
        sources: ai::ContextSources::default(),
        base_task,
        conn,
        role: None,
        workspace_fingerprint: "fp".to_owned(),
        non_summary_sources_fingerprint: "src".to_owned(),
        i18n_fingerprint: "i18n".to_owned(),
        plan,
        existing_checkpoint: None,
    }
}

fn dummy_compare_snapshot(
    root: &Path,
    session_id: u64,
    owner: &str,
    slots_count: usize,
) -> PreparedCompareSnapshot {
    let project = Workspace::open(root).unwrap().project().clone();
    let task = ai::effective_tasks_for(&project)
        .into_iter()
        .next()
        .unwrap();
    let slots = (0..slots_count)
        .map(|_| PreparedCompareSlot {
            target: ai::RunTargetOverride::Role {
                role: ai::ModelRole::Fast,
            },
            task: task.clone(),
            connection: Err("dummy".to_owned()),
            digest: None,
            consumed: false,
        })
        .collect();
    PreparedCompareSnapshot {
        created_seq: next_prepared_seq(),
        group_id: format!("cmp-{}", next_prepared_seq()),
        session_id,
        root: root.to_owned(),
        owner: owner.to_owned(),
        scene: None,
        project,
        sources: ai::ContextSources::default(),
        slots,
    }
}

// ---- 1. セッション・初期状態・作品切替 ----

#[test]
fn unopened_core_rejects_read_and_edit_but_allows_read_opt() {
    let core = AppCore::new();
    assert_eq!(core.current_session_id(), 0);
    assert!(core.read_session(None, |_, _| Ok(())).is_err());
    assert!(core.read_session_required(Some(0), |_, _| Ok(())).is_err());
    let opt = core.read_session_opt(|slot| Ok(slot.is_some())).unwrap();
    assert!(!opt);
    let err = core
        .edit_session(
            EditRequest::optional(None, EditScope::BufferOnly),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .unwrap_err();
    assert!(err.contains("開かれていません"));
}

#[test]
fn switch_workspace_bumps_session_resets_revisions_and_clears_state() {
    let dir1 = TempDir::new("switch1");
    let dir2 = TempDir::new("switch2");
    let core = AppCore::new();

    let s1 = core
        .switch_workspace(create_sample_project(dir1.path(), "作品A", default_ch1()))
        .unwrap();
    assert_eq!(s1.session_id, 1);
    assert_eq!(s1.disk_revision, 1);
    assert_eq!(s1.buffer_revision, 1);
    assert_eq!(core.current_session_id(), 1);

    // 進行中 AI 実行・準備プラン・Undo トークン・AI コンテキスト・プレビュー要求を積む
    let (cancel_main, _lease_main) = core.register_ai_run("main", 1).unwrap();
    let (cancel_ai, _lease_ai) = core.register_ai_run(AI_WINDOW, 2).unwrap();
    core.set_ai_context(Some(json!({"screen": "write"})))
        .unwrap();
    core.set_preview_request(Some(json!({"scene": "opening"})))
        .unwrap();
    core.insert_batch_plan("p1".to_owned(), dummy_batch_plan(dir1.path(), 1, "main"))
        .unwrap();
    let undo_tok = core
        .register_production_undo(
            1,
            dir1.path().to_owned(),
            FileChange {
                path: "notes/comments.yaml".to_owned(),
                before: None,
                after: Some("x".to_owned()),
            },
            vec![],
        )
        .unwrap();
    assert!(core.has_production_undo_token(&undo_tok));

    // 版を進めてから作品切替
    let rec = core
        .edit_session(
            EditRequest::required(Some(1), EditScope::BufferOnly),
            |ws, _| {
                ws.set_buffer(
                    "story/01_intro.scn",
                    "# 第一章\n\n=== opening ===\n編集。\n",
                );
                Ok(EditOutcome::buffer(
                    (),
                    vec!["story/01_intro.scn".to_owned()],
                ))
            },
        )
        .unwrap();
    assert_eq!(rec.buffer_revision, 2);

    let s2 = core
        .switch_workspace(create_sample_project(dir2.path(), "作品B", default_ch1()))
        .unwrap();
    assert_eq!(s2.session_id, 2);
    assert_eq!(s2.disk_revision, 1);
    assert_eq!(s2.buffer_revision, 1);
    assert_eq!(core.current_session_id(), 2);
    assert!(cancel_main.load(Ordering::Relaxed));
    assert!(cancel_ai.load(Ordering::Relaxed));
    assert_eq!(core.read_ai_context().unwrap(), None);
    assert_eq!(core.take_preview_request().unwrap(), None);
    assert_eq!(core.prepared_plan_counts(), (0, 0, 0));
    assert!(!core.has_production_undo_token(&undo_tok));
}

#[test]
fn session_check_optional_vs_required() {
    let dir = TempDir::new("sess-check");
    let (core, sid) = open_core_with_project(&dir);

    assert!(core.verify_session(None).is_ok());
    assert!(core.verify_session(Some(sid)).is_ok());
    assert!(core.verify_session(Some(sid + 1)).is_err());

    assert!(core.verify_session_required(None).is_err());
    assert!(core.verify_session_required(Some(sid)).is_ok());
    assert!(core.verify_session_required(Some(sid + 1)).is_err());

    assert!(core.read_session(None, |_, m| Ok(m.session_id)).is_ok());
    assert!(core.read_session(Some(sid + 9), |_, _| Ok(())).is_err());
    assert!(core.read_session_required(None, |_, _| Ok(())).is_err());
    assert!(core.read_session_required(Some(sid), |_, _| Ok(())).is_ok());
}

// ---- 2. 二層単調リビジョン（disk_revision / buffer_revision / ABA 防止） ----

#[test]
fn buffer_noop_does_not_bump_revision_but_change_does() {
    let dir = TempDir::new("buf-rev");
    let (core, sid) = open_core_with_project(&dir);

    let r1 = core
        .edit_session(
            EditRequest::required(Some(sid), EditScope::BufferOnly),
            |ws, _| {
                let changed = ws.text("story/01_intro.scn") != Some(default_ch1());
                if changed {
                    ws.set_buffer("story/01_intro.scn", default_ch1());
                    Ok(EditOutcome::buffer(
                        (),
                        vec!["story/01_intro.scn".to_owned()],
                    ))
                } else {
                    Ok(EditOutcome::unchanged(()))
                }
            },
        )
        .unwrap();
    assert_eq!(r1.buffer_revision, 1);
    assert_eq!(r1.disk_revision, 1);

    let r2 = core
        .edit_session(
            EditRequest::required(Some(sid), EditScope::BufferOnly),
            |ws, _| {
                ws.set_buffer(
                    "story/01_intro.scn",
                    "# 第一章\n\n=== opening ===\n変更後。\n",
                );
                Ok(EditOutcome::buffer(
                    (),
                    vec!["story/01_intro.scn".to_owned()],
                ))
            },
        )
        .unwrap();
    assert_eq!(r2.buffer_revision, 2);
    assert_eq!(r2.disk_revision, 1);
}

#[test]
fn save_and_undo_both_monotonically_increment_disk_revision_preventing_aba() {
    let dir = TempDir::new("aba-undo");
    let (core, sid) = open_core_with_project(&dir);

    // 長時間操作のチケットを A 状態（disk_revision = 1）で発行
    let (ticket_a, _) = core
        .begin_long_read(LongReadRequest::required(Some(sid)), |ws, meta| {
            Ok((ws.project().clone(), meta))
        })
        .unwrap();
    assert_eq!(ticket_a.disk_revision, 1);

    // B 状態へ保存（disk_revision = 2）
    let before = default_ch1().to_owned();
    let r_save = core
        .edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Story {
                    file: Some("story/01_intro.scn".to_owned()),
                },
            ),
            |ws, generator| {
                ws.set_buffer(
                    "story/01_intro.scn",
                    "# 第一章\n\n=== opening ===\nBの本文。\n",
                );
                let out = ws
                    .save("story/01_intro.scn", Some(default_ch1()), generator)
                    .map_err(|e| e.to_string())?;
                let saved_text = match out {
                    SaveOutcome::Saved(s) => s.text,
                    SaveOutcome::Conflict { .. } => panic!("unexpected conflict"),
                };
                Ok(EditOutcome::both(
                    saved_text,
                    vec!["story/01_intro.scn".to_owned()],
                ))
            },
        )
        .unwrap();
    assert_eq!(r_save.disk_revision, 2);
    let saved_b = r_save.payload;

    // Undo で本文を A へ完全復元しても disk_revision は 3 へ単調増加する（1 へ戻らない）
    let r_undo = core
        .edit_session(
            EditRequest::required(Some(sid), EditScope::AllStory),
            |ws, _| {
                let _ = ws
                    .restore_files(&[FileChange {
                        path: "story/01_intro.scn".to_owned(),
                        before: Some(before.clone()),
                        after: Some(saved_b.clone()),
                    }])
                    .map_err(|e| e.to_string())?;
                Ok(EditOutcome::disk((), vec!["story/01_intro.scn".to_owned()]))
            },
        )
        .unwrap();
    assert_eq!(r_undo.disk_revision, 3);

    // 本文が A と同一に戻っていても、古い ticket_a（disk_revision = 1）の Disk CAS コミットは拒否される
    let err = core
        .commit_with_ticket(
            &ticket_a,
            EditScope::Story {
                file: Some("story/01_intro.scn".to_owned()),
            },
            RevisionGuard::Disk,
            |_, _| Ok(EditOutcome::disk((), vec![])),
        )
        .unwrap_err();
    assert!(err.contains("途中で"));
}

#[test]
fn revision_guard_variants_enforce_disk_buffer_and_both() {
    let dir = TempDir::new("rev-guards");
    let (core, sid) = open_core_with_project(&dir);

    let (t_buf, _) = core
        .begin_long_read(LongReadRequest::required(Some(sid)), |_, _| Ok(()))
        .unwrap();
    // バッファのみ更新
    core.edit_session(
        EditRequest::required(Some(sid), EditScope::BufferOnly),
        |ws, _| {
            ws.set_buffer(
                "story/01_intro.scn",
                "# 第一章\n\n=== opening ===\n未保存。\n",
            );
            Ok(EditOutcome::buffer((), vec![]))
        },
    )
    .unwrap();

    // Disk ガードは通る（disk_revision 未変化）、Buffer / Both ガードは失敗する
    assert!(
        core.commit_with_ticket(&t_buf, EditScope::Notes, RevisionGuard::Buffer, |_, _| {
            Ok(EditOutcome::unchanged(()))
        })
        .is_err()
    );
    assert!(
        core.commit_with_ticket(&t_buf, EditScope::Notes, RevisionGuard::Both, |_, _| {
            Ok(EditOutcome::unchanged(()))
        })
        .is_err()
    );
    assert!(
        core.commit_with_ticket(&t_buf, EditScope::Notes, RevisionGuard::Disk, |_, _| {
            Ok(EditOutcome::unchanged(()))
        })
        .is_ok()
    );
    assert!(
        core.commit_with_ticket(&t_buf, EditScope::Notes, RevisionGuard::None, |_, _| {
            Ok(EditOutcome::unchanged(()))
        })
        .is_ok()
    );
}

#[test]
fn post_commit_failure_does_not_leave_disk_revision_unbumped() {
    let dir = TempDir::new("post-commit");
    let (core, sid) = open_core_with_project(&dir);

    // save_file 相当：edit_session でディスク保存が成功した瞬間に disk_revision を確定し、
    // 後続の解析エラーは受領証の版更新を巻き戻さない。
    let receipt = core
        .edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Story {
                    file: Some("story/01_intro.scn".to_owned()),
                },
            ),
            |ws, generator| {
                ws.set_buffer(
                    "story/01_intro.scn",
                    "# 第一章\n\n=== opening ===\n保存済。\n",
                );
                let out = ws
                    .save("story/01_intro.scn", Some(default_ch1()), generator)
                    .map_err(|e| e.to_string())?;
                assert!(matches!(out, SaveOutcome::Saved(_)));
                Ok(EditOutcome {
                    payload: (),
                    changed_files: vec!["story/01_intro.scn".to_owned()],
                    bump: RevisionBump::Disk,
                })
            },
        )
        .unwrap();
    assert_eq!(receipt.disk_revision, 2);

    // 続く解析が失敗したと仮定しても、AppCore 側の disk_revision は 2 のまま維持されている
    let meta = core.read_session(Some(sid), |_, m| Ok(m)).unwrap();
    assert_eq!(meta.disk_revision, 2);
}

// ---- 3. 2 段階 LongTicket・64MB スレッド内コミット・セッション切替拒否 ----

#[test]
fn long_ticket_rejects_after_workspace_switch() {
    let dir1 = TempDir::new("long-s1");
    let dir2 = TempDir::new("long-s2");
    let (core, sid1) = open_core_with_project(&dir1);

    let (ticket, _) = core
        .begin_long_read(LongReadRequest::required(Some(sid1)), |_, _| Ok(()))
        .unwrap();

    core.switch_workspace(create_sample_project(dir2.path(), "作品2", default_ch1()))
        .unwrap();

    let err = core
        .commit_with_ticket(&ticket, EditScope::Notes, RevisionGuard::None, |_, _| {
            Ok(EditOutcome::disk((), vec![]))
        })
        .unwrap_err();
    assert!(err.contains("別の作品フォルダ"));
}

#[test]
fn long_session_runs_compute_outside_lock_and_commits_from_worker_thread() {
    let dir = TempDir::new("long-thread");
    let (core, sid) = open_core_with_project(&dir);
    let core = Arc::new(core);

    let (ticket, text) = core
        .begin_long_read(
            LongReadRequest::required(Some(sid)).with_scope(EditScope::Notes),
            |ws, _| Ok(ws.text("story/01_intro.scn").unwrap().to_owned()),
        )
        .unwrap();

    let core_clone = Arc::clone(&core);
    let receipt = thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            assert!(text.contains("最初の行"));
            core_clone.commit_with_ticket(
                &ticket,
                EditScope::Notes,
                RevisionGuard::Disk,
                |ws, _| {
                    let _ = ws.create_language("en").map_err(|e| e.to_string())?;
                    Ok(EditOutcome::disk("ok", vec!["i18n/en.yaml".to_owned()]))
                },
            )
        })
        .unwrap()
        .join()
        .unwrap()
        .unwrap();

    assert_eq!(receipt.payload, "ok");
    assert_eq!(receipt.disk_revision, 2);
}

// ---- 4. 排他ゲート（AutoLease / BatchLease / EditScope 判定マトリクス） ----

#[test]
fn auto_lease_file_scope_blocks_target_file_only_unless_branch() {
    let dir = TempDir::new("auto-scope");
    let (core, sid) = open_core_with_project(&dir);
    let root = dir.path().to_owned();

    // 非ブランチ・story/01_intro.scn・settings=false
    let lease = core
        .acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root: root.clone(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: false,
            },
        )
        .unwrap();

    // 対象章は拒否・他章は許可・Notes は許可・Settings は許可・BufferOnly は許可
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Story {
                    file: Some("story/01_intro.scn".to_owned())
                }
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
    assert!(
        core.edit_session(
            EditRequest::required(Some(sid), EditScope::AllStory),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Story {
                    file: Some("story/02_next.scn".to_owned())
                }
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
    assert!(
        core.edit_session(
            EditRequest::required(Some(sid), EditScope::Notes),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Settings {
                    path: Some("concept.md".to_owned())
                }
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
    assert!(
        core.edit_session(
            EditRequest::required(Some(sid), EditScope::BufferOnly),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );

    drop(lease);
    // 解放後は対象章も編集できる
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Story {
                    file: Some("story/01_intro.scn".to_owned())
                }
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
}

#[test]
fn auto_lease_branch_and_settings_blocks_all_chapters_notes_and_bible_but_allows_ideas() {
    let dir = TempDir::new("auto-branch");
    let (core, sid) = open_core_with_project(&dir);
    let root = dir.path().to_owned();

    let _lease = core
        .acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root,
                file: "story/01_intro.scn".to_owned(),
                branch: true,
                settings: true,
            },
        )
        .unwrap();

    // ブランチ自律中は別章も Notes も拒否
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Story {
                    file: Some("story/02_next.scn".to_owned())
                }
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
    assert!(
        core.edit_session(
            EditRequest::required(Some(sid), EditScope::Notes),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
    // concept.md と bible/ は拒否、ideas/ は除外されて許可
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Settings {
                    path: Some("concept.md".to_owned())
                }
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Settings {
                    path: Some("ideas/memo.md".to_owned())
                }
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
}

#[test]
fn auto_and_batch_leases_are_mutually_exclusive_and_batch_does_not_block_normal_save() {
    let dir = TempDir::new("auto-batch-excl");
    let (core, sid) = open_core_with_project(&dir);
    let root = dir.path().to_owned();

    let batch_lease = core
        .acquire_batch_lease(BatchRunning {
            kind: BatchKind::Inspect,
            root: root.clone(),
            batch_id: "b1".to_owned(),
            owner: "main".to_owned(),
            run: 1,
        })
        .unwrap();

    // 二重バッチ・同一作品での自律実行は拒否
    assert!(
        core.acquire_batch_lease(BatchRunning {
            kind: BatchKind::Translate {
                lang: "en".to_owned()
            },
            root: root.clone(),
            batch_id: "b2".to_owned(),
            owner: AI_WINDOW.to_owned(),
            run: 2,
        })
        .is_err()
    );
    assert!(
        core.acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root: root.clone(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: false,
            },
        )
        .is_err()
    );
    assert!(core.refuse_during_batch(&root).is_err());

    // バッチ実行中でも通常の章保存（EditScope::Story）は阻害しない（現行規約維持）
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Story {
                    file: Some("story/01_intro.scn".to_owned())
                }
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );

    drop(batch_lease);
    assert!(core.active_batch().unwrap().is_none());

    let auto_lease = core
        .acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root: root.clone(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: false,
            },
        )
        .unwrap();
    // 自律実行中は同一作品の一括バッチを拒否
    assert!(
        core.acquire_batch_lease(BatchRunning {
            kind: BatchKind::Inspect,
            root,
            batch_id: "b3".to_owned(),
            owner: "main".to_owned(),
            run: 3,
        })
        .is_err()
    );
    drop(auto_lease);
    assert!(core.active_auto().unwrap().is_none());
}

#[test]
fn edit_under_auto_lease_rejects_after_workspace_switch() {
    let dir1 = TempDir::new("auto-edit-1");
    let dir2 = TempDir::new("auto-edit-2");
    let (core, sid1) = open_core_with_project(&dir1);

    let lease = core
        .acquire_auto_lease(
            Some(sid1),
            AutoTarget {
                root: dir1.path().to_owned(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: false,
            },
        )
        .unwrap();

    // 切替前は書き込めて disk_revision が進む
    let r = core
        .edit_under_auto_lease(&lease, |ws, _| {
            assert_eq!(ws.root(), dir1.path());
            Ok(EditOutcome::disk((), vec!["story/01_intro.scn".to_owned()]))
        })
        .unwrap();
    assert_eq!(r.disk_revision, 2);

    // 作品切替後は lease のルートと不一致のため拒否される
    core.switch_workspace(create_sample_project(dir2.path(), "作品2", default_ch1()))
        .unwrap();
    assert!(
        core.edit_under_auto_lease(&lease, |_, _| Ok(EditOutcome::unchanged(())))
            .is_err()
    );
    assert!(core.read_under_auto_lease(&lease, |_, _| Ok(())).is_err());
}

// ---- 5. 準備済みプラン＆実制作 Undo 保管庫（上限・clear 分離・消費検証） ----

#[test]
fn prepared_store_evicts_oldest_at_cap_8_and_undo_at_cap_16() {
    let dir = TempDir::new("store-caps");
    let (core, sid) = open_core_with_project(&dir);

    for i in 0..(MAX_PREPARED_ITEMS + 3) {
        core.insert_batch_plan(
            format!("plan-{i}"),
            dummy_batch_plan(dir.path(), sid, "main"),
        )
        .unwrap();
    }
    assert_eq!(core.prepared_plan_counts().0, MAX_PREPARED_ITEMS);
    // 最古の plan-0..2 は追い出され、最新が残る
    assert!(core.take_batch_plan_if("plan-0", |_| Ok(())).is_err());
    assert!(
        core.take_batch_plan_if(&format!("plan-{}", MAX_PREPARED_ITEMS + 2), |_| Ok(()))
            .is_ok()
    );

    let mut tokens = Vec::new();
    for i in 0..(MAX_UNDO_TOKENS + 4) {
        let tok = core
            .register_production_undo(
                sid,
                dir.path().to_owned(),
                FileChange {
                    path: format!("i18n/l{i}.yaml"),
                    before: None,
                    after: Some("x".to_owned()),
                },
                vec![],
            )
            .unwrap();
        tokens.push(tok);
    }
    // 最古 4 件は eviction、最新 16 件は残る
    for tok in &tokens[..4] {
        assert!(!core.has_production_undo_token(tok));
    }
    for tok in &tokens[4..] {
        assert!(core.has_production_undo_token(tok));
    }
}

#[test]
fn clear_all_prepared_preserves_production_undo_tokens_while_switch_clears_them() {
    let dir = TempDir::new("clear-sep");
    let (core, sid) = open_core_with_project(&dir);

    core.insert_batch_plan("bp1".to_owned(), dummy_batch_plan(dir.path(), sid, "main"))
        .unwrap();
    core.insert_compare_snapshot(
        "cmp1".to_owned(),
        dummy_compare_snapshot(dir.path(), sid, AI_WINDOW, 2),
    )
    .unwrap();
    let tok = core
        .register_production_undo(
            sid,
            dir.path().to_owned(),
            FileChange {
                path: "notes/comments.yaml".to_owned(),
                before: None,
                after: Some("a".to_owned()),
            },
            vec![],
        )
        .unwrap();

    // AI 設定変更時の clear_all_prepared では Undo トークンを消さない
    core.clear_all_prepared();
    assert_eq!(core.prepared_plan_counts(), (0, 0, 0));
    assert!(core.has_production_undo_token(&tok));

    // 検証失敗した take_production_undo_if はトークンを消費しない
    assert!(
        core.take_production_undo_if(&tok, |_| Err("mismatch".to_owned()))
            .is_err()
    );
    assert!(core.has_production_undo_token(&tok));

    // 検証成功時は 1 回で消費され、復元すれば戻る
    let entry = core.take_production_undo_if(&tok, |_| Ok(())).unwrap();
    assert!(!core.has_production_undo_token(&tok));
    core.restore_production_undo(tok.clone(), entry);
    assert!(core.has_production_undo_token(&tok));

    // clear_production_undo_tokens で破棄される
    core.clear_production_undo_tokens();
    assert!(!core.has_production_undo_token(&tok));
}

#[test]
fn compare_snapshot_auto_removes_when_all_slots_consumed_and_window_close_cleans_owner() {
    let dir = TempDir::new("cmp-consume");
    let (core, sid) = open_core_with_project(&dir);

    core.insert_compare_snapshot(
        "cmp-main".to_owned(),
        dummy_compare_snapshot(dir.path(), sid, "main", 2),
    )
    .unwrap();
    core.insert_compare_snapshot(
        "cmp-ai".to_owned(),
        dummy_compare_snapshot(dir.path(), sid, AI_WINDOW, 2),
    )
    .unwrap();
    assert_eq!(core.prepared_plan_counts().2, 2);

    // AI ウィンドウクローズ時は AI_WINDOW 所有分だけ消え、main 分は残る
    core.on_ai_window_closed();
    assert_eq!(core.prepared_plan_counts().2, 1);

    // 1 スロット目消費時は残る、2 スロット目消費で自動削除
    core.with_compare_snapshot_mut("cmp-main", |snap| {
        snap.slots[0].consumed = true;
        Ok(())
    })
    .unwrap();
    assert_eq!(core.prepared_plan_counts().2, 1);

    core.with_compare_snapshot_mut("cmp-main", |snap| {
        snap.slots[1].consumed = true;
        Ok(())
    })
    .unwrap();
    assert_eq!(core.prepared_plan_counts().2, 0);
}

// ---- 6. 実行取消・早期取消・ウィンドウ別取消 ----

#[test]
fn early_cancel_takes_effect_on_register_and_window_cancel_is_scoped() {
    let core = AppCore::new();

    // 登録前の取消（early cancel）が登録直後に反映される
    core.cancel_ai_run("main", 42).unwrap();
    let (flag_early, _l1) = core.register_ai_run("main", 42).unwrap();
    assert!(flag_early.load(Ordering::Relaxed));

    // 通常登録とウィンドウ単位取消
    let (flag_main, _l2) = core.register_ai_run("main", 43).unwrap();
    let (flag_ai, _l3) = core.register_ai_run(AI_WINDOW, 43).unwrap();
    assert!(!flag_main.load(Ordering::Relaxed));
    assert!(!flag_ai.load(Ordering::Relaxed));

    core.cancel_runs_for_window(AI_WINDOW);
    assert!(!flag_main.load(Ordering::Relaxed));
    assert!(flag_ai.load(Ordering::Relaxed));

    // AiRunLease の Drop で安全に解除される
    drop(_l2);
    core.cancel_ai_run("main", 43).unwrap();
}

// ---- 7. ファイル監視セッション照合・外部変更取込 ----

#[test]
fn apply_external_changes_drops_stale_watcher_session_and_bumps_disk_revision_on_match() {
    let dir1 = TempDir::new("ext-1");
    let dir2 = TempDir::new("ext-2");
    let (core, sid1) = open_core_with_project(&dir1);

    // 外部編集をディスクに書く
    let ch1 = dir1.path().join("story/01_intro.scn");
    fs::write(&ch1, "# 第一章\n\n=== opening ===\n外部から変更。\n").unwrap();

    // 古い（誤った）セッション ID からの通知は副作用ゼロで破棄される
    let ignored = core
        .apply_external_changes(sid1 + 99, std::slice::from_ref(&ch1))
        .unwrap();
    assert!(ignored.is_none());
    let meta = core.read_session(Some(sid1), |_, m| Ok(m)).unwrap();
    assert_eq!(meta.disk_revision, 1);

    // 正しいセッション ID なら取り込まれ、disk_revision が 2 へ進む
    let batch = core
        .apply_external_changes(sid1, std::slice::from_ref(&ch1))
        .unwrap()
        .unwrap();
    assert_eq!(batch.session_id, sid1);
    assert_eq!(batch.disk_revision, 2);
    assert!(!batch.changes.is_empty());

    // 作品切替後に旧セッション ID の遅延通知が来ても無害に捨てられる
    let s2 = core
        .switch_workspace(create_sample_project(dir2.path(), "作品2", default_ch1()))
        .unwrap();
    fs::write(
        dir2.path().join("story/01_intro.scn"),
        "# 第一章\n\n=== opening ===\n作品2の外部編集。\n",
    )
    .unwrap();
    let stale_after_switch = core
        .apply_external_changes(sid1, &[dir2.path().join("story/01_intro.scn")])
        .unwrap();
    assert!(stale_after_switch.is_none());
    let meta2 = core
        .read_session(Some(s2.session_id), |_, m| Ok(m))
        .unwrap();
    assert_eq!(meta2.disk_revision, 1);
}

// ---- 8. AI 別ウィンドウの古い本文書き込み拒否 ----

#[test]
fn refuse_stale_ai_window_story_write_blocks_dirty_or_mismatched_disk_only_for_ai_window() {
    let dir = TempDir::new("ai-win-stale");
    let (core, sid) = open_core_with_project(&dir);

    // クリーン＆一致なら許可
    core.read_session(Some(sid), |ws, _| {
        refuse_stale_ai_window_story_write(
            AI_WINDOW,
            ws,
            "story/01_intro.scn",
            Some(default_ch1()),
            Some(default_ch1()),
        )
    })
    .unwrap();

    // disk 不一致なら AI_WINDOW は拒否、main は許可
    core.read_session(Some(sid), |ws, _| {
        assert!(
            refuse_stale_ai_window_story_write(
                AI_WINDOW,
                ws,
                "story/01_intro.scn",
                Some("古い内容"),
                Some("古い内容"),
            )
            .is_err()
        );
        refuse_stale_ai_window_story_write(
            "main",
            ws,
            "story/01_intro.scn",
            Some("古い内容"),
            Some("古い内容"),
        )
    })
    .unwrap();

    // dirty 状態なら AI_WINDOW は拒否
    core.edit_session(
        EditRequest::required(Some(sid), EditScope::BufferOnly),
        |ws, _| {
            ws.set_buffer(
                "story/01_intro.scn",
                "# 第一章\n\n=== opening ===\n未保存。\n",
            );
            Ok(EditOutcome::buffer((), vec![]))
        },
    )
    .unwrap();
    core.read_session(Some(sid), |ws, _| {
        assert!(
            refuse_stale_ai_window_story_write(AI_WINDOW, ws, "story/01_intro.scn", None, None)
                .is_err()
        );
        Ok(())
    })
    .unwrap();
}

// ---- 9. フィンガープリントの決定論性・安全性 ----

#[test]
fn fingerprint_detects_changes_and_rejects_traversal() {
    let dir = TempDir::new("fp-test");
    let (core, sid) = open_core_with_project(&dir);

    let fp1 = core
        .read_session(Some(sid), |ws, _| {
            Ok(compute_project_fingerprint(ws.project()))
        })
        .unwrap();
    let fp1_again = core
        .read_session(Some(sid), |ws, _| {
            Ok(compute_project_fingerprint(ws.project()))
        })
        .unwrap();
    assert_eq!(fp1, fp1_again);

    core.edit_session(
        EditRequest::required(Some(sid), EditScope::BufferOnly),
        |ws, _| {
            ws.set_buffer(
                "story/01_intro.scn",
                "# 第一章\n\n=== opening ===\n変化。\n",
            );
            Ok(EditOutcome::buffer((), vec![]))
        },
    )
    .unwrap();
    let fp2 = core
        .read_session(Some(sid), |ws, _| {
            Ok(compute_project_fingerprint(ws.project()))
        })
        .unwrap();
    assert_ne!(fp1, fp2);

    // 存在しないファイルは missing の決定論ハッシュ、パストラバーサルは拒否
    let m1 = compute_file_fingerprint(dir.path(), "i18n/en.yaml").unwrap();
    let m2 = compute_file_fingerprint(dir.path(), "i18n/en.yaml").unwrap();
    assert_eq!(m1, m2);
    assert!(compute_file_fingerprint(dir.path(), "../secret.txt").is_err());
    assert!(compute_file_fingerprint(dir.path(), "").is_err());
}

// ---- 10. 追加カバレッジ（30件超の Tauri 非依存単体・結合テスト） ----

#[test]
fn translate_batch_plan_eviction_validation_and_scoped_clear() {
    let dir1 = TempDir::new("tr-plan-1");
    let dir2 = TempDir::new("tr-plan-2");
    let (core, sid) = open_core_with_project(&dir1);
    let _ws2 = create_sample_project(dir2.path(), "作品2", default_ch1());

    for i in 0..(MAX_PREPARED_ITEMS + 2) {
        core.insert_translate_batch_plan(
            format!("tp-{i}"),
            dummy_translate_batch_plan(dir1.path(), sid, "main", "en"),
        )
        .unwrap();
    }
    assert_eq!(core.prepared_plan_counts().1, MAX_PREPARED_ITEMS);
    // 検証エラーでは消費されない
    let latest_id = format!("tp-{}", MAX_PREPARED_ITEMS + 1);
    assert!(
        core.take_translate_batch_plan_if(&latest_id, |_| Err("bad".to_owned()))
            .is_err()
    );
    assert_eq!(core.prepared_plan_counts().1, MAX_PREPARED_ITEMS);
    // 検証成功で消費される
    assert!(
        core.take_translate_batch_plan_if(&latest_id, |_| Ok(()))
            .is_ok()
    );
    assert_eq!(core.prepared_plan_counts().1, MAX_PREPARED_ITEMS - 1);

    // 言語＆ルート指定の部分クリアは他言語・他ルートを残す
    core.insert_translate_batch_plan(
        "tp-zh".to_owned(),
        dummy_translate_batch_plan(dir1.path(), sid, "main", "zh"),
    )
    .unwrap();
    core.insert_translate_batch_plan(
        "tp-other-root".to_owned(),
        dummy_translate_batch_plan(dir2.path(), sid, "main", "en"),
    )
    .unwrap();
    core.clear_translate_batch_plans_for_root_lang(dir1.path(), "en");
    assert_eq!(core.prepared_plan_counts().1, 2);
}

#[test]
fn clear_batch_plans_for_root_and_for_window_are_isolated() {
    let dir1 = TempDir::new("clr-root-1");
    let dir2 = TempDir::new("clr-root-2");
    let (core, sid) = open_core_with_project(&dir1);
    let _ws2 = create_sample_project(dir2.path(), "作品2", default_ch1());

    core.insert_batch_plan(
        "p-r1-main".to_owned(),
        dummy_batch_plan(dir1.path(), sid, "main"),
    )
    .unwrap();
    core.insert_batch_plan(
        "p-r1-ai".to_owned(),
        dummy_batch_plan(dir1.path(), sid, AI_WINDOW),
    )
    .unwrap();
    core.insert_batch_plan(
        "p-r2-main".to_owned(),
        dummy_batch_plan(dir2.path(), sid, "main"),
    )
    .unwrap();

    core.clear_prepared_for_window(AI_WINDOW);
    assert_eq!(core.prepared_plan_counts().0, 2);

    core.clear_batch_plans_for_root(dir1.path());
    assert_eq!(core.prepared_plan_counts().0, 1);
    assert!(core.take_batch_plan_if("p-r2-main", |_| Ok(())).is_ok());
}

#[test]
fn batch_plan_validation_failure_does_not_consume_plan() {
    let dir = TempDir::new("bp-validate");
    let (core, sid) = open_core_with_project(&dir);
    core.insert_batch_plan("bp-1".to_owned(), dummy_batch_plan(dir.path(), sid, "main"))
        .unwrap();
    assert!(
        core.take_batch_plan_if("bp-1", |_| Err("fingerprint mismatch".to_owned()))
            .is_err()
    );
    assert_eq!(core.prepared_plan_counts().0, 1);
    assert!(core.take_batch_plan_if("bp-1", |_| Ok(())).is_ok());
    assert_eq!(core.prepared_plan_counts().0, 0);
}

#[test]
fn auto_target_on_other_root_does_not_block_current_project() {
    let dir1 = TempDir::new("other-root-1");
    let dir2 = TempDir::new("other-root-2");
    let (core, sid2) = open_core_with_project(&dir2);

    let _lease = core
        .acquire_auto_lease(
            Some(sid2),
            AutoTarget {
                root: dir2.path().to_owned(),
                file: "story/01_intro.scn".to_owned(),
                branch: true,
                settings: true,
            },
        )
        .unwrap();

    // dir1 へ切り替えた後、dir2 向けの自律実行は dir1 の編集・設定・ノートを一切妨げない
    let sid1 = core
        .switch_workspace(create_sample_project(dir1.path(), "作品1", default_ch1()))
        .unwrap()
        .session_id;
    assert!(core.refuse_during_auto(dir1.path(), None).is_ok());
    assert!(core.refuse_settings_during_auto(dir1.path(), None).is_ok());
    assert!(core.refuse_notes_during_branch_auto(dir1.path()).is_ok());
    assert!(
        core.edit_session(
            EditRequest::required(Some(sid1), EditScope::AllStory),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
    // 現在開いている dir1 と異なる root でリース取得しようとしても拒否される
    assert!(
        core.acquire_auto_lease(
            Some(sid1),
            AutoTarget {
                root: dir2.path().to_owned(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: false,
            },
        )
        .is_err()
    );
}

#[test]
fn settings_scope_allows_non_field_files_even_during_settings_auto() {
    let dir = TempDir::new("non-field");
    let (core, sid) = open_core_with_project(&dir);
    let _lease = core
        .acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root: dir.path().to_owned(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: true,
            },
        )
        .unwrap();

    // project.toml などの非フィールドファイルは is_field_file が false なので許可される
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::Settings {
                    path: Some("project.toml".to_owned())
                }
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
    // パス未指定の Settings は安全側で拒否される
    assert!(
        core.edit_session(
            EditRequest::required(Some(sid), EditScope::Settings { path: None }),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
}

#[test]
fn batch_kind_labels_are_human_readable() {
    assert_eq!(BatchKind::Inspect.label(), "一括バッチ点検");
    assert_eq!(
        BatchKind::Translate {
            lang: "en".to_owned()
        }
        .label(),
        "一括翻訳（en）"
    );
}

#[test]
fn long_session_wrapper_commits_and_rejects_stale_session() {
    let dir = TempDir::new("long-wrap");
    let (core, sid) = open_core_with_project(&dir);

    let receipt = core
        .long_session(
            LongReadRequest::required(Some(sid)),
            EditScope::Notes,
            RevisionGuard::Both,
            |ws, meta| Ok((ws.root().to_owned(), meta.disk_revision)),
            |(root, rev)| Ok((root, rev + 10)),
            |ws, _, (root, val)| {
                assert_eq!(ws.root(), root);
                Ok(EditOutcome::disk(
                    val,
                    vec!["notes/comments.yaml".to_owned()],
                ))
            },
        )
        .unwrap();
    assert_eq!(receipt.payload, 11);
    assert_eq!(receipt.disk_revision, 2);

    assert!(
        core.long_session(
            LongReadRequest::required(Some(sid + 1)),
            EditScope::Notes,
            RevisionGuard::None,
            |_, _| Ok(()),
            |()| Ok(()),
            |_, _, ()| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
}

#[test]
fn runtime_control_settings_lock_and_window_caches_roundtrip() {
    let core = AppCore::new();

    let v = core.with_ai_settings_lock(|| Ok(123)).unwrap();
    assert_eq!(v, 123);

    assert_eq!(core.read_ai_context().unwrap(), None);
    core.set_ai_context(Some(json!({"scene": "opening"})))
        .unwrap();
    assert_eq!(
        core.read_ai_context().unwrap(),
        Some(json!({"scene": "opening"}))
    );
    core.clear_ai_context();
    assert_eq!(core.read_ai_context().unwrap(), None);

    assert_eq!(core.take_preview_request().unwrap(), None);
    core.set_preview_request(Some(json!({"start": "opening"})))
        .unwrap();
    assert_eq!(
        core.take_preview_request().unwrap(),
        Some(json!({"start": "opening"}))
    );
    // take は 1 回で消費される
    assert_eq!(core.take_preview_request().unwrap(), None);
}

#[test]
fn early_cancel_caps_at_16_without_panicking_and_ignores_duplicates() {
    let core = AppCore::new();
    for run in 1..=25_u64 {
        core.cancel_ai_run("main", run).unwrap();
        core.cancel_ai_run("main", run).unwrap();
    }
    // 最古の run=1 は押し出され、最新の run=25 は保持されている
    let (f1, _l1) = core.register_ai_run("main", 1).unwrap();
    let (f25, _l25) = core.register_ai_run("main", 25).unwrap();
    assert!(!f1.load(Ordering::Relaxed));
    assert!(f25.load(Ordering::Relaxed));
}

#[test]
fn non_summary_sources_fingerprint_ignores_summary_cache_changes() {
    let mut s1 = ai::ContextSources {
        concept: Some("企画A".to_owned()),
        style: Some("文体A".to_owned()),
        ..ai::ContextSources::default()
    };
    let fp1 = compute_non_summary_sources_fingerprint(&s1);
    s1.summaries.scenes.insert(
        "opening".to_owned(),
        ai::CachedSummary {
            hash: "h".to_owned(),
            summary: "要約".to_owned(),
        },
    );
    let fp2 = compute_non_summary_sources_fingerprint(&s1);
    assert_eq!(fp1, fp2);

    s1.concept = Some("企画B".to_owned());
    let fp3 = compute_non_summary_sources_fingerprint(&s1);
    assert_ne!(fp1, fp3);
}

#[test]
fn external_change_with_no_actual_modification_returns_none_and_keeps_disk_revision() {
    let dir = TempDir::new("ext-noop");
    let (core, sid) = open_core_with_project(&dir);
    let ch1 = dir.path().join("story/01_intro.scn");
    // 同一内容を再通知しても変化ゼロなら None かつ disk_revision 不変
    let res = core.apply_external_changes(sid, &[ch1]).unwrap();
    assert!(res.is_none());
    let meta = core.read_session(Some(sid), |_, m| Ok(m)).unwrap();
    assert_eq!(meta.disk_revision, 1);
}

#[test]
fn ai_window_stale_write_checks_disk_only_when_text_is_none() {
    let dir = TempDir::new("ai-win-disk-only");
    let (core, sid) = open_core_with_project(&dir);
    core.read_session(Some(sid), |ws, _| {
        assert!(
            refuse_stale_ai_window_story_write(
                AI_WINDOW,
                ws,
                "story/01_intro.scn",
                Some(default_ch1()),
                None,
            )
            .is_ok()
        );
        assert!(
            refuse_stale_ai_window_story_write(
                AI_WINDOW,
                ws,
                "story/01_intro.scn",
                Some("stale"),
                None,
            )
            .is_err()
        );
        // 存在しないファイルも AI_WINDOW は拒否
        assert!(
            refuse_stale_ai_window_story_write(AI_WINDOW, ws, "story/missing.scn", None, None,)
                .is_err()
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn concurrent_readers_and_editors_preserve_monotonic_revisions() {
    let dir = TempDir::new("concurrent-rev");
    let (core, sid) = open_core_with_project(&dir);
    let core = Arc::new(core);

    let mut handles = Vec::new();
    for i in 0..8_u32 {
        let c = Arc::clone(&core);
        handles.push(thread::spawn(move || {
            for step in 0..10_u32 {
                let rec = c
                    .edit_session(
                        EditRequest::required(Some(sid), EditScope::BufferOnly),
                        |ws, _| {
                            ws.set_buffer(
                                "story/01_intro.scn",
                                &format!("# 第一章\n\n=== opening ===\nt{i}-{step}。\n"),
                            );
                            Ok(EditOutcome::buffer((), vec![]))
                        },
                    )
                    .unwrap();
                assert!(rec.buffer_revision >= 2);
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let meta = core.read_session(Some(sid), |_, m| Ok(m)).unwrap();
    assert_eq!(meta.buffer_revision, 1 + 8 * 10);
    assert_eq!(meta.disk_revision, 1);
}

#[test]
fn read_session_opt_returns_some_after_switch_and_tracks_revisions() {
    let dir = TempDir::new("read-opt");
    let (core, sid) = open_core_with_project(&dir);
    let meta = core
        .read_session_opt(|slot| Ok(slot.map(|(_, m)| m)))
        .unwrap()
        .unwrap();
    assert_eq!(meta.session_id, sid);
    assert_eq!(meta.disk_revision, 1);
    assert_eq!(meta.buffer_revision, 1);
    assert_eq!(meta.root, dir.path());
}

#[test]
fn begin_long_read_enforces_optional_scope_precheck() {
    let dir = TempDir::new("long-precheck");
    let (core, sid) = open_core_with_project(&dir);
    let _lease = core
        .acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root: dir.path().to_owned(),
                file: "story/01_intro.scn".to_owned(),
                branch: true,
                settings: false,
            },
        )
        .unwrap();

    let err = core
        .begin_long_read(
            LongReadRequest::required(Some(sid)).with_scope(EditScope::Notes),
            |_, _| Ok(()),
        )
        .unwrap_err();
    assert!(err.contains("自律"));
}

#[test]
fn read_under_auto_lease_succeeds_for_matching_root() {
    let dir = TempDir::new("auto-read-ok");
    let (core, sid) = open_core_with_project(&dir);
    let lease = core
        .acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root: dir.path().to_owned(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: false,
            },
        )
        .unwrap();
    let seen_sid = core
        .read_under_auto_lease(&lease, |ws, meta| {
            assert_eq!(ws.root(), dir.path());
            Ok(meta.session_id)
        })
        .unwrap();
    assert_eq!(seen_sid, sid);
}

#[test]
fn edit_request_optional_allows_none_and_rejects_wrong_session() {
    let dir = TempDir::new("opt-req");
    let (core, sid) = open_core_with_project(&dir);

    assert!(
        core.edit_session(
            EditRequest::optional(None, EditScope::BufferOnly),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
    assert!(
        core.edit_session(
            EditRequest::optional(Some(sid), EditScope::BufferOnly),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
    assert!(
        core.edit_session(
            EditRequest::optional(Some(sid + 1), EditScope::BufferOnly),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
}

#[test]
fn duplicate_ai_run_id_in_same_window_is_rejected_while_other_window_allowed() {
    let core = AppCore::new();
    let (_f1, _l1) = core.register_ai_run("main", 100).unwrap();
    // 同一ウィンドウで同じ run 番号は拒否（T6-09/D104 互換）
    assert!(core.register_ai_run("main", 100).is_err());
    // 別ウィンドウなら同じ run 番号でも許可
    let (_f2, _l2) = core.register_ai_run(AI_WINDOW, 100).unwrap();
    drop(_l1);
    // 解放後は再登録できる
    let (_f3, _l3) = core.register_ai_run("main", 100).unwrap();
}

#[test]
fn edit_scope_multi_file_and_combined_settings_story_variants() {
    let dir = TempDir::new("scope-multi");
    let (core, sid) = open_core_with_project(&dir);
    let _lease = core
        .acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root: dir.path().to_owned(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: true,
            },
        )
        .unwrap();

    // StoryFiles に自律対象章が含まれれば拒否、他章のみなら許可
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::StoryFiles(vec![
                    "story/02_next.scn".to_owned(),
                    "story/01_intro.scn".to_owned(),
                ]),
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::StoryFiles(vec!["story/02_next.scn".to_owned()]),
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
    // SettingsFiles に concept.md が含まれれば拒否、ideas のみなら許可
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::SettingsFiles(vec!["ideas/a.md".to_owned(), "concept.md".to_owned()]),
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::SettingsFiles(vec!["ideas/a.md".to_owned()]),
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_ok()
    );
    // SettingsAndStory
    assert!(
        core.edit_session(
            EditRequest::required(
                Some(sid),
                EditScope::SettingsAndStory {
                    settings_path: Some("ideas/a.md".to_owned()),
                    story_file: "story/01_intro.scn".to_owned(),
                },
            ),
            |_, _| Ok(EditOutcome::unchanged(())),
        )
        .is_err()
    );
}

// ---- 11. Wave 2 /tri-review 回帰テスト ----

#[test]
fn auto_lease_rejects_same_path_reopen_aba_and_foreign_app_core() {
    let dir = TempDir::new("auto-aba");
    let (core1, sid1) = open_core_with_project(&dir);
    let lease1 = core1
        .acquire_auto_lease(
            Some(sid1),
            AutoTarget {
                root: dir.path().to_owned(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: false,
            },
        )
        .unwrap();
    assert_eq!(lease1.session_id(), sid1);

    // 同一パスを開き直すと session_id が進み、旧 AutoLease からの読み書きはすべて拒否される
    let sid2 = core1
        .switch_workspace(Workspace::open(dir.path()).unwrap())
        .unwrap()
        .session_id;
    assert_eq!(sid2, sid1 + 1);
    assert!(
        core1
            .edit_under_auto_lease(&lease1, |_, _| Ok(EditOutcome::unchanged(())))
            .is_err()
    );
    assert!(core1.read_under_auto_lease(&lease1, |_, _| Ok(())).is_err());

    // 別 AppCore インスタンスが発行した AutoLease はたとえ同じ session_id・同じ root でも拒否される
    let core2 = AppCore::new();
    let other_sid = core2
        .switch_workspace(Workspace::open(dir.path()).unwrap())
        .unwrap()
        .session_id;
    assert_eq!(other_sid, sid1);
    assert!(
        core2
            .edit_under_auto_lease(&lease1, |_, _| Ok(EditOutcome::unchanged(())))
            .is_err()
    );
    assert!(core2.read_under_auto_lease(&lease1, |_, _| Ok(())).is_err());
}

#[test]
fn execution_gate_normalizes_alias_and_symlink_root_paths() {
    let dir = TempDir::new("gate-norm");
    let (core, sid) = open_core_with_project(&dir);
    let alias_root = dir.path().join(".");

    let _lease = core
        .acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root: alias_root.clone(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: true,
            },
        )
        .unwrap();

    // `.` 付きパスで取得した自律リースでも通常パス側の操作が確実にブロックされる
    assert!(
        core.refuse_during_auto(dir.path(), Some("story/01_intro.scn"))
            .is_err()
    );
    assert!(
        core.refuse_settings_during_auto(dir.path(), Some("concept.md"))
            .is_err()
    );

    #[cfg(unix)]
    {
        let link_parent = TempDir::new("gate-symlink");
        let link_path = link_parent.path().join("alias");
        std::os::unix::fs::symlink(dir.path(), &link_path).unwrap();
        assert!(
            core.refuse_during_auto(&link_path, Some("story/01_intro.scn"))
                .is_err()
        );
        assert!(
            core.acquire_batch_lease(BatchRunning {
                kind: BatchKind::Inspect,
                root: link_path,
                batch_id: "b-sym".to_owned(),
                owner: "main".to_owned(),
                run: 1,
            })
            .is_err()
        );
    }
}

#[test]
fn verify_session_rejects_zero_when_unopened() {
    let core = AppCore::new();
    assert_eq!(core.current_session_id(), 0);
    assert!(core.verify_session(None).is_ok());
    assert!(core.verify_session(Some(0)).is_err());
    assert!(core.verify_session_required(Some(0)).is_err());
    assert!(core.verify_session_required(None).is_err());
}

#[test]
fn edit_and_commit_error_paths_conservatively_bump_both_revisions() {
    let dir = TempDir::new("err-bump");
    let (core, sid) = open_core_with_project(&dir);

    let (ticket, _) = core
        .begin_long_read(LongReadRequest::required(Some(sid)), |_, _| Ok(()))
        .unwrap();
    assert_eq!(ticket.disk_revision, 1);
    assert_eq!(ticket.buffer_revision, 1);

    // edit_session が途中で Err を返しても disk_revision・buffer_revision が両方進む
    let err = core
        .edit_session(
            EditRequest::required(Some(sid), EditScope::BufferOnly),
            |ws, _| {
                ws.set_buffer(
                    "story/01_intro.scn",
                    "# 第一章\n\n=== opening ===\n部分変更。\n",
                );
                Err::<EditOutcome<()>, String>("simulated failure".to_owned())
            },
        )
        .unwrap_err();
    assert_eq!(err, "simulated failure");
    let meta = core.read_session(Some(sid), |_, m| Ok(m)).unwrap();
    assert_eq!(meta.disk_revision, 2);
    assert_eq!(meta.buffer_revision, 2);

    // 古いチケットは Disk / Buffer のいずれのガードでも弾かれる
    assert!(
        core.commit_with_ticket(&ticket, EditScope::Notes, RevisionGuard::Disk, |_, _| {
            Ok(EditOutcome::unchanged(()))
        })
        .is_err()
    );
    assert!(
        core.commit_with_ticket(&ticket, EditScope::Notes, RevisionGuard::Buffer, |_, _| {
            Ok(EditOutcome::unchanged(()))
        })
        .is_err()
    );

    // commit_with_ticket の Err でも両方進む
    let (t2, _) = core
        .begin_long_read(LongReadRequest::required(Some(sid)), |_, _| Ok(()))
        .unwrap();
    assert!(
        core.commit_with_ticket(&t2, EditScope::Notes, RevisionGuard::Both, |_, _| {
            Err::<EditOutcome<()>, String>("commit fail".to_owned())
        })
        .is_err()
    );
    let meta2 = core.read_session(Some(sid), |_, m| Ok(m)).unwrap();
    assert_eq!(meta2.disk_revision, 3);
    assert_eq!(meta2.buffer_revision, 3);

    // edit_under_auto_lease の Err でも両方進む
    let lease = core
        .acquire_auto_lease(
            Some(sid),
            AutoTarget {
                root: dir.path().to_owned(),
                file: "story/01_intro.scn".to_owned(),
                branch: false,
                settings: false,
            },
        )
        .unwrap();
    assert!(
        core.edit_under_auto_lease(&lease, |_, _| {
            Err::<EditOutcome<()>, String>("auto fail".to_owned())
        })
        .is_err()
    );
    let meta3 = core.read_session(Some(sid), |_, m| Ok(m)).unwrap();
    assert_eq!(meta3.disk_revision, 4);
    assert_eq!(meta3.buffer_revision, 4);
}

#[test]
fn apply_external_changes_bumps_buffer_revision_on_reloaded_and_ignores_session_zero() {
    let dir = TempDir::new("ext-buf-rev");
    let (core, sid) = open_core_with_project(&dir);

    let ch1 = dir.path().join("story/01_intro.scn");
    fs::write(&ch1, "# 第一章\n\n=== opening ===\n外部変更で再読込。\n").unwrap();

    // 未初期化セッション ID = 0 は無視する
    assert!(
        core.apply_external_changes(0, std::slice::from_ref(&ch1))
            .unwrap()
            .is_none()
    );

    let (ticket, _) = core
        .begin_long_read(LongReadRequest::required(Some(sid)), |_, _| Ok(()))
        .unwrap();
    let batch = core
        .apply_external_changes(sid, std::slice::from_ref(&ch1))
        .unwrap()
        .unwrap();
    assert_eq!(batch.disk_revision, 2);
    assert_eq!(batch.buffer_revision, 2);

    // クリーン章が外部変更で Reloaded された後は RevisionGuard::Buffer でも古いチケットを拒否する
    assert!(
        core.commit_with_ticket(&ticket, EditScope::Notes, RevisionGuard::Buffer, |_, _| {
            Ok(EditOutcome::unchanged(()))
        })
        .is_err()
    );
}

#[test]
fn switch_workspace_cancels_arbitrary_window_owners_and_guards_production_undo() {
    let dir1 = TempDir::new("sw-arb-1");
    let dir2 = TempDir::new("sw-arb-2");
    let (core, sid1) = open_core_with_project(&dir1);

    let (cancel_preview, _l_prev) = core.register_ai_run("preview", 7).unwrap();
    let (cancel_custom, _l_cust) = core.register_ai_run("custom-win", 8).unwrap();

    let tok = core
        .register_production_undo(
            sid1,
            dir1.path().to_owned(),
            FileChange {
                path: "notes/comments.yaml".to_owned(),
                before: None,
                after: Some("x".to_owned()),
            },
            vec![],
        )
        .unwrap();
    let taken = core.take_production_undo_if(&tok, |_| Ok(())).unwrap();

    // run_production_undo の失敗時はトークンを原子的ロールバックし、成功時は消費して disk_revision を進める
    core.restore_production_undo(tok.clone(), taken);
    assert!(core.has_production_undo_token(&tok));
    let fail_res = core.run_production_undo(Some(sid1), &tok, |_, _| {
        Err::<(), String>("disk busy".to_owned())
    });
    assert!(fail_res.is_err());
    assert!(core.has_production_undo_token(&tok));

    let entry_for_stale = core.take_production_undo_if(&tok, |_| Ok(())).unwrap();

    // 作品切替後は任意オーナー（preview / custom-win）がすべて取消され、旧セッション Undo の復活も拒否される
    core.switch_workspace(create_sample_project(dir2.path(), "作品2", default_ch1()))
        .unwrap();
    assert!(cancel_preview.load(Ordering::Relaxed));
    assert!(cancel_custom.load(Ordering::Relaxed));

    core.restore_production_undo(tok.clone(), entry_for_stale);
    assert!(!core.has_production_undo_token(&tok));
}

#[test]
fn prepared_store_overwrite_existing_key_at_cap_does_not_evict_unrelated_entry() {
    let dir = TempDir::new("store-overwrite");
    let (core, sid) = open_core_with_project(&dir);

    for i in 0..MAX_PREPARED_ITEMS {
        core.insert_batch_plan(
            format!("plan-{i}"),
            dummy_batch_plan(dir.path(), sid, "main"),
        )
        .unwrap();
    }
    assert_eq!(core.prepared_plan_counts().0, MAX_PREPARED_ITEMS);

    // 既存キーを上書きしても別エントリ（最古の plan-0）は追い出されない
    core.insert_batch_plan(
        format!("plan-{}", MAX_PREPARED_ITEMS - 1),
        dummy_batch_plan(dir.path(), sid, "main"),
    )
    .unwrap();
    assert_eq!(core.prepared_plan_counts().0, MAX_PREPARED_ITEMS);
    assert!(core.take_batch_plan_if("plan-0", |_| Ok(())).is_ok());
}

#[test]
fn fingerprint_rejects_nonexistent_parent_traversal_and_absolute_paths() {
    let dir = TempDir::new("fp-traversal");
    let (_core, _sid) = open_core_with_project(&dir);

    assert!(compute_file_fingerprint(dir.path(), "missing_dir/../../etc/passwd").is_err());
    assert!(compute_file_fingerprint(dir.path(), "story/../project.toml").is_err());
    assert!(compute_file_fingerprint(dir.path(), "./project.toml").is_err());
    assert!(compute_file_fingerprint(dir.path(), "/etc/passwd").is_err());
}

#[test]
fn concurrent_readers_and_writers_observe_monotonic_revisions() {
    let dir = TempDir::new("conc-rw");
    let (core, sid) = open_core_with_project(&dir);
    let core = Arc::new(core);

    let mut handles = Vec::new();
    for w in 0..4_u32 {
        let c = Arc::clone(&core);
        handles.push(thread::spawn(move || {
            for step in 0..15_u32 {
                let rec = c
                    .edit_session(
                        EditRequest::required(Some(sid), EditScope::BufferOnly),
                        |ws, _| {
                            ws.set_buffer(
                                "story/01_intro.scn",
                                &format!("# 第一章\n\n=== opening ===\nw{w}-{step}。\n"),
                            );
                            Ok(EditOutcome::buffer((), vec![]))
                        },
                    )
                    .unwrap();
                assert!(rec.buffer_revision >= 2);
            }
        }));
    }
    for _ in 0..4_u32 {
        let c = Arc::clone(&core);
        handles.push(thread::spawn(move || {
            let mut prev_buf = 1_u64;
            let mut prev_disk = 1_u64;
            for _ in 0..40_u32 {
                let meta = c.read_session(Some(sid), |_, m| Ok(m)).unwrap();
                assert!(meta.buffer_revision >= prev_buf);
                assert!(meta.disk_revision >= prev_disk);
                prev_buf = meta.buffer_revision;
                prev_disk = meta.disk_revision;
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let meta = core.read_session(Some(sid), |_, m| Ok(m)).unwrap();
    assert_eq!(meta.buffer_revision, 1 + 4 * 15);
}
