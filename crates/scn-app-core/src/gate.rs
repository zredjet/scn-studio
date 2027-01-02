//! 実行排他ゲート（Slice A：`auto` と `batch` の単一ロック統合・RAII リース）。
//!
//! 従来は `AppState.auto` と `AppState.batch` の 2 個の `Mutex` を手書きのロック順規約で
//! 守っていたが、単一プライベート `Mutex<ExecutionGateState>` にまとめることでデッドロックを構造的に不可能にする。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;

use crate::core::EditScope;

/// 走っている自律の実行の書き込み先。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoTarget {
    pub root: PathBuf,
    pub file: String,
    /// Git のブランチで書いている（作業ツリーが AI のブランチなので、本文を保存しない）。
    pub branch: bool,
    /// 企画と設定の段階がある（企画書と設定DBも書くので、人の書き換えを止める。T4-6）。
    pub settings: bool,
}

/// 走っている一括バッチ処理の種別（点検／多言語翻訳。T6-11、D105）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BatchKind {
    Inspect,
    Translate { lang: String },
}

impl BatchKind {
    pub fn label(&self) -> String {
        match self {
            Self::Inspect => "一括バッチ点検".to_owned(),
            Self::Translate { lang } => format!("一括翻訳（{lang}）"),
        }
    }
}

/// 走っている一括バッチ処理の占有情報（T6-10・T6-11、D104・D105）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchRunning {
    pub kind: BatchKind,
    pub root: PathBuf,
    pub batch_id: String,
    pub owner: String,
    pub run: u64,
}

/// 作品ルートパスを比較用に正規化する（存在パスは `canonicalize`、未存在パスはそのまま）。
/// シンボリックリンクや相対表記の違いによる排他すり抜けを防ぐ。
pub(crate) fn normalize_root(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Default)]
struct ExecutionGateState {
    auto: Option<AutoTarget>,
    batch: Option<BatchRunning>,
}

/// 自律実行と一括バッチの排他を一元管理するプライベートゲート。
#[derive(Default)]
pub(crate) struct ExecutionGate {
    inner: Mutex<ExecutionGateState>,
}

