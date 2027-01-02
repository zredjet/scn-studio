//! AI 実行履歴の永続化（`.cache/ai-history.json`）と安全な再確認・再採用投影（T6-08、D104）。
//!
//! - `.cache/ai-history.json` は `.gitignore` 対象の派生データであり、最大 100 件・全体 4 MiB でローテーションする。
//! - 単一ペイロードが 256 KiB を超える場合は途中切り詰めを行わず、`payload_omitted: true`（メタ情報のみ）として保存する。
//! - 思考文（`<think>`）・生プロンプト・生 `route` 文字列・生 `unread`・認証情報付き URL・CLI 絶対パスは一切保存しない。

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::assist::ContinuationCandidate;
use super::brainstorm::IdeaCandidate;
use super::client::Usage;
use super::connection::{Connection, Effort, ModelRole, Via};
use super::context::{scene_source, source_hash};
use super::develop::{EntryQuestion, FieldCandidate};
use super::fielddraft::{ConceptDraft, EntriesDraft};
use super::impact::{ImpactFinding, ImpactTargetKind};
use super::plot::{BranchProposal, IdeaSuggestion, PlotAt, PlotCandidate, SkeletonScene};
use super::run::{Finding, FindingSeverity, RunOutcome, is_skeleton};
use super::task::{AiTask, DiffScope, TaskLevel, TaskOutput};
use scn_lang::Span;
use scn_lang::index::{Index, build_index};
use scn_lang::internal::line::{Piece, split_line_id};
use scn_lang::ir::Ir;
use scn_lang::project::Project;
use scn_workspace::cache::{
    CacheRead, CorruptPolicy, cache_gitignore_warning, read_cache_json, remove_cache_file,
    update_cache_json,
};
use scn_workspace::proposal::Proposal;

/// `.cache/` 配下の実行履歴ファイル名。
pub const HISTORY_FILE_NAME: &str = "ai-history.json";
/// 作品フォルダからの相対パス。
pub const HISTORY_FILE: &str = ".cache/ai-history.json";
/// スキーマバージョン。
pub const HISTORY_SCHEMA_VERSION: u32 = 1;
/// 保持件数上限。
pub const MAX_HISTORY_ENTRIES: usize = 100;
/// ファイル全体の最大バイト数（4 MiB）。
pub const MAX_HISTORY_BYTES: usize = 4 * 1024 * 1024;
/// 単一レコードのペイロード上限（256 KiB）。超過時は切り詰めず省略する。
pub const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
/// 指摘行の抜粋保存上限（文字数）。
const MAX_EXCERPT_CHARS: usize = 240;

/// 実行の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryRecordKind {
    Normal,
    Refine,
    FindingFix,
    Compare,
    Batch,
    Auto,
}

/// 検証済みタスクから抽出した厳格な型付き対象情報（生 `route` 文字列を保存しない）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HistoryTarget {
    Scene {
        scene: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lang: Option<String>,
    },
    Plot {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<PlotAt>,
    },
    Entry {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allowed_keys: Option<Vec<String>>,
    },
    Skeleton {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<String>,
    },
    #[default]
    Project,
}

/// 永続化用の指摘（一時的なバイトオフセット `Span` ではなく不変識別子＋ハッシュ／抜粋を保持する。T6-08・T6-10、D104）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredFinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    pub severity: FindingSeverity,
    pub message: String,
    /// 指摘時点の対象行本文（行 ID 除去・トリム・上限付き。表示・後方互換の陳腐化検知に使う）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
    /// 指摘時点の対象行全文のハッシュ（240 文字超過部分の変更も陳腐化検知する）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_hash: Option<String>,
    /// 指摘時点の対象シーン全文のハッシュ（シーン単位指摘の陳腐化検知に使う）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_hash: Option<String>,
    #[serde(default)]
    pub unresolved: bool,
}

/// 現行本文へ再解決した永続化指摘（陳腐化情報付き）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedStoredFinding {
    pub finding: Finding,
    pub stale: bool,
    pub stale_reason: Option<String>,
}

/// 再確認・再採用に必要な構造化ペイロード（思考文・生プロンプト・自由文フォールバックを持たない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HistoryPayload {
    Diff {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<DiffScope>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_scene: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_file: Option<String>,
        proposals: Vec<Proposal>,
    },
    Findings {
        findings: Vec<StoredFinding>,
    },
    Summary {
        summary: String,
    },
    Draft {
        lines: Vec<String>,
    },
    Plot {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<String>,
    },
    PlotCandidates {
        candidates: Vec<PlotCandidate>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<PlotAt>,
    },
    Branches {
        proposals: Vec<BranchProposal>,
    },
    ContinuationCandidates {
        candidates: Vec<ContinuationCandidate>,
    },
    Dialogue {
        text: String,
    },
    FieldCandidates {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry_path: Option<String>,
        candidates: Vec<FieldCandidate>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allowed_keys: Option<Vec<String>>,
    },
    IdeaCandidates {
        candidates: Vec<IdeaCandidate>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<String>,
    },
    EntryQuestions {
        questions: Vec<EntryQuestion>,
    },
    ImpactFindings {
        findings: Vec<ImpactFinding>,
    },
    Skeleton {
        scenes: Vec<SkeletonScene>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<String>,
    },
    Ideas {
        suggestions: Vec<IdeaSuggestion>,
    },
    Concept {
        draft: ConceptDraft,
    },
    Entries {
        draft: EntriesDraft,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only_entry: Option<(String, String)>,
    },
    Translations {
        lang: String,
        scene: String,
        items: Vec<super::production::TranslationProposalItem>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        missing_line_ids: Vec<String>,
    },
    ActingNotes {
        scene: String,
        items: Vec<super::production::ActingNoteProposalItem>,
    },
}

