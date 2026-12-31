//! 文脈の組み立て（T3-6、D067）：タスクの定義の `context` から、LLM に渡す指示（system）と依頼（user）を作る。
//!
//! - 節は「上から下へ」の順に並べる：企画書、文体、ルート・章・シーンの要約、前のシーンまでの要約、キャラクター、
//!   用語、変数、今のシーン。
//! - コンテキスト長（接続先の `context_tokens` から、出力トークンの上限を除いた上限）に入らなければ、決めた順に削る
//!   （[`TRIM_ORDER`]）。今のシーンと依頼は削らない。生成と自律では文体（文体見本）を削らない。それでも入らなければ
//!   実行せずに通知する（`problem`）。
//! - シーンの要約は `.cache/summaries.json` にシーンの本文のハッシュと一緒に置き、本文が変わったら使わない
//!   （メタ情報の `summary`、無ければ題名にする）。

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::client::estimate_tokens;
use super::task::{AiTask, ContextItem, DiffScope, TaskOutput};
use crate::assist::scene_info;
use crate::index::build_index;
use crate::ir::Ir;
use crate::project::{Entry, Project, VarType};

/// シーンの要約のキャッシュファイル名（`.cache/` 内）。
pub const SUMMARY_CACHE_FILE_NAME: &str = "summaries.json";
/// シーンの要約のキャッシュ（作品フォルダの中。`.gitignore` で除く）。
pub const SUMMARY_CACHE_FILE: &str = ".cache/summaries.json";

/// シーンの要約のキャッシュ。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryCache {
    #[serde(default)]
    pub scenes: BTreeMap<String, CachedSummary>,
}

/// キャッシュの1つのシーン。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedSummary {
    /// 要約を作ったときのシーンの本文のハッシュ（[`source_hash`]）。
    pub hash: String,
    pub summary: String,
}

/// 文脈に使う、本文以外のファイル。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextSources {
    /// `concept.md` の内容。
    pub concept: Option<String>,
    /// `style.md` の内容。
    pub style: Option<String>,
    pub summaries: SummaryCache,
    /// アイデアメモ（T3-10。文脈の `ideas`）。
    pub ideas: Vec<super::plot::IdeaNote>,
    /// あらすじ（T4-36。文脈の `plot`）。
    pub synopses: crate::synopsis::Synopses,
    /// 実制作ファイル（翻訳・行コメント・出自）の凍結スナップショット（T6-11・T6-12、D105）。
    pub production: super::production::ProductionSnapshot,
    /// 読めなかったもの（通知する文）。
    pub problems: Vec<String>,
}

fn read_optional(root: &Path, file: &str, problems: &mut Vec<String>) -> Option<String> {
    let path = root.join(file);
    if crate::project::ensure_inside_root(root, &path).is_err() {
        problems.push(format!(
            "{file} が作品フォルダの外を指しているため読みません"
        ));
        return None;
    }
    match std::fs::read(&path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Some(text.trim_start_matches('\u{feff}').to_owned()),
            Err(_) => {
                problems.push(format!(
                    "{file} はUTF-8で書かれていません。文脈に入れません"
                ));
                None
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            problems.push(format!("{file} を読めません：{e}"));
            None
        }
    }
}

/// 文脈に使うファイルを読む。
pub fn read_sources(root: &Path) -> ContextSources {
    let mut problems = Vec::new();
    let concept = read_optional(root, "concept.md", &mut problems);
    let style = read_optional(root, "style.md", &mut problems);
    let summaries =
        match super::cache::read_cache_json::<SummaryCache>(root, SUMMARY_CACHE_FILE_NAME) {
            super::cache::CacheRead::Missing => SummaryCache::default(),
            super::cache::CacheRead::Ok(cache) => cache,
            super::cache::CacheRead::Corrupt(e) | super::cache::CacheRead::Error(e) => {
                problems.push(format!("{e}。要約のキャッシュを使いません"));
                SummaryCache::default()
            }
        };
    ContextSources {
        concept,
        style,
        summaries,
        ideas: super::plot::read_idea_notes(root),
        synopses: crate::synopsis::read_synopses(root),
        production: super::production::ProductionSnapshot::default(),
        problems,
    }
}

/// 行末の行ID（` ^xxxx`）を除いた行。
fn without_line_id(line: &str) -> &str {
    // CRLF の本文でも、行IDの有無で行末をそろえる（行IDは `\r` の前に付く）。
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

/// シーンの本文のハッシュ（行末の行IDを除いた本文の FNV-1a 64 ビットの16進）。保存で行IDが付いただけでは
/// 変わらない（T3-7）。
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

/// シーンの本文（見出しの行から、同じファイルの次のシーンの見出しの手前まで。行IDつき）。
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

/// 要約をロック保持下でトランザクション更新し、更新後の最新キャッシュ・更新前のエントリ・書き込んだエントリを返す（T6-08・T6-09、D104）。
pub fn upsert_summary_with_prior(
    root: &Path,
    scene: &str,
    source: &str,
    summary: &str,
) -> Result<(SummaryCache, Option<CachedSummary>, CachedSummary), String> {
    let written = CachedSummary {
        hash: source_hash(source),
        summary: summary.trim().to_owned(),
    };
    super::cache::update_cache_json::<
        SummaryCache,
        (SummaryCache, Option<CachedSummary>, CachedSummary),
    >(
        root,
        SUMMARY_CACHE_FILE_NAME,
        super::cache::CorruptPolicy::RebuildDefault,
        |disk_cache| {
            let prior = disk_cache.scenes.insert(scene.to_owned(), written.clone());
            Ok((true, (disk_cache.clone(), prior, written)))
        },
    )
}

/// 要約をロック保持下でトランザクション更新する（ロック内で再読込して単一シーンだけマージし原子的置換。T6-08、D104）。
/// 更新後の最新キャッシュを返す。
pub fn upsert_summary(
    root: &Path,
    scene: &str,
    source: &str,
    summary: &str,
) -> Result<SummaryCache, String> {
    upsert_summary_with_prior(root, scene, source, summary).map(|(cache, _, _)| cache)
}

/// 指定シーンの要約キャッシュ項目を、現在値が `expected_current` と一致する場合のみ復元または削除する（要約採用の安全な 1 手 Undo 用。T6-09、D104）。
/// 一致して復元した場合は `Ok((true, updated))`、既に別処理で上書きされていた場合は変更せず `Ok((false, current))` を返す。
pub fn restore_summary_entry_if_matches(
    root: &Path,
    scene: &str,
    expected_current: &CachedSummary,
    prior: Option<CachedSummary>,
) -> Result<(bool, SummaryCache), String> {
    super::cache::update_cache_json::<SummaryCache, (bool, SummaryCache)>(
        root,
        SUMMARY_CACHE_FILE_NAME,
        super::cache::CorruptPolicy::RebuildDefault,
        |disk_cache| {
            if disk_cache.scenes.get(scene) != Some(expected_current) {
                return Ok((false, (false, disk_cache.clone())));
            }
            match prior {
                Some(entry) => {
                    disk_cache.scenes.insert(scene.to_owned(), entry);
                }
                None => {
                    disk_cache.scenes.remove(scene);
                }
            }
            Ok((true, (true, disk_cache.clone())))
        },
    )
}

/// 指定シーンの要約キャッシュ項目を復元または削除する（要約採用の 1 手 Undo 用。T6-09、D104）。
pub fn restore_summary_entry(
    root: &Path,
    scene: &str,
    prior: Option<CachedSummary>,
) -> Result<SummaryCache, String> {
    super::cache::update_cache_json::<SummaryCache, SummaryCache>(
        root,
        SUMMARY_CACHE_FILE_NAME,
        super::cache::CorruptPolicy::RebuildDefault,
        |disk_cache| {
            match prior {
                Some(entry) => {
                    disk_cache.scenes.insert(scene.to_owned(), entry);
                }
                None => {
                    disk_cache.scenes.remove(scene);
                }
            }
            Ok((true, disk_cache.clone()))
        },
    )
}

/// 要約をキャッシュに入れて書く（互換ラッパー：ロック内再読込マージの [`upsert_summary`] へ委譲し、
/// 呼び出し元の `cache` もコミット済み内容へ同期する）。
pub fn store_summary(
    root: &Path,
    cache: &mut SummaryCache,
    scene: &str,
    source: &str,
    summary: &str,
) -> Result<(), String> {
    let committed = upsert_summary(root, scene, source, summary)?;
    *cache = committed;
    Ok(())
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

fn summary_line(s: &SceneSummary) -> String {
    if s.summary.is_empty() {
        format!("- {}「{}」", s.scene, s.title)
    } else {
        format!("- {}「{}」：{}", s.scene, s.title, s.summary)
    }
}

/// 文脈の1つの節。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Section {
    /// 項目の名前（`scene`、`characters` など）。
    pub item: &'static str,
    pub title: String,
    pub text: String,
    /// 見積もったトークン数。
    pub tokens: u64,
}

/// 削った節。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trimmed {
    pub item: &'static str,
    pub title: String,
    /// 削った部分のトークン数（見積もり）。
    pub tokens: u64,
    /// `removed`（節ごと）か `shortened`（キャラクターを一人称と口調メモだけにした）。
    pub how: &'static str,
}

/// 文脈プレフィックスの組み立て方針（Phase 6 Wave 0、T6-01、D102）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrefixMode {
    /// 既定：シーン絞り込み（登場キャラ・言及用語・対象ルートあらすじのみ）。単発実行向け。
    #[default]
    Compact,
    /// 連続・バッチ実行向け：全キャラ・全用語・全ルートあらすじを固定順で先頭展開し、キャッシュヒット率を最大化する。
    /// 静的節のトリミングが発生する場合や上限を超える場合は自動で `Compact` へ安全フォールバックする。
    FixedPrefix,
}

/// 文脈の組み立てオプション（Phase 6 Wave 0、T6-01・T6-03、D102）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AssembleOptions {
    pub prefix_mode: PrefixMode,
    /// 接続先がこのタスクへ実際に構造化出力（JSON Schema）を付けて送るか。
    pub structured: bool,
    /// 連続・バッチ実行など、Anthropic `cache_control` によるキャッシュ作成の再利用が見込めるか（T6-01、D102）。
    /// 単発の `Compact` 実行では `false` とし、1.25 倍のキャッシュ書込割増の無駄払いを防ぐ。
    pub cache_prefix: bool,
}

