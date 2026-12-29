//! キャラクター変更の影響範囲スキャン（T4-41、D096）：
//! - 設定の「変更前 → 変更後」差分（[`FieldDiffItem`]・[`diff_entry_texts`]・[`diff_entry_maps`]）
//! - コアの逆引き（[`crate::bible::entry_usage`]）・本文言及・あらすじ・伏線・関係を使った事実ベースの影響範囲（[`ImpactScope`]・[`compute_impact_scope`]）
//! - 文脈項目 `impact_scope`（段階的に短縮可能で8Kでも根拠を残す）と、先に削れる `impact_excerpts`
//! - 出力形式 `impact_findings` の閉じた strict JSON Schema と、実在ターゲットへの厳密解決
//!
//! 実装はまずキャラクターに集中しつつ、データ構造は将来のほかの設定DBの型へそのまま広げられる素直な形にする。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::client::OutputSchema;
use super::context::{ContextSources, NO_ROUTE_LABEL, scene_source, scene_summaries};
use super::develop::{
    EntryTarget, append_prompt, editable_fields, entry_display_name, extract_paren_id, find_entry,
    outgoing_refs, render_plain, render_value,
};
use super::fielddraft::is_empty_value;
use super::run::{FindingSeverity, parse_json_items_strict};
use super::task::AiTask;
use crate::Span;
use crate::bible::{
    FORESHADOW_PAYOFF, FORESHADOW_TYPE, FieldType, body_of, entry_usage, front_fields,
    has_unterminated_front, scalar_text,
};
use crate::index::{Index, build_index};
use crate::ir::Ir;
use crate::project::{Entry, Project};
use crate::provenance::BODY_KEY;

/// `impact_scope` に載せるシーン数・関連エントリ数・あらすじ文字数の上限。
const MAX_SCOPE_SCENES: usize = 40;
const MAX_SCOPE_SCENES_COMPACT: usize = 30;
const MAX_SCOPE_RELATED: usize = 24;
const MAX_SCOPE_SYNOPSES_FULL: usize = 8;
const MAX_SCOPE_SYNOPSIS_CHARS: usize = 600;
const MAX_SCOPE_SYNOPSIS_COMPACT_CHARS: usize = 120;
const MAX_SCOPE_RELATED_FIELD_CHARS: usize = 180;
const MAX_SCOPE_RELATED_BODY_CHARS: usize = 240;
/// 差分ブロックで 1 つの変更前／変更後の値に載せる最大文字数（8K 予算で `#body` 等の肥大化を防ぐ）。
const MAX_DIFF_VALUE_CHARS: usize = 500;
/// `impact_excerpts` に載せるシーン数と 1 シーンあたり行数の上限。
const MAX_EXCERPT_SCENES: usize = 10;
const MAX_EXCERPT_LINES_PER_SCENE: usize = 14;
/// 画面プレビュー用のあらすじ抜粋文字数上限。
const MAX_SYNOPSIS_PREVIEW_CHARS: usize = 220;

/// 設定項目の「変更前 → 変更後」差分1件（本文は `key == "#body"`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldDiffItem {
    pub key: String,
    #[serde(default)]
    pub before: Option<Value>,
    #[serde(default)]
    pub after: Option<Value>,
}

/// 影響範囲スキャンのリクエスト（`ai_prepare` / `ai_run` の `route` JSON）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactScanRequest {
    pub entry: String,
    /// 明示的な変更差分（採用直後や採用前ドライランから渡す）。
    #[serde(default)]
    pub diffs: Vec<FieldDiffItem>,
    /// 変更前のファイル全文（`diffs` が空のときに現在の中身との差分をコアで計算する）。
    #[serde(default)]
    pub before_text: Option<String>,
    /// 自由記述の変更内容（手編集や方針検討中のスキャン用）。
    #[serde(default)]
    pub change_summary: Option<String>,
    /// 特に気をつけたい観点（任意）。
    #[serde(default)]
    pub focus: Option<String>,
}

/// 影響先の種別（既存シーン・あらすじ・他キャラ・関係・伏線・その他設定DBエントリ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImpactTargetKind {
    Scene,
    Synopsis,
    Character,
    Relationship,
    Foreshadow,
    Entry,
}

impl ImpactTargetKind {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "scene" | "シーン" | "story" => Some(Self::Scene),
            "synopsis" | "plot" | "あらすじ" => Some(Self::Synopsis),
            "character" | "キャラ" | "キャラクター" => Some(Self::Character),
            "relationship" | "relation" | "関係" | "関係性" => Some(Self::Relationship),
            "foreshadow" | "foreshadowing" | "伏線" => Some(Self::Foreshadow),
            "entry" | "bible" | "設定" | "その他" => Some(Self::Entry),
            _ => None,
        }
    }

    pub(crate) fn from_type_id(project: &Project, type_id: &str) -> Self {
        if type_id == project.bible.character_type() {
            Self::Character
        } else if type_id == "relationship" {
            Self::Relationship
        } else if type_id == FORESHADOW_TYPE {
            Self::Foreshadow
        } else {
            Self::Entry
        }
    }
}

/// 影響範囲スキャンの指摘1件（コアで実在ターゲットへ解決済み）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactFinding {
    pub target_kind: ImpactTargetKind,
    /// 解決済みターゲットID（シーンID・エントリID・ルート名など）。
    pub target_id: Option<String>,
    /// 表示用の名前（解決できれば実名・題名、未解決なら応答の記述）。
    pub target_label: String,
    /// 作品フォルダ内のファイルパス（実在確認済みのみ `Some`）。
    pub file: Option<String>,
    /// 本文の位置（`.scn` の該当行またはシーン見出し）。
    pub span: Option<Span>,
    /// 行ID（`^` を除く）。
    pub line: Option<String>,
    pub severity: FindingSeverity,
    pub message: String,
    pub suggestion: Option<String>,
    /// 指定された対象（または行ID）が実在するデータへ解決できなかった。
    pub unresolved: bool,
}

/// コア計算の影響シーン1件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImpactSceneRef {
    pub scene: String,
    pub title: String,
    pub file: String,
    pub route: Option<String>,
    pub span: Span,
    pub count: usize,
    pub summary: String,
    /// 話者・立ち絵・退場としては登場せず、本文や要約での言及のみか。
    pub mention_only: bool,
}

/// コア計算の影響あらすじ1件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImpactSynopsisRef {
    pub file: String,
    pub route: Option<String>,
    /// 名前・呼び名が本文に直接出ているか（false は登場シーンのルート一致）。
    pub direct_mention: bool,
    pub excerpt: String,
}

/// コア計算の関連エントリ1件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImpactEntryRef {
    pub target_kind: ImpactTargetKind,
    pub type_id: String,
    pub type_name: String,
    pub id: String,
    pub name: String,
    pub path: String,
    pub relation: String,
}

/// コアの逆引きで求めた影響範囲の全体（AI 呼び出し前から画面へ出せる事実データ）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImpactScope {
    pub entry_path: String,
    pub entry_id: String,
    pub entry_name: String,
    pub entry_type: String,
    pub scenes: Vec<ImpactSceneRef>,
    pub synopses: Vec<ImpactSynopsisRef>,
    pub related_entries: Vec<ImpactEntryRef>,
    pub variables: Vec<String>,
    pub diffs: Vec<FieldDiffItem>,
}

/// `context::assemble` が使う `impact_scope` の段階的短縮版と `impact_excerpts`・重複除外パス。
pub(crate) struct ImpactScopeParts {
    pub full: String,
    pub compact: String,
    pub minimal: String,
    pub excerpts: Option<String>,
    pub related_paths: BTreeSet<String>,
}

fn normalize_value_for_diff(value: Option<&Value>) -> Option<Value> {
    let val = value?;
    if is_empty_value(Some(val)) {
        return None;
    }
    match val {
        Value::String(s) => {
            let norm = s.replace("\r\n", "\n");
            let trimmed = norm.trim();
            (!trimmed.is_empty()).then(|| Value::String(trimmed.to_owned()))
        }
        Value::Array(arr) => {
            let items: Vec<Value> = arr
                .iter()
                .filter_map(|v| normalize_value_for_diff(Some(v)))
                .collect();
            (!items.is_empty()).then_some(Value::Array(items))
        }
        other => Some(other.clone()),
    }
}