/// 永続化する 1 件の AI 実行履歴レコード。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiHistoryRecord {
    pub id: String,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    pub task_id: String,
    pub task_name: String,
    pub task_level: TaskLevel,
    pub task_output: TaskOutput,
    #[serde(default)]
    pub target: HistoryTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_label: Option<String>,
    pub connection: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<ModelRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    pub kind: HistoryRecordKind,
    pub status: String,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub elapsed_ms: u64,
    #[serde(default)]
    pub repaired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// ペイロードがサイズ上限（256 KiB）を超過したため途中切り詰めせず省略したか。
    #[serde(default)]
    pub payload_omitted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<HistoryPayload>,
}

/// 一覧表示用の軽量メタ情報（`payload` を転送しない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiHistorySummary {
    pub id: String,
    pub at: String,
    pub group_id: Option<String>,
    pub task_id: String,
    pub task_name: String,
    pub task_level: TaskLevel,
    pub task_output: TaskOutput,
    pub target: HistoryTarget,
    pub target_label: Option<String>,
    pub connection: String,
    pub model: String,
    pub role: Option<ModelRole>,
    pub via: Option<Via>,
    pub effort: Option<Effort>,
    pub kind: HistoryRecordKind,
    pub status: String,
    pub usage: Usage,
    pub elapsed_ms: u64,
    pub repaired: bool,
    pub error: Option<String>,
    pub has_payload: bool,
    pub payload_omitted: bool,
}

impl From<&AiHistoryRecord> for AiHistorySummary {
    fn from(r: &AiHistoryRecord) -> Self {
        Self {
            id: r.id.clone(),
            at: r.at.clone(),
            group_id: r.group_id.clone(),
            task_id: r.task_id.clone(),
            task_name: r.task_name.clone(),
            task_level: r.task_level,
            task_output: r.task_output,
            target: r.target.clone(),
            target_label: r.target_label.clone(),
            connection: r.connection.clone(),
            model: r.model.clone(),
            role: r.role,
            via: r.via,
            effort: r.effort,
            kind: r.kind,
            status: r.status.clone(),
            usage: r.usage,
            elapsed_ms: r.elapsed_ms,
            repaired: r.repaired,
            error: r.error.clone(),
            has_payload: r.payload.is_some(),
            payload_omitted: r.payload_omitted,
        }
    }
}

/// 履歴全体の集計統計（キャッシュ効率・トークン消費）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AiHistoryStats {
    pub total_runs: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
}

/// `ai_history_list` の返却形。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AiHistoryList {
    pub entries: Vec<AiHistorySummary>,
    pub stats: AiHistoryStats,
    pub problem: Option<String>,
    pub gitignore_warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AiHistoryFile {
    schema_version: u32,
    entries: Vec<AiHistoryRecord>,
}

impl Default for AiHistoryFile {
    fn default() -> Self {
        Self {
            schema_version: HISTORY_SCHEMA_VERSION,
            entries: Vec::new(),
        }
    }
}

/// 外部クレートなしで現在の UTC タイムスタンプ（ISO-8601 秒精度）を生成する。
pub fn now_utc_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    // Howard Hinnant's civil_from_days algorithm (1970-01-01 = day 0).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// 履歴レコード用の一意 ID を生成する。
pub fn new_history_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("h-{ms:x}-{}-{seq:x}", std::process::id())
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// 構造化出力文字列やエラー文に紛れ込んだ `<think>...</think>` 等の思考ブロックを UTF-8 安全に除去する（T6-08、D104）。
pub fn strip_thinking_blocks(text: &str) -> String {
    const TAGS: &[(&str, &str)] = &[
        ("<think>", "</think>"),
        ("<thinking>", "</thinking>"),
        ("<thought>", "</thought>"),
    ];
    let mut current = text.to_owned();
    for &(open, close) in TAGS {
        loop {
            let bytes = current.as_bytes();
            let open_bytes = open.as_bytes();
            let close_bytes = close.as_bytes();
            let Some(start) = bytes
                .windows(open_bytes.len())
                .position(|w| w.eq_ignore_ascii_case(open_bytes))
            else {
                break;
            };
            let after_open = start + open_bytes.len();
            let end = bytes
                .get(after_open..)
                .and_then(|tail| {
                    tail.windows(close_bytes.len())
                        .position(|w| w.eq_ignore_ascii_case(close_bytes))
                })
                .map_or(bytes.len(), |rel| after_open + rel + close_bytes.len());
            let mut next = String::with_capacity(current.len().saturating_sub(end - start));
            if let Some(head) = current.get(..start) {
                next.push_str(head);
            }
            if let Some(tail) = current.get(end..) {
                next.push_str(tail);
            }
            current = next;
        }
    }
    current.trim().to_owned()
}

fn is_url_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '"' | '\''
                | '('
                | ')'
                | '['
                | ']'
                | '<'
                | '>'
                | ','
                | ';'
                | '、'
                | '。'
                | '）'
                | '」'
                | '』'
        )
}

