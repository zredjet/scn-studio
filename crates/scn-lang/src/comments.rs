//! 行IDベースの行コメント（演出・収録メモ。T5-15、D101、X9）。
//!
//! `.scn` 本文を汚さずに作品フォルダの `notes/comments.yaml` へ保存する（テキスト正本）。
//! 行ID（`^` を除いた値）をキーとした YAML マップで、手編集のしやすい文字列短縮形
//! （`k3f9: 少し抑えめに`）と構造化形（`k3f9: { text: ..., kind: 演出, updated_at: ... }`）の
//! どちらでも読み込める。
//!
//! - キーは YAML 1.2 の暗黙の型変換（`0x1a2b`・`0o1234`・`12e4`・`null` 等）を避けて生の文字列として読む。
//! - 壊れた YAML や正規化後の重複キー（`a001` と `^a001`）は通知なしに上書きせず拒否する。
//! - 更新時は既存の BOM・改行（CRLF）・複数行末尾改行・未知の拡張キーを保持する。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use yaml_serde::{Mapping as YamlMapping, Value as Yaml};

use crate::project::{ProjectError, ensure_inside_root, without_bom, write_source};
use crate::provenance::now as timestamp_now;

/// 行コメントの保存先（作品フォルダからの相対パス）。
pub const COMMENTS_FILE: &str = "notes/comments.yaml";

/// 作品フォルダからの相対パスに対して、途中のディレクトリおよび対象ファイル自身が
/// シンボリックリンクでないこと（および作品フォルダ内であること）を検証する（T6-11・T6-12、D105）。
#[doc(hidden)]
pub fn ensure_no_symlink_components(root: &Path, rel: &str) -> Result<PathBuf, ProjectError> {
    ensure_components(root, rel, true)
}

/// [`ensure_no_symlink_components`] と同じ検証を、途中のディレクトリだけに行う。ロックファイルのように、
/// ほかのスレッドやプロセスがいつでも作って消すファイルに使う（検証の途中でファイルが無くなると、
/// リンク先の無いシンボリックリンクと区別できず、誤って拒否するため）。
#[doc(hidden)]
pub fn ensure_no_symlink_parents(root: &Path, rel: &str) -> Result<PathBuf, ProjectError> {
    ensure_components(root, rel, false)
}

fn ensure_components(root: &Path, rel: &str, check_file: bool) -> Result<PathBuf, ProjectError> {
    let rel_path = Path::new(rel);
    let full = root.join(rel_path);
    match full.parent() {
        Some(parent) if !check_file => ensure_inside_root(root, parent)?,
        _ => ensure_inside_root(root, &full)?,
    }
    let components: Vec<_> = rel_path.components().collect();
    if components.is_empty() {
        return Err(ProjectError::Refused(
            "相対パスが空のため読み書きできません".to_owned(),
        ));
    }
    let mut cur = root.to_path_buf();
    let last_idx = components.len() - 1;
    for (idx, comp) in components.into_iter().enumerate() {
        let Component::Normal(seg) = comp else {
            return Err(ProjectError::Refused(format!(
                "安全でないパス {rel} のため読み書きできません"
            )));
        };
        if idx == last_idx && !check_file {
            break;
        }
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(ProjectError::Refused(format!(
                        "{rel}（または途中のフォルダ）がシンボリックリンクのため読み書きできません"
                    )));
                }
                if idx < last_idx {
                    if !meta.is_dir() {
                        return Err(ProjectError::Refused(format!(
                            "{rel} の親パスがフォルダではないため読み書きできません"
                        )));
                    }
                } else if !meta.file_type().is_file() {
                    return Err(ProjectError::Refused(format!(
                        "{rel} が通常ファイルではないため読み書きできません"
                    )));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // 未作成の親ディレクトリ・新規ファイルは許容する。
            }
            Err(source) => return Err(ProjectError::Io { path: cur, source }),
        }
    }
    Ok(full)
}

/// 複数プロセス・複数スレッドからの実制作 YAML（`notes/comments.yaml`・`i18n/<lang>.yaml`）
/// 同時更新を直列化するアドバイザリロック（作品フォルダ外の一時ディレクトリに配置し監視ノイズを避ける）。
#[doc(hidden)]
pub struct ProductionFileLock {
    path: PathBuf,
}

