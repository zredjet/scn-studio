//! Phase 7 Wave 2（T7-02〜T7-04、D106）の結合テストおよび /tri-review 回帰テスト：
//! - 既読状態管理（`ai/review.jsonl`）・本文変更による自動未読化・未読 AI 生成ゲート
//! - 未採番 `ai-draft` 行の保存後既読化防止・混在拒否・`up_to_byte`・重複行ID・複数行台詞正規化
//! - シーン要約変更時の下流波及コスト算出（サイクル含む）・決定論的無変化シーン・章ごと抜き取り確認
//! - 3 骨格生成（クラウド確認ダイジェスト・入力予算・ルート横断重複ID・メタ情報注入拒否・終端保持・完全Undo）

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use scn_ai::{
    Connection, Provider, SkeletonRoutePlan, SkeletonScenePlan, StorySkeletonOption,
    StorySkeletonsRequest, Via, anthropic_schema, assemble_story_skeletons_prompt,
    parse_story_skeletons, plan_skeleton_adoption, prepare_story_skeletons, run_story_skeletons,
    story_skeletons_base_schema, story_skeletons_output_schema, strict_schema,
};
use scn_lang::line_id::LineIdGenerator;
use scn_lang::provenance::{AI, AI_EDITED, Provenance, Record, append_provenance, read_provenance};
use scn_lang::review::{
    DEFAULT_UNREAD_CHAR_LIMIT, DEFAULT_UNREAD_SCENE_LIMIT, REVIEW_FILE, SceneReviewKind,
    append_review_records, collect_scene_review_records, comparable_line_text,
    compute_review_summary, detect_static_scenes, line_content_hash, parse_review_log,
    read_review_log, spot_check_scenes, summary_change_impact,
};
use scn_lang::{Project, analyze, load_project};
use scn_workspace::workspace::{FileChange, PlotDraft, Workspace};

fn sample_houkago() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/houkago")
}

struct TempDir(PathBuf);

impl TempDir {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_project(name: &str) -> TempDir {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("scn-review-test-{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(path.join("story")).unwrap();
    fs::create_dir_all(path.join("ai")).unwrap();
    fs::write(
        path.join("project.toml"),
        format!("format_version = 0\ntitle = \"{name}\"\n"),
    )
    .unwrap();
    TempDir(path)
}

fn cloud_connection(confirm_before_send: bool) -> Connection {
    Connection {
        name: "cloud".to_owned(),
        provider: Provider::Anthropic,
        via: Via::Api,
        cli: None,
        endpoint: "https://api.anthropic.com/v1".to_owned(),
        base_url: "https://api.anthropic.com/v1".to_owned(),
        model: "claude-sonnet".to_owned(),
        context_tokens: 100_000,
        output_tokens: Some(4096),
        structured_output: true,
        effort: None,
        cloud: true,
        allowed: true,
        confirm_before_send,
    }
}

#[test]
fn review_log_tracks_hash_and_auto_reverts_unread_on_line_change() {
    let dir = temp_project("review-hash");
    let story_path = dir.path().join("story/chapter01.scn");
    fs::write(
        &story_path,
        concat!(
            "# 第1章\n\n",
            "## 導入 #s01\n",
            "---\n",
            "status: ai-draft\n",
            "route: 共通\n",
            "---\n",
            "　夕焼けが教室を染めていた。 ^aaaa\n",
            "　チャイムが鳴り響く。 ^bbbb\n",
            "-> s02\n\n",
            "## 続き #s02\n",
            "---\n",
            "status: writing\n",
            "route: 共通\n",
            "---\n",
            "　人が書いた行です。 ^cccc\n",
        ),
    )
    .unwrap();

    // aaaa は ai、bbbb は ai-edited（人編集済み）。
    append_provenance(
        dir.path(),
        &[
            Record {
                line: "aaaa".to_owned(),
                origin: AI.to_owned(),
                task: "draft_stub".to_owned(),
                model: "test".to_owned(),
                at: "2027-01-02T00:00:00Z".to_owned(),
                ..Record::default()
            },
            Record {
                line: "bbbb".to_owned(),
                origin: AI_EDITED.to_owned(),
                task: "draft_stub".to_owned(),
                model: "test".to_owned(),
                at: "2027-01-02T00:00:00Z".to_owned(),
                ..Record::default()
            },
        ],
    )
    .unwrap();

    let project = load_project(dir.path()).unwrap();
    let ir = analyze(&project);
    let prov = read_provenance(dir.path()).unwrap();
    let rev = read_review_log(dir.path()).unwrap();

    let s1 = compute_review_summary(&project, &ir, &prov, &rev, 3, 4000);
    assert_eq!(s1.unread_ai_lines, 1);
    assert_eq!(s1.unread_ai_scenes, 1);
    assert_eq!(s1.unread_line_ids, vec!["aaaa".to_owned()]);
    assert_eq!(s1.reviewed_chars + s1.unread_ai_chars, s1.total_chars);
    assert_eq!(s1.scenes[0].kind, SceneReviewKind::PartialUnread);
    assert_eq!(s1.scenes[1].kind, SceneReviewKind::Reviewed);

    // s01 を明示的に既読へ。
    let recs = collect_scene_review_records(
        &project,
        &ir,
        &prov,
        "s01",
        true,
        None,
        "2027-01-02T00:01:00Z",
    )
    .unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].line, "aaaa");
    append_review_records(dir.path(), &recs).unwrap();

