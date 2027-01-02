//! IPC DTO の TypeScript 型エクスポートと実 JSON 契約検証（T8-06 / D107）。
//!
//! - `SCN_TS_EXPORT_DIR` が指定されている場合はそのディレクトリへ `.ts` 型定義を出力する（`scripts/gen-ipc-types.mjs` 経由）。
//! - 未指定の通常テスト実行時は一時ディレクトリへ出力して検証後に削除し、リポジトリを汚さない。
//! - 実値 JSON シリアライズで `null` / 省略フィールド / tagged enum / JavaScript 安全整数（`< 2^53`）を検証する。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use scn_app_core::dto::{
    AiHistoryDetailDto, CommitMetaDto, DevSettingsDto, HistoryDeleteDto, ImpactSceneEntry,
    JS_MAX_SAFE_INTEGER, MarkSceneReviewedDto, PreparedStorySkeletons, ReviewSummary,
    SceneReviewKind, SceneReviewStatus, SessionMetaDto, SkeletonAdoptionPlan, SkeletonRoutePlan,
    SkeletonScene, SkeletonScenePlan, Span, SpotCheckCandidate, StaticSceneFinding,
    StaticScenesReportDto, StorySkeletonOption, StorySkeletonsRequest, StorySkeletonsResult,
    SummaryChangeImpact, UnreadGateStatus, Usage, WorkspaceChangedEventDto,
};
use serde_json::{Value, json};
use ts_rs::{Config, TS};

