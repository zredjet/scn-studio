//! アプリ全体の共有状態（[`AppState`]）と自律実行の排他ロック・共通レスポンス補助。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use notify::RecommendedWatcher;
use scn_core::Project;
use scn_core::ai;
use scn_core::line_id::LineIdGenerator;
use scn_core::workspace::Workspace;
use serde_json::{Value, json};
use tauri::ipc::Response;

/// 解析を走らせるスレッドのスタックの大きさ。ブロックの入れ子が深い本文でもあふれないよう、
/// メインスレッド（Windowsでは1MB）より大きくする。
pub(crate) const ANALYZE_STACK_SIZE: usize = 64 * 1024 * 1024;

/// プレビューの別ウィンドウのラベル。
pub(crate) const PREVIEW_WINDOW: &str = "preview";
/// AI ワークスペースの別ウィンドウのラベル（T5-17、D101）。
pub(crate) const AI_WINDOW: &str = "ai";

/// 開いている作品フォルダ。
#[derive(Default)]
pub(crate) struct AppState {
    pub(crate) workspace: Mutex<Option<Workspace>>,
    /// 作品を開き直すたびに単調増加するセッション ID（マルチウィンドウ間の古い操作を拒否する。T5-17）。
    pub(crate) workspace_session: AtomicU64,
    /// ファイルの監視。作品フォルダを開き直すと、前の監視を止める（捨てる）。
    pub(crate) watcher: Mutex<Option<RecommendedWatcher>>,
    pub(crate) generator: Mutex<Option<LineIdGenerator>>,
    /// プレビューのウィンドウを開いたときに渡す、再生の依頼（ウィンドウが読み込みを終えてから受け取る）。
    pub(crate) preview_request: Mutex<Option<Value>>,
    /// AI ワークスペース別ウィンドウへ同期する現在のコンテキスト（T5-17、D101）。
    pub(crate) ai_context: Mutex<Option<Value>>,
    /// 「接続を試す」の取り消し（T3-5）。
    pub(crate) ai_cancel: Mutex<AiCancel>,
    /// 端末の AI 設定（`ai.toml`）の読み書きを直列化するロック（D093）。
    pub(crate) ai_settings_lock: Mutex<()>,
    /// 走っている自律の実行（T3-9）。1つだけ。
    pub(crate) auto: Mutex<Option<AutoTarget>>,
    /// 走っている一括バッチ点検（プロセス全体で 1 つだけ。`auto` と相互排他。ロック順は常に `auto` → `batch`。T6-10、D104）。
    pub(crate) batch: Mutex<Option<BatchRunning>>,
    /// `ai_batch_plan` で発行した不変プラン（`plan_id` → 凍結スナップショット。最大 8 件）。
    pub(crate) batch_plans: Mutex<HashMap<String, PreparedBatchPlan>>,
    /// `ai_translate_batch_plan` で発行した不変プラン（`plan_id` → 凍結スナップショット。最大 8 件）。
    pub(crate) translate_batch_plans: Mutex<HashMap<String, PreparedTranslateBatchPlan>>,
    /// `ai_compare_prepare` で凍結した並列比較スナップショット（`compare_id` → スナップショット。最大 8 件）。
    pub(crate) compare_snapshots: Mutex<HashMap<String, PreparedCompareSnapshot>>,
    /// 実制作 AI 採用（翻訳・演技メモ）の 1 手 Undo トークン（フロント由来の任意差分を受け付けない。T6-11・T6-12、D105）。
    pub(crate) production_undo_tokens: Mutex<HashMap<String, StoredProductionUndo>>,
}

/// 実制作 AI 採用の 1 手 Undo 保管データ（セッション・作品フォルダ・元の出自をバックエンドで保持）。
#[derive(Clone)]
pub(crate) struct StoredProductionUndo {
    pub(crate) created_seq: u64,
    pub(crate) session_id: u64,
    pub(crate) root: PathBuf,
    pub(crate) change: scn_core::workspace::FileChange,
    pub(crate) prior_provenance: Vec<scn_core::workspace::PriorFieldProvenance>,
}

/// 走っている一括バッチ処理の種別（点検／多言語翻訳。T6-11、D105）。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum BatchKind {
    Inspect,
    Translate { lang: String },
}

