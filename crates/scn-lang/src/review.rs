//! 既読（Reviewed）状態管理・未読AI生成ゲート・要約変更の波及コスト算出・無変化シーン検出（Phase 7 Wave 2、T7-02・T7-03、D106）。
//!
//! - 既読記録はテキスト正本原則に従い `ai/review.jsonl`（追記専用 JSONL）に保存する。
//! - 既読状態はスクロールから推定せず、人の明示操作でのみ記録する。
//! - 行IDと「行IDを除いた本文ハッシュ」の組で管理し、本文が変わると自動で未読に戻る。
//! - 出自（`ai/provenance.jsonl`）とは独立して評価する（人執筆・`ai-edited` は既読扱い、`ai` 出自の行のみハッシュ一致で既読判定）。

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::assist::display_chars;
use crate::bible::{FORESHADOW_TYPE, scalar_text};
use crate::diag::Span;
use crate::ir::{Ir, IrScene, Op};
use crate::project::{Project, ProjectError, write_source};
use crate::provenance::{AI, PROVENANCE_FILE, Provenance, production_value_hash};

/// 既読記録の置き場所（Git 管理可能なテキスト JSONL）。
pub const REVIEW_FILE: &str = "ai/review.jsonl";
const REVIEW_LOCK_FILE: &str = "ai/.review.lock";

/// 既定の未読 AI 生成ゲートしきい値（シーン数・文字数）。
pub const DEFAULT_UNREAD_SCENE_LIMIT: usize = 3;
pub const DEFAULT_UNREAD_CHAR_LIMIT: usize = 4_000;

/// 既読記録の 1 行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRecord {
    /// 行ID（`^` を除く）。
    pub line: String,
    /// 行IDと整形用字下げを除いた行内容の 128-bit ハッシュ。
    pub content_hash: String,
    /// `true`＝既読として確認済み、`false`＝明示的に未読へ戻した。
    pub reviewed: bool,
    /// 記録時刻（ISO 8601 UTC）。
    #[serde(default)]
    pub at: String,
}

/// 読み込んだ既読記録。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReviewLog {
    pub records: Vec<ReviewRecord>,
    /// 読めなかった行（1 から数えた行番号と理由）。
    pub problems: Vec<(usize, String)>,
}

impl ReviewLog {
    /// 行IDごとの最新記録（後ろの行が勝つ）。
    pub fn latest(&self) -> BTreeMap<&str, &ReviewRecord> {
        let mut out = BTreeMap::new();
        for rec in &self.records {
            if !rec.line.is_empty() {
                out.insert(rec.line.as_str(), rec);
            }
        }
        out
    }
}

