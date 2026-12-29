//! 行IDベースの多言語翻訳（`i18n/<lang>.yaml`。T5-15、D101、X9）。
//!
//! 翻訳ファイルは作品フォルダの `i18n/<lang>.yaml` に置き、行ID（`^` なし）→ 訳文のマップで管理する。
//! 手編集しやすい `k3f9: "Hello"` 形式を正としつつ、将来の拡張に備えて
//! `k3f9: { text: "Hello", source_hash: "..." }` 形式も読み込み、更新時に既存メタ情報・BOM・CRLF・
//! 複数行末尾改行を保持する。壊れた YAML や重複キーは黙って上書きせず拒否する。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;
use yaml_serde::{Mapping as YamlMapping, Value as Yaml};

use crate::comments::{RawEntryValue, RawStringMap, normalize_line_id, yaml_scalar_text};
use crate::ir::{Ir, Op};
use crate::project::{ProjectError, ensure_inside_root, without_bom, write_source};

/// 翻訳ファイルの置き場所（作品フォルダからの相対ディレクトリ）。
pub const I18N_DIR: &str = "i18n";

/// Windows 予約デバイス名（ファイル名ステムとして拒否する）。
const WINDOWS_RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Windows の予約デバイス名か判定する（大文字小文字を区別しない）。
pub(crate) fn is_windows_reserved_name(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    WINDOWS_RESERVED.contains(&lower.as_str())
}

/// 言語コード（例：`en`・`zh-CN`・`ko`）が安全なファイル名ステムか検証する。
pub fn is_valid_lang(lang: &str) -> bool {
    let bytes = lang.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    if bytes.len() > 32 || !first.is_ascii_alphanumeric() {
        return false;
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
    {
        return false;
    }
    !is_windows_reserved_name(lang)
}

pub(crate) fn lang_rel_path(lang: &str) -> Result<String, ProjectError> {
    if !is_valid_lang(lang) {
        return Err(ProjectError::Refused(format!(
            "言語コードの形が正しくありません（英数字と - / _ で 32 文字以内）：{lang}"
        )));
    }
    Ok(format!("{I18N_DIR}/{lang}.yaml"))
}

/// 翻訳ファイルの中身。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TranslationFile {
    pub lang: String,
    pub entries: BTreeMap<String, String>,
    pub problem: Option<String>,
}

/// 書き戻し用に元の構造（`{ text, source_hash, ... }` や null プレースホルダ等）を保持する 1 件。
#[derive(Debug, Clone)]
enum StoredTranslation {
    /// 未訳プレースホルダ（`a001:`）。他の行を保存しても勝手に消さない。
    Null,
    /// 平文文字列（`k3f9: "Hello"`）。
    Plain(String),
    /// 構造化マップ（`k3f9: { text: "Hello", source_hash: "..." }`）。
    Structured { text: String, extra: YamlMapping },
}

impl StoredTranslation {
    fn text(&self) -> Option<&str> {
        match self {
            Self::Null => None,
            Self::Plain(s) | Self::Structured { text: s, .. } if !s.is_empty() => Some(s),
            _ => None,
        }
    }
}

/// シーンごとの翻訳進捗。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SceneTranslationProgress {
    pub scene_id: String,
    pub title: String,
    pub file: String,
    pub total: usize,
    pub translated: usize,
}

/// 言語ごとの翻訳状況サマリ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TranslationStatus {
    pub lang: String,
    pub total_lines: usize,
    pub translated_lines: usize,
    pub untranslated_lines: usize,
    /// 本文に存在しない行ID（削除・分割済みの孤立キー）。
    pub orphan_ids: Vec<String>,
    pub scenes: Vec<SceneTranslationProgress>,
    pub problem: Option<String>,
}

