//! `.scn` の外部連携・書き出し（Ren'Py・ティラノ・宴・組版・プラグイン・台本・XLSX・MCP サーバー、T8-15 / D107）。
//!
//! `scn-lang`・`scn-workspace`・`minijinja` のみに依存し、`scn-ai`・`reqwest`・`keyring`・`url` には
//! 一切依存しない（`scn-ai` と完全並列な依存 DAG）。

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

pub mod book;
pub mod mcp;
pub mod plaintext;
pub mod plugin;
pub mod renpy;
pub mod script;
pub mod tyrano;
pub mod utage;
mod xlsx;
