//! Rust を正とする IPC 境界 DTO 定義（T8-06 / D107）。
//!
//! - `ts-export` feature 有効時のみ `ts-rs` による TypeScript 型定義を生成する（既定 OFF）。
//! - JavaScript の JSON 数値契約に合わせ、安全な 53-bit 範囲内の `u64` / `usize` には
//!   `#[cfg_attr(feature = "ts-export", ts(type = "number"))]` を明示適用する。

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use scn_core::ai::{
    PreparedStorySkeletons, SkeletonAdoptionPlan, SkeletonRoutePlan, SkeletonScene,
    SkeletonScenePlan, StorySkeletonOption, StorySkeletonsRequest, StorySkeletonsResult, Usage,
};
pub use scn_core::diag::Span;
pub use scn_core::review::{
    ImpactSceneEntry, ReviewSummary, SceneReviewKind, SceneReviewStatus, SpotCheckCandidate,
    StaticSceneFinding, SummaryChangeImpact, UnreadGateStatus,
};

/// JavaScript 安全整数上限（2^53 - 1）。IPC 契約テストで境界を検証する。
pub const JS_MAX_SAFE_INTEGER: u64 = (1_u64 << 53) - 1;

/// 変更確定時の軽量メタ情報（フロントの版飛び検知・マルチウィンドウ同期用）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct CommitMetaDto {
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub session_id: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub disk_revision: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub buffer_revision: u64,
    pub changed_files: Vec<String>,
}

/// 作品切替・セッション初期化時の基本メタ。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct SessionMetaDto {
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub session_id: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub disk_revision: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub buffer_revision: u64,
    pub root: String,
}

/// 既読・未読管理：`mark_scene_reviewed` の返却 DTO。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct MarkSceneReviewedDto {
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub updated: usize,
    pub summary: ReviewSummary,
}

/// 無変化シーン検出＋抜き取り確認候補：`static_scenes_report` の返却 DTO。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct StaticScenesReportDto {
    pub static_scenes: Vec<StaticSceneFinding>,
    pub spot_checks: Vec<SpotCheckCandidate>,
}

/// AI 実行履歴 1 件削除：`ai_history_delete` の返却 DTO。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct HistoryDeleteDto {
    pub removed: bool,
}

/// 開発用設定：`dev_settings` の返却 DTO。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct DevSettingsDto {
    pub project: Option<String>,
    pub measure_ipc: bool,
}

/// AI 実行履歴詳細：`ai_history_get` の返却 DTO（`record` と再解決結果）。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct AiHistoryDetailDto {
    pub record: Value,
    pub resolved_findings: Option<Value>,
    pub live_translations: Option<Value>,
    pub live_acting_notes: Option<Value>,
}

/// `workspace-changed` イベントの型付きペイロード（セッション ID・単調 `disk_revision` 付き）。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct WorkspaceChangedEventDto {
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub session_id: u64,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub disk_revision: u64,
    pub changes: Value,
    pub brackets: Value,
    pub title: String,
    pub editor: Value,
    pub assist: Value,
    pub summary: Value,
    pub checks: Value,
}
