//! 実制作 AI タスク（多言語翻訳 `translate_scene`・収録演技メモ `acting_notes`）の共有プランナ・
//! スキーマ・パーサ・不変ベースライン照合（T6-11・T6-12、D105）。
//!
//! - 単発・比較・一括バッチ・CLI 文脈プレビューがすべて同一のプランナ（[`plan_translation_task`]・
//!   [`plan_acting_notes_task`]）を経由し、対象 0 件時はモデル解決・クラウド確認前に型付き
//!   [`ProductionPlanOutcome::NoTargets`] を返してトークン消費ゼロで終了する。
//! - 破損した `i18n/<lang>.yaml` / `notes/comments.yaml` は空マップとして扱わず fail-closed 拒否する。
//! - 各提案には送信時スナップショットから凍結した不変ベースライン（`source_hash`・既存訳／既存メモ・出自）を
//!   バックエンドが必須添付し、履歴・バッチ・UI の再採用時にライブ検証する。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::client::OutputSchema;
use super::context::ContextSources;
use super::develop::relationship_characters;
use super::history::strip_thinking_blocks;
use super::repair::ParseKind;
use super::run::parse_json_items_report;
use super::task::{AiTask, TaskOutput};
use scn_lang::assist::scene_info;
use scn_lang::comments::{
    COMMENTS_FILE, CommentsData, format_acting_note, normalize_line_id, read_comments,
};
use scn_lang::i18n::{
    I18N_DIR, TranslatableLine, TranslatableLineKind, TranslationFile, TranslationLineState,
    classify_translation_line, collect_project_lines, is_valid_lang, read_translations,
    validate_translation_text,
};
use scn_lang::index::build_index;
use scn_lang::ir::Ir;
use scn_lang::project::{Entry, Project};
use scn_lang::provenance::{AI, Provenance, Record, effective_production_origin, read_provenance};

/// 単発・バッチ共通の 1 チャンク最大行数（T6-11・T6-12、D105）。
pub const DEFAULT_CHUNK_MAX_LINES: usize = 40;
/// 1 チャンクの既定原文文字数上限（出力トークン 4096 切れ防止）。
pub const DEFAULT_CHUNK_MAX_CHARS: usize = 2_400;
/// 動的文脈節へ載せる同一シーン既存確定訳の最大件数。
pub const MAX_EXISTING_TRANSLATION_SAMPLES: usize = 12;
/// 動的文脈節へ載せる同一シーン既存コメントの最大件数。
pub const MAX_EXISTING_COMMENT_SAMPLES: usize = 24;
/// 動的文脈節へ載せるシーン関係性エントリの最大件数。
pub const MAX_SCENE_RELATIONSHIPS: usize = 16;

/// 多言語翻訳の対象抽出モード（T6-11、D105）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslateMode {
    /// 未訳（`Untranslated`）＋原文変更済み（`Stale`）のみ（既定・安全）。
    #[default]
    UntranslatedAndStale,
    /// 未訳＋`Stale`＋未計測の既存訳（`Unmeasured`）を含める。
    IncludeUnmeasured,
    /// シーン内の全対象行（重複行 ID は常に除外）。
    AllLines,
}

/// `translate_scene` への構造化リクエスト（`route` JSON 経由。T6-11、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslateRequest {
    #[serde(default = "default_translate_kind")]
    pub kind: String,
    pub lang: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang_label: Option<String>,
    #[serde(default)]
    pub mode: TranslateMode,
    /// 特定チャンク／行 ID 集合へ明示固定する場合の行 ID 列（省略時は先頭チャンク）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

fn default_translate_kind() -> String {
    "translate_scene".to_owned()
}

/// 収録演技メモの対象行範囲（T6-12、D105）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActingNotesScope {
    /// 台詞行のみ（既定）。
    #[default]
    DialogueOnly,
    /// 台詞行＋地の文（台本 CSV/XLSX へ出力されるのは台詞行のみ）。
    DialogueAndNarration,
}

/// `acting_notes` への構造化リクエスト（`route` JSON 経由。T6-12、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActingNotesRequest {
    #[serde(default = "default_acting_kind")]
    pub kind: String,
    #[serde(default)]
    pub scope: ActingNotesScope,
    #[serde(default = "default_true")]
    pub only_uncommented: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speakers: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// 特定チャンク／行 ID 集合へ明示固定する場合の行 ID 列（省略時は先頭チャンク）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_ids: Option<Vec<String>>,
}

fn default_acting_kind() -> String {
    "acting_notes".to_owned()
}

fn default_true() -> bool {
    true
}

/// `ContextSources` へ凍結保持する実制作ファイルのスナップショット（TOCTOU 防止・破損 fail-closed）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProductionSnapshot {
    pub translations: BTreeMap<String, TranslationFile>,
    pub comments: Option<CommentsData>,
    /// `(file, key) -> 最新出自レコード`（`value_hash` 照合で外部手直しを検知する）。
    pub provenance_records: BTreeMap<(String, String), Record>,
    /// `ai/provenance.jsonl` の読込エラー（シンボリックリンク・IO エラー等）。
    pub provenance_error: Option<String>,
    /// 読込時エラー（シンボリックリンク拒否・大文字小文字衝突・IO エラー等）。
    pub load_errors: BTreeMap<String, String>,
}

impl ProductionSnapshot {
    /// 指定言語（任意）の翻訳ファイル・`notes/comments.yaml`・出自をディスクから凍結読込する。
    pub fn load(root: &Path, lang: Option<&str>, include_comments: bool) -> Self {
        let mut snap = Self::default();
        if let Some(l) = lang {
            if is_valid_lang(l) {
                match read_translations(root, l) {
                    Ok(file) => {
                        snap.translations.insert(l.to_owned(), file);
                    }
                    Err(e) => {
                        snap.load_errors
                            .insert(format!("{I18N_DIR}/{l}.yaml"), e.to_string());
                    }
                }
            } else {
                snap.load_errors.insert(
                    format!("{I18N_DIR}/{l}.yaml"),
                    format!("言語コードの形が正しくありません：{l}"),
                );
            }
        }
        if include_comments {
            snap.comments = Some(read_comments(root));
        }
        match read_provenance(root) {
            Ok(prov) => {
                for ((file, key), rec) in prov.latest_fields() {
                    if scn_lang::provenance::is_production_file(file) {
                        snap.provenance_records
                            .insert((file.to_owned(), key.to_owned()), rec.clone());
                    }
                }
            }
            Err(e) => {
                snap.provenance_error = Some(format!(
                    "出自の記録（ai/provenance.jsonl）を読めないため安全に処理できません：{e}"
                ));
            }
        }
        snap
    }