impl Drop for ProductionFileLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn lock_key_hex(root: &Path, rel: &str) -> String {
    let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let key = format!(
        "{}\0{}",
        canonical.to_string_lossy(),
        rel.to_ascii_lowercase()
    );
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for &b in key.as_bytes() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 ^= u64::from(b.wrapping_add(0x5a));
        h2 = h2.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h1:016x}{h2:016x}")
}

#[doc(hidden)]
pub fn acquire_production_file_lock(
    root: &Path,
    rel: &str,
) -> Result<ProductionFileLock, ProjectError> {
    let lock_dir = std::env::temp_dir().join("scn-studio-locks");
    fs::create_dir_all(&lock_dir).map_err(|source| ProjectError::Write {
        path: lock_dir.clone(),
        source,
    })?;
    let lock_path = lock_dir.join(format!("{}.lock", lock_key_hex(root, rel)));
    create_lock_file(
        &lock_path,
        &format!("{rel} への同時書き込みロック待ちがタイムアウトしました"),
    )?;
    Ok(ProductionFileLock { path: lock_path })
}

/// ロックファイルを新しく作る。ほかのスレッドやプロセスのロックファイルがあれば、無くなるまで待つ（最長5秒。
/// 超えたら `timeout_message` で拒否する）。異常終了などで30秒以上残っているものは消す。
///
/// `create_new` は最後の要素のシンボリックリンクをたどらずに失敗するので、リンク先には書かない。
pub(crate) fn create_lock_file(
    lock_path: &Path,
    timeout_message: &str,
) -> Result<(), ProjectError> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut denied_since: Option<Instant> = None;
    loop {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(lock_path)
        {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                denied_since = None;
                if let Ok(meta) = fs::symlink_metadata(lock_path) {
                    if !meta.file_type().is_file() {
                        return Err(ProjectError::Refused(format!(
                            "{} が通常ファイルではないため、同時書き込みを防ぐロックを取得できません",
                            lock_path.display()
                        )));
                    }
                    // 消せなければ（フォルダに書けないなど）、下の期限まで待って拒否する。
                    if let Ok(modified) = meta.modified()
                        && modified.elapsed().unwrap_or_default() > Duration::from_secs(30)
                        && fs::remove_file(lock_path).is_ok()
                    {
                        continue;
                    }
                }
                if Instant::now() >= deadline {
                    return Err(ProjectError::Refused(timeout_message.to_owned()));
                }
            }
            // Windows では、消している途中のファイルと同じ名前で作ると、すでにある場合とは別の「アクセス拒否」に
            // なる。短い間だけ待ち、続くなら本当に書けないフォルダとみなす。
            Err(e)
                if cfg!(windows)
                    && e.kind() == io::ErrorKind::PermissionDenied
                    && denied_since.get_or_insert_with(Instant::now).elapsed()
                        < Duration::from_secs(1) => {}
            Err(source) => {
                return Err(ProjectError::Write {
                    path: lock_path.to_owned(),
                    source,
                });
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// YAML テキスト内に手書き `#` コメントが含まれるか保守的に判定する（再書込前の注意喚起用）。
/// YAML の仕様に合わせ、クォート開始はスカラー先頭（行頭・空白・`:`・`,`・`[`・`{`・`-` 直後）のみとみなし、
/// 英文中のアポストロフィ（`Don't go # reviewer` 等）で誤判定しない。
#[doc(hidden)]
pub fn has_yaml_comments(text: &str) -> bool {
    let body = without_bom(text);
    for line in body.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            return true;
        }
        let mut in_single = false;
        let mut in_double = false;
        let mut escaped = false;
        let mut prev_ws = true;
        let mut can_start_quote = true;
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            if in_double {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_double = false;
                }
                prev_ws = false;
                can_start_quote = false;
                continue;
            }
            if in_single {
                if ch == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                    } else {
                        in_single = false;
                    }
                }
                prev_ws = false;
                can_start_quote = false;
                continue;
            }
            match ch {
                '\'' if can_start_quote => {
                    in_single = true;
                    prev_ws = false;
                    can_start_quote = false;
                }
                '"' if can_start_quote => {
                    in_double = true;
                    prev_ws = false;
                    can_start_quote = false;
                }
                '#' if prev_ws => return true,
                c if c.is_whitespace() => {
                    prev_ws = true;
                    can_start_quote = true;
                }
                ':' | ',' | '[' | '{' | '-' => {
                    prev_ws = false;
                    can_start_quote = true;
                }
                _ => {
                    prev_ws = false;
                    can_start_quote = false;
                }
            }
        }
    }
    false
}

