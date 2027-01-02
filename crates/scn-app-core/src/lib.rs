//! `scn-studio` デスクトップアプリの Tauri 非依存実行基盤（T8-04〜T8-06 / D107）。
//!
//! - 従来の `app/src-tauri/src/state.rs` に分散していた 12 個の生 `Mutex` をクレート内非公開フィールドへ集約し、
//!   型付きの実行入口（`read_session` / `edit_session` / 2 段階 `begin_long_read` + `commit_with_ticket` /
//!   `edit_under_auto_lease` / `apply_external_changes` / `switch_workspace`）のみを公開する。
//! - 二層の単調増加リビジョン（`disk_revision`・`buffer_revision`）により、Undo 後も版を巻き戻さず ABA 競合を防ぐ。
//! - Tauri ランタイムに依存しないため、GUI を起動せず純粋 Rust テスト・ヘッドレス越境検証（Wave 3）で直接検証できる。

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::string_slice
    )
)]

pub mod core;
pub mod dto;
pub mod fingerprint;
pub mod gate;
pub mod prepared;
pub mod runtime;

#[cfg(test)]
mod dst_fault_gate;

pub use crate::core::{
    AppCore, CommitReceipt, EditOutcome, EditRequest, EditScope, ExternalChangeBatch,
    LongReadRequest, LongTicket, RevisionBump, RevisionGuard, SessionCheck, SessionMeta,
    StorySavePayload, SwitchedWorkspace, refuse_stale_ai_window_story_write,
};
pub use crate::fingerprint::{
    compute_file_fingerprint, compute_non_summary_sources_fingerprint, compute_project_fingerprint,
};
pub use crate::gate::{AutoLease, AutoTarget, BatchKind, BatchLease, BatchRunning};
pub use crate::prepared::{
    MAX_PREPARED_ITEMS, MAX_UNDO_TOKENS, PreparedBatchPlan, PreparedCompareSlot,
    PreparedCompareSnapshot, PreparedTranslateBatchPlan, StoredProductionUndo, next_prepared_seq,
};
pub use crate::runtime::AiRunLease;

/// 解析を走らせるスレッドのスタックの大きさ（Windows 1MB メインスレッドでの深い入れ子保護）。
pub const ANALYZE_STACK_SIZE: usize = 64 * 1024 * 1024;

/// プレビュー別ウィンドウのラベル。
pub const PREVIEW_WINDOW: &str = "preview";
/// AI ワークスペース別ウィンドウのラベル（T5-17、D101）。
pub const AI_WINDOW: &str = "ai";
