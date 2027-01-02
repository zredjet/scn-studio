//! 定義へ移動・参照・ホバー（言語サーバー。T3-15）：本文の位置の名前（シーンID、キャラクター、変数）から、
//! 定義の場所、すべての現れ、説明の文を作る。名前の見つけ方は名前の変更（`rename::symbol_at`）と同じ。

use std::fmt::Write as _;

use serde::Serialize;

use crate::Span;
use crate::bible::scalar_text;
use crate::ir::{Ir, IrScene};
use crate::project::{Entry, Project};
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

/// ホバー辞書の対象種別（T5-09、D099）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoverKind {
    Scene,
    Character,
    Entry,
    Variable,
}

/// ホバー辞書の構造化情報（エディタのポップアップと LSP ホバーの単一ソース。T5-09、D099）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HoverInfo {
    pub kind: HoverKind,
    pub badge: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub facts: Vec<String>,
    pub summary: Option<String>,
    pub span: Span,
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

/// キャラクター以外の設定DBエントリ（用語・伏線・場所等）の名前・呼び名がカーソル位置にあれば
/// その一致範囲（UTF-8 バイト位置）・候補エントリ一覧・一致語を返す（D097・T5-09）。
fn bible_entry_match_in_source<'p>(
    project: &'p Project,
    source: &str,
    offset: usize,
) -> Option<(Span, Vec<&'p Entry>, String)> {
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
    // 優先度：(内包か, 開始一致か, 一致長)。異なる span が境界で接するだけなら曖昧にしない。
    let mut best_rank: (u8, usize) = (0, 0);
    let mut best_span = Span::new(0, 0);
    let mut best_needle = String::new();
    let mut matches: Vec<&Entry> = Vec::new();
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
        let mut entry_rank: (u8, usize) = (0, 0);
        let mut entry_span = Span::new(0, 0);
        let mut entry_needle = "";
        for needle in &needles {
            let mut search_from = 0usize;
            while let Some(pos) = line
                .get(search_from..)
                .and_then(|s| s.find(needle.as_str()))
            {
                let start = search_from + pos;
                let end = start + needle.len();
                if start <= rel && rel <= end {
                    // 半開区間 [start, end)（特に厳密内包・開始位置）を末尾境界接触より優先する。
                    let touch: u8 = if start < rel && rel < end {
                        3
                    } else if start == rel {
                        2
                    } else {
                        1
                    };
                    let rank = (touch, needle.chars().count());
                    if rank > entry_rank {
                        entry_rank = rank;
                        entry_span = Span::new(line_start + start, line_start + end);
                        entry_needle = needle.as_str();
                    }
                }
                search_from = start + needle.chars().next().map_or(1, char::len_utf8);
            }
        }
        if entry_rank.0 == 0 {
            continue;
        }
        if entry_rank > best_rank {
            best_rank = entry_rank;
            best_span = entry_span;
            best_needle = entry_needle.to_owned();
            matches.clear();
            matches.push(entry);
        } else if entry_rank == best_rank
            && entry_span == best_span
            && !matches.iter().any(|e| e.path == entry.path)
        {
            matches.push(entry);
        }
    }
    if matches.is_empty() {
        None
    } else {
        Some((best_span, matches, best_needle))
    }
}

/// キャラクター以外の設定DBエントリ（用語・伏線・場所等）の名前・呼び名がカーソル位置にあればその定義先を返す（D097）。
fn bible_entry_at_source(
    project: &Project,
    source: &str,
    offset: usize,
) -> Option<DefinitionTarget> {
    let (_, matches, best_needle) = bible_entry_match_in_source(project, source, offset)?;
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

/// 文字列リスト項目を「、」区切りの短い表示へ整形する。
fn string_list_field(entry: &Entry, key: &str) -> Vec<String> {
    match entry.fields.get(key) {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(scalar_text)
            .filter(|s| !s.trim().is_empty())
            .collect(),
        Some(v) => scalar_text(v)
            .filter(|s| !s.trim().is_empty())
            .into_iter()
            .collect(),
        None => Vec::new(),
    }
}

/// 長いテキストを文字数上限で安全に切り詰める（1行化）。
fn clip_hover_text(raw: &str, max_chars: usize) -> Option<String> {
    let compact: String = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if compact.is_empty() {
        return None;
    }
    let mut chars = compact.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        Some(format!("{head}…"))
    } else {
        Some(head)
    }
}