/// 変更前・変更後のフロントマター対応表と本文から項目ごとの差分（[`FieldDiffItem`]）を直接求める。
pub fn diff_entry_maps(
    project: &Project,
    entry: &Entry,
    before_map: &BTreeMap<String, Value>,
    before_body: &str,
    after_map: &BTreeMap<String, Value>,
    after_body: &str,
) -> Vec<FieldDiffItem> {
    let mut ordered_keys: Vec<String> = Vec::new();
    if before_map.get("name") != after_map.get("name") {
        ordered_keys.push("name".to_owned());
    }
    for def in editable_fields(project, &entry.type_id) {
        if !ordered_keys.contains(&def.key) {
            ordered_keys.push(def.key.clone());
        }
    }
    let mut extras: BTreeSet<String> = BTreeSet::new();
    for k in before_map.keys().chain(after_map.keys()) {
        if !matches!(k.as_str(), "id" | "name" | "status") && !ordered_keys.contains(k) {
            extras.insert(k.clone());
        }
    }
    ordered_keys.extend(extras);

    let mut diffs = Vec::new();
    for key in ordered_keys {
        let before = normalize_value_for_diff(before_map.get(&key));
        let after = normalize_value_for_diff(after_map.get(&key));
        if before != after {
            diffs.push(FieldDiffItem { key, before, after });
        }
    }

    let before_body = normalize_value_for_diff(Some(&Value::String(before_body.to_owned())));
    let after_body = normalize_value_for_diff(Some(&Value::String(after_body.to_owned())));
    if before_body != after_body {
        diffs.push(FieldDiffItem {
            key: BODY_KEY.to_owned(),
            before: before_body,
            after: after_body,
        });
    }
    diffs
}

/// 2つのエントリ全文（変更前・変更後）から項目ごとの差分（[`FieldDiffItem`]）を求める。
/// フロントマターが未終端または YAML として読めない場合は誤差分を防ぐためエラーにする。
pub fn diff_entry_texts(
    project: &Project,
    entry_path: &str,
    before_text: &str,
    after_text: &str,
) -> Result<Vec<FieldDiffItem>, String> {
    let entry = find_entry(project, entry_path)?;
    if has_unterminated_front(before_text) {
        return Err("変更前のフロントマターに閉じの `---` がありません".to_owned());
    }
    if has_unterminated_front(after_text) {
        return Err("変更後のフロントマターに閉じの `---` がありません".to_owned());
    }
    let before_map = front_fields(before_text)
        .map_err(|e| format!("変更前のフロントマターを読めません：{e}"))?;
    let after_map =
        front_fields(after_text).map_err(|e| format!("変更後のフロントマターを読めません：{e}"))?;
    Ok(diff_entry_maps(
        project,
        entry,
        &before_map,
        body_of(before_text),
        &after_map,
        body_of(after_text),
    ))
}

/// 変更前テキストと現在ロード済みの `Entry` の差分を求める（プレビューと実行で共通化）。
pub fn diff_entry_against_loaded(
    project: &Project,
    entry_path: &str,
    before_text: &str,
) -> Result<Vec<FieldDiffItem>, String> {
    let entry = find_entry(project, entry_path)?;
    if has_unterminated_front(before_text) {
        return Err("変更前のフロントマターに閉じの `---` がありません".to_owned());
    }
    let before_map = front_fields(before_text)
        .map_err(|e| format!("変更前のフロントマターを読めません：{e}"))?;
    Ok(diff_entry_maps(
        project,
        entry,
        &before_map,
        body_of(before_text),
        &entry.fields,
        &entry.body,
    ))
}

/// 明示的な `FieldDiffItem` 一覧を正規化・検証する（プレビューと実行で共通化。削除された独自キーも保持する）。
pub fn normalize_explicit_diffs(
    project: &Project,
    entry: &Entry,
    diffs: &[FieldDiffItem],
) -> Vec<FieldDiffItem> {
    let defs = editable_fields(project, &entry.type_id);
    let mut out = Vec::new();
    for item in diffs {
        let key = item.key.trim();
        if key.is_empty()
            || key != item.key
            || key.chars().any(char::is_control)
            || matches!(key, "id" | "status")
        {
            continue;
        }
        let before = normalize_value_for_diff(item.before.as_ref());
        let after = normalize_value_for_diff(item.after.as_ref());
        if before == after {
            continue;
        }
        let known = key == BODY_KEY
            || key == "name"
            || defs.iter().any(|d| d.key == key)
            || entry.fields.contains_key(key)
            || before.is_some();
        if !known {
            continue;
        }
        out.push(FieldDiffItem {
            key: key.to_owned(),
            before,
            after,
        });
    }
    out
}

fn push_unique(out: &mut Vec<String>, s: &str) {
    let trimmed = s.trim();
    if !trimmed.is_empty() && !out.iter().any(|x| x == trimmed) {
        out.push(trimmed.to_owned());
    }
}

fn push_needles_from_value(out: &mut Vec<String>, key: &str, value: &Value) {
    match (key, value) {
        ("name", v) => {
            if let Some(s) = scalar_text(v) {
                push_unique(out, &s);
            }
        }
        ("aliases", Value::Array(arr)) => {
            for v in arr {
                if let Some(s) = scalar_text(v) {
                    push_unique(out, &s);
                }
            }
        }
        ("aliases", v) => {
            if let Some(s) = scalar_text(v) {
                push_unique(out, &s);
            }
        }
        _ => {}
    }
}

fn entry_needles_with_diffs(entry: &Entry, diffs: &[FieldDiffItem]) -> Vec<String> {
    let mut out = Vec::new();
    push_unique(&mut out, &entry_display_name(entry));
    if let Some(val) = entry.fields.get("aliases") {
        push_needles_from_value(&mut out, "aliases", val);
    }
    for d in diffs {
        if matches!(d.key.as_str(), "name" | "aliases") {
            if let Some(ref v) = d.before {
                push_needles_from_value(&mut out, &d.key, v);
            }
            if let Some(ref v) = d.after {
                push_needles_from_value(&mut out, &d.key, v);
            }
        }
    }
    out
}

fn is_cjk_ideograph(c: char) -> bool {
    matches!(
        c,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2A6DF}'
    )
}

/// 本文・要約が名前／呼び名に言及しているか。
/// - 1文字の漢字名（例：`灯`）は複合語（`街灯`・`点灯`・`灯台`）での誤爆を避けるため前後が漢字でない箇所のみ一致させる。
/// - ASCII のみの名前・ID は英数字の単語境界を要求する。
fn text_mentions_needle(text: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let char_count = needle.chars().count();
    let ascii_word = needle
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ascii_word && char_count >= 2 {
        return text.contains(needle);
    }
    for (idx, _) in text.match_indices(needle) {
        let prev = text.get(..idx).and_then(|head| head.chars().next_back());
        let next = text
            .get(idx + needle.len()..)
            .and_then(|tail| tail.chars().next());
        if ascii_word {
            let left_ok = prev.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
            let right_ok = next.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
            if left_ok && right_ok {
                return true;
            }
        } else {
            // 1文字の非ASCII名（漢字1文字など）：前後が漢字なら熟語の一部とみなして除外する。
            let left_ok = prev.is_none_or(|c| !is_cjk_ideograph(c));
            let right_ok = next.is_none_or(|c| !is_cjk_ideograph(c));
            if left_ok && right_ok {
                return true;
            }
        }
    }
    false
}

fn text_mentions_any(text: &str, needles: &[String]) -> bool {
    needles.iter().any(|n| text_mentions_needle(text, n))
}