/// 既存メモがある行への AI 収録演技メモ採用方式（T6-12、D105）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentAdoptMode {
    /// 既存メモがある行はスキップ（既定の安全動作）。
    #[default]
    SkipIfExists,
    /// 既存メモの末尾に冪等追記マージ（既存 `kind` を維持し、人間メモ混在時は `ai-edited`）。
    Append,
    /// 明示確認のうえで新メモ（`kind: 収録`）へ置換。
    Replace,
}

/// AI 提案の収録演技メモ（感情・テンポ・本文）を、`script.rs` の `[収録]` と二重角括弧にならない形へ整形する（T6-12、D105）。
/// 例：`（照れ隠し・少し間を置いて）語尾を弱めに、視線を逸らす感じで`
pub fn format_acting_note(emotion: Option<&str>, tempo: Option<&str>, note: &str) -> String {
    let mut tags: Vec<&str> = Vec::new();
    if let Some(e) = emotion.map(str::trim).filter(|s| !s.is_empty()) {
        tags.push(e);
    }
    if let Some(t) = tempo.map(str::trim).filter(|s| !s.is_empty()) {
        tags.push(t);
    }
    let body = note.trim();
    if tags.is_empty() {
        return body.to_owned();
    }
    let joined = tags.join("・");
    if body.is_empty() {
        format!("（{joined}）")
    } else {
        format!("（{joined}）{body}")
    }
}

fn normalize_note_segment(s: &str) -> String {
    let trimmed = s.trim();
    let stripped = trimmed
        .strip_prefix("【収録】")
        .or_else(|| trimmed.strip_prefix("[収録]"))
        .unwrap_or(trimmed)
        .trim();
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 既存コメントへ AI 収録演技メモを冪等に追記マージする（T6-12、D105）。
/// 既に同一内容が含まれている場合は `None` を返す（重複追記を防止）。
pub fn merge_append_comment(
    existing: &LineComment,
    addition: &str,
) -> Option<(String, Option<String>)> {
    let add_clean = addition.trim();
    if add_clean.is_empty() {
        return None;
    }
    let add_norm = normalize_note_segment(add_clean);
    if add_norm.is_empty() {
        return None;
    }
    let full_existing_norm = normalize_note_segment(&existing.text);
    if full_existing_norm == add_norm {
        return None;
    }
    for line in existing.text.lines() {
        if normalize_note_segment(line) == add_norm {
            return None;
        }
    }
    let base = existing.text.trim_end();
    let (merged_text, merged_kind) = match existing.kind.as_deref().map(str::trim) {
        Some("収録") => (format!("{base}\n{add_clean}"), Some("収録".to_owned())),
        Some(other) if !other.is_empty() => (
            format!("{base}\n【収録】{add_clean}"),
            Some(other.to_owned()),
        ),
        _ => (
            format!("{base}\n【収録】{add_clean}"),
            Some("収録".to_owned()),
        ),
    };
    Some((merged_text, merged_kind))
}

/// 行コメント 1 件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineComment {
    pub text: String,
    /// 任意の分類（例：`演出`・`収録`・`メモ`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// 最終更新時刻（UTC ISO 8601）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// 読み込んだ行コメント一覧。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CommentsData {
    pub comments: BTreeMap<String, LineComment>,
    /// ファイルが読めない・YAML が壊れているときの説明。
    pub problem: Option<String>,
    /// YAML に手書きの `#` コメントが含まれていたか（再書込時の注意表示用。T6-12）。
    #[serde(default)]
    pub has_comments: bool,
}