fn scrub_urls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let bytes = rest.as_bytes();
        let next_pos = bytes.windows(7).enumerate().find_map(|(i, w)| {
            let is_http = w.eq_ignore_ascii_case(b"http://")
                || bytes
                    .get(i..i + 8)
                    .is_some_and(|w8| w8.eq_ignore_ascii_case(b"https://"));
            is_http.then_some(i)
        });
        let Some(pos) = next_pos else {
            out.push_str(rest);
            break;
        };
        let (Some(head), Some(tail)) = (rest.get(..pos), rest.get(pos..)) else {
            out.push_str(rest);
            break;
        };
        out.push_str(head);
        let end = tail.find(is_url_delimiter).unwrap_or(tail.len());
        let token = tail.get(..end).unwrap_or(tail);
        if let Ok(parsed) = url::Url::parse(token) {
            let host = parsed.host_str().unwrap_or("?");
            match parsed.port() {
                Some(port) => out.push_str(&format!("{}://{host}:{port}", parsed.scheme())),
                None => out.push_str(&format!("{}://{host}", parsed.scheme())),
            }
        } else {
            out.push_str("[URL]");
        }
        rest = tail.get(end..).unwrap_or("");
    }
    out
}

fn scrub_abs_paths(input: &str) -> String {
    const UNIX_PREFIXES: &[&str] = &[
        "/Users/",
        "/home/",
        "/var/",
        "/tmp/",
        "/opt/",
        "/usr/",
        "/etc/",
        "/private/",
        "/Applications/",
        "/Library/",
        "/System/",
        "/Volumes/",
    ];
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let unix_hit = UNIX_PREFIXES
            .iter()
            .filter_map(|p| rest.find(p).map(|idx| (idx, false)))
            .min_by_key(|(idx, _)| *idx);
        let win_hit = rest
            .as_bytes()
            .windows(3)
            .enumerate()
            .find_map(|(i, w)| match w {
                [drive, b':', b'\\' | b'/']
                    if drive.is_ascii_alphabetic()
                        && (i == 0
                            || rest
                                .get(..i)
                                .and_then(|s| s.chars().next_back())
                                .is_none_or(|c| !c.is_alphanumeric())) =>
                {
                    Some((i, true))
                }
                _ => None,
            });
        let hit = match (unix_hit, win_hit) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some((pos, is_win)) = hit else {
            out.push_str(rest);
            break;
        };
        let (Some(head), Some(tail)) = (rest.get(..pos), rest.get(pos..)) else {
            out.push_str(rest);
            break;
        };
        out.push_str(head);
        let end = tail
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '"' | '\''
                            | '('
                            | ')'
                            | '['
                            | ']'
                            | '<'
                            | '>'
                            | ','
                            | ';'
                            | '：'
                            | '、'
                            | '。'
                            | '）'
                            | '」'
                            | '』'
                    )
            })
            .unwrap_or(tail.len());
        let path_token = tail.get(..end).unwrap_or(tail);
        let sep = if is_win { ['\\', '/'] } else { ['/', '/'] };
        let base = path_token
            .rsplit(sep)
            .find(|s| !s.is_empty())
            .unwrap_or("cli");
        out.push_str("<path>/");
        out.push_str(base);
        rest = tail.get(end..).unwrap_or("");
    }
    out
}

/// `.cache/` へ永続化するエラー文から思考ブロック・URL 認証情報／クエリ／パス・CLI 絶対パスを除去する（T6-08・T6-10、D104）。
pub fn sanitize_persisted_error(raw: &str) -> String {
    let no_think = strip_thinking_blocks(raw);
    let no_url = scrub_urls(&no_think);
    let no_paths = scrub_abs_paths(&no_url);
    truncate_chars(&no_paths, 600)
}

/// 指定した `(file, span)` の行本文（行 ID 除去・抜粋＋全文ハッシュ）を抜き出す。
fn line_body_and_hash_at_span(
    project: &Project,
    file: &str,
    span: Span,
) -> Option<(String, String)> {
    let source = project.files.iter().find(|f| f.path == file)?;
    let bytes = source.text.as_bytes();
    let start = span.start.min(bytes.len());
    let line_start = source
        .text
        .get(..start)
        .and_then(|s| s.rfind('\n'))
        .map_or(0, |i| i + 1);
    let line_end = source
        .text
        .get(start..)
        .and_then(|s| s.find('\n'))
        .map_or(source.text.len(), |i| start + i);
    let raw = source
        .text
        .get(line_start..line_end)?
        .trim_end_matches('\r');
    let (body_piece, _) = split_line_id(Piece::new(raw, 0));
    let full_trimmed = body_piece.text.trim();
    Some((
        truncate_chars(full_trimmed, MAX_EXCERPT_CHARS),
        source_hash(full_trimmed),
    ))
}

/// `Finding` 群を永続化用の `StoredFinding` へ投影する（対象行の全文ハッシュ・抜粋・シーンハッシュを添えて一時オフセットを落とす）。
pub fn capture_stored_findings(
    project: &Project,
    ir: &Ir,
    findings: &[Finding],
) -> Vec<StoredFinding> {
    findings
        .iter()
        .map(|f| {
            let (excerpt, line_hash) = if f.line.is_some()
                && !f.unresolved
                && let (Some(file), Some(span)) = (f.file.as_deref(), f.span)
            {
                line_body_and_hash_at_span(project, file, span)
                    .map_or((None, None), |(ex, h)| (Some(ex), Some(h)))
            } else {
                (None, None)
            };
            let scene_hash = if !f.unresolved
                && let Some(sc_id) = f.scene.as_deref()
            {
                scene_source(project, ir, sc_id).map(source_hash)
            } else {
                None
            };
            StoredFinding {
                line: f.line.clone(),
                scene: f.scene.clone(),
                severity: f.severity,
                message: truncate_chars(&strip_thinking_blocks(&f.message), 2_000),
                excerpt,
                line_hash,
                scene_hash,
                unresolved: f.unresolved,
            }
        })
        .collect()
}