fn export_dir_and_cleanup() -> (PathBuf, bool) {
    if let Ok(dir) = std::env::var("SCN_TS_EXPORT_DIR")
        && !dir.trim().is_empty()
    {
        let p = PathBuf::from(dir);
        fs::create_dir_all(&p).unwrap();
        return (p, false);
    }
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let p = std::env::temp_dir().join(format!(
        "scn-ts-export-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    (p, true)
}

fn collect_ts_files_recursive(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_ts_files_recursive(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("ts") {
            out.push(path);
        }
    }
}

#[test]
fn export_ipc_dto_bindings() {
    let (out_dir, cleanup) = export_dir_and_cleanup();
    let cfg = Config::default().with_out_dir(&out_dir);

    CommitMetaDto::export_all(&cfg).unwrap();
    SessionMetaDto::export_all(&cfg).unwrap();
    MarkSceneReviewedDto::export_all(&cfg).unwrap();
    StaticScenesReportDto::export_all(&cfg).unwrap();
    HistoryDeleteDto::export_all(&cfg).unwrap();
    DevSettingsDto::export_all(&cfg).unwrap();
    AiHistoryDetailDto::export_all(&cfg).unwrap();
    WorkspaceChangedEventDto::export_all(&cfg).unwrap();
    ReviewSummary::export_all(&cfg).unwrap();
    SceneReviewStatus::export_all(&cfg).unwrap();
    SceneReviewKind::export_all(&cfg).unwrap();
    UnreadGateStatus::export_all(&cfg).unwrap();
    ImpactSceneEntry::export_all(&cfg).unwrap();
    SummaryChangeImpact::export_all(&cfg).unwrap();
    StaticSceneFinding::export_all(&cfg).unwrap();
    SpotCheckCandidate::export_all(&cfg).unwrap();
    Usage::export_all(&cfg).unwrap();
    SkeletonScene::export_all(&cfg).unwrap();
    StorySkeletonsRequest::export_all(&cfg).unwrap();
    SkeletonScenePlan::export_all(&cfg).unwrap();
    SkeletonRoutePlan::export_all(&cfg).unwrap();
    StorySkeletonOption::export_all(&cfg).unwrap();
    PreparedStorySkeletons::export_all(&cfg).unwrap();
    StorySkeletonsResult::export_all(&cfg).unwrap();
    SkeletonAdoptionPlan::export_all(&cfg).unwrap();
    Span::export_all(&cfg).unwrap();

    // 生成されたすべての .ts ファイル（サブディレクトリ serde_json/ 等も含む）に bigint が漏れていないことを検証する（JS number 契約）
    let mut ts_files = Vec::new();
    collect_ts_files_recursive(&out_dir, &mut ts_files);
    for path in &ts_files {
        let text = fs::read_to_string(path).unwrap();
        assert!(
            !text.contains("bigint"),
            "{} に意図しない bigint が含まれています:\n{text}",
            path.display()
        );
    }
    assert!(
        ts_files.len() >= 25,
        "生成ファイル数が不足しています: {}",
        ts_files.len()
    );

    if cleanup {
        let _ = fs::remove_dir_all(&out_dir);
    }
}

#[test]
fn real_serialized_dto_contracts_and_safe_integer_bounds() {
    let commit = CommitMetaDto {
        session_id: 1,
        disk_revision: 2,
        buffer_revision: 3,
        changed_files: vec!["story/01_intro.scn".to_owned()],
    };
    let commit_val = serde_json::to_value(&commit).unwrap();
    assert_eq!(commit_val["session_id"], json!(1));
    assert_eq!(commit_val["disk_revision"], json!(2));
    assert_eq!(commit_val["buffer_revision"], json!(3));
    assert!(commit.session_id <= JS_MAX_SAFE_INTEGER);

    let mark = MarkSceneReviewedDto {
        updated: 2,
        summary: ReviewSummary {
            total_chars: 120,
            reviewed_chars: 100,
            unread_ai_chars: 20,
            unread_ai_lines: 1,
            unread_ai_scenes: 1,
            unread_line_ids: vec!["ab12".to_owned()],
            reviewed_line_ids: vec!["cd34".to_owned()],
            scenes: vec![SceneReviewStatus {
                scene_id: "opening".to_owned(),
                title: "冒頭".to_owned(),
                file: "story/01_intro.scn".to_owned(),
                route: None,
                total_chars: 120,
                reviewed_chars: 100,
                unread_ai_chars: 20,
                unread_ai_lines: 1,
                reviewed_ai_lines: 1,
                has_unassigned_ai_lines: false,
                ai_line_ids: vec!["ab12".to_owned(), "cd34".to_owned()],
                unread_line_ids: vec!["ab12".to_owned()],
                kind: SceneReviewKind::PartialUnread,
            }],
            gate: UnreadGateStatus {
                blocked: false,
                unread_scenes: 1,
                unread_chars: 20,
                scene_limit: 3,
                char_limit: 4000,
                first_unread_scene: Some("opening".to_owned()),
                message: None,
            },
            problems: vec![],
        },
    };
    let mark_val = serde_json::to_value(&mark).unwrap();
    assert_eq!(mark_val["updated"], json!(2));
    assert_eq!(
        mark_val["summary"]["scenes"][0]["kind"],
        json!("partial_unread")
    );
    assert_eq!(mark_val["summary"]["scenes"][0]["route"], Value::Null);
    assert_eq!(mark_val["summary"]["gate"]["message"], Value::Null);

    let static_report = StaticScenesReportDto {
        static_scenes: vec![StaticSceneFinding {
            scene_id: "s1".to_owned(),
            title: "静的な場面".to_owned(),
            file: "story/01_intro.scn".to_owned(),
            route: Some("main".to_owned()),
            chars: 200,
            span: Span::new(10, 42),
            message: "変化が薄い".to_owned(),
        }],
        spot_checks: vec![SpotCheckCandidate {
            chapter_file: "story/01_intro.scn".to_owned(),
            scene_id: "s1".to_owned(),
            title: "静的な場面".to_owned(),
            route: None,
            chars: 200,
            unread_ai_lines: 0,
        }],
    };
    let static_val = serde_json::to_value(&static_report).unwrap();
    assert_eq!(static_val["static_scenes"][0]["span"], json!([10, 42]));

    let req = StorySkeletonsRequest {
        premise: "テスト前提".to_owned(),
        route_count: None,
        target_chars: Some(50_000),
        notes: None,
    };
    let req_roundtrip: StorySkeletonsRequest =
        serde_json::from_value(serde_json::to_value(&req).unwrap()).unwrap();
    assert_eq!(req, req_roundtrip);

    // 省略フィールド付き JSON からのデシリアライズ互換
    let minimal_req: StorySkeletonsRequest =
        serde_json::from_value(json!({ "premise": "最小前提" })).unwrap();
    assert_eq!(minimal_req.route_count, None);
    assert_eq!(minimal_req.target_chars, None);
    assert_eq!(minimal_req.notes, None);

    let dev = DevSettingsDto {
        project: None,
        measure_ipc: false,
    };
    let dev_val = serde_json::to_value(&dev).unwrap();
    assert_eq!(dev_val, json!({ "project": null, "measure_ipc": false }));

    let del = HistoryDeleteDto { removed: true };
    assert_eq!(
        serde_json::to_value(&del).unwrap(),
        json!({ "removed": true })
    );

    let history_detail = AiHistoryDetailDto {
        record: json!({ "id": "h1", "task_id": "review" }),
        resolved_findings: Some(json!([])),
        live_translations: None,
        live_acting_notes: None,
    };
    let history_detail_val = serde_json::to_value(&history_detail).unwrap();
    assert_eq!(history_detail_val["record"]["id"], json!("h1"));
    assert_eq!(history_detail_val["resolved_findings"], json!([]));
    assert_eq!(history_detail_val["live_translations"], Value::Null);

    // JS 安全整数境界（2^53 - 1 / 2^53 / 2^53 + 1）
    assert_eq!(JS_MAX_SAFE_INTEGER, 9_007_199_254_740_991);
    assert_eq!(JS_MAX_SAFE_INTEGER, (1_u64 << 53) - 1);
    assert!((JS_MAX_SAFE_INTEGER as f64) as u64 == JS_MAX_SAFE_INTEGER);
    assert!(((JS_MAX_SAFE_INTEGER + 1) as f64) == ((JS_MAX_SAFE_INTEGER + 2) as f64));

    // 契約フィクスチャ書き出し（SCN_IPC_CONTRACT_FIXTURE 指定時）
    if let Ok(path) = std::env::var("SCN_IPC_CONTRACT_FIXTURE")
        && !path.trim().is_empty()
    {
        let fixture = json!({
            "commit_meta": commit_val,
            "session_meta": serde_json::to_value(SessionMetaDto {
                session_id: 1,
                disk_revision: 1,
                buffer_revision: 1,
                root: "/tmp/project".to_owned(),
            }).unwrap(),
            "mark_scene_reviewed": mark_val,
            "static_scenes_report": static_val,
            "history_delete": serde_json::to_value(&del).unwrap(),
            "dev_settings": dev_val,
            "ai_history_detail": history_detail_val,
            "story_skeletons_request": serde_json::to_value(&req).unwrap(),
            "prepared_story_skeletons": serde_json::to_value(PreparedStorySkeletons {
                system: "sys".to_owned(),
                user: "usr".to_owned(),
                destination: "local".to_owned(),
                execution_signature: "sig".to_owned(),
                model: "test".to_owned(),
                cloud: false,
                confirm_before_send: false,
                digest: "abc".to_owned(),
                estimated_input_tokens: 100,
                input_limit_tokens: 8000,
                output_limit_tokens: 2000,
                problem: None,
            }).unwrap(),
            "story_skeletons_result": serde_json::to_value(StorySkeletonsResult {
                skeletons: vec![StorySkeletonOption {
                    title: "案1".to_owned(),
                    angle: "王道".to_owned(),
                    conflict: "対立".to_owned(),
                    ending_vision: "結末".to_owned(),
                    routes: vec![SkeletonRoutePlan {
                        name: "main".to_owned(),
                        synopsis: "あらすじ".to_owned(),
                        scenes: vec![SkeletonScenePlan {
                            id: "s1".to_owned(),
                            title: "開始".to_owned(),
                            summary: "始まる".to_owned(),
                            next: vec!["s2".to_owned()],
                        }],
                    }],
                }],
                usage: Usage {
                    input_tokens: 120,
                    output_tokens: 45,
                    cached_input_tokens: 20,
                    cache_creation_input_tokens: 0,
                    estimated: false,
                },
                model: "test".to_owned(),
                repaired: false,
                unread: vec![],
            }).unwrap(),
            "skeleton_adoption_plan": serde_json::to_value(SkeletonAdoptionPlan {
                scenes: vec![SkeletonScene {
                    id: "s1".to_owned(),
                    title: "開始".to_owned(),
                    summary: Some("始まる".to_owned()),
                    route: Some("main".to_owned()),
                    lines: vec![],
                }],
                synopses: vec![("main".to_owned(), "あらすじ".to_owned())],
                remapped_ids: vec![("old".to_owned(), "s1".to_owned())],
                skipped_existing_synopses: vec![],
            }).unwrap(),
            "summary_change_impact": serde_json::to_value(SummaryChangeImpact {
                scene_id: "opening".to_owned(),
                self_chars: 100,
                self_is_stub: false,
                self_unread_ai_lines: 1,
                downstream_total: 1,
                downstream_written_scenes: 1,
                downstream_stub_scenes: 0,
                downstream_written_chars: 80,
                downstream_human_reviewed_scenes: 0,
                upstream_unconfirmed_scenes: vec![],
                downstream_scenes: vec![ImpactSceneEntry {
                    scene_id: "next".to_owned(),
                    title: "次".to_owned(),
                    file: "story/02_next.scn".to_owned(),
                    route: None,
                    chars: 80,
                    is_stub: false,
                    depth: 1,
                    reviewed_chars: 0,
                    unread_ai_chars: 80,
                }],
            }).unwrap(),
            "workspace_changed_event": serde_json::to_value(WorkspaceChangedEventDto {
                session_id: 1,
                disk_revision: 2,
                changes: json!([]),
                brackets: json!([]),
                title: "作品".to_owned(),
                editor: json!({ "normalize_ellipsis": true, "indent_narration": false }),
                assist: json!({}),
                summary: json!({}),
                checks: json!([]),
            }).unwrap(),
        });
        fs::write(path, serde_json::to_string_pretty(&fixture).unwrap()).unwrap();
    }
}
