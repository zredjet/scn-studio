//! Git 履歴および設定DB退避スナップショットとの差分比較・部分復元（T5-11、D099）。
//!
//! - 本文ファイル（`story/*.scn`）：Git コミット履歴から LCS ベースの行ハンク差分（[`LineHunk`]）を算出。
//! - 設定DBエントリ・企画書（`bible/entries/*.md`・`concept.md`）：Git コミット履歴に加えて
//!   `ideas/*.md` に退避された「設定スナップショット」も同一の履歴一覧へ統合し、項目単位の前後差分
//!   （[`EntryFieldDiff`]）を算出する。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::gitops;
use scn_lang::bible::{body_of, front_fields, has_unterminated_front};
use scn_lang::concept::CONCEPT_FILE;
use scn_lang::project::Project;

/// 履歴比較に許可する作品フォルダ内パスか検証する（ドット始まり隠しファイルや不正階層を拒否）。
pub fn validate_history_path(rel_path: &str) -> Result<String, String> {
    let safe = gitops::validate_rel_path(rel_path)?;
    if safe == CONCEPT_FILE {
        return Ok(safe);
    }
    let parts: Vec<&str> = safe.split('/').collect();
    if parts.iter().any(|p| p.starts_with('.')) {
        return Err(format!("履歴比較の対象外のファイルです：{rel_path}"));
    }
    let ok = match parts.as_slice() {
        ["bible", "entries", type_id, name] => !type_id.is_empty() && name.ends_with(".md"),
        ["plot", name] => name.ends_with(".md"),
        ["story", rest @ .., name] => !rest.is_empty() || name.ends_with(".scn"),
        _ => false,
    };
    let story_ext_ok = !safe.starts_with("story/") || safe.ends_with(".scn");
    if !ok || !story_ext_ok {
        return Err(format!("履歴比較の対象外のファイルです：{rel_path}"));
    }
    Ok(safe)
}

/// 履歴の1項目（Git コミットまたは `ideas/` 退避スナップショット）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HistoryItem {
    Git {
        hash: String,
        short_hash: String,
        date: String,
        author: String,
        subject: String,
    },
    Snapshot {
        idea_file: String,
        date: String,
        reason: Option<String>,
        title: String,
    },
}

/// 指定ファイルの履歴一覧。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileHistory {
    pub is_git: bool,
    pub items: Vec<HistoryItem>,
}

/// 履歴の取得元指定（Tauri IPC 入力）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HistorySourceRef {
    Git { hash: String },
    Snapshot { idea_file: String },
}

/// 設定DBエントリ・企画書の項目単位の前後差分（`old` が履歴側、`current` が現在側）。
/// `is_body` により、フロントマターのキー名 `"#body"` と実際の Markdown 本文を厳密に区別する。
/// `old_present` / `current_present` により、「未設定（キー無し）」と明示的な `null` を区別する。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EntryFieldDiff {
    pub key: String,
    pub label: String,
    pub is_body: bool,
    pub old_present: bool,
    pub current_present: bool,
    pub old_value: Value,
    pub current_value: Value,
    pub changed: bool,
}

fn default_true() -> bool {
    true
}

/// 履歴から復元する1項目。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FieldRestoreItem {
    pub key: String,
    #[serde(default)]
    pub is_body: bool,
    #[serde(default = "default_true")]
    pub present: bool,
    pub value: Value,
}

/// 本文の行ハンク差分（0 始まり行番号）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineHunk {
    pub id: usize,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub old_lines: Vec<String>,
    pub new_lines: Vec<String>,
    pub context_before: Vec<String>,
    pub context_after: Vec<String>,
}

const SNAPSHOT_TAG: &str = "設定スナップショット";
const MAX_LCS_LINES: usize = 4_000;
const MAX_SNAPSHOT_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SNAPSHOT_FILES_SCANNED: usize = 500;

