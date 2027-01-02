//! `.scn` 作品フォルダの永続化・3-way マージ・履歴・Git・ひな形・純粋編集／影響範囲計算（T8-14 / D107）。
//!
//! `scn-lang` のみに依存し、AI 実行層（`scn-ai`）・ネットワーク（`reqwest`）・キーチェーン（`keyring`）・
//! テンプレートエンジン（`minijinja`）へ一切依存しない境界を保つ。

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

pub mod cache;
pub mod draft_edit;
pub mod field_edit;
pub mod gitops;
pub mod history;
pub mod impact_scope;
pub mod merge;
pub mod projectedit;
pub mod proposal;
pub mod scaffold;
pub mod workspace;