    pub fn translation_file(&self, lang: &str) -> Result<&TranslationFile, String> {
        if let Some(err) = &self.provenance_error {
            return Err(err.clone());
        }
        let rel = format!("{I18N_DIR}/{lang}.yaml");
        if let Some(err) = self.load_errors.get(&rel) {
            return Err(err.clone());
        }
        let Some(file) = self.translations.get(lang) else {
            return Err(format!(
                "翻訳ファイル（{rel}）のスナップショットが読み込まれていません"
            ));
        };
        if let Some(problem) = &file.problem {
            return Err(format!("{rel} が壊れているため処理できません：{problem}"));
        }
        Ok(file)
    }

    pub fn comments_data(&self) -> Result<&CommentsData, String> {
        if let Some(err) = &self.provenance_error {
            return Err(err.clone());
        }
        let Some(data) = &self.comments else {
            return Err(
                "行コメント（notes/comments.yaml）のスナップショットが読み込まれていません"
                    .to_owned(),
            );
        };
        if let Some(problem) = &data.problem {
            return Err(format!(
                "{COMMENTS_FILE} が壊れているため処理できません：{problem}"
            ));
        }
        Ok(data)
    }

    /// 現行テキストの `value_hash` と突き合わせた実効出自（外部手直しされた AI 訳は `ai-edited` 相当）。
    pub fn effective_origin(
        &self,
        file: &str,
        key: &str,
        current_text: &str,
    ) -> Option<&'static str> {
        let rec = self
            .provenance_records
            .get(&(file.to_owned(), key.to_owned()));
        effective_production_origin(rec, current_text)
    }
}

/// 翻訳提案 1 行分（送信時スナップショット由来の不変ベースライン付き。T6-11、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationProposalItem {
    pub line: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub source_text: String,
    pub source_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    pub line_kind: TranslatableLineKind,
    /// 生成時点の既存訳文（`None` は未訳）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_text: Option<String>,
    pub baseline_state: TranslationLineState,
    /// 生成時点の最新出自（`ai` / `ai-edited` / `human` / `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_origin: Option<String>,
    /// 人間訳・`ai-edited`・未計測・最新訳など、一括採用で自動上書き禁止の対象か。
    #[serde(default)]
    pub protected_existing: bool,
    /// `{=式}` 不一致や演出命令・ルビ記号混入の警告一覧。
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// 収録演技メモ提案 1 行分（送信時スナップショット由来の不変ベースライン付き。T6-12、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActingNoteProposalItem {
    pub line: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emotion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo: Option<String>,
    pub note: String,
    /// `format_acting_note` による二重角括弧回避済みの整形済み文字列。
    pub formatted: String,
    pub source_text: String,
    pub source_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    pub line_kind: TranslatableLineKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_origin: Option<String>,
}

/// 既存翻訳行のベースライン `(baseline_text, baseline_state, baseline_origin)`。
pub type BaselineTranslation = (Option<String>, TranslationLineState, Option<String>);
/// 既存行コメントのベースライン `(existing_text, existing_kind, existing_origin)`。
pub type BaselineComment = (Option<String>, Option<String>, Option<String>);

/// `AiTask` へ付与する実制作タスク用内部文脈（`context.rs` の動的節生成と `run.rs` の厳格パースで使用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductionContextData {
    pub lang: Option<String>,
    pub scene_id: String,
    pub target_lines: Vec<TranslatableLine>,
    /// `line_id -> (baseline_text, baseline_state, baseline_origin)`
    pub baseline_translations: BTreeMap<String, BaselineTranslation>,
    /// `line_id -> (existing_text, existing_kind, existing_origin)`
    pub baseline_comments: BTreeMap<String, BaselineComment>,
    /// 同一シーンの既存確定訳サンプル（`(line_id, speaker, source_text, translated_text)`）。
    pub existing_translation_samples: Vec<(String, Option<String>, String, String)>,
    /// 同一シーンの既存コメント参考（`(line_id, speaker, kind, text)`）。
    pub existing_comment_samples: Vec<(String, Option<String>, Option<String>, String)>,
    pub only_uncommented: bool,
    pub disclosure_categories: Vec<String>,
}

/// 共有実制作プランナの実行計画結果（対象 0 件時は `NoTargets` で LLM を呼ばず終了）。
#[derive(Debug, Clone)]
pub enum ProductionPlanOutcome {
    NoTargets { reason: String },
    Ready(Box<PlannedProductionTask>),
}

/// 実行準備が整った 1 チャンク分の実制作タスク。
#[derive(Debug, Clone)]
pub struct PlannedProductionTask {
    pub task: AiTask,
    pub target_line_ids: Vec<String>,
    pub total_eligible_lines: usize,
    /// 次チャンク（2 チャンク目）の行 ID 列（UI の「次のチャンク」ボタン用）。
    pub next_chunk_line_ids: Vec<String>,
    /// 2 チャンク目以降の残余全行 ID 列。
    pub remaining_line_ids: Vec<String>,
    pub duplicate_ids_in_scene: Vec<String>,
    pub has_yaml_comments: bool,
    pub disclosure_categories: Vec<String>,
}

/// 出力トークン予算に応じた 1 チャンクの原文文字数上限を計算する。
pub fn chunk_char_limit_for_output(output_tokens: usize) -> usize {
    if output_tokens == 0 {
        return DEFAULT_CHUNK_MAX_CHARS;
    }
    ((output_tokens.saturating_mul(3)) / 4).clamp(600, DEFAULT_CHUNK_MAX_CHARS)
}

