//! `.scn` のワークスペース・AI・書き出し層（T8-13〜T8-15 の段階移行中。T8-15 完了時に完全撤廃）。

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

pub mod ai;
pub mod book;
pub mod cache;
pub mod draft_edit;
pub mod field_edit;
pub mod gitops;
pub mod history;
pub mod impact_scope;
pub mod mcp;
pub mod merge;
pub mod plaintext;
pub mod plugin;
pub mod projectedit;
pub mod proposal;
pub mod renpy;
pub mod scaffold;
pub mod script;
pub mod tyrano;
pub mod utage;
pub mod workspace;
mod xlsx;

// T8-13 抽出済み言語コア（`scn-lang`）の一時再エクスポート（T8-15 で `scn-core` ごと撤廃）。
pub use scn_lang::internal::{line, sema};
pub use scn_lang::{
    ChapterTitle, Code, Diagnostic, DialogueBracket, Ir, LineIndex, ParseOptions, Parsed, Project,
    ProjectError, Severity, Span, Spanned, ai_task, analyze, analyze_with_chapters, assets, assist,
    ast, bible, check, comments, complete, concept, csv, diag, export_profile, expr, flowedit,
    graph, i18n, ideas, index, inline, ir, layout, line_id, load_project, navigate, overview,
    parse, playthrough, preview, project, project_buffers, provenance, relations, rename, review,
    route, search, synopsis, syntax, typedef, vardecl, voice, wording, write_source,
};
