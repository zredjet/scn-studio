//! キャラクター変更の影響範囲スキャン（T4-41、D096）：
//! - 設定の「変更前 → 変更後」差分（[`FieldDiffItem`]・[`diff_entry_texts`]・[`diff_entry_maps`]）
//! - コアの逆引き（[`scn_lang::bible::entry_usage`]）・本文言及・あらすじ・伏線・関係を使った事実ベースの影響範囲（[`ImpactScope`]・[`compute_impact_scope`]）
//! - 文脈項目 `impact_scope`（段階的に短縮可能で8Kでも根拠を残す）と、先に削れる `impact_excerpts`
//! - 出力形式 `impact_findings` の閉じた strict JSON Schema と、実在ターゲットへの厳密解決
//!
//! 実装はまずキャラクターに集中しつつ、データ構造は将来のほかの設定DBの型へそのまま広げられる素直な形にする。

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::client::OutputSchema;
use super::context::{ContextSources, NO_ROUTE_LABEL, scene_source};
use super::develop::{
    EntryTarget, append_prompt, entry_display_name, entry_type_name, extract_paren_id, find_entry,
    render_plain, render_value, type_context_note,
};
use super::fielddraft::is_empty_value;
use super::repair::ParseKind;
use super::run::{FindingSeverity, parse_json_items_report};
use super::task::AiTask;
use scn_lang::Span;
use scn_lang::bible::FORESHADOW_TYPE;
use scn_lang::index::{Index, build_index};
use scn_lang::ir::Ir;
use scn_lang::project::{Entry, Project};
use scn_lang::provenance::BODY_KEY;

/// `impact_scope` に載せるシーン数・関連エントリ数・あらすじ文字数の上限。
const MAX_SCOPE_SCENES: usize = 40;
const MAX_SCOPE_SCENES_COMPACT: usize = 30;
const MAX_SCOPE_RELATED: usize = 24;
const MAX_SCOPE_SYNOPSES_FULL: usize = 8;
const MAX_SCOPE_SYNOPSIS_CHARS: usize = 600;
const MAX_SCOPE_SYNOPSIS_COMPACT_CHARS: usize = 120;
/// 差分ブロックで 1 つの変更前／変更後の値に載せる最大文字数（8K 予算で `#body` 等の肥大化を防ぐ）。
const MAX_DIFF_VALUE_CHARS: usize = 500;
/// `impact_excerpts` に載せるシーン数と 1 シーンあたり行数の上限。
const MAX_EXCERPT_SCENES: usize = 10;
const MAX_EXCERPT_LINES_PER_SCENE: usize = 14;

pub(super) use scn_workspace::impact_scope::{
    FieldDiffItem, ImpactSceneRef, ImpactScope, ImpactScopeDetailed, ImpactTargetKind,
    asset_matches, compute_impact_scope_detailed_from_parts, diff_entry_against_loaded,
    impact_related_parts, normalize_explicit_diffs, searchable_scene_lines, synopsis_window,
    text_mentions_any, truncate_chars,
};

/// 影響範囲スキャンのリクエスト（`ai_prepare` / `ai_run` の `route` JSON）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactScanRequest {
    pub entry: String,
    /// 明示的な変更差分（採用直後や採用前ドライランから渡す）。
    #[serde(default)]
    pub diffs: Vec<FieldDiffItem>,
    /// 変更前のファイル全文（`diffs` が空のときに現在の内容との差分をコアで計算する）。
    #[serde(default)]
    pub before_text: Option<String>,
    /// 自由記述の変更内容（手編集や方針検討中のスキャン用）。
    #[serde(default)]
    pub change_summary: Option<String>,
    /// 特に気をつけたい観点（任意）。
    #[serde(default)]
    pub focus: Option<String>,
}

/// 影響確認のシーン指摘から行差分修正案を作るリクエスト（`impact_fix_scene`、T5-05・D098）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactFixSceneRequest {
    /// 変更元の設定DBエントリパス（`target_entry` として文脈に渡す）。
    pub entry: String,
    /// 変更差分。
    #[serde(default)]
    pub diffs: Vec<FieldDiffItem>,
    /// 変更内容の補足。
    #[serde(default)]
    pub change_summary: Option<String>,
    /// 修正対象のシーンID。
    pub scene: String,
    /// 指摘された行ID（任意、`^` なしでもありでも受け入れる）。
    #[serde(default)]
    pub line: Option<String>,
    /// 指摘内容（必須）。
    pub message: String,
    /// 修正方法のヒント（任意）。
    #[serde(default)]
    pub suggestion: Option<String>,
}

