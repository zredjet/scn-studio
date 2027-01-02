//! 章・ルート・作品全体（および単一シーン全チャンク）の一括 AI 多言語翻訳エンジン（T6-11、D105）。
//!
//! - 原則：実行中は `i18n/<lang>.yaml` へ一切自動書込しない。
//! - 言語別に独立したチェックポイント `.cache/ai-translate-batch-<lang>.json`（`cache.rs` 経由の OS ロック・
//!   シンボリックリンク拒否・15 MiB 事前サイズ上限検証・`batch_id`/`revision` CAS）へ保存する。
//! - 計画時にチャンクの行 ID 集合と各行の不変ベースライン（`source_hash`・既存訳・出自）を凍結し、
//!   一部採用後の再開や欠落 ID の `Partial` 部分再試行でもチャンク境界ずれや再課金を防ぐ。
//! - `RunOptions { prefix_mode: FixedPrefix, cache_prefix: true, enforce_digest: true }` で
//!   Wave 0 の Prompt Caching ヒット率を最大化する。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::batch::{MAX_CONSECUTIVE_TRANSIENT_ERRORS, classify_run_error};
use super::client::{AiError, Usage};
use super::connection::{Connection, ModelRole};
use super::context::{AssembleOptions, ContextSources, PrefixMode, assemble_with_options};
use super::history::{sanitize_persisted_error, strip_thinking_blocks};
use super::production::{
    DEFAULT_CHUNK_MAX_LINES, ProductionPlanOutcome, TranslateMode, TranslateRequest,
    TranslationProposalItem, chunk_char_limit_for_output, plan_translation_task,
    split_lines_into_chunks,
};
use super::repair::{RepairPolicy, is_truncated_stop_reason, refusal_or_filter_reason};
use super::run::{RunError, RunOptions, RunOutcome, content_digest};
use super::task::AiTask;
use scn_lang::i18n::{
    TranslatableLine, TranslationLineState, classify_translation_line, collect_project_lines,
    is_valid_lang,
};
use scn_lang::ir::Ir;
use scn_lang::project::{Project, ensure_inside_root};
use scn_lang::provenance::now as timestamp_now;
use scn_workspace::cache::{
    CACHE_DIR, CacheRead, CorruptPolicy, read_cache_json, remove_cache_file, update_cache_json,
};

/// 一括翻訳チェックポイントのスキーマバージョン。
pub const TRANSLATE_BATCH_SCHEMA_VERSION: u32 = 1;
/// `.cache/` 読込上限（16 MiB）を下回る書込前サイズ上限（15 MiB）。
pub const MAX_TRANSLATE_BATCH_BYTES: usize = 15 * 1024 * 1024;
/// チェックポイントファイル名の接頭辞。
const TRANSLATE_BATCH_PREFIX: &str = "ai-translate-batch-";
const TRANSLATE_BATCH_SUFFIX: &str = ".json";

static TRANSLATE_BATCH_SEQ: AtomicU64 = AtomicU64::new(1);

/// 一括翻訳バッチの対象範囲（単一シーン全チャンク・章・ルート・作品全体。T6-11、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TranslateBatchScope {
    Scene {
        scene_id: String,
    },
    Chapter {
        file: String,
    },
    Route {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<String>,
        #[serde(default)]
        include_common: bool,
    },
    Project,
}

/// 一括翻訳チャンクの実行状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TranslateChunkStatus {
    Pending,
    Done,
    /// 有効な翻訳提案を一部取得できたが、要求行 ID の一部が欠落した状態（欠落行のみ再試行可）。
    Partial {
        missing_line_ids: Vec<String>,
    },
    Skipped,
    Failed {
        code: String,
        message: String,
    },
}

/// 翻訳提案 1 行の採用／却下状態（チェックポイント内で永続化）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslateProposalResolution {
    #[default]
    Pending,
    Adopted,
    Rejected,
}

/// チェックポイントへ保持する 1 行分の翻訳提案と解決状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTranslateProposal {
    pub item: TranslationProposalItem,
    #[serde(default)]
    pub resolution: TranslateProposalResolution,
}

/// 計画時に凍結した 1 チャンク分の翻訳ジョブ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslateChunkJob {
    /// 不変ジョブキー（`<lang>\t<scene_id>\t<line_ids_hash>`）。
    pub key: String,
    pub scene_id: String,
    pub scene_title: String,
    pub file: String,
    pub chunk_index: usize,
    pub chunk_total: usize,
    /// 計画時に凍結した対象行 ID 列（一部採用後も境界がずれない）。
    pub line_ids: Vec<String>,
    /// 計画時の `(line_id -> source_hash)`。
    pub line_source_hashes: BTreeMap<String, String>,
    /// 再開照合用ダイジェスト（可変な同シーン既存訳を含めない）。
    pub input_digest: String,
    pub status: TranslateChunkStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<ModelRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(default)]
    pub repaired: bool,
    #[serde(default)]
    pub fixed_prefix: bool,
    #[serde(default)]
    pub proposals: Vec<StoredTranslateProposal>,
}

/// 一括翻訳バッチの実行状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslateBatchStatus {
    #[default]
    Idle,
    Running,
    Completed,
    Cancelled,
    Stopped,
}

/// 一括翻訳チェックポイント（`.cache/ai-translate-batch-<lang>.json`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslateBatchCheckpoint {
    pub schema_version: u32,
    #[serde(default)]
    pub revision: u64,
    pub batch_id: String,
    pub lang: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang_label: Option<String>,
    pub scope: Option<TranslateBatchScope>,
    #[serde(default)]
    pub mode: TranslateMode,
    #[serde(default = "default_true")]
    pub skip_stubs: bool,
    #[serde(default)]
    pub instructions_hash: String,
    /// 再開時に元の翻訳方針を正確に引き継ぐための保存本文（T6-11）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub status: TranslateBatchStatus,
    #[serde(default)]
    pub execution_signature: String,
    #[serde(default)]
    pub jobs: Vec<TranslateChunkJob>,
    #[serde(default)]
    pub usage_total: Usage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_reason: Option<String>,
}

fn default_true() -> bool {
    true
}