impl AssembleOptions {
    /// 接続先とタスクから一貫した文脈組み立てオプションを導出する単一ソース（D102）。
    pub fn for_connection(
        conn: &super::connection::Connection,
        task: &AiTask,
        prefix_mode: PrefixMode,
    ) -> Self {
        Self {
            prefix_mode,
            structured: conn.sends_structured_output_for_task(task),
            cache_prefix: prefix_mode == PrefixMode::FixedPrefix,
        }
    }

    /// 連続・バッチ実行（自律・一括要約等）向けのオプションを導出する。
    /// `Compact` へフォールバックした場合も静的節（企画書・文体等）は再利用されるため `cache_prefix: true` にする。
    pub fn for_connection_batch(
        conn: &super::connection::Connection,
        task: &AiTask,
        prefix_mode: PrefixMode,
    ) -> Self {
        Self {
            prefix_mode,
            structured: conn.sends_structured_output_for_task(task),
            cache_prefix: true,
        }
    }
}

/// 組み立てた文脈。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Assembled {
    pub task: String,
    pub scene: Option<String>,
    /// 接続先のコンテキスト長。
    pub context_tokens: u64,
    /// 出力トークンの上限（`max_tokens`。[`TokenBudget::output`]。T4-10）。
    pub output_tokens: u64,
    /// 文脈に使える上限（コンテキスト長から出力トークンの上限を除いたもの）。
    pub limit: u64,
    /// 残した節（並べた順）。
    pub sections: Vec<Section>,
    /// 削った節（削った順）。
    pub trimmed: Vec<Trimmed>,
    /// 通知（無い企画書、作り直す要約など）。
    pub notes: Vec<String>,
    pub system: String,
    pub user: String,
    /// `user` 先頭のうち静的プレフィックスの終端バイト位置（UTF-8 文字境界。静的節 0 件なら `None`。T6-01）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable_prefix_bytes: Option<usize>,
    /// 固定プレフィックス展開（全キャラ・全用語・全あらすじ）が実際に適用されたか（T6-01）。
    #[serde(default)]
    pub fixed_prefix: bool,
    /// 実効的に構造化出力が有効として組み立てられたか（T6-03、確認ダイジェストに反映）。
    #[serde(default)]
    pub structured: bool,
    /// 連続・バッチ実行等で Anthropic `cache_control` 付与対象とするか（T6-01）。
    #[serde(skip)]
    pub cache_eligible: bool,
    /// `system` と `user` の見積もったトークン数。
    pub tokens: u64,
    /// 実行できない理由。
    pub problem: Option<String>,
}

/// コンテキスト長と出力トークンの上限（接続先の `context_tokens`・`output_tokens`。T4-10）。コンテキスト長だけからも作れる
/// （出力トークンの上限は既定）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenBudget {
    pub context_tokens: u64,
    /// 出力トークンの上限。無ければ [`default_output_tokens`]。
    pub output_tokens: Option<u64>,
}

impl TokenBudget {
    /// 出力トークンの上限。
    pub fn output(&self) -> u64 {
        self.output_tokens
            .unwrap_or_else(|| default_output_tokens(self.context_tokens))
    }
}

impl From<u64> for TokenBudget {
    fn from(context_tokens: u64) -> Self {
        Self {
            context_tokens,
            output_tokens: None,
        }
    }
}

/// 出力トークンの上限の既定：コンテキスト長の4分の1、多くて4096。
pub fn default_output_tokens(context_tokens: u64) -> u64 {
    (context_tokens / 4).min(4096)
}

/// 出力トークンの上限が既定のときの、文脈に使える上限：コンテキスト長から、出力トークンの上限（4分の1、多くて4096）を除く。
pub fn context_limit(context_tokens: u64) -> u64 {
    context_tokens.saturating_sub(default_output_tokens(context_tokens))
}

/// ルートの無いあらすじに付けるラベル（`plot_text` と `impact::resolve_synopsis` で共有する）。
pub(super) const NO_ROUTE_LABEL: &str = "ルートの無いシーン";

/// 削る優先順位。`characters` は1度目で一人称と口調メモだけにし、2度目で節ごと削る。`impact_scope` は1度目で一覧のみ、
/// 2度目で最小見出しに短くし、節ごとは削らない（根拠ゼロのままスキャンしない。T4-41）。`style` は指摘と提案のタスクだけ。
/// `plot_order`（プロットの並び。T4-38）は入れない：カードの数と順番はコアが計算したものだけを渡すので削らない（入らなけ
/// れば実行しない）。
pub const TRIM_ORDER: [&str; 23] = [
    "scene_existing_translations",
    "scene_existing_comments",
    "previous_summaries",
    "scene_summaries",
    "chapter_summaries",
    "route_summaries",
    "scene_relationships",
    "terms",
    "ideas",
    "characters",
    "characters",
    "variables",
    "structure",
    "types",
    "plot",
    "concept",
    "impact_excerpts",
    "target_related",
    "impact_scope",
    "impact_scope",
    "missing_entries",
    "style",
    // 今のシーンは削らない（マークとして置く）。
    "scene",
];

/// 節を並べる順（上から下へ。`concept → plot → style` の順を維持し、静的節を先頭・動的節を末尾へ分離。T6-01、D102）。
/// `target_entry` は `TRIM_ORDER` に入れず削らない（T4-39）。
const SECTION_ORDER: [&str; 23] = [
    // 静的プレフィックス（対象エントリ非依存）
    "concept",
    "plot",
    "style",
    "types",
    "ideas",
    "structure",
    "route_summaries",
    "chapter_summaries",
    "scene_summaries",
    // 静的プレフィックス（対象エントリ除外時はここから動的側へ移す）
    "characters",
    "terms",
    // 動的サフィックス（常に末尾・`# 依頼` の直前）
    "plot_order",
    "missing_entries",
    "previous_summaries",
    "variables",
    "scene_relationships",
    "scene_existing_translations",
    "scene_existing_comments",
    "target_related",
    "impact_excerpts",
    "impact_scope",
    "target_entry",
    "scene",
];

/// 節が静的プレフィックス（同一作品・同一タスクの異なるシーン間でバイト不変な領域）に属するか（T6-01、D102）。
///
/// - `Compact`（`fixed_prefix == false`）でシーン指定があるとき、`characters`・`terms` はシーンごとに変わり、
///   `plot` も `target_route` 未指定ならシーンのルートごとに変わるため、静的プレフィックスには含めない。
/// - `has_target_or_impact` が真のタスクでは対象エントリ除外により `characters`・`terms` が対象ごとに変わるため、
///   同様に静的境界より後ろに置く。
fn is_static_section(
    item: &str,
    fixed_prefix: bool,
    has_scene: bool,
    has_target_route: bool,
    has_target_or_impact: bool,
) -> bool {
    match item {
        "concept" | "style" | "types" | "ideas" | "structure" | "route_summaries"
        | "chapter_summaries" | "scene_summaries" => true,
        "plot" => fixed_prefix || !has_scene || has_target_route,
        "characters" | "terms" => !has_target_or_impact && (fixed_prefix || !has_scene),
        _ => false,
    }
}

/// 本文を書くタスク（生成と自律で、出力が `draft`）か。文体（文体見本）を必ず入れ、削らない（T4-5：企画書と設定の
/// 下書きは本文を書かないので、文体は書いたときだけ）。
fn writes_body(task: &AiTask) -> bool {
    task.level.writes() && task.output == TaskOutput::Draft
}

const PREAMBLE: &str = "あなたは、分岐する物語（ADV・ビジュアルノベル）の執筆を手伝う共作者です。
文脈に書かれた設定と本文だけを根拠にし、書かれていないことを事実として扱わないでください。
人が書いた行を直接書き換えず、変更は提案として出してください。

本文は .scn 形式です。`## 題名 #シーンID` がシーンの見出し、`---` で囲んだ部分がシーンのメタ情報、
`話者「台詞」` が台詞、`@` で始まる行が演出や分岐の命令、`-> シーンID` がジャンプ、
それ以外の行が地の文です。行末の `^xxxx` は行IDで、変えてはいけません。";

/// ルートの骨格（生成の段階で、今のシーンを文脈に入れないタスク。T3-10）の出力の指示。
const SKELETON_INSTRUCTION: &str = "足すスタブのシーンを .scn の形で返してください。シーンごとに `## 題名 #シーンID`（今あるシーンIDと重ならないID）と、メタ情報の summary と route、流れの行（`@選択`・選択肢・`@end`・`-> 行き先`・`@設定`・`@if`・`@エンディング`）だけを書き、本文（台詞・地の文）と演出は書かないでください。
行き先は今あるシーンか、足すシーンにしてください。今あるシーンの行は書かないでください。";

/// 行IDの無い選択範囲言い換え（`output: diff` + `DiffScope::Selection`）の専用出力指示（T5-07）。
const SELECTION_DIFF_INSTRUCTION: &str = "案は1つの JSON で返してください：{\"line\": \"selection\", \"before\": \"元の選択範囲\", \"after\": \"言い換え案（改行を含めてよい）\", \"reason\": \"理由\"}。
`line` は必ず \"selection\" にし、元の選択範囲をそのまま置き換えられる案だけを返してください（見出し `##`・メタ情報 `---`・行ID `^xxxx` は含めず、段落頭の全角空白や字下げは保ってください）。";

/// 行IDの無い選択範囲言い換えの構造化出力有効時専用指示（T6-03、D102）。
const SELECTION_DIFF_INSTRUCTION_STRUCTURED: &str = "選択範囲の言い換え案を、指定の JSON スキーマ（トップレベル proposals 配列：各要素 line・before・after・reason）で 1 件返してください。
`line` は必ず \"selection\"、`before` は元の選択範囲、`after` は言い換え案（改行可。見出し `##`・メタ情報 `---`・行ID `^xxxx` は含めず、段落頭の全角空白や字下げを保つ）にしてください。";