/// 対象行を行数上限（既定 40 行）と原文文字数上限の両方で決定的にチャンク分割する（T6-11・T6-12、D105）。
pub fn split_lines_into_chunks(
    lines: &[TranslatableLine],
    max_lines: usize,
    max_chars: usize,
) -> Vec<Vec<TranslatableLine>> {
    let line_cap = max_lines.max(1);
    let char_cap = max_chars.max(200);
    let mut chunks: Vec<Vec<TranslatableLine>> = Vec::new();
    let mut cur: Vec<TranslatableLine> = Vec::new();
    let mut cur_chars = 0usize;
    for line in lines {
        let len = line.text.chars().count().max(1);
        if !cur.is_empty() && (cur.len() >= line_cap || cur_chars.saturating_add(len) > char_cap) {
            chunks.push(std::mem::take(&mut cur));
            cur_chars = 0;
        }
        cur.push(line.clone());
        cur_chars = cur_chars.saturating_add(len);
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

/// シーンの登場キャラクターに関連する設定 DB の関係性エントリを `outgoing_refs` ベースで抽出する（T6-11・T6-12、D105）。
pub fn scene_relationship_entries<'a>(
    project: &'a Project,
    ir: &Ir,
    scene: &str,
) -> Vec<&'a Entry> {
    let index = build_index(project, ir);
    let mut char_ids: BTreeSet<String> = scene_info(project, &index, scene)
        .characters
        .into_iter()
        .map(|c| c.id)
        .collect();
    if char_ids.is_empty()
        && let Some(text) = super::context::scene_source(project, ir, scene)
    {
        for c in &project.characters {
            if std::iter::once(&c.name)
                .chain(&c.aliases)
                .any(|w| !w.is_empty() && text.contains(w.as_str()))
            {
                char_ids.insert(c.id.clone());
            }
        }
    }
    if char_ids.is_empty() {
        return Vec::new();
    }
    let min_matches = if char_ids.len() >= 2 { 2 } else { 1 };
    let mut matched: Vec<&Entry> = project
        .bible
        .entries
        .iter()
        .filter(|e| e.type_id == "relationship")
        .filter(|e| {
            let refs = relationship_characters(project, e);
            let hits = refs.iter().filter(|ch| char_ids.contains(&ch.id)).count();
            hits >= min_matches
        })
        .collect();
    if matched.is_empty() && min_matches == 2 {
        // 2 端点一致が無ければ 1 端点一致も補助的に検出する。
        matched = project
            .bible
            .entries
            .iter()
            .filter(|e| e.type_id == "relationship")
            .filter(|e| {
                relationship_characters(project, e)
                    .iter()
                    .any(|ch| char_ids.contains(&ch.id))
            })
            .collect();
    }
    matched.sort_by(|a, b| a.path.cmp(&b.path));
    matched.truncate(MAX_SCENE_RELATIONSHIPS);
    matched
}

fn speaker_label(project: &Project, line: &TranslatableLine) -> Option<String> {
    match line.kind {
        TranslatableLineKind::Say => {
            let sp_id = line.speaker.as_deref()?;
            let name = line.display_name.as_deref().or_else(|| {
                project
                    .characters
                    .iter()
                    .find(|c| c.id == sp_id)
                    .map(|c| c.name.as_str())
            });
            Some(match name {
                Some(n) if n != sp_id => format!("{n}（{sp_id}）"),
                _ => sp_id.to_owned(),
            })
        }
        _ => None,
    }
}

fn kind_label(kind: TranslatableLineKind, style: Option<&str>) -> String {
    match kind {
        TranslatableLineKind::Say => match style {
            Some(s) if s != "normal" && !s.is_empty() => format!("台詞:{s}"),
            _ => "台詞".to_owned(),
        },
        TranslatableLineKind::Narrate => "地の文".to_owned(),
        TranslatableLineKind::ChoicePrompt => "選択問いかけ".to_owned(),
        TranslatableLineKind::ChoiceOption => "選択肢".to_owned(),
    }
}

/// 既存訳文が自動一括上書きから保護されるべきか判定する（T6-11、D105）。
/// 未訳（`None`）または「`Stale` かつ最新出自が `ai`」のみ自動許可、それ以外は保護対象。
pub fn is_protected_translation(
    baseline_text: Option<&str>,
    state: TranslationLineState,
    latest_origin: Option<&str>,
) -> bool {
    if baseline_text.is_none_or(|t| t.trim().is_empty()) {
        return false;
    }
    !(state == TranslationLineState::Stale && latest_origin == Some(AI))
}

/// `route` JSON から [`TranslateRequest`] を解析する（欠落・不正時は fail-closed エラー）。
pub fn parse_translate_request(raw: Option<&str>) -> Result<TranslateRequest, String> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(
            "多言語翻訳タスク（translate_scene）には対象言語を含むリクエスト（lang）が必要です"
                .to_owned(),
        );
    };
    let req: TranslateRequest = serde_json::from_str(s)
        .map_err(|e| format!("多言語翻訳リクエストの形式が正しくありません：{e}"))?;
    if !req.kind.is_empty() && req.kind != "translate_scene" {
        return Err(format!(
            "多言語翻訳リクエストの kind が一致しません：{}",
            req.kind
        ));
    }
    if !is_valid_lang(&req.lang) {
        return Err(format!(
            "言語コードの形が正しくありません（英数字と - / _ で 32 文字以内）：{}",
            req.lang
        ));
    }
    Ok(req)
}

/// `route` JSON から [`ActingNotesRequest`] を解析する（欠落・不正時は fail-closed エラー）。
pub fn parse_acting_notes_request(raw: Option<&str>) -> Result<ActingNotesRequest, String> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(
            "収録演技メモタスク（acting_notes）には対象設定リクエストが必要です".to_owned(),
        );
    };
    let req: ActingNotesRequest = serde_json::from_str(s)
        .map_err(|e| format!("収録演技メモリクエストの形式が正しくありません：{e}"))?;
    if !req.kind.is_empty() && req.kind != "acting_notes" {
        return Err(format!(
            "収録演技メモリクエストの kind が一致しません：{}",
            req.kind
        ));
    }
    Ok(req)
}

fn fenced_user_note(label: &str, text: &str) -> String {
    let trimmed = text.trim();
    let mut max_run = 0usize;
    let mut cur = 0usize;
    for ch in trimmed.chars() {
        if ch == '`' {
            cur += 1;
            max_run = max_run.max(cur);
        } else {
            cur = 0;
        }
    }
    let fence = "`".repeat(max_run.max(2) + 1);
    format!(
        "{label}（以下のコードブロック内の指示を参考にします）：\n{fence}text\n{trimmed}\n{fence}"
    )
}