    let rev2 = read_review_log(dir.path()).unwrap();
    let s2 = compute_review_summary(&project, &ir, &prov, &rev2, 3, 4000);
    assert_eq!(s2.unread_ai_lines, 0);
    assert_eq!(s2.unread_ai_scenes, 0);
    assert_eq!(s2.reviewed_chars, s2.total_chars);
    assert_eq!(s2.reviewed_line_ids, vec!["aaaa".to_owned()]);
    assert_eq!(s2.scenes[0].kind, SceneReviewKind::Reviewed);

    // 明示的に未読へ戻せる（reviewed = false）。
    let unmark = collect_scene_review_records(
        &project,
        &ir,
        &prov,
        "s01",
        false,
        None,
        "2027-01-02T00:02:00Z",
    )
    .unwrap();
    append_review_records(dir.path(), &unmark).unwrap();
    let rev3 = read_review_log(dir.path()).unwrap();
    let s_unmarked = compute_review_summary(&project, &ir, &prov, &rev3, 3, 4000);
    assert_eq!(s_unmarked.unread_ai_lines, 1);

    // 再既読後に行 aaaa の本文が変わると、同じ行IDでもハッシュ不一致で自動的に未読へ戻る。
    append_review_records(dir.path(), &recs).unwrap();
    let rev4 = read_review_log(dir.path()).unwrap();
    let mutated = fs::read_to_string(&story_path)
        .unwrap()
        .replace("夕焼けが教室を染めていた。", "雨が窓ガラスを叩いていた。");
    fs::write(&story_path, mutated).unwrap();

    let project3 = load_project(dir.path()).unwrap();
    let ir3 = analyze(&project3);
    let s3 = compute_review_summary(&project3, &ir3, &prov, &rev4, 3, 4000);
    assert_eq!(s3.unread_ai_lines, 1);
    assert_eq!(s3.unread_line_ids, vec!["aaaa".to_owned()]);
    assert_ne!(
        line_content_hash("　夕焼けが教室を染めていた。 ^aaaa", Some("aaaa")),
        line_content_hash("　雨が窓ガラスを叩いていた。 ^aaaa", Some("aaaa"))
    );
    assert!(dir.path().join(REVIEW_FILE).exists());
}