/// 一括翻訳の計画結果（フロント確認・実行前スナップショット固定用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TranslateBatchPlan {
    pub batch_id: String,
    pub lang: String,
    pub lang_label: Option<String>,
    pub scope: TranslateBatchScope,
    pub mode: TranslateMode,
    pub skip_stubs: bool,
    pub resume: bool,
    pub total_chunks: usize,
    pub pending_chunks: usize,
    pub skipped_chunks: usize,
    pub partial_retry_chunks: usize,
    pub total_target_lines: usize,
    pub target_scenes: usize,
    pub execution_signature: String,
    pub model_label: String,
    pub destination: String,
    pub cloud: bool,
    pub confirm_before_send: bool,
    pub has_existing_pending_proposals: bool,
    pub has_yaml_comments: bool,
    pub disclosure_categories: Vec<String>,
    /// 再開時に計画時の指示と異なる方針が指定されたか・完了済みチャンクの再実行件数。
    #[serde(default)]
    pub instructions_changed: bool,
    #[serde(default)]
    pub regenerating_done_chunks: usize,
    /// 計画時に凍結した翻訳方針（再開時に元の条件を自動引継ぎする）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_instructions: Option<String>,
    /// 計画時にディスク上で観測した既存チェックポイントの `(batch_id, revision)`（破棄承認の CAS 拘束用）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_existing_batch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_existing_revision: Option<u64>,
    pub jobs: Vec<TranslateChunkJob>,
    /// 各ジョブの今回実際に送信する行 ID 列（通常は `job.line_ids`、`Partial` 再開時は未完了行のみ）。
    #[serde(skip)]
    pub run_line_ids_by_key: BTreeMap<String, Vec<String>>,
}

/// 実行中の進捗コールバック情報。
#[derive(Debug, Clone, Serialize)]
pub struct TranslateBatchProgress {
    pub batch_id: String,
    pub lang: String,
    pub completed: usize,
    pub total: usize,
    pub done: usize,
    pub partial: usize,
    pub skipped: usize,
    pub failed: usize,
    pub current_scene: Option<String>,
    pub current_scene_title: Option<String>,
    pub current_chunk: Option<usize>,
    pub current_chunk_total: Option<usize>,
    pub usage_total: Usage,
    pub status: TranslateBatchStatus,
    pub stopped_reason: Option<String>,
}

/// 翻訳バッチ実行結果。
#[derive(Debug, Clone)]
pub struct TranslateBatchRunOutcome {
    pub checkpoint: TranslateBatchCheckpoint,
    pub stopped: Option<String>,
}

/// 翻訳バッチのホスト（テスト時はモック、アプリ実行時は Tauri が実装）。
pub trait TranslateBatchHost {
    #[allow(clippy::too_many_arguments)]
    fn run_chunk(
        &mut self,
        task: &AiTask,
        scene_id: &str,
        conn: &Connection,
        options: RunOptions,
        confirmed_digest: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<RunOutcome, RunError>;

    fn save_checkpoint(
        &mut self,
        checkpoint: &TranslateBatchCheckpoint,
        expected_batch_id: Option<&str>,
        expected_revision: Option<u64>,
        allow_discard_pending: bool,
    ) -> Result<(), String>;

    fn on_progress(&mut self, progress: &TranslateBatchProgress);
}

/// 言語コードから `.cache/` 内の独立チェックポイントファイル名を返す。
pub fn translate_batch_file_name(lang: &str) -> Result<String, String> {
    if !is_valid_lang(lang) {
        return Err(format!("言語コードが不正です：{lang}"));
    }
    Ok(format!(
        "{TRANSLATE_BATCH_PREFIX}{lang}{TRANSLATE_BATCH_SUFFIX}"
    ))
}

/// 作品フォルダ `.cache/` にチェックポイントが存在する言語コード一覧を返す。
pub fn list_translate_batch_languages(root: &Path) -> Result<Vec<String>, String> {
    let dir = root.join(CACHE_DIR);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    ensure_inside_root(root, &dir).map_err(|e| e.to_string())?;
    let meta = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!(
            "{CACHE_DIR} がシンボリックリンクまたは通常フォルダではありません"
        ));
    }
    let mut langs = BTreeSet::new();
    let entries = fs::read_dir(&dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(m) = fs::symlink_metadata(&path) else {
            continue;
        };
        if m.file_type().is_symlink() || !m.file_type().is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(rest) = name.strip_prefix(TRANSLATE_BATCH_PREFIX)
            && let Some(lang) = rest.strip_suffix(TRANSLATE_BATCH_SUFFIX)
            && is_valid_lang(lang)
        {
            langs.insert(lang.to_owned());
        }
    }
    Ok(langs.into_iter().collect())
}

/// チェックポイントに未採用（`Pending`）の翻訳提案が残っているか判定する。
pub fn has_unadopted_translate_proposals(cp: &TranslateBatchCheckpoint) -> bool {
    cp.jobs.iter().any(|j| {
        j.proposals
            .iter()
            .any(|p| p.resolution == TranslateProposalResolution::Pending)
    })
}

/// 指定言語の翻訳バッチチェックポイントを読み込む。
pub fn read_translate_batch_checkpoint(
    root: &Path,
    lang: &str,
) -> Result<Option<TranslateBatchCheckpoint>, String> {
    let lang = scn_lang::i18n::ensure_canonical_lang(root, lang).map_err(|e| e.to_string())?;
    let file_name = translate_batch_file_name(&lang)?;
    match read_cache_json::<TranslateBatchCheckpoint>(root, &file_name) {
        CacheRead::Missing => Ok(None),
        CacheRead::Ok(cp) => {
            if cp.schema_version != TRANSLATE_BATCH_SCHEMA_VERSION {
                return Err(format!(
                    ".cache/{file_name} は対応していないバージョン（v{}）のため再開できません（クリアしてやり直してください）",
                    cp.schema_version
                ));
            }
            if cp.batch_id.trim().is_empty() || cp.lang != lang {
                return Err(format!(
                    ".cache/{file_name} の形式が不正です（クリアしてやり直してください）"
                ));
            }
            Ok(Some(cp))
        }
        CacheRead::Corrupt(msg) | CacheRead::Error(msg) => Err(msg),
    }
}