/// 多言語翻訳（`translate_scene`）の共有プランナ（単発・比較・バッチ・CLI 共通。T6-11、D105）。
#[allow(clippy::too_many_arguments)]
pub fn plan_translation_task(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    base_task: &AiTask,
    scene_id: &str,
    req: &TranslateRequest,
    output_tokens: usize,
) -> Result<ProductionPlanOutcome, String> {
    if !is_valid_lang(&req.lang) {
        return Err(format!("言語コードが不正です：{}", req.lang));
    }
    if !ir.scenes.iter().any(|s| s.id == scene_id) {
        return Err(format!("シーン {scene_id} が見つかりません"));
    }
    let tr_file = sources.production.translation_file(&req.lang)?;
    let collected = collect_project_lines(ir);
    if collected.duplicate_scene_ids.contains(scene_id) {
        return Err(format!(
            "シーン ID #{scene_id} が作品内で重複しているため翻訳対象を確定できません（先にシーン ID の重複を解消してください）"
        ));
    }
    let scene_lines = collected.scene_lines(scene_id);
    let rel_file = format!("{I18N_DIR}/{}.yaml", req.lang);

    let mut duplicate_ids_in_scene = Vec::new();
    // 該当シーンに重複 ID がある場合、注意表示用に収集する。
    if !collected.duplicate_ids.is_empty()
        && let Some(sc) = ir.scenes.iter().find(|s| s.id == scene_id)
    {
        let mut raw_ids = Vec::new();
        collect_scene_raw_ids(&sc.ops, &mut raw_ids);
        for id in raw_ids {
            if collected.duplicate_ids.contains(&id) && !duplicate_ids_in_scene.contains(&id) {
                duplicate_ids_in_scene.push(id);
            }
        }
    }

    if scene_lines.is_empty() {
        return Ok(ProductionPlanOutcome::NoTargets {
            reason: format!(
                "シーン {scene_id} に行 ID 付きの翻訳対象行がありません（先に保存して行 ID を付与してください）"
            ),
        });
    }

    let line_matches_mode = |line: &TranslatableLine| -> bool {
        let state = classify_translation_line(line, tr_file, &collected.duplicate_ids);
        match req.mode {
            TranslateMode::UntranslatedAndStale => matches!(
                state,
                TranslationLineState::Untranslated | TranslationLineState::Stale
            ),
            TranslateMode::IncludeUnmeasured => matches!(
                state,
                TranslationLineState::Untranslated
                    | TranslationLineState::Stale
                    | TranslationLineState::Unmeasured
            ),
            TranslateMode::AllLines => state != TranslationLineState::Ambiguous,
        }
    };

    let mut eligible: Vec<TranslatableLine> = Vec::new();
    if let Some(explicit_ids) = &req.line_ids {
        let mut seen = BTreeSet::new();
        for raw_id in explicit_ids {
            let norm = normalize_line_id(raw_id).map_err(|e| e.to_string())?;
            if !seen.insert(norm.clone()) {
                continue;
            }
            let Some(line) = scene_lines.iter().find(|l| l.line_id == norm) else {
                return Err(format!(
                    "指定された行ID ^{norm} はシーン {scene_id} の有効な翻訳対象行ではありません"
                ));
            };
            if line_matches_mode(line) {
                eligible.push((*line).clone());
            }
        }
    } else {
        for line in &scene_lines {
            if line_matches_mode(line) {
                eligible.push((*line).clone());
            }
        }
    }

    if eligible.is_empty() {
        let reason = match req.mode {
            TranslateMode::UntranslatedAndStale => format!(
                "シーン {scene_id}（{}）に未訳または原文変更済み（要再翻訳）の行はありません",
                req.lang
            ),
            TranslateMode::IncludeUnmeasured => format!(
                "シーン {scene_id}（{}）に未訳・要再翻訳・未計測の行はありません",
                req.lang
            ),
            TranslateMode::AllLines => {
                format!("シーン {scene_id}（{}）に翻訳対象行はありません", req.lang)
            }
        };
        return Ok(ProductionPlanOutcome::NoTargets { reason });
    }

    let total_eligible_lines = eligible.len();
    let max_chars = chunk_char_limit_for_output(output_tokens);
    // 明示 `line_ids` 指定時（次チャンク遷移・欠落再試行等）も含め、常に行数・文字数上限で安全にチャンク分割する。
    let chunks = split_lines_into_chunks(&eligible, DEFAULT_CHUNK_MAX_LINES, max_chars);
    let target_lines = chunks.first().cloned().unwrap_or_default();
    let target_line_ids: Vec<String> = target_lines.iter().map(|l| l.line_id.clone()).collect();
    let next_chunk_line_ids: Vec<String> = chunks
        .get(1)
        .map(|c| c.iter().map(|l| l.line_id.clone()).collect())
        .unwrap_or_default();
    let remaining_line_ids: Vec<String> = chunks
        .iter()
        .skip(1)
        .flat_map(|c| c.iter().map(|l| l.line_id.clone()))
        .collect();
    let target_id_set: BTreeSet<&str> = target_line_ids.iter().map(String::as_str).collect();

    // 不変ベースラインと同一シーン内の既存確定訳サンプル（最大 12 件）を抽出する。
    let mut baseline_translations = BTreeMap::new();
    for line in &target_lines {
        let state = classify_translation_line(line, tr_file, &collected.duplicate_ids);
        let existing_text = tr_file.entries.get(&line.line_id).cloned();
        let origin = existing_text
            .as_deref()
            .and_then(|t| {
                sources
                    .production
                    .effective_origin(&rel_file, &line.line_id, t)
            })
            .map(str::to_owned);
        baseline_translations.insert(line.line_id.clone(), (existing_text, state, origin));
    }

    let mut existing_translation_samples = Vec::new();
    for line in &scene_lines {
        if target_id_set.contains(line.line_id.as_str()) {
            continue;
        }
        let state = classify_translation_line(line, tr_file, &collected.duplicate_ids);
        if matches!(
            state,
            TranslationLineState::Fresh | TranslationLineState::Unmeasured
        ) && let Some(tr) = tr_file.entries.get(&line.line_id)
        {
            existing_translation_samples.push((
                line.line_id.clone(),
                speaker_label(project, line),
                line.text.clone(),
                tr.clone(),
            ));
            if existing_translation_samples.len() >= MAX_EXISTING_TRANSLATION_SAMPLES {
                break;
            }
        }
    }

    let mut disclosure_categories = Vec::new();
    if !existing_translation_samples.is_empty()
        || baseline_translations.values().any(|(t, _, _)| t.is_some())
    {
        disclosure_categories.push(format!("既存訳（{rel_file}）"));
    }
    if !scene_relationship_entries(project, ir, scene_id).is_empty() {
        disclosure_categories.push("登場キャラ間の関係性".to_owned());
    }

    // `# 依頼` には対象言語・任意方針・対象行一覧のみを載せる（既存訳サンプルや関係性はトリム可能な動的節へ分離）。
    let lang_desc = match req
        .lang_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(label) => format!("{label}（言語コード：{}）", req.lang),
        None => req.lang.clone(),
    };
    let mut prompt = base_task.prompt.clone().unwrap_or_default();
    if !prompt.is_empty() && !prompt.ends_with('\n') {
        prompt.push('\n');
    }
    prompt.push_str(&format!("\n対象言語：{lang_desc}\n"));
    if let Some(inst) = req
        .instructions
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        prompt.push('\n');
        prompt.push_str(&fenced_user_note("追加の翻訳方針", inst));
        prompt.push('\n');
    }
    prompt.push_str(&format!(
        "\n翻訳対象行（全 {} 行。以下の行IDすべてについて 1 件ずつ翻訳してください）：\n",
        target_lines.len()
    ));
    for line in &target_lines {
        let kind = kind_label(line.kind, line.style.as_deref());
        let sp = speaker_label(project, line)
            .map(|s| format!(" 話者:{s}"))
            .unwrap_or_default();
        let escaped_src = line.text.replace('\n', "\\n");
        prompt.push_str(&format!("- [{}] ({kind}{sp}) {escaped_src}", line.line_id));
        if let Some((Some(prev), state, _)) = baseline_translations.get(&line.line_id)
            && *state == TranslationLineState::Stale
        {
            let escaped_prev = prev.replace('\n', "\\n");
            prompt.push_str(&format!("  ※変更前の旧訳：{escaped_prev}"));
        }
        prompt.push('\n');
    }

    let mut task = base_task.clone();
    task.prompt = Some(prompt);
    task.target_scene = Some(scene_id.to_owned());
    task.target_lang = Some(req.lang.clone());
    task.production_context = Some(Box::new(ProductionContextData {
        lang: Some(req.lang.clone()),
        scene_id: scene_id.to_owned(),
        target_lines,
        baseline_translations,
        baseline_comments: BTreeMap::new(),
        existing_translation_samples,
        existing_comment_samples: Vec::new(),
        only_uncommented: false,
        disclosure_categories: disclosure_categories.clone(),
    }));

    Ok(ProductionPlanOutcome::Ready(Box::new(
        PlannedProductionTask {
            task,
            target_line_ids,
            total_eligible_lines,
            next_chunk_line_ids,
            remaining_line_ids,
            duplicate_ids_in_scene,
            has_yaml_comments: tr_file.has_comments,
            disclosure_categories,
        },
    )))
}