/// 非キャラ設定DBエントリからホバー辞書情報を組み立てる。
fn entry_hover_info(project: &Project, entry: &Entry, span: Span) -> HoverInfo {
    let badge = project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .map_or_else(|| entry.type_id.clone(), |t| t.name.clone());
    let title = entry
        .fields
        .get("name")
        .and_then(scalar_text)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| entry.id.clone());
    let mut facts = Vec::new();
    let aliases = string_list_field(entry, "aliases");
    if !aliases.is_empty() {
        facts.push(format!("呼び名：{}", aliases.join("、")));
    }
    let avoid = string_list_field(entry, "avoid");
    if !avoid.is_empty() {
        facts.push(format!("避ける表記：{}", avoid.join("、")));
    }
    if let Some(status) = entry
        .fields
        .get("status")
        .and_then(scalar_text)
        .filter(|s| !s.trim().is_empty() && s != "active")
    {
        facts.push(format!("状態：{status}"));
    }
    if let Some(setup) = entry
        .fields
        .get("setup")
        .and_then(scalar_text)
        .filter(|s| !s.trim().is_empty())
    {
        facts.push(format!("仕込み：{setup}"));
    }
    let payoff = string_list_field(entry, "payoff");
    if !payoff.is_empty() {
        facts.push(format!("回収：{}", payoff.join("、")));
    }
    let summary_keys = [
        "summary",
        "meaning",
        "description",
        "rule",
        "overview",
        "purpose",
        "personality",
        "detail",
        "note",
    ];
    let mut summary = summary_keys.iter().find_map(|k| {
        entry
            .fields
            .get(*k)
            .and_then(scalar_text)
            .and_then(|s| clip_hover_text(&s, 160))
    });
    if summary.is_none() {
        summary = clip_hover_text(&entry.body, 160);
    }
    HoverInfo {
        kind: HoverKind::Entry,
        badge,
        title,
        subtitle: Some(entry.id.clone()),
        facts,
        summary,
        span,
    }
}

/// キャラクター向けのホバー情報を単一経路で組み立てる（名前参照・ID参照で同一内容を返す）。
fn character_hover_info(project: &Project, id: &str, span: Span) -> Option<HoverInfo> {
    let c = project.characters.iter().find(|c| c.id == id)?;
    let char_type = project.bible.character_type();
    let entry = project
        .bible
        .entries
        .iter()
        .find(|e| e.type_id == char_type && e.id == id);
    let mut facts = Vec::new();
    if !c.aliases.is_empty() {
        facts.push(format!("呼び名：{}", c.aliases.join("、")));
    }
    if let Some(e) = entry {
        if let Some(fp) = e
            .fields
            .get("first_person")
            .and_then(scalar_text)
            .filter(|s| !s.trim().is_empty())
        {
            facts.push(format!("一人称：{fp}"));
        }
        if let Some(speech) = e
            .fields
            .get("speech")
            .and_then(scalar_text)
            .and_then(|s| clip_hover_text(&s, 80))
        {
            facts.push(format!("口調：{speech}"));
        }
    }
    let summary = entry.and_then(|e| {
        ["personality", "want", "conflict", "role", "summary"]
            .iter()
            .find_map(|k| {
                e.fields
                    .get(*k)
                    .and_then(scalar_text)
                    .and_then(|s| clip_hover_text(&s, 140))
            })
            .or_else(|| clip_hover_text(&e.body, 140))
    });
    Some(HoverInfo {
        kind: HoverKind::Character,
        badge: "キャラクター".to_owned(),
        title: c.name.clone(),
        subtitle: Some(c.id.clone()),
        facts,
        summary,
        span,
    })
}

/// ホバー位置の解決にプロジェクト全体の IR 解析（シーン参照）が必要か判定する。
pub fn hover_needs_ir(project: &Project, source: &str, offset: usize) -> bool {
    matches!(
        lookup_at_source(project, source, offset),
        SourceLookup::Symbol(sym) if matches!(sym.target, RenameTarget::Scene { .. })
    )
}