impl BatchKind {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Inspect => "一括バッチ点検".to_owned(),
            Self::Translate { lang } => format!("一括翻訳（{lang}）"),
        }
    }
}

/// 走っている一括バッチ処理の占有情報（T6-10・T6-11、D104・D105）。
#[derive(Clone)]
pub(crate) struct BatchRunning {
    pub(crate) kind: BatchKind,
    pub(crate) root: PathBuf,
    pub(crate) batch_id: String,
    pub(crate) owner: String,
    pub(crate) run: u64,
}

/// バッチ実行の占有ガード。Drop で必ず解放する。
pub(crate) struct BatchGuard<'a> {
    pub(crate) state: &'a AppState,
}

impl Drop for BatchGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut batch) = self.state.batch.lock() {
            *batch = None;
        }
    }
}

/// `ai_batch_plan` で凍結した実行計画（`ai_batch_run` で 1 回消費する）。
pub(crate) struct PreparedBatchPlan {
    pub(crate) created_seq: u64,
    pub(crate) session_id: u64,
    pub(crate) root: PathBuf,
    pub(crate) owner: String,
    pub(crate) project: Project,
    pub(crate) sources: ai::ContextSources,
    pub(crate) workspace_fingerprint: String,
    pub(crate) non_summary_sources_fingerprint: String,
    pub(crate) plan: ai::BatchPlan,
    pub(crate) existing_checkpoint: Option<ai::BatchCheckpoint>,
}

/// `ai_translate_batch_plan` で凍結した一括翻訳計画（`ai_translate_batch_run` で 1 回消費する。T6-11、D105）。
pub(crate) struct PreparedTranslateBatchPlan {
    pub(crate) created_seq: u64,
    pub(crate) session_id: u64,
    pub(crate) root: PathBuf,
    pub(crate) owner: String,
    pub(crate) lang: String,
    pub(crate) instructions: Option<String>,
    pub(crate) project: Project,
    pub(crate) sources: ai::ContextSources,
    pub(crate) base_task: ai::AiTask,
    pub(crate) conn: ai::Connection,
    pub(crate) role: Option<ai::ModelRole>,
    pub(crate) workspace_fingerprint: String,
    pub(crate) non_summary_sources_fingerprint: String,
    pub(crate) i18n_fingerprint: String,
    pub(crate) plan: ai::TranslateBatchPlan,
    pub(crate) existing_checkpoint: Option<ai::TranslateBatchCheckpoint>,
}

/// `ai_compare_prepare` で凍結した 1 スロット分の解決済みターゲット情報。
pub(crate) struct PreparedCompareSlot {
    pub(crate) target: ai::RunTargetOverride,
    pub(crate) task: ai::AiTask,
    pub(crate) connection: Result<(ai::Connection, Option<ai::ModelRole>), String>,
    pub(crate) digest: Option<String>,
    pub(crate) consumed: bool,
}

/// `ai_compare_prepare` で凍結した比較スナップショット。
pub(crate) struct PreparedCompareSnapshot {
    pub(crate) created_seq: u64,
    pub(crate) group_id: String,
    pub(crate) session_id: u64,
    pub(crate) root: PathBuf,
    pub(crate) owner: String,
    pub(crate) scene: Option<String>,
    pub(crate) project: Project,
    pub(crate) sources: ai::ContextSources,
    pub(crate) slots: Vec<PreparedCompareSlot>,
}

pub(crate) fn next_prepared_seq() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

fn fnv_feed(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    *hash ^= 0x1f;
    *hash = hash.wrapping_mul(0x0100_0000_01b3);
}