/// 正規の行ID形式（`[0-9a-z]{4,12}`）か。
fn is_valid_line_id(id: &str) -> bool {
    (4..=12).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// 行テキストから比較・ハッシュ用の正規化文字列を作る（行ごとの半角空白・タブと、最終行のパーサ認識 ` ^id` のみを除く）。
pub fn comparable_line_text(raw: &str, line_id: Option<&str>) -> String {
    let lines: Vec<&str> = raw.lines().collect();
    let last_idx = lines.len().saturating_sub(1);
    let suffix = line_id.map(|id| format!("^{id}"));
    lines
        .into_iter()
        .enumerate()
        .map(|(idx, line)| {
            let trimmed = line.trim_matches([' ', '\t', '\r']);
            let without_id = if idx == last_idx
                && let Some(suf) = suffix.as_deref()
                && let Some(before) = trimmed.strip_suffix(suf)
                && before.ends_with([' ', '\t'])
            {
                before
            } else {
                trimmed
            };
            without_id.trim_end_matches([' ', '\t'])
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 行IDを除いた本文内容のハッシュを計算する。
pub fn line_content_hash(raw: &str, line_id: Option<&str>) -> String {
    production_value_hash(&comparable_line_text(raw, line_id))
}

/// `ai/review.jsonl` を読む（無ければ空）。作品フォルダ外・シンボリックリンクは拒否する。
pub fn read_review_log(root: &Path) -> Result<ReviewLog, ProjectError> {
    let path = crate::comments::ensure_no_symlink_components(root, REVIEW_FILE)?;
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(ReviewLog::default()),
        Err(source) => return Err(ProjectError::Io { path, source }),
    };
    Ok(parse_review_log(&text))
}

/// 既読記録テキストをパースする。
pub fn parse_review_log(text: &str) -> ReviewLog {
    let mut out = ReviewLog::default();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<ReviewRecord>(trimmed) {
            Ok(rec) if is_valid_line_id(&rec.line) && !rec.content_hash.is_empty() => {
                out.records.push(rec);
            }
            Ok(_) => out.problems.push((
                idx + 1,
                "line（行ID）と content_hash の両方が必要です".to_owned(),
            )),
            Err(e) => out.problems.push((idx + 1, e.to_string())),
        }
    }
    out
}

struct ReviewLock {
    path: PathBuf,
}

impl Drop for ReviewLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn acquire_review_lock(root: &Path) -> Result<ReviewLock, ProjectError> {
    let lock_path = crate::comments::ensure_no_symlink_parents(root, REVIEW_LOCK_FILE)?;
    if let Some(dir) = lock_path.parent() {
        crate::project::ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    let lock_path = crate::comments::ensure_no_symlink_parents(root, REVIEW_LOCK_FILE)?;
    crate::comments::create_lock_file(
        &lock_path,
        "既読記録（ai/review.jsonl）への同時書き込みロック待ちがタイムアウトしました",
    )?;
    Ok(ReviewLock { path: lock_path })
}

/// 既読記録を `ai/review.jsonl` へロック保護付きで追記する。
pub fn append_review_records(root: &Path, records: &[ReviewRecord]) -> Result<(), ProjectError> {
    if records.is_empty() {
        return Ok(());
    }
    for rec in records {
        if !is_valid_line_id(&rec.line) || rec.content_hash.is_empty() {
            return Err(ProjectError::Refused(format!(
                "既読記録の形式が正しくありません：{}",
                rec.line
            )));
        }
    }
    let _lock = acquire_review_lock(root)?;
    let path = crate::comments::ensure_no_symlink_components(root, REVIEW_FILE)?;
    let current = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(source) => return Err(ProjectError::Io { path, source }),
    };
    let nl = if current.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut text = current;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push_str(nl);
    }
    for rec in records {
        let serialized =
            serde_json::to_string(rec).map_err(|e| ProjectError::Refused(e.to_string()))?;
        text.push_str(&serialized);
        text.push_str(nl);
    }
    if let Some(dir) = path.parent() {
        crate::project::ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    crate::comments::ensure_no_symlink_components(root, REVIEW_FILE)?;
    write_source(root, REVIEW_FILE, &text)
}

// ---- シーン・作品全体の既読状態サマリーと未読ゲート ----

/// シーン単位の既読種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SceneReviewKind {
    Stub,
    Reviewed,
    PartialUnread,
    UnreadAi,
}

/// 1 シーンの既読集計。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct SceneReviewStatus {
    pub scene_id: String,
    pub title: String,
    pub file: String,
    pub route: Option<String>,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub total_chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub reviewed_chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub unread_ai_chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub unread_ai_lines: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub reviewed_ai_lines: usize,
    pub has_unassigned_ai_lines: bool,
    pub ai_line_ids: Vec<String>,
    pub unread_line_ids: Vec<String>,
    pub kind: SceneReviewKind,
}

/// 未読 AI 生成ゲートの状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct UnreadGateStatus {
    pub blocked: bool,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub unread_scenes: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub unread_chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub scene_limit: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub char_limit: usize,
    pub first_unread_scene: Option<String>,
    pub message: Option<String>,
}