/// 収録演技メモ（`acting_notes`）の共有プランナ（単発・比較・CLI 共通。T6-12、D105）。
#[allow(clippy::too_many_arguments)]
pub fn plan_acting_notes_task(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    base_task: &AiTask,
    scene_id: &str,
    req: &ActingNotesRequest,
    output_tokens: usize,
) -> Result<ProductionPlanOutcome, String> {
    if !ir.scenes.iter().any(|s| s.id == scene_id) {
        return Err(format!("シーン {scene_id} が見つかりません"));
    }
    let comments = sources.production.comments_data()?;
    let collected = collect_project_lines(ir);
    if collected.duplicate_scene_ids.contains(scene_id) {
        return Err(format!(
            "シーン ID #{scene_id} が作品内で重複しているため演技メモ対象を確定できません（先にシーン ID の重複を解消してください）"
        ));
    }
    let scene_lines = collected.scene_lines(scene_id);

    let mut duplicate_ids_in_scene = Vec::new();
    if !collected.duplicate_ids.is_empty()
        && let Some(sc) = ir.scenes.iter().find(|s| s.id == scene_id)
    {
        let mut raw_ids = Vec::new();
        collect_scene_raw_ids(&sc.ops, &mut raw_ids);
        for id in raw_ids {
            if collected.duplicate_ids.contains(&id) && !duplicate_ids_in_scene.contains(&id) {
                duplicate_ids_in_scene.push(id);
            }
        }
    }

    if scene_lines.is_empty() {
        return Ok(ProductionPlanOutcome::NoTargets {
            reason: format!(
                "シーン {scene_id} に行 ID 付きの行がありません（先に保存して行 ID を付与してください）"
            ),
        });
    }

    let speaker_filter: Option<BTreeSet<&str>> = req.speakers.as_ref().and_then(|list| {
        let set: BTreeSet<&str> = list
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        (!set.is_empty()).then_some(set)
    });

    let line_in_scope = |line: &TranslatableLine| -> bool {
        match line.kind {
            TranslatableLineKind::Say => speaker_filter
                .as_ref()
                .is_none_or(|set| line.speaker.as_deref().is_some_and(|sp| set.contains(sp))),
            TranslatableLineKind::Narrate => {
                req.scope == ActingNotesScope::DialogueAndNarration && speaker_filter.is_none()
            }
            TranslatableLineKind::ChoicePrompt | TranslatableLineKind::ChoiceOption => false,
        }
    };

    let mut eligible: Vec<TranslatableLine> = Vec::new();
    if let Some(explicit_ids) = &req.line_ids {
        let mut seen = BTreeSet::new();
        for raw_id in explicit_ids {
            let norm = normalize_line_id(raw_id).map_err(|e| e.to_string())?;
            if !seen.insert(norm.clone()) {
                continue;
            }
            let Some(line) = scene_lines.iter().find(|l| l.line_id == norm) else {
                return Err(format!(
                    "指定された行ID ^{norm} はシーン {scene_id} の有効な行ではありません"
                ));
            };
            if !line_in_scope(line) {
                return Err(format!(
                    "指定された行ID ^{norm} は選択中の範囲・話者フィルタの対象外です"
                ));
            }
            if req.only_uncommented && comments.comments.contains_key(&line.line_id) {
                continue;
            }
            eligible.push((*line).clone());
        }
    } else {
        for line in &scene_lines {
            if !line_in_scope(line) {
                continue;
            }
            if req.only_uncommented && comments.comments.contains_key(&line.line_id) {
                continue;
            }
            eligible.push((*line).clone());
        }
    }

    if eligible.is_empty() {
        let reason = if req.only_uncommented {
            format!(
                "シーン {scene_id} に未記入の対象行はありません（すべての対象行に既にメモがあります）"
            )
        } else {
            format!("シーン {scene_id} に選択条件へ一致する対象行がありません")
        };
        return Ok(ProductionPlanOutcome::NoTargets { reason });
    }

    let total_eligible_lines = eligible.len();
    let max_chars = chunk_char_limit_for_output(output_tokens);
    let chunks = split_lines_into_chunks(&eligible, DEFAULT_CHUNK_MAX_LINES, max_chars);
    let target_lines = chunks.first().cloned().unwrap_or_default();
    let target_line_ids: Vec<String> = target_lines.iter().map(|l| l.line_id.clone()).collect();
    let next_chunk_line_ids: Vec<String> = chunks
        .get(1)
        .map(|c| c.iter().map(|l| l.line_id.clone()).collect())
        .unwrap_or_default();
    let remaining_line_ids: Vec<String> = chunks
        .iter()
        .skip(1)
        .flat_map(|c| c.iter().map(|l| l.line_id.clone()))
        .collect();

    // 対象行の既存メモ不変ベースライン
    let mut baseline_comments = BTreeMap::new();
    for line in &target_lines {
        let existing = comments.comments.get(&line.line_id);
        let origin = existing
            .and_then(|c| {
                sources
                    .production
                    .effective_origin(COMMENTS_FILE, &line.line_id, &c.text)
            })
            .map(str::to_owned);
        baseline_comments.insert(
            line.line_id.clone(),
            (
                existing.map(|c| c.text.clone()),
                existing.and_then(|c| c.kind.clone()),
                origin,
            ),
        );
    }

    // 同一シーン内の既存コメント（読取専用の参考文脈：only_uncommented 時も参考として渡すが、出力対象からは厳格除外）
    let mut existing_comment_samples = Vec::new();
    for line in &scene_lines {
        if let Some(c) = comments.comments.get(&line.line_id) {
            existing_comment_samples.push((
                line.line_id.clone(),
                speaker_label(project, line),
                c.kind.clone(),
                c.text.clone(),
            ));
            if existing_comment_samples.len() >= MAX_EXISTING_COMMENT_SAMPLES {
                break;
            }
        }
    }

    let mut disclosure_categories = Vec::new();
    if !existing_comment_samples.is_empty() {
        disclosure_categories.push(format!("既存の演出・収録メモ（{COMMENTS_FILE}）"));
    }
    if !scene_relationship_entries(project, ir, scene_id).is_empty() {
        disclosure_categories.push("登場キャラ間の関係性".to_owned());
    }

    let mut prompt = base_task.prompt.clone().unwrap_or_default();
    if !prompt.is_empty() && !prompt.ends_with('\n') {
        prompt.push('\n');
    }
    if let Some(dir) = req
        .direction
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        prompt.push('\n');
        prompt.push_str(&fenced_user_note("演出・収録方針", dir));
        prompt.push('\n');
    }
    if req.only_uncommented {
        prompt.push_str(
            "\n※ 既にメモがある行は参考文脈にのみ含まれています。出力には以下の対象行 ID のみを含めてください。\n",
        );
    }
    prompt.push_str(&format!(
        "\n演技メモ提案の対象行（全 {} 行）：\n",
        target_lines.len()
    ));
    for line in &target_lines {
        let kind = kind_label(line.kind, line.style.as_deref());
        let sp = speaker_label(project, line)
            .map(|s| format!(" 話者:{s}"))
            .unwrap_or_default();
        let escaped_src = line.text.replace('\n', "\\n");
        prompt.push_str(&format!(
            "- [{}] ({kind}{sp}) {escaped_src}\n",
            line.line_id
        ));
    }

    let mut task = base_task.clone();
    task.prompt = Some(prompt);
    task.target_scene = Some(scene_id.to_owned());
    task.target_lang = None;
    task.production_context = Some(Box::new(ProductionContextData {
        lang: None,
        scene_id: scene_id.to_owned(),
        target_lines,
        baseline_translations: BTreeMap::new(),
        baseline_comments,
        existing_translation_samples: Vec::new(),
        existing_comment_samples,
        only_uncommented: req.only_uncommented,
        disclosure_categories: disclosure_categories.clone(),
    }));

    Ok(ProductionPlanOutcome::Ready(Box::new(
        PlannedProductionTask {
            task,
            target_line_ids,
            total_eligible_lines,
            next_chunk_line_ids,
            remaining_line_ids,
            duplicate_ids_in_scene,
            has_yaml_comments: comments.has_comments,
            disclosure_categories,
        },
    )))
}

