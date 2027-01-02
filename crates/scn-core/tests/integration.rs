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
mod ai_develop;
mod ai_entries;
mod ai_generate;
mod ai_plot;
mod ai_proposal;
mod ai_run;
mod ai_wave0;
mod ai_wave1;
mod ai_wave2;
mod ai_wave3;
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
mod mcp;
mod merge;
mod navigate;
mod overview;
mod parse;
mod playthrough;
mod plugin;
mod preview;
mod production;
mod projectedit;
mod provenance;
mod reading;
mod relations;
mod rename;
mod renpy;
mod review_and_skeletons;
mod robustness;
mod route;
mod script;
mod search;
mod synopsis;
mod tyrano;
mod utage;
mod wording;
mod workspace;

/// `autotests = false` のため、`tests/*.rs` を足したのに `integration.rs` へ `mod` を書き忘れると
/// 通知なしに実行されない。全テストファイルが登録されていることを確認する。
#[test]
fn every_test_file_is_registered() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let source = include_str!("integration.rs");
    let registered: std::collections::BTreeSet<&str> = source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("mod ")?.strip_suffix(';'))
        .collect();
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap();
        if matches!(
            stem,
            "integration" | "claude_code" | "codex_cli" | "agy_cli"
        ) {
            continue;
        }
        if !registered.contains(stem) {
            missing.push(stem.to_owned());
        }
    }
    missing.sort();
    assert!(
        missing.is_empty(),
        "tests/integration.rs に未登録のテストファイルがあります：{missing:?}"
    );
}
