//! 定義へ移動・参照・ホバー（言語サーバー。T3-15）：本文の位置の名前（シーンID、キャラクター、変数）から、
//! 定義の場所、すべての現れ、説明の文を作る。名前の見つけ方は名前の変更（`rename::symbol_at`）と同じ。

use std::fmt::Write as _;

use serde::Serialize;

use crate::Span;
use crate::ir::{Ir, IrScene};
use crate::project::Project;
use crate::rename::{RenameTarget, SourceLookup, lookup_at_source, occurrences, symbol_at};

/// 作品フォルダの中の場所（ファイルは作品フォルダから。スパンはそのファイルの UTF-8 のバイト位置）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub file: String,
    pub span: Span,
}

/// 定義へ移動（F12・Mod-クリック・LSP）の型付きジャンプ先（T5-02、X11）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DefinitionTarget {
    Scene {
        id: String,
        file: String,
        span: Span,
    },
    Entry {
        type_id: String,
        id: String,
        path: String,
        span: Span,
    },
    Variable {
        key: String,
        file: String,
        span: Span,
        declared: bool,
    },
    /// シンボルはあるが定義先が見つからない（無いシーン・未登録キャラクター）。
    Unresolved { symbol: String, message: String },
}

/// 位置の名前の定義：シーンは見出しの行、キャラクターは設定DBのエントリ（`name` の項目、無ければ先頭）、変数は
/// `variables.yaml` の宣言のキー。
pub fn definition(project: &Project, ir: &Ir, file: &str, offset: usize) -> Option<Place> {
    match definition_target(project, ir, file, offset)? {
        DefinitionTarget::Scene { file, span, .. } => Some(Place { file, span }),
        DefinitionTarget::Entry { path, span, .. } => Some(Place { file: path, span }),
        DefinitionTarget::Variable {
            file,
            span,
            declared: true,
            ..
        } => Some(Place { file, span }),
        DefinitionTarget::Variable {
            declared: false, ..
        }
        | DefinitionTarget::Unresolved { .. } => None,
    }
}

/// 位置の名前の型付き定義先（LSP とアプリで共有する単一ソース。T5-02、X11）。
pub fn definition_target(
    project: &Project,
    ir: &Ir,
    file: &str,
    offset: usize,
) -> Option<DefinitionTarget> {
    let source = &project.files.iter().find(|f| f.path == file)?.text;
    definition_target_in_source(project, ir, source, offset)
}

/// 任意の本文バッファ（未保存の編集を含む）に対する型付き定義先（アプリのエディタ用。T5-02、X11）。
pub fn definition_target_in_source(
    project: &Project,
    ir: &Ir,
    source: &str,
    offset: usize,
) -> Option<DefinitionTarget> {
    let symbol = match lookup_at_source(project, source, offset) {
        SourceLookup::Symbol(symbol) => symbol,
        SourceLookup::UnregisteredCharacter(missing) => {
            return Some(DefinitionTarget::Unresolved {
                message: format!("{missing} は設定DBに登録されていません"),
                symbol: missing,
            });
        }
        SourceLookup::AmbiguousCharacter { name, ids } => {
            return Some(DefinitionTarget::Unresolved {
                message: format!(
                    "{name} は2人以上のキャラクター（{}）に当てはまります",
                    ids.join("、")
                ),
                symbol: name,
            });
        }
        SourceLookup::None => return bible_entry_at_source(project, source, offset),
    };
    match &symbol.target {
        RenameTarget::Scene { id } => match ir
            .scenes
            .iter()
            .find(|s| &s.id == id && is_explicit_scene(project, s))
        {
            Some(s) => Some(DefinitionTarget::Scene {
                id: s.id.clone(),
                file: s.file.clone(),
                span: s.span,
            }),
            None => Some(DefinitionTarget::Unresolved {
                symbol: id.clone(),
                message: format!("シーン {id} はありません"),
            }),
        },
        RenameTarget::CharacterName { id } => {
            entry_target(project, project.bible.character_type(), id)
        }
        RenameTarget::EntryId { type_id, id } => entry_target(project, type_id, id),
        RenameTarget::Variable { key } => match project.variables.iter().find(|v| &v.key == key) {
            Some(v) => Some(DefinitionTarget::Variable {
                key: v.key.clone(),
                file: "variables.yaml".to_owned(),
                span: v.span,
                declared: true,
            }),
            None => Some(DefinitionTarget::Variable {
                key: key.clone(),
                file: "variables.yaml".to_owned(),
                span: Span::new(0, 0),
                declared: false,
            }),
        },
    }
}