impl ExecutionGate {
    fn lock(&self) -> Result<MutexGuard<'_, ExecutionGateState>, String> {
        self.inner.lock().map_err(|_| "状態を読めません".to_owned())
    }

    fn check_story_with_guard(
        guard: &ExecutionGateState,
        norm_root: &Path,
        file: Option<&str>,
    ) -> Result<(), String> {
        let Some(target) = guard.auto.as_ref().filter(|t| t.root == norm_root) else {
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

    fn check_settings_with_guard(
        guard: &ExecutionGateState,
        norm_root: &Path,
        path: Option<&str>,
    ) -> Result<(), String> {
        if path.is_some_and(|p| {
            scn_lang::ideas::is_idea_path(p) || !scn_lang::provenance::is_field_file(p)
        }) {
            return Ok(());
        }
        if guard
            .auto
            .as_ref()
            .is_some_and(|t| t.root == norm_root && t.settings)
        {
            return Err(
                "自律で実行しています（企画書と設定DBにも書いています）。終わってから書き換えます"
                    .to_owned(),
            );
        }
        Ok(())
    }

    fn check_notes_with_guard(guard: &ExecutionGateState, norm_root: &Path) -> Result<(), String> {
        if guard
            .auto
            .as_ref()
            .is_some_and(|t| t.root == norm_root && t.branch)
        {
            return Err(
                "自律で実行しています（Git のブランチに書いています）。終わってから保存します"
                    .to_owned(),
            );
        }
        Ok(())
    }

    pub(crate) fn check_edit_scope(&self, root: &Path, scope: &EditScope) -> Result<(), String> {
        #[cfg(test)]
        if crate::dst_fault_gate::is_active(
            crate::dst_fault_gate::InjectedFault::AllowWriteDuringAuto,
        ) {
            return Ok(());
        }
        if matches!(scope, EditScope::BufferOnly | EditScope::System) {
            return Ok(());
        }
        let norm_root = normalize_root(root);
        let guard = self.lock()?;
        match scope {
            EditScope::Story { file } => {
                Self::check_story_with_guard(&guard, &norm_root, file.as_deref())
            }
            EditScope::StoryFiles(files) => {
                for f in files {
                    Self::check_story_with_guard(&guard, &norm_root, Some(f.as_str()))?;
                }
                Ok(())
            }
            EditScope::AllStory => Self::check_story_with_guard(&guard, &norm_root, None),
            EditScope::Settings { path } => {
                Self::check_settings_with_guard(&guard, &norm_root, path.as_deref())
            }
            EditScope::SettingsFiles(paths) => {
                for p in paths {
                    Self::check_settings_with_guard(&guard, &norm_root, Some(p.as_str()))?;
                }
                Ok(())
            }
            EditScope::SettingsAndStory {
                settings_path,
                story_file,
            } => {
                Self::check_settings_with_guard(&guard, &norm_root, settings_path.as_deref())?;
                Self::check_story_with_guard(&guard, &norm_root, Some(story_file.as_str()))
            }
            EditScope::Notes => Self::check_notes_with_guard(&guard, &norm_root),
            EditScope::BufferOnly | EditScope::System => Ok(()),
        }
    }

    pub(crate) fn refuse_during_auto(&self, root: &Path, file: Option<&str>) -> Result<(), String> {
        let norm_root = normalize_root(root);
        let guard = self.lock()?;
        Self::check_story_with_guard(&guard, &norm_root, file)
    }

    pub(crate) fn refuse_settings_during_auto(
        &self,
        root: &Path,
        path: Option<&str>,
    ) -> Result<(), String> {
        let norm_root = normalize_root(root);
        let guard = self.lock()?;
        Self::check_settings_with_guard(&guard, &norm_root, path)
    }

    pub(crate) fn refuse_notes_during_branch_auto(&self, root: &Path) -> Result<(), String> {
        let norm_root = normalize_root(root);
        let guard = self.lock()?;
        Self::check_notes_with_guard(&guard, &norm_root)
    }

    pub(crate) fn refuse_during_batch(&self, root: &Path) -> Result<(), String> {
        let norm_root = normalize_root(root);
        let guard = self.lock()?;
        if let Some(active) = guard.batch.as_ref().filter(|b| b.root == norm_root) {
            return Err(format!(
                "{}が実行中です。終わってから操作します",
                active.kind.label()
            ));
        }
        Ok(())
    }

    pub(crate) fn acquire_auto(
        self: &Arc<Self>,
        session_id: u64,
        mut target: AutoTarget,
    ) -> Result<AutoLease, String> {
        target.root = normalize_root(&target.root);
        let mut guard = self.lock()?;
        if let Some(active) = guard.batch.as_ref().filter(|b| b.root == target.root) {
            return Err(format!(
                "{}が実行中です。終わってから操作します",
                active.kind.label()
            ));
        }
        if guard.auto.is_some() {
            return Err("自律の実行がすでに動いています".to_owned());
        }
        let root = target.root.clone();
        guard.auto = Some(target);
        Ok(AutoLease {
            gate: Arc::clone(self),
            session_id,
            root,
        })
    }

    pub(crate) fn acquire_batch(
        self: &Arc<Self>,
        mut running: BatchRunning,
    ) -> Result<BatchLease, String> {
        running.root = normalize_root(&running.root);
        let mut guard = self.lock()?;
        #[cfg(test)]
        let skip_auto_excl = crate::dst_fault_gate::is_active(
            crate::dst_fault_gate::InjectedFault::AllowConcurrentAutoAndBatch,
        );
        #[cfg(not(test))]
        let skip_auto_excl = false;
        if !skip_auto_excl && guard.auto.as_ref().is_some_and(|t| t.root == running.root) {
            return Err("自律の実行が進行中です。終わってから一括点検を実行します".to_owned());
        }
        if let Some(active) = guard.batch.as_ref() {
            return Err(format!(
                "別の{}が実行中です（メインウィンドウ・別ウィンドウを含め同時に 1 件のみ実行できます）",
                active.kind.label()
            ));
        }
        guard.batch = Some(running);
        Ok(BatchLease {
            gate: Arc::clone(self),
        })
    }

    pub(crate) fn active_batch(&self) -> Result<Option<BatchRunning>, String> {
        Ok(self.lock()?.batch.clone())
    }

    pub(crate) fn active_auto(&self) -> Result<Option<AutoTarget>, String> {
        Ok(self.lock()?.auto.clone())
    }
}

/// 走っている自律実行の RAII リース（`'static + Send`）。Drop で確実に解放する。
pub struct AutoLease {
    gate: Arc<ExecutionGate>,
    session_id: u64,
    root: PathBuf,
}

impl AutoLease {
    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn gate(&self) -> &Arc<ExecutionGate> {
        &self.gate
    }
}

impl Drop for AutoLease {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.gate.inner.lock() {
            guard.auto = None;
        }
    }
}

/// 走っている一括バッチ処理の RAII リース（`'static + Send`）。Drop で確実に解放する。
pub struct BatchLease {
    gate: Arc<ExecutionGate>,
}

impl Drop for BatchLease {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.gate.inner.lock() {
            guard.batch = None;
        }
    }
}
