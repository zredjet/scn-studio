//! 章・ルート・作品全体の一括バッチ AI 点検（T6-10、D104）。
//!
//! - シーン単位（`SceneJob`）と作品全体 1 回実行（`ProjectJob`：`thin_branches` 等）を明確に分離する。
//! - 複数タスク選択時は **`Summary` 先行 → `Findings`（タスク外側 × シーン内側）→ `ProjectJob`** の順で回し、
//!   Wave 0 の `FixedPrefix`＋`cache_prefix`＋タスク境界での要約再読込により Prompt Caching ヒット率を最大化する。
//! - `.cache/ai-batch-state.json` へジョブごとの `input_digest` と結果を原子的保存し、未変更かつ正常 `Done` のみ再開スキップする。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::client::{AiError, CallOptions, Usage};
use super::connection::{
    Connection, Effort, MachineSettings, ModelRole, task_connection_detailed_with_keys,
};
use super::context::{
    AssembleOptions, ContextSources, PrefixMode, assemble_with_options, can_use_fixed_prefix,
    scene_source, source_hash,
};
use super::history::{
    ResolvedStoredFinding, StoredFinding, capture_stored_findings, now_utc_iso,
    resolve_stored_findings_with_index, sanitize_persisted_error,
};
use super::keys::KeyStore;
use super::repair::{RepairPolicy, is_truncated_stop_reason, refusal_or_filter_reason};
use super::run::{
    RunError, RunOptions, RunOutcome, content_digest, run_task_with_progress, runnable,
};
use super::task::{AiTask, ContextItem, TaskOutput, effective_tasks_for};
use scn_lang::index::{Index, build_index};
use scn_lang::ir::Ir;
use scn_lang::project::Project;
use scn_workspace::cache::{
    CacheRead, CorruptPolicy, read_cache_json, remove_cache_file, update_cache_json,
    write_cache_json,
};

/// `.cache/` 配下のバッチ状態ファイル名。
pub const BATCH_STATE_FILE_NAME: &str = "ai-batch-state.json";
/// 作品フォルダからの相対パス。
pub const BATCH_STATE_FILE: &str = ".cache/ai-batch-state.json";
/// チェックポイントスキーマバージョン。
pub const BATCH_SCHEMA_VERSION: u32 = 1;
/// 一時的な通信／タイムアウト失敗の連続許容回数（サーキットブレーカー）。
pub const MAX_CONSECUTIVE_TRANSIENT_ERRORS: usize = 3;
/// 1 ジョブあたりにチェックポイントへ保持する指摘件数の上限。
pub const MAX_BATCH_FINDINGS_PER_ITEM: usize = 200;

/// バッチ点検の対象範囲。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BatchScope {
    Chapter {
        file: String,
    },
    Route {
        /// `None` は `route:` 未指定（共通／未割当）のシーン列を対象とする。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<String>,
        /// `route: Some(_)` のときに `route == None` の共通シーンも含めるか。
        #[serde(default)]
        include_common: bool,
    },
    Project,
}

fn default_true() -> bool {
    true
}

/// バッチ点検の実行オプション。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchOptions {
    /// 未執筆スタブシーンを除外する（既定 `true`）。
    #[serde(default = "default_true")]
    pub skip_stubs: bool,
    /// `scene_summary` で既に最新キャッシュがあるシーンをスキップする（既定 `true`）。
    #[serde(default = "default_true")]
    pub skip_fresh_summaries: bool,
}

impl Default for BatchOptions {
    fn default() -> Self {
        Self {
            skip_stubs: true,
            skip_fresh_summaries: true,
        }
    }
}

/// タスクのバッチ適合区分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchTaskEligibility {
    /// シーン単位のバッチ点検対象（`tone_check`・`setting_check`・`wording_check`・`scene_summary` 等）。
    SceneBatch,
    /// 作品全体 1 回点検対象（`thin_branches` 等：`BatchScope::Project` のみ許可）。
    ProjectBatch,
    /// バッチ点検の対象外。
    NotEligible,
}

/// タスクがシーン依存の文脈項目を持つか。
pub fn task_needs_scene(task: &AiTask) -> bool {
    task.context
        .iter()
        .any(|c| matches!(c, ContextItem::Scene | ContextItem::PreviousSummaries))
}

/// タスクが一括バッチ点検に適合するかを分類する（フロント・コア共通判定。T6-10、D104）。
pub fn classify_batch_task(task: &AiTask) -> BatchTaskEligibility {
    if runnable(task).is_err() {
        return BatchTaskEligibility::NotEligible;
    }
    if matches!(
        task.id.as_str(),
        "finding_fix_scene" | "impact_fix_scene" | "concept_questions" | "plot_review"
    ) {
        return BatchTaskEligibility::NotEligible;
    }
    if task.id == "thin_branches" {
        return if task.output == TaskOutput::Findings && !task_needs_scene(task) {
            BatchTaskEligibility::ProjectBatch
        } else {
            BatchTaskEligibility::NotEligible
        };
    }
    if task
        .context
        .iter()
        .any(|c| matches!(c, ContextItem::TargetEntry | ContextItem::ImpactScope))
    {
        return BatchTaskEligibility::NotEligible;
    }
    match task.output {
        TaskOutput::Summary if task_needs_scene(task) => BatchTaskEligibility::SceneBatch,
        TaskOutput::Findings if task_needs_scene(task) => BatchTaskEligibility::SceneBatch,
        TaskOutput::Findings => BatchTaskEligibility::ProjectBatch,
        TaskOutput::Translations | TaskOutput::ActingNotes => BatchTaskEligibility::NotEligible,
        _ => BatchTaskEligibility::NotEligible,
    }
}

/// 個別ジョブの種別。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BatchJobKind {
    Scene {
        scene_id: String,
        file: String,
        scene_title: String,
    },
    Project,
}

impl BatchJobKind {
    pub fn scene_id(&self) -> Option<&str> {
        match self {
            Self::Scene { scene_id, .. } => Some(scene_id.as_str()),
            Self::Project => None,
        }
    }

    pub fn key_suffix(&self) -> &str {
        match self {
            Self::Scene { scene_id, .. } => scene_id.as_str(),
            Self::Project => "*",
        }
    }
}

/// ジョブ 1 件の完了状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BatchItemStatus {
    Done,
    Skipped,
    Failed { code: String, message: String },
}