/// 作品本文・設定 DB・AI 定義の現在スナップショットに対する決定論的フィンガープリント（バッチ計画〜実行間の改変検知用）。
pub(crate) fn compute_project_fingerprint(project: &Project) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for f in &project.files {
        fnv_feed(&mut hash, b"file");
        fnv_feed(&mut hash, f.path.as_bytes());
        fnv_feed(&mut hash, f.text.as_bytes());
    }
    for e in &project.bible.entries {
        fnv_feed(&mut hash, b"entry");
        fnv_feed(&mut hash, e.path.as_bytes());
        fnv_feed(&mut hash, e.type_id.as_bytes());
        fnv_feed(&mut hash, e.id.as_bytes());
        fnv_feed(&mut hash, e.body.as_bytes());
        if let Ok(fields_json) = serde_json::to_vec(&e.fields) {
            fnv_feed(&mut hash, &fields_json);
        }
    }
    for t in &project.ai_tasks {
        fnv_feed(&mut hash, b"task");
        if let Ok(task_json) = serde_json::to_vec(t) {
            fnv_feed(&mut hash, &task_json);
        }
    }
    for d in &project.settings.ai {
        fnv_feed(&mut hash, b"ai_decl");
        fnv_feed(&mut hash, d.name.as_bytes());
        fnv_feed(&mut hash, d.provider.as_deref().unwrap_or("").as_bytes());
        fnv_feed(&mut hash, d.base_url.as_deref().unwrap_or("").as_bytes());
        fnv_feed(&mut hash, d.model.as_deref().unwrap_or("").as_bytes());
    }
    for b in &project.settings.broken_ai {
        fnv_feed(&mut hash, b"broken_ai");
        fnv_feed(&mut hash, b.as_bytes());
    }
    format!("proj-{hash:016x}")
}

/// `.cache/summaries.json` を除いた文脈ソース（`concept.md`・`style.md`・`ideas`・`plot`）のフィンガープリント。
pub(crate) fn compute_non_summary_sources_fingerprint(sources: &ai::ContextSources) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if let Some(c) = &sources.concept {
        fnv_feed(&mut hash, b"concept");
        fnv_feed(&mut hash, c.as_bytes());
    }
    if let Some(s) = &sources.style {
        fnv_feed(&mut hash, b"style");
        fnv_feed(&mut hash, s.as_bytes());
    }
    for idea in &sources.ideas {
        fnv_feed(&mut hash, b"idea");
        fnv_feed(&mut hash, idea.file.as_bytes());
        fnv_feed(&mut hash, idea.status.as_bytes());
        for tag in &idea.tags {
            fnv_feed(&mut hash, tag.as_bytes());
        }
        fnv_feed(&mut hash, idea.body.as_bytes());
    }
    for syn in &sources.synopses.synopses {
        fnv_feed(&mut hash, b"synopsis");
        fnv_feed(&mut hash, syn.file.as_bytes());
        if let Some(r) = &syn.route {
            fnv_feed(&mut hash, r.as_bytes());
        }
        fnv_feed(&mut hash, syn.body.as_bytes());
    }
    format!("src-{hash:016x}")
}

/// 単一ファイル（`i18n/<lang>.yaml` 等）の内容フィンガープリント（親フォルダ含むシンボリックリンク拒否・不在は `"missing"`）。
pub(crate) fn compute_file_fingerprint(root: &Path, rel: &str) -> Result<String, String> {
    let mut cur = root.to_path_buf();
    let comps: Vec<_> = Path::new(rel).components().collect();
    if comps.is_empty() {
        return Err("相対パスが空のため確認できません".to_owned());
    }
    let last_idx = comps.len() - 1;
    let mut missing = false;
    for (idx, comp) in comps.into_iter().enumerate() {
        let std::path::Component::Normal(seg) = comp else {
            return Err(format!("安全でないパス {rel} のため確認できません"));
        };
        cur.push(seg);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(format!(
                        "{rel}（または途中のフォルダ）がシンボリックリンクのため読めません"
                    ));
                }
                if idx < last_idx && !meta.is_dir() {
                    return Err(format!("{rel} の親パスがフォルダではありません"));
                }
                if idx == last_idx && !meta.file_type().is_file() {
                    return Err(format!("{rel} が通常ファイルではありません"));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing = true;
                break;
            }
            Err(e) => return Err(format!("{rel} を確認できません：{e}")),
        }
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if missing {
        fnv_feed(&mut hash, b"missing");
    } else {
        let bytes = std::fs::read(&cur).map_err(|e| format!("{rel} を読めません：{e}"))?;
        fnv_feed(&mut hash, b"present");
        fnv_feed(&mut hash, &bytes);
    }
    Ok(format!("file-{hash:016x}"))
}

/// 走っている自律の実行の書き込み先。
#[derive(Clone)]
pub(crate) struct AutoTarget {
    pub(crate) root: PathBuf,
    pub(crate) file: String,
    /// Git のブランチで書いている（作業ツリーが AI のブランチなので、本文を保存しない）。
    pub(crate) branch: bool,
    /// 企画と設定の段階がある（企画書と設定DBも書くので、人の書き換えを止める。T4-6）。
    pub(crate) settings: bool,
}