/// 構造化出力（JSON Schema）が有効なときの簡潔な出力指示（T6-03、D102）。
/// 冗長な JSON テンプレートや矛盾する NDJSON 指定を除き、最上位キーとドメイン規約・優先規則だけを指示する。
fn output_instruction_structured(output: TaskOutput) -> &'static str {
    match output {
        TaskOutput::Findings => {
            "指定の JSON スキーマ（トップレベル findings 配列：各要素 line・scene・severity・message）に従って返してください。タスク依頼文に個別の JSON 形式指定がある場合も、このスキーマ形式を優先します。
行IDの `^` は除いて書き、行に結びつかない指摘は line を null にして scene にシーンIDを入れます（どちらも該当しない問い返し等では両方 null）。指摘が無ければ findings を空配列 [] にしてください。"
        }
        TaskOutput::Diff => {
            "指定の JSON スキーマ（トップレベル proposals 配列：各要素 line・before・after・reason）に従って返してください。
行IDのある行だけを対象にし（`^` は除く）、行IDは変えないでください。before と after は行頭の字下げと行末の ^行ID を除いた内容（段落頭の全角空白は含める）にし、行を分ける・消す・種類を変える案は出さないでください。案が無ければ proposals を空配列 [] にしてください。"
        }
        TaskOutput::Concept => {
            "指定の JSON スキーマ（logline・theme・tone・volume・main_characters・endings・body）に従って返してください。
決めていない項目は null または省略してください。main_characters は設定DBのキャラIDか新規の英数字・_ のIDにし、endings の id も英数字と _ にしてください。人が書いた項目は書き換えられず、案として見せます。"
        }
        TaskOutput::Entries => {
            "指定の JSON スキーマ（トップレベル entries 配列：各要素 type・id・name・fields［{key, value} の配列］・body）に従って返してください。
fields の key と value の型は「設定DBの型」に合わせ（参照は相手のID）、不足している設定のエントリや既存エントリの空いている項目だけを書きます。決めていない項目は含めず、該当が無ければ entries を空配列 [] にしてください。"
        }
        TaskOutput::IdeaCandidates => {
            "指定の JSON スキーマ（トップレベル ideas 配列：各要素 title・body・tags）に従って返してください。
依頼された数だけ互いに違う方向の新しい候補にし（body は 2〜5 行）、タグは今あるメモのタグを優先してください。"
        }
        TaskOutput::PlotCandidates => {
            "指定の JSON スキーマ（トップレベル candidates 配列：各要素 title・summary・reason）に従って返してください。
依頼された数だけ互いに違う筋にし、summary はメタ情報に書ける 1 行の筋にしてください。シーンIDや本文（台詞・地の文）は書かないでください。"
        }
        TaskOutput::Ideas => {
            "指定の JSON スキーマ（トップレベル ideas 配列：各要素 file・status・tags・reason）に従って返してください。
file は文脈の `ideas/…` と一致させ、status は未整理・採用・保留・没のどれかにします。案の無いメモは含めず、全体で案が無ければ ideas を空配列 [] にしてください。"
        }
        TaskOutput::FieldCandidates => {
            "指定の JSON スキーマ（トップレベル candidates 配列：各要素 label・reason・fields［{key, value} の配列］）に従って返してください。
key は対象エントリの「項目定義」にあるキー（本文は \"#body\"）だけを使い、list<...> は改行区切りで 1 行に 1 つ、select は選択肢のどれか、ref<...> は参照先IDを書いてください。"
        }
        TaskOutput::EntryQuestions => {
            "指定の JSON スキーマ（トップレベル questions 配列：各要素 question・intent・keys）に従って返してください。
答えを決めつけず作者が短く答えるだけで設定が深まる具体的な質問にし、keys には対象エントリの項目定義にあるキー（本文は \"#body\"）だけを書いてください。"
        }
        TaskOutput::ImpactFindings => {
            "指定の JSON スキーマ（トップレベル findings 配列：各要素 target_kind・target・line・severity・message・suggestion）に従って返してください。
文脈にある実在のシーン・行ID（`^` を除く。特定行が無ければ null）・あらすじ・エントリだけを対象にし、問題が無ければ findings を空配列 [] にしてください。"
        }
        TaskOutput::ContinuationCandidates => {
            "指定の JSON スキーマ（トップレベル candidates 配列：各要素 label・reason・text）に従って返してください。
text はそのまま挿入できる 3〜6 行の .scn 本文（見出し ##・メタ情報 ---・行ID ^xxxx は書かない）とし、登場キャラの一人称・口調と作品文体を守ってください。"
        }
        TaskOutput::Translations => {
            "指定の JSON スキーマ（トップレベル translations 配列：各要素 line・text・note［任意］）に従って返してください。
line は指定された対象行 ID（`^` を除く）のみとし、全対象行を漏れなく 1 件ずつ返してください。text は平文テキスト・改行・原文どおりの {=式} 埋め込みのみとし、ルビ記法（｜《》）・傍点（《《》》）・演出命令（{w}・{p}・{se}・{speed}）は出力しないでください。"
        }
        TaskOutput::ActingNotes => {
            "指定の JSON スキーマ（トップレベル notes 配列：各要素 line・emotion［任意］・tempo［任意］・note）に従って返してください。
line は指定された対象行 ID（`^` を除く）のみとし、対象外や参考文脈のみの行 ID は含めないでください。note には声優がすぐ演技に活かせる簡潔なニュアンスを書いてください。"
        }
        TaskOutput::Summary
        | TaskOutput::Proposals
        | TaskOutput::Draft
        | TaskOutput::Plot
        | TaskOutput::Dialogue => output_instruction(output),
    }
}

/// 自律実行のシーン執筆（展開メモ → 本文 → 修正）共通の段階中立システム指示（T6-01）。
/// 段階固有の形式指示を user 側へ置くことで、`beats` 段階の矛盾を無くしつつ同一シーン内でキャッシュを共有する。
const AUTO_SCENE_INSTRUCTION: &str = "各段階の依頼に従って返してください。本文を書く段階では .scn の形で返し、今ある行（行IDのある行）は変えずにそのまま残し、新しい行には行IDを付けないでください。";

/// タスクと構造化出力の有無に応じた出力形式指示を返す（T6-03、D102）。
fn instruction_for(task: &AiTask, structured: bool) -> &'static str {
    if super::run::is_skeleton(task) {
        SKELETON_INSTRUCTION
    } else if task.level == super::task::TaskLevel::Auto && task.output == TaskOutput::Draft {
        AUTO_SCENE_INSTRUCTION
    } else if task.output == TaskOutput::Diff
        && matches!(task.diff_scope, Some(DiffScope::Selection))
    {
        if structured {
            SELECTION_DIFF_INSTRUCTION_STRUCTURED
        } else {
            SELECTION_DIFF_INSTRUCTION
        }
    } else if structured {
        output_instruction_structured(task.output)
    } else {
        output_instruction(task.output)
    }
}

fn output_instruction(output: TaskOutput) -> &'static str {
    match output {
        TaskOutput::Findings => {
            "指摘は1行に1つの JSON で返してください：{\"line\": \"行ID（^ を除く）\", \"severity\": \"error か warning か info\", \"message\": \"指摘\"}。
行に結びつかない指摘は、line の代わりに \"scene\": \"シーンID\" を書きます。指摘が無ければ何も返さないでください。"
        }
        TaskOutput::Summary => "要約の文だけを返してください。",
        TaskOutput::Diff => {
            "案は1行に1つの JSON で返してください：{\"line\": \"行ID（^ を除く）\", \"before\": \"今の文\", \"after\": \"案\", \"reason\": \"理由\"}。
行IDのある行だけを対象にし、行IDは変えないでください。
before と after は、行頭の字下げと行末の ^行ID を除いた行の内容にしてください（段落頭の全角空白は含めます）。行を分ける・消す・種類を変える案は出さないでください。"
        }
        TaskOutput::Proposals => {
            "提案ごとに `### 提案 1：案の名前` の見出しを置き、その下に .scn の形で、対象のシーンに足す選択肢を1つ（`- 表示文` の行と、その下に字下げした `@設定` の行と `-> 行き先`）書いてください。
行き先は今あるシーンか、その提案で足すスタブです。スタブは `## 題名 #シーンID`（今あるシーンIDと重ならないID）と、メタ情報の summary だけを書き、本文（台詞・地の文）は書きません。
理由は `理由：` で始まる1行に書きます。今あるシーンの行は書き換えないでください。"
        }
        TaskOutput::Draft => {
            "書いた本文を .scn の形で返してください。今ある行（行IDのある行）は変えずにそのまま残し、新しい行には行IDを付けないでください。"
        }
        TaskOutput::Concept => {
            "企画書の下書きを、1つの JSON の対応表で返してください：{\"logline\": \"作品を一文で\", \"theme\": \"主題\", \"tone\": \"雰囲気\", \"volume\": {\"chars\": 字数, \"routes\": ルート数}, \"main_characters\": [\"キャラクターID\"], \"endings\": [{\"id\": \"英数字と_のID\", \"name\": \"エンディングの名前\", \"intent\": \"どう終わらせたいか\"}], \"body\": \"企画書の本文（Markdown。やりたいこと・やらないこと・参考にしたい感触）\"}。
決めていないことは書かないでください（キーを省きます）。main_characters は、設定DBにあるキャラクターのIDか、新しく作るキャラクターの英数字のIDにしてください。人が書いた項目は書き換えられず、案として人に見せます。"
        }
        TaskOutput::Entries => {
            "設定DBのエントリの下書きを、1つの JSON で返してください：{\"entries\": [{\"type\": \"型ID\", \"id\": \"英数字と_のID\", \"name\": \"名前\", \"fields\": {\"項目のキー\": 値}, \"body\": \"本文（Markdown。人物像や説明）\"}]}。
項目は「設定DBの型」に書かれたキーと型に合わせてください（参照は相手のIDを書きます）。不足している設定のエントリを作り、今あるエントリは空いている項目だけを書きます。決めていない項目は書かないでください。人が書いた項目は書き換えられず、案として人に見せます。"
        }
        TaskOutput::IdeaCandidates => {
            "アイデアの候補を、1つの JSON で返してください：{\"ideas\": [{\"title\": \"一言の題\", \"body\": \"メモの本文（2〜5行。何が起きるか、なぜ面白いか）\", \"tags\": [\"タグ\"]}]}。
依頼された数だけ、互いに違う方向の候補にしてください。企画書と今のメモと重ならない、新しいものにしてください。タグは今あるメモのタグを優先してください。"
        }
        TaskOutput::Plot => {
            "対象のルートのあらすじ（散文の筋）の本文だけを、Markdown で返してください。見出しや前置き、説明は付けないでください。
シーンの割り方（見出しやシーンID）は書かず、出来事の流れと人物の気持ちの動きを、時間の順に書きます。今のあらすじがあれば、それを直した全文を返します。"
        }
        TaskOutput::PlotCandidates => {
            "カード案を、1つの JSON で返してください：{\"candidates\": [{\"title\": \"カード（シーン）の題名\", \"summary\": \"筋を1行で（メタ情報の summary に書く）\", \"reason\": \"前後のカードとのつながり\"}]}。
依頼された数だけ、互いに違う筋にしてください。シーンIDや本文（台詞・地の文）は書かないでください。案は作者に見せ、作者が選んだものだけを使います。"
        }
        TaskOutput::Ideas => {
            "メモごとの分類案を、1行に1つの JSON で返してください：{\"file\": \"ideas/…（メモのファイル）\", \"status\": \"未整理か採用か保留か没\", \"tags\": [\"タグ\"], \"reason\": \"理由\"}。
案の無いメモは書かないでください。"
        }
        TaskOutput::FieldCandidates => {
            "項目ごとの更新案を、1つの JSON で返してください：{\"candidates\": [{\"label\": \"案の切り口（一言）\", \"reason\": \"狙いや既存設定とのつながり\", \"fields\": [{\"key\": \"項目のキー\", \"value\": \"値\"}]}]}。
キーは対象エントリの「項目定義」にあるキー（本文は \"#body\"）だけを使います。リスト項目（list<...>）は改行区切りで1行に1つ書いてください。選択肢のある項目（select）は選択肢のどれかにしてください。参照（ref<...>）は参照先のIDを書きます。"
        }
        TaskOutput::EntryQuestions => {
            "作者への深掘り質問を、1つの JSON で返してください：{\"questions\": [{\"question\": \"質問文\", \"intent\": \"この問いで何がはっきりするか\", \"keys\": [\"関連する項目キー\"]}]}。
答えを決めつけず、作者が短く答えるだけで設定が深まる具体的な質問にしてください。keys には対象エントリの項目定義にあるキー（本文は \"#body\"）だけを書きます。"
        }
        TaskOutput::Dialogue => {
            "試し掛け合いの本文だけを返してください。台詞は .scn と同じ `話者「台詞」` の形で書き、必要最小限の短いト書き（地の文）だけ混ぜて構いません。
見出し・メタ情報・行ID・前置き・解説は書かないでください。"
        }
        TaskOutput::ImpactFindings => {
            "影響範囲スキャンの指摘を、1つの JSON で返してください：{\"findings\": [{\"target_kind\": \"scene|synopsis|character|relationship|foreshadow|entry\", \"target\": \"シーンID・あらすじファイル／ルート名・エントリのパスまたはID\", \"line\": \"該当する行ID（^ を除く。シーン内の特定行があるときだけ）\", \"severity\": \"error|warning|info\", \"message\": \"どの変更とどこが矛盾・食い違っているか\", \"suggestion\": \"整合を取るための修正方法のヒント\"}]}。
文脈にある実在のシーン・行ID・あらすじ・エントリだけを対象にしてください。問題が無ければ {\"findings\": []} を返してください。"
        }
        TaskOutput::ContinuationCandidates => {
            "カーソル位置の続きの案を、1つの JSON で返してください：{\"candidates\": [{\"label\": \"方向性の見出し（一言）\", \"reason\": \"この方向の狙い\", \"text\": \"そのまま挿入できる 3〜6 行の .scn 本文（行IDなし）\"}]}。
見出し（##）やメタ情報（---）や行ID（^xxxx）は書かず、登場キャラの一人称・口調と作品文体を守ってください。"
        }
        TaskOutput::Translations => {
            "翻訳案を、1つの JSON で返してください：{\"translations\": [{\"line\": \"行ID（^ を除く）\", \"text\": \"訳文\", \"note\": \"任意の翻訳メモ（不要なら null）\"}]}。
指定された対象行 ID すべてを漏れなく 1 件ずつ返し、対象外の行 ID は含めないでください。訳文は平文テキスト・改行・原文どおりの {=式} 埋め込みのみとし、ルビ記法（｜《》）・傍点・演出命令（{w}・{p}・{se}・{speed}）は出力しないでください。"
        }
        TaskOutput::ActingNotes => {
            "収録演技メモ案を、1つの JSON で返してください：{\"notes\": [{\"line\": \"行ID（^ を除く）\", \"emotion\": \"感情（任意）\", \"tempo\": \"間・テンポ（任意）\", \"note\": \"演技メモ本文\"}]}。
指定された対象行 ID のみを含め、対象外や参考文脈のみの行 ID は含めないでください。"
        }
    }
}

