//! 行IDベースの多言語翻訳（`i18n/<lang>.yaml`。T5-15、D101、X9）。
//!
//! 翻訳ファイルは作品フォルダの `i18n/<lang>.yaml` に置き、行ID（`^` なし）→ 訳文のマップで管理する。
//! 手編集しやすい `k3f9: "Hello"` 形式を正としつつ、将来の拡張に備えて
//! `k3f9: { text: "Hello", source_hash: "..." }` 形式も読み込み、更新時に既存メタ情報・BOM・CRLF・
//! 複数行末尾改行を保持する。壊れた YAML や重複キーは通知なしに上書きせず拒否する。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use yaml_serde::{Mapping as YamlMapping, Value as Yaml};

use crate::comments::{
    RawEntryValue, RawStringMap, ensure_no_symlink_components, has_yaml_comments,
    normalize_line_id, yaml_scalar_text,
};
use crate::ir::{Ir, IrInline, Op};
use crate::project::{ProjectError, ensure_inside_root, without_bom, write_source};

/// 翻訳ファイルの置き場所（作品フォルダからの相対ディレクトリ）。
pub const I18N_DIR: &str = "i18n";

/// Windows 予約デバイス名（ファイル名ステムとして拒否する）。
const WINDOWS_RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Windows の予約デバイス名か判定する（大文字小文字を区別しない）。
#[doc(hidden)]
pub fn is_windows_reserved_name(stem: &str) -> bool {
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

#[doc(hidden)]
pub fn lang_rel_path(lang: &str) -> Result<String, ProjectError> {
    if !is_valid_lang(lang) {
        return Err(ProjectError::Refused(format!(
            "言語コードの形が正しくありません（英数字と - / _ で 32 文字以内）：{lang}"
        )));
    }
    Ok(format!("{I18N_DIR}/{lang}.yaml"))
}

/// 大文字小文字を区別しないファイルシステム（macOS / Windows）で `en` と `EN` の出自・キャッシュ乖離を防ぐため、
/// 既存の `i18n/*.yaml` に大文字小文字違いの言語ファイルがあれば拒否して正規の言語コードを確認する。
pub fn ensure_canonical_lang(root: &Path, lang: &str) -> Result<String, ProjectError> {
    let _ = lang_rel_path(lang)?;
    let dir = root.join(I18N_DIR);
    match fs::symlink_metadata(&dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(ProjectError::Refused(format!(
                    "{I18N_DIR} がシンボリックリンクのため読み書きできません"
                )));
            }
            if !meta.is_dir() {
                return Err(ProjectError::Refused(format!(
                    "{I18N_DIR} がフォルダではないため読み書きできません"
                )));
            }
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let Some(s) = name.to_str() else { continue };
                    let Some(stem) = s.strip_suffix(".yaml") else {
                        continue;
                    };
                    if stem.eq_ignore_ascii_case(lang) && stem != lang {
                        return Err(ProjectError::Refused(format!(
                            "大文字・小文字違いの翻訳ファイル {I18N_DIR}/{stem}.yaml が既に存在します（{lang} ではなく {stem} を指定してください）"
                        )));
                    }
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(ProjectError::Io {
                path: dir,
                source: e,
            });
        }
    }
    Ok(lang.to_owned())
}

/// `source_hash` が有効な 16 桁小文字 16 進数（FNV-1a 64-bit）か検証する（T6-11、D105）。
pub fn is_valid_source_hash(hash: &str) -> bool {
    hash.len() == 16
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// 翻訳・行メモの対象行種別（T6-11・T6-12、D105）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslatableLineKind {
    Say,
    Narrate,
    ChoicePrompt,
    ChoiceOption,
}

impl TranslatableLineKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Say => "say",
            Self::Narrate => "narrate",
            Self::ChoicePrompt => "choice_prompt",
            Self::ChoiceOption => "choice_option",
        }
    }
}

/// 作品 IR から再帰抽出した行 ID 付き対象行（T6-11・T6-12 共通、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TranslatableLine {
    pub line_id: String,
    pub scene_id: String,
    pub file: String,
    pub kind: TranslatableLineKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// 翻訳・表示用の正規原文テキスト（平文＋改行 `\n`＋`{=式}`、演出命令・ルビ記法は除去）。
    pub text: String,
    /// 正規化原文ハッシュ（FNV-1a 64-bit 16 桁 hex。演出専用インラインは非含有）。
    pub source_hash: String,
    /// 原文に含まれる `{=式}` プレースホルダ列（出現順）。
    pub interpolations: Vec<String>,
}

