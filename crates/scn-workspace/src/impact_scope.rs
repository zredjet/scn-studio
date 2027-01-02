//! 事実ベースの影響範囲計算・設定項目差分・要約キャッシュ読込（T4-41・T8-12 / D107）。
//!
//! LLM 呼び出しやプロンプト組み立てに依存しない純粋な逆引き・差分計算・最小ソース読込を提供し、
//! `workspace`・`mcp`（`scn-ext`）・`ai`（`scn-ai`）の 3 層から共通利用できる。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cache::{CacheRead, read_cache_json};
use crate::field_edit::is_empty_value;
use scn_lang::Span;
use scn_lang::bible::{
    FORESHADOW_PAYOFF, FORESHADOW_TYPE, FieldType, body_of, entry_usage, front_fields,
    has_unterminated_front, scalar_text,
};
use scn_lang::index::{Index, build_index};
use scn_lang::ir::Ir;
use scn_lang::project::{Entry, FieldDef, Project};
use scn_lang::provenance::BODY_KEY;
use scn_lang::synopsis::{Synopses, read_synopses};

/// ルート未設定シーンの標準ラベル。
pub const NO_ROUTE_LABEL: &str = "ルートの無いシーン";
/// シーンの要約のキャッシュファイル名（`.cache/` 内）。
pub const SUMMARY_CACHE_FILE_NAME: &str = "summaries.json";
/// シーンの要約のキャッシュ（作品フォルダの中。`.gitignore` で除く）。
pub const SUMMARY_CACHE_FILE: &str = ".cache/summaries.json";

const MAX_SCOPE_RELATED_FIELD_CHARS: usize = 180;
const MAX_SCOPE_RELATED_BODY_CHARS: usize = 240;
const MAX_SYNOPSIS_PREVIEW_CHARS: usize = 220;

/// シーンの要約のキャッシュ。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryCache {
    #[serde(default)]
    pub scenes: BTreeMap<String, CachedSummary>,
}

/// キャッシュの 1 つのシーン。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedSummary {
    /// 要約を作ったときのシーンの本文のハッシュ（[`source_hash`]）。
    pub hash: String,
    pub summary: String,
}

/// 要約の出どころ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SummarySource {
    /// 要約のキャッシュ（AI のシーン要約）。
    Cache,
    /// メタ情報の `summary`。
    Meta,
    /// 要約が無く、題名だけ。
    Title,
}

/// シーンの要約。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SceneSummary {
    pub scene: String,
    pub title: String,
    pub file: String,
    pub route: Option<String>,
    /// 要約（無ければ空）。
    pub summary: String,
    pub source: SummarySource,
    /// キャッシュの要約が、本文が変わって使えない（作り直す）。
    pub stale: bool,
}

/// 影響範囲計算専用の最小ソース集合（`SummaryCache` と `Synopses` のみ）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImpactSources {
    pub summaries: SummaryCache,
    pub synopses: Synopses,
}

/// `.cache/summaries.json` と `plot/*.md` のみを安全に読み込む（`scn-ext` / MCP 用）。
pub fn read_impact_sources(root: &Path) -> ImpactSources {
    let summaries = match read_cache_json::<SummaryCache>(root, SUMMARY_CACHE_FILE_NAME) {
        CacheRead::Ok(cache) => cache,
        CacheRead::Missing | CacheRead::Corrupt(_) | CacheRead::Error(_) => SummaryCache::default(),
    };
    ImpactSources {
        summaries,
        synopses: read_synopses(root),
    }
}

/// 行末の行 ID（` ^xxxx`）を除いた行。
fn without_line_id(line: &str) -> &str {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let trimmed = line.trim_end_matches([' ', '\t']);
    match trimmed.rfind(" ^") {
        Some(at)
            if trimmed.get(at + 2..).is_some_and(|id| {
                (4..=12).contains(&id.len())
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            }) =>
        {
            trimmed.get(..at).unwrap_or(trimmed)
        }
        _ => line,
    }
}