/// `impact_fix_scene`（`output: diff`）へ変更元エントリ・差分・指摘内容を差し込む（T5-05・D098）。
pub fn with_impact_fix_scene_request(
    task: &AiTask,
    project: &Project,
    request: &ImpactFixSceneRequest,
) -> Result<AiTask, String> {
    let entry = find_entry(project, &request.entry)?;
    let scene = request.scene.trim();
    if scene.is_empty() || scene.chars().any(char::is_control) {
        return Err("修正対象のシーンIDが指定されていません".to_owned());
    }
    let clean_line = match request
        .line
        .as_deref()
        .map(|s| s.trim().trim_start_matches('^').trim())
        .filter(|s| !s.is_empty())
    {
        Some(lid) => {
            if !super::assist::is_valid_line_id(lid) {
                return Err(format!("指摘された行ID「{lid}」の形式が正しくありません"));
            }
            Some(lid.to_owned())
        }
        None => None,
    };
    let message = request.message.trim();
    if message.is_empty() {
        return Err("修正対象となる影響指摘の内容が空です".to_owned());
    }
    let diffs = normalize_explicit_diffs(project, entry, &request.diffs);
    let change_summary = request
        .change_summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut extra = vec![
        format!(
            "変更元の設定（{}）：{}（{}、{}）",
            entry_type_name(project, entry),
            entry_display_name(entry),
            entry.id,
            entry.path
        ),
        format!("修正対象のシーン：{scene}"),
    ];
    if let Some(ref line) = clean_line {
        extra.push(format!(
            "指摘された行：^{line}（この行および前後で整合が必要な行を優先して修正してください）"
        ));
    }
    extra.push(format!("指摘された矛盾・食い違い：{message}"));
    if let Some(hint) = request
        .suggestion
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        extra.push(format!("修正のヒント：{hint}"));
    }
    let mut t = task.clone();
    t.target_entry = Some(EntryTarget::single(entry.path.clone()));
    t.target_diffs = (!diffs.is_empty()).then_some(diffs);
    t.change_summary = change_summary;
    t.target_scene = Some(scene.to_owned());
    t.target_line = clean_line;
    t.prompt = append_prompt(t.prompt, &extra);
    Ok(t)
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

/// `context::assemble` が使う `impact_scope` の段階的短縮版と `impact_excerpts`・重複除外パス。
pub(crate) struct ImpactScopeParts {
    pub full: String,
    pub compact: String,
    pub minimal: String,
    pub excerpts: Option<String>,
    pub related_paths: BTreeSet<String>,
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
    Ok(compute_impact_scope_detailed(project, ir, &index, sources, entry, diffs)?.scope)
}