/// 作品全体の既読サマリー。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct ReviewSummary {
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub total_chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub reviewed_chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub unread_ai_chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub unread_ai_lines: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub unread_ai_scenes: usize,
    pub unread_line_ids: Vec<String>,
    pub reviewed_line_ids: Vec<String>,
    pub scenes: Vec<SceneReviewStatus>,
    pub gate: UnreadGateStatus,
    pub problems: Vec<String>,
}

/// IR 命令列から評価対象の行単位（スパン・行ID・表示文字数）を文書順に抽出する。
struct LineUnit {
    span: Span,
    line_id: Option<String>,
    chars: usize,
}

fn collect_line_units(ops: &[Op], out: &mut Vec<LineUnit>) {
    for op in ops {
        match op {
            Op::Say {
                span,
                line_id,
                text,
                ..
            }
            | Op::Narrate {
                span,
                line_id,
                text,
            } => {
                out.push(LineUnit {
                    span: *span,
                    line_id: line_id.clone(),
                    chars: display_chars(text),
                });
            }
            Op::Choice {
                span,
                line_id,
                prompt,
                options,
            } => {
                let prompt_chars = prompt.as_deref().map_or(0, display_chars);
                if prompt_chars > 0 || line_id.is_some() {
                    out.push(LineUnit {
                        span: *span,
                        line_id: line_id.clone(),
                        chars: prompt_chars,
                    });
                }
                for opt in options {
                    out.push(LineUnit {
                        span: opt.span,
                        line_id: opt.line_id.clone(),
                        chars: display_chars(&opt.text),
                    });
                    collect_line_units(&opt.body, out);
                }
            }
            Op::If {
                branches,
                else_body,
                ..
            } => {
                for b in branches {
                    collect_line_units(&b.body, out);
                }
                if let Some(body) = else_body {
                    collect_line_units(body, out);
                }
            }
            _ => {}
        }
    }
}

fn file_text<'a>(project: &'a Project, path: &str) -> &'a str {
    project
        .files
        .iter()
        .find(|f| f.path == path)
        .map_or("", |f| f.text.as_str())
}

/// 行IDが出自・シーン状態から見て AI 由来（明示的既読確認の対象）か判定する。
/// `provenance.jsonl` に `origin == "ai"` がある行に加え、`status: ai-draft` シーン内で保存採番されたが
/// まだ出自記録を持たない行も含める（単なる ⌘S 保存で未読ゲートを素通りさせない）。
fn is_ai_review_target(
    id: &str,
    is_ai_draft_scene: bool,
    prov_latest: &BTreeMap<&str, &crate::provenance::Record>,
) -> bool {
    match prov_latest.get(id) {
        Some(rec) => rec.origin.as_str() == AI,
        None => is_ai_draft_scene,
    }
}