/// 永続化済み `StoredFinding` 群を最新の作品解析結果へ再解決し、変更・移動・重複・欠落を陳腐化として検知する。
pub fn resolve_stored_findings(
    project: &Project,
    ir: &Ir,
    stored: &[StoredFinding],
) -> Vec<ResolvedStoredFinding> {
    let index = build_index(project, ir);
    resolve_stored_findings_with_index(project, ir, &index, stored)
}

/// 事前構築済み `Index` を使って永続化済み `StoredFinding` 群を再解決する（バッチ集約の O(N) 化用）。
pub fn resolve_stored_findings_with_index(
    project: &Project,
    ir: &Ir,
    index: &Index,
    stored: &[StoredFinding],
) -> Vec<ResolvedStoredFinding> {
    stored
        .iter()
        .map(|s| {
            if s.unresolved {
                return ResolvedStoredFinding {
                    finding: Finding {
                        line: s.line.clone(),
                        scene: s.scene.clone(),
                        severity: s.severity,
                        message: s.message.clone(),
                        file: None,
                        span: None,
                        unresolved: true,
                    },
                    stale: true,
                    stale_reason: Some("実行時点で本文に該当行が見つかりませんでした".to_owned()),
                };
            }
            if let Some(line_id) = s.line.as_deref() {
                let hits: Vec<_> = index.line_ids.iter().filter(|l| l.id == line_id).collect();
                if hits.is_empty() {
                    return ResolvedStoredFinding {
                        finding: Finding {
                            line: s.line.clone(),
                            scene: s.scene.clone(),
                            severity: s.severity,
                            message: s.message.clone(),
                            file: None,
                            span: None,
                            unresolved: true,
                        },
                        stale: true,
                        stale_reason: Some(format!("行 ^{line_id} は現在の本文に見つかりません")),
                    };
                }
                if hits.len() > 1 {
                    return ResolvedStoredFinding {
                        finding: Finding {
                            line: s.line.clone(),
                            scene: s.scene.clone(),
                            severity: s.severity,
                            message: s.message.clone(),
                            file: None,
                            span: None,
                            unresolved: true,
                        },
                        stale: true,
                        stale_reason: Some(format!(
                            "行 ^{line_id} が重複しているため特定できません"
                        )),
                    };
                }
                if let Some(hit) = hits.first() {
                    if let Some(expected_scene) = s.scene.as_deref()
                        && hit.location.scene != expected_scene
                    {
                        return ResolvedStoredFinding {
                            finding: Finding {
                                line: s.line.clone(),
                                scene: s.scene.clone(),
                                severity: s.severity,
                                message: s.message.clone(),
                                file: None,
                                span: None,
                                unresolved: true,
                            },
                            stale: true,
                            stale_reason: Some(format!(
                                "行 ^{line_id} が別のシーン（{}）へ移動しています",
                                hit.location.scene
                            )),
                        };
                    }
                    let current =
                        line_body_and_hash_at_span(project, &hit.location.file, hit.location.span);
                    let changed = match (s.line_hash.as_deref(), current.as_ref()) {
                        (Some(old_hash), Some((_, cur_hash))) => old_hash != cur_hash,
                        _ => s
                            .excerpt
                            .as_deref()
                            .zip(current.as_ref().map(|(ex, _)| ex.as_str()))
                            .is_some_and(|(old, cur)| old != cur),
                    };
                    return ResolvedStoredFinding {
                        finding: Finding {
                            line: Some(line_id.to_owned()),
                            scene: Some(hit.location.scene.clone()),
                            severity: s.severity,
                            message: s.message.clone(),
                            file: Some(hit.location.file.clone()),
                            span: Some(hit.location.span),
                            unresolved: false,
                        },
                        stale: changed,
                        stale_reason: changed
                            .then(|| "対象行の本文が点検後に変更されています".to_owned()),
                    };
                }
            }
            if let Some(scene_id) = s.scene.as_deref() {
                if let Some(sc) = ir.scenes.iter().find(|sc| sc.id == scene_id) {
                    let current_scene_hash = scene_source(project, ir, scene_id).map(source_hash);
                    let changed = s
                        .scene_hash
                        .as_deref()
                        .zip(current_scene_hash.as_deref())
                        .is_some_and(|(old, cur)| old != cur);
                    return ResolvedStoredFinding {
                        finding: Finding {
                            line: None,
                            scene: Some(sc.id.clone()),
                            severity: s.severity,
                            message: s.message.clone(),
                            file: Some(sc.file.clone()),
                            span: Some(sc.span),
                            unresolved: false,
                        },
                        stale: changed,
                        stale_reason: changed
                            .then(|| "対象シーンの本文が点検後に変更されています".to_owned()),
                    };
                }
                return ResolvedStoredFinding {
                    finding: Finding {
                        line: None,
                        scene: Some(scene_id.to_owned()),
                        severity: s.severity,
                        message: s.message.clone(),
                        file: None,
                        span: None,
                        unresolved: true,
                    },
                    stale: true,
                    stale_reason: Some(format!("シーン {scene_id} は現在の作品に見つかりません")),
                };
            }
            ResolvedStoredFinding {
                finding: Finding {
                    line: None,
                    scene: None,
                    severity: s.severity,
                    message: s.message.clone(),
                    file: None,
                    span: None,
                    unresolved: false,
                },
                stale: false,
                stale_reason: None,
            }
        })
        .collect()
}