fn compute_impact_scope_detailed(
    project: &Project,
    ir: &Ir,
    index: &Index,
    sources: &ContextSources,
    entry: &Entry,
    diffs: Vec<FieldDiffItem>,
) -> Result<ImpactScopeDetailed, String> {
    compute_impact_scope_detailed_from_parts(
        project,
        ir,
        index,
        &sources.summaries,
        &sources.synopses,
        entry,
        diffs,
    )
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
        "対象（{}）：{}（{}、{}）",
        entry_type_name(project, entry),
        entry_display_name(entry),
        entry.id,
        entry.path
    )];
    if let Some(note) = type_context_note(project, entry) {
        extra.push(note);
    }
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
    t.target_entry = Some(EntryTarget::single(entry.path.clone()));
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
        "対象（{}）{}（{}）の逆引き影響範囲：関連シーン {}件・関連あらすじ {}件・関連設定 {}件・紐づく変数 {}件",
        entry_type_name(project, entry),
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
    let detailed =
        compute_impact_scope_detailed(project, ir, &index, sources, entry, owned_diffs).ok()?;
    let scope = &detailed.scope;
    let diff_block = if include_diff_block {
        render_diff_block(project, entry, Some(&scope.diffs), change_summary)
    } else {
        None
    };

    let full = render_scope_section(
        project,
        sources,
        entry,
        scope,
        &detailed.synopsis_needles,
        diff_block.as_deref(),
        ScopeDetail::Full,
    );
    let compact = render_scope_section(
        project,
        sources,
        entry,
        scope,
        &detailed.synopsis_needles,
        diff_block.as_deref(),
        ScopeDetail::Compact,
    );
    let minimal = render_scope_section(
        project,
        sources,
        entry,
        scope,
        &detailed.synopsis_needles,
        diff_block.as_deref(),
        ScopeDetail::Minimal,
    );

    let related_paths: BTreeSet<String> = scope
        .related_entries
        .iter()
        .take(MAX_SCOPE_RELATED)
        .map(|r| r.path.clone())
        .collect();

    let excerpts = build_scene_excerpts(project, ir, &index, entry, &detailed);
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
    detailed: &ImpactScopeDetailed,
) -> Option<String> {
    let scenes = &detailed.scope.scenes;
    if scenes.is_empty() {
        return None;
    }
    let is_character = entry.type_id == project.bible.character_type();
    let char_uses = if is_character {
        index
            .characters
            .iter()
            .find(|c| c.id == entry.id)
            .map(|c| c.uses.as_slice())
            .unwrap_or_default()
    } else {
        &[]
    };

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

        // 1. キャラクター型：解析済みの話者・`@立ち絵`・`@退場` スパンから該当行を引く。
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
        // 2. 関係エントリ：関わるキャラクターの登場行も引く。
        if !detailed.rel_char_ids.is_empty() {
            for ch in &index.characters {
                if !detailed.rel_char_ids.contains(&ch.id) {
                    continue;
                }
                for u in &ch.uses {
                    if u.location.scene == sc.scene
                        && u.location.span.start >= ir_scene.span.start
                        && let Some(line_idx) = byte_offset_to_line_index(
                            src,
                            u.location.span.start - ir_scene.span.start,
                        )
                        && line_idx > 0
                        && line_idx < all_lines.len()
                    {
                        hit_set.insert(line_idx);
                    }
                }
            }
        }
        // 3. 素材紐づきエントリ（場所の背景など）：一致した素材の使用行を引く。
        if !detailed.asset_specs.is_empty() {
            for asset in &index.assets {
                if !detailed
                    .asset_specs
                    .iter()
                    .any(|(kind, name)| asset_matches(asset, *kind, name))
                {
                    continue;
                }
                for u in &asset.uses {
                    if u.scene == sc.scene
                        && u.span.start >= ir_scene.span.start
                        && let Some(line_idx) =
                            byte_offset_to_line_index(src, u.span.start - ir_scene.span.start)
                        && line_idx > 0
                        && line_idx < all_lines.len()
                    {
                        hit_set.insert(line_idx);
                    }
                }
            }
        }
        // 4. 本文および `summary:` 行の名前・呼び名・関係キャラ言及を検出する（メタ情報の `route:` 等は除外）。
        let searchable = searchable_scene_lines(src);
        for &(i, line) in &searchable {
            if text_mentions_any(line, &detailed.needles)
                || (!detailed.rel_needles.is_empty()
                    && text_mentions_any(line, &detailed.rel_needles))
            {
                hit_set.insert(i);
            }
        }
        // 5. 直接シーン参照（伏線の仕込み／回収など）で本文一致が無い場合も、先頭から上限行数まで抜粋する。
        if hit_set.is_empty() && !sc.mention_only {
            for &(i, line) in searchable.iter().take(MAX_EXCERPT_LINES_PER_SCENE) {
                if !line.trim().is_empty() {
                    hit_set.insert(i);
                }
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

fn resolve_scene<'a>(ir: &'a Ir, raw: &str) -> Option<&'a scn_lang::ir::IrScene> {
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
) -> Option<&'a scn_lang::synopsis::Synopsis> {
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
) -> Option<&'a scn_lang::synopsis::Synopsis> {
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
    let (findings, unread, _) =
        parse_and_resolve_impact_findings_report(text, project, ir, sources);
    (findings, unread)
}

/// 影響範囲スキャンのパースと、解決前の [`ParseKind`] を返す（T6-04、D102）。
pub(super) fn parse_and_resolve_impact_findings_report(
    text: &str,
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
) -> (Vec<ImpactFinding>, Vec<String>, ParseKind) {
    let (raw_items, mut unread, kind) =
        parse_json_items_report(text, "findings", &raw_impact_finding);
    if !matches!(kind, ParseKind::ValidItems | ParseKind::ExplicitEmpty)
        && raw_items.is_empty()
        && unread.is_empty()
    {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            unread.push("応答が空のため影響範囲スキャンの結果を読めませんでした".to_owned());
        } else {
            unread.push(trimmed.to_owned());
        }
        return (Vec::new(), unread, kind);
    }
    if text.trim().is_empty() && raw_items.is_empty() && unread.is_empty() {
        unread.push("応答が空のため影響範囲スキャンの結果を読めませんでした".to_owned());
        return (Vec::new(), unread, ParseKind::ExplicitEmpty);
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
                        // 明示されたシーン名が実在しない場合は、行IDで別シーンへ通知なしに付け替えない。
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
                    // あらすじには `.scn` 行IDが存在しないため、行IDが添えられていれば未解決マークを付ける。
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
    (findings, unread, kind)
}