/// エントリの項目の値を、文脈に入れる文字列にする。空なら `None`。
fn value_text(value: &Value) -> Option<String> {
    let text = match value {
        Value::Null => return None,
        Value::String(s) => s.trim().to_owned(),
        Value::Array(items) => items
            .iter()
            .filter_map(value_text)
            .collect::<Vec<_>>()
            .join("、"),
        other => other.to_string(),
    };
    (!text.is_empty()).then_some(text)
}

/// 参照（`ref<…>`）の項目の値を、参照先のエントリの名前にする（`北風高校（kitakaze_high）`）。参照先が無ければそのまま。
fn reference_text(project: &Project, value: &Value) -> Option<String> {
    let name = |id: &str| {
        project
            .bible
            .entries
            .iter()
            .find(|e| e.id == id)
            .map_or_else(|| id.to_owned(), |e| format!("{}（{id}）", entry_name(e)))
    };
    let text = match value {
        Value::String(id) => name(id.trim()),
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|id| name(id.trim()))
            .collect::<Vec<_>>()
            .join("、"),
        other => return value_text(other),
    };
    (!text.is_empty()).then_some(text)
}

/// 項目の型が参照（`ref<…>`・`list<ref<…>>`）か。
fn is_reference(project: &Project, entry: &Entry, key: &str) -> bool {
    project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .and_then(|t| t.fields.iter().find(|d| d.key == key))
        .is_some_and(|d| d.ty.starts_with("ref<") || d.ty.starts_with("list<ref<"))
}

/// エントリの項目（型の定義の順）と、そのラベル。`name` は見出しに使うので除く。
fn entry_fields<'a>(project: &'a Project, entry: &'a Entry) -> Vec<(String, &'a Value)> {
    let defs = project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .map(|t| t.fields.as_slice())
        .unwrap_or_default();
    let mut out: Vec<(String, &Value)> = defs
        .iter()
        .filter(|d| d.key != "name" && d.key != "id")
        .filter_map(|d| entry.fields.get(&d.key).map(|v| (d.key.clone(), v)))
        .collect();
    // 型に無いキー（`variants` など）も、名前の順で後ろに足す。
    for (key, value) in &entry.fields {
        if key != "name" && key != "id" && !defs.iter().any(|d| &d.key == key) {
            out.push((key.clone(), value));
        }
    }
    out
}

fn field_label(project: &Project, entry: &Entry, key: &str) -> String {
    project
        .bible
        .types
        .iter()
        .find(|t| t.id == entry.type_id)
        .and_then(|t| t.fields.iter().find(|d| d.key == key))
        .map_or_else(
            || match key {
                "first_person" => "一人称".to_owned(),
                "speech" => "口調メモ".to_owned(),
                "body" => "本文".to_owned(),
                _ => key.to_owned(),
            },
            |d| d.label.clone(),
        )
}

fn entry_name(entry: &Entry) -> String {
    entry
        .fields
        .get("name")
        .and_then(Value::as_str)
        .map_or_else(|| entry.id.clone(), str::to_owned)
}