fn collect_scene_raw_ids(ops: &[scn_lang::ir::Op], ids: &mut Vec<String>) {
    for op in ops {
        match op {
            scn_lang::ir::Op::Say {
                line_id: Some(id), ..
            }
            | scn_lang::ir::Op::Narrate {
                line_id: Some(id), ..
            } => ids.push(id.clone()),
            scn_lang::ir::Op::Choice {
                line_id, options, ..
            } => {
                if let Some(id) = line_id {
                    ids.push(id.clone());
                }
                for opt in options {
                    if let Some(id) = &opt.line_id {
                        ids.push(id.clone());
                    }
                    collect_scene_raw_ids(&opt.body, ids);
                }
            }
            scn_lang::ir::Op::If {
                branches,
                else_body,
                ..
            } => {
                for b in branches {
                    collect_scene_raw_ids(&b.body, ids);
                }
                if let Some(e) = else_body {
                    collect_scene_raw_ids(e, ids);
                }
            }
            _ => {}
        }
    }
}

/// `output: translations` の JSON Schema（全 5 系統互換、`required` は必須項目のみ。T6-11、D105）。
pub fn translations_schema() -> OutputSchema {
    OutputSchema {
        name: "translations".to_owned(),
        schema: json!({
            "type": "object",
            "properties": {
                "translations": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "line": {"type": "string"},
                            "text": {"type": "string"},
                            "note": {"type": ["string", "null"]},
                        },
                        "required": ["line", "text"],
                    },
                },
            },
            "required": ["translations"],
        }),
    }
}

/// `output: acting_notes` の JSON Schema（全 5 系統互換。T6-12、D105）。
pub fn acting_notes_schema() -> OutputSchema {
    OutputSchema {
        name: "notes".to_owned(),
        schema: json!({
            "type": "object",
            "properties": {
                "notes": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "line": {"type": "string"},
                            "emotion": {"type": ["string", "null"]},
                            "tempo": {"type": ["string", "null"]},
                            "note": {"type": "string"},
                        },
                        "required": ["line", "note"],
                    },
                },
            },
            "required": ["notes"],
        }),
    }
}

struct RawTranslation {
    line: String,
    text: String,
    note: Option<String>,
}