/// 作品全体の翻訳・演技メモ対象行インデックス（単一ソース、重複行 ID を安全除外）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectLines {
    /// 作品全体で一意な `line_id` を持つ行（IR 順）。
    pub lines: Vec<TranslatableLine>,
    /// `line_id` → `lines` インデックス。
    pub by_id: BTreeMap<String, usize>,
    /// `scene_id` → `lines` インデックス列（IR 順）。
    pub by_scene: BTreeMap<String, Vec<usize>>,
    /// `ir.scenes` の各シーン位置（インデックス）ごとの `lines` インデックス列（重複シーン ID 時の二重計上を防ぐ）。
    pub by_scene_index: Vec<Vec<usize>>,
    /// 作品全体で 2 回以上出現した重複 `line_id`（プロンプト無し選択肢含む。`Ambiguous` として安全除外）。
    pub duplicate_ids: BTreeSet<String>,
    /// 作品全体で 2 回以上出現した重複 `scene_id`。
    pub duplicate_scene_ids: BTreeSet<String>,
}

impl ProjectLines {
    pub fn get(&self, line_id: &str) -> Option<&TranslatableLine> {
        let idx = *self.by_id.get(line_id)?;
        self.lines.get(idx)
    }

    pub fn scene_lines(&self, scene_id: &str) -> Vec<&TranslatableLine> {
        self.by_scene
            .get(scene_id)
            .map(|indices| indices.iter().filter_map(|&i| self.lines.get(i)).collect())
            .unwrap_or_default()
    }
}

fn fnv1a_update(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
}

fn fnv1a_field(hash: &mut u64, tag: u8, bytes: &[u8]) {
    fnv1a_update(hash, &[tag]);
    fnv1a_update(hash, &(bytes.len() as u64).to_le_bytes());
    fnv1a_update(hash, bytes);
}

/// 意味インライン要素列から正規原文テキスト・`{=式}` 列・FNV-1a ハッシュを計算する（T6-11、D105）。
/// 待ち時間（`Wait`）・改ページ（`PageBreak`）・文中 SE（`Se`）・表示速度（`Speed`）の演出専用インラインは
/// ハッシュにも正規原文にも含めない。
pub fn compute_line_source_hash(
    kind: TranslatableLineKind,
    speaker: Option<&str>,
    display_name: Option<&str>,
    style: Option<&str>,
    inlines: &[IrInline],
) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    fnv1a_field(&mut hash, 0x01, kind.as_str().as_bytes());
    if let Some(sp) = speaker {
        fnv1a_field(&mut hash, 0x02, sp.as_bytes());
    }
    if let Some(dn) = display_name {
        fnv1a_field(&mut hash, 0x03, dn.as_bytes());
    }
    if let Some(st) = style {
        fnv1a_field(&mut hash, 0x04, st.as_bytes());
    }
    // 演出専用インライン（Wait/PageBreak/Se/Speed）の挿入・削除で隣接 Text セグメントが分割されても
    // 同じ source_hash を保つよう、隣接 Text を結合してからハッシュへ投入する（意味境界は保持）。
    let mut pending_text = String::new();
    let flush_text = |hash: &mut u64, buf: &mut String| {
        if !buf.is_empty() {
            fnv1a_field(hash, 0x10, buf.as_bytes());
            buf.clear();
        }
    };
    for inline in inlines {
        match inline {
            IrInline::Text { text } => pending_text.push_str(text),
            IrInline::Ruby { base, reading } => {
                flush_text(&mut hash, &mut pending_text);
                fnv1a_field(&mut hash, 0x11, base.as_bytes());
                fnv1a_field(&mut hash, 0x12, reading.as_bytes());
            }
            IrInline::Emphasis { text } => {
                flush_text(&mut hash, &mut pending_text);
                fnv1a_field(&mut hash, 0x13, text.as_bytes());
            }
            IrInline::Interpolation { expr_text, .. } => {
                flush_text(&mut hash, &mut pending_text);
                fnv1a_field(&mut hash, 0x14, expr_text.as_bytes());
            }
            IrInline::LineBreak => {
                flush_text(&mut hash, &mut pending_text);
                fnv1a_field(&mut hash, 0x15, b"\n");
            }
            IrInline::Wait { .. }
            | IrInline::PageBreak
            | IrInline::Se { .. }
            | IrInline::Speed { .. } => {}
        }
    }
    flush_text(&mut hash, &mut pending_text);
    format!("{hash:016x}")
}

fn canonical_plain_and_interpolations(inlines: &[IrInline]) -> (String, Vec<String>) {
    let mut text = String::new();
    let mut interpolations = Vec::new();
    for inline in inlines {
        match inline {
            IrInline::Text { text: t } => text.push_str(t),
            IrInline::Ruby { base, .. } => text.push_str(base),
            IrInline::Emphasis { text: t } => text.push_str(t),
            IrInline::Interpolation { expr_text, .. } => {
                let token = format!("{{={expr_text}}}");
                text.push_str(&token);
                interpolations.push(token);
            }
            IrInline::LineBreak => text.push('\n'),
            IrInline::Wait { .. }
            | IrInline::PageBreak
            | IrInline::Se { .. }
            | IrInline::Speed { .. } => {}
        }
    }
    (text, interpolations)
}