/// シーンの本文のハッシュ（行末の行 ID を除いた本文の FNV-1a 64 ビットの 16 進）。
pub fn source_hash(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for line in text.split('\n') {
        for b in without_line_id(line).bytes().chain(std::iter::once(b'\n')) {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// シーンの本文（見出しの行から、同じファイルの次のシーンの見出しの手前まで。行 ID つき）。
pub fn scene_source<'a>(project: &'a Project, ir: &Ir, scene: &str) -> Option<&'a str> {
    let this = ir.scenes.iter().find(|s| s.id == scene)?;
    let file = project.files.iter().find(|f| f.path == this.file)?;
    let end = ir
        .scenes
        .iter()
        .filter(|s| s.file == this.file && s.span.start > this.span.start)
        .map(|s| s.span.start)
        .min()
        .unwrap_or(file.text.len());
    file.text.get(this.span.start..end)
}

/// すべてのシーンの要約（IR の順）。
pub fn scene_summaries(project: &Project, ir: &Ir, cache: &SummaryCache) -> Vec<SceneSummary> {
    ir.scenes
        .iter()
        .map(|s| {
            let cached = cache.scenes.get(&s.id);
            let hash = scene_source(project, ir, &s.id).map(source_hash);
            let fresh = cached.filter(|c| Some(&c.hash) == hash.as_ref());
            let (summary, source) = match (fresh, &s.meta.summary) {
                (Some(c), _) => (c.summary.clone(), SummarySource::Cache),
                (None, Some(meta)) => (meta.clone(), SummarySource::Meta),
                (None, None) => (String::new(), SummarySource::Title),
            };
            SceneSummary {
                scene: s.id.clone(),
                title: s.title.clone(),
                file: s.file.clone(),
                route: s.meta.route.clone(),
                summary,
                source,
                stale: cached.is_some() && fresh.is_none(),
            }
        })
        .collect()
}

// ---- 設定 DB エントリ共通参照・表示ヘルパ ----

pub fn find_entry<'a>(project: &'a Project, path: &str) -> Result<&'a Entry, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("対象のエントリが選ばれていません".to_owned());
    }
    project
        .bible
        .entries
        .iter()
        .find(|e| e.path == trimmed)
        .ok_or_else(|| format!("設定DBのエントリ {trimmed} がありません"))
}

pub fn entry_display_name(entry: &Entry) -> String {
    entry
        .fields
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| entry.id.clone(), str::to_owned)
}

pub fn entry_type_name<'a>(project: &'a Project, entry: &'a Entry) -> &'a str {
    project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .map_or(entry.type_id.as_str(), |t| t.name.as_str())
}

pub fn type_context_note(project: &Project, entry: &Entry) -> Option<String> {
    if entry.type_id == project.bible.character_type() {
        return None;
    }
    Some(format!(
        "対象はキャラクターではなく設定DBの「{}」（型ID：{}）エントリです。この型の項目定義に沿って提案・質問・分析してください。",
        entry_type_name(project, entry),
        entry.type_id
    ))
}

/// 関係エントリ等から参照しているキャラクターエントリを項目定義の順で一意に抽出する（T5-06）。
pub fn relationship_characters<'a>(project: &'a Project, entry: &'a Entry) -> Vec<&'a Entry> {
    let char_type = project.bible.character_type();
    let mut out: Vec<&'a Entry> = Vec::new();
    for (target_type, id) in outgoing_refs(project, entry) {
        if target_type != char_type {
            continue;
        }
        if let Some(ch) = project
            .bible
            .entries
            .iter()
            .find(|e| e.type_id == char_type && e.id == id)
            && !out.iter().any(|existing| existing.path == ch.path)
        {
            out.push(ch);
        }
    }
    out
}

/// 型の編集対象項目（`id`・`name`・`status` を除く）。
pub fn editable_fields<'a>(project: &'a Project, type_id: &str) -> Vec<&'a FieldDef> {
    project
        .bible
        .types
        .iter()
        .find(|t| t.id == type_id)
        .map(|t| {
            t.fields
                .iter()
                .filter(|f| !matches!(f.key.as_str(), "id" | "name" | "status"))
                .collect()
        })
        .unwrap_or_default()
}

pub fn extract_paren_id(s: &str) -> Option<&str> {
    for (open, close) in [('（', '）'), ('(', ')')] {
        if let Some(rest) = s.strip_suffix(close)
            && let Some((_, inner)) = rest.rsplit_once(open)
        {
            let id = inner.trim();
            if !id.is_empty() {
                return Some(id);
            }
        }
    }
    None
}

