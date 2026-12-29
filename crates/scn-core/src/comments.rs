//! 行IDベースの行コメント（演出・収録メモ。T5-15、D101、X9）。
//!
//! `.scn` 本文を汚さずに作品フォルダの `notes/comments.yaml` へ保存する（テキスト正本）。
//! 行ID（`^` を除いた値）をキーとした YAML マップで、手編集のしやすい文字列短縮形
//! （`k3f9: 少し抑えめに`）と構造化形（`k3f9: { text: ..., kind: 演出, updated_at: ... }`）の
//! どちらでも読み込める。
//!
//! - キーは YAML 1.2 の暗黙の型変換（`0x1a2b`・`0o1234`・`12e4`・`null` 等）を避けて生の文字列として読む。
//! - 壊れた YAML や正規化後の重複キー（`a001` と `^a001`）は黙って上書きせず拒否する。
//! - 更新時は既存の BOM・改行（CRLF）・複数行末尾改行・未知の拡張キーを保持する。

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use yaml_serde::{Mapping as YamlMapping, Value as Yaml};

use crate::project::{ProjectError, ensure_inside_root, without_bom, write_source};
use crate::provenance::now as timestamp_now;

/// 行コメントの保存先（作品フォルダからの相対パス）。
pub const COMMENTS_FILE: &str = "notes/comments.yaml";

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
}

/// 書き戻し用に元の表現（未知キー含む）を保持した 1 件。
#[derive(Debug, Clone)]
struct StoredComment {
    comment: LineComment,
    /// 未知の拡張キー（将来のフィールド等を失わずに往復する）。
    extra: YamlMapping,
}

/// 行IDを正規化する（先頭の任意 `^` を外し、安全な識別子か検証する）。
pub(crate) fn normalize_line_id(raw: &str) -> Result<String, ProjectError> {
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
            RawEntryValue::Null => continue,
            RawEntryValue::Scalar(s) => StoredComment {
                comment: LineComment {
                    text: s,
                    kind: None,
                    updated_at: None,
                },
                extra: YamlMapping::new(),
            },
            RawEntryValue::Map(pairs) => {
                let mut text_val: Option<String> = None;
                let mut kind_val: Option<String> = None;
                let mut updated_val: Option<String> = None;
                let mut extra = YamlMapping::new();
                for (k, val) in pairs {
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
                StoredComment {
                    comment: LineComment {
                        text,
                        kind: kind_val,
                        updated_at: updated_val,
                    },
                    extra,
                }
            }
        };
        if !stored.comment.text.trim().is_empty() {
            out.insert(key, stored);
        }
    }
    Ok(out)
}

/// `notes/comments.yaml` のテキストを解析する。
pub fn parse_comments(text: &str) -> Result<BTreeMap<String, LineComment>, String> {
    Ok(parse_stored_comments(text)?
        .into_iter()
        .map(|(k, v)| (k, v.comment))
        .collect())
}

/// 作品フォルダの `notes/comments.yaml` を読む（無ければ空）。
/// ファイルが壊れていてもパニックせず `problem` へ記録して返す。
pub fn read_comments(root: &Path) -> CommentsData {
    let path = root.join(COMMENTS_FILE);
    if let Err(e) = ensure_inside_root(root, &path) {
        return CommentsData {
            comments: BTreeMap::new(),
            problem: Some(e.to_string()),
        };
    }
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return CommentsData::default(),
        Err(e) => {
            return CommentsData {
                comments: BTreeMap::new(),
                problem: Some(format!("{COMMENTS_FILE} を読めません：{e}")),
            };
        }
    };
    match parse_comments(&text) {
        Ok(comments) => CommentsData {
            comments,
            problem: None,
        },
        Err(problem) => CommentsData {
            comments: BTreeMap::new(),
            problem: Some(problem),
        },
    }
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
            let mut inner = YamlMapping::new();
            inner.insert(
                Yaml::String("text".to_owned()),
                Yaml::String(stored.comment.text.clone()),
            );
            if let Some(kind) = &stored.comment.kind {
                inner.insert(Yaml::String("kind".to_owned()), Yaml::String(kind.clone()));
            }
            if let Some(updated_at) = &stored.comment.updated_at {
                inner.insert(
                    Yaml::String("updated_at".to_owned()),
                    Yaml::String(updated_at.clone()),
                );
            }
            for (ek, ev) in &stored.extra {
                inner.insert(ek.clone(), ev.clone());
            }
            root_map.insert(Yaml::String(k.clone()), Yaml::Mapping(inner));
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
    Ok(set_comment_with_text(root, line_id, text, kind)?.0)
}

/// コメントを保存し、結果と実際にディスクへ書いたテキスト（未作成なら `None`）を返す。
pub(crate) fn set_comment_with_text(
    root: &Path,
    line_id: &str,
    text: &str,
    kind: Option<&str>,
) -> Result<(CommentsData, Option<String>), ProjectError> {
    let key = normalize_line_id(line_id)?;
    let path = root.join(COMMENTS_FILE);
    ensure_inside_root(root, &path)?;

    let (existed, has_bom, crlf, mut map) = match fs::read_to_string(&path) {
        Ok(existing) => {
            let has_bom = existing.starts_with('\u{feff}');
            let crlf = existing.contains("\r\n");
            let parsed = parse_stored_comments(&existing).map_err(|msg| {
                ProjectError::Refused(format!(
                    "{COMMENTS_FILE} が壊れているため上書きできません：{msg}"
                ))
            })?;
            (true, has_bom, crlf, parsed)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (false, false, false, BTreeMap::new()),
        Err(source) => return Err(ProjectError::Io { path, source }),
    };

    let clean_text = text.trim();
    if clean_text.is_empty() {
        if !existed {
            return Ok((CommentsData::default(), None));
        }
        map.remove(&key);
    } else {
        let clean_kind = kind
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let extra = map
            .get(&key)
            .map(|prev| prev.extra.clone())
            .unwrap_or_default();
        map.insert(
            key,
            StoredComment {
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
    ensure_inside_root(root, &path)?;
    let out = serialize_stored_comments(&map, has_bom, crlf)?;
    write_source(root, COMMENTS_FILE, &out)?;
    let comments = map.into_iter().map(|(k, v)| (k, v.comment)).collect();
    Ok((
        CommentsData {
            comments,
            problem: None,
        },
        Some(out),
    ))
}

/// 行IDのコメントを削除する（`set_comment(root, line_id, "", None)` と同等）。
pub fn remove_comment(root: &Path, line_id: &str) -> Result<CommentsData, ProjectError> {
    set_comment(root, line_id, "", None)
}