/// 作品フォルダ外へのシンボリックリンク脱出を防ぎ、対象パスが通常ファイル／ディレクトリかを検証する。
fn ensure_inside_root(root: &Path, target: &Path, require_file: bool) -> Result<PathBuf, String> {
    let canon_root = root
        .canonicalize()
        .map_err(|e| format!("作品フォルダを確認できません：{e}"))?;
    let canon_target = target
        .canonicalize()
        .map_err(|e| format!("パスを確認できません：{e}"))?;
    if !canon_target.starts_with(&canon_root) {
        return Err("作品フォルダの外にあるファイルは読めません".to_owned());
    }
    let meta = fs::metadata(&canon_target).map_err(|e| format!("パスを確認できません：{e}"))?;
    if require_file && !meta.is_file() {
        return Err("通常ファイルではないため読めません".to_owned());
    }
    Ok(canon_target)
}

/// `ideas/idea-NNN.md` 本文から、対象ファイル（`expected_path`）の退避スナップショット全文と理由を抽出する。
/// - 理由は最初の `### ` 見出しより前の行だけから読む（本文内の擬似行を無視）。
/// - 元のファイル全文は、メモ末尾の外側フェンスブロックを後ろから構造解析して取り出し、元の改行コード（`\r\n`/`\n`）
///   および末尾の連続空行を無損失で復元する（本文中に同名の見出しやコードブロックが埋め込まれていても誤抽出しない）。
pub fn extract_snapshot_from_idea(
    idea_text: &str,
    expected_path: &str,
) -> Option<(Option<String>, String, String)> {
    if has_unterminated_front(idea_text) {
        return None;
    }
    let fields = front_fields(idea_text).ok()?;
    let has_tag = fields
        .get("tags")
        .and_then(Value::as_array)
        .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some(SNAPSHOT_TAG)));
    if !has_tag {
        return None;
    }
    let body = body_of(idea_text);
    // 行ごとの (内容スライス［末尾 \r?\n を除いたもの］, 開始バイト位置, 改行を含む終端バイト位置) を構築する。
    let mut spans: Vec<(&str, usize, usize)> = Vec::new();
    let mut pos = 0usize;
    while pos < body.len() {
        let rest = body.get(pos..)?;
        let (line_len, next_pos) = match rest.find('\n') {
            Some(i) => (i, pos + i + 1),
            None => (rest.len(), body.len()),
        };
        let raw_line = body.get(pos..pos + line_len)?;
        let content = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        spans.push((content, pos, next_pos));
        pos = next_pos;
    }
    let first_line = spans.first()?.0.trim();
    let suffix = format!("（{expected_path}）");
    if !first_line.starts_with("【設定スナップショット】") || !first_line.ends_with(&suffix)
    {
        return None;
    }
    let title = first_line.to_owned();

    // 理由は最初の `### ` セクションより前のヘッダ部のみから取得する。
    let mut reason = None;
    for &(line, _, _) in spans.iter().skip(1) {
        if line.starts_with("### ") {
            break;
        }
        if let Some(r) = line.strip_prefix("見直し前の退避：") {
            let trimmed = r.trim();
            if !trimmed.is_empty() {
                reason = Some(trimmed.to_owned());
                break;
            }
        }
    }

    // 末尾の最後の非空行が外側コードブロックの閉じフェンス（3文字以上の連続バッククォートのみ）であることを確認する。
    let close_idx = spans.iter().rposition(|(line, _, _)| !line.is_empty())?;
    let close_line = spans.get(close_idx)?.0;
    let fence_len = close_line.len();
    if fence_len < 3 || !close_line.bytes().all(|b| b == b'`') {
        return None;
    }
    let open_fence = format!("{}markdown", "`".repeat(fence_len));

    // 外側コードブロックに対応する見出し＋開始フェンスを後ろから探す（内容の擬似見出しは外側より短いフェンスになるため
    // 同じフェンス長の開始フェンスと直前の専用見出しの組は一意に定まる）。
    let mut open_idx = None;
    let mut no_trailing_nl = false;
    for idx in (1..close_idx).rev() {
        let line = spans.get(idx)?.0;
        if line == open_fence {
            let prev = spans.get(idx - 1)?.0;
            if prev == "### 元のファイル全文（末尾改行なし）" {
                open_idx = Some(idx);
                no_trailing_nl = true;
                break;
            }
            if prev == "### 元のファイル全文" {
                open_idx = Some(idx);
                no_trailing_nl = false;
                break;
            }
        }
    }
    let open_idx = open_idx?;
    let payload_start = spans.get(open_idx)?.2;
    let payload_end = spans.get(close_idx)?.1;
    let payload = body.get(payload_start..payload_end)?;
    let raw = if no_trailing_nl {
        // writer は末尾改行なしのときだけ閉じフェンス直前に `\n`（または `\r\n`）を1つ足して閉じている。
        payload
            .strip_suffix("\r\n")
            .or_else(|| payload.strip_suffix('\n'))
            .unwrap_or(payload)
            .to_owned()
    } else {
        payload.to_owned()
    };
    Some((reason, title, raw))
}