/// エントリの渡し方。
#[derive(Debug, Clone, PartialEq, Eq)]
enum EntryShape<'a> {
    /// 項目と本文を全部。
    Full,
    /// 一人称と口調メモだけ（削ったとき）。書いた項目があれば、そのうちの一人称と口調メモだけ。
    Brief(Option<&'a [String]>),
    /// 書いた項目だけ（`characters.speech` など。`body` は本文）。
    Fields(&'a [String]),
}

/// エントリの渡す部分（ラベルと内容）。
fn entry_parts(project: &Project, entry: &Entry, shape: &EntryShape<'_>) -> Vec<(String, String)> {
    let wanted = |key: &str| match shape {
        EntryShape::Full => true,
        EntryShape::Brief(fields) => {
            (key == "first_person" || key == "speech")
                && fields.is_none_or(|keys| keys.iter().any(|k| k == key))
        }
        EntryShape::Fields(keys) => keys.iter().any(|k| k == key),
    };
    let mut parts: Vec<(String, String)> = entry_fields(project, entry)
        .into_iter()
        .filter(|(key, _)| wanted(key))
        .filter_map(|(key, value)| {
            let text = if is_reference(project, entry, &key) {
                reference_text(project, value)
            } else {
                value_text(value)
            };
            text.map(|t| (field_label(project, entry, &key), t))
        })
        .collect();
    let body = entry.body.trim();
    if !body.is_empty() && (matches!(shape, EntryShape::Full) || wanted("body")) {
        parts.push(("本文".to_owned(), body.to_owned()));
    }
    parts
}

fn render_entry(heading: &str, parts: &[(String, String)]) -> String {
    let mut out = format!("### {heading}");
    for (label, text) in parts {
        if label == "本文" {
            out.push_str(&format!("\n{text}"));
        } else {
            out.push_str(&format!("\n- {label}：{text}"));
        }
    }
    out
}

/// 変数の宣言を1行にする。
fn variable_line(project: &Project, key: &str) -> String {
    let Some(decl) = project.variables.iter().find(|v| v.key == key) else {
        return format!("- {key}（宣言なし）");
    };
    let mut facts = vec![decl.ty.name().to_owned()];
    if let VarType::Enum(values) = &decl.ty {
        facts.push(format!("値 {}", values.join("・")));
    }
    if let Some(default) = &decl.default {
        facts.push(format!("既定 {default}"));
    }
    if let Some((min, max)) = decl.range {
        facts.push(format!("範囲 {min}〜{max}"));
    }
    if let Some(scope) = &decl.scope {
        facts.push(scope.clone());
    }
    let desc = decl
        .desc
        .as_deref()
        .map(|d| format!("：{d}"))
        .unwrap_or_default();
    format!("- {key}（{}）{desc}", facts.join("、"))
}

/// 開始シーンから `scene` までの、シーンの辺の上の最短の経路（`scene` を含まない）。着けなければ `None`。
fn previous_scenes(ir: &Ir, scene: &str) -> Option<Vec<String>> {
    let start = ir
        .start_scene
        .as_deref()
        .filter(|s| ir.scenes.iter().any(|x| x.id == *s))
        .or_else(|| ir.scenes.first().map(|s| s.id.as_str()))?;
    let mut came_from: BTreeMap<&str, &str> = BTreeMap::new();
    let mut seen: BTreeSet<&str> = BTreeSet::from([start]);
    let mut queue = VecDeque::from([start]);
    while let Some(here) = queue.pop_front() {
        if here == scene {
            let mut path = Vec::new();
            let mut at = here;
            while let Some(prev) = came_from.get(at) {
                path.push((*prev).to_owned());
                at = prev;
            }
            path.reverse();
            return Some(path);
        }
        for edge in ir.edges.iter().filter(|e| e.from == here) {
            if seen.insert(edge.to.as_str()) {
                came_from.insert(edge.to.as_str(), here);
                queue.push_back(edge.to.as_str());
            }
        }
    }
    None
}

/// 文字列の中に、語のどれかがあるか。
fn mentions(text: &str, words: &[String]) -> bool {
    words
        .iter()
        .any(|w| !w.is_empty() && text.contains(w.as_str()))
}

fn entry_words(entry: &Entry) -> Vec<String> {
    let mut words = vec![entry_name(entry)];
    if let Some(Value::Array(aliases)) = entry.fields.get("aliases") {
        words.extend(aliases.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    words
}

/// 節を作る材料。
struct Builder<'a> {
    project: &'a Project,
    ir: &'a Ir,
    sources: &'a ContextSources,
    task: &'a AiTask,
    scene: Option<&'a str>,
    /// 固定プレフィックス展開（全キャラ・全用語・全あらすじを固定順で並べる。T6-01）。
    fixed_prefix: bool,
    /// `target_entry` と `target_related` の組み立て結果（1回だけ構築し、重複除外にも使う）。
    target_parts: Option<(String, Option<String>, BTreeSet<String>)>,
    /// `impact_scope`（段階短縮版）と `impact_excerpts`・重複除外パス（T4-41）。
    impact_parts: Option<super::impact::ImpactScopeParts>,
    /// 既に `terms` 節へ投入したエントリパス（`scene_relationships` との重複防止。T6-11・T6-12）。
    included_term_paths: BTreeSet<String>,
    notes: Vec<String>,
}

impl Builder<'_> {
    fn characters_fields(&self) -> Option<Option<&[String]>> {
        self.task.context.iter().find_map(|i| match i {
            ContextItem::Characters { fields } => Some(fields.as_deref()),
            _ => None,
        })
    }

    /// あらすじの節（T4-36）：対象のルート（無ければ今のシーンのルート）のあらすじ。どちらも無ければ、すべての
    /// あらすじをプロット表示の列の順（開始シーンのルートが先、ほかは本文に初めて現れた順、シーンの無いルートは
    /// ファイル名の順で後ろ）に。読み飛ばしたあらすじは通知する。
    fn plot_text(&mut self) -> Option<String> {
        let synopses = &self.sources.synopses;
        self.notes.extend(synopses.problems.iter().cloned());
        let target: Option<Option<String>> = self.task.target_route.clone().or_else(|| {
            if self.fixed_prefix {
                None
            } else {
                self.scene.map(|id| {
                    self.ir
                        .scenes
                        .iter()
                        .find(|s| s.id == id)
                        .and_then(|s| s.meta.route.clone())
                })
            }
        });
        let chosen: Vec<&crate::synopsis::Synopsis> = match &target {
            Some(route) => synopses.for_route(route.as_deref()).into_iter().collect(),
            None => {
                let start = self
                    .ir
                    .start_scene
                    .as_deref()
                    .and_then(|id| self.ir.scenes.iter().find(|s| s.id == id))
                    .or_else(|| self.ir.scenes.first());
                let mut routes: Vec<Option<&str>> = Vec::new();
                if let Some(s) = start {
                    routes.push(s.meta.route.as_deref());
                }
                for s in &self.ir.scenes {
                    if !routes.contains(&s.meta.route.as_deref()) {
                        routes.push(s.meta.route.as_deref());
                    }
                }
                let mut list: Vec<&crate::synopsis::Synopsis> = routes
                    .iter()
                    .filter_map(|r| synopses.for_route(*r))
                    .collect();
                for s in &synopses.synopses {
                    if !list.iter().any(|x| x.file == s.file) {
                        list.push(s);
                    }
                }
                list
            }
        };
        let parts: Vec<String> = chosen
            .iter()
            .map(|s| {
                format!(
                    "## あらすじ（ルート：{}。{}）\n\n{}",
                    s.route.as_deref().unwrap_or(NO_ROUTE_LABEL),
                    s.file,
                    s.body.trim()
                )
            })
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n\n"))
    }

    /// 文脈に入れる項目か。生成と自律では、`context` に書いていなくても文体を入れる（文体見本は必ず入れる）。
    fn has(&self, name: &str) -> bool {
        if name == "target_related" {
            return self
                .target_parts
                .as_ref()
                .is_some_and(|(_, rel, _)| rel.is_some());
        }
        if name == "impact_excerpts" {
            return self
                .impact_parts
                .as_ref()
                .is_some_and(|p| p.excerpts.is_some());
        }
        if name == "scene_relationships" {
            return self.task.production_context.is_some()
                && !(self.fixed_prefix && self.task.context.contains(&ContextItem::Terms));
        }
        if name == "scene_existing_translations" {
            return self
                .task
                .production_context
                .as_ref()
                .is_some_and(|p| !p.existing_translation_samples.is_empty());
        }
        if name == "scene_existing_comments" {
            return self
                .task
                .production_context
                .as_ref()
                .is_some_and(|p| !p.existing_comment_samples.is_empty());
        }
        self.task.context.iter().any(|i| i.name() == name)
            || (name == "style" && writes_body(self.task))
    }

    /// 登場キャラ（固定プレフィックス時は全員を ID 昇順固定、通常時はシーンの登場順／言及順、シーン無ければ全員）。
    fn character_entries(&self) -> Vec<&Entry> {
        if self.fixed_prefix {
            let mut all: Vec<&Entry> = self
                .project
                .characters
                .iter()
                .filter_map(|c| self.project.character_entry(&c.id))
                .collect();
            all.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.path.cmp(&b.path)));
            return all;
        }
        match self.scene {
            Some(scene) => {
                let index = build_index(self.project, self.ir);
                let appearing: Vec<&Entry> = scene_info(self.project, &index, scene)
                    .characters
                    .iter()
                    .filter_map(|c| self.project.character_entry(&c.id))
                    .collect();
                if !appearing.is_empty() {
                    return appearing;
                }
                let text = scene_source(self.project, self.ir, scene).unwrap_or_default();
                let mut mentioned: Vec<(usize, &Entry)> = self
                    .project
                    .characters
                    .iter()
                    .filter_map(|c| {
                        let first = std::iter::once(&c.name)
                            .chain(&c.aliases)
                            .filter(|w| !w.is_empty())
                            .filter_map(|w| text.find(w.as_str()))
                            .min()?;
                        Some((first, self.project.character_entry(&c.id)?))
                    })
                    .collect();
                mentioned.sort_by_key(|(at, _)| *at);
                mentioned.into_iter().map(|(_, e)| e).collect()
            }
            None => self
                .project
                .characters
                .iter()
                .filter_map(|c| self.project.character_entry(&c.id))
                .collect(),
        }
    }

    fn is_excluded_path(&self, path: &str) -> bool {
        self.target_parts
            .as_ref()
            .is_some_and(|(_, _, paths)| paths.contains(path))
            || self
                .impact_parts
                .as_ref()
                .is_some_and(|p| p.related_paths.contains(path))
            || (self.impact_parts.is_some()
                && self
                    .task
                    .target_entry
                    .as_ref()
                    .is_some_and(|t| t.path == path))
    }

    fn characters(&self, brief: bool) -> Option<Section> {
        let fields = self.characters_fields()?;
        let shape = match (brief, fields) {
            (true, keys) => EntryShape::Brief(keys),
            (false, None) => EntryShape::Full,
            (false, Some(keys)) => EntryShape::Fields(keys),
        };
        let blocks: Vec<String> = self
            .character_entries()
            .into_iter()
            .filter(|e| !self.is_excluded_path(&e.path))
            .map(|e| {
                render_entry(
                    &format!("{}（{}）", entry_name(e), e.id),
                    &entry_parts(self.project, e, &shape),
                )
            })
            .collect();
        if blocks.is_empty() {
            return None;
        }
        Some(section(
            "characters",
            "キャラクター",
            format!("## キャラクター\n\n{}", blocks.join("\n\n")),
        ))
    }

    fn summaries(&self) -> Vec<SceneSummary> {
        scene_summaries(self.project, self.ir, &self.sources.summaries)
    }

    fn build(&mut self, name: &str) -> Option<Section> {
        match name {
            "concept" => {
                let text = self.sources.concept.as_deref().map(str::trim);
                if text.is_none() {
                    self.notes
                        .push("企画書（concept.md）がありません".to_owned());
                }
                Some(section(
                    "concept",
                    "企画書",
                    format!("## 企画書（concept.md）\n\n{}", text?),
                ))
            }
            "plot" => {
                let text = self.plot_text();
                if text.is_none() {
                    self.notes
                        .push("あらすじ（plot/*.md）がありません".to_owned());
                }
                Some(section("plot", "あらすじ", text?))
            }
            "plot_order" => {
                let target = self.task.target_route.as_ref().map(|r| r.as_deref());
                Some(section(
                    "plot_order",
                    "プロットの並び",
                    super::plot::plot_order_text(
                        self.project,
                        self.ir,
                        target,
                        self.task.target_at.as_ref(),
                    ),
                ))
            }
            "style" => {
                let text = self.sources.style.as_deref().map(str::trim);
                if text.is_none() {
                    self.notes.push("文体（style.md）がありません".to_owned());
                }
                Some(section(
                    "style",
                    "文体",
                    format!("## 文体（style.md）\n\n{}", text?),
                ))
            }
            "route_summaries" | "chapter_summaries" => {
                let by_route = name == "route_summaries";
                let summaries = self.summaries();
                let mut groups: Vec<(String, Vec<String>)> = Vec::new();
                for s in &summaries {
                    let key = if by_route {
                        s.route
                            .clone()
                            .unwrap_or_else(|| "（ルートなし）".to_owned())
                    } else {
                        s.file.clone()
                    };
                    match groups.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, lines)) => lines.push(summary_line(s)),
                        None => groups.push((key, vec![summary_line(s)])),
                    }
                }
                if groups.is_empty() {
                    return None;
                }
                let (item, title) = if by_route {
                    ("route_summaries", "ルートの要約")
                } else {
                    ("chapter_summaries", "章の要約")
                };
                let body: Vec<String> = groups
                    .iter()
                    .map(|(k, lines)| format!("### {k}\n{}", lines.join("\n")))
                    .collect();
                Some(section(
                    item,
                    title,
                    format!("## {title}\n\n{}", body.join("\n\n")),
                ))
            }
            "structure" => Some(section(
                "structure",
                "構造の検証の結果",
                super::plot::structure_text(self.project, self.ir),
            )),
            "types" => Some(section(
                "types",
                "設定DBの型",
                super::fielddraft::types_text(self.project)?,
            )),
            "missing_entries" => {
                let text = super::fielddraft::missing_text(
                    self.project,
                    self.ir,
                    self.sources.concept.as_deref(),
                );
                if text.is_none() {
                    self.notes
                        .push("不足している設定も、空いている項目もありません".to_owned());
                }
                Some(section("missing_entries", "不足している設定", text?))
            }
            "ideas" => {
                let text = super::plot::ideas_text(&self.sources.ideas);
                if text.is_none() {
                    self.notes
                        .push("アイデアメモ（ideas/*.md）がありません".to_owned());
                }
                Some(section("ideas", "アイデアメモ", text?))
            }
            "scene_summaries" => {
                let lines: Vec<String> = self.summaries().iter().map(summary_line).collect();
                if lines.is_empty() {
                    return None;
                }
                Some(section(
                    "scene_summaries",
                    "シーンの要約",
                    format!("## シーンの要約\n\n{}", lines.join("\n")),
                ))
            }
            "previous_summaries" => {
                let Some(scene) = self.scene else {
                    self.notes.push(
                        "シーンを選んでいないので、前のシーンまでの要約を入れません".to_owned(),
                    );
                    return None;
                };
                let Some(path) = previous_scenes(self.ir, scene) else {
                    self.notes.push(format!(
                        "開始シーンから {scene} への経路が見つからないので、前のシーンまでの要約を入れません"
                    ));
                    return None;
                };
                if path.is_empty() {
                    return None;
                }
                let summaries = self.summaries();
                let lines: Vec<String> = path
                    .iter()
                    .filter_map(|id| summaries.iter().find(|s| &s.scene == id))
                    .map(summary_line)
                    .collect();
                Some(section(
                    "previous_summaries",
                    "前のシーンまでの要約",
                    format!(
                        "## 前のシーンまでの要約（開始シーンからの経路）\n\n{}",
                        lines.join("\n")
                    ),
                ))
            }
            "characters" => self.characters(false),
            "terms" => {
                let character_type = self.project.bible.character_type();
                let source = if self.fixed_prefix {
                    None
                } else {
                    self.scene
                        .and_then(|s| scene_source(self.project, self.ir, s))
                };
                let mut entries: Vec<&Entry> = self
                    .project
                    .bible
                    .entries
                    .iter()
                    .filter(|e| e.type_id != character_type)
                    .filter(|e| !self.is_excluded_path(&e.path))
                    .filter(|e| source.is_none_or(|text| mentions(text, &entry_words(e))))
                    .collect();
                if self.fixed_prefix {
                    entries.sort_by(|a, b| a.path.cmp(&b.path));
                }
                for e in &entries {
                    self.included_term_paths.insert(e.path.clone());
                }
                let blocks: Vec<String> = entries
                    .into_iter()
                    .map(|e| {
                        let type_name = self
                            .project
                            .bible
                            .types
                            .iter()
                            .find(|t| t.id == e.type_id)
                            .map_or(e.type_id.as_str(), |t| t.name.as_str());
                        render_entry(
                            &format!("{}（{type_name}）", entry_name(e)),
                            &entry_parts(self.project, e, &EntryShape::Full),
                        )
                    })
                    .collect();
                if blocks.is_empty() {
                    return None;
                }
                Some(section(
                    "terms",
                    "用語",
                    format!("## 用語\n\n{}", blocks.join("\n\n")),
                ))
            }
            "variables" => {
                let keys: Vec<String> = match self.scene {
                    Some(scene) => {
                        let index = build_index(self.project, self.ir);
                        scene_info(self.project, &index, scene)
                            .variables
                            .into_iter()
                            .map(|v| v.key)
                            .collect()
                    }
                    None => self
                        .project
                        .variables
                        .iter()
                        .map(|v| v.key.clone())
                        .collect(),
                };
                if keys.is_empty() {
                    return None;
                }
                let lines: Vec<String> = keys
                    .iter()
                    .map(|k| variable_line(self.project, k))
                    .collect();
                Some(section(
                    "variables",
                    "変数",
                    format!("## 変数\n\n{}", lines.join("\n")),
                ))
            }
            "scene_relationships" => {
                let scene = self.scene?;
                let rels: Vec<&Entry> =
                    super::production::scene_relationship_entries(self.project, self.ir, scene)
                        .into_iter()
                        .filter(|e| {
                            !self.included_term_paths.contains(&e.path)
                                && !self.is_excluded_path(&e.path)
                        })
                        .collect();
                if rels.is_empty() {
                    return None;
                }
                let blocks: Vec<String> = rels
                    .into_iter()
                    .map(|e| {
                        render_entry(
                            &format!("{}（関係）", entry_name(e)),
                            &entry_parts(self.project, e, &EntryShape::Full),
                        )
                    })
                    .collect();
                Some(section(
                    "scene_relationships",
                    "登場キャラ間の関係性",
                    format!("## 登場キャラ間の関係性\n\n{}", blocks.join("\n\n")),
                ))
            }
            "scene_existing_translations" => {
                let prod = self.task.production_context.as_deref()?;
                if prod.existing_translation_samples.is_empty() {
                    return None;
                }
                let lines: Vec<String> = prod
                    .existing_translation_samples
                    .iter()
                    .map(|(id, sp, src, tr)| {
                        let who = sp.as_deref().map(|s| format!(" {s}")).unwrap_or_default();
                        format!(
                            "- [{id}{who}] 原文：{} / 確定訳：{}",
                            src.replace('\n', "\\n"),
                            tr.replace('\n', "\\n")
                        )
                    })
                    .collect();
                Some(section(
                    "scene_existing_translations",
                    "同一シーンの既存確定訳（トーン参考）",
                    format!(
                        "## 同一シーンの既存確定訳（トーン統一の参考・出力対象外）\n\n{}",
                        lines.join("\n")
                    ),
                ))
            }
            "scene_existing_comments" => {
                let prod = self.task.production_context.as_deref()?;
                if prod.existing_comment_samples.is_empty() {
                    return None;
                }
                let lines: Vec<String> = prod
                    .existing_comment_samples
                    .iter()
                    .map(|(id, sp, kind, text)| {
                        let who = sp.as_deref().map(|s| format!(" {s}")).unwrap_or_default();
                        let k = kind
                            .as_deref()
                            .map(|s| format!("[{s}] "))
                            .unwrap_or_default();
                        format!("- [{id}{who}] {k}{}", text.replace('\n', "\\n"))
                    })
                    .collect();
                Some(section(
                    "scene_existing_comments",
                    "既存の演出・収録メモ（参考）",
                    format!(
                        "## 既存の演出・収録メモ（演出方針の参考）\n\n{}",
                        lines.join("\n")
                    ),
                ))
            }
            "target_related" => {
                let text = self.target_parts.as_ref()?.1.clone()?;
                Some(section("target_related", "対象に関連する設定", text))
            }
            "impact_excerpts" => {
                let text = self.impact_parts.as_ref()?.excerpts.clone()?;
                Some(section("impact_excerpts", "影響範囲の抜粋", text))
            }
            "impact_scope" => {
                let text = self.impact_parts.as_ref()?.full.clone();
                Some(section("impact_scope", "影響範囲の一覧", text))
            }
            "target_entry" => {
                let text = self.target_parts.as_ref()?.0.clone();
                Some(section("target_entry", "対象エントリ", text))
            }
            "scene" => {
                let scene = self.scene?;
                let this = self.ir.scenes.iter().find(|s| s.id == scene)?;
                let text = match self.task.stub_base_scene_text.as_deref() {
                    Some(raw) => {
                        extract_single_scene_slice(raw, scene, &self.project.parse_options())
                            .or_else(|| scene_source(self.project, self.ir, scene))?
                    }
                    None => scene_source(self.project, self.ir, scene)?,
                };
                let trimmed = text.trim_end();
                let fence = backtick_fence(trimmed);
                Some(section(
                    "scene",
                    "今のシーン",
                    format!(
                        "## シーン {}「{}」（{}）\n\n{fence}scn\n{trimmed}\n{fence}",
                        this.id, this.title, this.file,
                    ),
                ))
            }
            _ => None,
        }
    }
}

