//! 準備済みプラン・比較スナップショット・実制作 1 手 Undo トークン保管庫（Slice B）。
//!
//! 既存の不変条件を厳密に維持する：
//! - 準備プラン／比較スナップショット 3 種は各上限 8 件（最古 eviction）。`clear_all_prepared` で全消去。
//! - 実制作 Undo トークンは上限 16 件（最古 eviction）。AI 設定変更時の `clear_all_prepared` では保持し、
//!   作品切替時の `clear_production_undo_tokens`（または `switch_workspace`）でのみ破棄する。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use scn_ai as ai;
use scn_lang::Project;
use scn_workspace::workspace::{FileChange, PriorFieldProvenance};

/// 準備済みバッチ計画・翻訳バッチ計画・比較スナップショットの各保持上限。
pub const MAX_PREPARED_ITEMS: usize = 8;
/// 実制作 AI 採用（翻訳・演技メモ）の 1 手 Undo トークン保持上限（D105）。
pub const MAX_UNDO_TOKENS: usize = 16;

/// `ai_batch_plan` で凍結した実行計画（`ai_batch_run` で 1 回消費する）。
pub struct PreparedBatchPlan {
    pub created_seq: u64,
    pub session_id: u64,
    pub root: PathBuf,
    pub owner: String,
    pub project: Project,
    pub sources: ai::ContextSources,
    pub workspace_fingerprint: String,
    pub non_summary_sources_fingerprint: String,
    pub plan: ai::BatchPlan,
    pub existing_checkpoint: Option<ai::BatchCheckpoint>,
}

/// `ai_translate_batch_plan` で凍結した一括翻訳計画（`ai_translate_batch_run` で 1 回消費する）。
pub struct PreparedTranslateBatchPlan {
    pub created_seq: u64,
    pub session_id: u64,
    pub root: PathBuf,
    pub owner: String,
    pub lang: String,
    pub instructions: Option<String>,
    pub project: Project,
    pub sources: ai::ContextSources,
    pub base_task: ai::AiTask,
    pub conn: ai::Connection,
    pub role: Option<ai::ModelRole>,
    pub workspace_fingerprint: String,
    pub non_summary_sources_fingerprint: String,
    pub i18n_fingerprint: String,
    pub plan: ai::TranslateBatchPlan,
    pub existing_checkpoint: Option<ai::TranslateBatchCheckpoint>,
}

/// `ai_compare_prepare` で凍結した 1 スロット分の解決済みターゲット情報。
pub struct PreparedCompareSlot {
    pub target: ai::RunTargetOverride,
    pub task: ai::AiTask,
    pub connection: Result<(ai::Connection, Option<ai::ModelRole>), String>,
    pub digest: Option<String>,
    pub consumed: bool,
}

/// `ai_compare_prepare` で凍結した比較スナップショット。
pub struct PreparedCompareSnapshot {
    pub created_seq: u64,
    pub group_id: String,
    pub session_id: u64,
    pub root: PathBuf,
    pub owner: String,
    pub scene: Option<String>,
    pub project: Project,
    pub sources: ai::ContextSources,
    pub slots: Vec<PreparedCompareSlot>,
}

/// 実制作 AI 採用の 1 手 Undo 保管データ（セッション・作品フォルダ・元の出自をバックエンドで保持）。
#[derive(Clone)]
pub struct StoredProductionUndo {
    pub created_seq: u64,
    pub session_id: u64,
    pub root: PathBuf,
    pub change: FileChange,
    pub prior_provenance: Vec<PriorFieldProvenance>,
}

pub fn next_prepared_seq() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

#[derive(Default)]
struct PreparedStoreState {
    batch_plans: HashMap<String, PreparedBatchPlan>,
    translate_batch_plans: HashMap<String, PreparedTranslateBatchPlan>,
    compare_snapshots: HashMap<String, PreparedCompareSnapshot>,
    production_undo_tokens: HashMap<String, StoredProductionUndo>,
}

fn evict_oldest<V>(map: &mut HashMap<String, V>, max_len: usize, seq_of: impl Fn(&V) -> u64) {
    while map.len() >= max_len {
        if let Some(oldest) = map
            .iter()
            .min_by_key(|(_, entry)| seq_of(entry))
            .map(|(k, _)| k.clone())
        {
            map.remove(&oldest);
        } else {
            break;
        }
    }
}

/// 準備済み計画・比較スナップショット・実制作 Undo トークンのプライベート保管庫。
#[derive(Default)]
pub(crate) struct PreparedStore {
    inner: Mutex<PreparedStoreState>,
}