/// `idea-<N>.md` から数値番号を抽出する（レガシーの辞書順フォールバック用）。
fn idea_numeric_id(path: &Path) -> u64 {
    path.file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("idea-"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
}

/// UNIX 秒から協定世界時の `YYYY-MM-DD` 文字列を作る（外部依存なしで mtime フォールバック用）。
fn unix_secs_to_ymd(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    // Howard Hinnant の civil_from_days アルゴリズム。
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}

/// 対象ファイルの退避スナップショットを `ideas/` から新しい順で列挙する。
fn list_snapshots(root: &Path, rel_path: &str) -> Vec<(String, u64, HistoryItem)> {
    if !(rel_path == CONCEPT_FILE || rel_path.starts_with("bible/entries/")) {
        return Vec::new();
    }
    let ideas_dir = root.join("ideas");
    if !ideas_dir.exists() {
        return Vec::new();
    }
    let Ok(canon_ideas) = ensure_inside_root(root, &ideas_dir, false) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&canon_ideas) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("md"))
        .collect();
    paths.sort_by(|a, b| {
        idea_numeric_id(b)
            .cmp(&idea_numeric_id(a))
            .then_with(|| b.cmp(a))
    });

    let mut out = Vec::new();
    for path in paths.into_iter().take(MAX_SNAPSHOT_FILES_SCANNED) {
        let Ok(canon_file) = ensure_inside_root(root, &path, true) else {
            continue;
        };
        let Ok(meta) = fs::metadata(&canon_file) else {
            continue;
        };
        if meta.len() > MAX_SNAPSHOT_FILE_BYTES {
            continue;
        }
        let Ok(text) = fs::read_to_string(&canon_file) else {
            continue;
        };
        let Some((reason, title, _)) = extract_snapshot_from_idea(&text, rel_path) else {
            continue;
        };
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let mtime_date = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| unix_secs_to_ymd(d.as_secs()))
            .unwrap_or_default();
        let created_raw = front_fields(&text)
            .ok()
            .and_then(|f| f.get("created").and_then(Value::as_str).map(str::to_owned))
            .filter(|s| !s.trim().is_empty());
        let date = created_raw
            .as_deref()
            .map(|s| s.chars().take(10).collect::<String>())
            .unwrap_or(mtime_date);
        let sort_key = created_raw.unwrap_or_else(|| date.clone());
        let num_id = idea_numeric_id(&path);
        out.push((
            sort_key,
            num_id,
            HistoryItem::Snapshot {
                idea_file: format!("ideas/{name}"),
                date,
                reason,
                title,
            },
        ));
    }
    out
}