/// 作品フォルダ `i18n/` に存在する言語コードの一覧（ソート済み）。
pub fn list_languages(root: &Path) -> Result<Vec<String>, ProjectError> {
    let dir = root.join(I18N_DIR);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    ensure_inside_root(root, &dir)?;
    let read_dir = fs::read_dir(&dir).map_err(|source| ProjectError::Io {
        path: dir.clone(),
        source,
    })?;
    let mut langs = BTreeSet::new();
    for entry in read_dir {
        let entry = entry.map_err(|source| ProjectError::Io {
            path: dir.clone(),
            source,
        })?;
        let path = entry.path();
        if ensure_inside_root(root, &path).is_err() || !path.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("yaml") {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            && is_valid_lang(stem)
        {
            langs.insert(stem.to_owned());
        }
    }
    Ok(langs.into_iter().collect())
}

fn parse_stored_translations(
    lang: &str,
    text: &str,
) -> Result<BTreeMap<String, StoredTranslation>, String> {
    let body = without_bom(text);
    if body.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let rel = format!("{I18N_DIR}/{lang}.yaml");
    // 全体の `.trim()` はせず、`yaml_serde` へ渡して `|+` ブロック末尾改行を保持する。
    let RawStringMap(entries) = yaml_serde::from_str::<RawStringMap>(body)
        .map_err(|e| format!("{rel} を読めません：{e}"))?;
    let mut out = BTreeMap::new();
    for (raw_key, v) in entries {
        let key = normalize_line_id(&raw_key).map_err(|e| e.to_string())?;
        if out.contains_key(&key) {
            return Err(format!("{rel} に同じ行ID ^{key} が重複しています"));
        }
        let stored = match v {
            RawEntryValue::Null => StoredTranslation::Null,
            RawEntryValue::Scalar(s) => StoredTranslation::Plain(s),
            RawEntryValue::Map(pairs) => {
                let mut text_val: Option<String> = None;
                let mut extra = YamlMapping::new();
                for (k, val) in pairs {
                    if k == "text" {
                        let s = yaml_scalar_text(&val).ok_or_else(|| {
                            format!("{rel} の ^{key} に text（文字列）がありません")
                        })?;
                        text_val = Some(s);
                    } else {
                        extra.insert(Yaml::String(k), val);
                    }
                }
                let text = text_val
                    .ok_or_else(|| format!("{rel} の ^{key} に text（文字列）がありません"))?;
                StoredTranslation::Structured { text, extra }
            }
        };
        out.insert(key, stored);
    }
    Ok(out)
}

/// 翻訳 YAML のテキストを解析する。
pub fn parse_translations(lang: &str, text: &str) -> Result<BTreeMap<String, String>, String> {
    Ok(parse_stored_translations(lang, text)?
        .into_iter()
        .filter_map(|(k, v)| v.text().map(|s| (k, s.to_owned())))
        .collect())
}

/// 指定言語の翻訳ファイルを読む（無ければ空）。
pub fn read_translations(root: &Path, lang: &str) -> Result<TranslationFile, ProjectError> {
    let rel = lang_rel_path(lang)?;
    let path = root.join(&rel);
    ensure_inside_root(root, &path)?;
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(TranslationFile {
                lang: lang.to_owned(),
                entries: BTreeMap::new(),
                problem: None,
            });
        }
        Err(source) => return Err(ProjectError::Io { path, source }),
    };
    match parse_translations(lang, &text) {
        Ok(entries) => Ok(TranslationFile {
            lang: lang.to_owned(),
            entries,
            problem: None,
        }),
        Err(problem) => Ok(TranslationFile {
            lang: lang.to_owned(),
            entries: BTreeMap::new(),
            problem: Some(problem),
        }),
    }
}

/// 書き出し用に実在する翻訳ファイルを読む。ファイルが無い場合や YAML が壊れている場合はエラーを返す（CLI/Tauri 共通）。
pub fn read_existing_translations(
    root: &Path,
    lang: &str,
) -> Result<BTreeMap<String, String>, ProjectError> {
    let rel = lang_rel_path(lang)?;
    let path = root.join(&rel);
    ensure_inside_root(root, &path)?;
    if !path.is_file() {
        return Err(ProjectError::Refused(format!(
            "翻訳ファイルが見つかりません：{rel}"
        )));
    }
    let file = read_translations(root, lang)?;
    if let Some(problem) = file.problem {
        return Err(ProjectError::Refused(format!(
            "翻訳ファイルを読めません：{problem}"
        )));
    }
    Ok(file.entries)
}