fn truncate_chars(text: &str, max: usize) -> String {
    let mut iter = text.chars();
    let head: String = iter.by_ref().take(max).collect();
    if iter.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// あらすじ本文から `needles` が現れる行とその前後1行を優先的に窓抜き出しする。
/// 直接言及が無い（ルート一致のみ）ときは先頭から `max_chars` 文字まで返す。
fn synopsis_window(body: &str, needles: &[String], max_chars: usize) -> String {
    let non_empty: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if non_empty.is_empty() {
        return String::new();
    }
    let mut keep: BTreeSet<usize> = BTreeSet::new();
    for (i, line) in non_empty.iter().enumerate() {
        if text_mentions_any(line, needles) {
            if i > 0 {
                keep.insert(i - 1);
            }
            keep.insert(i);
            if i + 1 < non_empty.len() {
                keep.insert(i + 1);
            }
        }
    }
    if keep.is_empty() {
        return truncate_chars(&non_empty.join("\n"), max_chars);
    }
    let mut out = String::new();
    let mut prev: Option<usize> = None;
    let mut total_chars = 0usize;
    for idx in keep {
        let Some(line) = non_empty.get(idx) else {
            continue;
        };
        let sep = if prev.is_none() {
            ""
        } else if prev.is_some_and(|p| idx > p + 1) {
            "\n…\n"
        } else {
            "\n"
        };
        let add_chars = sep.chars().count() + line.chars().count();
        if total_chars + add_chars > max_chars {
            let remain = max_chars.saturating_sub(total_chars + sep.chars().count());
            if remain >= 12 {
                out.push_str(sep);
                out.push_str(&truncate_chars(line, remain));
            } else if !out.ends_with('…') && !out.is_empty() {
                out.push('…');
            }
            break;
        }
        out.push_str(sep);
        out.push_str(line);
        total_chars += add_chars;
        prev = Some(idx);
    }
    out
}

fn synopsis_excerpt(body: &str, needles: &[String], max_chars: usize) -> String {
    let non_empty: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if non_empty.is_empty() {
        return String::new();
    }
    let matched: Vec<&str> = non_empty
        .iter()
        .copied()
        .filter(|l| text_mentions_any(l, needles))
        .take(3)
        .collect();
    let chosen = if matched.is_empty() {
        non_empty.into_iter().take(3).collect::<Vec<_>>()
    } else {
        matched
    };
    truncate_chars(&chosen.join(" / "), max_chars)
}

pub(crate) fn entry_scene_refs(project: &Project, entry: &Entry) -> Vec<String> {
    let mut scenes = Vec::new();
    for (target_type, id) in outgoing_refs(project, entry) {
        if target_type == "scene" && !scenes.contains(&id) {
            scenes.push(id);
        }
    }
    // 伏線の payoff は単一参照でも配列でも書ける特例がある。
    if entry.type_id == FORESHADOW_TYPE
        && let Some(val) = entry.fields.get(FORESHADOW_PAYOFF)
    {
        match val {
            Value::String(s) => {
                let id = s.trim();
                if !id.is_empty() && !scenes.iter().any(|x| x == id) {
                    scenes.push(id.to_owned());
                }
            }
            Value::Array(arr) => {
                for v in arr {
                    if let Some(id) = v.as_str().map(str::trim).filter(|s| !s.is_empty())
                        && !scenes.iter().any(|x| x == id)
                    {
                        scenes.push(id.to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    scenes
}

/// `entry_context` 用：`impact_scope` 内で関連エントリとして実際に渡す項目と字数。
pub(crate) fn impact_related_parts(project: &Project, entry: &Entry) -> Vec<(String, String)> {
    let mut parts = Vec::new();
    for def in editable_fields(project, &entry.type_id) {
        if let Some(val) = entry.fields.get(&def.key)
            && let Some(rendered) = render_value(project, &def.kind, val)
        {
            parts.push((
                def.label.clone(),
                truncate_chars(&rendered, MAX_SCOPE_RELATED_FIELD_CHARS),
            ));
        }
    }
    if !entry.body.trim().is_empty() {
        parts.push((
            "本文".to_owned(),
            truncate_chars(entry.body.trim(), MAX_SCOPE_RELATED_BODY_CHARS),
        ));
    }
    parts
}

/// `.scn` シーン先頭のメタ情報ブロック（`--- ... ---`）のうち、本文検索の対象とすべき行かを判定する。
/// 見出し行（index 0）および `summary:` 以外のメタ情報行は除外する。
fn searchable_scene_lines(src: &str) -> Vec<(usize, &str)> {
    let all: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    let mut in_meta = false;
    let mut meta_seen = false;
    for (i, line) in all.iter().enumerate() {
        if i == 0 {
            continue;
        }
        let trimmed = line.trim();
        if !meta_seen && trimmed.is_empty() {
            continue;
        }
        if !meta_seen && trimmed == "---" {
            in_meta = true;
            meta_seen = true;
            continue;
        }
        if in_meta {
            if trimmed == "---" {
                in_meta = false;
            } else if trimmed.starts_with("summary:") {
                out.push((i, *line));
            }
            continue;
        }
        meta_seen = true;
        out.push((i, *line));
    }
    out
}

/// `diffs` の変更前（`before`）に含まれていた参照先エントリを集める（変更で外れた参照も逆引きに残す）。
fn removed_refs_from_diffs(
    project: &Project,
    entry: &Entry,
    diffs: &[FieldDiffItem],
) -> Vec<(String, String, String)> {
    let defs = editable_fields(project, &entry.type_id);
    let mut out = Vec::new();
    for d in diffs {
        let Some(ref before) = d.before else {
            continue;
        };
        let Some(def) = defs.iter().find(|f| f.key == d.key) else {
            continue;
        };
        match &def.kind {
            FieldType::Ref { target } => {
                if let Some(id) = before.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    out.push((target.clone(), id.to_owned(), def.label.clone()));
                }
            }
            FieldType::List { item } => {
                if let FieldType::Ref { target } = item.as_ref()
                    && let Some(arr) = before.as_array()
                {
                    for v in arr {
                        if let Some(id) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            out.push((target.clone(), id.to_owned(), def.label.clone()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// エントリの影響範囲（登場・言及シーン・あらすじ・関連エントリ・伏線・変数）をコアの逆引きで求める。
pub fn compute_impact_scope(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    entry_path: &str,
    diffs: Vec<FieldDiffItem>,
) -> Result<ImpactScope, String> {
    let entry = find_entry(project, entry_path)?;
    let index = build_index(project, ir);
    compute_impact_scope_with_index(project, ir, &index, sources, entry, diffs)
}

fn compute_impact_scope_with_index(
    project: &Project,
    ir: &Ir,
    index: &Index,
    sources: &ContextSources,
    entry: &Entry,
    diffs: Vec<FieldDiffItem>,
) -> Result<ImpactScope, String> {
    let usage = entry_usage(project, ir, index, &entry.path)
        .ok_or_else(|| format!("設定DBのエントリ {} の逆引きを作れません", entry.path))?;

    let summary_map: BTreeMap<String, (Option<String>, String)> =
        scene_summaries(project, ir, &sources.summaries)
            .into_iter()
            .map(|s| (s.scene, (s.route, s.summary)))
            .collect();

    let usage_scenes: BTreeMap<&str, _> = usage
        .scenes
        .iter()
        .map(|sc| (sc.scene.as_str(), sc))
        .collect();

    let needles = entry_needles_with_diffs(entry, &diffs);

    // 登場シーン（entry_usage）と言及のみのシーン（本文・summary・題名に名前／旧名／呼び名が出る）を IR 順で統合する。
    let mut scenes: Vec<ImpactSceneRef> = Vec::new();
    for ir_sc in &ir.scenes {
        let (route, summary) = summary_map
            .get(&ir_sc.id)
            .cloned()
            .unwrap_or_else(|| (ir_sc.meta.route.clone(), String::new()));
        if let Some(sc) = usage_scenes.get(ir_sc.id.as_str()) {
            scenes.push(ImpactSceneRef {
                scene: sc.scene.clone(),
                title: sc.title.clone(),
                file: sc.file.clone(),
                route,
                span: sc.span,
                count: sc.count,
                summary,
                mention_only: false,
            });
            continue;
        }
        if needles.is_empty() {
            continue;
        }
        let mut hit_count = 0usize;
        if let Some(src) = scene_source(project, ir, &ir_sc.id) {
            for (_, line) in searchable_scene_lines(src) {
                if text_mentions_any(line, &needles) {
                    hit_count += 1;
                }
            }
        }
        let title_or_summary =
            text_mentions_any(&ir_sc.title, &needles) || text_mentions_any(&summary, &needles);
        if hit_count > 0 || title_or_summary {
            scenes.push(ImpactSceneRef {
                scene: ir_sc.id.clone(),
                title: ir_sc.title.clone(),
                file: ir_sc.file.clone(),
                route,
                span: ir_sc.span,
                count: hit_count.max(usize::from(title_or_summary)),
                summary,
                mention_only: true,
            });
        }
    }

    let scene_routes: BTreeSet<Option<&str>> = scenes.iter().map(|s| s.route.as_deref()).collect();
    let mut synopses = Vec::new();
    for syn in &sources.synopses.synopses {
        let direct_mention = text_mentions_any(&syn.body, &needles);
        let route_match = !scenes.is_empty() && scene_routes.contains(&syn.route.as_deref());
        if direct_mention || route_match {
            synopses.push(ImpactSynopsisRef {
                file: syn.file.clone(),
                route: syn.route.clone(),
                direct_mention,
                excerpt: synopsis_excerpt(&syn.body, &needles, MAX_SYNOPSIS_PREVIEW_CHARS),
            });
        }
    }

    let type_names: BTreeMap<&str, &str> = project
        .bible
        .types
        .iter()
        .map(|t| (t.id.as_str(), t.name.as_str()))
        .collect();
    let mut related_map: BTreeMap<String, ImpactEntryRef> = BTreeMap::new();
    let mut add_related = |other: &Entry, relation: String| {
        if other.path == entry.path {
            return;
        }
        related_map
            .entry(other.path.clone())
            .and_modify(|existing| {
                if !existing.relation.contains(&relation) {
                    existing.relation = format!("{}・{relation}", existing.relation);
                }
            })
            .or_insert_with(|| ImpactEntryRef {
                target_kind: ImpactTargetKind::from_type_id(project, &other.type_id),
                type_id: other.type_id.clone(),
                type_name: type_names
                    .get(other.type_id.as_str())
                    .copied()
                    .unwrap_or(other.type_id.as_str())
                    .to_owned(),
                id: other.id.clone(),
                name: entry_display_name(other),
                path: other.path.clone(),
                relation,
            });
    };

    for r in &usage.refs_in {
        if let Some(path) = r.path.as_deref()
            && let Some(other) = project.bible.entries.iter().find(|e| e.path == path)
        {
            add_related(other, format!("参照されている（{}）", r.label));
        }
    }
    for r in &usage.refs_out {
        if r.kind == "entry"
            && r.exists
            && let Some(path) = r.path.as_deref()
            && let Some(other) = project.bible.entries.iter().find(|e| e.path == path)
        {
            add_related(other, format!("参照している（{}）", r.label));
        }
    }
    for (target_type, ref_id, label) in removed_refs_from_diffs(project, entry, &diffs) {
        if let Some(other) = project
            .bible
            .entries
            .iter()
            .find(|e| e.type_id == target_type && e.id == ref_id)
        {
            add_related(other, format!("変更前に参照（{label}）"));
        }
    }

    // 登場・言及シーンに仕込み・回収・大事なシーンが重なる伏線・関係も自動で拾う（related 未入力でも取りこぼさない）。
    let scene_ids: BTreeSet<&str> = scenes.iter().map(|s| s.scene.as_str()).collect();
    if !scene_ids.is_empty() {
        for other in &project.bible.entries {
            if other.path == entry.path
                || (other.type_id != FORESHADOW_TYPE && other.type_id != "relationship")
            {
                continue;
            }
            let shared: Vec<String> = entry_scene_refs(project, other)
                .into_iter()
                .filter(|sid| scene_ids.contains(sid.as_str()))
                .collect();
            if !shared.is_empty() {
                add_related(
                    other,
                    format!("登場シーンで関わる（{}）", shared.join("・")),
                );
            }
        }
    }

    let mut related_entries: Vec<ImpactEntryRef> = related_map.into_values().collect();
    related_entries.sort_by(|a, b| {
        let rank = |k: ImpactTargetKind| match k {
            ImpactTargetKind::Relationship => 0,
            ImpactTargetKind::Foreshadow => 1,
            ImpactTargetKind::Character => 2,
            ImpactTargetKind::Entry => 3,
            ImpactTargetKind::Scene | ImpactTargetKind::Synopsis => 4,
        };
        rank(a.target_kind)
            .cmp(&rank(b.target_kind))
            .then_with(|| a.path.cmp(&b.path))
    });

    let variables: Vec<String> = usage.variables.into_iter().map(|v| v.key).collect();

    Ok(ImpactScope {
        entry_path: entry.path.clone(),
        entry_id: entry.id.clone(),
        entry_name: entry_display_name(entry),
        entry_type: entry.type_id.clone(),
        scenes,
        synopses,
        related_entries,
        variables,
        diffs,
    })
}

fn render_diff_value(project: &Project, entry: &Entry, key: &str, value: Option<&Value>) -> String {
    let Some(val) = value else {
        return "（未設定）".to_owned();
    };
    if is_empty_value(Some(val)) {
        return "（未設定）".to_owned();
    }
    if key == BODY_KEY {
        return val
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| "（未設定）".to_owned(), str::to_owned);
    }
    let ty = project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .and_then(|t| t.fields.iter().find(|f| f.key == key))
        .map(|f| &f.kind);
    match ty {
        Some(kind) => render_value(project, kind, val).unwrap_or_else(|| "（未設定）".to_owned()),
        None => render_plain(val).unwrap_or_else(|| "（未設定）".to_owned()),
    }
}

/// 長文（`#body`・`longtext` 等）の差分では共通の前後行を省きつつ各側を上限文字数に収める（8K 予算保護）。
fn compact_diff_pair(before: String, after: String, max_chars: usize) -> (String, String) {
    if before.chars().count() <= max_chars && after.chars().count() <= max_chars {
        return (before, after);
    }
    let b_lines: Vec<&str> = before.lines().collect();
    let a_lines: Vec<&str> = after.lines().collect();
    if b_lines.len() > 1 || a_lines.len() > 1 {
        let mut head = 0usize;
        while head < b_lines.len() && head < a_lines.len() && b_lines.get(head) == a_lines.get(head)
        {
            head += 1;
        }
        let mut b_tail = b_lines.len();
        let mut a_tail = a_lines.len();
        while b_tail > head && a_tail > head && b_lines.get(b_tail - 1) == a_lines.get(a_tail - 1) {
            b_tail -= 1;
            a_tail -= 1;
        }
        let slice = |lines: &[&str], tail: usize| -> String {
            let mut parts = Vec::new();
            if head > 0 {
                parts.push("…".to_owned());
            }
            let body = lines
                .get(head..tail)
                .map(|s| s.join("\n"))
                .unwrap_or_default();
            if !body.is_empty() {
                parts.push(body);
            }
            if tail < lines.len() {
                parts.push("…".to_owned());
            }
            truncate_chars(&parts.join("\n"), max_chars)
        };
        return (slice(&b_lines, b_tail), slice(&a_lines, a_tail));
    }
    (
        truncate_chars(&before, max_chars),
        truncate_chars(&after, max_chars),
    )
}

fn field_label_for(project: &Project, entry: &Entry, key: &str) -> String {
    if key == BODY_KEY {
        return "本文".to_owned();
    }
    if key == "name" {
        return "名前".to_owned();
    }
    project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .and_then(|t| t.fields.iter().find(|f| f.key == key))
        .map_or_else(|| key.to_owned(), |f| f.label.clone())
}

/// 保護節 `target_entry`（または `target_entry` が無い場合の `impact_scope`）へ差し込む
/// 「設定の変更差分（変更前 → 変更後）」ブロックを整形する。
pub(crate) fn render_diff_block(
    project: &Project,
    entry: &Entry,
    diffs: Option<&[FieldDiffItem]>,
    change_summary: Option<&str>,
) -> Option<String> {
    let has_diffs = diffs.is_some_and(|d| !d.is_empty());
    let summary = change_summary.map(str::trim).filter(|s| !s.is_empty());
    if !has_diffs && summary.is_none() {
        return None;
    }
    let mut lines = vec!["### 設定の変更差分（変更前 → 変更後）".to_owned()];
    if let Some(diffs) = diffs {
        for item in diffs {
            let label = field_label_for(project, entry, &item.key);
            let raw_before = render_diff_value(project, entry, &item.key, item.before.as_ref());
            let raw_after = render_diff_value(project, entry, &item.key, item.after.as_ref());
            let (before, after) = compact_diff_pair(raw_before, raw_after, MAX_DIFF_VALUE_CHARS);
            lines.push(format!("- {label}（{}）", item.key));
            lines.push(format!("  - 変更前：{before}"));
            lines.push(format!("  - 変更後：{after}"));
        }
    }
    if let Some(text) = summary {
        lines.push(format!("- 変更の補足：{text}"));
    }
    Some(lines.join("\n"))
}

/// `output: impact_findings` タスクへ、対象エントリと変更差分・変更概要を差し込む。
pub fn with_impact_scan_request(
    task: &AiTask,
    project: &Project,
    request: &ImpactScanRequest,
) -> Result<AiTask, String> {
    let entry = find_entry(project, &request.entry)?;
    if task.id.starts_with("character_") && entry.type_id != project.bible.character_type() {
        return Err(format!(
            "対象はキャラクターのエントリを選びます（{} は {}）",
            entry.path, entry.type_id
        ));
    }

    let diffs: Vec<FieldDiffItem> = if !request.diffs.is_empty() {
        normalize_explicit_diffs(project, entry, &request.diffs)
    } else if let Some(before_text) = request
        .before_text
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        diff_entry_against_loaded(project, &entry.path, before_text)?
    } else {
        Vec::new()
    };

    let change_summary = request
        .change_summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if diffs.is_empty() && change_summary.is_none() {
        return Err("変更差分または変更内容を入力してください".to_owned());
    }

    let mut extra = vec![format!(
        "対象：{}（{}、{}）",
        entry_display_name(entry),
        entry.id,
        entry.path
    )];
    if !diffs.is_empty() {
        let keys: Vec<String> = diffs
            .iter()
            .map(|d| field_label_for(project, entry, &d.key))
            .collect();
        extra.push(format!("変更された項目：{}", keys.join("、")));
    }
    if let Some(ref summary) = change_summary {
        extra.push(format!("変更の意図・概要：{summary}"));
    }
    if let Some(focus) = request
        .focus
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        extra.push(format!("特に確認したい点：{focus}"));
    }

    let mut t = task.clone();
    t.target_entry = Some(EntryTarget {
        path: entry.path.clone(),
        partner: None,
    });
    t.target_diffs = (!diffs.is_empty()).then_some(diffs);
    t.change_summary = change_summary;
    t.prompt = append_prompt(t.prompt, &extra);
    Ok(t)
}

#[derive(Clone, Copy)]
enum ScopeDetail {
    Full,
    Compact,
    Minimal,
}

fn render_scope_section(
    project: &Project,
    sources: &ContextSources,
    entry: &Entry,
    scope: &ImpactScope,
    needles: &[String],
    diff_block: Option<&str>,
    detail: ScopeDetail,
) -> String {
    let mut blocks = Vec::new();
    blocks.push(format!(
        "対象 {}（{}）の逆引き影響範囲：関連シーン {}件・関連あらすじ {}件・関連設定 {}件・紐づく変数 {}件",
        scope.entry_name,
        scope.entry_id,
        scope.scenes.len(),
        scope.synopses.len(),
        scope.related_entries.len(),
        scope.variables.len()
    ));
    if let Some(diff) = diff_block {
        blocks.push(diff.to_owned());
    }

    // 1. 登場・言及シーン一覧。
    if !scope.scenes.is_empty() {
        let mut lines = vec!["### 登場・言及シーン".to_owned()];
        let max_scenes = match detail {
            ScopeDetail::Full => MAX_SCOPE_SCENES,
            ScopeDetail::Compact => MAX_SCOPE_SCENES_COMPACT,
            ScopeDetail::Minimal => MAX_SCOPE_SCENES_COMPACT,
        };
        for sc in scope.scenes.iter().take(max_scenes) {
            let route = sc
                .route
                .as_deref()
                .map(|r| format!("ルート：{r}、"))
                .unwrap_or_default();
            let role = if sc.mention_only {
                format!("言及のみ {}行", sc.count)
            } else if sc.count > 0 {
                format!("登場 {}行", sc.count)
            } else {
                "登場".to_owned()
            };
            let summary = match detail {
                ScopeDetail::Full if !sc.summary.is_empty() => format!("：{}", sc.summary),
                ScopeDetail::Compact if !sc.summary.is_empty() => {
                    format!("：{}", truncate_chars(&sc.summary, 60))
                }
                _ => String::new(),
            };
            lines.push(format!(
                "- {}「{}」（{route}{role}、{}）{summary}",
                sc.scene, sc.title, sc.file
            ));
        }
        if scope.scenes.len() > max_scenes {
            lines.push(format!(
                "（ほか {} シーン省略）",
                scope.scenes.len() - max_scenes
            ));
        }
        blocks.push(lines.join("\n"));
    }

    // 2. 関連あらすじ（plot/*.md）。
    if !scope.synopses.is_empty() {
        let mut lines = vec!["### 関連するあらすじ".to_owned()];
        for (idx, syn) in scope.synopses.iter().enumerate() {
            let route_label = syn.route.as_deref().unwrap_or(NO_ROUTE_LABEL);
            match detail {
                ScopeDetail::Full => {
                    lines.push(format!("#### {}（ルート：{route_label}）", syn.file));
                    let snippet = if idx < MAX_SCOPE_SYNOPSES_FULL {
                        sources
                            .synopses
                            .synopses
                            .iter()
                            .find(|s| s.file == syn.file)
                            .map(|s| synopsis_window(&s.body, needles, MAX_SCOPE_SYNOPSIS_CHARS))
                            .unwrap_or_else(|| syn.excerpt.clone())
                    } else {
                        truncate_chars(&syn.excerpt, MAX_SCOPE_SYNOPSIS_COMPACT_CHARS)
                    };
                    if !snippet.is_empty() {
                        lines.push(snippet);
                    }
                }
                ScopeDetail::Compact => {
                    let snippet = truncate_chars(&syn.excerpt, MAX_SCOPE_SYNOPSIS_COMPACT_CHARS);
                    if snippet.is_empty() {
                        lines.push(format!("- {}（ルート：{route_label}）", syn.file));
                    } else {
                        lines.push(format!(
                            "- {}（ルート：{route_label}）：{snippet}",
                            syn.file
                        ));
                    }
                }
                ScopeDetail::Minimal => {
                    lines.push(format!("- {}（ルート：{route_label}）", syn.file));
                }
            }
        }
        blocks.push(lines.join("\n"));
    }

    // 3. 関連エントリ（関係・伏線・他キャラ・その他）。
    if !scope.related_entries.is_empty() {
        let mut lines = vec!["### 関連する設定DBエントリ（関係・伏線・他キャラ等）".to_owned()];
        for rel in scope.related_entries.iter().take(MAX_SCOPE_RELATED) {
            let kind_str = match rel.target_kind {
                ImpactTargetKind::Relationship => "relationship",
                ImpactTargetKind::Foreshadow => "foreshadow",
                ImpactTargetKind::Character => "character",
                _ => "entry",
            };
            match detail {
                ScopeDetail::Full => {
                    lines.push(format!(
                        "#### [{}] {}（{}、{} / {}）",
                        kind_str, rel.name, rel.id, rel.path, rel.relation
                    ));
                    if let Some(other) = project.bible.entries.iter().find(|e| e.path == rel.path) {
                        for (label, rendered) in impact_related_parts(project, other) {
                            if label == "本文" {
                                lines.push(rendered);
                            } else {
                                lines.push(format!("- {label}：{rendered}"));
                            }
                        }
                    }
                }
                ScopeDetail::Compact => {
                    lines.push(format!(
                        "- [{}] {}（{}、{} / {}）",
                        kind_str, rel.name, rel.id, rel.path, rel.relation
                    ));
                }
                ScopeDetail::Minimal => {
                    lines.push(format!(
                        "- [{}] {}（{}、{}）",
                        kind_str, rel.name, rel.id, rel.path
                    ));
                }
            }
        }
        if scope.related_entries.len() > MAX_SCOPE_RELATED {
            lines.push(format!(
                "（ほか {} 件の関連エントリを省略）",
                scope.related_entries.len() - MAX_SCOPE_RELATED
            ));
        }
        blocks.push(lines.join("\n"));
    }

    // 4. 紐づく変数。
    if !scope.variables.is_empty() {
        let vars = match detail {
            ScopeDetail::Minimal => format!("### 紐づく変数：{}", scope.variables.join("、")),
            _ => format!("### 紐づく変数\n- {}", scope.variables.join("\n- ")),
        };
        blocks.push(vars);
    }

    let _ = entry;
    format!("## 影響範囲の一覧\n\n{}", blocks.join("\n\n"))
}

/// 文脈の `impact_scope`（3段階の短縮版）と `impact_excerpts`（8K 予算で先に削れる行IDつき抜粋）を組み立てる。
pub(crate) fn impact_scope_parts(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    target: &EntryTarget,
    diffs: Option<&[FieldDiffItem]>,
    change_summary: Option<&str>,
    include_diff_block: bool,
) -> Option<ImpactScopeParts> {
    let entry = project
        .bible
        .entries
        .iter()
        .find(|e| e.path == target.path)?;
    let index = build_index(project, ir);
    let owned_diffs = diffs.map(<[FieldDiffItem]>::to_vec).unwrap_or_default();
    let scope =
        compute_impact_scope_with_index(project, ir, &index, sources, entry, owned_diffs).ok()?;
    let needles = entry_needles_with_diffs(entry, &scope.diffs);
    let diff_block = if include_diff_block {
        render_diff_block(project, entry, Some(&scope.diffs), change_summary)
    } else {
        None
    };

    let full = render_scope_section(
        project,
        sources,
        entry,
        &scope,
        &needles,
        diff_block.as_deref(),
        ScopeDetail::Full,
    );
    let compact = render_scope_section(
        project,
        sources,
        entry,
        &scope,
        &needles,
        diff_block.as_deref(),
        ScopeDetail::Compact,
    );
    let minimal = render_scope_section(
        project,
        sources,
        entry,
        &scope,
        &needles,
        diff_block.as_deref(),
        ScopeDetail::Minimal,
    );

    let related_paths: BTreeSet<String> = scope
        .related_entries
        .iter()
        .take(MAX_SCOPE_RELATED)
        .map(|r| r.path.clone())
        .collect();

    let excerpts = build_scene_excerpts(project, ir, &index, entry, &needles, &scope.scenes);
    Some(ImpactScopeParts {
        full,
        compact,
        minimal,
        excerpts,
        related_paths,
    })
}

/// 長いシーンで一致箇所が多い場合も、先頭だけでなくシーン全体（序盤・中盤・終盤）から均等に抜粋する。
fn sample_excerpt_indices(hits: &[usize], total_lines: usize, max_lines: usize) -> BTreeSet<usize> {
    let mut keep = BTreeSet::new();
    if hits.is_empty() || max_lines == 0 {
        return keep;
    }
    let add_with_neighbors = |idx: usize, keep: &mut BTreeSet<usize>| {
        if idx > 1 {
            keep.insert(idx - 1);
        }
        keep.insert(idx);
        if idx + 1 < total_lines {
            keep.insert(idx + 1);
        }
    };
    // まず全体が入るならすべて含める。
    for &h in hits {
        add_with_neighbors(h, &mut keep);
    }
    if keep.len() <= max_lines {
        return keep;
    }
    // 入りきらないときは一致行をシーン全体から均等に間引いて選ぶ。
    keep.clear();
    let max_anchors = (max_lines / 3).max(1).min(hits.len());
    let mut anchors = Vec::with_capacity(max_anchors);
    if max_anchors == 1 {
        if let Some(&first) = hits.first() {
            anchors.push(first);
        }
    } else {
        for slot in 0..max_anchors {
            let pos = slot * (hits.len() - 1) / (max_anchors - 1);
            if let Some(&line_idx) = hits.get(pos)
                && !anchors.contains(&line_idx)
            {
                anchors.push(line_idx);
            }
        }
    }
    for idx in anchors {
        if keep.len() >= max_lines {
            break;
        }
        keep.insert(idx);
        if idx > 1 && keep.len() < max_lines {
            keep.insert(idx - 1);
        }
        if idx + 1 < total_lines && keep.len() < max_lines {
            keep.insert(idx + 1);
        }
    }
    keep
}

fn byte_offset_to_line_index(src: &str, rel_offset: usize) -> Option<usize> {
    let clamped = rel_offset.min(src.len());
    let prefix = src.get(..clamped)?;
    Some(prefix.bytes().filter(|&b| b == b'\n').count())
}

fn build_scene_excerpts(
    project: &Project,
    ir: &Ir,
    index: &Index,
    entry: &Entry,
    needles: &[String],
    scenes: &[ImpactSceneRef],
) -> Option<String> {
    if scenes.is_empty() {
        return None;
    }
    let char_uses = index
        .characters
        .iter()
        .find(|c| c.id == entry.id)
        .map(|c| c.uses.as_slice())
        .unwrap_or_default();

    // 登場シーンを優先しつつ発言・言及回数が多い順、同数なら登場順。
    let mut ranked: Vec<(usize, &ImpactSceneRef)> = scenes.iter().enumerate().collect();
    ranked.sort_by(|(ia, a), (ib, b)| {
        a.mention_only
            .cmp(&b.mention_only)
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| ia.cmp(ib))
    });

    let mut blocks = Vec::new();
    for (_, sc) in ranked.into_iter().take(MAX_EXCERPT_SCENES) {
        let Some(ir_scene) = ir.scenes.iter().find(|s| s.id == sc.scene) else {
            continue;
        };
        let Some(src) = scene_source(project, ir, &sc.scene) else {
            continue;
        };
        let all_lines: Vec<&str> = src.lines().collect();
        let mut hit_set: BTreeSet<usize> = BTreeSet::new();

        // 1. 解析済みの話者・`@立ち絵`・`@退場` スパンから該当行を引く（ID 話者 `akari「…」` 等も確実に拾う）。
        for u in char_uses {
            if u.location.scene == sc.scene
                && u.location.span.start >= ir_scene.span.start
                && let Some(line_idx) =
                    byte_offset_to_line_index(src, u.location.span.start - ir_scene.span.start)
                && line_idx > 0
                && line_idx < all_lines.len()
            {
                hit_set.insert(line_idx);
            }
        }
        // 2. 本文および `summary:` 行の名前・呼び名言及も拾う（メタ情報の `route:` 等は除外）。
        for (i, line) in searchable_scene_lines(src) {
            if text_mentions_any(line, needles) {
                hit_set.insert(i);
            }
        }
        if hit_set.is_empty() {
            continue;
        }
        let hits: Vec<usize> = hit_set.into_iter().collect();
        let keep = sample_excerpt_indices(&hits, all_lines.len(), MAX_EXCERPT_LINES_PER_SCENE);
        let mut excerpt_lines = Vec::new();
        let mut prev: Option<usize> = None;
        for idx in keep {
            if let Some(p) = prev
                && idx > p + 1
            {
                excerpt_lines.push("...".to_owned());
            }
            if let Some(line) = all_lines.get(idx) {
                excerpt_lines.push((*line).to_owned());
            }
            prev = Some(idx);
        }
        if !excerpt_lines.is_empty() {
            blocks.push(format!(
                "### {}「{}」（{}）\n```scn\n{}\n```",
                sc.scene,
                sc.title,
                sc.file,
                excerpt_lines.join("\n")
            ));
        }
    }
    (!blocks.is_empty())
        .then(|| format!("## 影響範囲の抜粋（該当シーン）\n\n{}", blocks.join("\n\n")))
}

/// 影響範囲スキャン指摘（`impact_findings`）の閉じた構造化出力スキーマ。
/// すべての object で `additionalProperties: false` と明示的な nullable 任意項目を指定し、
/// OpenAI 互換・Anthropic・Codex・AGY のすべてでそのまま strict 検証に通る形にする。
pub fn impact_findings_schema() -> OutputSchema {
    let text = || json!({"type": "string"});
    let nullable_text = || json!({"type": ["string", "null"]});
    OutputSchema {
        name: "impact_findings".to_owned(),
        schema: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "findings": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "target_kind": {
                                "type": "string",
                                "enum": [
                                    "scene",
                                    "synopsis",
                                    "character",
                                    "relationship",
                                    "foreshadow",
                                    "entry"
                                ]
                            },
                            "target": text(),
                            "line": nullable_text(),
                            "severity": {
                                "type": "string",
                                "enum": ["error", "warning", "info"]
                            },
                            "message": text(),
                            "suggestion": nullable_text(),
                        },
                        "required": ["target_kind", "target", "severity", "message"],
                    },
                },
            },
            "required": ["findings"],
        }),
    }
}

struct RawImpactFinding {
    target_kind: ImpactTargetKind,
    target: String,
    line: Option<String>,
    severity: FindingSeverity,
    message: String,
    suggestion: Option<String>,
}

fn raw_impact_finding(value: &Value) -> Option<RawImpactFinding> {
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let message = text("message")
        .or_else(|| text("reason"))
        .or_else(|| text("text"))?;
    let line = text("line")
        .map(|l| l.trim_start_matches('^').trim().to_owned())
        .filter(|s| !s.is_empty());
    let scene_field = text("scene");
    let target = text("target")
        .or_else(|| scene_field.clone())
        .or_else(|| text("file"))
        .or_else(|| text("path"))
        .or_else(|| text("id"))
        .unwrap_or_default();
    let target_kind = text("target_kind")
        .or_else(|| text("kind"))
        .and_then(|s| ImpactTargetKind::parse(&s))
        .unwrap_or_else(|| {
            if line.is_some() || scene_field.is_some() {
                ImpactTargetKind::Scene
            } else if target.starts_with("plot/") {
                ImpactTargetKind::Synopsis
            } else if target.starts_with("bible/entries/relationship/") {
                ImpactTargetKind::Relationship
            } else if target.starts_with("bible/entries/foreshadow/") {
                ImpactTargetKind::Foreshadow
            } else if target.starts_with("bible/entries/character/") {
                ImpactTargetKind::Character
            } else {
                ImpactTargetKind::Entry
            }
        });
    if target.is_empty() && line.is_none() {
        return None;
    }
    Some(RawImpactFinding {
        target_kind,
        target,
        line,
        severity: FindingSeverity::parse(&text("severity").unwrap_or_default()),
        message,
        suggestion: text("suggestion").or_else(|| text("fix")),
    })
}

fn resolve_scene<'a>(ir: &'a Ir, raw: &str) -> Option<&'a crate::ir::IrScene> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed.strip_prefix('#').unwrap_or(trimmed).trim();
    if let Some(s) = ir.scenes.iter().find(|s| s.id == stripped) {
        return Some(s);
    }
    // `s012「題名」` のような先頭シーンID表記も救済する。
    if let Some((head, _)) = stripped.split_once(['「', ' ', '　', '（', '('])
        && let Some(s) = ir.scenes.iter().find(|s| s.id == head.trim())
    {
        return Some(s);
    }
    if let Some(paren) = extract_paren_id(trimmed) {
        let id = paren.strip_prefix('#').unwrap_or(paren).trim();
        if let Some(s) = ir.scenes.iter().find(|s| s.id == id) {
            return Some(s);
        }
    }
    let mut by_title = ir.scenes.iter().filter(|s| s.title == trimmed);
    let first = by_title.next()?;
    by_title.next().is_none().then_some(first)
}

fn strip_route_prefix(s: &str) -> &str {
    let s = s.trim();
    s.strip_prefix("ルート：")
        .or_else(|| s.strip_prefix("ルート:"))
        .map(str::trim)
        .unwrap_or(s)
}

fn resolve_synopsis_token<'a>(
    sources: &'a ContextSources,
    token: &str,
) -> Option<&'a crate::synopsis::Synopsis> {
    let t = strip_route_prefix(token);
    if t.is_empty() {
        return None;
    }
    if let Some(s) = sources.synopses.synopses.iter().find(|s| s.file == t) {
        return Some(s);
    }
    if let Some(s) = sources
        .synopses
        .synopses
        .iter()
        .find(|s| s.file.strip_prefix("plot/") == Some(t))
    {
        return Some(s);
    }
    let mut by_route = sources
        .synopses
        .synopses
        .iter()
        .filter(|s| s.route.as_deref() == Some(t));
    if let Some(first) = by_route.next()
        && by_route.next().is_none()
    {
        return Some(first);
    }
    if matches!(
        t,
        "共通" | "ルート未設定" | "共通／ルート未設定" | NO_ROUTE_LABEL
    ) {
        let mut unnamed = sources
            .synopses
            .synopses
            .iter()
            .filter(|s| s.route.is_none());
        let first = unnamed.next()?;
        if unnamed.next().is_none() {
            return Some(first);
        }
    }
    None
}