/// チェックポイントの直列化サイズを検証し、`batch_id`/`revision` CAS 付きで保存する（T6-11、D105）。
/// - `expected_batch_id == None`: 計画時にチェックポイントが不在だった新規バッチ保存。
///   途中で別ウィンドウが新規チェックポイントを作成していた場合は競合として拒否する。
/// - `expected_batch_id == Some(id)`: 計画／前回保存時に観測した `(batch_id, revision)` と
///   ディスクが一致するときだけ更新（または `allow_discard_pending` 付きで新規バッチへ置換）する。
pub fn save_translate_batch_checkpoint_checked(
    root: &Path,
    checkpoint: &TranslateBatchCheckpoint,
    expected_batch_id: Option<&str>,
    expected_revision: Option<u64>,
    allow_discard_pending: bool,
) -> Result<(), String> {
    let _ =
        scn_lang::i18n::ensure_canonical_lang(root, &checkpoint.lang).map_err(|e| e.to_string())?;
    let file_name = translate_batch_file_name(&checkpoint.lang)?;
    let bytes = serde_json::to_vec_pretty(checkpoint)
        .map_err(|e| format!("翻訳チェックポイントを直列化できません：{e}"))?;
    if bytes.len() > MAX_TRANSLATE_BATCH_BYTES {
        return Err(format!(
            "翻訳チェックポイントのサイズ（{} bytes）が上限（{} bytes）を超えているため保存できません。採用済みの案を反映してクリアしてください",
            bytes.len(),
            MAX_TRANSLATE_BATCH_BYTES
        ));
    }

    update_cache_json::<TranslateBatchCheckpoint, ()>(
        root,
        &file_name,
        CorruptPolicy::FailClosed,
        |disk| {
            let replacing_different_batch =
                !disk.batch_id.is_empty() && disk.batch_id != checkpoint.batch_id;
            if let Some(expected) = expected_batch_id {
                if disk.batch_id.is_empty() {
                    return Err(
                        "翻訳バッチのチェックポイントが消去されたため中断しました".to_owned()
                    );
                }
                if disk.batch_id != expected {
                    return Err(
                        "別の翻訳バッチセッションがチェックポイントを更新したため中断しました"
                            .to_owned(),
                    );
                }
                if let Some(rev) = expected_revision
                    && disk.revision != rev
                {
                    return Err(
                        "別の翻訳バッチセッションがチェックポイントを更新したため中断しました"
                            .to_owned(),
                    );
                }
            } else if !disk.batch_id.is_empty() {
                if has_unadopted_translate_proposals(disk) && !allow_discard_pending {
                    return Err(format!(
                        "言語 {} の未採用の翻訳提案がチェックポイントに残っています。確認のうえで破棄するか、先に採用してください",
                        checkpoint.lang
                    ));
                }
                if expected_revision.is_some() || replacing_different_batch {
                    return Err(
                        "計画作成後に別の翻訳バッチがチェックポイントを作成したため中止しました。最新状態を確認して計画を作り直してください"
                            .to_owned(),
                    );
                }
            }
            if replacing_different_batch
                && has_unadopted_translate_proposals(disk)
                && !allow_discard_pending
            {
                return Err(format!(
                    "言語 {} の未採用の翻訳提案がチェックポイントに残っています。確認のうえで破棄するか、先に採用してください",
                    checkpoint.lang
                ));
            }
            *disk = checkpoint.clone();
            Ok((true, ()))
        },
    )
}

/// 指定言語の翻訳バッチチェックポイントを削除する（強制削除・破損修復用）。
pub fn clear_translate_batch_checkpoint(root: &Path, lang: &str) -> Result<(), String> {
    let lang = scn_lang::i18n::ensure_canonical_lang(root, lang).map_err(|e| e.to_string())?;
    let file_name = translate_batch_file_name(&lang)?;
    remove_cache_file(root, &file_name)
}

/// 指定言語の翻訳バッチチェックポイントを、未採用提案の保護と `batch_id`/`revision` CAS 付きで削除する。
/// 破損ファイルの場合は `allow_discard_pending == true` で修復削除できる。
pub fn clear_translate_batch_checkpoint_checked(
    root: &Path,
    lang: &str,
    expected_batch_id: Option<&str>,
    expected_revision: Option<u64>,
    allow_discard_pending: bool,
) -> Result<(), String> {
    let lang = scn_lang::i18n::ensure_canonical_lang(root, lang).map_err(|e| e.to_string())?;
    let file_name = translate_batch_file_name(&lang)?;
    match read_translate_batch_checkpoint(root, &lang) {
        Ok(None) => return Ok(()),
        Ok(Some(cp)) => {
            if let Some(exp_id) = expected_batch_id
                && cp.batch_id != exp_id
            {
                return Err(
                    "チェックポイントが別のバッチへ置き換わっているため消去を中止しました。最新状態を確認してください"
                        .to_owned(),
                );
            }
            if let Some(exp_rev) = expected_revision
                && cp.revision != exp_rev
            {
                return Err(
                    "チェックポイントが更新されているため消去を中止しました。最新状態を確認してください"
                        .to_owned(),
                );
            }
            if has_unadopted_translate_proposals(&cp) && !allow_discard_pending {
                return Err(format!(
                    "言語 {lang} のチェックポイントに未採用の翻訳提案が残っています。確認のうえで破棄してください"
                ));
            }
        }
        Err(_) if allow_discard_pending => {
            // 破損チェックポイントの修復削除。
        }
        Err(e) => return Err(e),
    }
    remove_cache_file(root, &file_name)
}

/// チェックポイント内の指定行 ID の提案解決状態（`Adopted` / `Rejected` / `Pending`）を更新する。
pub fn mark_translate_batch_proposals(
    root: &Path,
    lang: &str,
    line_ids: &[String],
    resolution: TranslateProposalResolution,
) -> Result<Option<TranslateBatchCheckpoint>, String> {
    mark_translate_batch_proposals_checked(root, lang, line_ids, resolution, None, None)
}

/// `batch_id`/`revision` CAS 付きで提案解決状態を更新する（古い画面からの別バッチ誤更新を防止）。
pub fn mark_translate_batch_proposals_checked(
    root: &Path,
    lang: &str,
    line_ids: &[String],
    resolution: TranslateProposalResolution,
    expected_batch_id: Option<&str>,
    expected_revision: Option<u64>,
) -> Result<Option<TranslateBatchCheckpoint>, String> {
    let lang = scn_lang::i18n::ensure_canonical_lang(root, lang).map_err(|e| e.to_string())?;
    if line_ids.is_empty() {
        return read_translate_batch_checkpoint(root, &lang);
    }
    let file_name = translate_batch_file_name(&lang)?;
    let target_set: BTreeSet<&str> = line_ids.iter().map(String::as_str).collect();
    let mut updated_out: Option<TranslateBatchCheckpoint> = None;
    update_cache_json::<TranslateBatchCheckpoint, ()>(
        root,
        &file_name,
        CorruptPolicy::FailClosed,
        |disk| {
            if disk.batch_id.is_empty() {
                return Ok((false, ()));
            }
            if let Some(exp_id) = expected_batch_id
                && disk.batch_id != exp_id
            {
                return Err(
                    "チェックポイントが別の翻訳バッチへ置き換わっているため更新を中止しました"
                        .to_owned(),
                );
            }
            if let Some(exp_rev) = expected_revision
                && disk.revision != exp_rev
            {
                return Err(
                    "チェックポイントが別の操作で更新されたため再読み込みしてください".to_owned(),
                );
            }
            let mut changed = false;
            for job in &mut disk.jobs {
                for p in &mut job.proposals {
                    if target_set.contains(p.item.line.as_str()) && p.resolution != resolution {
                        p.resolution = resolution;
                        changed = true;
                    }
                }
            }
            if changed {
                disk.revision = disk.revision.saturating_add(1);
                disk.updated_at = timestamp_now();
                let bytes = serde_json::to_vec_pretty(disk)
                    .map_err(|e| format!("翻訳チェックポイントを直列化できません：{e}"))?;
                if bytes.len() > MAX_TRANSLATE_BATCH_BYTES {
                    return Err("翻訳チェックポイントのサイズ上限を超過しました".to_owned());
                }
            }
            updated_out = Some(disk.clone());
            Ok((changed, ()))
        },
    )?;
    Ok(updated_out)
}