/// 作品全体の既読状態と未読 AI 生成ゲートを計算する。
pub fn compute_review_summary(
    project: &Project,
    ir: &Ir,
    provenance: &Provenance,
    review: &ReviewLog,
    scene_limit: usize,
    char_limit: usize,
) -> ReviewSummary {
    let prov_latest = provenance.latest();
    let rev_latest = review.latest();

    let mut total_chars = 0usize;
    let mut reviewed_chars = 0usize;
    let mut unread_ai_chars = 0usize;
    let mut unread_ai_lines = 0usize;
    let mut unread_ai_scenes = 0usize;
    let mut unread_line_ids_set = BTreeSet::new();
    let mut reviewed_line_ids_set = BTreeSet::new();
    let mut first_unread_scene: Option<String> = None;
    let mut scenes = Vec::with_capacity(ir.scenes.len());

    for scene in &ir.scenes {
        let src = file_text(project, &scene.file);
        let is_ai_draft_scene = scene.meta.status.as_deref() == Some("ai-draft");
        let mut units = Vec::new();
        collect_line_units(&scene.ops, &mut units);

        let mut sc_total = 0usize;
        let mut sc_reviewed = 0usize;
        let mut sc_unread_chars = 0usize;
        let mut sc_unread_lines = 0usize;
        let mut sc_reviewed_ai_lines = 0usize;
        let mut sc_unassigned_ai = false;
        let mut sc_ai_ids = Vec::new();
        let mut sc_unread_ids = Vec::new();
        let mut sc_ai_seen = BTreeSet::new();
        let mut sc_unread_seen = BTreeSet::new();

        for unit in units {
            sc_total = sc_total.saturating_add(unit.chars);
            if scene.is_stub {
                // スタブ（台詞・地の文ゼロ、骨格の選択肢のみ等）は本文未執筆として既読ゲートへ算入しない。
                sc_reviewed = sc_reviewed.saturating_add(unit.chars);
                continue;
            }
            let raw = src.get(unit.span.start..unit.span.end).unwrap_or("");
            match unit.line_id.as_deref() {
                Some(id) => {
                    if is_ai_review_target(id, is_ai_draft_scene, &prov_latest) {
                        if sc_ai_seen.insert(id.to_owned()) {
                            sc_ai_ids.push(id.to_owned());
                        }
                        let hash = line_content_hash(raw, Some(id));
                        let is_reviewed = rev_latest
                            .get(id)
                            .is_some_and(|r| r.reviewed && r.content_hash == hash);
                        if is_reviewed {
                            sc_reviewed = sc_reviewed.saturating_add(unit.chars);
                            sc_reviewed_ai_lines = sc_reviewed_ai_lines.saturating_add(1);
                            reviewed_line_ids_set.insert(id.to_owned());
                        } else {
                            sc_unread_chars = sc_unread_chars.saturating_add(unit.chars);
                            sc_unread_lines = sc_unread_lines.saturating_add(1);
                            if sc_unread_seen.insert(id.to_owned()) {
                                sc_unread_ids.push(id.to_owned());
                            }
                            unread_line_ids_set.insert(id.to_owned());
                        }
                    } else {
                        sc_reviewed = sc_reviewed.saturating_add(unit.chars);
                    }
                }
                None => {
                    if is_ai_draft_scene && unit.chars > 0 {
                        sc_unassigned_ai = true;
                        sc_unread_chars = sc_unread_chars.saturating_add(unit.chars);
                        sc_unread_lines = sc_unread_lines.saturating_add(1);
                    } else {
                        sc_reviewed = sc_reviewed.saturating_add(unit.chars);
                    }
                }
            }
        }

        let kind = if scene.is_stub {
            SceneReviewKind::Stub
        } else if sc_unread_lines == 0 {
            SceneReviewKind::Reviewed
        } else if sc_reviewed == 0 {
            SceneReviewKind::UnreadAi
        } else {
            SceneReviewKind::PartialUnread
        };

        if kind != SceneReviewKind::Stub && sc_unread_lines > 0 {
            unread_ai_scenes = unread_ai_scenes.saturating_add(1);
            if first_unread_scene.is_none() {
                first_unread_scene = Some(scene.id.clone());
            }
        }

        total_chars = total_chars.saturating_add(sc_total);
        reviewed_chars = reviewed_chars.saturating_add(sc_reviewed);
        unread_ai_chars = unread_ai_chars.saturating_add(sc_unread_chars);
        unread_ai_lines = unread_ai_lines.saturating_add(sc_unread_lines);

        scenes.push(SceneReviewStatus {
            scene_id: scene.id.clone(),
            title: scene.title.clone(),
            file: scene.file.clone(),
            route: scene.meta.route.clone(),
            total_chars: sc_total,
            reviewed_chars: sc_reviewed,
            unread_ai_chars: sc_unread_chars,
            unread_ai_lines: sc_unread_lines,
            reviewed_ai_lines: sc_reviewed_ai_lines,
            has_unassigned_ai_lines: sc_unassigned_ai,
            ai_line_ids: sc_ai_ids,
            unread_line_ids: sc_unread_ids,
            kind,
        });
    }

    // 重複行IDがある場合は安全側（未読）を優先し、既読集合との交差を禁止する。
    reviewed_line_ids_set.retain(|id| !unread_line_ids_set.contains(id));

    let mut problems: Vec<String> = review
        .problems
        .iter()
        .map(|(line, msg)| format!("{REVIEW_FILE}:{line} {msg}"))
        .collect();
    for (line, msg) in &provenance.problems {
        problems.push(format!("{PROVENANCE_FILE}:{line} {msg}"));
    }
    for diag in &ir.diagnostics {
        if matches!(diag.code, "E108" | "E301") {
            problems.push(format!("{} ({}): {}", diag.code, diag.file, diag.message));
        }
    }

    let blocked = (scene_limit > 0 && unread_ai_scenes >= scene_limit)
        || (char_limit > 0 && unread_ai_chars >= char_limit)
        || !provenance.problems.is_empty();
    let message = if !provenance.problems.is_empty() {
        Some(
            "出自の記録（ai/provenance.jsonl）に破損行があるため未読AI判定を安全に完了できません。修復してから続行してください。"
                .to_owned(),
        )
    } else if blocked {
        Some(format!(
            "未読の AI 下書きが {unread_ai_scenes} シーン（{unread_ai_chars} 字）溜まっています。次章の本文生成に進む前に通読して既読確認することをおすすめします。"
        ))
    } else {
        None
    };

    ReviewSummary {
        total_chars,
        reviewed_chars,
        unread_ai_chars,
        unread_ai_lines,
        unread_ai_scenes,
        unread_line_ids: unread_line_ids_set.into_iter().collect(),
        reviewed_line_ids: reviewed_line_ids_set.into_iter().collect(),
        scenes,
        gate: UnreadGateStatus {
            blocked,
            unread_scenes: unread_ai_scenes,
            unread_chars: unread_ai_chars,
            scene_limit,
            char_limit,
            first_unread_scene,
            message,
        },
        problems,
    }
}