fn resolve_synopsis<'a>(
    sources: &'a ContextSources,
    raw: &str,
) -> Option<&'a crate::synopsis::Synopsis> {
    let trimmed = raw.trim();
    if let Some(s) = resolve_synopsis_token(sources, trimmed) {
        return Some(s);
    }
    // `plot/akari.md（ルート：灯）` や `あらすじ（ルート：灯。plot/akari.md）` 形式も救済する。
    if let Some((head, _)) = trimmed.split_once(['（', '('])
        && let Some(s) = resolve_synopsis_token(sources, head)
    {
        return Some(s);
    }
    if let Some(paren) = extract_paren_id(trimmed) {
        if let Some(s) = resolve_synopsis_token(sources, paren) {
            return Some(s);
        }
        for part in paren.split(['。', '、', ',', '/']) {
            if let Some(s) = resolve_synopsis_token(sources, part) {
                return Some(s);
            }
        }
    }
    None
}

fn strip_leading_bracket_tag(s: &str) -> &str {
    let trimmed = s.trim();
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some((_, tail)) = rest.split_once(']')
    {
        return tail.trim();
    }
    trimmed
}

fn resolve_entry<'a>(
    project: &'a Project,
    preferred_kind: ImpactTargetKind,
    raw: &str,
) -> Option<&'a Entry> {
    let trimmed = strip_leading_bracket_tag(raw);
    if trimmed.is_empty() {
        return None;
    }
    // `Character` / `Relationship` / `Foreshadow` は型を厳格に一致させ、別型のエントリへ誤解決しない。
    // 汎用 `Entry` のみ全型を対象にする。
    let allowed_type: Option<&str> = match preferred_kind {
        ImpactTargetKind::Character => Some(project.bible.character_type()),
        ImpactTargetKind::Relationship => Some("relationship"),
        ImpactTargetKind::Foreshadow => Some(FORESHADOW_TYPE),
        _ => None,
    };
    let pool: Vec<&'a Entry> = project
        .bible
        .entries
        .iter()
        .filter(|e| allowed_type.is_none_or(|ty| e.type_id == ty))
        .collect();

    if let Some(e) = pool.iter().copied().find(|e| e.path == trimmed) {
        return Some(e);
    }
    if let Some((ty, id)) = trimmed.split_once('/')
        && let Some(e) = pool
            .iter()
            .copied()
            .find(|e| e.type_id == ty.trim() && e.id == id.trim())
    {
        return Some(e);
    }
    let find_unique = |cand: &str| -> Option<&'a Entry> {
        let cand = cand.trim();
        if cand.is_empty() {
            return None;
        }
        if let Some(e) = pool.iter().copied().find(|e| e.path == cand) {
            return Some(e);
        }
        let mut by_id = pool.iter().copied().filter(|e| e.id == cand);
        if let Some(first) = by_id.next()
            && by_id.next().is_none()
        {
            return Some(first);
        }
        let mut by_name = pool
            .iter()
            .copied()
            .filter(|e| entry_display_name(e) == cand);
        if let Some(first) = by_name.next()
            && by_name.next().is_none()
        {
            return Some(first);
        }
        None
    };

    if let Some(found) = find_unique(trimmed) {
        return Some(found);
    }
    // `名前（id、path / relation）` 形式の見出しも括弧内トークンと先頭名の順で救済する。
    if let Some(paren) = extract_paren_id(trimmed) {
        let head = paren.split('/').next().unwrap_or(paren);
        for token in head.split(['、', ',']) {
            if let Some(found) = find_unique(token) {
                return Some(found);
            }
        }
    }
    if let Some((head, _)) = trimmed.split_once(['（', '('])
        && let Some(found) = find_unique(head)
    {
        return Some(found);
    }
    None
}