/// 生成された無名シーンID（`_anon_<file>_<n>`）への誤ジャンプを防ぎつつ、明示的に `#_anon_...` と書いた見出しは認める。
fn is_explicit_scene(project: &Project, scene: &IrScene) -> bool {
    if !scene.id.starts_with("_anon_") {
        return true;
    }
    let Some(file) = project.files.iter().find(|f| f.path == scene.file) else {
        return false;
    };
    let Some(heading) = file.text.get(scene.span.start..scene.span.end) else {
        return false;
    };
    let tag = format!("#{}", scene.id);
    heading.split_whitespace().any(|tok| tok == tag)
}

/// キャラクター以外の設定DBエントリ（用語・伏線・場所等）の名前・呼び名がカーソル位置にあればその定義先を返す（D097）。
fn bible_entry_at_source(
    project: &Project,
    source: &str,
    offset: usize,
) -> Option<DefinitionTarget> {
    let offset = offset.min(source.len());
    if !source.is_char_boundary(offset) {
        return None;
    }
    let before = source.get(..offset)?;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line_end = source
        .get(line_start..)
        .and_then(|s| s.find('\n').map(|i| line_start + i))
        .unwrap_or(source.len());
    let line = source
        .get(line_start..line_end)
        .unwrap_or_default()
        .strip_suffix('\r')
        .unwrap_or_else(|| source.get(line_start..line_end).unwrap_or_default());
    let rel = offset.checked_sub(line_start)?;
    if rel > line.len() {
        return None;
    }
    let trimmed = line.trim_start_matches([' ', '\t']);
    if trimmed.starts_with("//") || trimmed.starts_with("## ") || trimmed.starts_with("# ") {
        return None;
    }

    let char_type = project.bible.character_type();
    let mut best_len = 0usize;
    let mut best_needle = String::new();
    let mut matches: Vec<&crate::project::Entry> = Vec::new();
    for entry in &project.bible.entries {
        if entry.type_id == char_type {
            continue;
        }
        let mut needles: Vec<String> = Vec::new();
        if let Some(serde_json::Value::String(name)) = entry.fields.get("name")
            && !name.trim().is_empty()
        {
            needles.push(name.clone());
        }
        if let Some(serde_json::Value::Array(aliases)) = entry.fields.get("aliases") {
            for a in aliases {
                if let serde_json::Value::String(s) = a
                    && !s.trim().is_empty()
                {
                    needles.push(s.clone());
                }
            }
        }
        let mut entry_best = 0usize;
        let mut entry_needle = "";
        for needle in &needles {
            let mut search_from = 0usize;
            while let Some(pos) = line
                .get(search_from..)
                .and_then(|s| s.find(needle.as_str()))
            {
                let start = search_from + pos;
                let end = start + needle.len();
                if start <= rel && rel <= end && needle.len() > entry_best {
                    entry_best = needle.len();
                    entry_needle = needle.as_str();
                }
                search_from = start + needle.chars().next().map_or(1, char::len_utf8);
            }
        }
        if entry_best == 0 {
            continue;
        }
        if entry_best > best_len {
            best_len = entry_best;
            best_needle = entry_needle.to_owned();
            matches.clear();
            matches.push(entry);
        } else if entry_best == best_len && !matches.iter().any(|e| e.path == entry.path) {
            matches.push(entry);
        }
    }
    match matches.as_slice() {
        [entry] => entry_target(project, &entry.type_id, &entry.id),
        [_, _, ..] => Some(DefinitionTarget::Unresolved {
            symbol: best_needle.clone(),
            message: format!("{best_needle} は複数の設定エントリに当てはまります"),
        }),
        [] => None,
    }
}