/// 任意の本文バッファ（未保存の編集を含む）に対する構造化ホバー情報（アプリのエディタ・LSP 共通。T5-09、D099）。
/// シーン以外のホバー（キャラ・変数・設定DBエントリ）では `ir` が `None` でも完結する。
pub fn hover_info_in_source_opt(
    project: &Project,
    ir: Option<&Ir>,
    source: &str,
    offset: usize,
) -> Option<HoverInfo> {
    let symbol = match lookup_at_source(project, source, offset) {
        SourceLookup::Symbol(symbol) => Some(symbol),
        SourceLookup::UnregisteredCharacter(_) | SourceLookup::AmbiguousCharacter { .. } => {
            return None;
        }
        SourceLookup::None => None,
    };
    let Some(symbol) = symbol else {
        let (span, matches, _) = bible_entry_match_in_source(project, source, offset)?;
        return match matches.as_slice() {
            [entry] => Some(entry_hover_info(project, entry, span)),
            _ => None,
        };
    };
    match &symbol.target {
        RenameTarget::Scene { id } => {
            let ir = ir?;
            let scene = ir
                .scenes
                .iter()
                .find(|s| &s.id == id && is_explicit_scene(project, s))?;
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
            let summary = scene
                .meta
                .summary
                .as_deref()
                .and_then(|s| clip_hover_text(s, 180));
            Some(HoverInfo {
                kind: HoverKind::Scene,
                badge: "シーン".to_owned(),
                title: scene.title.clone(),
                subtitle: Some(format!("#{id}")),
                facts,
                summary,
                span: symbol.span,
            })
        }
        RenameTarget::CharacterName { id } => character_hover_info(project, id, symbol.span),
        RenameTarget::EntryId { type_id, id } => {
            if type_id == project.bible.character_type() {
                return character_hover_info(project, id, symbol.span);
            }
            let entry = project
                .bible
                .entries
                .iter()
                .find(|e| e.type_id == *type_id && &e.id == id)?;
            Some(entry_hover_info(project, entry, symbol.span))
        }
        RenameTarget::Variable { key } => {
            let mut facts = Vec::new();
            let mut summary = None;
            match project.variables.iter().find(|v| &v.key == key) {
                Some(v) => {
                    facts.push(format!("型：{}", v.ty.name()));
                    if let Some(default) = &v.default {
                        facts.push(format!("初めの値：{default}"));
                    }
                    if let Some((min, max)) = v.range {
                        facts.push(format!("範囲：{min}〜{max}"));
                    }
                    if let Some(scope) = &v.scope {
                        facts.push(format!("スコープ：{scope}"));
                    }
                    summary = v.desc.as_deref().and_then(|d| clip_hover_text(d, 160));
                }
                None => {
                    facts.push("宣言がありません（variables.yaml）".to_owned());
                }
            }
            Some(HoverInfo {
                kind: HoverKind::Variable,
                badge: "変数".to_owned(),
                title: key.clone(),
                subtitle: None,
                facts,
                summary,
                span: symbol.span,
            })
        }
    }
}

/// 任意の本文バッファ（未保存の編集を含む）に対する構造化ホバー情報（アプリのエディタ・LSP 共通。T5-09、D099）。
pub fn hover_info_in_source(
    project: &Project,
    ir: &Ir,
    source: &str,
    offset: usize,
) -> Option<HoverInfo> {
    hover_info_in_source_opt(project, Some(ir), source, offset)
}

/// ホバーの文（Markdown）と、名前の範囲（LSP 用）。
pub fn hover(project: &Project, ir: &Ir, file: &str, offset: usize) -> Option<(String, Span)> {
    let source = &project.files.iter().find(|f| f.path == file)?.text;
    let info = hover_info_in_source(project, ir, source, offset)?;
    let mut text = String::new();
    match &info.subtitle {
        Some(sub) => {
            let _ = writeln!(text, "**{}** `{sub}`", info.title);
        }
        None => {
            let _ = writeln!(text, "**{}**", info.title);
        }
    }
    if !info.facts.is_empty() {
        let _ = writeln!(text, "\n{}", info.facts.join("　"));
    }
    if let Some(summary) = &info.summary {
        let _ = writeln!(text, "\n{summary}");
    }
    Some((text.trim_end().to_owned(), info.span))
}