struct RawActingNote {
    line: String,
    emotion: Option<String>,
    tempo: Option<String>,
    note: String,
}

fn opt_clean_str(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(strip_thinking_blocks)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// 翻訳応答 JSON を厳格検証し、不変ベースラインと `{=式}` 警告・`missing_line_ids` を算出する（T6-11、D105）。
/// `<think>...</think>` の除去は空判定・`{=式}` 検証の前に実行する。
pub fn parse_translations_report(
    raw_text: &str,
    prod_ctx: Option<&ProductionContextData>,
) -> (
    Vec<TranslationProposalItem>,
    Vec<String>,
    Vec<String>,
    ParseKind,
) {
    let (raw_items, mut unread, kind) = parse_json_items_report(raw_text, "translations", &|v| {
        let line = v.get("line")?.as_str()?.trim();
        let raw_text = v.get("text")?.as_str()?;
        let cleaned = strip_thinking_blocks(raw_text)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let norm_line = line.strip_prefix('^').unwrap_or(line).trim();
        if norm_line.is_empty() || cleaned.trim().is_empty() {
            return None;
        }
        Some(RawTranslation {
            line: norm_line.to_owned(),
            text: cleaned,
            note: opt_clean_str(v, "note"),
        })
    });

    let Some(ctx) = prod_ctx else {
        unread.push("翻訳対象行のコンテキストが無いため応答を検証できませんでした".to_owned());
        return (Vec::new(), Vec::new(), unread, kind);
    };

    let target_map: BTreeMap<&str, &TranslatableLine> = ctx
        .target_lines
        .iter()
        .map(|l| (l.line_id.as_str(), l))
        .collect();
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();

    for raw in raw_items {
        let Some(&src_line) = target_map.get(raw.line.as_str()) else {
            unread.push(format!("対象外の行ID ^{} の翻訳提案を省きました", raw.line));
            continue;
        };
        if !seen.insert(raw.line.clone()) {
            unread.push(format!(
                "重複した行ID ^{} の翻訳提案を省きました（最初の案を採用）",
                raw.line
            ));
            continue;
        }
        let (baseline_text, baseline_state, baseline_origin) = ctx
            .baseline_translations
            .get(&raw.line)
            .cloned()
            .unwrap_or((None, TranslationLineState::Untranslated, None));
        let protected_existing = is_protected_translation(
            baseline_text.as_deref(),
            baseline_state,
            baseline_origin.as_deref(),
        );
        let warnings = validate_translation_text(src_line, &raw.text);
        items.push(TranslationProposalItem {
            line: raw.line,
            text: raw.text,
            note: raw.note,
            source_text: src_line.text.clone(),
            source_hash: src_line.source_hash.clone(),
            speaker: src_line.speaker.clone(),
            line_kind: src_line.kind,
            baseline_text,
            baseline_state,
            baseline_origin,
            protected_existing,
            warnings,
        });
    }

    let missing_line_ids: Vec<String> = ctx
        .target_lines
        .iter()
        .filter(|l| !seen.contains(&l.line_id))
        .map(|l| l.line_id.clone())
        .collect();

    if items.is_empty() && kind == ParseKind::ExplicitEmpty && !ctx.target_lines.is_empty() {
        unread.push(format!(
            "対象行 {} 件に対して翻訳結果が空配列で返されました",
            ctx.target_lines.len()
        ));
    }

    (items, missing_line_ids, unread, kind)
}

/// 収録演技メモ応答 JSON を厳格検証し、不変ベースラインと二重角括弧回避整形を付与する（T6-12、D105）。
/// `<think>...</think>` の除去は空判定・整形の前に実行する。
pub fn parse_acting_notes_report(
    raw_text: &str,
    prod_ctx: Option<&ProductionContextData>,
) -> (Vec<ActingNoteProposalItem>, Vec<String>, ParseKind) {
    let (raw_items, mut unread, kind) = parse_json_items_report(raw_text, "notes", &|v| {
        let line = v.get("line")?.as_str()?.trim();
        let raw_note = v.get("note")?.as_str()?;
        let cleaned_note = strip_thinking_blocks(raw_note)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let note = cleaned_note.trim();
        let norm_line = line.strip_prefix('^').unwrap_or(line).trim();
        if norm_line.is_empty() || note.is_empty() {
            return None;
        }
        Some(RawActingNote {
            line: norm_line.to_owned(),
            emotion: opt_clean_str(v, "emotion"),
            tempo: opt_clean_str(v, "tempo"),
            note: note.to_owned(),
        })
    });

    let Some(ctx) = prod_ctx else {
        unread.push("演技メモ対象行のコンテキストが無いため応答を検証できませんでした".to_owned());
        return (Vec::new(), unread, kind);
    };

    let target_map: BTreeMap<&str, &TranslatableLine> = ctx
        .target_lines
        .iter()
        .map(|l| (l.line_id.as_str(), l))
        .collect();
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();

    for raw in raw_items {
        let Some(&src_line) = target_map.get(raw.line.as_str()) else {
            let reason = if ctx.only_uncommented {
                format!(
                    "対象外（または既存メモあり）の行ID ^{} の演技メモ案を省きました",
                    raw.line
                )
            } else {
                format!("対象外の行ID ^{} の演技メモ案を省きました", raw.line)
            };
            unread.push(reason);
            continue;
        };
        if !seen.insert(raw.line.clone()) {
            unread.push(format!(
                "重複した行ID ^{} の演技メモ案を省きました（最初の案を採用）",
                raw.line
            ));
            continue;
        }
        let (existing_text, existing_kind, existing_origin) = ctx
            .baseline_comments
            .get(&raw.line)
            .cloned()
            .unwrap_or((None, None, None));
        let formatted = format_acting_note(raw.emotion.as_deref(), raw.tempo.as_deref(), &raw.note);
        items.push(ActingNoteProposalItem {
            line: raw.line,
            emotion: raw.emotion,
            tempo: raw.tempo,
            note: raw.note,
            formatted,
            source_text: src_line.text.clone(),
            source_hash: src_line.source_hash.clone(),
            speaker: src_line.speaker.clone(),
            line_kind: src_line.kind,
            existing_text,
            existing_kind,
            existing_origin,
        });
    }

    (items, unread, kind)
}

/// 履歴・バッチ再表示時のライブ翻訳照合結果（T6-11、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveTranslationCheck {
    pub line: String,
    pub live_state: TranslationLineState,
    pub source_changed: bool,
    pub concurrent_edit: bool,
    pub live_text: Option<String>,
    pub live_origin: Option<String>,
    pub protected_existing: bool,
    pub adoptable: bool,
    pub reason: Option<String>,
}