fn fnv1a_hex(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for b in part.bytes().chain(std::iter::once(0x1f)) {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

fn new_translate_batch_id(lang: &str) -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let seq = TRANSLATE_BATCH_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("tr-{lang}-{ms}-{seq}")
}

fn ops_have_dialogue_or_text(ops: &[scn_lang::ir::Op]) -> bool {
    ops.iter().any(|op| match op {
        scn_lang::ir::Op::Say { .. } | scn_lang::ir::Op::Narrate { .. } => true,
        scn_lang::ir::Op::Choice {
            prompt, options, ..
        } => {
            prompt.is_some()
                || !options.is_empty()
                || options.iter().any(|o| ops_have_dialogue_or_text(&o.body))
        }
        scn_lang::ir::Op::If {
            branches,
            else_body,
            ..
        } => {
            branches.iter().any(|b| ops_have_dialogue_or_text(&b.body))
                || else_body.as_deref().is_some_and(ops_have_dialogue_or_text)
        }
        _ => false,
    })
}

fn is_stub_scene(scene: &scn_lang::ir::IrScene) -> bool {
    scene.meta.status.as_deref() == Some("stub") || !ops_have_dialogue_or_text(&scene.ops)
}

/// 対象範囲に一致するシーン ID 一覧を IR 順で抽出する。
pub fn scenes_for_translate_scope(
    ir: &Ir,
    scope: &TranslateBatchScope,
    skip_stubs: bool,
) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    match scope {
        TranslateBatchScope::Scene { scene_id } => {
            let Some(scene) = ir.scenes.iter().find(|s| s.id == *scene_id) else {
                return Err(format!("シーン {scene_id} が見つかりません"));
            };
            if !skip_stubs || !is_stub_scene(scene) {
                out.push(scene.id.clone());
            }
        }
        TranslateBatchScope::Chapter { file } => {
            let mut found_file = false;
            for scene in &ir.scenes {
                if scene.file == *file {
                    found_file = true;
                    if !skip_stubs || !is_stub_scene(scene) {
                        out.push(scene.id.clone());
                    }
                }
            }
            if !found_file {
                return Err(format!("章 {file} が見つかりません"));
            }
        }
        TranslateBatchScope::Route {
            route,
            include_common,
        } => {
            for scene in &ir.scenes {
                let matches = match route {
                    None => scene.meta.route.is_none(),
                    Some(target) => {
                        scene.meta.route.as_deref() == Some(target.as_str())
                            || (*include_common && scene.meta.route.is_none())
                    }
                };
                if matches && (!skip_stubs || !is_stub_scene(scene)) {
                    out.push(scene.id.clone());
                }
            }
        }
        TranslateBatchScope::Project => {
            for scene in &ir.scenes {
                if !skip_stubs || !is_stub_scene(scene) {
                    out.push(scene.id.clone());
                }
            }
        }
    }
    Ok(out)
}

/// 再開照合用の安定したチャンクダイジェストを算出する（可変な同シーン既存訳を含めない）。
#[allow(clippy::too_many_arguments)]
fn compute_chunk_resume_digest(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    base_task: &AiTask,
    conn: &Connection,
    lang: &str,
    mode: TranslateMode,
    scene_id: &str,
    line_ids: &[String],
    line_hashes: &BTreeMap<String, String>,
    instructions_hash: &str,
) -> String {
    let mut parts: Vec<String> = vec![
        "translate_chunk_v1".to_owned(),
        lang.to_owned(),
        format!("{mode:?}"),
        scene_id.to_owned(),
        base_task.id.clone(),
        base_task.prompt.clone().unwrap_or_default(),
        conn.execution_signature(),
        instructions_hash.to_owned(),
        sources.concept.clone().unwrap_or_default(),
        sources.style.clone().unwrap_or_default(),
    ];
    // キャラ・用語（静的設定）のハッシュ（項目内容・本文変更を確実に検知）
    let mut entry_sigs: Vec<String> = project
        .bible
        .entries
        .iter()
        .map(|e| {
            let fields = serde_json::to_string(&e.fields).unwrap_or_default();
            format!("{}:{}:{fields}:{}", e.path, e.id, e.body)
        })
        .collect();
    entry_sigs.sort();
    parts.push(entry_sigs.join("|"));
    if let Some(sc) = ir.scenes.iter().find(|s| s.id == scene_id) {
        parts.push(sc.title.clone());
    }
    for id in line_ids {
        let h = line_hashes.get(id).map(String::as_str).unwrap_or("");
        parts.push(format!("{id}={h}"));
    }
    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    fnv1a_hex(&refs)
}

fn chunk_key(lang: &str, scene_id: &str, line_ids: &[String]) -> String {
    let refs: Vec<&str> = line_ids.iter().map(String::as_str).collect();
    let hash = fnv1a_hex(&refs);
    format!("{lang}\t{scene_id}\t{hash}")
}

