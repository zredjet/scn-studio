//! RFC 4180 準拠の CSV（UTF-8 BOM 付き・CRLF）書き出し共通ヘルパ。
//!
//! 台本（`script`）・素材発注リスト（`assets`）・出自レポート（`provenance`）のすべてから利用する。

/// CSV の 1 つの列（RFC 4180：`"`・`,`・改行を含めば `"` で囲み、`"` は 2 つにする）。改行は CRLF にそろえる。
fn field(value: &str) -> String {
    let value = value.replace("\r\n", "\n").replace('\n', "\r\n");
    if value.contains(['"', ',', '\r', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// 見出しと行から、CSV（UTF-8 の BOM 付き、CRLF）を作る（台本・発注リスト・出自レポート）。
pub fn csv_table(header: &[&str], rows: &[Vec<String>]) -> String {
    let mut out = String::from("\u{feff}");
    out.push_str(
        &header
            .iter()
            .map(|c| field(c))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push_str("\r\n");
    for row in rows {
        out.push_str(&row.iter().map(|f| field(f)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    }
    out
}