/// 指定ファイルの履歴（Git コミット＋該当ファイルの退避スナップショット）を日付降順で統合して返す。
pub fn list_file_history(root: &Path, rel_path: &str, limit: usize) -> Result<FileHistory, String> {
    let safe = validate_history_path(rel_path)?;
    let is_git = gitops::is_repo(root);
    let mut merged: Vec<(String, u8, u64, HistoryItem)> = Vec::new();
    for (sort_key, num_id, item) in list_snapshots(root, &safe) {
        merged.push((sort_key, 1, num_id, item));
    }
    if is_git {
        let commits = gitops::file_history(root, &safe, limit)?;
        for (idx, c) in commits.into_iter().enumerate() {
            // Git log はすでに新しい順なので、同一日付内の相対順を保つ。
            let order = u64::MAX.saturating_sub(idx as u64);
            let date_key = c.date.clone();
            merged.push((
                date_key,
                0,
                order,
                HistoryItem::Git {
                    hash: c.hash,
                    short_hash: c.short_hash,
                    date: c.date,
                    author: c.author,
                    subject: c.subject,
                },
            ));
        }
    }
    merged.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| b.2.cmp(&a.2))
    });
    let items = merged.into_iter().map(|(_, _, _, item)| item).collect();
    Ok(FileHistory { is_git, items })
}

/// 指定履歴ソース（Git コミットまたは退避スナップショット）のファイル全文を読む。
pub fn read_history_source(
    root: &Path,
    rel_path: &str,
    source: &HistorySourceRef,
) -> Result<String, String> {
    let safe = validate_history_path(rel_path)?;
    match source {
        HistorySourceRef::Git { hash } => gitops::file_at_commit(root, hash, &safe),
        HistorySourceRef::Snapshot { idea_file } => {
            let safe_idea = gitops::validate_rel_path(idea_file)?;
            let parts: Vec<&str> = safe_idea.split('/').collect();
            if parts.len() != 2
                || parts.first().copied() != Some("ideas")
                || parts
                    .get(1)
                    .is_none_or(|n| n.starts_with('.') || !n.ends_with(".md"))
            {
                return Err(format!("退避メモのパスではありません：{idea_file}"));
            }
            let full = root.join(&safe_idea);
            let canon = ensure_inside_root(root, &full, true)?;
            let meta =
                fs::metadata(&canon).map_err(|e| format!("{safe_idea} を読めません：{e}"))?;
            if meta.len() > MAX_SNAPSHOT_FILE_BYTES {
                return Err(format!("{safe_idea} はサイズ上限を超えています"));
            }
            let idea_text =
                fs::read_to_string(&canon).map_err(|e| format!("{safe_idea} を読めません：{e}"))?;
            let (_, _, raw) = extract_snapshot_from_idea(&idea_text, &safe).ok_or_else(|| {
                format!("{safe_idea} は {safe} の退避スナップショットではありません")
            })?;
            Ok(raw)
        }
    }
}