/// 複数シーンを含む章テキストが渡された場合でも対象シーン単体だけを切り出す（T6-05、D103）。
/// 見出しが無い断片ならそのまま返し、見出しがあるのに対象シーンが見つからない場合は `None` を返す。
fn extract_single_scene_slice<'a>(
    raw: &'a str,
    scene: &str,
    options: &crate::syntax::ParseOptions,
) -> Option<&'a str> {
    let parsed = crate::syntax::parse(raw, options);
    if parsed.chapter.scenes.is_empty() {
        return Some(raw);
    }
    let idx = parsed
        .chapter
        .scenes
        .iter()
        .position(|s| s.id.as_ref().is_some_and(|id| id.value == scene))?;
    let start = parsed.chapter.scenes.get(idx)?.span.start;
    let end = parsed
        .chapter
        .scenes
        .get(idx + 1)
        .map_or(raw.len(), |next| next.span.start);
    raw.get(start..end)
}

/// 本文内に連続バッククォートがあっても閉じない Markdown コードフェンスを返す。
fn backtick_fence(text: &str) -> String {
    let mut max_run = 0usize;
    let mut cur = 0usize;
    for ch in text.chars() {
        if ch == '`' {
            cur += 1;
            max_run = max_run.max(cur);
        } else {
            cur = 0;
        }
    }
    "`".repeat(max_run.max(2) + 1)
}

fn section(item: &'static str, title: &str, text: String) -> Section {
    Section {
        item,
        title: title.to_owned(),
        tokens: estimate_tokens(&text),
        text,
    }
}

fn user_text(sections: &[Section], prompt: &str, target: Option<&str>) -> String {
    user_text_with_boundary(sections, 0, prompt, target).0
}

fn user_text_with_boundary(
    sections: &[Section],
    static_count: usize,
    prompt: &str,
    target: Option<&str>,
) -> (String, Option<usize>) {
    let mut out = String::from("# 文脈\n\n");
    let mut stable_end: Option<usize> = None;
    for (i, sec) in sections.iter().enumerate() {
        if i > 0 {
            out.push_str("\n\n");
        }
        out.push_str(&sec.text);
        if static_count > 0 && i + 1 == static_count {
            stable_end = Some(out.len());
        }
    }
    out.push_str("\n\n# 依頼\n\n");
    out.push_str(prompt.trim_end());
    if let Some(target) = target {
        out.push_str(&format!("\n\n対象：{target}"));
    }
    (out, stable_end)
}