/// 翻訳提案一覧を現行 IR・現行 `i18n/<lang>.yaml`・最新出自と再照合する（履歴・バッチ UI 共通）。
pub fn verify_translation_items_live(
    ir: &Ir,
    lang: &str,
    file: &TranslationFile,
    provenance: &Provenance,
    items: &[TranslationProposalItem],
) -> Vec<LiveTranslationCheck> {
    if let Some(problem) = &file.problem {
        return items
            .iter()
            .map(|item| LiveTranslationCheck {
                line: item.line.clone(),
                live_state: TranslationLineState::Ambiguous,
                source_changed: false,
                concurrent_edit: false,
                live_text: None,
                live_origin: None,
                protected_existing: true,
                adoptable: false,
                reason: Some(format!(
                    "翻訳ファイルが壊れているため採用できません：{problem}"
                )),
            })
            .collect();
    }
    let collected = collect_project_lines(ir);
    let rel = format!("{I18N_DIR}/{lang}.yaml");
    let latest_fields = provenance.latest_fields();
    items
        .iter()
        .map(|item| {
            let live_text = file.entries.get(&item.line).cloned();
            let prior_rec = latest_fields
                .get(&(rel.as_str(), item.line.as_str()))
                .copied();
            let live_origin = live_text
                .as_deref()
                .and_then(|t| effective_production_origin(prior_rec, t))
                .map(str::to_owned);
            if collected.duplicate_ids.contains(&item.line) {
                return LiveTranslationCheck {
                    line: item.line.clone(),
                    live_state: TranslationLineState::Ambiguous,
                    source_changed: false,
                    concurrent_edit: false,
                    live_text,
                    live_origin,
                    protected_existing: true,
                    adoptable: false,
                    reason: Some("作品内で重複する行IDのため採用できません".to_owned()),
                };
            }
            let Some(line) = collected.get(&item.line) else {
                return LiveTranslationCheck {
                    line: item.line.clone(),
                    live_state: TranslationLineState::Ambiguous,
                    source_changed: true,
                    concurrent_edit: false,
                    live_text,
                    live_origin,
                    protected_existing: true,
                    adoptable: false,
                    reason: Some("本文に存在しない行IDです".to_owned()),
                };
            };
            let live_state = classify_translation_line(line, file, &collected.duplicate_ids);
            let source_changed = line.source_hash != item.source_hash;
            let concurrent_edit = live_text != item.baseline_text;
            let protected_existing =
                is_protected_translation(live_text.as_deref(), live_state, live_origin.as_deref());
            let (adoptable, reason) = if source_changed {
                (false, Some("生成後に原文が変更されています".to_owned()))
            } else if concurrent_edit {
                (false, Some("生成後に訳文が更新されています".to_owned()))
            } else {
                (true, None)
            };
            LiveTranslationCheck {
                line: item.line.clone(),
                live_state,
                source_changed,
                concurrent_edit,
                live_text,
                live_origin,
                protected_existing,
                adoptable,
                reason,
            }
        })
        .collect()
}

/// 履歴再表示時のライブ演技メモ照合結果（T6-12、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveActingNoteCheck {
    pub line: String,
    pub source_changed: bool,
    pub concurrent_edit: bool,
    pub live_text: Option<String>,
    pub live_kind: Option<String>,
    pub live_origin: Option<String>,
    pub adoptable: bool,
    pub reason: Option<String>,
}

/// 演技メモ提案一覧を現行 IR・現行 `notes/comments.yaml`・最新出自と再照合する。
pub fn verify_acting_note_items_live(
    ir: &Ir,
    comments: &CommentsData,
    provenance: &Provenance,
    items: &[ActingNoteProposalItem],
) -> Vec<LiveActingNoteCheck> {
    if let Some(problem) = &comments.problem {
        return items
            .iter()
            .map(|item| LiveActingNoteCheck {
                line: item.line.clone(),
                source_changed: false,
                concurrent_edit: false,
                live_text: None,
                live_kind: None,
                live_origin: None,
                adoptable: false,
                reason: Some(format!(
                    "行コメントファイルが壊れているため採用できません：{problem}"
                )),
            })
            .collect();
    }
    let collected = collect_project_lines(ir);
    let latest_fields = provenance.latest_fields();
    items
        .iter()
        .map(|item| {
            let live_comment = comments.comments.get(&item.line);
            let live_text = live_comment.map(|c| c.text.clone());
            let live_kind = live_comment.and_then(|c| c.kind.clone());
            let prior_rec = latest_fields
                .get(&(COMMENTS_FILE, item.line.as_str()))
                .copied();
            let live_origin = live_comment
                .and_then(|c| effective_production_origin(prior_rec, &c.text))
                .map(str::to_owned);
            if collected.duplicate_ids.contains(&item.line) {
                return LiveActingNoteCheck {
                    line: item.line.clone(),
                    source_changed: false,
                    concurrent_edit: false,
                    live_text,
                    live_kind,
                    live_origin,
                    adoptable: false,
                    reason: Some("作品内で重複する行IDのため採用できません".to_owned()),
                };
            }
            let Some(line) = collected.get(&item.line) else {
                return LiveActingNoteCheck {
                    line: item.line.clone(),
                    source_changed: true,
                    concurrent_edit: false,
                    live_text,
                    live_kind,
                    live_origin,
                    adoptable: false,
                    reason: Some("本文に存在しない行IDです".to_owned()),
                };
            };
            let source_changed = line.source_hash != item.source_hash;
            let concurrent_edit =
                live_text != item.existing_text || live_kind != item.existing_kind;
            let (adoptable, reason) = if source_changed {
                (false, Some("生成後に原文が変更されています".to_owned()))
            } else if concurrent_edit {
                (
                    false,
                    Some("生成後に行コメントが更新されています".to_owned()),
                )
            } else {
                (true, None)
            };
            LiveActingNoteCheck {
                line: item.line.clone(),
                source_changed,
                concurrent_edit,
                live_text,
                live_kind,
                live_origin,
                adoptable,
                reason,
            }
        })
        .collect()
}

/// 実制作出力種別（`Translations` / `ActingNotes`）か判定する。
pub fn is_production_output(output: TaskOutput) -> bool {
    matches!(output, TaskOutput::Translations | TaskOutput::ActingNotes)
}
