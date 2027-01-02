//! `scn-ai` の結合テスト（単一バイナリ）。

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

pub(crate) use assert_snapshot;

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
mod review_and_skeletons;
mod synopsis;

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
        "crates/scn-ai/tests/integration.rs に未登録のテストファイルがあります：{missing:?}"
    );
}