#[allow(clippy::too_many_arguments)]
fn push_raw_line(
    out: &mut Vec<TranslatableLine>,
    line_id: &str,
    scene_id: &str,
    file: &str,
    kind: TranslatableLineKind,
    speaker: Option<String>,
    display_name: Option<String>,
    style: Option<String>,
    inlines: &[IrInline],
) {
    let source_hash = compute_line_source_hash(
        kind,
        speaker.as_deref(),
        display_name.as_deref(),
        style.as_deref(),
        inlines,
    );
    let (text, interpolations) = canonical_plain_and_interpolations(inlines);
    out.push(TranslatableLine {
        line_id: line_id.to_owned(),
        scene_id: scene_id.to_owned(),
        file: file.to_owned(),
        kind,
        speaker,
        display_name,
        style,
        text,
        source_hash,
        interpolations,
    });
}

fn collect_ops_lines(
    ops: &[Op],
    scene_idx: usize,
    scene_id: &str,
    file: &str,
    out: &mut Vec<(usize, TranslatableLine)>,
    all_id_counts: &mut BTreeMap<String, usize>,
) {
    for op in ops {
        match op {
            Op::Say {
                line_id: Some(id),
                speaker,
                display_name,
                style,
                text,
                ..
            } => {
                *all_id_counts.entry(id.clone()).or_insert(0) += 1;
                let mut tmp = Vec::with_capacity(1);
                push_raw_line(
                    &mut tmp,
                    id,
                    scene_id,
                    file,
                    TranslatableLineKind::Say,
                    Some(speaker.clone()),
                    display_name.clone(),
                    Some(style.clone()),
                    text,
                );
                for line in tmp {
                    out.push((scene_idx, line));
                }
            }
            Op::Narrate {
                line_id: Some(id),
                text,
                ..
            } => {
                *all_id_counts.entry(id.clone()).or_insert(0) += 1;
                let mut tmp = Vec::with_capacity(1);
                push_raw_line(
                    &mut tmp,
                    id,
                    scene_id,
                    file,
                    TranslatableLineKind::Narrate,
                    None,
                    None,
                    None,
                    text,
                );
                for line in tmp {
                    out.push((scene_idx, line));
                }
            }
            Op::Choice {
                line_id,
                prompt,
                options,
                ..
            } => {
                // プロンプト無し `@選択 ^id` も E301 重複検知の対象としてカウントする。
                if let Some(id) = line_id {
                    *all_id_counts.entry(id.clone()).or_insert(0) += 1;
                }
                if let (Some(id), Some(prompt_inlines)) = (line_id, prompt) {
                    let mut tmp = Vec::with_capacity(1);
                    push_raw_line(
                        &mut tmp,
                        id,
                        scene_id,
                        file,
                        TranslatableLineKind::ChoicePrompt,
                        None,
                        None,
                        None,
                        prompt_inlines,
                    );
                    for line in tmp {
                        out.push((scene_idx, line));
                    }
                }
                for opt in options {
                    if let Some(id) = &opt.line_id {
                        *all_id_counts.entry(id.clone()).or_insert(0) += 1;
                        let mut tmp = Vec::with_capacity(1);
                        push_raw_line(
                            &mut tmp,
                            id,
                            scene_id,
                            file,
                            TranslatableLineKind::ChoiceOption,
                            None,
                            None,
                            None,
                            &opt.text,
                        );
                        for line in tmp {
                            out.push((scene_idx, line));
                        }
                    }
                    collect_ops_lines(&opt.body, scene_idx, scene_id, file, out, all_id_counts);
                }
            }
            Op::If {
                branches,
                else_body,
                ..
            } => {
                for branch in branches {
                    collect_ops_lines(&branch.body, scene_idx, scene_id, file, out, all_id_counts);
                }
                if let Some(body) = else_body {
                    collect_ops_lines(body, scene_idx, scene_id, file, out, all_id_counts);
                }
            }
            _ => {}
        }
    }
}

/// 作品 IR 全体から翻訳・演技メモ対象行を再帰抽出し、重複行 ID を安全除外する（単一ソース。T6-11・T6-12、D105）。
pub fn collect_project_lines(ir: &Ir) -> ProjectLines {
    let mut raw = Vec::new();
    let mut all_id_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut scene_id_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (scene_idx, scene) in ir.scenes.iter().enumerate() {
        *scene_id_counts.entry(scene.id.clone()).or_insert(0) += 1;
        collect_ops_lines(
            &scene.ops,
            scene_idx,
            &scene.id,
            &scene.file,
            &mut raw,
            &mut all_id_counts,
        );
    }
    let duplicate_ids: BTreeSet<String> = all_id_counts
        .into_iter()
        .filter_map(|(id, n)| (n > 1).then_some(id))
        .collect();
    let duplicate_scene_ids: BTreeSet<String> = scene_id_counts
        .into_iter()
        .filter_map(|(id, n)| (n > 1).then_some(id))
        .collect();

    let mut lines = Vec::with_capacity(raw.len());
    let mut by_id = BTreeMap::new();
    let mut by_scene: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut by_scene_index = vec![Vec::new(); ir.scenes.len()];
    for (scene_idx, line) in raw {
        if duplicate_ids.contains(&line.line_id) {
            continue;
        }
        let idx = lines.len();
        by_id.insert(line.line_id.clone(), idx);
        by_scene.entry(line.scene_id.clone()).or_default().push(idx);
        if let Some(bucket) = by_scene_index.get_mut(scene_idx) {
            bucket.push(idx);
        }
        lines.push(line);
    }
    ProjectLines {
        lines,
        by_id,
        by_scene,
        by_scene_index,
        duplicate_ids,
        duplicate_scene_ids,
    }
}