/// 書き戻し用に元の表現（空項目・未知キー含む）を保持した 1 件。
#[derive(Debug, Clone)]
enum StoredComment {
    /// `k3f9:` のように値が空（null）の項目。他行の保存で消さずに往復保持する。
    Null,
    Entry {
        comment: LineComment,
        /// 未知の拡張キー（将来のフィールド等を失わずに往復する）。
        extra: YamlMapping,
    },
}

impl StoredComment {
    fn active_comment(&self) -> Option<&LineComment> {
        match self {
            Self::Null => None,
            Self::Entry { comment, .. } if !comment.text.trim().is_empty() => Some(comment),
            Self::Entry { .. } => None,
        }
    }

    fn extra(&self) -> Option<&YamlMapping> {
        match self {
            Self::Null => None,
            Self::Entry { extra, .. } => Some(extra),
        }
    }
}

/// 行IDを正規化する（先頭の任意 `^` を外し、安全な識別子か検証する）。
#[doc(hidden)]
pub fn normalize_line_id(raw: &str) -> Result<String, ProjectError> {
    let trimmed = raw.trim();
    let bare = trimmed.strip_prefix('^').unwrap_or(trimmed);
    if bare.is_empty()
        || bare.len() > 64
        || !bare
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(ProjectError::Refused(format!(
            "行IDの形が正しくありません：{raw}"
        )));
    }
    Ok(bare.to_owned())
}

/// YAML のマップを、キーの型変換なし（生文字列）・重複検知ありで読み込む。
pub(crate) struct RawStringMap(pub(crate) Vec<(String, RawEntryValue)>);

#[derive(Debug, Clone)]
pub(crate) enum RawEntryValue {
    Null,
    Scalar(String),
    Map(Vec<(String, Yaml)>),
}

impl<'de> Deserialize<'de> for RawEntryValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct EntryVisitor;

        impl<'de> Visitor<'de> for EntryVisitor {
            type Value = RawEntryValue;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("文字列、null、またはマップ")
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(RawEntryValue::Null)
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(RawEntryValue::Null)
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(RawEntryValue::Scalar(v.to_owned()))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(RawEntryValue::Scalar(v))
            }

            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(RawEntryValue::Scalar(v.to_string()))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(RawEntryValue::Scalar(v.to_string()))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(RawEntryValue::Scalar(v.to_string()))
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(RawEntryValue::Scalar(v.to_string()))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut pairs = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, Yaml>()? {
                    pairs.push((k, v));
                }
                Ok(RawEntryValue::Map(pairs))
            }
        }

        deserializer.deserialize_any(EntryVisitor)
    }
}

impl<'de> Deserialize<'de> for RawStringMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MapVisitor;

        impl<'de> Visitor<'de> for MapVisitor {
            type Value = RawStringMap;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("行IDをキーにしたマップ")
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(RawStringMap(Vec::new()))
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(RawStringMap(Vec::new()))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, RawEntryValue>()? {
                    entries.push((k, v));
                }
                Ok(RawStringMap(entries))
            }
        }

        deserializer.deserialize_any(MapVisitor)
    }
}

