//! `scn-lang` の結合テスト（単一バイナリ）。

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

pub(crate) use assert_snapshot;

mod analyze;
mod assist;
mod bible;
mod check;
mod index;
mod line_id;
mod navigate;
mod overview;
mod parse;
mod playthrough;
mod preview;
mod route;
mod search;
mod wording;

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
        if stem == "integration" {
            continue;
        }
        if !registered.contains(stem) {
            missing.push(stem.to_owned());
        }
    }
    missing.sort();
    assert!(
        missing.is_empty(),
        "crates/scn-lang/tests/integration.rs に未登録のテストファイルがあります：{missing:?}"
    );
}