/// 応答テキストから影響範囲スキャンの指摘（[`ImpactFinding`]）を読み、実在するシーン・あらすじ・設定DBエントリへ解決する。
/// 空応答や途中切れ JSON の場合は `unread` に必ず理由を残し、誤って「矛盾なし」とみなされないようにする。
pub fn parse_and_resolve_impact_findings(
    text: &str,
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
) -> (Vec<ImpactFinding>, Vec<String>) {
    let (raw_items, mut unread, recognized) =
        parse_json_items_strict(text, "findings", &raw_impact_finding);
    if !recognized && raw_items.is_empty() && unread.is_empty() {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            unread.push("応答が空のため影響範囲スキャンの結果を読めませんでした".to_owned());
        } else {
            unread.push(trimmed.to_owned());
        }
        return (Vec::new(), unread);
    }

    let index = build_index(project, ir);
    let mut findings = Vec::with_capacity(raw_items.len());
    for raw in raw_items {
        match raw.target_kind {
            ImpactTargetKind::Scene => {
                if !raw.target.is_empty() {
                    if let Some(sc) = resolve_scene(ir, &raw.target) {
                        let label = if sc.title.is_empty() {
                            sc.id.clone()
                        } else {
                            format!("{}「{}」", sc.id, sc.title)
                        };
                        let (span, unresolved) = match raw.line.as_deref() {
                            Some(lid) => {
                                let mut matches = index
                                    .line_ids
                                    .iter()
                                    .filter(|l| l.id == lid && l.location.scene == sc.id);
                                match (matches.next(), matches.next()) {
                                    (Some(loc), None) => (loc.location.span, false),
                                    // 行IDが別シーン・不在・シーン内重複ならシーン見出しに付けつつ未解決にする。
                                    _ => (sc.span, true),
                                }
                            }
                            None => (sc.span, false),
                        };
                        findings.push(ImpactFinding {
                            target_kind: ImpactTargetKind::Scene,
                            target_id: Some(sc.id.clone()),
                            target_label: label,
                            file: Some(sc.file.clone()),
                            span: Some(span),
                            line: raw.line,
                            severity: raw.severity,
                            message: raw.message,
                            suggestion: raw.suggestion,
                            unresolved,
                        });
                    } else {
                        // 明示されたシーン名が実在しない場合は、行IDで別シーンへ黙って付け替えない。
                        findings.push(ImpactFinding {
                            target_kind: ImpactTargetKind::Scene,
                            target_id: None,
                            target_label: raw.target,
                            file: None,
                            span: None,
                            line: raw.line,
                            severity: raw.severity,
                            message: raw.message,
                            suggestion: raw.suggestion,
                            unresolved: true,
                        });
                    }
                } else if let Some(lid) = raw.line.as_deref() {
                    // `target` が空で行IDのみ指定された場合：一意に引けるときだけ確定解決する。
                    let mut matches = index.line_ids.iter().filter(|l| l.id == lid);
                    if let (Some(loc), None) = (matches.next(), matches.next()) {
                        let title = ir
                            .scenes
                            .iter()
                            .find(|s| s.id == loc.location.scene)
                            .map(|s| s.title.as_str())
                            .unwrap_or("");
                        let label = if title.is_empty() {
                            loc.location.scene.clone()
                        } else {
                            format!("{}「{title}」", loc.location.scene)
                        };
                        findings.push(ImpactFinding {
                            target_kind: ImpactTargetKind::Scene,
                            target_id: Some(loc.location.scene.clone()),
                            target_label: label,
                            file: Some(loc.location.file.clone()),
                            span: Some(loc.location.span),
                            line: raw.line,
                            severity: raw.severity,
                            message: raw.message,
                            suggestion: raw.suggestion,
                            unresolved: false,
                        });
                    } else {
                        findings.push(ImpactFinding {
                            target_kind: ImpactTargetKind::Scene,
                            target_id: None,
                            target_label: format!("^{lid}"),
                            file: None,
                            span: None,
                            line: raw.line,
                            severity: raw.severity,
                            message: raw.message,
                            suggestion: raw.suggestion,
                            unresolved: true,
                        });
                    }
                }
            }
            ImpactTargetKind::Synopsis => {
                if let Some(syn) = resolve_synopsis(sources, &raw.target) {
                    let route_label = syn.route.as_deref().unwrap_or("共通");
                    // あらすじには `.scn` 行IDが存在しないため、行IDが添えられていれば未解決印を付ける。
                    let has_unexpected_line = raw.line.is_some();
                    findings.push(ImpactFinding {
                        target_kind: ImpactTargetKind::Synopsis,
                        target_id: syn.route.clone(),
                        target_label: format!("あらすじ（{route_label}）"),
                        file: Some(syn.file.clone()),
                        span: None,
                        line: raw.line,
                        severity: raw.severity,
                        message: raw.message,
                        suggestion: raw.suggestion,
                        unresolved: has_unexpected_line,
                    });
                } else {
                    findings.push(ImpactFinding {
                        target_kind: ImpactTargetKind::Synopsis,
                        target_id: None,
                        target_label: raw.target,
                        file: None,
                        span: None,
                        line: raw.line,
                        severity: raw.severity,
                        message: raw.message,
                        suggestion: raw.suggestion,
                        unresolved: true,
                    });
                }
            }
            ImpactTargetKind::Character
            | ImpactTargetKind::Relationship
            | ImpactTargetKind::Foreshadow
            | ImpactTargetKind::Entry => {
                if let Some(ent) = resolve_entry(project, raw.target_kind, &raw.target) {
                    let has_unexpected_line = raw.line.is_some();
                    findings.push(ImpactFinding {
                        target_kind: ImpactTargetKind::from_type_id(project, &ent.type_id),
                        target_id: Some(ent.id.clone()),
                        target_label: entry_display_name(ent),
                        file: Some(ent.path.clone()),
                        span: None,
                        line: raw.line,
                        severity: raw.severity,
                        message: raw.message,
                        suggestion: raw.suggestion,
                        unresolved: has_unexpected_line,
                    });
                } else {
                    findings.push(ImpactFinding {
                        target_kind: raw.target_kind,
                        target_id: None,
                        target_label: raw.target,
                        file: None,
                        span: None,
                        line: raw.line,
                        severity: raw.severity,
                        message: raw.message,
                        suggestion: raw.suggestion,
                        unresolved: true,
                    });
                }
            }
        }
    }
    (findings, unread)
}