/// 一括翻訳バッチの不変プランを作成する（T6-11、D105）。
#[allow(clippy::too_many_arguments)]
pub fn plan_translate_batch(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    base_task: &AiTask,
    conn: &Connection,
    lang: &str,
    lang_label: Option<&str>,
    scope: &TranslateBatchScope,
    mode: TranslateMode,
    skip_stubs: bool,
    instructions: Option<&str>,
    resume: bool,
    existing_checkpoint: Option<&TranslateBatchCheckpoint>,
) -> Result<TranslateBatchPlan, String> {
    if !is_valid_lang(lang) {
        return Err(format!("言語コードが不正です：{lang}"));
    }
    let tr_file = sources.production.translation_file(lang)?;
    let collected = collect_project_lines(ir);
    let has_existing_pending_proposals =
        existing_checkpoint.is_some_and(has_unadopted_translate_proposals);

    let effective_scope = if resume {
        existing_checkpoint
            .and_then(|cp| cp.scope.clone())
            .unwrap_or_else(|| scope.clone())
    } else {
        scope.clone()
    };
    let effective_mode = if resume {
        existing_checkpoint.map_or(mode, |cp| cp.mode)
    } else {
        mode
    };
    let effective_skip_stubs = if resume {
        existing_checkpoint.map_or(skip_stubs, |cp| cp.skip_stubs)
    } else {
        skip_stubs
    };

    // 再開時：呼び出し側が空／未指定ならチェックポイントに保存された元の翻訳方針を引き継ぐ。
    let caller_inst = instructions.map(str::trim).filter(|s| !s.is_empty());
    let effective_instructions: Option<String> = if resume {
        match caller_inst {
            Some(s) => Some(s.to_owned()),
            None => existing_checkpoint.and_then(|cp| cp.instructions.clone()),
        }
    } else {
        caller_inst.map(str::to_owned)
    };
    let instructions_hash = match effective_instructions.as_deref() {
        Some(s) if !s.is_empty() => fnv1a_hex(&[s]),
        _ => String::new(),
    };
    let instructions_changed =
        resume && existing_checkpoint.is_some_and(|cp| cp.instructions_hash != instructions_hash);

    let expected_existing_batch_id = existing_checkpoint.map(|cp| cp.batch_id.clone());
    let expected_existing_revision = existing_checkpoint.map(|cp| cp.revision);

    let mut jobs = Vec::new();
    let mut run_line_ids_by_key: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut target_scene_set = BTreeSet::new();
    let mut disclosure_set = BTreeSet::new();
    let mut regenerating_done_chunks = 0usize;
    let batch_id = if resume && let Some(cp) = existing_checkpoint {
        cp.batch_id.clone()
    } else {
        new_translate_batch_id(lang)
    };

    if resume
        && let Some(cp) = existing_checkpoint
        && !cp.jobs.is_empty()
    {
        // 再開モード：計画時に凍結されたチャンク境界と既取得提案を保持し、未完了・欠落行のみ再実行する。
        for prev in &cp.jobs {
            if collected.duplicate_scene_ids.contains(&prev.scene_id) {
                return Err(format!(
                    "シーン ID #{} が作品内で重複しているため一括翻訳を再開できません（先に重複を解消してください）",
                    prev.scene_id
                ));
            }
            let mut job = prev.clone();
            target_scene_set.insert(job.scene_id.clone());
            // 該当シーンに現存する行のみ抽出する（別シーンへ移動・削除された行でチャンク全体が失敗しないようにする）。
            let mut current_hashes = BTreeMap::new();
            let mut active_line_ids = Vec::new();
            let mut remaining_target_ids = Vec::new();
            for id in &job.line_ids {
                if let Some(line) = collected.get(id)
                    && line.scene_id == job.scene_id
                {
                    current_hashes.insert(id.clone(), line.source_hash.clone());
                    active_line_ids.push(id.clone());
                    let already_adopted = job.proposals.iter().any(|p| {
                        p.item.line == *id
                            && p.item.source_hash == line.source_hash
                            && p.resolution == TranslateProposalResolution::Adopted
                    });
                    let still_needs = match effective_mode {
                        // AllLines では既に Fresh な行も再翻訳対象のため、このバッチで採用済みの行だけ除外する。
                        TranslateMode::AllLines => !already_adopted,
                        _ => {
                            let st =
                                classify_translation_line(line, tr_file, &collected.duplicate_ids);
                            st != TranslationLineState::Fresh && !already_adopted
                        }
                    };
                    if still_needs {
                        remaining_target_ids.push(id.clone());
                    }
                }
            }
            job.line_ids = active_line_ids;
            if remaining_target_ids.is_empty() {
                job.line_source_hashes = current_hashes;
                job.status = TranslateChunkStatus::Skipped;
                jobs.push(job);
                continue;
            }
            let new_digest = compute_chunk_resume_digest(
                project,
                ir,
                sources,
                base_task,
                conn,
                lang,
                effective_mode,
                &job.scene_id,
                &job.line_ids,
                &current_hashes,
                &instructions_hash,
            );
            if job.input_digest == new_digest {
                // 同一条件の再開：現在の source_hash と一致する有効提案は保持し、未取得の行のみ再試行する。
                // （Partial 再試行が通信エラー等で Failed になった場合も既存提案・却下状態を失わない）
                job.proposals.retain(|p| {
                    current_hashes.get(&p.item.line) == Some(&p.item.source_hash)
                        && !p.item.text.trim().is_empty()
                });
                let valid_covered: BTreeSet<&str> =
                    job.proposals.iter().map(|p| p.item.line.as_str()).collect();
                let uncovered: Vec<String> = remaining_target_ids
                    .iter()
                    .filter(|id| !valid_covered.contains(id.as_str()))
                    .cloned()
                    .collect();
                if uncovered.is_empty() {
                    if matches!(
                        job.status,
                        TranslateChunkStatus::Partial { .. } | TranslateChunkStatus::Pending
                    ) {
                        job.status = TranslateChunkStatus::Done;
                    }
                    jobs.push(job);
                } else {
                    if !valid_covered.is_empty() {
                        job.status = TranslateChunkStatus::Partial {
                            missing_line_ids: uncovered.clone(),
                        };
                    } else {
                        job.status = TranslateChunkStatus::Pending;
                    }
                    run_line_ids_by_key.insert(job.key.clone(), uncovered);
                    jobs.push(job);
                }
            } else {
                // 原文・設定・モデル・翻訳方針が変化したチャンク：古いダイジェスト由来の提案を掃除して再生成する。
                if matches!(prev.status, TranslateChunkStatus::Done) {
                    regenerating_done_chunks += 1;
                }
                job.proposals.clear();
                job.line_source_hashes = current_hashes;
                job.input_digest = new_digest;
                job.status = TranslateChunkStatus::Pending;
                run_line_ids_by_key.insert(job.key.clone(), remaining_target_ids);
                jobs.push(job);
            }
        }
    } else {
        let scene_ids = scenes_for_translate_scope(ir, &effective_scope, effective_skip_stubs)?;
        for sid in &scene_ids {
            if collected.duplicate_scene_ids.contains(sid) {
                return Err(format!(
                    "シーン ID #{sid} が作品内で重複しているため一括翻訳を計画できません（先にシーン ID の重複を解消してください）"
                ));
            }
        }
        let max_chars = chunk_char_limit_for_output(conn.budget().output() as usize);
        for scene_id in scene_ids {
            let Some(scene) = ir.scenes.iter().find(|s| s.id == scene_id) else {
                continue;
            };
            let scene_lines = collected.scene_lines(&scene_id);
            let eligible: Vec<TranslatableLine> = scene_lines
                .into_iter()
                .filter(|line| {
                    let st = classify_translation_line(line, tr_file, &collected.duplicate_ids);
                    match effective_mode {
                        TranslateMode::UntranslatedAndStale => matches!(
                            st,
                            TranslationLineState::Untranslated | TranslationLineState::Stale
                        ),
                        TranslateMode::IncludeUnmeasured => matches!(
                            st,
                            TranslationLineState::Untranslated
                                | TranslationLineState::Stale
                                | TranslationLineState::Unmeasured
                        ),
                        TranslateMode::AllLines => st != TranslationLineState::Ambiguous,
                    }
                })
                .cloned()
                .collect();
            if eligible.is_empty() {
                continue;
            }
            target_scene_set.insert(scene_id.clone());
            let chunks = split_lines_into_chunks(&eligible, DEFAULT_CHUNK_MAX_LINES, max_chars);
            let chunk_total = chunks.len();
            for (idx, chunk) in chunks.into_iter().enumerate() {
                let line_ids: Vec<String> = chunk.iter().map(|l| l.line_id.clone()).collect();
                let line_source_hashes: BTreeMap<String, String> = chunk
                    .iter()
                    .map(|l| (l.line_id.clone(), l.source_hash.clone()))
                    .collect();
                let key = chunk_key(lang, &scene_id, &line_ids);
                let digest = compute_chunk_resume_digest(
                    project,
                    ir,
                    sources,
                    base_task,
                    conn,
                    lang,
                    effective_mode,
                    &scene_id,
                    &line_ids,
                    &line_source_hashes,
                    &instructions_hash,
                );
                run_line_ids_by_key.insert(key.clone(), line_ids.clone());
                jobs.push(TranslateChunkJob {
                    key,
                    scene_id: scene_id.clone(),
                    scene_title: scene.title.clone(),
                    file: scene.file.clone(),
                    chunk_index: idx,
                    chunk_total,
                    line_ids,
                    line_source_hashes,
                    input_digest: digest,
                    status: TranslateChunkStatus::Pending,
                    model: None,
                    role: None,
                    usage: None,
                    repaired: false,
                    fixed_prefix: false,
                    proposals: Vec::new(),
                });
            }
        }
    }

    if !run_line_ids_by_key.is_empty() {
        if !tr_file.entries.is_empty() {
            disclosure_set.insert(format!("既存訳（i18n/{lang}.yaml）"));
        }
        // FixedPrefix の terms 節はキャラ以外の全設定 DB エントリ（関係性を含む）を先頭へ載せるため、
        // 新規・再開ともに実行ジョブが存在すれば関係性開示を漏れなく計上する。
        let has_any_relationship = project
            .bible
            .entries
            .iter()
            .any(|e| e.type_id == "relationship")
            || target_scene_set.iter().any(|sid| {
                !super::production::scene_relationship_entries(project, ir, sid).is_empty()
            });
        if has_any_relationship {
            disclosure_set.insert("登場キャラ間の関係性".to_owned());
        }
    }

    let total_chunks = jobs.len();
    let pending_chunks = run_line_ids_by_key.len();
    let partial_retry_chunks = jobs
        .iter()
        .filter(|j| {
            matches!(j.status, TranslateChunkStatus::Partial { .. })
                && run_line_ids_by_key.contains_key(&j.key)
        })
        .count();
    let skipped_chunks = total_chunks.saturating_sub(pending_chunks);
    let total_target_lines: usize = run_line_ids_by_key.values().map(Vec::len).sum();

    Ok(TranslateBatchPlan {
        batch_id,
        lang: lang.to_owned(),
        lang_label: lang_label.map(str::to_owned),
        scope: effective_scope,
        mode: effective_mode,
        skip_stubs: effective_skip_stubs,
        resume,
        total_chunks,
        pending_chunks,
        skipped_chunks,
        partial_retry_chunks,
        total_target_lines,
        target_scenes: target_scene_set.len(),
        execution_signature: conn.execution_signature(),
        model_label: conn.model_label().to_owned(),
        destination: conn.destination(),
        cloud: conn.cloud,
        confirm_before_send: conn.cloud && conn.confirm_before_send,
        has_existing_pending_proposals,
        has_yaml_comments: tr_file.has_comments,
        disclosure_categories: disclosure_set.into_iter().collect(),
        instructions_changed,
        regenerating_done_chunks,
        effective_instructions,
        expected_existing_batch_id,
        expected_existing_revision,
        jobs,
        run_line_ids_by_key,
    })
}