/// 翻訳対象行 1 件の状態分類（T6-11、D105）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslationLineState {
    /// 未訳（キー不在、`Null`、または空白のみ）。
    Untranslated,
    /// 有効な `source_hash` を持つ訳文があり、現行原文ハッシュと不一致（要再翻訳）。
    Stale,
    /// 有効な `source_hash` を持つ訳文があり、現行原文ハッシュと一致。
    Fresh,
    /// 訳文はあるが `source_hash` 未記録（手書き平文等）または不正形式（未計測）。
    Unmeasured,
    /// 作品内で重複する `line_id`（誤紐づけ防止のため対象外）。
    Ambiguous,
}

/// 翻訳テキストから `{=式}` プレースホルダ列を抽出する。
pub fn extract_interpolations(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some((_, after)) = rest.split_once("{=") {
        let Some((expr, tail)) = after.split_once('}') else {
            break;
        };
        if !expr.is_empty() && !expr.contains('\n') && !expr.contains('{') {
            out.push(format!("{{={expr}}}"));
            rest = tail;
        } else {
            rest = after;
        }
    }
    out
}

fn contains_stage_inline_command(text: &str) -> Option<&'static str> {
    let mut rest = text;
    while let Some((_, after)) = rest.split_once('{') {
        let Some((raw_inner, _)) = after.split_once('}') else {
            break;
        };
        let inner = raw_inner.trim();
        if inner == "p" {
            return Some("{p}");
        }
        let has_cmd_ws = |cmd: &str| {
            inner
                .strip_prefix(cmd)
                .and_then(|s| s.chars().next())
                .is_some_and(char::is_whitespace)
        };
        if has_cmd_ws("w") {
            return Some("{w ...}");
        }
        if has_cmd_ws("se") {
            return Some("{se ...}");
        }
        if has_cmd_ws("speed") {
            return Some("{speed ...}");
        }
        rest = after;
    }
    None
}

/// 翻訳提案テキストを原文と照合し、`{=式}` 多重集合の不一致や混入記法（演出命令・ルビ/傍点）を警告する（T6-11、D105）。
pub fn validate_translation_text(source: &TranslatableLine, translated: &str) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut expected_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for tok in &source.interpolations {
        *expected_counts.entry(tok.as_str()).or_insert(0) += 1;
    }
    let found = extract_interpolations(translated);
    let mut found_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for tok in &found {
        *found_counts.entry(tok.as_str()).or_insert(0) += 1;
    }
    for (tok, expected_n) in &expected_counts {
        let actual_n = found_counts.get(tok).copied().unwrap_or(0);
        if actual_n < *expected_n {
            warnings.push(format!("埋め込み式 {tok} が訳文に不足しています"));
        } else if actual_n > *expected_n {
            warnings.push(format!(
                "埋め込み式 {tok} が訳文で原文より多く出現しています"
            ));
        }
    }
    for tok in found_counts.keys() {
        if !expected_counts.contains_key(tok) {
            warnings.push(format!("原文にない埋め込み式 {tok} が訳文に含まれています"));
        }
    }
    if let Some(cmd) = contains_stage_inline_command(translated) {
        warnings.push(format!(
            "演出命令 {cmd} が訳文に混入しています（通読書き出し時にそのまま表示されます）"
        ));
    }
    if translated.contains('《') || translated.contains('》') {
        warnings.push(
            "ルビ／傍点記号（《》）が訳文に含まれています（通読書き出し時にエスケープされます）"
                .to_owned(),
        );
    }
    warnings
}

/// 翻訳ファイルの内容。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TranslationFile {
    pub lang: String,
    pub entries: BTreeMap<String, String>,
    /// 有効な 16 桁 hex の `source_hash` マップ（T6-11、D105）。
    #[serde(default)]
    pub source_hashes: BTreeMap<String, String>,
    /// 不正形式の `source_hash` を持つ行ID一覧（未計測扱い＋診断用。T6-11）。
    #[serde(default)]
    pub invalid_hash_ids: Vec<String>,
    /// YAML に手書きの `#` コメントが含まれていたか（再書込時の注意表示用。T6-11）。
    #[serde(default)]
    pub has_comments: bool,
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
    Structured {
        text: String,
        /// 有効な 16 桁小文字 hex の `source_hash`。
        source_hash: Option<String>,
        /// 既存ファイルに書かれていた不正形式の `source_hash`（未変更行の往復保持用）。
        raw_invalid_source_hash: Option<Yaml>,
        /// `text`・`source_hash` 以外の未知キー。
        extra: YamlMapping,
    },
}