/// 履歴から読み出した `ImpactFinding` 群の本文位置（`file`・`span`）を現在の作品状態へ再解決する。
pub fn re_resolve_impact_findings(project: &Project, ir: &Ir, findings: &mut [ImpactFinding]) {
    let index = build_index(project, ir);
    for f in findings {
        f.span = None;
        if f.unresolved {
            continue;
        }
        if let Some(line_id) = f.line.as_deref() {
            let hits: Vec<_> = index.line_ids.iter().filter(|l| l.id == line_id).collect();
            if hits.len() == 1
                && let Some(hit) = hits.first()
                && f.target_id
                    .as_deref()
                    .is_none_or(|sc| sc == hit.location.scene)
            {
                f.file = Some(hit.location.file.clone());
                f.span = Some(hit.location.span);
            } else {
                f.file = None;
                f.unresolved = true;
            }
            continue;
        }
        if f.target_kind == ImpactTargetKind::Scene
            && let Some(sc_id) = f.target_id.as_deref()
        {
            if let Some(sc) = ir.scenes.iter().find(|s| s.id == sc_id) {
                f.file = Some(sc.file.clone());
                f.span = Some(sc.span);
            } else {
                f.file = None;
                f.unresolved = true;
            }
        }
    }
}

/// 検証済み `AiTask` と解析済み `Ir` から安全な型付き `HistoryTarget` を抽出する（生 `route` を一切読まない）。
pub fn extract_history_target(
    task: &AiTask,
    ir: &Ir,
    scene: Option<&str>,
) -> (HistoryTarget, Option<String>) {
    if let Some(entry) = &task.target_entry {
        let label = entry.path.clone();
        return (
            HistoryTarget::Entry {
                path: entry.path.clone(),
                allowed_keys: task.target_keys.clone(),
            },
            Some(label),
        );
    }
    if is_skeleton(task) {
        let route = task.target_route.clone().flatten();
        let label = route
            .as_deref()
            .map_or_else(|| "共通ルート".to_owned(), |r| format!("ルート：{r}"));
        return (HistoryTarget::Skeleton { route }, Some(label));
    }
    if matches!(
        task.output,
        TaskOutput::Plot | TaskOutput::PlotCandidates | TaskOutput::IdeaCandidates
    ) && (task.target_route.is_some() || task.target_at.is_some())
    {
        let route = task.target_route.clone().flatten();
        let label = route.as_deref().map(|r| format!("ルート：{r}"));
        return (
            HistoryTarget::Plot {
                route,
                at: task.target_at.clone(),
            },
            label,
        );
    }
    let effective_scene = task.target_scene.as_deref().or(scene);
    if let Some(sc_id) = effective_scene {
        let sc = ir.scenes.iter().find(|s| s.id == sc_id);
        let base_label =
            sc.map_or_else(|| sc_id.to_owned(), |s| format!("{}（{}）", s.title, s.id));
        let label = match task.target_lang.as_deref() {
            Some(lang) if !lang.is_empty() => format!("{base_label} [{lang}]"),
            _ => base_label,
        };
        return (
            HistoryTarget::Scene {
                scene: sc_id.to_owned(),
                file: sc.map(|s| s.file.clone()),
                lang: task.target_lang.clone(),
            },
            Some(label),
        );
    }
    if let Some(route_opt) = &task.target_route {
        let label = route_opt
            .as_deref()
            .map_or_else(|| "共通ルート".to_owned(), |r| format!("ルート：{r}"));
        return (
            HistoryTarget::Plot {
                route: route_opt.clone(),
                at: None,
            },
            Some(label),
        );
    }
    (HistoryTarget::Project, None)
}

fn summarize_outcome_status(task: &AiTask, outcome: &RunOutcome) -> String {
    if is_skeleton(task) {
        return if outcome.skeleton.is_empty() {
            "骨格なし".to_owned()
        } else {
            format!("骨格 {}シーン", outcome.skeleton.len())
        };
    }
    match task.output {
        TaskOutput::Findings => {
            if outcome.findings.is_empty() && !outcome.unread.is_empty() {
                "読めません".to_owned()
            } else if outcome.findings.is_empty() {
                "指摘なし".to_owned()
            } else {
                format!("指摘 {}件", outcome.findings.len())
            }
        }
        TaskOutput::Summary => {
            if outcome.summary.is_some() {
                "要約あり".to_owned()
            } else {
                "要約なし".to_owned()
            }
        }
        TaskOutput::Diff => {
            if outcome.proposals.is_empty() && !outcome.unread.is_empty() {
                "読めません".to_owned()
            } else if outcome.proposals.is_empty() {
                "提案なし".to_owned()
            } else {
                format!("提案 {}件", outcome.proposals.len())
            }
        }
        TaskOutput::Proposals => {
            if outcome.branches.is_empty() {
                "分岐案なし".to_owned()
            } else {
                format!("分岐案 {}件", outcome.branches.len())
            }
        }
        TaskOutput::Draft => {
            if outcome.draft.is_empty() {
                "下書きなし".to_owned()
            } else {
                format!("下書き {}行", outcome.draft.len())
            }
        }
        TaskOutput::Ideas => format!("分類案 {}件", outcome.ideas.len()),
        TaskOutput::IdeaCandidates => format!("アイデア案 {}件", outcome.idea_candidates.len()),
        TaskOutput::Concept => {
            if outcome.concept.is_some() {
                "企画書案あり".to_owned()
            } else {
                "企画書案なし".to_owned()
            }
        }
        TaskOutput::Entries => {
            let n = outcome.entries.as_ref().map_or(0, |e| e.entries.len());
            if n == 0 {
                "設定案なし".to_owned()
            } else {
                format!("設定案 {n}件")
            }
        }
        TaskOutput::Plot => {
            if outcome.plot.is_some() {
                "あらすじ案あり".to_owned()
            } else {
                "あらすじ案なし".to_owned()
            }
        }
        TaskOutput::PlotCandidates => format!("カード案 {}件", outcome.plot_candidates.len()),
        TaskOutput::FieldCandidates => format!("項目案 {}件", outcome.field_candidates.len()),
        TaskOutput::EntryQuestions => format!("問い返し {}件", outcome.entry_questions.len()),
        TaskOutput::Dialogue => {
            if outcome.dialogue.is_some() {
                "掛け合いあり".to_owned()
            } else {
                "掛け合いなし".to_owned()
            }
        }
        TaskOutput::ImpactFindings => format!("影響指摘 {}件", outcome.impact_findings.len()),
        TaskOutput::ContinuationCandidates => {
            format!("続きの案 {}件", outcome.continuation_candidates.len())
        }
        TaskOutput::Translations => {
            if outcome.translations.is_empty() && !outcome.unread.is_empty() {
                "翻訳を読めません".to_owned()
            } else if outcome.translations.is_empty() {
                "翻訳案なし".to_owned()
            } else if !outcome.missing_line_ids.is_empty() {
                format!(
                    "翻訳 {}件（未出力 {}件）",
                    outcome.translations.len(),
                    outcome.missing_line_ids.len()
                )
            } else {
                format!("翻訳 {}件", outcome.translations.len())
            }
        }
        TaskOutput::ActingNotes => {
            if outcome.acting_notes.is_empty() && !outcome.unread.is_empty() {
                "演技メモを読めません".to_owned()
            } else if outcome.acting_notes.is_empty() {
                "演技メモなし".to_owned()
            } else {
                format!("演技メモ {}件", outcome.acting_notes.len())
            }
        }
    }
}

