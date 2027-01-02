//! `scn lsp`・`scn new`・`scn format-doc` サブコマンド（T8-15 / D107）。

use std::path::Path;

use scn_lang::load_project;
use scn_workspace::scaffold::{create_project, stale_docs, write_generated_docs};

use crate::{CliError, HAS_ERRORS, SUCCESS, display_path};

/// `scn lsp`：言語サーバーを標準入出力で動かす（T3-15、D076）。大きなスタックのスレッドの上で、1つのスレッドの
/// 実行環境を回す（入れ子の深い本文の解析でスタックがあふれないように）。
pub(crate) fn run_lsp() -> Result<u8, CliError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| CliError::Refused(format!("言語サーバーを動かせません：{e}")))?;
    runtime.block_on(scn_lsp::serve_stdio());
    Ok(SUCCESS)
}

// ---- scn new ----

pub(crate) fn run_new(dir: &Path, title: Option<&str>) -> Result<u8, CliError> {
    // 作品名を省くとフォルダ名（`scn new .` でも、今のフォルダの名前にする）。
    let title = title.map_or_else(
        || {
            std::path::absolute(dir)
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "作品".into())
        },
        str::to_owned,
    );
    create_project(dir, &title).map_err(CliError::Project)?;
    eprintln!(
        "作品フォルダを作りました：{}（作品名：{title}）",
        dir.display()
    );
    Ok(SUCCESS)
}

// ---- scn format-doc ----

pub(crate) fn run_format_doc(dir: &Path, check: bool) -> Result<u8, CliError> {
    // 作品フォルダでなければ（`project.toml` が無ければ）書かない。
    load_project(dir).map_err(CliError::Project)?;
    let shown = |name: &str| display_path(dir, name);
    if check {
        let stale = stale_docs(dir);
        for name in scn_workspace::scaffold::GENERATED_DOCS {
            if stale.contains(&name) {
                eprintln!(
                    "{} は、今のツールのバージョンと違います（scn format-doc で書き直します）",
                    shown(name)
                );
            } else {
                eprintln!("{} は、今のツールのバージョンと同じです", shown(name));
            }
        }
        return Ok(if stale.is_empty() {
            SUCCESS
        } else {
            HAS_ERRORS
        });
    }
    let written = write_generated_docs(dir).map_err(CliError::Project)?;
    for name in scn_workspace::scaffold::GENERATED_DOCS {
        if written.contains(&name) {
            eprintln!("{} を書き直しました", shown(name));
        } else {
            eprintln!(
                "{} は、今のツールのバージョンと同じです（書き直していません）",
                shown(name)
            );
        }
    }
    Ok(SUCCESS)
}