/// 指定シーンの AI 行（`origin == "ai"` および `ai-draft` の未記録行）に対する既読／未読レコードを作成する。
/// 行IDの付いていない AI 下書き行や重複行IDがある場合は安全側で拒否する。
pub fn collect_scene_review_records(
    project: &Project,
    ir: &Ir,
    provenance: &Provenance,
    scene_id: &str,
    reviewed: bool,
    up_to_byte: Option<usize>,
    at: &str,
) -> Result<Vec<ReviewRecord>, String> {
    let mut matching = ir.scenes.iter().filter(|s| s.id == scene_id);
    let scene = matching
        .next()
        .ok_or_else(|| format!("シーン {scene_id} が見つかりません"))?;
    if matching.next().is_some() {
        return Err(format!(
            "シーンID {scene_id} が重複しています（E108）。重複を解消してから既読にしてください。"
        ));
    }
    if scene.is_stub {
        return Ok(Vec::new());
    }
    let src = file_text(project, &scene.file);
    if let Some(limit) = up_to_byte
        && (limit < scene.span.start || limit > src.len() || !src.is_char_boundary(limit))
    {
        return Err("指定された既読範囲の位置（up_to_byte）が不正です。".to_owned());
    }
    let prov_latest = provenance.latest();
    let is_ai_draft_scene = scene.meta.status.as_deref() == Some("ai-draft");

    let mut units = Vec::new();
    collect_line_units(&scene.ops, &mut units);

    let mut out = Vec::new();
    let mut seen_hashes: BTreeMap<String, String> = BTreeMap::new();
    let mut unassigned_count = 0usize;

    for unit in units {
        if let Some(limit) = up_to_byte
            && unit.span.end > limit
        {
            continue;
        }
        match unit.line_id.as_deref() {
            Some(id) => {
                if is_ai_review_target(id, is_ai_draft_scene, &prov_latest) {
                    let raw = src.get(unit.span.start..unit.span.end).unwrap_or("");
                    let hash = line_content_hash(raw, Some(id));
                    if let Some(prev_hash) = seen_hashes.get(id) {
                        if prev_hash != &hash {
                            return Err(format!(
                                "行ID ^{id} が重複しています（E301）。重複を解消してから既読にしてください。"
                            ));
                        }
                        continue;
                    }
                    seen_hashes.insert(id.to_owned(), hash.clone());
                    out.push(ReviewRecord {
                        line: id.to_owned(),
                        content_hash: hash,
                        reviewed,
                        at: at.to_owned(),
                    });
                }
            }
            None => {
                if is_ai_draft_scene && unit.chars > 0 {
                    unassigned_count = unassigned_count.saturating_add(1);
                }
            }
        }
    }

    if reviewed && unassigned_count > 0 {
        return Err(
            "このシーンには行IDの付いていない AI 下書き行があります。先に本文を保存（⌘S）して行IDを付けてから既読にしてください。"
                .to_owned(),
        );
    }

    Ok(out)
}