#[test]
fn review_regressions_save_ai_draft_stays_unread_mixed_unassigned_multiline_up_to_byte_and_dups() {
    // 1. 複数行台詞の内側にあるスペース無し `^aaaa` は本文であり削らない。
    let a = comparable_line_text("灯「前^aaaa\n後」 ^aaaa", Some("aaaa"));
    let b = comparable_line_text("灯「前\n後」 ^aaaa", Some("aaaa"));
    assert_ne!(a, b);
    assert_eq!(a, "灯「前^aaaa\n後」");

    // 2. status: ai-draft の未採番行を通常保存（Workspace::save）しても自動で既読へ変わらない。
    let dir = temp_project("save-ai-draft");
    let ch = dir.path().join("story/ch01.scn");
    let initial = concat!(
        "# 第1章\n\n",
        "## AI下書き #s01\n",
        "---\n",
        "status: ai-draft\n",
        "route: 共通\n",
        "---\n",
        "　AI が先に書いた行。 ^aaaa\n",
        "　未採番の AI 下書き行。\n",
    );
    fs::write(&ch, initial).unwrap();
    append_provenance(
        dir.path(),
        &[Record {
            line: "aaaa".to_owned(),
            origin: AI.to_owned(),
            task: "draft_stub".to_owned(),
            model: "test".to_owned(),
            at: "2027-01-02T00:00:00Z".to_owned(),
            ..Record::default()
        }],
    )
    .unwrap();

    // 採番済み + 未採番の混在シーンは reviewed=true を拒否（部分既読で黙らない）、reviewed=false は通す。
    let p_before = load_project(dir.path()).unwrap();
    let ir_before = analyze(&p_before);
    let prov_before = read_provenance(dir.path()).unwrap();
    let err = collect_scene_review_records(
        &p_before,
        &ir_before,
        &prov_before,
        "s01",
        true,
        None,
        "2027-01-02T00:00:00Z",
    )
    .unwrap_err();
    assert!(err.contains("行ID"), "{err}");
    let unmark_ok = collect_scene_review_records(
        &p_before,
        &ir_before,
        &prov_before,
        "s01",
        false,
        None,
        "2027-01-02T00:00:00Z",
    )
    .unwrap();
    assert_eq!(unmark_ok.len(), 1);

    // 通常保存して未採番行へ行IDを付けても、未読 AI のまま残る（既読ゲートを素通りしない）。
    let mut ws = Workspace::open(dir.path()).unwrap();
    let mut id_gen = LineIdGenerator::new();
    let saved = ws
        .save("story/ch01.scn", Some(initial), &mut id_gen)
        .unwrap();
    let scn_workspace::workspace::SaveOutcome::Saved(_) = saved else {
        panic!("expected saved");
    };
    let p_after = ws.project().clone();
    let ir_after = analyze(&p_after);
    let prov_after = read_provenance(dir.path()).unwrap();
    let rev_empty = read_review_log(dir.path()).unwrap();
    let sum_after_save =
        compute_review_summary(&p_after, &ir_after, &prov_after, &rev_empty, 3, 4000);
    assert_eq!(sum_after_save.unread_ai_lines, 2);
    assert_eq!(sum_after_save.unread_ai_scenes, 1);

    // up_to_byte が日本語文字の途中バイトなら拒否される。
    let src = &p_after.files[0].text;
    let mid_utf8 = src.find("AI が先に書いた行").unwrap() + 4; // 「が」の途中バイト
    assert!(!src.is_char_boundary(mid_utf8));
    assert!(
        collect_scene_review_records(
            &p_after,
            &ir_after,
            &prov_after,
            "s01",
            true,
            Some(mid_utf8),
            "2027-01-02T00:00:00Z",
        )
        .is_err()
    );

    // 正しい up_to_byte（1行目の終端）なら 1 行目だけ既読になり、2行目は未読のまま残る。
    let line1_end = src.find(" ^aaaa").unwrap() + " ^aaaa".len();
    let partial = collect_scene_review_records(
        &p_after,
        &ir_after,
        &prov_after,
        "s01",
        true,
        Some(line1_end),
        "2027-01-02T00:01:00Z",
    )
    .unwrap();
    assert_eq!(partial.len(), 1);
    assert_eq!(partial[0].line, "aaaa");

    // 全体を明示的に既読化すると 2 行とも既読になる。
    let all = collect_scene_review_records(
        &p_after,
        &ir_after,
        &prov_after,
        "s01",
        true,
        None,
        "2027-01-02T00:02:00Z",
    )
    .unwrap();
    assert_eq!(all.len(), 2);
    append_review_records(dir.path(), &all).unwrap();
    let rev_done = read_review_log(dir.path()).unwrap();
    let sum_done = compute_review_summary(&p_after, &ir_after, &prov_after, &rev_done, 3, 4000);
    assert_eq!(sum_done.unread_ai_lines, 0);
    assert_eq!(sum_done.reviewed_chars, sum_done.total_chars);

    // 3. 重複行ID（E301）で本文が異なる場合は既読化を拒否し、既読集合と未読集合は交差しない。
    let dup_dir = temp_project("dup-line-id");
    fs::write(
        dup_dir.path().join("story/ch01.scn"),
        concat!(
            "# 第1章\n\n",
            "## 重複 #s01\n",
            "---\n",
            "status: ai-draft\n",
            "---\n",
            "　文Aです。 ^dddd\n",
            "　文Bです。 ^dddd\n",
        ),
    )
    .unwrap();
    append_provenance(
        dup_dir.path(),
        &[Record {
            line: "dddd".to_owned(),
            origin: AI.to_owned(),
            task: "draft_stub".to_owned(),
            model: "test".to_owned(),
            at: "2027-01-02T00:00:00Z".to_owned(),
            ..Record::default()
        }],
    )
    .unwrap();
    let dup_proj = load_project(dup_dir.path()).unwrap();
    let dup_ir = analyze(&dup_proj);
    let dup_prov = read_provenance(dup_dir.path()).unwrap();
    let dup_err = collect_scene_review_records(
        &dup_proj,
        &dup_ir,
        &dup_prov,
        "s01",
        true,
        None,
        "2027-01-02T00:00:00Z",
    )
    .unwrap_err();
    assert!(dup_err.contains("E301"), "{dup_err}");
    // 文Aだけハッシュ一致するログがあっても、dddd は未読側に倒れ reviewed_line_ids には入らない。
    let rev_one = parse_review_log(&format!(
        "{{\"line\":\"dddd\",\"content_hash\":\"{}\",\"reviewed\":true,\"at\":\"\"}}\n",
        line_content_hash("　文Aです。 ^dddd", Some("dddd"))
    ));
    let dup_sum = compute_review_summary(&dup_proj, &dup_ir, &dup_prov, &rev_one, 3, 4000);
    assert!(dup_sum.unread_line_ids.contains(&"dddd".to_owned()));
    assert!(!dup_sum.reviewed_line_ids.contains(&"dddd".to_owned()));
    assert_eq!(dup_sum.scenes[0].unread_line_ids, vec!["dddd".to_owned()]);
}