/// 企画と設定の段階のある自律の実行中に、企画書と設定DBのエントリを書き換える操作を止める（T4-6）。`path` が
/// アイデアメモなら止めない（段はメモを書かない）。
pub(crate) fn refuse_settings_during_auto(
    state: &AppState,
    root: &Path,
    path: Option<&str>,
) -> Result<(), String> {
    // アイデアメモも項目の記録を持てるが（T4-29）、段はメモを書かないので止めない。
    if path.is_some_and(|p| {
        scn_core::ideas::is_idea_path(p) || !scn_core::provenance::is_field_file(p)
    }) {
        return Ok(());
    }
    let auto = locked(&state.auto)?;
    if auto.as_ref().is_some_and(|t| t.root == root && t.settings) {
        return Err(
            "自律で実行しています（企画書と設定DBにも書いています）。終わってから書き換えます"
                .to_owned(),
        );
    }
    Ok(())
}

/// 自律の実行中に、本文を書き換える操作を止める（T3-9）。`file` は書き換える章（`None` は、どの章も書き換えうる
/// 操作）。ブランチで実行している間は、どの章も書き換えない。
pub(crate) fn refuse_during_auto(
    state: &AppState,
    root: &Path,
    file: Option<&str>,
) -> Result<(), String> {
    let auto = locked(&state.auto)?;
    let Some(target) = auto.as_ref().filter(|t| t.root == root) else {
        return Ok(());
    };
    if target.branch {
        return Err(
            "自律で実行しています（Git のブランチに書いています）。終わってから保存します"
                .to_owned(),
        );
    }
    match file {
        Some(f) if f != target.file => Ok(()),
        _ => Err(format!(
            "自律で実行しています（{} に書いています）。終わってから保存します",
            target.file
        )),
    }
}

/// 走っている自律の実行の登録。外れるときに消す。
pub(crate) struct AutoGuard<'a> {
    pub(crate) state: &'a AppState,
}

impl Drop for AutoGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut auto) = self.state.auto.lock() {
            *auto = None;
        }
    }
}

/// Git ブランチで自律実行している間、行メモ・翻訳ファイルの書き込みを止める（T5-15）。
pub(crate) fn refuse_notes_during_branch_auto(state: &AppState, root: &Path) -> Result<(), String> {
    let auto = locked(&state.auto)?;
    if auto.as_ref().is_some_and(|t| t.root == root && t.branch) {
        return Err(
            "自律で実行しています（Git のブランチに書いています）。終わってから保存します"
                .to_owned(),
        );
    }
    Ok(())
}

/// 固定ロック順（`auto` → `batch`）で、同一作品の自律実行とバッチ点検を相互排他してバッチ占有を取得する（T6-10、D104）。
pub(crate) fn acquire_batch_guard<'a>(
    state: &'a AppState,
    running: BatchRunning,
) -> Result<BatchGuard<'a>, String> {
    let auto = locked(&state.auto)?;
    if auto.as_ref().is_some_and(|t| t.root == running.root) {
        return Err("自律の実行が進行中です。終わってから一括点検を実行します".to_owned());
    }
    let mut batch = locked(&state.batch)?;
    if let Some(active) = batch.as_ref() {
        return Err(format!(
            "別の{}が実行中です（メインウィンドウ・別ウィンドウを含め同時に 1 件のみ実行できます）",
            active.kind.label()
        ));
    }
    *batch = Some(running);
    Ok(BatchGuard { state })
}

/// 同一作品で一括バッチ処理（点検／翻訳）が走っている間は、自律実行やチェックポイント消去を拒否する（ロック順：`auto` → `batch`）。
pub(crate) fn refuse_during_batch(state: &AppState, root: &Path) -> Result<(), String> {
    let batch = locked(&state.batch)?;
    if let Some(active) = batch.as_ref().filter(|b| b.root == root) {
        return Err(format!(
            "{}が実行中です。終わってから操作します",
            active.kind.label()
        ));
    }
    Ok(())
}

