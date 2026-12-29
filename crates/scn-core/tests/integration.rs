//! `scn-core` の結合テスト（単一バイナリ）。
//!
//! テストファイルごとに独立バイナリをリンクすると毎回 40 本以上の再リンクが走るため、
//! `autotests = false` にしてこの 1 本にまとめる（自前ハーネスを使う `claude_code` のみ独立）。
//! 個別に回すときは `cargo test -p scn-core --test integration ai::` のようにモジュール名で絞る。

mod support;

/// 各テストファイルが独立バイナリだったときと同じスナップショット名（`<mod>__<name>.snap`）を保つ。
macro_rules! assert_snapshot {
    ($name:expr, $value:expr $(,)?) => {{
        let module = module_path!()
            .strip_prefix("integration::")
            .unwrap_or(module_path!())
            .replace("::", "__");
        let snapshot_name = format!("{module}__{}", $name);
        insta::with_settings!({ prepend_module_to_snapshot => false }, {
            insta::assert_snapshot!(snapshot_name, $value);
        });
    }};
}

/// `assert_snapshot!` の `Debug` 版。
macro_rules! assert_debug_snapshot {
    ($name:expr, $value:expr $(,)?) => {{
        let module = module_path!()
            .strip_prefix("integration::")
            .unwrap_or(module_path!())
            .replace("::", "__");
        let snapshot_name = format!("{module}__{}", $name);
        insta::with_settings!({ prepend_module_to_snapshot => false }, {
            insta::assert_debug_snapshot!(snapshot_name, $value);
        });
    }};
}

pub(crate) use {assert_debug_snapshot, assert_snapshot};

mod ai;
mod ai_auto;
mod ai_concept;
mod ai_context;
mod ai_entries;
mod ai_generate;
mod ai_plot;
mod ai_proposal;
mod ai_run;
mod analyze;
mod assets;
mod assist;
mod bible;
mod book;
mod check;
mod flowedit;
mod forms;
mod gitops;
mod graph;
mod ideas;
mod index;
mod layout;
mod line_id;
mod merge;
mod navigate;
mod parse;
mod playthrough;
mod plugin;
mod preview;
mod projectedit;
mod provenance;
mod reading;
mod rename;
mod renpy;
mod robustness;
mod route;
mod script;
mod search;
mod synopsis;
mod tyrano;
mod utage;
mod wording;
mod workspace;