// ---- 要約変更の波及コスト計算（L2 章ビューの書き直し見込み表示） ----

/// 波及先シーンの 1 件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct ImpactSceneEntry {
    pub scene_id: String,
    pub title: String,
    pub file: String,
    pub route: Option<String>,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub chars: usize,
    pub is_stub: bool,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub depth: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub reviewed_chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub unread_ai_chars: usize,
}

/// シーン要約（意図）を変更した際の下流波及コストと上流未確定情報。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct SummaryChangeImpact {
    pub scene_id: String,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub self_chars: usize,
    pub self_is_stub: bool,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub self_unread_ai_lines: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub downstream_total: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub downstream_written_scenes: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub downstream_stub_scenes: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub downstream_written_chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub downstream_human_reviewed_scenes: usize,
    pub upstream_unconfirmed_scenes: Vec<String>,
    pub downstream_scenes: Vec<ImpactSceneEntry>,
}

/// 指定シーンから到達可能な下流シーンの書き直し対象規模と、上流の未確定シーンを算出する。
pub fn summary_change_impact(
    project: &Project,
    ir: &Ir,
    provenance: &Provenance,
    review: &ReviewLog,
    scene_id: &str,
) -> Option<SummaryChangeImpact> {
    let summary = compute_review_summary(
        project,
        ir,
        provenance,
        review,
        DEFAULT_UNREAD_SCENE_LIMIT,
        DEFAULT_UNREAD_CHAR_LIMIT,
    );
    let review_by_id: BTreeMap<&str, &SceneReviewStatus> = summary
        .scenes
        .iter()
        .map(|s| (s.scene_id.as_str(), s))
        .collect();
    let scene_by_id: BTreeMap<&str, &IrScene> =
        ir.scenes.iter().map(|s| (s.id.as_str(), s)).collect();
    let target = scene_by_id.get(scene_id)?;
    let target_rev = review_by_id.get(scene_id)?;

    // 隣接リスト（順方向・逆方向）。
    let mut forward: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut reverse: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for edge in &ir.edges {
        if scene_by_id.contains_key(edge.from.as_str())
            && scene_by_id.contains_key(edge.to.as_str())
        {
            forward
                .entry(edge.from.as_str())
                .or_default()
                .push(edge.to.as_str());
            reverse
                .entry(edge.to.as_str())
                .or_default()
                .push(edge.from.as_str());
        }
    }

    // 下流 BFS。
    let mut visited = BTreeSet::new();
    visited.insert(scene_id);
    let mut queue: VecDeque<(&str, usize)> = VecDeque::new();
    queue.push_back((scene_id, 0));

    let mut downstream_scenes = Vec::new();
    let mut downstream_written_scenes = 0usize;
    let mut downstream_stub_scenes = 0usize;
    let mut downstream_written_chars = 0usize;
    let mut downstream_human_reviewed_scenes = 0usize;

    while let Some((curr, depth)) = queue.pop_front() {
        if let Some(neighbors) = forward.get(curr) {
            for &next in neighbors {
                if !visited.insert(next) {
                    continue;
                }
                if let (Some(sc), Some(rv)) = (scene_by_id.get(next), review_by_id.get(next)) {
                    let next_depth = depth.saturating_add(1);
                    if sc.is_stub {
                        downstream_stub_scenes = downstream_stub_scenes.saturating_add(1);
                    } else {
                        downstream_written_scenes = downstream_written_scenes.saturating_add(1);
                        downstream_written_chars =
                            downstream_written_chars.saturating_add(rv.total_chars);
                        if rv.reviewed_chars > 0 {
                            downstream_human_reviewed_scenes =
                                downstream_human_reviewed_scenes.saturating_add(1);
                        }
                    }
                    downstream_scenes.push(ImpactSceneEntry {
                        scene_id: sc.id.clone(),
                        title: sc.title.clone(),
                        file: sc.file.clone(),
                        route: sc.meta.route.clone(),
                        chars: rv.total_chars,
                        is_stub: sc.is_stub,
                        depth: next_depth,
                        reviewed_chars: rv.reviewed_chars,
                        unread_ai_chars: rv.unread_ai_chars,
                    });
                    queue.push_back((next, next_depth));
                }
            }
        }
    }

    // 上流の未確定シーン（スタブまたは未読AI行あり）。
    let mut up_visited = BTreeSet::new();
    up_visited.insert(scene_id);
    let mut up_queue: VecDeque<&str> = VecDeque::new();
    up_queue.push_back(scene_id);
    let mut upstream_unconfirmed = Vec::new();
    while let Some(curr) = up_queue.pop_front() {
        if let Some(preds) = reverse.get(curr) {
            for &prev in preds {
                if !up_visited.insert(prev) {
                    continue;
                }
                if let (Some(sc), Some(rv)) = (scene_by_id.get(prev), review_by_id.get(prev))
                    && (sc.is_stub || rv.unread_ai_lines > 0)
                {
                    upstream_unconfirmed.push(sc.id.clone());
                }
                up_queue.push_back(prev);
            }
        }
    }

    Some(SummaryChangeImpact {
        scene_id: target.id.clone(),
        self_chars: target_rev.total_chars,
        self_is_stub: target.is_stub,
        self_unread_ai_lines: target_rev.unread_ai_lines,
        downstream_total: downstream_scenes.len(),
        downstream_written_scenes,
        downstream_stub_scenes,
        downstream_written_chars,
        downstream_human_reviewed_scenes,
        upstream_unconfirmed_scenes: upstream_unconfirmed,
        downstream_scenes,
    })
}