/// `AI_WINDOW` からの本文採用時に、バックエンド側で未保存編集・外部衝突・ディスク不整合を `set_buffer` より前に拒否する（D104）。
/// `text` が `Some` のコマンドでは `disk` 必須かつ `disk == current_disk` かつ `text == current_disk` を強制し、
/// 古い本文キャッシュでメイン画面の最新ディスク内容を巻き戻す事故を防ぐ。
pub(crate) fn refuse_stale_ai_window_story_write(
    owner: &str,
    workspace: &Workspace,
    file: &str,
    disk: Option<&str>,
    text: Option<&str>,
) -> Result<(), String> {
    if owner != AI_WINDOW {
        return Ok(());
    }
    if workspace.is_dirty(file) || workspace.has_pending_conflict(file) {
        return Err(format!(
            "{file} にメイン画面で未保存の変更または未解決の外部変更があるため、AI 別ウィンドウからは反映できません（先にメイン画面で保存・解決してください）"
        ));
    }
    let Some(current_disk) = workspace.disk_text(file) else {
        return Err(format!(
            "{file} の最新ディスク状態を確認できないため、AI 別ウィンドウからは反映できません（画面が同期されてからやり直してください）"
        ));
    };
    if let Some(incoming_text) = text {
        if disk != Some(current_disk) || incoming_text != current_disk {
            return Err(format!(
                "{file} が更新されているため、AI 別ウィンドウからは反映できません（画面が同期されてからやり直してください）"
            ));
        }
    } else if let Some(seen) = disk
        && seen != current_disk
    {
        return Err(format!(
            "{file} が更新されているため、AI 別ウィンドウからは反映できません（画面が同期されてからやり直してください）"
        ));
    }
    Ok(())
}

/// 指定作品の凍結バッチ計画のみ掃除する（チェックポイント消去時）。
pub(crate) fn clear_batch_plans_for_root(state: &AppState, root: &Path) {
    if let Ok(mut plans) = state.batch_plans.lock() {
        plans.retain(|_, p| p.root != root);
    }
}

/// 指定作品・指定言語の凍結翻訳バッチ計画のみ掃除する。
pub(crate) fn clear_translate_batch_plans_for_root_lang(state: &AppState, root: &Path, lang: &str) {
    if let Ok(mut plans) = state.translate_batch_plans.lock() {
        plans.retain(|_, p| !(p.root == root && p.lang == lang));
    }
}

/// 指定ウィンドウに紐づく凍結プラン・比較スナップショットを掃除する。
pub(crate) fn clear_prepared_for_window(state: &AppState, owner: &str) {
    if let Ok(mut plans) = state.batch_plans.lock() {
        plans.retain(|_, p| p.owner != owner);
    }
    if let Ok(mut plans) = state.translate_batch_plans.lock() {
        plans.retain(|_, p| p.owner != owner);
    }
    if let Ok(mut snaps) = state.compare_snapshots.lock() {
        snaps.retain(|_, s| s.owner != owner);
    }
}

/// 全ウィンドウの凍結プラン・比較スナップショットを掃除する（作品切替・AI 設定変更時）。
pub(crate) fn clear_all_prepared(state: &AppState) {
    if let Ok(mut plans) = state.batch_plans.lock() {
        plans.clear();
    }
    if let Ok(mut plans) = state.translate_batch_plans.lock() {
        plans.clear();
    }
    if let Ok(mut snaps) = state.compare_snapshots.lock() {
        snaps.clear();
    }
}

/// 実制作 AI 採用の 1 手 Undo トークンを新規発行してバックエンドへ保管する（最大 16 件）。
pub(crate) fn register_production_undo(
    state: &AppState,
    session_id: u64,
    root: PathBuf,
    change: scn_core::workspace::FileChange,
    prior_provenance: Vec<scn_core::workspace::PriorFieldProvenance>,
) -> Result<String, String> {
    const MAX_UNDO_TOKENS: usize = 16;
    let seq = next_prepared_seq();
    let token = format!("undo-prod-{seq}");
    let mut store = locked(&state.production_undo_tokens)?;
    while store.len() >= MAX_UNDO_TOKENS {
        if let Some(oldest) = store
            .iter()
            .min_by_key(|(_, entry)| entry.created_seq)
            .map(|(k, _)| k.clone())
        {
            store.remove(&oldest);
        } else {
            break;
        }
    }
    store.insert(
        token.clone(),
        StoredProductionUndo {
            created_seq: seq,
            session_id,
            root,
            change,
            prior_provenance,
        },
    );
    Ok(token)
}

