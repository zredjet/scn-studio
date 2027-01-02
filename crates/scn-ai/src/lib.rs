//! AIの接続（T3-5、D066）：接続先の解決（`project.toml` の `[ai.*]` と端末の設定）、呼び出し（OpenAI 互換と
//! Anthropic の Messages API）、キーの保管（OS のキーチェーン）。
//! AIタスクの定義と文脈の組み立て（T3-6、D067）：`ai/*.yaml` の読み方、文脈の組み立てと削る優先順位、シーンの要約の
//! キャッシュ、設定DBのエントリが渡る内容。
//! AIタスクの実行（T3-7、D068）：指摘とシーンの要約を応答から読み、行IDで本文の位置を引く。
//! 提案（T3-8、D069）：行IDつきの差分（アプリの実行と `ai/proposals/*.md`）、行ごとの採用。
//! 生成と自律（T3-9、D070）：スタブへの下書き、自律の反復、Git のブランチ。
//! プロットとフローへの AI 支援（T3-10、D071）：提案ノード、ルートの骨格、構造の検証の結果、要約のずれ、メモの分類案。
//! 企画書と設定DBの下書き（T4-4、D080）：空いている項目にだけ書き、値のある項目は提案にする。
//! 外部 CLI（Claude Code・Codex・AGY）で呼ぶ（T4-26、N3、D094）：この端末ではログイン済みの CLI で呼ぶ。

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

use std::path::{Path, PathBuf};
use std::time::Duration;

mod agy;
mod assist;
mod auto;
mod batch;
mod brainstorm;
mod claude_code;
mod cli_common;
mod client;
mod codex;
mod connection;
mod context;
mod develop;
mod fielddraft;
mod fix;
mod history;
mod impact;
mod keys;
mod plot;
mod production;
mod refine;
mod repair;
mod run;
mod schema;
mod skeletons;
mod task;
mod translate_batch;

pub use agy::{
    CLI_NAME as AGY_CLI_NAME, cli_args as agy_cli_args, cli_logged_in as agy_cli_logged_in,
    cli_version as agy_cli_version, find_cli as find_agy_cli,
    parse_models_output as parse_agy_models, stdin_payload as agy_stdin_payload,
};
pub use assist::*;
pub use auto::*;
pub use batch::*;
pub use brainstorm::*;
pub use claude_code::{CLI_NAME, cli_args, cli_logged_in, cli_prompt, cli_version, find_cli};
pub use cli_common::combined_prompt;
pub use client::*;
pub use codex::{
    CLI_NAME as CODEX_CLI_NAME, cli_args as codex_cli_args, cli_logged_in as codex_cli_logged_in,
    cli_version as codex_cli_version, find_cli as find_codex_cli,
    strict_schema as codex_strict_schema,
};
pub use connection::*;
pub use context::*;
pub use develop::*;
pub use fielddraft::*;
pub use fix::*;
pub use history::*;
pub use impact::*;
pub use keys::*;
pub use plot::*;
pub use production::*;
pub use refine::*;
pub use repair::*;
pub use run::*;
pub use schema::*;
pub use scn_workspace::cache::*;
pub use scn_workspace::draft_edit::*;
pub use scn_workspace::field_edit::*;
pub use scn_workspace::impact_scope::{
    CachedSummary, FieldDiffItem, ImpactEntryRef, ImpactSceneRef, ImpactScope, ImpactSources,
    ImpactSynopsisRef, ImpactTargetKind, SUMMARY_CACHE_FILE, SUMMARY_CACHE_FILE_NAME, SceneSummary,
    SummaryCache, SummarySource, compute_impact_scope_with_sources, diff_entry_against_loaded,
    diff_entry_maps, diff_entry_texts, normalize_explicit_diffs, read_impact_sources, scene_source,
    scene_summaries, source_hash,
};
pub use scn_workspace::proposal::*;
pub use skeletons::*;
pub use task::*;
pub use translate_batch::*;

/// 呼び方に応じた外部 CLI の場所を探す（D094）。`Via::Api` は常に `None`。
pub fn find_cli_for(via: Via, written: Option<&str>) -> Option<PathBuf> {
    match via {
        Via::Api => None,
        Via::ClaudeCode => claude_code::find_cli(written),
        Via::Codex => codex::find_cli(written),
        Via::Agy => agy::find_cli(written),
    }
}

/// 呼び方に応じた外部 CLI のバージョン（`<cli> --version`）を読む（D094）。
pub fn cli_version_for(via: Via, cli: &Path, timeout: Duration) -> Result<String, AiError> {
    match via {
        Via::Api => Err(AiError::Protocol(
            "API 呼び出しでは CLI のバージョンを確認できません".to_owned(),
        )),
        Via::ClaudeCode => claude_code::cli_version(cli, timeout),
        Via::Codex => codex::cli_version(cli, timeout),
        Via::Agy => agy::cli_version(cli, timeout),
    }
}

/// 呼び方に応じた外部 CLI のログイン状態を確認する（LLM は呼ばない。分からなければ `None`。D094）。
pub fn cli_logged_in_for(via: Via, cli: &Path, timeout: Duration) -> Option<bool> {
    match via {
        Via::Api => None,
        Via::ClaudeCode => claude_code::cli_logged_in(cli, timeout),
        Via::Codex => codex::cli_logged_in(cli, timeout),
        Via::Agy => agy::cli_logged_in(cli, timeout),
    }
}