/// `yaml_serde::Value` のスカラー値を文字列へ変換する。
pub(crate) fn yaml_scalar_text(v: &Yaml) -> Option<String> {
    match v {
        Yaml::String(s) => Some(s.clone()),
        Yaml::Number(n) => Some(n.to_string()),
        Yaml::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn parse_stored_comments(text: &str) -> Result<BTreeMap<String, StoredComment>, String> {
    let body = without_bom(text);
    if body.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    // 全体の `.trim()` は行わず、`yaml_serde` に渡して `|+` ブロック末尾改行を保つ。
    let RawStringMap(entries) = yaml_serde::from_str::<RawStringMap>(body)
        .map_err(|e| format!("{COMMENTS_FILE} を読めません：{e}"))?;
    let mut out = BTreeMap::new();
    for (raw_key, v) in entries {
        let key = normalize_line_id(&raw_key).map_err(|e| e.to_string())?;
        if out.contains_key(&key) {
            return Err(format!(
                "{COMMENTS_FILE} に同じ行ID ^{key} が重複しています"
            ));
        }
        let stored = match v {
            RawEntryValue::Null => StoredComment::Null,
            RawEntryValue::Scalar(s) => StoredComment::Entry {
                comment: LineComment {
                    text: s,
                    kind: None,
                    updated_at: None,
                },
                extra: YamlMapping::new(),
            },
            RawEntryValue::Map(pairs) => {
                let mut seen_fields = BTreeSet::new();
                let mut text_val: Option<String> = None;
                let mut kind_val: Option<String> = None;
                let mut updated_val: Option<String> = None;
                let mut extra = YamlMapping::new();
                for (k, val) in pairs {
                    if !seen_fields.insert(k.clone()) {
                        return Err(format!(
                            "{COMMENTS_FILE} の ^{key} に項目 {k} が重複しています"
                        ));
                    }
                    match k.as_str() {
                        "text" => {
                            let s = yaml_scalar_text(&val).ok_or_else(|| {
                                format!("{COMMENTS_FILE} の ^{key} に text（文字列）がありません")
                            })?;
                            text_val = Some(s);
                        }
                        "kind" => {
                            if !val.is_null() {
                                let s = yaml_scalar_text(&val).ok_or_else(|| {
                                    format!(
                                        "{COMMENTS_FILE} の ^{key} の kind は文字列にしてください"
                                    )
                                })?;
                                let t = s.trim();
                                if !t.is_empty() {
                                    kind_val = Some(t.to_owned());
                                }
                            }
                        }
                        "updated_at" => {
                            if !val.is_null() {
                                let s = yaml_scalar_text(&val).ok_or_else(|| {
                                    format!(
                                        "{COMMENTS_FILE} の ^{key} の updated_at は文字列にしてください"
                                    )
                                })?;
                                updated_val = Some(s);
                            }
                        }
                        _ => {
                            extra.insert(Yaml::String(k), val);
                        }
                    }
                }
                let text = text_val.ok_or_else(|| {
                    format!("{COMMENTS_FILE} の ^{key} に text（文字列）がありません")
                })?;
                StoredComment::Entry {
                    comment: LineComment {
                        text,
                        kind: kind_val,
                        updated_at: updated_val,
                    },
                    extra,
                }
            }
        };
        out.insert(key, stored);
    }
    Ok(out)
}

/// `notes/comments.yaml` のテキストを解析する。
pub fn parse_comments(text: &str) -> Result<BTreeMap<String, LineComment>, String> {
    Ok(parse_stored_comments(text)?
        .into_iter()
        .filter_map(|(k, v)| v.active_comment().cloned().map(|c| (k, c)))
        .collect())
}

/// 作品フォルダの `notes/comments.yaml` を読み込み、生テキストも一緒に返す（トランザクション検証用）。
#[doc(hidden)]
pub fn read_comments_with_raw(root: &Path) -> (CommentsData, Option<String>) {
    let path = match ensure_no_symlink_components(root, COMMENTS_FILE) {
        Ok(p) => p,
        Err(e) => {
            return (
                CommentsData {
                    comments: BTreeMap::new(),
                    problem: Some(e.to_string()),
                    has_comments: false,
                },
                None,
            );
        }
    };
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (CommentsData::default(), None),
        Err(e) => {
            return (
                CommentsData {
                    comments: BTreeMap::new(),
                    problem: Some(format!("{COMMENTS_FILE} を読めません：{e}")),
                    has_comments: false,
                },
                None,
            );
        }
    };
    let has_comments = has_yaml_comments(&text);
    let data = match parse_comments(&text) {
        Ok(comments) => CommentsData {
            comments,
            problem: None,
            has_comments,
        },
        Err(problem) => CommentsData {
            comments: BTreeMap::new(),
            problem: Some(problem),
            has_comments,
        },
    };
    (data, Some(text))
}

/// 作品フォルダの `notes/comments.yaml` を読む（無ければ空）。
/// ファイルが壊れていてもパニックせず `problem` へ記録して返す。
pub fn read_comments(root: &Path) -> CommentsData {
    read_comments_with_raw(root).0
}

fn serialize_stored_comments(
    map: &BTreeMap<String, StoredComment>,
    has_bom: bool,
    crlf: bool,
) -> Result<String, ProjectError> {
    let mut text = if map.is_empty() {
        "{}\n".to_owned()
    } else {
        let mut root_map = YamlMapping::new();
        for (k, stored) in map {
            match stored {
                StoredComment::Null => {
                    root_map.insert(Yaml::String(k.clone()), Yaml::Null);
                }
                StoredComment::Entry { comment, extra } => {
                    let mut inner = YamlMapping::new();
                    inner.insert(
                        Yaml::String("text".to_owned()),
                        Yaml::String(comment.text.clone()),
                    );
                    if let Some(kind) = &comment.kind {
                        inner.insert(Yaml::String("kind".to_owned()), Yaml::String(kind.clone()));
                    }
                    if let Some(updated_at) = &comment.updated_at {
                        inner.insert(
                            Yaml::String("updated_at".to_owned()),
                            Yaml::String(updated_at.clone()),
                        );
                    }
                    for (ek, ev) in extra {
                        inner.insert(ek.clone(), ev.clone());
                    }
                    root_map.insert(Yaml::String(k.clone()), Yaml::Mapping(inner));
                }
            }
        }
        let mut s = yaml_serde::to_string(&Yaml::Mapping(root_map))
            .map_err(|e| ProjectError::Refused(e.to_string()))?;
        if !s.ends_with('\n') {
            s.push('\n');
        }
        s
    };
    if crlf {
        text = text.replace('\n', "\r\n");
    }
    if has_bom {
        text.insert(0, '\u{feff}');
    }
    Ok(text)
}

/// 行IDに対するコメントを保存する（`text` が空白のみなら削除）。
/// 既存ファイルが壊れている場合は上書きを拒否する。ファイルが無い状態で削除しても空ファイルは作らない。
pub fn set_comment(
    root: &Path,
    line_id: &str,
    text: &str,
    kind: Option<&str>,
) -> Result<CommentsData, ProjectError> {
    let _lock = acquire_production_file_lock(root, COMMENTS_FILE)?;
    Ok(set_comment_with_options(root, line_id, text, kind, None)?.data)
}

/// コメントの単発更新結果（ワークスペースの監視抑止・出自記録・ロールバック用）。
#[doc(hidden)]
pub struct CommentWriteOutcome {
    pub data: CommentsData,
    pub key: String,
    pub previous: Option<LineComment>,
    pub before: Option<String>,
    pub written: Option<String>,
}

/// コメントを保存し、楽観的競合検知と更新前後テキストを返す（T6-12、D105）。
#[doc(hidden)]
pub fn set_comment_with_options(
    root: &Path,
    line_id: &str,
    text: &str,
    kind: Option<&str>,
    expected_current: Option<Option<(&str, Option<&str>)>>,
) -> Result<CommentWriteOutcome, ProjectError> {
    let key = normalize_line_id(line_id)?;
    let path = ensure_no_symlink_components(root, COMMENTS_FILE)?;

    let (existed, before, has_bom, crlf, mut map) = match fs::read_to_string(&path) {
        Ok(existing) => {
            let has_bom = existing.starts_with('\u{feff}');
            let crlf = existing.contains("\r\n");
            let parsed = parse_stored_comments(&existing).map_err(|msg| {
                ProjectError::Refused(format!(
                    "{COMMENTS_FILE} が壊れているため上書きできません：{msg}"
                ))
            })?;
            (true, Some(existing), has_bom, crlf, parsed)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            (false, None, false, false, BTreeMap::new())
        }
        Err(source) => return Err(ProjectError::Io { path, source }),
    };

    let previous = map.get(&key).and_then(|s| s.active_comment().cloned());
    if let Some(expected) = expected_current {
        let current_pair = previous
            .as_ref()
            .map(|c| (c.text.as_str(), c.kind.as_deref()));
        let matches = match (expected, current_pair) {
            (None, None) => true,
            (Some((et, ek)), Some((ct, ck))) => et == ct && ek == ck,
            _ => false,
        };
        if !matches {
            return Err(ProjectError::Refused(format!(
                "行 ^{key} の行コメントが別の操作で更新されているため保存を中止しました。最新の内容を確認してください"
            )));
        }
    }

    let clean_text = text.trim();
    if clean_text.is_empty() {
        if !existed {
            return Ok(CommentWriteOutcome {
                data: CommentsData::default(),
                key,
                previous,
                before: None,
                written: None,
            });
        }
        map.remove(&key);
    } else {
        let clean_kind = kind
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let extra = map
            .get(&key)
            .and_then(|prev| prev.extra().cloned())
            .unwrap_or_default();
        map.insert(
            key.clone(),
            StoredComment::Entry {
                comment: LineComment {
                    text: clean_text.to_owned(),
                    kind: clean_kind,
                    updated_at: Some(timestamp_now()),
                },
                extra,
            },
        );
    }

    if let Some(dir) = path.parent() {
        ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    ensure_no_symlink_components(root, COMMENTS_FILE)?;
    let out = serialize_stored_comments(&map, has_bom, crlf)?;
    write_source(root, COMMENTS_FILE, &out)?;
    let comments = map
        .into_iter()
        .filter_map(|(k, v)| v.active_comment().cloned().map(|c| (k, c)))
        .collect();
    Ok(CommentWriteOutcome {
        data: CommentsData {
            comments,
            problem: None,
            has_comments: false,
        },
        key,
        previous,
        before,
        written: Some(out),
    })
}

/// 複数行コメントを 1 回の原子的置換で書き込む（`Workspace::adopt_comments` 専用。呼び出し元でロック保持必須。T6-12、D105）。
#[doc(hidden)]
pub fn apply_comments_batch(
    root: &Path,
    updates: &[(String, String, Option<String>)],
    expected_before: Option<Option<&str>>,
) -> Result<(CommentsData, Option<String>, String), ProjectError> {
    let path = ensure_no_symlink_components(root, COMMENTS_FILE)?;
    let (before, has_bom, crlf, mut map) = match fs::read_to_string(&path) {
        Ok(existing) => {
            if let Some(expected) = expected_before
                && expected != Some(existing.as_str())
            {
                return Err(ProjectError::Refused(format!(
                    "{COMMENTS_FILE} が検証後に外部で変更されたため採用を中止しました。最新の内容を確認してやり直してください"
                )));
            }
            let has_bom = existing.starts_with('\u{feff}');
            let crlf = existing.contains("\r\n");
            let parsed = parse_stored_comments(&existing).map_err(|msg| {
                ProjectError::Refused(format!(
                    "{COMMENTS_FILE} が壊れているため上書きできません：{msg}"
                ))
            })?;
            (Some(existing), has_bom, crlf, parsed)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if let Some(expected) = expected_before
                && expected.is_some()
            {
                return Err(ProjectError::Refused(format!(
                    "{COMMENTS_FILE} が検証後に削除されたため採用を中止しました。最新の内容を確認してやり直してください"
                )));
            }
            (None, false, false, BTreeMap::new())
        }
        Err(source) => return Err(ProjectError::Io { path, source }),
    };

    let now = timestamp_now();
    for (raw_id, text, kind) in updates {
        let key = normalize_line_id(raw_id)?;
        let clean_text = text.trim();
        if clean_text.is_empty() {
            continue;
        }
        let clean_kind = kind
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let extra = map
            .get(&key)
            .and_then(|prev| prev.extra().cloned())
            .unwrap_or_default();
        map.insert(
            key,
            StoredComment::Entry {
                comment: LineComment {
                    text: clean_text.to_owned(),
                    kind: clean_kind,
                    updated_at: Some(now.clone()),
                },
                extra,
            },
        );
    }

    if let Some(dir) = path.parent() {
        ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    ensure_no_symlink_components(root, COMMENTS_FILE)?;
    let out = serialize_stored_comments(&map, has_bom, crlf)?;
    write_source(root, COMMENTS_FILE, &out)?;
    let comments = map
        .into_iter()
        .filter_map(|(k, v)| v.active_comment().cloned().map(|c| (k, c)))
        .collect();
    Ok((
        CommentsData {
            comments,
            problem: None,
            has_comments: false,
        },
        before,
        out,
    ))
}

/// 行IDのコメントを削除する（`set_comment(root, line_id, "", None)` と同等）。
pub fn remove_comment(root: &Path, line_id: &str) -> Result<CommentsData, ProjectError> {
    set_comment(root, line_id, "", None)
}