impl PreparedStore {
    fn lock(&self) -> Result<MutexGuard<'_, PreparedStoreState>, String> {
        self.inner.lock().map_err(|_| "状態を読めません".to_owned())
    }

    pub(crate) fn insert_batch_plan(
        &self,
        id: String,
        plan: PreparedBatchPlan,
    ) -> Result<(), String> {
        let mut guard = self.lock()?;
        if !guard.batch_plans.contains_key(&id) {
            evict_oldest(&mut guard.batch_plans, MAX_PREPARED_ITEMS, |p| {
                p.created_seq
            });
        }
        guard.batch_plans.insert(id, plan);
        Ok(())
    }

    pub(crate) fn peek_batch_plan<R>(
        &self,
        id: &str,
        f: impl FnOnce(&PreparedBatchPlan) -> Result<R, String>,
    ) -> Result<R, String> {
        let guard = self.lock()?;
        let Some(plan) = guard.batch_plans.get(id) else {
            return Err(
                "一括点検の計画が見つからないか実行済みです（もう一度開始してください）".to_owned(),
            );
        };
        f(plan)
    }

    pub(crate) fn take_batch_plan_if<F>(
        &self,
        id: &str,
        validate: F,
    ) -> Result<PreparedBatchPlan, String>
    where
        F: FnOnce(&PreparedBatchPlan) -> Result<(), String>,
    {
        let mut guard = self.lock()?;
        let Some(plan) = guard.batch_plans.get(id) else {
            return Err(
                "一括点検の実行計画が見つからないか期限切れです（もう一度「計画を作成」からやり直してください）"
                    .to_owned(),
            );
        };
        validate(plan)?;
        guard
            .batch_plans
            .remove(id)
            .ok_or_else(|| "一括点検の実行計画を取得できませんでした".to_owned())
    }

    pub(crate) fn insert_translate_batch_plan(
        &self,
        id: String,
        plan: PreparedTranslateBatchPlan,
    ) -> Result<(), String> {
        let mut guard = self.lock()?;
        if !guard.translate_batch_plans.contains_key(&id) {
            evict_oldest(&mut guard.translate_batch_plans, MAX_PREPARED_ITEMS, |p| {
                p.created_seq
            });
        }
        guard.translate_batch_plans.insert(id, plan);
        Ok(())
    }

    pub(crate) fn peek_translate_batch_plan<R>(
        &self,
        id: &str,
        f: impl FnOnce(&PreparedTranslateBatchPlan) -> Result<R, String>,
    ) -> Result<R, String> {
        let guard = self.lock()?;
        let Some(plan) = guard.translate_batch_plans.get(id) else {
            return Err(
                "一括翻訳の計画が見つからないか実行済みです（もう一度計画してください）".to_owned(),
            );
        };
        f(plan)
    }

    pub(crate) fn take_translate_batch_plan_if<F>(
        &self,
        id: &str,
        validate: F,
    ) -> Result<PreparedTranslateBatchPlan, String>
    where
        F: FnOnce(&PreparedTranslateBatchPlan) -> Result<(), String>,
    {
        let mut guard = self.lock()?;
        let Some(plan) = guard.translate_batch_plans.get(id) else {
            return Err(
                "一括翻訳の実行計画が見つからないか期限切れです（もう一度「計画を作成」からやり直してください）"
                    .to_owned(),
            );
        };
        validate(plan)?;
        guard
            .translate_batch_plans
            .remove(id)
            .ok_or_else(|| "一括翻訳の実行計画を取得できませんでした".to_owned())
    }

    pub(crate) fn insert_compare_snapshot(
        &self,
        id: String,
        snap: PreparedCompareSnapshot,
    ) -> Result<(), String> {
        let mut guard = self.lock()?;
        if !guard.compare_snapshots.contains_key(&id) {
            evict_oldest(&mut guard.compare_snapshots, MAX_PREPARED_ITEMS, |s| {
                s.created_seq
            });
        }
        guard.compare_snapshots.insert(id, snap);
        Ok(())
    }

    pub(crate) fn peek_compare_snapshot<R>(
        &self,
        id: &str,
        f: impl FnOnce(&PreparedCompareSnapshot) -> Result<R, String>,
    ) -> Result<R, String> {
        let guard = self.lock()?;
        let Some(snap) = guard.compare_snapshots.get(id) else {
            return Err(
                "並列比較のスナップショットが見つからないか期限切れです（もう一度「比較を開始」からやり直してください）"
                    .to_owned(),
            );
        };
        f(snap)
    }

    pub(crate) fn with_compare_snapshot_mut<R>(
        &self,
        id: &str,
        f: impl FnOnce(&mut PreparedCompareSnapshot) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut guard = self.lock()?;
        let Some(snap) = guard.compare_snapshots.get_mut(id) else {
            return Err(
                "並列比較のスナップショットが見つからないか期限切れです（もう一度「比較を開始」からやり直してください）"
                    .to_owned(),
            );
        };
        let res = f(snap)?;
        if snap.slots.iter().all(|s| s.consumed) {
            guard.compare_snapshots.remove(id);
        }
        Ok(res)
    }

    pub(crate) fn register_production_undo(
        &self,
        session_id: u64,
        root: PathBuf,
        change: FileChange,
        prior_provenance: Vec<PriorFieldProvenance>,
    ) -> Result<String, String> {
        let seq = next_prepared_seq();
        let token = format!("undo-prod-{seq}");
        let mut guard = self.lock()?;
        evict_oldest(&mut guard.production_undo_tokens, MAX_UNDO_TOKENS, |e| {
            e.created_seq
        });
        guard.production_undo_tokens.insert(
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

    pub(crate) fn take_production_undo_if<F>(
        &self,
        token: &str,
        validate: F,
    ) -> Result<StoredProductionUndo, String>
    where
        F: FnOnce(&StoredProductionUndo) -> Result<(), String>,
    {
        let mut guard = self.lock()?;
        let Some(entry) = guard.production_undo_tokens.get(token) else {
            return Err(
                "取り消し用の記録が見つかりません（既に取り消されたか、作品を切り替えた可能性があります）"
                    .to_owned(),
            );
        };
        validate(entry)?;
        #[cfg(test)]
        if crate::dst_fault_gate::is_active(
            crate::dst_fault_gate::InjectedFault::AllowDoubleConsumeUndoToken,
        ) {
            return Ok(entry.clone());
        }
        guard
            .production_undo_tokens
            .remove(token)
            .ok_or_else(|| "取り消し用の記録を取得できませんでした".to_owned())
    }

    pub(crate) fn restore_production_undo(&self, token: String, entry: StoredProductionUndo) {
        if let Ok(mut guard) = self.inner.lock() {
            if !guard.production_undo_tokens.contains_key(&token) {
                evict_oldest(&mut guard.production_undo_tokens, MAX_UNDO_TOKENS, |e| {
                    e.created_seq
                });
            }
            guard.production_undo_tokens.insert(token, entry);
        }
    }

    /// 作品切替時に 4 種の保管マップすべてを単一ロック下で原子的にクリアする。
    pub(crate) fn clear_all_for_workspace_switch(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            #[cfg(test)]
            let keep_plans = crate::dst_fault_gate::is_active(
                crate::dst_fault_gate::InjectedFault::KeepPreparedPlansAcrossSwitch,
            );
            #[cfg(not(test))]
            let keep_plans = false;
            if !keep_plans {
                guard.batch_plans.clear();
            }
            guard.translate_batch_plans.clear();
            guard.compare_snapshots.clear();
            guard.production_undo_tokens.clear();
        }
    }

    pub(crate) fn clear_batch_plans_for_root(&self, root: &Path) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.batch_plans.retain(|_, p| p.root != root);
        }
    }

    pub(crate) fn clear_translate_batch_plans_for_root_lang(&self, root: &Path, lang: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            guard
                .translate_batch_plans
                .retain(|_, p| !(p.root == root && p.lang == lang));
        }
    }

    pub(crate) fn clear_prepared_for_window(&self, owner: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.batch_plans.retain(|_, p| p.owner != owner);
            guard.translate_batch_plans.retain(|_, p| p.owner != owner);
            guard.compare_snapshots.retain(|_, s| s.owner != owner);
        }
    }

    /// 全ウィンドウの凍結プラン・比較スナップショットを消去する（`production_undo_tokens` は保持する）。
    pub(crate) fn clear_all_prepared(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.batch_plans.clear();
            guard.translate_batch_plans.clear();
            guard.compare_snapshots.clear();
        }
    }

    /// 作品切替時に旧セッションの実制作 Undo トークンをすべて破棄する。
    pub(crate) fn clear_production_undo_tokens(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.production_undo_tokens.clear();
        }
    }

    pub fn has_production_undo_token(&self, token: &str) -> bool {
        self.inner
            .lock()
            .is_ok_and(|g| g.production_undo_tokens.contains_key(token))
    }

    pub fn prepared_plan_counts(&self) -> (usize, usize, usize) {
        self.inner.lock().map_or((0, 0, 0), |g| {
            (
                g.batch_plans.len(),
                g.translate_batch_plans.len(),
                g.compare_snapshots.len(),
            )
        })
    }
}