#[test]
fn review_gate_blocks_on_scene_or_char_threshold_and_refuses_unassigned_ai_draft() {
    let project = load_project(&sample_houkago()).unwrap();
    let ir = analyze(&project);
    let prov = read_provenance(&sample_houkago()).unwrap();
    let rev = read_review_log(&sample_houkago()).unwrap();

    // シーン数しきい値でブロック。
    let summary_scenes = compute_review_summary(&project, &ir, &prov, &rev, 2, 999_999);
    assert!(summary_scenes.unread_ai_scenes >= 2);
    assert!(summary_scenes.gate.blocked);
    assert!(summary_scenes.gate.first_unread_scene.is_some());
    assert!(summary_scenes.gate.message.is_some());

    // 文字数しきい値だけでもブロック。
    let summary_chars = compute_review_summary(&project, &ir, &prov, &rev, 999, 10);
    assert!(summary_chars.unread_ai_chars >= 10);
    assert!(summary_chars.gate.blocked);

    // 行IDなしの ai-draft シーンを既読化しようとすると拒否する。
    let err = collect_scene_review_records(
        &project,
        &ir,
        &prov,
        "s013b",
        true,
        None,
        "2027-01-02T00:00:00Z",
    )
    .unwrap_err();
    assert!(err.contains("行ID"), "{err}");
}