/// チェックポイントへ永続化するジョブ 1 件の結果（生 `unread` や生 URL は保存しない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchItemRecord {
    pub key: String,
    pub task_id: String,
    pub task_name: String,
    pub task_output: TaskOutput,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_hash: Option<String>,
    /// 再開検証用フィンガープリント（組み立て済み文脈＋実行設定＋シーン内行 ID 集合）。
    pub input_digest: String,
    /// 非可逆の実行条件フィンガープリント（`Connection::execution_signature()`）。
    pub execution_signature: String,
    pub connection: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<ModelRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(default)]
    pub fixed_prefix: bool,
    pub status: BatchItemStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<StoredFinding>,
    #[serde(default)]
    pub summary_updated: bool,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub repaired: bool,
}

/// `.cache/ai-batch-state.json` へ原子的保存するバッチチェックポイント。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchCheckpoint {
    pub schema_version: u32,
    pub batch_id: String,
    /// チェックポイント保存ごとに単調増加するバージョン番号（同時再開や古いプランによる巻き戻しを防ぐ）。
    #[serde(default)]
    pub revision: u64,
    pub started_at: String,
    pub updated_at: String,
    pub scope: BatchScope,
    pub task_ids: Vec<String>,
    #[serde(default)]
    pub options: BatchOptions,
    #[serde(default)]
    pub items: BTreeMap<String, BatchItemRecord>,
    #[serde(default)]
    pub totals: Usage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
}

impl Default for BatchCheckpoint {
    fn default() -> Self {
        Self {
            schema_version: BATCH_SCHEMA_VERSION,
            batch_id: String::new(),
            revision: 0,
            started_at: String::new(),
            updated_at: String::new(),
            scope: BatchScope::Project,
            task_ids: Vec::new(),
            options: BatchOptions::default(),
            items: BTreeMap::new(),
            totals: Usage::default(),
            stopped: None,
        }
    }
}

/// 事前計画におけるタスク別情報。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BatchTaskPlanInfo {
    pub task_id: String,
    pub task_name: String,
    pub task_output: TaskOutput,
    pub is_project_job: bool,
    pub connection_name: String,
    pub model: String,
    pub role: Option<ModelRole>,
    pub effort: Option<Effort>,
    pub cloud: bool,
    pub allowed: bool,
    pub confirm_before_send: bool,
    pub destination: String,
    pub execution_signature: String,
    pub fixed_prefix_eligible: bool,
    pub job_count: usize,
    pub run_count: usize,
    pub skip_count: usize,
}

/// 事前計画における個別ジョブ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedBatchJob {
    pub key: String,
    pub task_id: String,
    pub task_name: String,
    pub task_output: TaskOutput,
    pub job_kind: BatchJobKind,
    pub scene_hash: Option<String>,
    pub input_digest: String,
    pub execution_signature: String,
    pub will_run: bool,
    pub skip_reason: Option<String>,
}

/// `plan_batch` の結果（不変プラン ID と確認トークン付き）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BatchPlan {
    pub plan_id: String,
    /// このプランを実行したときに使う確定済みバッチ ID（再開時は既存 `batch_id` と一致）。
    pub batch_id: String,
    /// 再開時に期待する既存チェックポイントのバージョン番号（新規バッチなら `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_checkpoint_revision: Option<u64>,
    pub scope: BatchScope,
    pub task_ids: Vec<String>,
    pub options: BatchOptions,
    pub resuming_batch_id: Option<String>,
    pub tasks: Vec<BatchTaskPlanInfo>,
    pub jobs: Vec<PlannedBatchJob>,
    pub total_jobs: usize,
    pub run_jobs: usize,
    pub reused_jobs: usize,
    pub skipped_fresh_jobs: usize,
    /// `confirm_before_send == true` のクラウドタスクごとの確認トークン（`task_id\t<execution_signature>`）。
    pub cloud_confirm_tokens: Vec<String>,
}

/// 差分進捗イベント用の軽量サマリー。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BatchProgressItem {
    pub key: String,
    pub task_id: String,
    pub task_name: String,
    pub scene_id: Option<String>,
    pub scene_title: Option<String>,
    pub status: BatchItemStatus,
    pub finding_count: usize,
    pub summary_updated: bool,
    pub fixed_prefix: bool,
    pub repaired: bool,
}

/// バッチ実行の進捗イベント。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BatchProgressEvent {
    pub batch_id: String,
    pub completed: usize,
    pub total: usize,
    pub active_task_id: Option<String>,
    pub active_scene_id: Option<String>,
    pub totals: Usage,
    pub latest: Option<BatchProgressItem>,
}

/// タスク単位の今回呼び出し差分集計（履歴の二重計上を防ぐ）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchTaskDelta {
    pub task: AiTask,
    pub connection: Connection,
    pub role: Option<ModelRole>,
    pub usage: Usage,
    pub done_count: usize,
    pub failed_count: usize,
    pub finding_count: usize,
    pub elapsed_ms: u64,
}

/// `run_batch_plan` の完了結果。
#[derive(Debug, Clone)]
pub struct BatchRunOutcome {
    pub checkpoint: BatchCheckpoint,
    pub deltas: Vec<BatchTaskDelta>,
    pub stopped: Option<String>,
}

/// 現行本文へ再解決済みの集約指摘 1 件（UI 表示・`FindingFixDrawer` 接続用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedBatchFinding {
    pub key: String,
    pub task_id: String,
    pub task_name: String,
    pub scene_id: Option<String>,
    pub scene_title: Option<String>,
    pub model: String,
    pub connection: String,
    pub resolved: ResolvedStoredFinding,
}

/// `batch_id` / `plan_id` の一意 ID を生成する。
pub fn new_batch_id(prefix: &str) -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{ms:x}-{}-{seq:x}", std::process::id())
}

pub fn batch_job_key(task_id: &str, kind: &BatchJobKind) -> String {
    format!("{task_id}\t{}", kind.key_suffix())
}