fn project_payload(
    project: &Project,
    ir: &Ir,
    task: &AiTask,
    outcome: &RunOutcome,
    target: &HistoryTarget,
) -> Option<HistoryPayload> {
    if is_skeleton(task) {
        if outcome.skeleton.is_empty() {
            return None;
        }
        let route = match target {
            HistoryTarget::Skeleton { route } => route.clone(),
            _ => task.target_route.clone().flatten(),
        };
        return Some(HistoryPayload::Skeleton {
            scenes: outcome.skeleton.clone(),
            route,
        });
    }
    match task.output {
        TaskOutput::Diff => {
            if outcome.proposals.is_empty() {
                return None;
            }
            let target_scene = task.target_scene.clone().or_else(|| outcome.scene.clone());
            let target_file = target_scene
                .as_deref()
                .and_then(|sc| ir.scenes.iter().find(|s| s.id == sc))
                .map(|s| s.file.clone());
            Some(HistoryPayload::Diff {
                scope: task.diff_scope.clone(),
                target_scene,
                target_file,
                proposals: outcome.proposals.clone(),
            })
        }
        TaskOutput::Findings => Some(HistoryPayload::Findings {
            findings: capture_stored_findings(project, ir, &outcome.findings),
        }),
        TaskOutput::Summary => outcome.summary.as_ref().map(|s| HistoryPayload::Summary {
            summary: strip_thinking_blocks(s),
        }),
        TaskOutput::Draft => (!outcome.draft.is_empty()).then(|| HistoryPayload::Draft {
            lines: outcome.draft.clone(),
        }),
        TaskOutput::Plot => outcome.plot.as_ref().map(|text| HistoryPayload::Plot {
            text: strip_thinking_blocks(text),
            route: task.target_route.clone().flatten(),
        }),
        TaskOutput::PlotCandidates => {
            (!outcome.plot_candidates.is_empty()).then(|| HistoryPayload::PlotCandidates {
                candidates: outcome.plot_candidates.clone(),
                route: task.target_route.clone().flatten(),
                at: task.target_at.clone(),
            })
        }
        TaskOutput::Proposals => (!outcome.branches.is_empty()).then(|| HistoryPayload::Branches {
            proposals: outcome.branches.clone(),
        }),
        TaskOutput::ContinuationCandidates => {
            (!outcome.continuation_candidates.is_empty()).then(|| {
                HistoryPayload::ContinuationCandidates {
                    candidates: outcome.continuation_candidates.clone(),
                }
            })
        }
        TaskOutput::Dialogue => outcome
            .dialogue
            .as_ref()
            .map(|text| HistoryPayload::Dialogue { text: text.clone() }),
        TaskOutput::FieldCandidates => {
            (!outcome.field_candidates.is_empty()).then(|| HistoryPayload::FieldCandidates {
                entry_path: task.target_entry.as_ref().map(|e| e.path.clone()),
                candidates: outcome.field_candidates.clone(),
                allowed_keys: task.target_keys.clone(),
            })
        }
        TaskOutput::IdeaCandidates => {
            (!outcome.idea_candidates.is_empty()).then(|| HistoryPayload::IdeaCandidates {
                candidates: outcome.idea_candidates.clone(),
                route: task.target_route.clone().flatten(),
            })
        }
        TaskOutput::EntryQuestions => {
            (!outcome.entry_questions.is_empty()).then(|| HistoryPayload::EntryQuestions {
                questions: outcome.entry_questions.clone(),
            })
        }
        TaskOutput::ImpactFindings => {
            (!outcome.impact_findings.is_empty()).then(|| HistoryPayload::ImpactFindings {
                findings: outcome
                    .impact_findings
                    .iter()
                    .map(|f| {
                        let mut item = f.clone();
                        item.span = None;
                        item.message = strip_thinking_blocks(&item.message);
                        item.suggestion = item.suggestion.as_deref().map(strip_thinking_blocks);
                        item
                    })
                    .collect(),
            })
        }
        TaskOutput::Ideas => (!outcome.ideas.is_empty()).then(|| HistoryPayload::Ideas {
            suggestions: outcome.ideas.clone(),
        }),
        TaskOutput::Concept => outcome
            .concept
            .as_ref()
            .map(|draft| HistoryPayload::Concept {
                draft: draft.clone(),
            }),
        TaskOutput::Entries => outcome
            .entries
            .as_ref()
            .map(|draft| HistoryPayload::Entries {
                draft: draft.clone(),
                only_entry: task.filter_entry_target.clone(),
            }),
        TaskOutput::Translations => {
            if outcome.translations.is_empty() {
                return None;
            }
            let lang = task.target_lang.clone()?;
            let scene = task
                .target_scene
                .clone()
                .or_else(|| outcome.scene.clone())?;
            let items = outcome
                .translations
                .iter()
                .map(|it| {
                    let mut c = it.clone();
                    c.text = strip_thinking_blocks(&c.text);
                    c.note = c
                        .note
                        .as_deref()
                        .map(strip_thinking_blocks)
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty());
                    c
                })
                .collect();
            Some(HistoryPayload::Translations {
                lang,
                scene,
                items,
                missing_line_ids: outcome.missing_line_ids.clone(),
            })
        }
        TaskOutput::ActingNotes => {
            if outcome.acting_notes.is_empty() {
                return None;
            }
            let scene = task
                .target_scene
                .clone()
                .or_else(|| outcome.scene.clone())?;
            let items = outcome
                .acting_notes
                .iter()
                .map(|it| {
                    let mut c = it.clone();
                    c.emotion = c
                        .emotion
                        .as_deref()
                        .map(strip_thinking_blocks)
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty());
                    c.tempo = c
                        .tempo
                        .as_deref()
                        .map(strip_thinking_blocks)
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty());
                    c.note = strip_thinking_blocks(&c.note).trim().to_owned();
                    c.formatted = scn_lang::comments::format_acting_note(
                        c.emotion.as_deref(),
                        c.tempo.as_deref(),
                        &c.note,
                    );
                    c
                })
                .collect();
            Some(HistoryPayload::ActingNotes { scene, items })
        }
    }
}

