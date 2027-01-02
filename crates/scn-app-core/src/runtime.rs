//! AI 実行取消・設定ファイル書込直列化・別ウィンドウ連携コンテキスト管理（Slice C）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;

#[derive(Default)]
struct AiCancelState {
    running: Vec<(String, u64, Arc<AtomicBool>)>,
    early: Vec<(String, u64)>,
}

/// 実行取消・端末 AI 設定ロック・ウィンドウ連携キャッシュを一元管理する。
#[derive(Default)]
pub(crate) struct RuntimeControl {
    ai_cancel: Mutex<AiCancelState>,
    ai_settings_lock: Mutex<()>,
    ai_context: Mutex<Option<Value>>,
    preview_request: Mutex<Option<Value>>,
}

impl RuntimeControl {
    fn lock_cancel(&self) -> Result<MutexGuard<'_, AiCancelState>, String> {
        self.ai_cancel
            .lock()
            .map_err(|_| "状態を読めません".to_owned())
    }

    /// 進行中の AI 実行を登録し、取消フラグと RAII リースを返す。
    /// 登録前に同一 `(owner, run)` の取消が届いていた場合は初期値 `true` のフラグを返す。
    pub(crate) fn register_ai_run(
        self: &Arc<Self>,
        owner: &str,
        run: u64,
    ) -> Result<(Arc<AtomicBool>, AiRunLease), String> {
        let flag = Arc::new(AtomicBool::new(false));
        let mut slot = self.lock_cancel()?;
        if slot.running.iter().any(|(o, r, _)| o == owner && *r == run) {
            return Err(format!(
                "同じ実行番号（{run}）がすでに実行中です（やり直してください）"
            ));
        }
        if let Some(pos) = slot.early.iter().position(|(o, r)| o == owner && *r == run) {
            slot.early.remove(pos);
            flag.store(true, Ordering::Relaxed);
        }
        slot.running
            .push((owner.to_owned(), run, Arc::clone(&flag)));
        Ok((
            flag,
            AiRunLease {
                control: Arc::clone(self),
                owner: owner.to_owned(),
                run,
            },
        ))
    }

    /// 指定 `(owner, run)` の実行を取り消す（まだ開始していなければ `early` に最大 16 件記録）。
    pub(crate) fn cancel_ai_run(&self, owner: &str, run: u64) -> Result<(), String> {
        let mut slot = self.lock_cancel()?;
        let mut found = false;
        for (o, r, flag) in &slot.running {
            if o == owner && *r == run {
                flag.store(true, Ordering::Relaxed);
                found = true;
            }
        }
        if !found && !slot.early.iter().any(|(o, r)| o == owner && *r == run) {
            if slot.early.len() >= 16 {
                slot.early.remove(0);
            }
            slot.early.push((owner.to_owned(), run));
        }
        Ok(())
    }

    /// 指定ウィンドウが開始した進行中 AI 実行をすべて取り消す。
    pub(crate) fn cancel_runs_for_window(&self, owner: &str) {
        if let Ok(mut slot) = self.ai_cancel.lock() {
            for (o, _, flag) in &slot.running {
                if o == owner {
                    flag.store(true, Ordering::Relaxed);
                }
            }
            slot.early.retain(|(o, _)| o != owner);
        }
    }

    /// 全ウィンドウ（任意ラベル含む）の進行中 AI 実行をすべて取り消し、早期取消キューも掃引する（作品切替時）。
    pub(crate) fn cancel_all_runs(&self) {
        if let Ok(mut slot) = self.ai_cancel.lock() {
            for (_, _, flag) in &slot.running {
                flag.store(true, Ordering::Relaxed);
            }
            slot.early.clear();
        }
    }

    /// 端末の AI 設定（`ai.toml`）読み書きを直列化する。
    pub(crate) fn with_ai_settings_lock<R>(
        &self,
        f: impl FnOnce() -> Result<R, String>,
    ) -> Result<R, String> {
        let _guard = self
            .ai_settings_lock
            .lock()
            .map_err(|_| "状態を読めません".to_owned())?;
        f()
    }

    pub(crate) fn read_ai_context(&self) -> Result<Option<Value>, String> {
        let guard = self
            .ai_context
            .lock()
            .map_err(|_| "状態を読めません".to_owned())?;
        Ok(guard.clone())
    }

    pub(crate) fn set_ai_context(&self, ctx: Option<Value>) -> Result<(), String> {
        let mut guard = self
            .ai_context
            .lock()
            .map_err(|_| "状態を読めません".to_owned())?;
        *guard = ctx;
        Ok(())
    }

    pub(crate) fn clear_ai_context(&self) {
        if let Ok(mut guard) = self.ai_context.lock() {
            *guard = None;
        }
    }

    pub(crate) fn set_preview_request(&self, req: Option<Value>) -> Result<(), String> {
        let mut guard = self
            .preview_request
            .lock()
            .map_err(|_| "状態を読めません".to_owned())?;
        *guard = req;
        Ok(())
    }

    pub(crate) fn take_preview_request(&self) -> Result<Option<Value>, String> {
        let mut guard = self
            .preview_request
            .lock()
            .map_err(|_| "状態を読めません".to_owned())?;
        Ok(guard.take())
    }

    pub(crate) fn clear_preview_request(&self) {
        if let Ok(mut guard) = self.preview_request.lock() {
            *guard = None;
        }
    }
}

/// 進行中の AI 実行登録の RAII リース（`'static + Send`）。Drop で自動解除。
pub struct AiRunLease {
    control: Arc<RuntimeControl>,
    owner: String,
    run: u64,
}

impl Drop for AiRunLease {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.control.ai_cancel.lock() {
            slot.running
                .retain(|(o, r, _)| !(o == &self.owner && *r == self.run));
        }
    }
}