fn summarize_progress(
    cp: &TranslateBatchCheckpoint,
    current: Option<&TranslateChunkJob>,
) -> TranslateBatchProgress {
    let mut done = 0usize;
    let mut partial = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;
    for j in &cp.jobs {
        match j.status {
            TranslateChunkStatus::Done => done += 1,
            TranslateChunkStatus::Partial { .. } => partial += 1,
            TranslateChunkStatus::Skipped => skipped += 1,
            TranslateChunkStatus::Failed { .. } => failed += 1,
            TranslateChunkStatus::Pending => {}
        }
    }
    let completed = done + partial + skipped + failed;
    TranslateBatchProgress {
        batch_id: cp.batch_id.clone(),
        lang: cp.lang.clone(),
        completed,
        total: cp.jobs.len(),
        done,
        partial,
        skipped,
        failed,
        current_scene: current.map(|j| j.scene_id.clone()),
        current_scene_title: current.map(|j| j.scene_title.clone()),
        current_chunk: current.map(|j| j.chunk_index + 1),
        current_chunk_total: current.map(|j| j.chunk_total),
        usage_total: cp.usage_total,
        status: cp.status,
        stopped_reason: cp.stopped_reason.clone(),
    }
}

/// 一括翻訳バッチを実行する（チャンクごとに `FixedPrefix`＋`cache_prefix: true`＋自動修復＋チェックポイント保存）。
/// `i18n/<lang>.yaml` へは一切書き込まない（ゼロ自動書込）。
#[allow(clippy::too_many_arguments)]
pub fn run_translate_batch(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    base_task: &AiTask,
    conn: &Connection,
    role: Option<ModelRole>,
    plan: &TranslateBatchPlan,
    instructions: Option<&str>,
    existing_checkpoint: Option<TranslateBatchCheckpoint>,
    allow_discard_pending: bool,
    cancel: &AtomicBool,
    host: &mut dyn TranslateBatchHost,
) -> TranslateBatchRunOutcome {
    let now = timestamp_now();
    let effective_inst: Option<String> = plan.effective_instructions.clone().or_else(|| {
        instructions
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    });
    let instructions_hash = match effective_inst.as_deref() {
        Some(s) if !s.is_empty() => fnv1a_hex(&[s]),
        _ => String::new(),
    };
    // 計画時に観測した既存チェックポイントの `(batch_id, revision)` を CAS 拘束する（新規置換時も含む）。
    let mut expected_batch_id: Option<String> =
        plan.expected_existing_batch_id.clone().or_else(|| {
            existing_checkpoint
                .as_ref()
                .filter(|cp| plan.resume && cp.batch_id == plan.batch_id)
                .map(|cp| cp.batch_id.clone())
        });
    let mut expected_revision: Option<u64> = plan.expected_existing_revision.or_else(|| {
        existing_checkpoint
            .as_ref()
            .filter(|cp| plan.resume && cp.batch_id == plan.batch_id)
            .map(|cp| cp.revision)
    });

    let mut cp = if plan.resume
        && let Some(mut prev) = existing_checkpoint
        && prev.batch_id == plan.batch_id
    {
        prev.jobs = plan.jobs.clone();
        prev.instructions_hash = instructions_hash;
        prev.instructions = effective_inst.clone();
        prev.status = TranslateBatchStatus::Running;
        prev.stopped_reason = None;
        prev.updated_at = now;
        prev.execution_signature = plan.execution_signature.clone();
        prev
    } else {
        TranslateBatchCheckpoint {
            schema_version: TRANSLATE_BATCH_SCHEMA_VERSION,
            revision: 0,
            batch_id: plan.batch_id.clone(),
            lang: plan.lang.clone(),
            lang_label: plan.lang_label.clone(),
            scope: Some(plan.scope.clone()),
            mode: plan.mode,
            skip_stubs: plan.skip_stubs,
            instructions_hash,
            instructions: effective_inst.clone(),
            created_at: now.clone(),
            updated_at: now,
            status: TranslateBatchStatus::Running,
            execution_signature: plan.execution_signature.clone(),
            jobs: plan.jobs.clone(),
            usage_total: Usage::default(),
            stopped_reason: None,
        }
    };

    let persist = |cp: &mut TranslateBatchCheckpoint,
                   expected_id: &mut Option<String>,
                   expected_rev: &mut Option<u64>,
                   host: &mut dyn TranslateBatchHost|
     -> Result<(), String> {
        cp.revision = cp.revision.saturating_add(1);
        cp.updated_at = timestamp_now();
        host.save_checkpoint(
            cp,
            expected_id.as_deref(),
            *expected_rev,
            allow_discard_pending,
        )?;
        *expected_id = Some(cp.batch_id.clone());
        *expected_rev = Some(cp.revision);
        Ok(())
    };

    if let Err(e) = persist(
        &mut cp,
        &mut expected_batch_id,
        &mut expected_revision,
        host,
    ) {
        cp.status = TranslateBatchStatus::Stopped;
        cp.stopped_reason = Some(sanitize_persisted_error(&e));
        host.on_progress(&summarize_progress(&cp, None));
        return TranslateBatchRunOutcome {
            checkpoint: cp,
            stopped: Some(e),
        };
    }

    let mut stopped: Option<String> = None;
    let mut consecutive_transient = 0usize;

    let run_options = RunOptions {
        prefix_mode: PrefixMode::FixedPrefix,
        repair: RepairPolicy::Once,
        cache_prefix: true,
        enforce_digest: true,
    };

    for idx in 0..cp.jobs.len() {
        if cancel.load(Ordering::Relaxed) {
            cp.status = TranslateBatchStatus::Cancelled;
            cp.stopped_reason = Some("ユーザー操作により中断しました".to_owned());
            stopped = cp.stopped_reason.clone();
            let _ = persist(
                &mut cp,
                &mut expected_batch_id,
                &mut expected_revision,
                host,
            );
            break;
        }
        let Some((key, scene_id)) = cp
            .jobs
            .get(idx)
            .map(|j| (j.key.clone(), j.scene_id.clone()))
        else {
            continue;
        };
        let Some(target_line_ids) = plan.run_line_ids_by_key.get(&key) else {
            continue;
        };
        if target_line_ids.is_empty() {
            continue;
        }

        host.on_progress(&summarize_progress(&cp, cp.jobs.get(idx)));

        let req = TranslateRequest {
            kind: "translate_scene".to_owned(),
            lang: plan.lang.clone(),
            lang_label: plan.lang_label.clone(),
            mode: plan.mode,
            line_ids: Some(target_line_ids.clone()),
            instructions: effective_inst.clone(),
        };

        let planned_task = match plan_translation_task(
            project,
            ir,
            sources,
            base_task,
            &scene_id,
            &req,
            conn.budget().output() as usize,
        ) {
            Ok(ProductionPlanOutcome::NoTargets { .. }) => {
                if let Some(job) = cp.jobs.get_mut(idx) {
                    job.status = TranslateChunkStatus::Skipped;
                }
                if let Err(e) = persist(
                    &mut cp,
                    &mut expected_batch_id,
                    &mut expected_revision,
                    host,
                ) {
                    cp.status = TranslateBatchStatus::Stopped;
                    cp.stopped_reason = Some(sanitize_persisted_error(&e));
                    stopped = Some(e);
                    break;
                }
                continue;
            }
            Ok(ProductionPlanOutcome::Ready(p)) => p,
            Err(e) => {
                if let Some(job) = cp.jobs.get_mut(idx) {
                    job.status = TranslateChunkStatus::Failed {
                        code: "plan_error".to_owned(),
                        message: sanitize_persisted_error(&e),
                    };
                }
                if let Err(se) = persist(
                    &mut cp,
                    &mut expected_batch_id,
                    &mut expected_revision,
                    host,
                ) {
                    cp.status = TranslateBatchStatus::Stopped;
                    cp.stopped_reason = Some(sanitize_persisted_error(&se));
                    stopped = Some(se);
                    break;
                }
                continue;
            }
        };

        let assembled = assemble_with_options(
            project,
            ir,
            sources,
            &planned_task.task,
            Some(&scene_id),
            conn.budget(),
            AssembleOptions::for_connection_batch(
                conn,
                &planned_task.task,
                PrefixMode::FixedPrefix,
            ),
        );
        if let Some(problem) = &assembled.problem {
            if let Some(job) = cp.jobs.get_mut(idx) {
                job.status = TranslateChunkStatus::Failed {
                    code: "context_error".to_owned(),
                    message: sanitize_persisted_error(problem),
                };
            }
            if let Err(se) = persist(
                &mut cp,
                &mut expected_batch_id,
                &mut expected_revision,
                host,
            ) {
                cp.status = TranslateBatchStatus::Stopped;
                cp.stopped_reason = Some(sanitize_persisted_error(&se));
                stopped = Some(se);
                break;
            }
            continue;
        }
        let digest = content_digest(conn, &assembled);

        match host.run_chunk(
            &planned_task.task,
            &scene_id,
            conn,
            run_options,
            Some(&digest),
            cancel,
        ) {
            Ok(outcome) => {
                consecutive_transient = 0;
                cp.usage_total.accumulate(outcome.completion.usage);
                let Some(job) = cp.jobs.get_mut(idx) else {
                    continue;
                };
                job.model = Some(outcome.model.clone());
                job.role = role;
                job.fixed_prefix = outcome.fixed_prefix;
                job.repaired = job.repaired || outcome.repaired;
                if let Some(u) = &mut job.usage {
                    u.accumulate(outcome.completion.usage);
                } else {
                    job.usage = Some(outcome.completion.usage);
                }

                if let Some(reason) = refusal_or_filter_reason(&outcome.completion) {
                    job.status = TranslateChunkStatus::Failed {
                        code: "refused".to_owned(),
                        message: sanitize_persisted_error(&reason),
                    };
                } else if is_truncated_stop_reason(outcome.completion.stop_reason.as_deref())
                    && outcome.translations.is_empty()
                {
                    job.status = TranslateChunkStatus::Failed {
                        code: "truncated".to_owned(),
                        message: "応答が出力上限で途中で切れたため翻訳を取得できませんでした"
                            .to_owned(),
                    };
                } else if outcome.translations.is_empty() {
                    let msg = outcome
                        .unread
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "有効な翻訳結果を取得できませんでした".to_owned());
                    job.status = TranslateChunkStatus::Failed {
                        code: "empty_or_unreadable".to_owned(),
                        message: sanitize_persisted_error(&msg),
                    };
                } else {
                    // 新規取得した提案を既存提案マップへマージ（空テキストは破棄、Partial 再試行時は既存有効提案を保持）。
                    for mut item in outcome.translations {
                        item.text = strip_thinking_blocks(&item.text);
                        if item.text.trim().is_empty() {
                            continue;
                        }
                        item.note = item
                            .note
                            .as_deref()
                            .map(strip_thinking_blocks)
                            .map(|s| s.trim().to_owned())
                            .filter(|s| !s.is_empty());
                        if let Some(existing) =
                            job.proposals.iter_mut().find(|p| p.item.line == item.line)
                        {
                            existing.item = item;
                            existing.resolution = TranslateProposalResolution::Pending;
                        } else {
                            job.proposals.push(StoredTranslateProposal {
                                item,
                                resolution: TranslateProposalResolution::Pending,
                            });
                        }
                    }
                    // 現在の `line_source_hashes` と一致かつ空でない提案だけでカバレッジを再計算する。
                    let covered: BTreeSet<&str> = job
                        .proposals
                        .iter()
                        .filter(|p| {
                            !p.item.text.trim().is_empty()
                                && job.line_source_hashes.get(&p.item.line)
                                    == Some(&p.item.source_hash)
                        })
                        .map(|p| p.item.line.as_str())
                        .collect();
                    let still_missing: Vec<String> = target_line_ids
                        .iter()
                        .filter(|id| !covered.contains(id.as_str()))
                        .cloned()
                        .collect();
                    if still_missing.is_empty() {
                        job.status = TranslateChunkStatus::Done;
                    } else {
                        job.status = TranslateChunkStatus::Partial {
                            missing_line_ids: still_missing,
                        };
                    }
                }
            }
            Err(RunError::Ai(AiError::Cancelled)) => {
                cp.status = TranslateBatchStatus::Cancelled;
                cp.stopped_reason = Some("ユーザー操作により中断しました".to_owned());
                stopped = cp.stopped_reason.clone();
                let _ = persist(
                    &mut cp,
                    &mut expected_batch_id,
                    &mut expected_revision,
                    host,
                );
                break;
            }
            Err(err) => {
                let (is_fatal, code, is_transient) = classify_run_error(&err);
                let msg = sanitize_persisted_error(&err.to_string());
                if let Some(job) = cp.jobs.get_mut(idx) {
                    job.status = TranslateChunkStatus::Failed {
                        code: code.to_owned(),
                        message: msg.clone(),
                    };
                }
                if is_fatal {
                    cp.status = TranslateBatchStatus::Stopped;
                    cp.stopped_reason = Some(format!("致命的なエラーのため停止しました：{msg}"));
                    stopped = cp.stopped_reason.clone();
                    let _ = persist(
                        &mut cp,
                        &mut expected_batch_id,
                        &mut expected_revision,
                        host,
                    );
                    break;
                }
                if is_transient {
                    consecutive_transient += 1;
                    if consecutive_transient >= MAX_CONSECUTIVE_TRANSIENT_ERRORS {
                        cp.status = TranslateBatchStatus::Stopped;
                        cp.stopped_reason = Some(format!(
                            "連続 {MAX_CONSECUTIVE_TRANSIENT_ERRORS} 回通信・実行エラーが続いたため自動停止しました：{msg}"
                        ));
                        stopped = cp.stopped_reason.clone();
                        let _ = persist(
                            &mut cp,
                            &mut expected_batch_id,
                            &mut expected_revision,
                            host,
                        );
                        break;
                    }
                } else {
                    consecutive_transient = 0;
                }
            }
        }

        if let Err(e) = persist(
            &mut cp,
            &mut expected_batch_id,
            &mut expected_revision,
            host,
        ) {
            cp.status = TranslateBatchStatus::Stopped;
            cp.stopped_reason = Some(sanitize_persisted_error(&e));
            stopped = Some(e);
            break;
        }
        host.on_progress(&summarize_progress(&cp, cp.jobs.get(idx)));
    }

    if stopped.is_none() && cp.status == TranslateBatchStatus::Running {
        cp.status = TranslateBatchStatus::Completed;
        if let Err(e) = persist(
            &mut cp,
            &mut expected_batch_id,
            &mut expected_revision,
            host,
        ) {
            cp.status = TranslateBatchStatus::Stopped;
            cp.stopped_reason = Some(sanitize_persisted_error(&e));
            stopped = Some(e);
        }
    }
    host.on_progress(&summarize_progress(&cp, None));
    TranslateBatchRunOutcome {
        checkpoint: cp,
        stopped,
    }
}