/// タスクの文脈を組み立てる（既定オプション：`PrefixMode::Compact`・非構造化指示）。
/// 連続・バッチ実行や構造化出力時は [`assemble_with_options`] を使う。
pub fn assemble(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    task: &AiTask,
    scene: Option<&str>,
    budget: impl Into<TokenBudget>,
) -> Assembled {
    assemble_with_options(
        project,
        ir,
        sources,
        task,
        scene,
        budget,
        AssembleOptions::default(),
    )
}

/// バッチ開始時に 1 回判定するためのヘルパー：固定プレフィックスの静的節単体が文脈上限の 60% 以内に収まるか（T6-01、D102）。
/// 収まるバッチでは全シーンで一貫して [`PrefixMode::FixedPrefix`] を使い、シーンごとのモード揺れを防ぐ。
pub fn can_use_fixed_prefix(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    task: &AiTask,
    budget: impl Into<TokenBudget>,
) -> bool {
    let budget = budget.into();
    let output_tokens = budget.output();
    if budget.output_tokens.is_some() && output_tokens >= budget.context_tokens {
        return false;
    }
    let limit = budget.context_tokens.saturating_sub(output_tokens);
    if limit == 0 {
        return false;
    }
    let mut builder = Builder {
        project,
        ir,
        sources,
        task,
        scene: None,
        fixed_prefix: true,
        target_parts: None,
        impact_parts: None,
        included_term_paths: BTreeSet::new(),
        notes: Vec::new(),
    };
    let has_target_or_impact = task.context.contains(&ContextItem::TargetEntry)
        || task.context.contains(&ContextItem::ImpactScope);
    let mut static_tokens = 0u64;
    let mut count = 0usize;
    for name in SECTION_ORDER {
        if is_static_section(name, true, false, false, has_target_or_impact)
            && builder.has(name)
            && let Some(sec) = builder.build(name)
        {
            static_tokens = static_tokens.saturating_add(sec.tokens);
            count += 1;
        }
    }
    count > 0 && static_tokens <= limit.saturating_mul(60) / 100
}

/// オプション（プレフィックス方針・構造化出力有無）を指定してタスクの文脈を組み立てる（T6-01・T6-03、D102）。
/// `PrefixMode::FixedPrefix` で静的節のトリミングや上限超過、あるいは `Compact` より多くの節が削られる場合は
/// 自動で `Compact` へ安全フォールバックする。
pub fn assemble_with_options(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    task: &AiTask,
    scene: Option<&str>,
    budget: impl Into<TokenBudget>,
    options: AssembleOptions,
) -> Assembled {
    let budget = budget.into();
    if options.prefix_mode == PrefixMode::FixedPrefix {
        let (candidate, static_trimmed) = assemble_inner(
            project,
            ir,
            sources,
            task,
            scene,
            budget,
            true,
            options.structured,
            true,
        );
        if candidate.problem.is_none() && !static_trimmed {
            if candidate.trimmed.is_empty() {
                return candidate;
            }
            // `FixedPrefix` で動的節（`previous_summaries` 等）が削られた場合、`Compact` の方が
            // 連続性を保てるなら `Compact` へフォールバックする。
            let compact = assemble_inner(
                project,
                ir,
                sources,
                task,
                scene,
                budget,
                false,
                options.structured,
                options.cache_prefix,
            )
            .0;
            if compact.problem.is_some() || candidate.trimmed.len() <= compact.trimmed.len() {
                return candidate;
            }
            return compact;
        }
    }
    assemble_inner(
        project,
        ir,
        sources,
        task,
        scene,
        budget,
        false,
        options.structured,
        options.cache_prefix,
    )
    .0
}

