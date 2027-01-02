//! `.scn` の AI・書き出し層（T8-14 移行中。T8-15 で `scn-ai`・`scn-ext` 分割後に完全撤廃）。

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
pub mod mcp;
pub mod plaintext;
pub mod plugin;
pub mod renpy;
pub mod script;
pub mod tyrano;
pub mod utage;
mod xlsx;

// T8-13 / T8-14 抽出済みクレートの一時再エクスポート（T8-15 で `scn-core` ごと撤廃）。
pub use scn_lang::internal::{line, sema};
pub use scn_lang::{
    ChapterTitle, Code, Diagnostic, DialogueBracket, Ir, LineIndex, ParseOptions, Parsed, Project,
    ProjectError, Severity, Span, Spanned, ai_task, analyze, analyze_with_chapters, assets, assist,
    ast, bible, check, comments, complete, concept, csv, diag, export_profile, expr, flowedit,
    graph, i18n, ideas, index, inline, ir, layout, line_id, load_project, navigate, overview,
    parse, playthrough, preview, project, project_buffers, provenance, relations, rename, review,
    route, search, synopsis, syntax, typedef, vardecl, voice, wording, write_source,
};
pub use scn_workspace::{
    cache, draft_edit, field_edit, gitops, history, impact_scope, merge, projectedit, proposal,
    scaffold, workspace,
};