fn entry_target(project: &Project, type_id: &str, id: &str) -> Option<DefinitionTarget> {
    let entry = project
        .bible
        .entries
        .iter()
        .find(|e| e.type_id == type_id && e.id == id)?;
    Some(DefinitionTarget::Entry {
        type_id: entry.type_id.clone(),
        id: entry.id.clone(),
        path: entry.path.clone(),
        span: entry
            .key_spans
            .get("name")
            .copied()
            .unwrap_or(Span::new(0, 0)),
    })
}

/// 位置の名前のすべての現れ（本文の中。`include_definition` なら定義の場所も）。
pub fn references(
    project: &Project,
    ir: &Ir,
    file: &str,
    offset: usize,
    include_definition: bool,
) -> Vec<Place> {
    let Some(symbol) = symbol_at(project, file, offset) else {
        return Vec::new();
    };
    let mut out: Vec<Place> = occurrences(project, &symbol.target)
        .into_iter()
        .map(|(file, span)| Place { file, span })
        .collect();
    match &symbol.target {
        // シーンの定義（見出しのID）は現れに入っているので、含めないときは除く。
        RenameTarget::Scene { id } => {
            if !include_definition && let Some(scene) = ir.scenes.iter().find(|s| &s.id == id) {
                out.retain(|p| {
                    !(p.file == scene.file
                        && scene.span.start <= p.span.start
                        && p.span.end <= scene.span.end)
                });
            }
        }
        _ => {
            if include_definition && let Some(def) = definition(project, ir, file, offset) {
                out.insert(0, def);
            }
        }
    }
    out
}

/// ホバーの文（Markdown）と、名前の範囲。
pub fn hover(project: &Project, ir: &Ir, file: &str, offset: usize) -> Option<(String, Span)> {
    let symbol = symbol_at(project, file, offset)?;
    let mut text = String::new();
    match &symbol.target {
        RenameTarget::Scene { id } => {
            let scene = ir.scenes.iter().find(|s| &s.id == id)?;
            let _ = writeln!(text, "**{}** `#{id}`", scene.title);
            let mut facts = Vec::new();
            if let Some(route) = &scene.meta.route {
                facts.push(format!("ルート：{route}"));
            }
            if let Some(status) = &scene.meta.status {
                facts.push(format!("状態：{status}"));
            }
            if scene.is_stub {
                facts.push("スタブ".to_owned());
            }
            facts.push(scene.file.clone());
            let _ = writeln!(text, "\n{}", facts.join("　"));
            if let Some(summary) = scene.meta.summary.as_deref().filter(|s| !s.is_empty()) {
                let _ = writeln!(text, "\n{summary}");
            }
        }
        RenameTarget::CharacterName { id } | RenameTarget::EntryId { id, .. } => {
            let c = project.characters.iter().find(|c| &c.id == id)?;
            let _ = writeln!(text, "**{}** `{id}`", c.name);
            if !c.aliases.is_empty() {
                let _ = writeln!(text, "\n呼び名：{}", c.aliases.join("、"));
            }
        }
        RenameTarget::Variable { key } => {
            let _ = writeln!(text, "**{key}**");
            match project.variables.iter().find(|v| &v.key == key) {
                Some(v) => {
                    let mut facts = vec![format!("型：{}", v.ty.name())];
                    if let Some(default) = &v.default {
                        facts.push(format!("初めの値：{default}"));
                    }
                    if let Some((min, max)) = v.range {
                        facts.push(format!("範囲：{min}〜{max}"));
                    }
                    if let Some(scope) = &v.scope {
                        facts.push(format!("スコープ：{scope}"));
                    }
                    let _ = writeln!(text, "\n{}", facts.join("　"));
                    if let Some(desc) = v.desc.as_deref().filter(|d| !d.is_empty()) {
                        let _ = writeln!(text, "\n{desc}");
                    }
                }
                None => {
                    let _ = writeln!(text, "\n宣言がありません（variables.yaml）");
                }
            }
        }
    }
    Some((text.trim_end().to_owned(), symbol.span))
}