#[allow(clippy::too_many_arguments)]
fn assemble_inner(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    task: &AiTask,
    scene: Option<&str>,
    budget: TokenBudget,
    fixed_prefix: bool,
    structured: bool,
    cache_eligible: bool,
) -> (Assembled, bool) {
    let context_tokens = budget.context_tokens;
    let output_tokens = budget.output();
    let limit = context_tokens.saturating_sub(output_tokens);
    let mut out = Assembled {
        task: task.id.clone(),
        scene: scene.map(str::to_owned),
        context_tokens,
        output_tokens,
        limit,
        sections: Vec::new(),
        trimmed: Vec::new(),
        notes: sources.problems.clone(),
        system: String::new(),
        user: String::new(),
        stable_prefix_bytes: None,
        fixed_prefix,
        structured,
        cache_eligible,
        tokens: 0,
        problem: None,
    };
    let Some(prompt) = task.prompt.as_deref() else {
        out.problem = Some(format!("{} に prompt がありません", task.path));
        return (out, false);
    };
    if budget.output_tokens.is_some() && output_tokens >= context_tokens {
        out.problem = Some(format!(
            "出力トークンの上限（{output_tokens}）がコンテキスト長（{context_tokens}）以上で、文脈に使えるトークンが残りません。接続先の出力トークンの上限を減らすか、コンテキスト長を増やします"
        ));
        return (out, false);
    }
    let this = match scene {
        None => None,
        Some(id) => match ir.scenes.iter().find(|s| s.id == id) {
            Some(s) => Some(s),
            None => {
                out.problem = Some(format!("シーン {id} がありません"));
                return (out, false);
            }
        },
    };
    if this.is_none() && task.context.contains(&ContextItem::Scene) {
        out.problem = Some(format!(
            "{} は今のシーンを文脈に入れるタスクです。シーンを選びます",
            task.name
        ));
        return (out, false);
    }
    if let Some(req_scene) = task.target_scene.as_deref() {
        if !ir.scenes.iter().any(|s| s.id == req_scene) {
            out.problem = Some(format!("対象のシーン {req_scene} がありません"));
            return (out, false);
        }
        if let Some(sc) = scene
            && sc != req_scene
        {
            out.problem = Some(format!(
                "実行対象のシーン（{sc}）と依頼のシーン（{req_scene}）が一致しません"
            ));
            return (out, false);
        }
        if let Some(req_line) = task.target_line.as_deref() {
            let index = build_index(project, ir);
            let exists_in_scene = index
                .line_ids
                .iter()
                .any(|l| l.id == req_line && l.location.scene == req_scene);
            if !exists_in_scene {
                out.problem = Some(format!(
                    "指摘された行ID ^{req_line} がシーン {req_scene} に見つかりません"
                ));
                return (out, false);
            }
        }
    }
    if let Some(DiffScope::LineIds(ref line_ids)) = task.diff_scope
        && let Some(sc) = scene
    {
        let index = build_index(project, ir);
        for lid in line_ids {
            let belongs = index
                .line_ids
                .iter()
                .any(|l| l.id == *lid && l.location.scene == sc);
            if !belongs {
                out.problem = Some(format!(
                    "選択された行ID ^{lid} がシーン {sc} に見つかりません"
                ));
                return (out, false);
            }
        }
    }
    let needs_target = task.context.contains(&ContextItem::TargetEntry)
        || task.context.contains(&ContextItem::ImpactScope);
    if needs_target {
        match task.target_entry.as_ref() {
            None => {
                out.problem = Some(format!(
                    "{} は対象の設定DBエントリを文脈に入れるタスクです。設定DBの画面でエントリを選びます",
                    task.name
                ));
                return (out, false);
            }
            Some(target) => {
                if !project.bible.entries.iter().any(|e| e.path == target.path) {
                    out.problem = Some(format!("設定DBのエントリ {} がありません", target.path));
                    return (out, false);
                }
                if let Some(partner) = target.partner.as_deref()
                    && !project.bible.entries.iter().any(|e| e.path == partner)
                {
                    out.problem = Some(format!("相手エントリ {partner} がありません"));
                    return (out, false);
                }
                for (_, extra_path) in &target.extra {
                    if !project.bible.entries.iter().any(|e| e.path == *extra_path) {
                        out.problem = Some(format!("関連エントリ {extra_path} がありません"));
                        return (out, false);
                    }
                }
            }
        }
    }
    let has_impact = task.context.contains(&ContextItem::ImpactScope);
    let has_target_entry = task.context.contains(&ContextItem::TargetEntry);
    let target_parts = if has_target_entry {
        task.target_entry.as_ref().and_then(|t| {
            super::develop::target_entry_parts(
                project,
                t,
                task.target_diffs.as_deref(),
                task.change_summary.as_deref(),
                !has_impact,
            )
        })
    } else {
        None
    };
    let impact_parts = if has_impact {
        task.target_entry.as_ref().and_then(|t| {
            super::impact::impact_scope_parts(
                project,
                ir,
                sources,
                t,
                task.target_diffs.as_deref(),
                task.change_summary.as_deref(),
                !has_target_entry,
            )
        })
    } else {
        None
    };
    let has_target_or_impact = has_target_entry || has_impact;
    let has_scene = this.is_some();
    let has_target_route = task.target_route.is_some();
    let mut builder = Builder {
        project,
        ir,
        sources,
        task,
        scene,
        fixed_prefix,
        target_parts,
        impact_parts,
        included_term_paths: BTreeSet::new(),
        notes: Vec::new(),
    };
    let mut sections: Vec<Section> = Vec::new();
    for name in SECTION_ORDER {
        if builder.has(name)
            && let Some(built) = builder.build(name)
        {
            sections.push(built);
        }
    }
    out.notes.append(&mut builder.notes);
    let stale: Vec<String> = scene_summaries(project, ir, &sources.summaries)
        .into_iter()
        .filter(|s| s.stale)
        .map(|s| s.scene)
        .collect();
    let uses_summaries = [
        "previous_summaries",
        "scene_summaries",
        "chapter_summaries",
        "route_summaries",
    ]
    .iter()
    .any(|n| builder.has(n));
    if uses_summaries && !stale.is_empty() {
        out.notes.push(format!(
            "本文が変わって要約を作り直すシーン：{}（メタ情報の summary を使いました）",
            stale.join("、")
        ));
    }
    let target = this.map(|s| format!("シーン {}「{}」", s.id, s.title));
    let instruction = instruction_for(task, structured);
    let system = format!("{PREAMBLE}\n\n{instruction}");
    let measure = |sections: &[Section]| {
        estimate_tokens(&system) + estimate_tokens(&user_text(sections, prompt, target.as_deref()))
    };
    let mut shortened = false;
    let mut impact_shortened: u8 = 0;
    for step in TRIM_ORDER {
        if measure(&sections) <= limit {
            break;
        }
        if step == "scene" || (step == "style" && writes_body(task)) {
            continue;
        }
        let Some(at) = sections.iter().position(|s| s.item == step) else {
            continue;
        };
        let Some(old) = sections.get(at).cloned() else {
            continue;
        };
        if step == "characters" && !shortened {
            shortened = true;
            if let Some(brief) = builder.characters(true).filter(|b| b.tokens < old.tokens) {
                out.trimmed.push(Trimmed {
                    item: old.item,
                    title: old.title.clone(),
                    tokens: old.tokens.saturating_sub(brief.tokens),
                    how: "shortened",
                });
                if let Some(slot) = sections.get_mut(at) {
                    *slot = brief;
                }
                continue;
            }
        }
        // `impact_scope` は節ごと消すと根拠ゼロで誤って「矛盾なし」になるため、段階短縮のみ行い削除しない（T4-41）。
        if step == "impact_scope" {
            let next_text = builder
                .impact_parts
                .as_ref()
                .and_then(|p| match impact_shortened {
                    0 => Some(p.compact.clone()),
                    1 => Some(p.minimal.clone()),
                    _ => None,
                });
            impact_shortened = impact_shortened.saturating_add(1);
            if let Some(text) = next_text {
                let shrunk = section("impact_scope", "影響範囲の一覧", text);
                if shrunk.tokens < old.tokens {
                    out.trimmed.push(Trimmed {
                        item: old.item,
                        title: old.title.clone(),
                        tokens: old.tokens.saturating_sub(shrunk.tokens),
                        how: "shortened",
                    });
                    if let Some(slot) = sections.get_mut(at) {
                        *slot = shrunk;
                    }
                }
            }
            continue;
        }
        sections.remove(at);
        out.trimmed.push(Trimmed {
            item: old.item,
            title: old.title,
            tokens: old.tokens,
            how: "removed",
        });
    }
    // 長大シーンの翻訳・演技メモでは、他節を削っても予算超過する場合のみ `# 今のシーン` を
    // 対象チャンク前後の範囲へ短縮（さらに超過すれば省略。対象行一覧は `# 依頼` に保持済み。T6-11・T6-12）。
    if measure(&sections) > limit
        && let Some(prod) = task.production_context.as_deref()
        && let Some(at) = sections.iter().position(|s| s.item == "scene")
        && let Some(old) = sections.get(at).cloned()
        && let Some(this_scene) = this
        && let Some(raw_scene) = scene_source(project, ir, &this_scene.id)
    {
        let target_ids: BTreeSet<&str> = prod
            .target_lines
            .iter()
            .map(|l| l.line_id.as_str())
            .collect();
        let raw_lines: Vec<&str> = raw_scene.trim_end().lines().collect();
        let mut first_hit: Option<usize> = None;
        let mut last_hit: Option<usize> = None;
        for (i, line) in raw_lines.iter().enumerate() {
            if let Some((_, raw_id)) = line.rsplit_once(" ^") {
                let id = raw_id.trim();
                if target_ids.contains(id) {
                    if first_hit.is_none() {
                        first_hit = Some(i);
                    }
                    last_hit = Some(i);
                }
            }
        }
        let excerpt_applied = if let (Some(lo), Some(hi)) = (first_hit, last_hit) {
            let start = lo.saturating_sub(8);
            let end = (hi + 9).min(raw_lines.len());
            let slice = raw_lines.get(start..end).unwrap_or_default().join("\n");
            let fence = backtick_fence(&slice);
            let shrunk = section(
                "scene",
                "今のシーン（対象チャンク前後抜粋）",
                format!(
                    "## シーン {}「{}」（対象チャンク前後抜粋）\n\n{fence}scn\n{slice}\n{fence}",
                    this_scene.id, this_scene.title
                ),
            );
            if shrunk.tokens < old.tokens {
                out.trimmed.push(Trimmed {
                    item: old.item,
                    title: old.title.clone(),
                    tokens: old.tokens.saturating_sub(shrunk.tokens),
                    how: "shortened",
                });
                if let Some(slot) = sections.get_mut(at) {
                    *slot = shrunk;
                }
                true
            } else {
                false
            }
        } else {
            false
        };
        if measure(&sections) > limit {
            let removed = sections.remove(at);
            out.trimmed.push(Trimmed {
                item: removed.item,
                title: if excerpt_applied {
                    "今のシーン（対象チャンク前後抜粋）".to_owned()
                } else {
                    old.title
                },
                tokens: removed.tokens,
                how: "removed",
            });
        }
    }
    let static_trimmed = out.trimmed.iter().any(|t| {
        is_static_section(
            t.item,
            fixed_prefix,
            has_scene,
            has_target_route,
            has_target_or_impact,
        )
    });
    out.tokens = measure(&sections);
    if writes_body(task) && !sections.iter().any(|s| s.item == "style") {
        out.problem = Some(
            "文体（style.md）がありません。生成と自律のタスクには、文体の方針と文体見本が要ります"
                .to_owned(),
        );
    } else if out.tokens > limit {
        let style_kept = writes_body(task) && sections.iter().any(|s| s.item == "style");
        let impact_kept = sections.iter().any(|s| s.item == "impact_scope") && this.is_none();
        let entry_kept = sections.iter().any(|s| s.item == "target_entry") && this.is_none();
        // 出力トークンの上限を減らせば本当に収まる場合だけ案内を添える（T4-10・T4-39）。
        let output_hint = if budget.output_tokens.is_some() && out.tokens < context_tokens {
            format!("（出力トークンの上限 {output_tokens} を減らしても入ります）")
        } else {
            String::new()
        };
        out.problem = Some(if style_kept {
            format!(
                "文脈が上限（{limit}）に入りきりません（見積もり {}）。生成のタスクでは文体（文体見本）を削りません。接続先の context_tokens を増やすか、style.md を短くします{output_hint}",
                out.tokens
            )
        } else if impact_kept {
            format!(
                "文脈が上限（{limit}）に入りきりません（見積もり {}）。影響範囲の一覧を削ると根拠が無くなるため実行しません。接続先の context_tokens を増やすか、変更内容を絞ります{output_hint}",
                out.tokens
            )
        } else if entry_kept {
            format!(
                "文脈が上限（{limit}）に入りきりません（見積もり {}）。対象エントリは削りません。接続先の context_tokens を増やすか、対象エントリの本文・項目を短くします{output_hint}",
                out.tokens
            )
        } else {
            format!(
                "文脈が上限（{limit}）に入りきりません（見積もり {}）。接続先の context_tokens を増やすか、短いシーンで使います{output_hint}",
                out.tokens
            )
        });
    }
    if task.is_refined && !out.trimmed.is_empty() {
        out.notes.push(
            "作り直しの前回案・追加指示を含めたため、一部の文脈を短縮・省略しました".to_owned(),
        );
    }
    let static_count = sections
        .iter()
        .take_while(|s| {
            is_static_section(
                s.item,
                fixed_prefix,
                has_scene,
                has_target_route,
                has_target_or_impact,
            )
        })
        .count();
    let (user, stable_prefix_bytes) =
        user_text_with_boundary(&sections, static_count, prompt, target.as_deref());
    out.user = user;
    out.stable_prefix_bytes = stable_prefix_bytes;
    out.system = system;
    out.sections = sections;
    (out, static_trimmed)
}

/// 設定DBのエントリが渡る部分（項目のラベルと字数）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryPart {
    pub label: String,
    pub chars: usize,
}

/// エントリを文脈に入れるタスク。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryTask {
    pub id: String,
    pub name: String,
    /// 渡す部分のラベル。
    pub labels: Vec<String>,
    /// 渡す字数。
    pub chars: usize,
}

/// 設定DBの画面の「AIに渡す内容」。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryContext {
    /// キャラクターとして渡る（登場するシーンで）。いいえなら用語として（言及されたシーンで）。
    pub character: bool,
    /// 全部を渡すときの部分。
    pub parts: Vec<EntryPart>,
    /// このエントリを文脈に入れるタスク。
    pub tasks: Vec<EntryTask>,
}

fn parts_of(parts: &[(String, String)]) -> Vec<EntryPart> {
    parts
        .iter()
        .map(|(label, text)| EntryPart {
            label: label.clone(),
            chars: text.chars().count(),
        })
        .collect()
}

/// エントリ（`path` はプロジェクトのフォルダからの相対パス）が、どのタスクにどの部分で渡るか。
pub fn entry_context(project: &Project, path: &str) -> Option<EntryContext> {
    let entry = project.bible.entries.iter().find(|e| e.path == path)?;
    let character = entry.type_id == project.bible.character_type();
    let full = entry_parts(project, entry, &EntryShape::Full);
    let effective = super::task::effective_tasks_for(project);
    let related_to_char = !character && super::develop::is_related_to_any_character(project, entry);
    let tasks = effective
        .iter()
        .filter_map(|task| {
            let has_target = task.context.contains(&ContextItem::TargetEntry);
            let has_impact = task.context.contains(&ContextItem::ImpactScope);
            let dialogue_only =
                task.output == TaskOutput::Dialogue || task.id == "character_dialogue_reflect";
            let parts = if character {
                if has_target || has_impact {
                    full.clone()
                } else {
                    let fields = task.context.iter().find_map(|i| match i {
                        ContextItem::Characters { fields } => Some(fields.as_deref()),
                        _ => None,
                    })?;
                    match fields {
                        None => full.clone(),
                        Some(keys) => entry_parts(project, entry, &EntryShape::Fields(keys)),
                    }
                }
            } else if ((has_target || has_impact)
                && (!dialogue_only || entry.type_id == "relationship"))
                || task.context.contains(&ContextItem::Terms)
                || (entry.type_id == "relationship"
                    && matches!(
                        task.output,
                        TaskOutput::Translations | TaskOutput::ActingNotes
                    ))
                || (has_target && !has_impact && related_to_char)
            {
                full.clone()
            } else {
                return None;
            };
            Some(EntryTask {
                id: task.id.clone(),
                name: task.name.clone(),
                labels: parts.iter().map(|(l, _)| l.clone()).collect(),
                chars: parts.iter().map(|(_, t)| t.chars().count()).sum(),
            })
        })
        .collect();
    Some(EntryContext {
        character,
        parts: parts_of(&full),
        tasks,
    })
}