/// 実行結果から安全な永続化履歴レコードを組み立てる（256 KiB 超ペイロードは途中切り詰めせず省略）。
#[allow(clippy::too_many_arguments)]
pub fn build_history_record(
    project: &Project,
    ir: &Ir,
    task: &AiTask,
    conn: &Connection,
    role: Option<ModelRole>,
    kind: HistoryRecordKind,
    group_id: Option<String>,
    outcome: &RunOutcome,
    elapsed_ms: u64,
) -> AiHistoryRecord {
    let (target, target_label) = extract_history_target(task, ir, outcome.scene.as_deref());
    let raw_payload = project_payload(project, ir, task, outcome, &target);
    let (payload, payload_omitted) = match raw_payload {
        Some(p) => match serde_json::to_vec(&p) {
            Ok(bytes) if bytes.len() <= MAX_PAYLOAD_BYTES => (Some(p), false),
            _ => (None, true),
        },
        None => (None, false),
    };
    let empty_required_translation_err = if task.output == TaskOutput::Translations
        && outcome.translations.is_empty()
        && task
            .production_context
            .as_ref()
            .is_some_and(|ctx| !ctx.target_lines.is_empty())
    {
        Some(sanitize_persisted_error(
            outcome
                .unread
                .first()
                .map(String::as_str)
                .unwrap_or("有効な翻訳結果を 1 行も読み取れませんでした"),
        ))
    } else {
        None
    };
    AiHistoryRecord {
        id: new_history_id(),
        at: now_utc_iso(),
        group_id,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        task_level: task.level,
        task_output: task.output,
        target,
        target_label,
        connection: conn.name.clone(),
        model: conn.model_label().to_owned(),
        role,
        via: Some(conn.via),
        effort: conn.effort,
        kind,
        status: summarize_outcome_status(task, outcome),
        usage: outcome.completion.usage,
        elapsed_ms,
        repaired: outcome.repaired,
        error: empty_required_translation_err,
        payload_omitted,
        payload,
    }
}

/// 失敗した実行（非キャンセル）のメタ記録を組み立てる（破損生出力や生プロンプトは含めない）。
#[allow(clippy::too_many_arguments)]
pub fn build_error_history_record(
    ir: &Ir,
    task: &AiTask,
    conn: &Connection,
    role: Option<ModelRole>,
    kind: HistoryRecordKind,
    group_id: Option<String>,
    scene: Option<&str>,
    usage: Usage,
    elapsed_ms: u64,
    error: &str,
) -> AiHistoryRecord {
    let (target, target_label) = extract_history_target(task, ir, scene);
    AiHistoryRecord {
        id: new_history_id(),
        at: now_utc_iso(),
        group_id,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        task_level: task.level,
        task_output: task.output,
        target,
        target_label,
        connection: conn.name.clone(),
        model: conn.model_label().to_owned(),
        role,
        via: Some(conn.via),
        effort: conn.effort,
        kind,
        status: "失敗".to_owned(),
        usage,
        elapsed_ms,
        repaired: false,
        error: Some(sanitize_persisted_error(error)),
        payload_omitted: false,
        payload: None,
    }
}

fn validate_schema_version(file: &AiHistoryFile) -> Result<(), String> {
    if file.schema_version != HISTORY_SCHEMA_VERSION {
        return Err(format!(
            "{HISTORY_FILE} は対応していないバージョン（v{}）のため読み書きできません（履歴を消去するかアプリを更新します）",
            file.schema_version
        ));
    }
    Ok(())
}