impl StoredTranslation {
    fn text(&self) -> Option<&str> {
        match self {
            Self::Null => None,
            Self::Plain(s) | Self::Structured { text: s, .. } if !s.trim().is_empty() => Some(s),
            _ => None,
        }
    }

    fn valid_source_hash(&self) -> Option<&str> {
        match self {
            Self::Structured { source_hash, .. } => source_hash.as_deref(),
            _ => None,
        }
    }

    fn has_invalid_source_hash(&self) -> bool {
        matches!(
            self,
            Self::Structured {
                raw_invalid_source_hash: Some(_),
                ..
            }
        )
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
    #[serde(default)]
    pub stale: usize,
    #[serde(default)]
    pub unmeasured: usize,
}

/// 言語ごとの翻訳状況サマリ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TranslationStatus {
    pub lang: String,
    pub total_lines: usize,
    pub translated_lines: usize,
    pub untranslated_lines: usize,
    #[serde(default)]
    pub stale_lines: usize,
    #[serde(default)]
    pub unmeasured_lines: usize,
    /// バックエンド計算の要再翻訳（`Stale`）行ID一覧（T6-11、D105）。
    #[serde(default)]
    pub stale_ids: Vec<String>,
    /// バックエンド計算の未計測（`Unmeasured`）行ID一覧（T6-11、D105）。
    #[serde(default)]
    pub unmeasured_ids: Vec<String>,
    /// 作品内で重複する行ID一覧（対象外。T6-11、D105）。
    #[serde(default)]
    pub duplicate_ids: Vec<String>,
    /// 不正形式の `source_hash` を持つ行ID一覧（T6-11）。
    #[serde(default)]
    pub invalid_hash_ids: Vec<String>,
    /// 本文に存在しない行ID（削除・分割済みの孤立キー）。
    pub orphan_ids: Vec<String>,
    pub scenes: Vec<SceneTranslationProgress>,
    pub problem: Option<String>,
}

/// 作品フォルダ `i18n/` に存在する言語コードの一覧（ソート済み、シンボリックリンク除外）。
pub fn list_languages(root: &Path) -> Result<Vec<String>, ProjectError> {
    let dir = root.join(I18N_DIR);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    ensure_inside_root(root, &dir)?;
    let dir_meta = fs::symlink_metadata(&dir).map_err(|source| ProjectError::Io {
        path: dir.clone(),
        source,
    })?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(ProjectError::Refused(
            "i18n フォルダがシンボリックリンクまたは通常フォルダではないため読めません".to_owned(),
        ));
    }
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
        if ensure_inside_root(root, &path).is_err() {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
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
                let mut seen_fields = BTreeSet::new();
                let mut text_val: Option<String> = None;
                let mut source_hash: Option<String> = None;
                let mut raw_invalid_source_hash: Option<Yaml> = None;
                let mut extra = YamlMapping::new();
                for (k, val) in pairs {
                    if !seen_fields.insert(k.clone()) {
                        return Err(format!("{rel} の ^{key} に項目 {k} が重複しています"));
                    }
                    if k == "text" {
                        let s = yaml_scalar_text(&val).ok_or_else(|| {
                            format!("{rel} の ^{key} に text（文字列）がありません")
                        })?;
                        text_val = Some(s);
                    } else if k == "source_hash" {
                        if !val.is_null() {
                            if let Some(s) = yaml_scalar_text(&val)
                                && is_valid_source_hash(&s)
                            {
                                source_hash = Some(s);
                                raw_invalid_source_hash = None;
                            } else {
                                source_hash = None;
                                raw_invalid_source_hash = Some(val);
                            }
                        }
                    } else {
                        extra.insert(Yaml::String(k), val);
                    }
                }
                let text = text_val
                    .ok_or_else(|| format!("{rel} の ^{key} に text（文字列）がありません"))?;
                StoredTranslation::Structured {
                    text,
                    source_hash,
                    raw_invalid_source_hash,
                    extra,
                }
            }
        };
        out.insert(key, stored);
    }
    Ok(out)
}

fn build_translation_file(
    lang: &str,
    map: &BTreeMap<String, StoredTranslation>,
    has_comments: bool,
) -> TranslationFile {
    let mut entries = BTreeMap::new();
    let mut source_hashes = BTreeMap::new();
    let mut invalid_hash_ids = Vec::new();
    for (k, v) in map {
        if let Some(t) = v.text() {
            entries.insert(k.clone(), t.to_owned());
            if let Some(h) = v.valid_source_hash() {
                source_hashes.insert(k.clone(), h.to_owned());
            } else if v.has_invalid_source_hash() {
                invalid_hash_ids.push(k.clone());
            }
        }
    }
    TranslationFile {
        lang: lang.to_owned(),
        entries,
        source_hashes,
        invalid_hash_ids,
        has_comments,
        problem: None,
    }
}

