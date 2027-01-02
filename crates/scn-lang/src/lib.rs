//! `.scn` 言語コア：構文解析・意味解析・IR・診断・補完・ナビゲーション・プレビュー・ルート解析・バッファ管理。
//!
//! 外部ネットワーク（`reqwest`）・キーチェーン（`keyring`）・テンプレート（`minijinja`）・
//! 差分／TOML 書換（`similar`・`toml_edit`）・`templates/` 埋め込みを一切持たず、
//! `scn-lsp` や軽量テストが最速でビルド・実行できる境界を保つ（T8-13 / D107）。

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

pub mod ai_task;
pub mod assets;
pub mod assist;
pub mod ast;
pub mod bible;
pub mod check;
pub mod comments;
pub mod complete;
pub mod concept;
pub mod csv;
pub mod diag;
pub mod export_profile;
pub mod expr;
pub mod flowedit;
pub mod graph;
pub mod i18n;
pub mod ideas;
pub mod index;
pub mod inline;
pub mod ir;
pub mod layout;
pub mod line_id;
pub mod navigate;
pub mod overview;
pub mod playthrough;
pub mod preview;
pub mod project;
pub mod project_buffers;
pub mod provenance;
pub mod relations;
pub mod rename;
pub mod review;
pub mod route;
pub mod search;
pub mod synopsis;
pub mod syntax;
pub mod typedef;
pub mod vardecl;
pub mod voice;
pub mod wording;

#[doc(hidden)]
pub mod line;
#[doc(hidden)]
pub mod sema;

/// ワークスペース内姉妹クレート（`scn-workspace`・`scn-ai`・`scn-ext`）向けの内部 API。
#[doc(hidden)]
pub mod internal {
    pub use crate::bible::{FORESHADOW_PAYOFF, MissingRef, missing_refs, newline_of, plain_text};
    pub use crate::check::falls_through;
    pub use crate::comments::{
        CommentWriteOutcome, ProductionFileLock, acquire_production_file_lock,
        apply_comments_batch, create_lock_file, ensure_no_symlink_components,
        ensure_no_symlink_parents, has_yaml_comments, normalize_line_id, read_comments_with_raw,
        set_comment_with_options,
    };
    pub use crate::i18n::{
        TranslationKeyStates, TranslationWriteOutcome, apply_translations_batch,
        create_language_with_text, is_windows_reserved_name, lang_rel_path,
        parse_translation_key_states, read_translations_with_raw, set_translation_with_options,
    };
    pub use crate::ir::anonymous_stem;
    pub use crate::line;
    pub use crate::line_id::insert as insert_line_ids;
    pub use crate::project::{ensure_inside_root, parse_entry_type, scn_paths, without_bom};
    pub use crate::provenance::validate_field_key;
    pub use crate::relations::is_relationship_type;
    pub use crate::sema;
    pub use crate::voice::VoiceIndex;
}

pub use diag::{Code, Diagnostic, LineIndex, Severity, Span, Spanned};
pub use ir::{ChapterTitle, Ir, analyze, analyze_with_chapters};
pub use project::{Project, ProjectError, load_project, write_source};
pub use syntax::{DialogueBracket, ParseOptions, Parsed, parse};