fn serialize_stored_translations(
    map: &BTreeMap<String, StoredTranslation>,
    has_bom: bool,
    crlf: bool,
) -> Result<String, ProjectError> {
    let mut text = if map.is_empty() {
        "{}\n".to_owned()
    } else {
        let mut root_map = YamlMapping::new();
        for (k, stored) in map {
            let val = match stored {
                StoredTranslation::Null => Yaml::Null,
                StoredTranslation::Plain(s) => Yaml::String(s.clone()),
                StoredTranslation::Structured { text, extra } => {
                    let mut inner = YamlMapping::new();
                    inner.insert(Yaml::String("text".to_owned()), Yaml::String(text.clone()));
                    for (ek, ev) in extra {
                        inner.insert(ek.clone(), ev.clone());
                    }
                    Yaml::Mapping(inner)
                }
            };
            root_map.insert(Yaml::String(k.clone()), val);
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

/// 指定言語の翻訳ファイルを新規作成する（すでにあればそのまま読む）。
pub fn create_language(root: &Path, lang: &str) -> Result<TranslationFile, ProjectError> {
    Ok(create_language_with_text(root, lang)?.0)
}

/// 指定言語の翻訳ファイルを作成し、結果と実際に書いたテキスト（既存なら `None`）を返す。
pub(crate) fn create_language_with_text(
    root: &Path,
    lang: &str,
) -> Result<(TranslationFile, Option<String>), ProjectError> {
    let rel = lang_rel_path(lang)?;
    let path = root.join(&rel);
    ensure_inside_root(root, &path)?;
    if path.exists() {
        return Ok((read_translations(root, lang)?, None));
    }
    if let Some(dir) = path.parent() {
        ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    ensure_inside_root(root, &path)?;
    let initial = "{}\n";
    write_source(root, &rel, initial)?;
    Ok((
        TranslationFile {
            lang: lang.to_owned(),
            entries: BTreeMap::new(),
            problem: None,
        },
        Some(initial.to_owned()),
    ))
}

/// 行IDに対する訳文を保存する（`text` が空文字ならキーを削除）。壊れた YAML の上書きは拒否する。
pub fn set_translation(
    root: &Path,
    lang: &str,
    line_id: &str,
    text: &str,
) -> Result<TranslationFile, ProjectError> {
    Ok(set_translation_with_text(root, lang, line_id, text)?.0)
}

/// 訳文を保存し、結果と実際に書いたテキスト（未作成で削除のみなら `None`）を返す。
pub(crate) fn set_translation_with_text(
    root: &Path,
    lang: &str,
    line_id: &str,
    text: &str,
) -> Result<(TranslationFile, Option<String>), ProjectError> {
    let rel = lang_rel_path(lang)?;
    let key = normalize_line_id(line_id)?;
    let path = root.join(&rel);
    ensure_inside_root(root, &path)?;

    let (existed, has_bom, crlf, mut entries) = match fs::read_to_string(&path) {
        Ok(existing) => {
            let has_bom = existing.starts_with('\u{feff}');
            let crlf = existing.contains("\r\n");
            let parsed = parse_stored_translations(lang, &existing).map_err(|msg| {
                ProjectError::Refused(format!("{rel} が壊れているため上書きできません：{msg}"))
            })?;
            (true, has_bom, crlf, parsed)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (false, false, false, BTreeMap::new()),
        Err(source) => return Err(ProjectError::Io { path, source }),
    };

    if text.trim().is_empty() {
        if !existed {
            return Ok((
                TranslationFile {
                    lang: lang.to_owned(),
                    entries: BTreeMap::new(),
                    problem: None,
                },
                None,
            ));
        }
        entries.remove(&key);
    } else {
        let next = match entries.remove(&key) {
            Some(StoredTranslation::Structured { extra, .. }) if !extra.is_empty() => {
                StoredTranslation::Structured {
                    text: text.to_owned(),
                    extra,
                }
            }
            _ => StoredTranslation::Plain(text.to_owned()),
        };
        entries.insert(key, next);
    }

    if let Some(dir) = path.parent() {
        ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    ensure_inside_root(root, &path)?;
    let out = serialize_stored_translations(&entries, has_bom, crlf)?;
    write_source(root, &rel, &out)?;
    let flat = entries
        .into_iter()
        .filter_map(|(k, v)| v.text().map(|s| (k, s.to_owned())))
        .collect();
    Ok((
        TranslationFile {
            lang: lang.to_owned(),
            entries: flat,
            problem: None,
        },
        Some(out),
    ))
}

fn collect_translatable_ids(ops: &[Op], ids: &mut Vec<String>) {
    for op in ops {
        match op {
            Op::Say {
                line_id: Some(id), ..
            }
            | Op::Narrate {
                line_id: Some(id), ..
            } => ids.push(id.clone()),
            Op::Choice {
                line_id,
                prompt,
                options,
                ..
            } => {
                if let (Some(id), Some(_)) = (line_id, prompt) {
                    ids.push(id.clone());
                }
                for opt in options {
                    if let Some(id) = &opt.line_id {
                        ids.push(id.clone());
                    }
                    collect_translatable_ids(&opt.body, ids);
                }
            }
            Op::If {
                branches,
                else_body,
                ..
            } => {
                for branch in branches {
                    collect_translatable_ids(&branch.body, ids);
                }
                if let Some(body) = else_body {
                    collect_translatable_ids(body, ids);
                }
            }
            _ => {}
        }
    }
}

/// 作品 IR と翻訳ファイル `i18n/<lang>.yaml` を突合し、翻訳進捗と孤立 ID を返す。
pub fn translation_status(
    ir: &Ir,
    root: &Path,
    lang: &str,
) -> Result<TranslationStatus, ProjectError> {
    let file = read_translations(root, lang)?;
    let mut all_ids = BTreeSet::new();
    let mut scenes = Vec::with_capacity(ir.scenes.len());
    let mut total_lines = 0usize;
    let mut translated_lines = 0usize;

    for scene in &ir.scenes {
        let mut scene_ids = Vec::new();
        collect_translatable_ids(&scene.ops, &mut scene_ids);
        let mut translated = 0usize;
        for id in &scene_ids {
            all_ids.insert(id.clone());
            if file.entries.contains_key(id) {
                translated += 1;
            }
        }
        total_lines += scene_ids.len();
        translated_lines += translated;
        scenes.push(SceneTranslationProgress {
            scene_id: scene.id.clone(),
            title: scene.title.clone(),
            file: scene.file.clone(),
            total: scene_ids.len(),
            translated,
        });
    }

    let orphan_ids: Vec<String> = file
        .entries
        .keys()
        .filter(|k| !all_ids.contains(*k))
        .cloned()
        .collect();

    Ok(TranslationStatus {
        lang: file.lang,
        total_lines,
        translated_lines,
        untranslated_lines: total_lines.saturating_sub(translated_lines),
        orphan_ids,
        scenes,
        problem: file.problem,
    })
}