/// 作品切替時に旧セッションの実制作 Undo トークンをすべて破棄する。
pub(crate) fn clear_production_undo_tokens(state: &AppState) {
    if let Ok(mut store) = state.production_undo_tokens.lock() {
        store.clear();
    }
}

/// 呼び出し元が期待する作品セッション ID と現在のセッション ID が一致するか確認する（T5-17）。
pub(crate) fn verify_workspace_session(
    state: &AppState,
    expected: Option<u64>,
) -> Result<(), String> {
    if let Some(expected_id) = expected {
        let current = state.workspace_session.load(Ordering::Acquire);
        if current != expected_id {
            return Err(
                "別の作品フォルダが開かれているため操作を中止しました（画面を更新してからやり直してください）"
                    .to_owned(),
            );
        }
    }
    Ok(())
}

/// 呼び出し元が期待する作品セッション ID を必須で検証する（Wave 1 新規変更コマンド用。T6-05・T6-06、D103）。
pub(crate) fn verify_workspace_session_required(
    state: &AppState,
    expected: Option<u64>,
) -> Result<(), String> {
    let Some(expected_id) = expected else {
        return Err(
            "作品セッション ID が指定されていないため操作を中止しました（画面を更新してからやり直してください）"
                .to_owned(),
        );
    };
    verify_workspace_session(state, Some(expected_id))
}

/// 指定ウィンドウが開始した進行中の AI 実行をすべて取り消す（別ウィンドウ閉鎖・作品切替時）。
pub(crate) fn cancel_runs_for_window(state: &AppState, owner: &str) {
    if let Ok(mut slot) = state.ai_cancel.lock() {
        for (o, _, flag) in &slot.running {
            if o == owner {
                flag.store(true, Ordering::Relaxed);
            }
        }
        slot.early.retain(|(o, _)| o != owner);
    }
}

/// 「接続を試す」や AI タスク実行の取り消し。ウィンドウラベルと画面が付けた回の番号で照合する
/// （取り消しと次の回の依頼が前後して届いても、別ウィンドウの同じ回番号を止めない）。
#[derive(Default)]
pub(crate) struct AiCancel {
    /// 走っている回（ウィンドウラベル・回番号）と、その取り消しの旗。
    pub(crate) running: Vec<(String, u64, Arc<AtomicBool>)>,
    /// 始まる前に取り消された回（ウィンドウラベル・回番号。新しいものを数件だけ）。
    pub(crate) early: Vec<(String, u64)>,
}

/// 走っている回の登録。外れるときに消す。
pub(crate) struct AiRunGuard<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) owner: String,
    pub(crate) run: u64,
}

impl Drop for AiRunGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut cancel) = self.state.ai_cancel.lock() {
            cancel
                .running
                .retain(|(o, r, _)| !(o == &self.owner && *r == self.run));
        }
    }
}

pub(crate) fn locked<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, String> {
    mutex.lock().map_err(|_| "状態を読めません".to_owned())
}

/// 台詞の括弧（`project.toml` の `[dialogue.brackets]`）。ハイライトに使う。
pub(crate) fn brackets(project: &Project) -> Value {
    project
        .settings
        .brackets
        .iter()
        .map(|b| json!({ "open": b.open.to_string(), "close": b.close.to_string() }))
        .collect()
}