fn hash_str_into(hash: &mut u64, s: &str) {
    for b in s.bytes().chain(std::iter::once(0x1f)) {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
}

/// ジョブ 1 件の厳格な入力フィンガープリント（組み立て済み文脈ダイジェスト＋対象シーン内の行 ID 集合＋タスク定義）。
#[allow(clippy::too_many_arguments)]
fn compute_job_input_digest(
    project: &Project,
    ir: &Ir,
    index: &Index,
    sources: &ContextSources,
    task: &AiTask,
    scene: Option<&str>,
    conn: &Connection,
    prefix_mode: PrefixMode,
) -> (String, bool) {
    let opts = AssembleOptions::for_connection_batch(conn, task, prefix_mode);
    let assembled = assemble_with_options(project, ir, sources, task, scene, conn.budget(), opts);
    let base_digest = content_digest(conn, &assembled);
    let sig = conn.execution_signature();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    hash_str_into(&mut hash, &task.id);
    hash_str_into(&mut hash, &base_digest);
    hash_str_into(&mut hash, &sig);
    // 行 ID の振り直し（`source_hash` は行 ID を除く）でも古い指摘を再利用しないよう、対象シーンの行 ID 列を混ぜる。
    if let Some(sc_id) = scene {
        for line in index.line_ids.iter().filter(|l| l.location.scene == sc_id) {
            hash_str_into(&mut hash, &line.id);
        }
    }
    (format!("job-{hash:016x}"), assembled.fixed_prefix)
}

fn task_uses_any_summary_section(task: &AiTask) -> bool {
    task.context.iter().any(|c| {
        matches!(
            c,
            ContextItem::SceneSummaries
                | ContextItem::ChapterSummaries
                | ContextItem::RouteSummaries
        )
    })
}

fn task_depends_on_summaries(task: &AiTask) -> bool {
    task_uses_any_summary_section(task)
        || task
            .context
            .iter()
            .any(|c| matches!(c, ContextItem::PreviousSummaries))
}

fn is_fresh_summary_in_cache(
    sources: &ContextSources,
    scene_id: &str,
    expected_hash: Option<&str>,
) -> bool {
    let Some(expected) = expected_hash else {
        return false;
    };
    sources
        .summaries
        .scenes
        .get(scene_id)
        .is_some_and(|c| c.hash == expected && !c.summary.trim().is_empty())
}

/// 対象範囲に該当する章ファイル一覧を返す（計画時の未保存チェックに使う）。
pub fn batch_scope_files(
    project: &Project,
    ir: &Ir,
    scope: &BatchScope,
) -> Result<Vec<String>, String> {
    match scope {
        BatchScope::Chapter { file } => {
            if !project.files.iter().any(|f| &f.path == file) {
                return Err(format!("章ファイル「{file}」が見つかりません"));
            }
            Ok(vec![file.clone()])
        }
        BatchScope::Route {
            route,
            include_common,
        } => {
            let scenes = select_scope_scenes(project, ir, scope, false)?;
            let mut files = BTreeSet::new();
            for s in scenes {
                files.insert(s.file);
            }
            let _ = (route, include_common);
            Ok(files.into_iter().collect())
        }
        BatchScope::Project => Ok(project.files.iter().map(|f| f.path.clone()).collect()),
    }
}

struct SelectedScene {
    id: String,
    title: String,
    file: String,
}

fn select_scope_scenes(
    project: &Project,
    ir: &Ir,
    scope: &BatchScope,
    skip_stubs: bool,
) -> Result<Vec<SelectedScene>, String> {
    // 重複シーン ID はチェックポイントキーの衝突と誤紐付けを起こすため計画時に拒否する（D104）。
    let mut seen_ids = BTreeSet::new();
    for s in &ir.scenes {
        if !seen_ids.insert(s.id.as_str()) {
            return Err(format!(
                "シーン ID「{}」が重複しているため一括点検を実行できません（検証画面で解消します）",
                s.id
            ));
        }
    }

    let known_routes: BTreeSet<&str> = ir
        .scenes
        .iter()
        .filter_map(|s| s.meta.route.as_deref())
        .collect();

    match scope {
        BatchScope::Chapter { file } => {
            if !project.files.iter().any(|f| &f.path == file) {
                return Err(format!("章ファイル「{file}」が見つかりません"));
            }
        }
        BatchScope::Route { route: Some(r), .. } => {
            if !known_routes.contains(r.as_str()) {
                return Err(format!("ルート「{r}」に属するシーンが見つかりません"));
            }
        }
        BatchScope::Route { route: None, .. } | BatchScope::Project => {}
    }

    let mut out = Vec::new();
    for s in &ir.scenes {
        if skip_stubs && s.is_stub {
            continue;
        }
        let matched = match scope {
            BatchScope::Chapter { file } => &s.file == file,
            BatchScope::Route {
                route: Some(r),
                include_common,
            } => {
                s.meta.route.as_deref() == Some(r.as_str())
                    || (*include_common && s.meta.route.is_none())
            }
            BatchScope::Route { route: None, .. } => s.meta.route.is_none(),
            BatchScope::Project => true,
        };
        if matched {
            out.push(SelectedScene {
                id: s.id.clone(),
                title: s.title.clone(),
                file: s.file.clone(),
            });
        }
    }
    Ok(out)
}

/// 一括バッチ点検の実行計画を組み立てる（`Summary` 先行 → `Findings`［タスク外側×シーン内側］→ `ProjectJob`）。
#[allow(clippy::too_many_arguments)]
pub fn plan_batch(
    project: &Project,
    ir: &Ir,
    sources: &ContextSources,
    machine: &MachineSettings,
    keys: &dyn KeyStore,
    scope: BatchScope,
    task_ids: &[String],
    options: BatchOptions,
    existing_checkpoint: Option<&BatchCheckpoint>,
) -> Result<BatchPlan, String> {
    if task_ids.is_empty() {
        return Err("一括点検するタスクを 1 つ以上選んでください".to_owned());
    }
    let mut seen_tasks = BTreeSet::new();
    for id in task_ids {
        if !seen_tasks.insert(id.as_str()) {
            return Err(format!("タスク「{id}」が重複指定されています"));
        }
    }
    let all_tasks = effective_tasks_for(project);
    let mut resolved_tasks: Vec<(AiTask, BatchTaskEligibility)> = Vec::new();
    for id in task_ids {
        if project.broken_ai_tasks.iter().any(|b| b == id) {
            return Err(format!(
                "ai/{id}.yaml の定義に誤りがあるため一括点検できません（検証画面で確認します）"
            ));
        }
        let task = all_tasks
            .iter()
            .find(|t| &t.id == id)
            .ok_or_else(|| format!("ai/{id}.yaml が見つかりません"))?;
        let elig = classify_batch_task(task);
        match elig {
            BatchTaskEligibility::NotEligible => {
                return Err(format!(
                    "タスク「{}」は一括バッチ点検の対象外です",
                    task.name
                ));
            }
            BatchTaskEligibility::ProjectBatch if scope != BatchScope::Project => {
                return Err(format!(
                    "作品全体点検タスク「{}」は対象範囲が「作品全体」のときだけ選べます",
                    task.name
                ));
            }
            BatchTaskEligibility::SceneBatch | BatchTaskEligibility::ProjectBatch => {
                resolved_tasks.push((task.clone(), elig));
            }
        }
    }

    // 実行順を最適化：Summary 先行 → SceneBatch Findings → ProjectBatch Findings（タスク外側×シーン内側）。
    resolved_tasks.sort_by_key(|(t, elig)| match (t.output, elig) {
        (TaskOutput::Summary, _) => 0u8,
        (_, BatchTaskEligibility::SceneBatch) => 1u8,
        (_, BatchTaskEligibility::ProjectBatch) => 2u8,
        _ => 3u8,
    });

    let scenes = select_scope_scenes(project, ir, &scope, options.skip_stubs)?;
    let has_scene_task = resolved_tasks
        .iter()
        .any(|(_, e)| *e == BatchTaskEligibility::SceneBatch);
    if has_scene_task && scenes.is_empty() {
        return Err(if options.skip_stubs {
            "対象範囲に点検できる本文シーンがありません（スタブ除外をオフにするか範囲を変えます）"
                .to_owned()
        } else {
            "対象範囲にシーンがありません".to_owned()
        });
    }

    let ordered_task_ids: Vec<String> = resolved_tasks.iter().map(|(t, _)| t.id.clone()).collect();
    let index = build_index(project, ir);
    let mut task_infos = Vec::new();
    let mut jobs = Vec::new();
    let mut cloud_confirm_tokens = BTreeSet::new();
    let mut reused_jobs = 0usize;
    let mut skipped_fresh_jobs = 0usize;
    let mut summary_will_run = false;

    for (task, elig) in &resolved_tasks {
        let detailed =
            task_connection_detailed_with_keys(&project.settings, machine, keys, None, task);
        let conn = detailed.connection?;
        if conn.cloud && !conn.allowed {
            return Err(AiError::CloudNotAllowed(conn.name).to_string());
        }
        if conn.needs_key() {
            match keys.get(&conn.endpoint) {
                Ok(Some(_)) => {}
                Ok(None) => return Err(AiError::NoKey(conn.name).to_string()),
                Err(e) => return Err(e.to_string()),
            }
        }
        let sig = conn.execution_signature();
        if conn.cloud && conn.confirm_before_send {
            cloud_confirm_tokens.insert(format!("{}\t{sig}", task.id));
        }
        let fixed_eligible = can_use_fixed_prefix(project, ir, sources, task, conn.budget());
        let prefix_mode = if fixed_eligible {
            PrefixMode::FixedPrefix
        } else {
            PrefixMode::Compact
        };

        let mut job_count = 0usize;
        let mut run_count = 0usize;
        let mut skip_count = 0usize;
        // 先行 `Summary` ジョブが今回実行されるなら、要約に依存する後続ジョブは事前再利用せず実行時の最新要約で再判定する。
        let defer_reuse_after_summary = summary_will_run
            && task.output != TaskOutput::Summary
            && task_depends_on_summaries(task);

        let job_kinds: Vec<BatchJobKind> = match elig {
            BatchTaskEligibility::SceneBatch => scenes
                .iter()
                .map(|s| BatchJobKind::Scene {
                    scene_id: s.id.clone(),
                    file: s.file.clone(),
                    scene_title: s.title.clone(),
                })
                .collect(),
            BatchTaskEligibility::ProjectBatch => vec![BatchJobKind::Project],
            BatchTaskEligibility::NotEligible => Vec::new(),
        };

        for job_kind in job_kinds {
            job_count += 1;
            let key = batch_job_key(&task.id, &job_kind);
            let sc_id = job_kind.scene_id();
            let sc_hash = sc_id
                .and_then(|id| scene_source(project, ir, id))
                .map(source_hash);
            let (input_digest, _) = compute_job_input_digest(
                project,
                ir,
                &index,
                sources,
                task,
                sc_id,
                &conn,
                prefix_mode,
            );

            let prev = existing_checkpoint.and_then(|cp| cp.items.get(&key));
            let mut skip_reason = None;
            if !defer_reuse_after_summary
                && let Some(prev) = prev
                && prev.status == BatchItemStatus::Done
                && prev.input_digest == input_digest
                && prev.execution_signature == sig
            {
                let summary_ok = task.output != TaskOutput::Summary
                    || sc_id.is_some_and(|id| {
                        is_fresh_summary_in_cache(sources, id, sc_hash.as_deref())
                    });
                if summary_ok {
                    skip_reason = Some("前回完了済み（未変更のため再利用）".to_owned());
                    reused_jobs += 1;
                }
            }
            // 再開時にモデル／設定変更等で前回 Done が無効になった場合は、source_hash のみの最新要約スキップで抜け道を作らない。
            let can_skip_fresh = match prev {
                None => true,
                Some(p) => {
                    p.status == BatchItemStatus::Skipped
                        && p.input_digest == input_digest
                        && p.execution_signature == sig
                }
            };
            if skip_reason.is_none()
                && can_skip_fresh
                && task.output == TaskOutput::Summary
                && options.skip_fresh_summaries
                && let Some(id) = sc_id
                && is_fresh_summary_in_cache(sources, id, sc_hash.as_deref())
            {
                skip_reason = Some("要約キャッシュが最新のためスキップ".to_owned());
                skipped_fresh_jobs += 1;
            }

            let will_run = skip_reason.is_none();
            if will_run {
                run_count += 1;
                if task.output == TaskOutput::Summary {
                    summary_will_run = true;
                }
            } else {
                skip_count += 1;
            }
            jobs.push(PlannedBatchJob {
                key,
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                task_output: task.output,
                job_kind,
                scene_hash: sc_hash,
                input_digest,
                execution_signature: sig.clone(),
                will_run,
                skip_reason,
            });
        }

        let model_label = conn.model_label().to_owned();
        let destination = conn.destination();
        task_infos.push(BatchTaskPlanInfo {
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            task_output: task.output,
            is_project_job: *elig == BatchTaskEligibility::ProjectBatch,
            connection_name: conn.name,
            model: model_label,
            role: detailed.effective_role,
            effort: conn.effort,
            cloud: conn.cloud,
            allowed: conn.allowed,
            confirm_before_send: conn.confirm_before_send,
            destination,
            execution_signature: sig,
            fixed_prefix_eligible: fixed_eligible,
            job_count,
            run_count,
            skip_count,
        });
    }

    let total_jobs = jobs.len();
    let run_jobs = jobs.iter().filter(|j| j.will_run).count();
    let batch_id = existing_checkpoint
        .map(|c| c.batch_id.clone())
        .unwrap_or_else(|| new_batch_id("batch"));
    Ok(BatchPlan {
        plan_id: new_batch_id("plan"),
        batch_id,
        expected_checkpoint_revision: existing_checkpoint.map(|c| c.revision),
        scope,
        task_ids: ordered_task_ids,
        options,
        resuming_batch_id: existing_checkpoint.map(|c| c.batch_id.clone()),
        tasks: task_infos,
        jobs,
        total_jobs,
        run_jobs,
        reused_jobs,
        skipped_fresh_jobs,
        cloud_confirm_tokens: cloud_confirm_tokens.into_iter().collect(),
    })
}

/// バッチ実行のホスト抽象（テスト・Tauri 共通）。
pub trait BatchHost {
    /// 毎ジョブ開始前に最新の端末設定からタスクの接続先を再検証し、キーと実効役割を返す。
    fn resolve_and_verify_connection(
        &mut self,
        task: &AiTask,
        expected_signature: &str,
    ) -> Result<(Connection, Option<String>, Option<ModelRole>), String>;

    /// `scene_summary` 完了時に `.cache/summaries.json` をトランザクション更新する。
    fn persist_summary(
        &mut self,
        scene_id: &str,
        source: &str,
        summary: &str,
    ) -> Result<(), String>;

    /// タスク境界で最新の要約キャッシュ（`.cache/summaries.json`）を再読込する。
    fn reload_sources(&mut self) -> ContextSources;

    /// ジョブ完了ごとにチェックポイントを原子的永続化する。
    fn save_checkpoint(&mut self, checkpoint: &BatchCheckpoint) -> Result<(), String>;

    /// 進捗イベントを通知する。
    fn emit_progress(&mut self, event: BatchProgressEvent);
}

pub(super) fn classify_run_error(err: &RunError) -> (bool, &'static str, bool) {
    // 戻り値：(is_fatal_stop, code, is_transient_transport)
    match err {
        RunError::Ai(AiError::Cancelled) => (true, "cancelled", false),
        RunError::Ai(AiError::Auth { .. }) => (true, "auth", false),
        RunError::Ai(AiError::NoKey(_)) => (true, "no_key", false),
        RunError::Ai(AiError::CloudNotAllowed(_)) => (true, "cloud_not_allowed", false),
        RunError::Ai(AiError::Insecure) => (true, "insecure", false),
        RunError::Ai(AiError::Connect(_)) => (true, "connect", false),
        RunError::Unconfirmed => (true, "unconfirmed", false),
        RunError::Unsupported(_) => (true, "unsupported", false),
        RunError::Context(_) => (false, "context", false),
        RunError::Ai(AiError::Timeout) => (false, "timeout", true),
        RunError::Ai(AiError::Http { status, .. }) => {
            if *status == 401 || *status == 403 {
                (true, "auth", false)
            } else {
                (false, "http", true)
            }
        }
        RunError::Ai(AiError::Server(_)) => (false, "server", false),
        RunError::Ai(AiError::ThinkingOnly { .. }) => (false, "thinking_only", false),
        RunError::Ai(AiError::Protocol(_)) => (false, "protocol", false),
    }
}

fn evaluate_outcome_status(
    project: &Project,
    ir: &Ir,
    task: &AiTask,
    outcome: &RunOutcome,
) -> (BatchItemStatus, Vec<StoredFinding>) {
    if let Some(reason) = refusal_or_filter_reason(&outcome.completion) {
        return (
            BatchItemStatus::Failed {
                code: "refused".to_owned(),
                message: sanitize_persisted_error(&reason),
            },
            Vec::new(),
        );
    }
    if is_truncated_stop_reason(outcome.completion.stop_reason.as_deref()) {
        return (
            BatchItemStatus::Failed {
                code: "truncated".to_owned(),
                message:
                    "応答が出力上限で途中で切れたため確定できませんでした（出力トークンの上限を増やして再実行してください）"
                        .to_owned(),
            },
            Vec::new(),
        );
    }
    match task.output {
        TaskOutput::Findings => {
            if outcome.completion.text.trim().is_empty() {
                return (
                    BatchItemStatus::Failed {
                        code: "empty".to_owned(),
                        message: "応答が空のため「問題なし」として確定できませんでした".to_owned(),
                    },
                    Vec::new(),
                );
            }
            if outcome.findings.is_empty() && !outcome.unread.is_empty() {
                return (
                    BatchItemStatus::Failed {
                        code: "unreadable".to_owned(),
                        message: "応答を読めなかったため「問題なし」として確定できませんでした"
                            .to_owned(),
                    },
                    Vec::new(),
                );
            }
            let mut stored = capture_stored_findings(project, ir, &outcome.findings);
            if stored.len() > MAX_BATCH_FINDINGS_PER_ITEM {
                stored.truncate(MAX_BATCH_FINDINGS_PER_ITEM);
            }
            (BatchItemStatus::Done, stored)
        }
        TaskOutput::Summary => {
            if outcome
                .summary
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            {
                (BatchItemStatus::Done, Vec::new())
            } else {
                (
                    BatchItemStatus::Failed {
                        code: "missing_summary".to_owned(),
                        message: "シーンの要約を取得できませんでした".to_owned(),
                    },
                    Vec::new(),
                )
            }
        }
        _ => (
            BatchItemStatus::Failed {
                code: "unsupported".to_owned(),
                message: "一括バッチ非対応の出力形式です".to_owned(),
            },
            Vec::new(),
        ),
    }
}

/// 事前計画（`BatchPlan`）を実行し、ジョブごとにチェックポイント更新・進捗通知・今回分の課金差分集計を返す。
#[allow(clippy::too_many_arguments)]
pub fn run_batch_plan(
    project: &Project,
    ir: &Ir,
    initial_sources: ContextSources,
    plan: &BatchPlan,
    existing_checkpoint: Option<BatchCheckpoint>,
    call_options: &CallOptions,
    cancel: &AtomicBool,
    host: &mut dyn BatchHost,
) -> BatchRunOutcome {
    let now = now_utc_iso();
    let batch_id = plan.batch_id.clone();
    let is_resuming = plan.resuming_batch_id.is_some();
    let mut checkpoint = match existing_checkpoint {
        Some(mut cp) if plan.resuming_batch_id.as_deref() == Some(cp.batch_id.as_str()) => {
            // 今回のプランに含まれない削除済みシーンの古い結果を整理する。
            let valid_keys: BTreeSet<&str> = plan.jobs.iter().map(|j| j.key.as_str()).collect();
            cp.items.retain(|k, _| valid_keys.contains(k.as_str()));
            cp.updated_at = now.clone();
            cp.stopped = None;
            cp
        }
        _ => BatchCheckpoint {
            schema_version: BATCH_SCHEMA_VERSION,
            batch_id: batch_id.clone(),
            revision: 0,
            started_at: now.clone(),
            updated_at: now.clone(),
            scope: plan.scope.clone(),
            task_ids: plan.task_ids.clone(),
            options: plan.options,
            items: BTreeMap::new(),
            totals: Usage::default(),
            stopped: None,
        },
    };

    let all_tasks = effective_tasks_for(project);
    let task_map: BTreeMap<String, AiTask> =
        all_tasks.into_iter().map(|t| (t.id.clone(), t)).collect();
    let task_plan_map: BTreeMap<&str, &BatchTaskPlanInfo> =
        plan.tasks.iter().map(|t| (t.task_id.as_str(), t)).collect();
    let index = build_index(project, ir);

    let total_jobs = plan.jobs.len();
    let mut completed_jobs = 0usize;
    let mut attempted_jobs = 0usize;
    let mut sources = initial_sources;
    let mut current_task_id: Option<String> = None;
    let mut consecutive_transient = 0usize;
    let mut stopped: Option<String> = None;
    let mut checkpoint_save_failed = false;
    let mut delta_map: BTreeMap<String, BatchTaskDelta> = BTreeMap::new();

    for job in &plan.jobs {
        if !job.will_run {
            // 再利用または最新要約スキップ。既存 Done が無ければ Skipped を記録。
            if !checkpoint.items.contains_key(&job.key) {
                let tinfo = task_plan_map.get(job.task_id.as_str());
                let (scene_id, file, scene_title) = match &job.job_kind {
                    BatchJobKind::Scene {
                        scene_id,
                        file,
                        scene_title,
                    } => (
                        Some(scene_id.clone()),
                        Some(file.clone()),
                        Some(scene_title.clone()),
                    ),
                    BatchJobKind::Project => (None, None, None),
                };
                checkpoint.items.insert(
                    job.key.clone(),
                    BatchItemRecord {
                        key: job.key.clone(),
                        task_id: job.task_id.clone(),
                        task_name: job.task_name.clone(),
                        task_output: job.task_output,
                        scene_id,
                        file,
                        scene_title,
                        scene_hash: job.scene_hash.clone(),
                        input_digest: job.input_digest.clone(),
                        execution_signature: job.execution_signature.clone(),
                        connection: tinfo.map_or_else(String::new, |i| i.connection_name.clone()),
                        model: tinfo.map_or_else(String::new, |i| i.model.clone()),
                        role: tinfo.and_then(|i| i.role),
                        effort: tinfo.and_then(|i| i.effort),
                        fixed_prefix: false,
                        status: BatchItemStatus::Skipped,
                        findings: Vec::new(),
                        summary_updated: false,
                        usage: Usage::default(),
                        repaired: false,
                    },
                );
            }
            completed_jobs += 1;
            continue;
        }

        if cancel.load(Ordering::Relaxed) {
            stopped = Some("取り消しました".to_owned());
            break;
        }

        // タスク境界で最新の要約キャッシュ（`.cache/summaries.json`）を再読込する（先行 `scene_summary` を後続 `setting_check` へ反映）。
        if current_task_id.as_deref() != Some(job.task_id.as_str()) {
            if current_task_id.is_some() {
                sources = host.reload_sources();
            }
            current_task_id = Some(job.task_id.clone());
        }

        let Some(task) = task_map.get(&job.task_id) else {
            stopped = Some(format!("タスク {} が見つかりません", job.task_id));
            break;
        };
        let (conn, key, role) =
            match host.resolve_and_verify_connection(task, &job.execution_signature) {
                Ok(v) => v,
                Err(e) => {
                    stopped = Some(sanitize_persisted_error(&e));
                    break;
                }
            };

        let prefix_mode = task_plan_map
            .get(job.task_id.as_str())
            .filter(|info| info.fixed_prefix_eligible)
            .map_or(PrefixMode::Compact, |_| PrefixMode::FixedPrefix);
        let sc_id = job.job_kind.scene_id();

        // 先行 `Summary` 完了後の最新要約で `input_digest` を再計算し、再開時かつ完全一致ならここで再利用する。
        let (pre_send_digest, _) = compute_job_input_digest(
            project,
            ir,
            &index,
            &sources,
            task,
            sc_id,
            &conn,
            prefix_mode,
        );
        if is_resuming
            && task.output != TaskOutput::Summary
            && let Some(prev) = checkpoint.items.get(&job.key)
            && prev.status == BatchItemStatus::Done
            && prev.input_digest == pre_send_digest
            && prev.execution_signature == job.execution_signature
        {
            completed_jobs += 1;
            continue;
        }

        host.emit_progress(BatchProgressEvent {
            batch_id: checkpoint.batch_id.clone(),
            completed: completed_jobs,
            total: total_jobs,
            active_task_id: Some(job.task_id.clone()),
            active_scene_id: sc_id.map(str::to_owned),
            totals: checkpoint.totals,
            latest: None,
        });

        let run_opts = RunOptions {
            prefix_mode,
            repair: RepairPolicy::Once,
            cache_prefix: true,
            enforce_digest: true,
        };
        // 計画時に確認済み（クラウド確認トークン検証済み）のため、今回の最新文脈ダイジェストを算出して渡す。
        let assemble_opts = AssembleOptions::for_connection_batch(&conn, task, prefix_mode);
        let assembled = assemble_with_options(
            project,
            ir,
            &sources,
            task,
            sc_id,
            conn.budget(),
            assemble_opts,
        );
        let runtime_digest = content_digest(&conn, &assembled);

        attempted_jobs += 1;
        let started = std::time::Instant::now();
        let run_res = run_task_with_progress(
            project,
            ir,
            &sources,
            task,
            sc_id,
            &conn,
            key.as_deref(),
            Some(&runtime_digest),
            call_options,
            run_opts,
            cancel,
            &mut |_| {},
        );
        let elapsed_ms = started.elapsed().as_millis() as u64;

        let delta = delta_map
            .entry(task.id.clone())
            .or_insert_with(|| BatchTaskDelta {
                task: task.clone(),
                connection: conn.clone(),
                role,
                usage: Usage::default(),
                done_count: 0,
                failed_count: 0,
                finding_count: 0,
                elapsed_ms: 0,
            });
        delta.elapsed_ms = delta.elapsed_ms.saturating_add(elapsed_ms);

        let (scene_id_opt, file_opt, scene_title_opt) = match &job.job_kind {
            BatchJobKind::Scene {
                scene_id,
                file,
                scene_title,
            } => (
                Some(scene_id.clone()),
                Some(file.clone()),
                Some(scene_title.clone()),
            ),
            BatchJobKind::Project => (None, None, None),
        };

        match run_res {
            Ok(outcome) => {
                consecutive_transient = 0;
                let usage = outcome.completion.usage;
                checkpoint.totals.accumulate(usage);
                delta.usage.accumulate(usage);

                let (mut status, findings) = evaluate_outcome_status(project, ir, task, &outcome);
                let mut summary_updated = false;
                if status == BatchItemStatus::Done
                    && task.output == TaskOutput::Summary
                    && let (Some(id), Some(summary)) = (sc_id, outcome.summary.as_deref())
                    && let Some(src) = scene_source(project, ir, id)
                {
                    match host.persist_summary(id, src, summary) {
                        Ok(()) => {
                            summary_updated = true;
                            // 静的要約節を使わないタスク内なら動的 `previous_summaries` へ即時反映する。
                            if !task_uses_any_summary_section(task) {
                                sources.summaries.scenes.insert(
                                    id.to_owned(),
                                    super::context::CachedSummary {
                                        hash: source_hash(src),
                                        summary: summary.trim().to_owned(),
                                    },
                                );
                            }
                        }
                        Err(e) => {
                            status = BatchItemStatus::Failed {
                                code: "summary_write".to_owned(),
                                message: sanitize_persisted_error(&e),
                            };
                        }
                    }
                }

                if status == BatchItemStatus::Done {
                    delta.done_count += 1;
                    delta.finding_count += findings.len();
                } else {
                    delta.failed_count += 1;
                }

                let item = BatchItemRecord {
                    key: job.key.clone(),
                    task_id: job.task_id.clone(),
                    task_name: job.task_name.clone(),
                    task_output: job.task_output,
                    scene_id: scene_id_opt.clone(),
                    file: file_opt,
                    scene_title: scene_title_opt.clone(),
                    scene_hash: job.scene_hash.clone(),
                    input_digest: pre_send_digest,
                    execution_signature: job.execution_signature.clone(),
                    connection: conn.name.clone(),
                    model: conn.model_label().to_owned(),
                    role,
                    effort: conn.effort,
                    fixed_prefix: outcome.fixed_prefix,
                    status: status.clone(),
                    findings: findings.clone(),
                    summary_updated,
                    usage,
                    repaired: outcome.repaired,
                };
                checkpoint.items.insert(job.key.clone(), item);
                checkpoint.updated_at = now_utc_iso();
                checkpoint.revision = checkpoint.revision.saturating_add(1);
                completed_jobs += 1;

                if let Err(e) = host.save_checkpoint(&checkpoint) {
                    checkpoint_save_failed = true;
                    stopped = Some(format!(
                        "チェックポイントを保存できません：{}",
                        sanitize_persisted_error(&e)
                    ));
                    break;
                }
                host.emit_progress(BatchProgressEvent {
                    batch_id: checkpoint.batch_id.clone(),
                    completed: completed_jobs,
                    total: total_jobs,
                    active_task_id: Some(job.task_id.clone()),
                    active_scene_id: scene_id_opt.clone(),
                    totals: checkpoint.totals,
                    latest: Some(BatchProgressItem {
                        key: job.key.clone(),
                        task_id: job.task_id.clone(),
                        task_name: job.task_name.clone(),
                        scene_id: scene_id_opt,
                        scene_title: scene_title_opt,
                        status,
                        finding_count: findings.len(),
                        summary_updated,
                        fixed_prefix: outcome.fixed_prefix,
                        repaired: outcome.repaired,
                    }),
                });
            }
            Err(err) => {
                let (fatal, code, transient) = classify_run_error(&err);
                if matches!(err, RunError::Ai(AiError::Cancelled)) {
                    stopped = Some("取り消しました".to_owned());
                    break;
                }
                delta.failed_count += 1;
                let msg = sanitize_persisted_error(&err.to_string());
                let status = BatchItemStatus::Failed {
                    code: code.to_owned(),
                    message: msg.clone(),
                };
                checkpoint.items.insert(
                    job.key.clone(),
                    BatchItemRecord {
                        key: job.key.clone(),
                        task_id: job.task_id.clone(),
                        task_name: job.task_name.clone(),
                        task_output: job.task_output,
                        scene_id: scene_id_opt.clone(),
                        file: file_opt,
                        scene_title: scene_title_opt.clone(),
                        scene_hash: job.scene_hash.clone(),
                        input_digest: pre_send_digest,
                        execution_signature: job.execution_signature.clone(),
                        connection: conn.name.clone(),
                        model: conn.model_label().to_owned(),
                        role,
                        effort: conn.effort,
                        fixed_prefix: false,
                        status: status.clone(),
                        findings: Vec::new(),
                        summary_updated: false,
                        usage: Usage::default(),
                        repaired: false,
                    },
                );
                checkpoint.updated_at = now_utc_iso();
                checkpoint.revision = checkpoint.revision.saturating_add(1);
                completed_jobs += 1;
                if let Err(e) = host.save_checkpoint(&checkpoint) {
                    checkpoint_save_failed = true;
                    stopped = Some(format!(
                        "チェックポイントを保存できません：{}",
                        sanitize_persisted_error(&e)
                    ));
                    break;
                }
                host.emit_progress(BatchProgressEvent {
                    batch_id: checkpoint.batch_id.clone(),
                    completed: completed_jobs,
                    total: total_jobs,
                    active_task_id: Some(job.task_id.clone()),
                    active_scene_id: scene_id_opt.clone(),
                    totals: checkpoint.totals,
                    latest: Some(BatchProgressItem {
                        key: job.key.clone(),
                        task_id: job.task_id.clone(),
                        task_name: job.task_name.clone(),
                        scene_id: scene_id_opt,
                        scene_title: scene_title_opt,
                        status,
                        finding_count: 0,
                        summary_updated: false,
                        fixed_prefix: false,
                        repaired: false,
                    }),
                });
                if fatal {
                    stopped = Some(msg);
                    break;
                }
                if transient {
                    consecutive_transient += 1;
                    if consecutive_transient >= MAX_CONSECUTIVE_TRANSIENT_ERRORS {
                        stopped = Some(format!(
                            "通信または応答の失敗が {MAX_CONSECUTIVE_TRANSIENT_ERRORS} 回連続したため中断しました：{msg}"
                        ));
                        break;
                    }
                } else {
                    consecutive_transient = 0;
                }
            }
        }
    }

    // 1 件も実行せずに止まった新規バッチは既存チェックポイントを上書きしない（再利用・スキップのみの 0 実行完了や再開時は保存）。
    let should_save_final = !checkpoint_save_failed
        && (attempted_jobs > 0
            || is_resuming
            || (stopped.is_none() && !checkpoint.items.is_empty()));
    if should_save_final {
        checkpoint.stopped = stopped.clone();
        checkpoint.updated_at = now_utc_iso();
        checkpoint.revision = checkpoint.revision.saturating_add(1);
        if let Err(e) = host.save_checkpoint(&checkpoint)
            && stopped.is_none()
        {
            stopped = Some(format!(
                "チェックポイントを保存できません：{}",
                sanitize_persisted_error(&e)
            ));
        }
    }

    BatchRunOutcome {
        checkpoint,
        deltas: delta_map.into_values().collect(),
        stopped,
    }
}

/// `.cache/ai-batch-state.json` を安全に読み込む。
pub fn read_batch_checkpoint(root: &Path) -> Result<Option<BatchCheckpoint>, String> {
    match read_cache_json::<BatchCheckpoint>(root, BATCH_STATE_FILE_NAME) {
        CacheRead::Missing => Ok(None),
        CacheRead::Ok(cp) => {
            if cp.schema_version != BATCH_SCHEMA_VERSION {
                return Err(format!(
                    "{BATCH_STATE_FILE} は対応していないバージョン（v{}）のため再開できません（クリアしてやり直します）",
                    cp.schema_version
                ));
            }
            if cp.batch_id.trim().is_empty() {
                return Err(format!(
                    "{BATCH_STATE_FILE} の形式が不正です（クリアしてやり直します）"
                ));
            }
            Ok(Some(cp))
        }
        CacheRead::Corrupt(msg) | CacheRead::Error(msg) => Err(msg),
    }
}

/// `.cache/ai-batch-state.json` を `batch_id`・`revision` 一致検証付きで保存する。
/// - `expected_batch_id == None`: 新規バッチの初回書き込み（`expected_revision` は無視）。
/// - `expected_batch_id == Some(id)`: ディスク上の既存チェックポイントが `batch_id == id` かつ
///   `expected_revision` が指定されていれば `disk.revision == expected_rev` であることをロック内で検証して更新する。
pub fn save_batch_checkpoint_checked(
    root: &Path,
    checkpoint: &BatchCheckpoint,
    expected_batch_id: Option<&str>,
    expected_revision: Option<u64>,
) -> Result<(), String> {
    let Some(expected) = expected_batch_id else {
        return write_cache_json(root, BATCH_STATE_FILE_NAME, checkpoint);
    };
    update_cache_json::<BatchCheckpoint, ()>(
        root,
        BATCH_STATE_FILE_NAME,
        CorruptPolicy::FailClosed,
        |disk| {
            if disk.batch_id.is_empty() {
                return Err("一括点検のチェックポイントが消去されたため中断しました".to_owned());
            }
            if disk.batch_id != expected {
                return Err(
                    "別の一括点検セッションがチェックポイントを更新したため中断しました".to_owned(),
                );
            }
            if let Some(rev) = expected_revision
                && disk.revision != rev
            {
                return Err(
                    "別の一括点検セッションがチェックポイントを更新したため中断しました".to_owned(),
                );
            }
            *disk = checkpoint.clone();
            Ok((true, ()))
        },
    )
}

/// `.cache/ai-batch-state.json` を `batch_id` 一致検証付きで保存する（互換ラッパー）。
pub fn save_batch_checkpoint(
    root: &Path,
    checkpoint: &BatchCheckpoint,
    expected_batch_id: Option<&str>,
) -> Result<(), String> {
    save_batch_checkpoint_checked(root, checkpoint, expected_batch_id, None)
}

/// `.cache/ai-batch-state.json`（破損ファイル含む）を安全に消去する。
pub fn clear_batch_checkpoint(root: &Path) -> Result<(), String> {
    remove_cache_file(root, BATCH_STATE_FILE_NAME)
}

/// チェックポイント内のすべての `Done` アイテムの指摘を現行本文へ再解決して返す。
pub fn resolve_batch_findings(
    project: &Project,
    ir: &Ir,
    checkpoint: &BatchCheckpoint,
) -> Vec<ResolvedBatchFinding> {
    let index = build_index(project, ir);
    let mut out = Vec::new();
    for item in checkpoint.items.values() {
        if item.status != BatchItemStatus::Done || item.findings.is_empty() {
            continue;
        }
        let resolved_list = resolve_stored_findings_with_index(project, ir, &index, &item.findings);
        for (idx, resolved) in resolved_list.into_iter().enumerate() {
            out.push(ResolvedBatchFinding {
                key: format!("{}\t{idx}", item.key),
                task_id: item.task_id.clone(),
                task_name: item.task_name.clone(),
                scene_id: item.scene_id.clone(),
                scene_title: item.scene_title.clone(),
                model: item.model.clone(),
                connection: item.connection.clone(),
                resolved,
            });
        }
    }
    out
}