/// 設定DBエントリ・企画書の過去テキストと現在テキストを項目単位（フロントマター＋本文）で比較する。
pub fn diff_entry_fields(
    project: &Project,
    rel_path: &str,
    old_text: &str,
    current_text: &str,
) -> Result<Vec<EntryFieldDiff>, String> {
    let safe = validate_history_path(rel_path)?;
    if !(safe == CONCEPT_FILE || safe.starts_with("bible/entries/")) {
        return Err("設定DBエントリか企画書ではありません".to_owned());
    }
    if has_unterminated_front(old_text) || has_unterminated_front(current_text) {
        return Err("フロントマター（---）が閉じていないため項目比較できません".to_owned());
    }
    let old_fields = front_fields(old_text)
        .map_err(|e| format!("過去のバージョンのフロントマターを読めません：{e}"))?;
    let cur_fields = front_fields(current_text)
        .map_err(|e| format!("現在のバージョンのフロントマターを読めません：{e}"))?;

    let type_def = if safe == CONCEPT_FILE {
        None
    } else {
        let tid = safe.split('/').nth(2);
        tid.and_then(|id| project.bible.types.iter().find(|t| t.id == id))
    };

    let mut ordered_keys: Vec<(String, String)> = Vec::new();
    let mut seen = BTreeSet::new();
    seen.insert("id".to_owned());

    if safe != CONCEPT_FILE {
        seen.insert("name".to_owned());
        ordered_keys.push(("name".to_owned(), "名前".to_owned()));
    }

    if let Some(def) = type_def {
        for f in &def.fields {
            if seen.insert(f.key.clone()) {
                ordered_keys.push((f.key.clone(), f.label.clone()));
            }
        }
    }
    for k in old_fields.keys().chain(cur_fields.keys()) {
        if seen.insert(k.clone()) {
            ordered_keys.push((k.clone(), k.clone()));
        }
    }

    let mut diffs = Vec::new();
    for (key, label) in ordered_keys {
        let old_present = old_fields.contains_key(&key);
        let current_present = cur_fields.contains_key(&key);
        let old_value = old_fields.get(&key).cloned().unwrap_or(Value::Null);
        let current_value = cur_fields.get(&key).cloned().unwrap_or(Value::Null);
        let changed = old_present != current_present || old_value != current_value;
        diffs.push(EntryFieldDiff {
            key,
            label,
            is_body: false,
            old_present,
            current_present,
            old_value,
            current_value,
            changed,
        });
    }

    let old_body = body_of(old_text).replace("\r\n", "\n");
    let cur_body = body_of(current_text).replace("\r\n", "\n");
    diffs.push(EntryFieldDiff {
        key: "#body".to_owned(),
        label: "本文".to_owned(),
        is_body: true,
        old_present: true,
        current_present: true,
        changed: old_body != cur_body,
        old_value: Value::String(old_body),
        current_value: Value::String(cur_body),
    });

    Ok(diffs)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditOp {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

/// 2 つの行配列の差分をコンテキストつき [`LineHunk`] へまとめる。
/// まず先頭・末尾の共通部分を削ってからサイズ上限を判定するため、長編章の1行変更でも最小ハンクを生成する。
pub fn diff_line_hunks(old_text: &str, current_text: &str, context: usize) -> Vec<LineHunk> {
    let split = |s: &str| -> Vec<String> {
        let norm = s.replace("\r\n", "\n").replace('\r', "\n");
        if norm.is_empty() {
            Vec::new()
        } else {
            norm.split('\n').map(str::to_owned).collect()
        }
    };
    let old_lines = split(old_text);
    let new_lines = split(current_text);
    if old_lines == new_lines {
        return Vec::new();
    }

    // 先頭・末尾の共通部分を先に削り、LCS テーブルとフォールバック範囲を最小化する。
    let mut prefix = 0usize;
    while let (Some(a), Some(b)) = (old_lines.get(prefix), new_lines.get(prefix)) {
        if a == b {
            prefix += 1;
        } else {
            break;
        }
    }
    let mut suffix = 0usize;
    while prefix + suffix < old_lines.len() && prefix + suffix < new_lines.len() {
        let a = old_lines.get(old_lines.len() - 1 - suffix);
        let b = new_lines.get(new_lines.len() - 1 - suffix);
        if a == b {
            suffix += 1;
        } else {
            break;
        }
    }

    let mid_old = old_lines.len().saturating_sub(prefix + suffix);
    let mid_new = new_lines.len().saturating_sub(prefix + suffix);

    // 変更区間自体が極端に巨大な場合のみ、変更区間単一ハンクへフォールバックする。
    if mid_old > MAX_LCS_LINES
        || mid_new > MAX_LCS_LINES
        || mid_old.saturating_mul(mid_new) > 6_000_000
    {
        let old_end = old_lines.len().saturating_sub(suffix);
        let new_end = new_lines.len().saturating_sub(suffix);
        let ctx_before_start = prefix.saturating_sub(context);
        let ctx_after_end = new_end.saturating_add(context).min(new_lines.len());
        return vec![LineHunk {
            id: 0,
            old_start: prefix,
            old_count: mid_old,
            new_start: prefix,
            new_count: mid_new,
            old_lines: old_lines
                .get(prefix..old_end)
                .map(<[String]>::to_vec)
                .unwrap_or_default(),
            new_lines: new_lines
                .get(prefix..new_end)
                .map(<[String]>::to_vec)
                .unwrap_or_default(),
            context_before: new_lines
                .get(ctx_before_start..prefix)
                .map(<[String]>::to_vec)
                .unwrap_or_default(),
            context_after: new_lines
                .get(new_end..ctx_after_end)
                .map(<[String]>::to_vec)
                .unwrap_or_default(),
        }];
    }

    let cols = mid_new + 1;
    let mut dp = vec![0u32; (mid_old + 1) * cols];
    for i in (0..mid_old).rev() {
        for j in (0..mid_new).rev() {
            let val = if old_lines.get(prefix + i) == new_lines.get(prefix + j) {
                dp.get((i + 1) * cols + (j + 1)).copied().unwrap_or(0) + 1
            } else {
                let down = dp.get((i + 1) * cols + j).copied().unwrap_or(0);
                let right = dp.get(i * cols + (j + 1)).copied().unwrap_or(0);
                down.max(right)
            };
            if let Some(cell) = dp.get_mut(i * cols + j) {
                *cell = val;
            }
        }
    }

    let mut ops = Vec::with_capacity(old_lines.len() + new_lines.len());
    for k in 0..prefix {
        ops.push(EditOp::Equal(k, k));
    }
    let (mut i, mut j) = (0usize, 0usize);
    while i < mid_old && j < mid_new {
        if old_lines.get(prefix + i) == new_lines.get(prefix + j) {
            ops.push(EditOp::Equal(prefix + i, prefix + j));
            i += 1;
            j += 1;
        } else {
            let down = dp.get((i + 1) * cols + j).copied().unwrap_or(0);
            let right = dp.get(i * cols + (j + 1)).copied().unwrap_or(0);
            if down >= right {
                ops.push(EditOp::Delete(prefix + i));
                i += 1;
            } else {
                ops.push(EditOp::Insert(prefix + j));
                j += 1;
            }
        }
    }
    while i < mid_old {
        ops.push(EditOp::Delete(prefix + i));
        i += 1;
    }
    while j < mid_new {
        ops.push(EditOp::Insert(prefix + j));
        j += 1;
    }
    for k in 0..suffix {
        ops.push(EditOp::Equal(
            old_lines.len() - suffix + k,
            new_lines.len() - suffix + k,
        ));
    }

    let mut hunks = Vec::new();
    let mut idx = 0usize;
    let mut cur_old = 0usize;
    let mut cur_new = 0usize;
    while let Some(&op) = ops.get(idx) {
        match op {
            EditOp::Equal(oi, ni) => {
                cur_old = oi + 1;
                cur_new = ni + 1;
                idx += 1;
            }
            EditOp::Delete(_) | EditOp::Insert(_) => {
                let old_start = cur_old;
                let new_start = cur_new;
                let mut h_old = Vec::new();
                let mut h_new = Vec::new();
                while let Some(&sub) = ops.get(idx) {
                    match sub {
                        EditOp::Delete(oi) => {
                            if let Some(line) = old_lines.get(oi) {
                                h_old.push(line.clone());
                            }
                            cur_old = oi + 1;
                            idx += 1;
                        }
                        EditOp::Insert(ni) => {
                            if let Some(line) = new_lines.get(ni) {
                                h_new.push(line.clone());
                            }
                            cur_new = ni + 1;
                            idx += 1;
                        }
                        EditOp::Equal(_, _) => break,
                    }
                }
                let ctx_before_start = new_start.saturating_sub(context);
                let context_before = new_lines
                    .get(ctx_before_start..new_start)
                    .map(<[String]>::to_vec)
                    .unwrap_or_default();
                let ctx_after_end = cur_new.saturating_add(context).min(new_lines.len());
                let context_after = new_lines
                    .get(cur_new..ctx_after_end)
                    .map(<[String]>::to_vec)
                    .unwrap_or_default();
                let id = hunks.len();
                hunks.push(LineHunk {
                    id,
                    old_start,
                    old_count: h_old.len(),
                    new_start,
                    new_count: h_new.len(),
                    old_lines: h_old,
                    new_lines: h_new,
                    context_before,
                    context_after,
                });
            }
        }
    }
    hunks
}