pub fn outgoing_refs(project: &Project, entry: &Entry) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for def in editable_fields(project, &entry.type_id) {
        let Some(val) = entry.fields.get(&def.key) else {
            continue;
        };
        match &def.kind {
            FieldType::Ref { target } => {
                if let Some(id) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    out.push((target.clone(), id.to_owned()));
                }
            }
            FieldType::List { item } => {
                if let FieldType::Ref { target } = item.as_ref()
                    && let Some(arr) = val.as_array()
                {
                    for v in arr {
                        if let Some(id) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            out.push((target.clone(), id.to_owned()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub fn entry_references(
    project: &Project,
    entry: &Entry,
    target_type: &str,
    target_id: &str,
) -> bool {
    outgoing_refs(project, entry)
        .iter()
        .any(|(t, id)| t == target_type && id == target_id)
}

pub fn render_plain(value: &Value) -> Option<String> {
    let text = match value {
        Value::Null => return None,
        Value::String(s) => s.trim().to_owned(),
        Value::Array(items) => items
            .iter()
            .filter_map(render_plain)
            .collect::<Vec<_>>()
            .join("、"),
        other => other.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

fn render_ref(project: &Project, target: &str, id: &str) -> String {
    let id = id.trim();
    project
        .bible
        .entries
        .iter()
        .find(|e| e.type_id == target && e.id == id)
        .map_or_else(
            || id.to_owned(),
            |e| format!("{}（{id}）", entry_display_name(e)),
        )
}

pub fn render_value(project: &Project, ty: &FieldType, value: &Value) -> Option<String> {
    match ty {
        FieldType::Ref { target } => match value {
            Value::String(id) => {
                let id = id.trim();
                (!id.is_empty()).then(|| render_ref(project, target, id))
            }
            Value::Array(arr) => {
                let items: Vec<String> = arr
                    .iter()
                    .filter_map(|v| {
                        v.as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(|id| render_ref(project, target, id))
                            .or_else(|| render_plain(v))
                    })
                    .collect();
                (!items.is_empty()).then(|| items.join("、"))
            }
            other => render_plain(other),
        },
        FieldType::List { item } => match item.as_ref() {
            FieldType::Ref { target } => match value {
                Value::Array(arr) => {
                    let items: Vec<String> = arr
                        .iter()
                        .filter_map(|v| {
                            v.as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(|id| render_ref(project, target, id))
                                .or_else(|| render_plain(v))
                        })
                        .collect();
                    (!items.is_empty()).then(|| items.join("、"))
                }
                other => render_plain(other),
            },
            _ => render_plain(value),
        },
        _ => render_plain(value),
    }
}

// ---- 差分・影響範囲データ型および逆引き計算 ----

/// 設定項目の「変更前 → 変更後」差分1件（本文は `key == "#body"`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldDiffItem {
    pub key: String,
    #[serde(default)]
    pub before: Option<Value>,
    #[serde(default)]
    pub after: Option<Value>,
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
    pub fn parse(raw: &str) -> Option<Self> {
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

    pub fn from_type_id(project: &Project, type_id: &str) -> Self {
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

pub fn push_unique(out: &mut Vec<String>, s: &str) {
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
        ("aliases" | "variants", Value::Array(arr)) => {
            for v in arr {
                if let Some(s) = scalar_text(v) {
                    push_unique(out, &s);
                }
            }
        }
        ("aliases" | "variants", v) => {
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
    for key in ["aliases", "variants"] {
        if let Some(val) = entry.fields.get(key) {
            push_needles_from_value(&mut out, key, val);
        }
    }
    for d in diffs {
        if matches!(d.key.as_str(), "name" | "aliases" | "variants") {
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

/// 項目のキー名から期待される素材の種別を推定する（背景項目が立ち絵差分名などと誤爆しないようにする）。
fn expected_asset_kind(field_key: &str) -> Option<&'static str> {
    let lower = field_key.to_ascii_lowercase();
    if lower.contains("background") || lower == "bg" || lower == "bgs" {
        Some("background")
    } else if lower.contains("bgm") {
        Some("bgm")
    } else if lower == "se" || lower.ends_with("_se") || lower.starts_with("se_") {
        Some("se")
    } else {
        None
    }
}

pub fn asset_matches(asset: &scn_lang::index::IndexAsset, kind: Option<&str>, name: &str) -> bool {
    if let Some(expected) = kind {
        return asset.kind == expected && asset.name == name;
    }
    if asset.kind == "expression" {
        return name.split_once('/').is_some_and(|(ch, expr)| {
            asset.character.as_deref() == Some(ch) && asset.name == expr
        });
    }
    asset.name == name
}

/// エントリおよび変更前後差分の `asset` / `list<asset>` 項目に含まれる `(期待種別, 素材名)` を集める（T5-06）。
fn entry_asset_specs_with_diffs(
    project: &Project,
    entry: &Entry,
    diffs: &[FieldDiffItem],
) -> Vec<(Option<&'static str>, String)> {
    let defs = editable_fields(project, &entry.type_id);
    let mut specs: Vec<(Option<&'static str>, String)> = Vec::new();
    let mut push_val = |field_key: &str, kind: &FieldType, value: &Value| {
        let asset_kind = expected_asset_kind(field_key);
        let mut add = |raw: &str| {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let item = (asset_kind, trimmed.to_owned());
                if !specs.contains(&item) {
                    specs.push(item);
                }
            }
        };
        match kind {
            FieldType::Asset => {
                if let Some(s) = value.as_str() {
                    add(s);
                }
            }
            FieldType::List { item } if matches!(item.as_ref(), FieldType::Asset) => {
                if let Some(arr) = value.as_array() {
                    for v in arr {
                        if let Some(s) = v.as_str() {
                            add(s);
                        }
                    }
                }
            }
            _ => {}
        }
    };
    for def in &defs {
        if let Some(val) = entry.fields.get(&def.key) {
            push_val(&def.key, &def.kind, val);
        }
    }
    for d in diffs {
        if let Some(def) = defs.iter().find(|f| f.key == d.key) {
            if let Some(ref v) = d.before {
                push_val(&def.key, &def.kind, v);
            }
            if let Some(ref v) = d.after {
                push_val(&def.key, &def.kind, v);
            }
        }
    }
    specs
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

pub fn text_mentions_any(text: &str, needles: &[String]) -> bool {
    needles.iter().any(|n| text_mentions_needle(text, n))
}

pub fn truncate_chars(text: &str, max: usize) -> String {
    let mut iter = text.chars();
    let head: String = iter.by_ref().take(max).collect();
    if iter.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// あらすじ本文から `needles` が現れる行とその前後1行を優先的に前後の抜き出しする。
/// 直接言及が無い（ルート一致のみ）ときは先頭から `max_chars` 文字まで返す。
pub fn synopsis_window(body: &str, needles: &[String], max_chars: usize) -> String {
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

pub fn entry_scene_refs(project: &Project, entry: &Entry) -> Vec<String> {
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
pub fn impact_related_parts(project: &Project, entry: &Entry) -> Vec<(String, String)> {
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
pub fn searchable_scene_lines(src: &str) -> Vec<(usize, &str)> {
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

fn extract_refs_from_value(
    type_id: &str,
    def: &scn_lang::project::FieldDef,
    value: &Value,
    out: &mut Vec<(String, String, String)>,
) {
    let mut push = |target: &str, id: &str| {
        let id = id.trim();
        if !id.is_empty() {
            let item = (target.to_owned(), id.to_owned(), def.label.clone());
            if !out.contains(&item) {
                out.push(item);
            }
        }
    };
    if type_id == FORESHADOW_TYPE && def.key == FORESHADOW_PAYOFF {
        match value {
            Value::String(s) => push("scene", s),
            Value::Array(arr) => {
                for v in arr {
                    if let Some(s) = v.as_str() {
                        push("scene", s);
                    }
                }
            }
            _ => {}
        }
        return;
    }
    match &def.kind {
        FieldType::Ref { target } => {
            if let Some(s) = value.as_str() {
                push(target, s);
            }
        }
        FieldType::List { item } => {
            if let FieldType::Ref { target } = item.as_ref()
                && let Some(arr) = value.as_array()
            {
                for v in arr {
                    if let Some(s) = v.as_str() {
                        push(target, s);
                    }
                }
            }
        }
        _ => {}
    }
}

type DiffRef = (String, String, String);

/// `diffs` の変更前（`before`）および変更後（`after`：採用前ドライラン含む）に含まれる参照先を集める。
fn refs_from_diffs(
    project: &Project,
    entry: &Entry,
    diffs: &[FieldDiffItem],
) -> (Vec<DiffRef>, Vec<DiffRef>) {
    let defs = editable_fields(project, &entry.type_id);
    let mut before_refs = Vec::new();
    let mut after_refs = Vec::new();
    for d in diffs {
        let Some(def) = defs.iter().find(|f| f.key == d.key) else {
            continue;
        };
        if let Some(ref before) = d.before {
            extract_refs_from_value(&entry.type_id, def, before, &mut before_refs);
        }
        if let Some(ref after) = d.after {
            extract_refs_from_value(&entry.type_id, def, after, &mut after_refs);
        }
    }
    (before_refs, after_refs)
}

fn char_pairs_from_ids(ids: &[String]) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for i in 0..ids.len() {
        for j in (i + 1)..ids.len() {
            let (Some(a), Some(b)) = (ids.get(i), ids.get(j)) else {
                continue;
            };
            if a == b {
                continue;
            }
            let pair = if a < b {
                (a.clone(), b.clone())
            } else {
                (b.clone(), a.clone())
            };
            if !pairs.contains(&pair) {
                pairs.push(pair);
            }
        }
    }
    pairs
}

/// 関係エントリの現在・変更前・変更後の各スナップショットから、実在する 2 キャラの組（ペア）を個別に求める。
/// （変更前 `(A, B)` と変更後 `(A, C)` を混ぜて無関係な `(B, C)` を誤検知しないようにする。）
fn relationship_char_pairs(
    project: &Project,
    entry: &Entry,
    diffs: &[FieldDiffItem],
) -> Vec<(String, String)> {
    if entry.type_id != "relationship" {
        return Vec::new();
    }
    let char_type = project.bible.character_type();
    let mut pairs = Vec::new();
    let mut add_from_entry = |snapshot: &Entry| {
        let ids: Vec<String> = relationship_characters(project, snapshot)
            .into_iter()
            .map(|c| c.id.clone())
            .collect();
        for p in char_pairs_from_ids(&ids) {
            if !pairs.contains(&p) {
                pairs.push(p);
            }
        }
    };
    add_from_entry(entry);

    let defs = editable_fields(project, &entry.type_id);
    let touches_char_ref = diffs.iter().any(|d| {
        defs.iter()
            .find(|f| f.key == d.key)
            .is_some_and(|def| match &def.kind {
                FieldType::Ref { target } => target == char_type,
                FieldType::List { item } => {
                    matches!(item.as_ref(), FieldType::Ref { target } if target == char_type)
                }
                _ => false,
            })
    });
    if touches_char_ref {
        let mut before_entry = entry.clone();
        let mut after_entry = entry.clone();
        for d in diffs {
            match &d.before {
                Some(v) => {
                    before_entry.fields.insert(d.key.clone(), v.clone());
                }
                None => {
                    before_entry.fields.remove(&d.key);
                }
            }
            match &d.after {
                Some(v) => {
                    after_entry.fields.insert(d.key.clone(), v.clone());
                }
                None => {
                    after_entry.fields.remove(&d.key);
                }
            }
        }
        add_from_entry(&before_entry);
        add_from_entry(&after_entry);
    }
    pairs
}

pub struct ImpactScopeDetailed {
    pub scope: ImpactScope,
    pub needles: Vec<String>,
    pub synopsis_needles: Vec<String>,
    pub rel_char_ids: BTreeSet<String>,
    pub rel_needles: Vec<String>,
    pub asset_specs: Vec<(Option<&'static str>, String)>,
}

/// エントリの影響範囲（登場・言及シーン・あらすじ・関連エントリ・伏線・変数）をコアの逆引きで求める。
pub fn compute_impact_scope_with_sources(
    project: &Project,
    ir: &Ir,
    sources: &ImpactSources,
    entry_path: &str,
    diffs: Vec<FieldDiffItem>,
) -> Result<ImpactScope, String> {
    let entry = find_entry(project, entry_path)?;
    let index = build_index(project, ir);
    Ok(compute_impact_scope_detailed_from_parts(
        project,
        ir,
        &index,
        &sources.summaries,
        &sources.synopses,
        entry,
        diffs,
    )?
    .scope)
}

pub fn compute_impact_scope_detailed_from_parts(
    project: &Project,
    ir: &Ir,
    index: &Index,
    summaries: &SummaryCache,
    synopses_data: &Synopses,
    entry: &Entry,
    diffs: Vec<FieldDiffItem>,
) -> Result<ImpactScopeDetailed, String> {
    let usage = entry_usage(project, ir, index, &entry.path)
        .ok_or_else(|| format!("設定DBのエントリ {} の逆引きを作れません", entry.path))?;

    let summary_map: BTreeMap<String, (Option<String>, String)> =
        scene_summaries(project, ir, summaries)
            .into_iter()
            .map(|s| (s.scene, (s.route, s.summary)))
            .collect();

    // `usage.scenes` はキャラクター型のみ構文解析済みの正確な登場記録。
    // 非キャラクター型の `usage.scenes` は素の部分文字列一致のため、下の単語境界付き本文検索へ委ねる。
    let usage_scenes: BTreeMap<&str, _> = if usage.character {
        usage
            .scenes
            .iter()
            .map(|sc| (sc.scene.as_str(), sc))
            .collect()
    } else {
        BTreeMap::new()
    };

    let needles = entry_needles_with_diffs(entry, &diffs);

    // 1. 直接参照しているシーン（伏線の setup/payoff、場所・出来事・関係・世界観のシーン参照、変更前後差分も含む。T5-06）。
    let mut linked_scene_counts: BTreeMap<String, usize> = BTreeMap::new();
    for sid in entry_scene_refs(project, entry) {
        *linked_scene_counts.entry(sid).or_insert(0) += 1;
    }
    let (before_refs, after_refs) = refs_from_diffs(project, entry, &diffs);
    for (target_type, ref_id, _) in before_refs.iter().chain(after_refs.iter()) {
        if target_type == "scene" {
            *linked_scene_counts.entry(ref_id.clone()).or_insert(0) += 1;
        }
    }
    // 2. 素材項目（背景・演出素材など）に紐づくシーン（種別一致で誤爆を防ぎつつ使用シーンを検出する。T5-06）。
    let asset_specs = entry_asset_specs_with_diffs(project, entry, &diffs);
    if !asset_specs.is_empty() {
        for asset in &index.assets {
            if asset_specs
                .iter()
                .any(|(kind, name)| asset_matches(asset, *kind, name))
            {
                for u in &asset.uses {
                    *linked_scene_counts.entry(u.scene.clone()).or_insert(0) += 1;
                }
            }
        }
    }
    // 3. 関係エントリ（relationship）：各ペア `(A, B)` が共演または片方登場＋片方言及するシーンを検出する（T5-06）。
    let rel_pairs = relationship_char_pairs(project, entry, &diffs);
    let mut rel_char_ids: BTreeSet<String> = BTreeSet::new();
    let mut rel_needles_by_id: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut rel_scenes_by_id: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut rel_needles: Vec<String> = Vec::new();
    if !rel_pairs.is_empty() {
        for (a, b) in &rel_pairs {
            rel_char_ids.insert(a.clone());
            rel_char_ids.insert(b.clone());
        }
        for ch in &index.characters {
            if rel_char_ids.contains(&ch.id) {
                let mut sc_set = BTreeSet::new();
                for u in &ch.uses {
                    sc_set.insert(u.location.scene.clone());
                }
                let mut n = vec![ch.name.clone()];
                for alias in &ch.aliases {
                    push_unique(&mut n, alias);
                }
                for word in &n {
                    push_unique(&mut rel_needles, word);
                }
                rel_needles_by_id.insert(ch.id.clone(), n);
                rel_scenes_by_id.insert(ch.id.clone(), sc_set);
            }
        }
        for (a, b) in &rel_pairs {
            if let (Some(sa), Some(sb)) = (rel_scenes_by_id.get(a), rel_scenes_by_id.get(b)) {
                for sid in sa.intersection(sb) {
                    *linked_scene_counts.entry(sid.clone()).or_insert(0) += 2;
                }
            }
        }
    }

    // 登場シーン（entry_usage・直接シーン参照・素材／関係共演）と言及のみのシーンを IR 順で統合する。
    let mut scenes: Vec<ImpactSceneRef> = Vec::new();
    for ir_sc in &ir.scenes {
        let (route, summary) = summary_map
            .get(&ir_sc.id)
            .cloned()
            .unwrap_or_else(|| (ir_sc.meta.route.clone(), String::new()));
        if let Some(sc) = usage_scenes.get(ir_sc.id.as_str()) {
            let extra_cnt = linked_scene_counts
                .get(ir_sc.id.as_str())
                .copied()
                .unwrap_or(0);
            scenes.push(ImpactSceneRef {
                scene: sc.scene.clone(),
                title: sc.title.clone(),
                file: sc.file.clone(),
                route,
                span: sc.span,
                count: sc.count.max(extra_cnt),
                summary,
                mention_only: false,
            });
            continue;
        }
        if let Some(&linked_count) = linked_scene_counts.get(ir_sc.id.as_str()) {
            scenes.push(ImpactSceneRef {
                scene: ir_sc.id.clone(),
                title: ir_sc.title.clone(),
                file: ir_sc.file.clone(),
                route,
                span: ir_sc.span,
                count: linked_count,
                summary,
                mention_only: false,
            });
            continue;
        }
        let mut hit_count = 0usize;
        let mut rel_mention_hit = false;
        if let Some(src) = scene_source(project, ir, &ir_sc.id) {
            let searchable = searchable_scene_lines(src);
            if !needles.is_empty() {
                for (_, line) in &searchable {
                    if text_mentions_any(line, &needles) {
                        hit_count += 1;
                    }
                }
            }
            // 関係エントリで同じペアの片方が登場し、もう片方へ言及しているシーンも検出する。
            if hit_count == 0 && !rel_pairs.is_empty() {
                for (a, b) in &rel_pairs {
                    let a_in = rel_scenes_by_id
                        .get(a)
                        .is_some_and(|s| s.contains(&ir_sc.id));
                    let b_in = rel_scenes_by_id
                        .get(b)
                        .is_some_and(|s| s.contains(&ir_sc.id));
                    if a_in && let Some(b_needles) = rel_needles_by_id.get(b) {
                        for (_, line) in &searchable {
                            if text_mentions_any(line, b_needles) {
                                hit_count += 1;
                                rel_mention_hit = true;
                            }
                        }
                    }
                    if b_in && let Some(a_needles) = rel_needles_by_id.get(a) {
                        for (_, line) in &searchable {
                            if text_mentions_any(line, a_needles) {
                                hit_count += 1;
                                rel_mention_hit = true;
                            }
                        }
                    }
                }
            }
        }
        let title_or_summary = !needles.is_empty()
            && (text_mentions_any(&ir_sc.title, &needles) || text_mentions_any(&summary, &needles));
        if hit_count > 0 || title_or_summary || rel_mention_hit {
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

    let mut synopsis_needles = needles.clone();
    for word in &rel_needles {
        push_unique(&mut synopsis_needles, word);
    }

    let scene_routes: BTreeSet<Option<&str>> = scenes.iter().map(|s| s.route.as_deref()).collect();
    let mut synopses = Vec::new();
    for syn in &synopses_data.synopses {
        let pair_mention = rel_pairs.iter().any(|(a, b)| {
            rel_needles_by_id
                .get(a)
                .is_some_and(|na| text_mentions_any(&syn.body, na))
                && rel_needles_by_id
                    .get(b)
                    .is_some_and(|nb| text_mentions_any(&syn.body, nb))
        });
        let direct_mention = text_mentions_any(&syn.body, &needles) || pair_mention;
        let route_match = !scenes.is_empty() && scene_routes.contains(&syn.route.as_deref());
        if direct_mention || route_match {
            let excerpt_needles = if pair_mention {
                &synopsis_needles
            } else {
                &needles
            };
            synopses.push(ImpactSynopsisRef {
                file: syn.file.clone(),
                route: syn.route.clone(),
                direct_mention,
                excerpt: synopsis_excerpt(&syn.body, excerpt_needles, MAX_SYNOPSIS_PREVIEW_CHARS),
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
    for (target_type, ref_id, label) in before_refs {
        if let Some(other) = project
            .bible
            .entries
            .iter()
            .find(|e| e.type_id == target_type && e.id == ref_id)
        {
            add_related(other, format!("変更前に参照（{label}）"));
        }
    }
    for (target_type, ref_id, label) in after_refs {
        if let Some(other) = project
            .bible
            .entries
            .iter()
            .find(|e| e.type_id == target_type && e.id == ref_id)
        {
            add_related(other, format!("変更後に参照（{label}）"));
        }
    }

    // 登場・言及シーンに仕込み・回収・大事なシーンが重なる伏線・関係も自動で検出する（related 未入力でも取りこぼさない）。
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

    Ok(ImpactScopeDetailed {
        scope: ImpactScope {
            entry_path: entry.path.clone(),
            entry_id: entry.id.clone(),
            entry_name: entry_display_name(entry),
            entry_type: entry.type_id.clone(),
            scenes,
            synopses,
            related_entries,
            variables,
            diffs,
        },
        needles,
        synopsis_needles,
        rel_char_ids,
        rel_needles,
        asset_specs,
    })
}