/// 履歴レコードを先頭へ追加し、100 件・4 MiB 上限で古い順にローテーションして原子的保存する。
/// 壊れたファイル・未知の将来スキーマバージョンは上書きせず fail-closed でエラーを返す。
pub fn append_history_record(root: &Path, mut record: AiHistoryRecord) -> Result<String, String> {
    record.target_label = record
        .target_label
        .as_deref()
        .map(|s| truncate_chars(&strip_thinking_blocks(s), 240));
    record.status = truncate_chars(&record.status, 120);
    record.connection = truncate_chars(&record.connection, 120);
    record.model = truncate_chars(&record.model, 240);
    record.error = record.error.as_deref().map(sanitize_persisted_error);
    if let Some(p) = &record.payload {
        let too_large = serde_json::to_vec_pretty(p).map_or(true, |b| b.len() > MAX_PAYLOAD_BYTES);
        if too_large {
            record.payload = None;
            record.payload_omitted = true;
        }
    }
    let id = record.id.clone();
    update_cache_json::<AiHistoryFile, ()>(
        root,
        HISTORY_FILE_NAME,
        CorruptPolicy::FailClosed,
        |file| {
            validate_schema_version(file)?;
            file.schema_version = HISTORY_SCHEMA_VERSION;
            file.entries.insert(0, record);
            if file.entries.len() > MAX_HISTORY_ENTRIES {
                file.entries.truncate(MAX_HISTORY_ENTRIES);
            }
            // 実際にディスクへ書く pretty-printed JSON（末尾改行込み）が 4 MiB を超える間、古い順に削る。
            let serialized_bytes = |f: &AiHistoryFile| {
                serde_json::to_vec_pretty(f).map_or(usize::MAX, |b| b.len() + 1)
            };
            while file.entries.len() > 1 && serialized_bytes(file) > MAX_HISTORY_BYTES {
                file.entries.pop();
            }
            if serialized_bytes(file) > MAX_HISTORY_BYTES
                && let Some(only) = file.entries.first_mut()
                && only.payload.is_some()
            {
                only.payload = None;
                only.payload_omitted = true;
            }
            Ok((true, ()))
        },
    )?;
    Ok(id)
}

/// 履歴の軽量メタ一覧と集計統計を読む（`payload` を含めない）。
pub fn read_history_list(root: &Path) -> AiHistoryList {
    let gitignore_warning = cache_gitignore_warning(root, HISTORY_FILE_NAME);
    match read_cache_json::<AiHistoryFile>(root, HISTORY_FILE_NAME) {
        CacheRead::Missing => AiHistoryList {
            entries: Vec::new(),
            stats: AiHistoryStats::default(),
            problem: None,
            gitignore_warning,
        },
        CacheRead::Ok(file) => {
            if let Err(problem) = validate_schema_version(&file) {
                return AiHistoryList {
                    entries: Vec::new(),
                    stats: AiHistoryStats::default(),
                    problem: Some(problem),
                    gitignore_warning,
                };
            }
            let mut stats = AiHistoryStats {
                total_runs: file.entries.len(),
                ..AiHistoryStats::default()
            };
            for r in &file.entries {
                stats.input_tokens = stats.input_tokens.saturating_add(r.usage.input_tokens);
                stats.output_tokens = stats.output_tokens.saturating_add(r.usage.output_tokens);
                stats.cached_input_tokens = stats
                    .cached_input_tokens
                    .saturating_add(r.usage.cached_input_tokens);
                stats.cache_creation_input_tokens = stats
                    .cache_creation_input_tokens
                    .saturating_add(r.usage.cache_creation_input_tokens);
            }
            let entries = file.entries.iter().map(AiHistorySummary::from).collect();
            AiHistoryList {
                entries,
                stats,
                problem: None,
                gitignore_warning,
            }
        }
        CacheRead::Corrupt(msg) | CacheRead::Error(msg) => AiHistoryList {
            entries: Vec::new(),
            stats: AiHistoryStats::default(),
            problem: Some(msg),
            gitignore_warning,
        },
    }
}

/// 指定 ID の履歴レコード（構造化ペイロード含む）をオンデマンドで 1 件読み込む。
pub fn read_history_entry(root: &Path, id: &str) -> Result<Option<AiHistoryRecord>, String> {
    match read_cache_json::<AiHistoryFile>(root, HISTORY_FILE_NAME) {
        CacheRead::Missing => Ok(None),
        CacheRead::Ok(file) => {
            validate_schema_version(&file)?;
            Ok(file.entries.into_iter().find(|r| r.id == id))
        }
        CacheRead::Corrupt(msg) | CacheRead::Error(msg) => Err(msg),
    }
}

/// 指定 ID の履歴レコードを 1 件削除する。
pub fn delete_history_entry(root: &Path, id: &str) -> Result<bool, String> {
    update_cache_json::<AiHistoryFile, bool>(
        root,
        HISTORY_FILE_NAME,
        CorruptPolicy::FailClosed,
        |file| {
            validate_schema_version(file)?;
            let before = file.entries.len();
            file.entries.retain(|r| r.id != id);
            let removed = file.entries.len() != before;
            Ok((removed, removed))
        },
    )
}

/// 実行履歴ファイル（破損ファイル含む）を安全に消去する（シンボリックリンクは拒否）。
pub fn clear_history(root: &Path) -> Result<(), String> {
    remove_cache_file(root, HISTORY_FILE_NAME)
}