pub(crate) fn title_of(workspace: &Workspace) -> String {
    workspace
        .project()
        .settings
        .title
        .clone()
        .unwrap_or_else(|| {
            workspace
                .root()
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

pub(crate) fn json_response(value: &Value) -> Result<Response, String> {
    serde_json::to_string(value)
        .map(Response::new)
        .map_err(|e| format!("JSONにできません：{e}"))
}

pub(crate) fn open_workspace<'a>(
    guard: &'a mut MutexGuard<'_, Option<Workspace>>,
) -> Result<&'a mut Workspace, String> {
    guard
        .as_mut()
        .ok_or_else(|| "作品フォルダが開かれていません".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn make_temp_project(name: &str) -> PathBuf {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("scn-app-state-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("story")).unwrap();
        fs::write(
            dir.join("project.toml"),
            "format_version = 0\ntitle = \"テスト\"\nstart_scene = \"s010\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("story/chapter01.scn"),
            "# 第1章\n\n## 導入 #s010\n灯「おはよう」 ^aa01\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn refuse_stale_ai_window_story_write_blocks_stale_text_missing_disk_dirty_and_conflict() {
        let dir = make_temp_project("stale-write");
        let mut ws = Workspace::open(&dir).unwrap();
        let file = "story/chapter01.scn";
        let disk_now = ws.disk_text(file).unwrap().to_owned();

        // 一致する disk + text なら AI_WINDOW からでも許可。
        assert!(
            refuse_stale_ai_window_story_write(
                AI_WINDOW,
                &ws,
                file,
                Some(&disk_now),
                Some(&disk_now)
            )
            .is_ok()
        );
        // disk が None のまま text を渡された場合は拒否。
        assert!(
            refuse_stale_ai_window_story_write(AI_WINDOW, &ws, file, None, Some(&disk_now))
                .is_err()
        );
        // disk は一致しても text が古い（改変されている）場合は拒否。
        assert!(
            refuse_stale_ai_window_story_write(
                AI_WINDOW,
                &ws,
                file,
                Some(&disk_now),
                Some("# 古い本文\n")
            )
            .is_err()
        );
        // main ウィンドウなら常に許可。
        assert!(
            refuse_stale_ai_window_story_write(
                "main",
                &ws,
                file,
                Some(&disk_now),
                Some("# 編集中\n")
            )
            .is_ok()
        );
        // メイン側が未保存（dirty）なら AI_WINDOW を拒否。
        assert!(ws.set_buffer(file, "# 第1章\n\n## 導入 #s010\n灯「未保存」 ^aa01\n"));
        assert!(
            refuse_stale_ai_window_story_write(
                AI_WINDOW,
                &ws,
                file,
                Some(&disk_now),
                Some(&disk_now)
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fingerprints_detect_story_and_non_summary_source_changes_but_ignore_summaries() {
        let dir = make_temp_project("fp");
        fs::write(dir.join("concept.md"), "初版企画書\n").unwrap();
        let ws = Workspace::open(&dir).unwrap();
        let fp1 = compute_project_fingerprint(ws.project());
        let mut modified = ws.project().clone();
        modified.files[0].text.push_str("追記\n");
        assert_ne!(fp1, compute_project_fingerprint(&modified));

        let mut src1 = ai::read_sources(&dir);
        let sfp1 = compute_non_summary_sources_fingerprint(&src1);
        src1.summaries.scenes.insert(
            "s010".to_owned(),
            ai::CachedSummary {
                hash: "abc".to_owned(),
                summary: "要約".to_owned(),
            },
        );
        // 要約キャッシュの変更は non_summary_sources_fingerprint を変えない。
        assert_eq!(sfp1, compute_non_summary_sources_fingerprint(&src1));
        src1.concept = Some("更新企画書\n".to_owned());
        // concept.md の変更は確実に検知する。
        assert_ne!(sfp1, compute_non_summary_sources_fingerprint(&src1));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_all_prepared_and_production_undo_tokens_lifecycle() {
        let state = AppState::default();
        let dir = make_temp_project("undo-tokens");
        let change = scn_core::workspace::FileChange {
            path: "i18n/en.yaml".to_owned(),
            before: None,
            after: Some("aa01: Hello\n".to_owned()),
        };
        let token = register_production_undo(&state, 42, dir.clone(), change, Vec::new()).unwrap();
        assert!(token.starts_with("undo-prod-"));
        assert!(
            state
                .production_undo_tokens
                .lock()
                .unwrap()
                .contains_key(&token)
        );

        // clear_all_prepared は計画キャッシュを消すが、同一セッション内の実制作 Undo トークンは壊さない。
        clear_all_prepared(&state);
        assert!(state.batch_plans.lock().unwrap().is_empty());
        assert!(state.translate_batch_plans.lock().unwrap().is_empty());
        assert!(state.compare_snapshots.lock().unwrap().is_empty());
        assert!(
            state
                .production_undo_tokens
                .lock()
                .unwrap()
                .contains_key(&token)
        );

        // 作品切替時の clear_production_undo_tokens で確実に破棄される。
        clear_production_undo_tokens(&state);
        assert!(state.production_undo_tokens.lock().unwrap().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