#[test]
fn summary_change_impact_cycles_static_scenes_and_spot_check_priorities() {
    // 合成プロジェクト：サイクル・無変化シーン・変化ありシーン（@設定/@呼出/@選択/伏線）・章ごとの抜き取り優先順位を厳密検証。
    let dir = temp_project("graph-static-spot");
    fs::write(
        dir.path().join("story/ch01.scn"),
        concat!(
            "# 第1章\n\n",
            "## 既読AIの静かな部屋 #s01\n",
            "---\n",
            "status: ai-draft\n",
            "route: 共通\n",
            "---\n",
            "　ただ廊下を歩くだけの場面。 ^aaaa\n",
            "-> s02\n\n",
            "## 未読AIの変数変化 #s02\n",
            "---\n",
            "status: ai-draft\n",
            "route: 共通\n",
            "---\n",
            "　秘密の手紙を見つけた。 ^bbbb\n",
            "@設定 found = true\n",
            "-> s03\n\n",
            "## サブルーチン呼出 #s03\n",
            "---\n",
            "status: draft\n",
            "route: 共通\n",
            "---\n",
            "　別処理を呼び出す。 ^cccc\n",
            "@呼出 s04\n",
            "-> s01\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.path().join("story/ch02.scn"),
        concat!(
            "# 第2章\n\n",
            "## サブルーチン本体 #s04\n",
            "---\n",
            "status: ai-draft\n",
            "route: 共通\n",
            "---\n",
            "　返るだけの場面。 ^dddd\n",
            "@戻る\n",
        ),
    )
    .unwrap();
    append_provenance(
        dir.path(),
        &[
            Record {
                line: "aaaa".to_owned(),
                origin: AI.to_owned(),
                task: "draft_stub".to_owned(),
                model: "test".to_owned(),
                at: "2027-01-02T00:00:00Z".to_owned(),
                ..Record::default()
            },
            Record {
                line: "bbbb".to_owned(),
                origin: AI.to_owned(),
                task: "draft_stub".to_owned(),
                model: "test".to_owned(),
                at: "2027-01-02T00:00:00Z".to_owned(),
                ..Record::default()
            },
            Record {
                line: "dddd".to_owned(),
                origin: AI.to_owned(),
                task: "draft_stub".to_owned(),
                model: "test".to_owned(),
                at: "2027-01-02T00:00:00Z".to_owned(),
                ..Record::default()
            },
        ],
    )
    .unwrap();

    // s01 の aaaa だけ既読にする（s02 の bbbb は未読のまま）。
    let project = load_project(dir.path()).unwrap();
    let ir = analyze(&project);
    let prov = read_provenance(dir.path()).unwrap();
    let r_s01 = collect_scene_review_records(
        &project,
        &ir,
        &prov,
        "s01",
        true,
        None,
        "2027-01-02T00:00:00Z",
    )
    .unwrap();
    append_review_records(dir.path(), &r_s01).unwrap();
    let rev = read_review_log(dir.path()).unwrap();

    // s01 -> s02 -> s03 -> s01 のサイクルがあっても無限ループせず下流 3 シーン（s02, s03, s04）を正確に算出。
    let impact = summary_change_impact(&project, &ir, &prov, &rev, "s01").unwrap();
    assert_eq!(impact.downstream_total, 3);
    assert!(impact.downstream_scenes.iter().all(|s| s.scene_id != "s01"));
    assert_eq!(impact.downstream_written_scenes, 3);

    // 決定論的「変化の薄いシーン」検出：s01 と s04 が検出され、@設定のある s02 と @呼出のある s03 は除外。
    let statics = detect_static_scenes(&project, &ir);
    let static_ids: BTreeSet<&str> = statics.iter().map(|s| s.scene_id.as_str()).collect();
    assert!(static_ids.contains("s01"), "s01 must be detected as static");
    assert!(!static_ids.contains("s02"), "s02 has @設定");
    assert!(!static_ids.contains("s03"), "s03 has @呼出");

    // 抜き取り確認：ch01 は既読の s01 ではなく未読の s02 を選び、ch02 は s04 を選ぶ（章ごとに最大 1 件）。
    let summary = compute_review_summary(
        &project,
        &ir,
        &prov,
        &rev,
        DEFAULT_UNREAD_SCENE_LIMIT,
        DEFAULT_UNREAD_CHAR_LIMIT,
    );
    let spots = spot_check_scenes(&summary, &BTreeSet::new());
    assert_eq!(spots.len(), 2);
    assert_eq!(spots[0].chapter_file, "story/ch01.scn");
    assert_eq!(spots[0].scene_id, "s02");
    assert_eq!(spots[1].chapter_file, "story/ch02.scn");
    assert_eq!(spots[1].scene_id, "s04");
}

#[test]
fn story_skeletons_security_dedup_terminal_preservation_cloud_gate_and_full_undo() {
    let base = story_skeletons_base_schema();
    assert!(strict_schema(&base).is_some());
    assert!(anthropic_schema(&base).is_some());

    let conn_confirm = cloud_connection(true);
    assert!(story_skeletons_output_schema(&conn_confirm).is_some());

    let dir = temp_project("skeleton-e2e");
    let ch1_initial = concat!(
        "# 第1章\n\n",
        "## 人のシーン #s010\n",
        "---\n",
        "route: 共通\n",
        "---\n",
        "　行IDのない人間執筆行です。\n",
    );
    fs::write(dir.path().join("story/chapter01.scn"), ch1_initial).unwrap();

    // クラウド送信前確認（confirm_before_send = true）はダイジェスト未確認だとネットワーク前に必ず失敗する。
    let p0 = load_project(dir.path()).unwrap();
    let ir0 = analyze(&p0);
    let req = StorySkeletonsRequest {
        premise: "夏の終わりに幼馴染と向き合う物語".to_owned(),
        route_count: Some(2),
        target_chars: Some(50_000),
        notes: None,
    };
    let prepared = prepare_story_skeletons(&conn_confirm, &p0, &ir0, &req);
    assert!(prepared.cloud && prepared.confirm_before_send);
    assert!(prepared.problem.is_none());
    let (sys, usr) = assemble_story_skeletons_prompt(&p0, &ir0, &req);
    assert!(sys.contains("3 つの全編仮稿"));
    assert!(usr.contains("s010"));

    let cancel = AtomicBool::new(false);
    let err = run_story_skeletons(
        &conn_confirm,
        Some("dummy-key"),
        &p0,
        &ir0,
        &req,
        None,
        Duration::from_secs(5),
        &cancel,
        |_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("確認"), "{err}");

    // ルート名によるフロントマター・シーン注入は plan_skeleton_adoption で必ず拒否される。
    let malicious = StorySkeletonOption {
        title: "攻撃案".to_owned(),
        angle: "a".to_owned(),
        conflict: "c".to_owned(),
        ending_vision: "e".to_owned(),
        routes: vec![SkeletonRoutePlan {
            name: "共通\n---\n勝手な地の文\n## 乗っ取り #s999".to_owned(),
            synopsis: "あらすじ".to_owned(),
            scenes: vec![SkeletonScenePlan {
                id: "s101".to_owned(),
                title: "導入".to_owned(),
                summary: "要約".to_owned(),
                next: vec![],
            }],
        }],
    };
    assert!(plan_skeleton_adoption(&ir0, &BTreeSet::new(), &malicious).is_err());

    // ルート横断で重複ID（s101 が 2 ルートに出現）・既存衝突（s010）・明示終端 next: [] を検証。
    let dup_json = r#"```json
    {
      "skeletons": [
        {
          "title": "案A：別れのカウントダウン",
          "angle": "限られた時間",
          "conflict": "秘密と日常",
          "ending_vision": "見送りと再会",
          "routes": [
            {
              "name": "共通",
              "synopsis": "放課後の屋上で違和感が芽生える。",
              "scenes": [
                { "id": "s010", "title": "新しい導入", "summary": "夕方の廊下で出会う", "next": ["s-101", "s902"] }
              ]
            },
            {
              "name": "灯ルート",
              "synopsis": "秘密を共有して向き合う。",
              "scenes": [
                { "id": "s-101", "title": "告白", "summary": "転校を打ち明ける", "next": [] },
                { "id": "s902", "title": "すれ違い", "summary": "言い出せず帰る", "next": [] }
              ]
            },
            {
              "name": "紬ルート",
              "synopsis": "図書室で本音を知る。",
              "scenes": [
                { "id": "s101", "title": "図書室の約束", "summary": "古い栞を見つける", "next": [] }
              ]
            }
          ]
        }
      ]
    }
    ```"#;
    let (parsed, unread) = parse_story_skeletons(dup_json);
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(parsed.len(), 1);

    let mut existing_syn = BTreeSet::new();
    existing_syn.insert("共通".to_owned());
    let plan = plan_skeleton_adoption(&ir0, &existing_syn, &parsed[0]).unwrap();
    assert_eq!(plan.scenes.len(), 4);
    // 全 4 シーンの ID が厳密に一意（重複した s101 が s101 と s101_2 へ割り当てられる）。
    let unique_ids: BTreeSet<&str> = plan.scenes.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(unique_ids.len(), 4, "{:?}", plan.scenes);
    // s010 の分岐先には @選択 が生成され、終端の s101（告白）は s902 へ勝手につながれない。
    assert!(plan.scenes[0].lines.iter().any(|l| l.starts_with("@選択")));
    assert!(
        plan.scenes[1].lines.is_empty(),
        "explicit terminal next: [] must not fall through to sibling branch: {:?}",
        plan.scenes[1].lines
    );

    // 既存章へ採用：既存の行IDなし人間行（ch1_initial）が 1 バイトも書き換わらないこと + 選択肢のみスタブが未読ゲートを誤発火しないこと。
    let mut ws = Workspace::open(dir.path()).unwrap();
    let mut id_gen = LineIdGenerator::new();
    let written = ws
        .write_skeleton(
            "story/chapter01.scn",
            &plan.scenes,
            None,
            "story_skeletons",
            "test-model",
            &mut id_gen,
        )
        .unwrap();
    assert!(
        written.written.refused.is_none(),
        "{:?}",
        written.written.refused
    );
    let saved_text = written.written.saved.as_ref().unwrap().text.clone();
    assert!(
        saved_text.starts_with(ch1_initial),
        "human-written unnumbered prefix must be preserved byte-for-byte"
    );

    // 採用した選択肢のみスタブは未読 AI ゲートへカウントされない。
    let ir_adopted = analyze(ws.project());
    let prov_adopted = read_provenance(dir.path()).unwrap();
    let sum_adopted = compute_review_summary(
        ws.project(),
        &ir_adopted,
        &prov_adopted,
        &Default::default(),
        1,
        1,
    );
    assert_eq!(sum_adopted.unread_ai_scenes, 0);
    assert!(!sum_adopted.gate.blocked);

    // あらすじ書き込み＋Undo（restore_files_with_provenance）で章・あらすじ・出自がすべて元に戻る。
    let mut changes = vec![FileChange {
        path: "story/chapter01.scn".to_owned(),
        before: Some(ch1_initial.to_owned()),
        after: Some(saved_text),
    }];
    let mut prior_fields = Vec::new();
    for (route, body) in &plan.synopses {
        let PlotDraft::Written {
            file,
            before,
            text,
            prior_provenance,
        } = ws
            .write_plot_draft(Some(route), body, false, "story_skeletons", "test-model")
            .unwrap()
        else {
            panic!("expected synopsis written for {route}");
        };
        changes.push(FileChange {
            path: file,
            before,
            after: Some(text),
        });
        if let Some(pf) = prior_provenance {
            prior_fields.push(pf);
        }
    }
    assert_eq!(plan.synopses.len(), 2);
    ws.restore_files_with_provenance(&changes, &written.prior_provenance, &prior_fields)
        .unwrap();
    assert_eq!(ws.text("story/chapter01.scn"), Some(ch1_initial));
    for ch in changes.iter().skip(1) {
        assert!(
            !dir.path().join(&ch.path).exists(),
            "{} must be deleted on undo",
            ch.path
        );
    }

    // 新章作成への採用と完全 Undo（before: None の章削除 + 外部変更保護）を検証。
    let new_ch = ws.add_chapter("chapter02").unwrap();
    let plan2 =
        plan_skeleton_adoption(&analyze(ws.project()), &BTreeSet::new(), &parsed[0]).unwrap();
    let w2 = ws
        .write_skeleton(
            &new_ch,
            &plan2.scenes,
            None,
            "story_skeletons",
            "test-model",
            &mut id_gen,
        )
        .unwrap();
    let after2 = w2.written.saved.as_ref().unwrap().text.clone();
    ws.restore_files_with_provenance(
        &[FileChange {
            path: new_ch.clone(),
            before: None,
            after: Some(after2),
        }],
        &w2.prior_provenance,
        &[],
    )
    .unwrap();
    assert!(!dir.path().join(&new_ch).exists());
    assert!(ws.text(&new_ch).is_none());

    // delete_chapter_if_unchanged は外部で人が書き込んだ章を絶対に消さない。
    let guarded = ws.add_chapter("chapter03").unwrap();
    fs::write(dir.path().join(&guarded), "人が外部エディタで書いた内容\n").unwrap();
    assert!(ws.delete_chapter_if_unchanged(&guarded, "").is_err());
    assert!(dir.path().join(&guarded).exists());

    // 空プロジェクトでもパニックしない。
    let empty = Project::default();
    let empty_ir = analyze(&empty);
    let empty_summary = compute_review_summary(
        &empty,
        &empty_ir,
        &Provenance::default(),
        &Default::default(),
        3,
        4000,
    );
    assert_eq!(empty_summary.total_chars, 0);
    assert!(!empty_summary.gate.blocked);
}