/// 翻訳 YAML のテキストを解析する。
pub fn parse_translations(lang: &str, text: &str) -> Result<BTreeMap<String, String>, String> {
    Ok(parse_stored_translations(lang, text)?
        .into_iter()
        .filter_map(|(k, v)| v.text().map(|s| (k, s.to_owned())))
        .collect())
}

/// 翻訳 YAML の各キーの `(訳文, 有効 source_hash)` マップ。
#[doc(hidden)]
pub type TranslationKeyStates = BTreeMap<String, (Option<String>, Option<String>)>;

/// 翻訳 YAML の各キーの `(訳文, 有効 source_hash)` を解析する（Undo の変更キー検証用。T6-11、D105）。
#[doc(hidden)]
pub fn parse_translation_key_states(
    lang: &str,
    text: &str,
) -> Result<TranslationKeyStates, String> {
    Ok(parse_stored_translations(lang, text)?
        .into_iter()
        .map(|(k, v)| {
            (
                k,
                (
                    v.text().map(str::to_owned),
                    v.valid_source_hash().map(str::to_owned),
                ),
            )
        })
        .collect())
}

/// 指定言語の翻訳ファイルと生テキストを読む（トランザクション検証用）。
#[doc(hidden)]
pub fn read_translations_with_raw(
    root: &Path,
    lang: &str,
) -> Result<(TranslationFile, Option<String>), ProjectError> {
    let lang = ensure_canonical_lang(root, lang)?;
    let rel = lang_rel_path(&lang)?;
    let path = ensure_no_symlink_components(root, &rel)?;
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok((
                TranslationFile {
                    lang,
                    ..TranslationFile::default()
                },
                None,
            ));
        }
        Err(source) => return Err(ProjectError::Io { path, source }),
    };
    let has_comments = has_yaml_comments(&text);
    let data = match parse_stored_translations(&lang, &text) {
        Ok(stored) => build_translation_file(&lang, &stored, has_comments),
        Err(problem) => TranslationFile {
            lang,
            has_comments,
            problem: Some(problem),
            ..TranslationFile::default()
        },
    };
    Ok((data, Some(text)))
}

/// 指定言語の翻訳ファイルを読む（無ければ空）。シンボリックリンクおよび大文字小文字違いの衝突を拒否する。
pub fn read_translations(root: &Path, lang: &str) -> Result<TranslationFile, ProjectError> {
    Ok(read_translations_with_raw(root, lang)?.0)
}