// ---- 決定論的「変化の薄いシーン」検出 ＆ 章ごと抜き取り確認候補 ----

/// 選択肢・変数書込・分岐・伏線・エンディングのいずれも無いシーンの検出結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct StaticSceneFinding {
    pub scene_id: String,
    pub title: String,
    pub file: String,
    pub route: Option<String>,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub chars: usize,
    pub span: Span,
    pub message: String,
}

/// 指摘ゼロの AI 下書きシーンから章ごとに 1 件選ぶ抜き取り確認候補。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct SpotCheckCandidate {
    pub chapter_file: String,
    pub scene_id: String,
    pub title: String,
    pub route: Option<String>,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub chars: usize,
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub unread_ai_lines: usize,
}

fn ops_have_structural_change(ops: &[Op]) -> bool {
    for op in ops {
        match op {
            Op::Choice { .. } | Op::Set { .. } | Op::Ending { .. } | Op::Call { .. } => {
                return true;
            }
            Op::If {
                branches,
                else_body,
                ..
            } => {
                if !branches.is_empty() {
                    return true;
                }
                if else_body.as_deref().is_some_and(ops_have_structural_change) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn foreshadow_scene_ids(project: &Project) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for entry in &project.bible.entries {
        if entry.type_id != FORESHADOW_TYPE {
            continue;
        }
        for key in ["setup", "payoff"] {
            if let Some(val) = entry.fields.get(key) {
                match val {
                    serde_json::Value::Array(seq) => {
                        for item in seq {
                            if let Some(t) = scalar_text(item) {
                                let t = t.trim();
                                if !t.is_empty() {
                                    ids.insert(t.to_owned());
                                }
                            }
                        }
                    }
                    other => {
                        if let Some(t) = scalar_text(other) {
                            let t = t.trim();
                            if !t.is_empty() {
                                ids.insert(t.to_owned());
                            }
                        }
                    }
                }
            }
        }
    }
    ids
}

/// 本文のある非スタブシーンのうち、構造変化（選択肢・変数書込・条件分岐・サブルーチン呼出・複数ジャンプ出口・伏線・エンディング）が
/// 1 つも無いシーンを決定論的に検出する。
pub fn detect_static_scenes(project: &Project, ir: &Ir) -> Vec<StaticSceneFinding> {
    let fs_scenes = foreshadow_scene_ids(project);
    let mut jump_targets: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for edge in &ir.edges {
        if edge.kind == "jump" {
            jump_targets
                .entry(edge.from.as_str())
                .or_default()
                .insert(edge.to.as_str());
        }
    }

    let mut out = Vec::new();
    for scene in &ir.scenes {
        if scene.is_stub {
            continue;
        }
        let chars = crate::assist::scene_chars(&scene.ops);
        if chars == 0 {
            continue;
        }
        let distinct_exits = jump_targets.get(scene.id.as_str()).map_or(0, BTreeSet::len);
        if distinct_exits > 1
            || ops_have_structural_change(&scene.ops)
            || fs_scenes.contains(&scene.id)
        {
            continue;
        }
        out.push(StaticSceneFinding {
            scene_id: scene.id.clone(),
            title: scene.title.clone(),
            file: scene.file.clone(),
            route: scene.meta.route.clone(),
            chars,
            span: scene.span,
            message: "選択肢・変数変化・条件分岐・伏線のいずれもありません。関係や情報に変化があるか確認してください。".to_owned(),
        });
    }
    out
}

/// 指摘が付いていない AI 生成シーンから、章ごとに最大 1 件の抜き取り確認候補を返す。
/// 各章で未読 AI 行が残るシーンを優先し、すべて既読済みの章のみ既読 AI シーンへフォールバックする。
pub fn spot_check_scenes(
    review_summary: &ReviewSummary,
    flagged_scene_ids: &BTreeSet<String>,
) -> Vec<SpotCheckCandidate> {
    let mut chapter_order: Vec<String> = Vec::new();
    let mut best_by_chapter: BTreeMap<String, &SceneReviewStatus> = BTreeMap::new();
    for sc in &review_summary.scenes {
        if sc.kind == SceneReviewKind::Stub {
            continue;
        }
        let has_ai = !sc.ai_line_ids.is_empty() || sc.has_unassigned_ai_lines;
        if !has_ai || flagged_scene_ids.contains(&sc.scene_id) {
            continue;
        }
        match best_by_chapter.get(&sc.file) {
            None => {
                chapter_order.push(sc.file.clone());
                best_by_chapter.insert(sc.file.clone(), sc);
            }
            Some(prev) => {
                if prev.unread_ai_lines == 0 && sc.unread_ai_lines > 0 {
                    best_by_chapter.insert(sc.file.clone(), sc);
                }
            }
        }
    }
    chapter_order
        .into_iter()
        .filter_map(|file| {
            let sc = best_by_chapter.get(&file)?;
            Some(SpotCheckCandidate {
                chapter_file: sc.file.clone(),
                scene_id: sc.scene_id.clone(),
                title: sc.title.clone(),
                route: sc.route.clone(),
                chars: sc.total_chars,
                unread_ai_lines: sc.unread_ai_lines,
            })
        })
        .collect()
}