/// 書き出し用に実在する翻訳ファイルを読む。ファイルが無い場合や YAML が壊れている場合はエラーを返す（CLI/Tauri 共通）。
pub fn read_existing_translations(
    root: &Path,
    lang: &str,
) -> Result<BTreeMap<String, String>, ProjectError> {
    let lang = ensure_canonical_lang(root, lang)?;
    let rel = lang_rel_path(&lang)?;
    let path = ensure_no_symlink_components(root, &rel)?;
    if !path.is_file() {
        return Err(ProjectError::Refused(format!(
            "翻訳ファイルが見つかりません：{rel}"
        )));
    }
    let file = read_translations(root, &lang)?;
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
                StoredTranslation::Structured {
                    text,
                    source_hash,
                    raw_invalid_source_hash,
                    extra,
                } => {
                    let mut inner = YamlMapping::new();
                    inner.insert(Yaml::String("text".to_owned()), Yaml::String(text.clone()));
                    if let Some(h) = source_hash {
                        inner.insert(
                            Yaml::String("source_hash".to_owned()),
                            Yaml::String(h.clone()),
                        );
                    } else if let Some(raw_h) = raw_invalid_source_hash {
                        inner.insert(Yaml::String("source_hash".to_owned()), raw_h.clone());
                    }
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
#[doc(hidden)]
pub fn create_language_with_text(
    root: &Path,
    lang: &str,
) -> Result<(TranslationFile, Option<String>), ProjectError> {
    let lang = ensure_canonical_lang(root, lang)?;
    let rel = lang_rel_path(&lang)?;
    let _lock = crate::comments::acquire_production_file_lock(root, &rel)?;
    let path = ensure_no_symlink_components(root, &rel)?;
    if path.exists() {
        return Ok((read_translations(root, &lang)?, None));
    }
    if let Some(dir) = path.parent() {
        ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    ensure_no_symlink_components(root, &rel)?;
    let initial = "{}\n";
    write_source(root, &rel, initial)?;
    Ok((
        TranslationFile {
            lang,
            ..TranslationFile::default()
        },
        Some(initial.to_owned()),
    ))
}

/// 行IDに対する訳文を保存する（`text` が空白のみならキーを削除）。壊れた YAML の上書きは拒否する。
pub fn set_translation(
    root: &Path,
    lang: &str,
    line_id: &str,
    text: &str,
) -> Result<TranslationFile, ProjectError> {
    let lang = ensure_canonical_lang(root, lang)?;
    let rel = lang_rel_path(&lang)?;
    let _lock = crate::comments::acquire_production_file_lock(root, &rel)?;
    Ok(set_translation_with_options(root, &lang, line_id, text, None, None)?.data)
}

/// 翻訳単発更新の結果（監視抑止・出自記録・ロールバック用）。
#[doc(hidden)]
pub struct TranslationWriteOutcome {
    pub data: TranslationFile,
    pub key: String,
    pub previous_text: Option<String>,
    pub before: Option<String>,
    pub written: Option<String>,
}

/// 訳文を保存し、任意の `source_hash` 更新と楽観的競合検知を行う（呼び出し元でロック保持必須。T6-11、D105）。
#[doc(hidden)]
pub fn set_translation_with_options(
    root: &Path,
    lang: &str,
    line_id: &str,
    text: &str,
    source_hash: Option<&str>,
    expected_current: Option<Option<&str>>,
) -> Result<TranslationWriteOutcome, ProjectError> {
    let lang = ensure_canonical_lang(root, lang)?;
    let rel = lang_rel_path(&lang)?;
    let key = normalize_line_id(line_id)?;
    let path = ensure_no_symlink_components(root, &rel)?;

    let (existed, before, has_bom, crlf, mut entries) = match fs::read_to_string(&path) {
        Ok(existing) => {
            let has_bom = existing.starts_with('\u{feff}');
            let crlf = existing.contains("\r\n");
            let parsed = parse_stored_translations(&lang, &existing).map_err(|msg| {
                ProjectError::Refused(format!("{rel} が壊れているため上書きできません：{msg}"))
            })?;
            (true, Some(existing), has_bom, crlf, parsed)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            (false, None, false, false, BTreeMap::new())
        }
        Err(source) => return Err(ProjectError::Io { path, source }),
    };

    let previous_text = entries.get(&key).and_then(|s| s.text().map(str::to_owned));
    if let Some(expected) = expected_current
        && previous_text.as_deref() != expected
    {
        return Err(ProjectError::Refused(format!(
            "行 ^{key} の訳文が別の操作で更新されているため保存を中止しました。最新の内容を確認してください"
        )));
    }

    if text.trim().is_empty() {
        if !existed {
            return Ok(TranslationWriteOutcome {
                data: TranslationFile {
                    lang,
                    ..TranslationFile::default()
                },
                key,
                previous_text,
                before: None,
                written: None,
            });
        }
        entries.remove(&key);
    } else {
        let valid_hash = source_hash
            .filter(|h| is_valid_source_hash(h))
            .map(str::to_owned);
        let prev_extra = match entries.remove(&key) {
            Some(StoredTranslation::Structured { extra, .. }) => extra,
            _ => YamlMapping::new(),
        };
        let next = if valid_hash.is_some() || !prev_extra.is_empty() {
            StoredTranslation::Structured {
                text: text.to_owned(),
                source_hash: valid_hash,
                raw_invalid_source_hash: None,
                extra: prev_extra,
            }
        } else {
            StoredTranslation::Plain(text.to_owned())
        };
        entries.insert(key.clone(), next);
    }

    if let Some(dir) = path.parent() {
        ensure_inside_root(root, dir)?;
        fs::create_dir_all(dir).map_err(|source| ProjectError::Write {
            path: dir.to_owned(),
            source,
        })?;
    }
    ensure_no_symlink_components(root, &rel)?;
    let out = serialize_stored_translations(&entries, has_bom, crlf)?;
    write_source(root, &rel, &out)?;
    let data = build_translation_file(&lang, &entries, false);
    Ok(TranslationWriteOutcome {
        data,
        key,
        previous_text,
        before,
        written: Some(out),
    })
}

/// 複数行の翻訳を `{ text, source_hash }` 形式で 1 回の原子的置換により書き込む（`Workspace::adopt_translations` 専用。呼び出し元でロック保持必須。T6-11、D105）。
#[doc(hidden)]
pub fn apply_translations_batch(
    root: &Path,
    lang: &str,
    updates: &[(String, String, String)],
    expected_before: Option<Option<&str>>,
) -> Result<(TranslationFile, Option<String>, String), ProjectError> {
    let lang = ensure_canonical_lang(root, lang)?;
    let rel = lang_rel_path(&lang)?;
    let path = ensure_no_symlink_components(root, &rel)?;
    let (before, has_bom, crlf, mut entries) = match fs::read_to_string(&path) {
        Ok(existing) => {
            if let Some(expected) = expected_before
                && expected != Some(existing.as_str())
            {
                return Err(ProjectError::Refused(format!(
                    "{rel} が検証後に外部で変更されたため採用を中止しました。最新の内容を確認してやり直してください"
                )));
            }
            let has_bom = existing.starts_with('\u{feff}');
            let crlf = existing.contains("\r\n");
            let parsed = parse_stored_translations(&lang, &existing).map_err(|msg| {
                ProjectError::Refused(format!("{rel} が壊れているため上書きできません：{msg}"))
            })?;
            (Some(existing), has_bom, crlf, parsed)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if let Some(expected) = expected_before
                && expected.is_some()
            {
                return Err(ProjectError::Refused(format!(
                    "{rel} が検証後に削除されたため採用を中止しました。最新の内容を確認してやり直してください"
                )));
            }
            (None, false, false, BTreeMap::new())
        }
        Err(source) => return Err(ProjectError::Io { path, source }),
    };

    for (raw_id, text, hash) in updates {
        let key = normalize_line_id(raw_id)?;
        if text.trim().is_empty() || !is_valid_source_hash(hash) {
            continue;
        }
        let prev_extra = match entries.remove(&key) {
            Some(StoredTranslation::Structured { extra, .. }) => extra,
            _ => YamlMapping::new(),
        };
        entries.insert(
            key,
            StoredTranslation::Structured {
                text: text.clone(),
                source_hash: Some(hash.clone()),
                raw_invalid_source_hash: None,
                extra: prev_extra,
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
    ensure_no_symlink_components(root, &rel)?;
    let out = serialize_stored_translations(&entries, has_bom, crlf)?;
    write_source(root, &rel, &out)?;
    let data = build_translation_file(&lang, &entries, false);
    Ok((data, before, out))
}

/// 指定行の翻訳状態を分類する（T6-11、D105）。
pub fn classify_translation_line(
    line: &TranslatableLine,
    file: &TranslationFile,
    duplicate_ids: &BTreeSet<String>,
) -> TranslationLineState {
    if duplicate_ids.contains(&line.line_id) {
        return TranslationLineState::Ambiguous;
    }
    let Some(existing) = file.entries.get(&line.line_id) else {
        return TranslationLineState::Untranslated;
    };
    if existing.trim().is_empty() {
        return TranslationLineState::Untranslated;
    }
    match file.source_hashes.get(&line.line_id) {
        Some(recorded) if recorded == &line.source_hash => TranslationLineState::Fresh,
        Some(_) => TranslationLineState::Stale,
        None => TranslationLineState::Unmeasured,
    }
}

/// 作品 IR と翻訳ファイル `i18n/<lang>.yaml` を突合し、翻訳進捗・要再翻訳・未計測・重複・孤立 ID を返す（T6-11、D105）。
pub fn translation_status(
    ir: &Ir,
    root: &Path,
    lang: &str,
) -> Result<TranslationStatus, ProjectError> {
    let file = read_translations(root, lang)?;
    let collected = collect_project_lines(ir);
    let mut all_ids: BTreeSet<String> = collected.by_id.keys().cloned().collect();
    for dup in &collected.duplicate_ids {
        all_ids.insert(dup.clone());
    }

    let mut scenes = Vec::with_capacity(ir.scenes.len());
    let mut total_lines = 0usize;
    let mut translated_lines = 0usize;
    let mut stale_lines = 0usize;
    let mut unmeasured_lines = 0usize;
    let mut stale_ids = Vec::new();
    let mut unmeasured_ids = Vec::new();

    for (scene_idx, scene) in ir.scenes.iter().enumerate() {
        let scene_lines: Vec<&TranslatableLine> = collected
            .by_scene_index
            .get(scene_idx)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&i| collected.lines.get(i))
                    .collect()
            })
            .unwrap_or_default();
        let mut translated = 0usize;
        let mut stale = 0usize;
        let mut unmeasured = 0usize;
        for line in &scene_lines {
            match classify_translation_line(line, &file, &collected.duplicate_ids) {
                TranslationLineState::Untranslated | TranslationLineState::Ambiguous => {}
                TranslationLineState::Fresh => {
                    translated += 1;
                }
                TranslationLineState::Stale => {
                    translated += 1;
                    stale += 1;
                    stale_ids.push(line.line_id.clone());
                }
                TranslationLineState::Unmeasured => {
                    translated += 1;
                    unmeasured += 1;
                    unmeasured_ids.push(line.line_id.clone());
                }
            }
        }
        total_lines += scene_lines.len();
        translated_lines += translated;
        stale_lines += stale;
        unmeasured_lines += unmeasured;
        scenes.push(SceneTranslationProgress {
            scene_id: scene.id.clone(),
            title: scene.title.clone(),
            file: scene.file.clone(),
            total: scene_lines.len(),
            translated,
            stale,
            unmeasured,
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
        stale_lines,
        unmeasured_lines,
        stale_ids,
        unmeasured_ids,
        duplicate_ids: collected.duplicate_ids.into_iter().collect(),
        invalid_hash_ids: file.invalid_hash_ids,
        orphan_ids,
        scenes,
        problem: file.problem,
    })
}
