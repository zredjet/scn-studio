//! Tauri 非依存・ヘッドレス越境検証ハーネス（T8-08 / D107）。
//!
//! 本物の `scn_app_core::AppCore`・`Workspace`・`LineIdGenerator`・二層単調リビジョン CAS/Undo を
//! 標準入出力（JSON-lines）経由で駆動する。`app/test-dst/cross-runtime.test.ts` が本バイナリを起動し、
//! 本物の Rust コアと本物の TS 状態遷移（Win A / Win B・IME 保留・版飛び再同期）を仮想 IPC で結合検証する。

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::string_slice
)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use scn_ai as ai;
use scn_app_core::{
    AppCore, AutoLease, AutoTarget, BatchKind, BatchLease, BatchRunning, EditOutcome, EditRequest,
    EditScope, LongReadRequest, LongTicket, PreparedBatchPlan, PreparedCompareSlot,
    PreparedCompareSnapshot, RevisionGuard, next_prepared_seq, refuse_stale_ai_window_story_write,
};
use scn_lang::comments::CommentAdoptMode;
use scn_lang::i18n::collect_project_lines;
use scn_workspace::workspace::{CommentAdoptItem, FileChange, SaveOutcome, Workspace};
use serde::Deserialize;
use serde_json::{Value, json};

const DEFAULT_PROJECT_A_CH1: &str = "# 第一章\n\n## 開始 #opening\n最初の人間行。 ^hu01\n未採番の行。\n\n## 下書き場面 #stub1\n---\nsummary: テスト下書き\nstatus: stub\n---\n";
const DEFAULT_PROJECT_A_CH2: &str = "# 第二章\n\n## 次章 #next\n次章の人間行。 ^hu02\n";
const DEFAULT_PROJECT_B_CH1: &str = "# 作品B\n\n## 開始 #opening\n作品Bの人間行。 ^hb01\n";

struct HarnessDirs {
    base: PathBuf,
    owned: bool,
    root_a: PathBuf,
    root_b: PathBuf,
}

impl HarnessDirs {
    fn create() -> Result<Self, String> {
        let (base, owned) = match std::env::var("SCN_DST_TEMP_DIR") {
            Ok(dir) if !dir.trim().is_empty() => (PathBuf::from(dir), false),
            _ => {
                static SEQ: AtomicU64 = AtomicU64::new(1);
                let id = SEQ.fetch_add(1, Ordering::Relaxed);
                let dir = std::env::temp_dir()
                    .join(format!("scn-dst-harness-{}-{id}", std::process::id()));
                (dir, true)
            }
        };
        let root_a = base.join("project_a");
        let root_b = base.join("project_b");
        if owned {
            let _ = fs::remove_dir_all(&base);
        }
        let dirs = Self {
            base,
            owned,
            root_a,
            root_b,
        };
        dirs.reset_project("a")?;
        dirs.reset_project("b")?;
        Ok(dirs)
    }

    fn reset_project(&self, project: &str) -> Result<(), String> {
        let is_b = project.eq_ignore_ascii_case("b");
        let root = if is_b { &self.root_b } else { &self.root_a };
        let _ = fs::remove_dir_all(root);
        fs::create_dir_all(root.join("story")).map_err(|e| e.to_string())?;
        if is_b {
            fs::write(
                root.join("project.toml"),
                "format_version = 0\ntitle = \"作品B\"\nstart_scene = \"opening\"\n",
            )
            .map_err(|e| e.to_string())?;
            fs::write(root.join("story/01_intro.scn"), DEFAULT_PROJECT_B_CH1)
                .map_err(|e| e.to_string())?;
        } else {
            fs::write(
                root.join("project.toml"),
                "format_version = 0\ntitle = \"作品A\"\nstart_scene = \"opening\"\n",
            )
            .map_err(|e| e.to_string())?;
            fs::write(root.join("story/01_intro.scn"), DEFAULT_PROJECT_A_CH1)
                .map_err(|e| e.to_string())?;
            fs::write(root.join("story/02_next.scn"), DEFAULT_PROJECT_A_CH2)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn root_for(&self, project: &str) -> Result<&Path, String> {
        match project {
            "a" | "A" => Ok(&self.root_a),
            "b" | "B" => Ok(&self.root_b),
            other => Err(format!("未知のプロジェクト指定です：{other}（a または b）")),
        }
    }
}

impl Drop for HarnessDirs {
    fn drop(&mut self) {
        if self.owned {
            let _ = fs::remove_dir_all(&self.base);
        }
    }
}

#[derive(Deserialize)]
struct RequestEnvelope {
    #[serde(default)]
    id: Option<Value>,
    action: String,
    #[serde(default)]
    params: Value,
}

struct Harness {
    dirs: HarnessDirs,
    core: AppCore,
    seq: u64,
    tickets: BTreeMap<String, LongTicket>,
    auto_leases: BTreeMap<String, AutoLease>,
    batch_leases: BTreeMap<String, BatchLease>,
}

impl Harness {
    fn new() -> Result<Self, String> {
        Ok(Self {
            dirs: HarnessDirs::create()?,
            core: AppCore::new(),
            seq: 0,
            tickets: BTreeMap::new(),
            auto_leases: BTreeMap::new(),
            batch_leases: BTreeMap::new(),
        })
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.seq += 1;
        format!("{prefix}{}", self.seq)
    }

    fn handle(&mut self, action: &str, params: Value) -> Result<Value, String> {
        match action {
            "list_actions" => Ok(Self::action_schema()),
            "open_project" => self.open_project(params),
            "snapshot" => self.snapshot(),
            "parse_buffer" => self.parse_buffer(params),
            "save_file" => self.save_file(params),
            "external_disk_write" => self.external_disk_write(params),
            "reload_file" => self.reload_file(params),
            "keep_mine" => self.keep_mine(params),
            "restore_files" => self.restore_files(params),
            "begin_long_read" => self.begin_long_read(params),
            "commit_with_ticket" => self.commit_with_ticket(params),
            "ai_window_write_draft" => self.ai_window_write_draft(params),
            "acquire_auto" => self.acquire_auto(params),
            "edit_under_auto" => self.edit_under_auto(params),
            "release_auto" => self.release_auto(params),
            "acquire_batch" => self.acquire_batch(params),
            "release_batch" => self.release_batch(params),
            "create_plan" => self.create_plan(params),
            "consume_plan" => self.consume_plan(params),
            "register_production_undo" => self.register_production_undo(params),
            "run_production_undo" => self.run_production_undo(params),
            "check_invariants" => self.check_invariants(),
            other => Err(format!("未知のアクションです：{other}")),
        }
    }

    fn action_schema() -> Value {
        json!({
            "version": 1,
            "actions": [
                { "name": "list_actions", "requires_session": false, "mutates": "none" },
                { "name": "open_project", "requires_session": false, "mutates": "session" },
                { "name": "snapshot", "requires_session": false, "mutates": "none" },
                { "name": "parse_buffer", "requires_session": false, "mutates": "buffer" },
                { "name": "save_file", "requires_session": false, "mutates": "both" },
                { "name": "external_disk_write", "requires_session": false, "mutates": "disk" },
                { "name": "reload_file", "requires_session": false, "mutates": "both" },
                { "name": "keep_mine", "requires_session": false, "mutates": "buffer" },
                { "name": "restore_files", "requires_session": false, "mutates": "both" },
                { "name": "begin_long_read", "requires_session": true, "mutates": "none" },
                { "name": "commit_with_ticket", "requires_session": true, "mutates": "disk" },
                { "name": "ai_window_write_draft", "requires_session": false, "mutates": "both" },
                { "name": "acquire_auto", "requires_session": true, "mutates": "gate" },
                { "name": "edit_under_auto", "requires_session": false, "mutates": "both" },
                { "name": "release_auto", "requires_session": false, "mutates": "gate" },
                { "name": "acquire_batch", "requires_session": false, "mutates": "gate" },
                { "name": "release_batch", "requires_session": false, "mutates": "gate" },
                { "name": "create_plan", "requires_session": true, "mutates": "prepared" },
                { "name": "consume_plan", "requires_session": false, "mutates": "prepared" },
                { "name": "register_production_undo", "requires_session": true, "mutates": "disk" },
                { "name": "run_production_undo", "requires_session": true, "mutates": "disk" },
                { "name": "check_invariants", "requires_session": false, "mutates": "none" },
            ]
        })
    }

    fn open_project(&mut self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            project: String,
            #[serde(default)]
            initial_text: Option<String>,
            #[serde(default)]
            reset: Option<bool>,
            #[serde(default)]
            reset_leases: Option<bool>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        if p.reset_leases == Some(true) {
            self.auto_leases.clear();
            self.batch_leases.clear();
        }
        if p.reset == Some(true) {
            self.dirs.reset_project(&p.project)?;
        }
        let root = self.dirs.root_for(&p.project)?.to_owned();
        if let Some(text) = p.initial_text {
            fs::write(root.join("story/01_intro.scn"), text).map_err(|e| e.to_string())?;
        }
        let ws = Workspace::open(&root).map_err(|e| e.to_string())?;
        let title = ws
            .project()
            .settings
            .title
            .clone()
            .unwrap_or_else(|| p.project.clone());
        let files: Vec<Value> = ws
            .project()
            .files
            .iter()
            .map(|f| {
                json!({
                    "path": f.path,
                    "text": f.text,
                    "disk": ws.disk_text(&f.path),
                    "dirty": ws.is_dirty(&f.path),
                })
            })
            .collect();
        let sw = self.core.switch_workspace(ws)?;
        Ok(json!({
            "session_id": sw.session_id,
            "disk_revision": sw.disk_revision,
            "buffer_revision": sw.buffer_revision,
            "root": sw.root.display().to_string(),
            "title": title,
            "files": files,
        }))
    }

    fn snapshot(&self) -> Result<Value, String> {
        let opt = self.core.read_session_opt(|slot| {
            let Some((ws, meta)) = slot else {
                return Ok(None);
            };
            let files: Vec<Value> = ws
                .project()
                .files
                .iter()
                .map(|f| {
                    json!({
                        "path": f.path,
                        "text": f.text,
                        "disk": ws.disk_text(&f.path),
                        "dirty": ws.is_dirty(&f.path),
                        "conflict": ws.has_pending_conflict(&f.path),
                    })
                })
                .collect();
            let title = ws.project().settings.title.clone().unwrap_or_default();
            Ok(Some(json!({
                "session_id": meta.session_id,
                "disk_revision": meta.disk_revision,
                "buffer_revision": meta.buffer_revision,
                "root": meta.root.display().to_string(),
                "title": title,
                "files": files,
            })))
        })?;
        let active_auto = self.core.active_auto()?.map(|a| {
            json!({
                "root": a.root.display().to_string(),
                "file": a.file,
                "branch": a.branch,
                "settings": a.settings,
            })
        });
        let active_batch = self.core.active_batch()?.map(|b| {
            json!({
                "root": b.root.display().to_string(),
                "batch_id": b.batch_id,
                "owner": b.owner,
                "kind": b.kind,
            })
        });
        let (bp, tbp, cmp) = self.core.prepared_plan_counts();
        Ok(json!({
            "project": opt,
            "active_auto": active_auto,
            "active_batch": active_batch,
            "prepared_counts": { "batch": bp, "translate_batch": tbp, "compare": cmp },
        }))
    }

    fn parse_buffer(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            file: String,
            text: String,
            #[serde(default)]
            expected_session_id: Option<u64>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let rec = self.core.edit_session(
            EditRequest::optional(p.expected_session_id, EditScope::BufferOnly),
            |ws, _| {
                let changed = ws.text(&p.file) != Some(p.text.as_str());
                if !ws.set_buffer(&p.file, &p.text) {
                    return Err(format!("作品フォルダに無いファイルです：{}", p.file));
                }
                if changed {
                    Ok(EditOutcome::buffer((), vec![p.file.clone()]))
                } else {
                    Ok(EditOutcome::unchanged(()))
                }
            },
        )?;
        Ok(json!({
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
            "buffer_revision": rec.buffer_revision,
            "changed_files": rec.changed_files,
        }))
    }

    fn save_file(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            file: String,
            text: String,
            #[serde(default)]
            disk: Option<String>,
            #[serde(default)]
            expected_session_id: Option<u64>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let rec = self.core.save_story_file(
            p.expected_session_id,
            &p.file,
            &p.text,
            p.disk.as_deref(),
        )?;
        let result = match rec.payload.outcome {
            SaveOutcome::Saved(saved) => {
                let change = FileChange {
                    path: p.file.clone(),
                    before: rec.payload.before_disk,
                    after: Some(saved.text.clone()),
                };
                json!({
                    "kind": "saved",
                    "text": saved.text,
                    "assigned": saved.assigned.len(),
                    "change": change,
                })
            }
            SaveOutcome::Conflict { deleted } => {
                json!({
                    "kind": "conflict",
                    "deleted": deleted,
                })
            }
        };
        Ok(json!({
            "result": result,
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
            "buffer_revision": rec.buffer_revision,
            "changed_files": rec.changed_files,
        }))
    }

    fn external_disk_write(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            project: Option<String>,
            file: String,
            text: Option<String>,
            #[serde(default)]
            notify_session_id: Option<u64>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let root = match p.project.as_deref() {
            Some(proj) => self.dirs.root_for(proj)?.to_owned(),
            None => self
                .core
                .read_session(None, |ws, _| Ok(ws.root().to_owned()))?,
        };
        // パストラバーサル・空パス防止：1 つ以上の正規コンポーネントのみ許可
        let rel = Path::new(&p.file);
        if rel.is_absolute()
            || rel.components().next().is_none()
            || !rel
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err(format!("不正なファイルパスです：{}", p.file));
        }
        let abs = root.join(rel);
        match p.text {
            Some(content) => {
                if let Some(parent) = abs.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                fs::write(&abs, content).map_err(|e| e.to_string())?;
            }
            None => {
                let _ = fs::remove_file(&abs);
            }
        }
        let event = match p.notify_session_id {
            Some(watched_sid) => {
                let batch = self.core.apply_external_changes(watched_sid, &[abs])?;
                match batch {
                    Some(b) => {
                        let title = b.project.settings.title.clone().unwrap_or_default();
                        Some(json!({
                            "session_id": b.session_id,
                            "disk_revision": b.disk_revision,
                            "buffer_revision": b.buffer_revision,
                            "title": title,
                            "changes": b.changes,
                        }))
                    }
                    None => None,
                }
            }
            None => None,
        };
        Ok(json!({ "workspace_changed": event }))
    }

    fn reload_file(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            file: String,
            #[serde(default)]
            expected_session_id: Option<u64>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let rec = self.core.edit_session(
            EditRequest::optional(p.expected_session_id, EditScope::System),
            |ws, _| {
                let text = ws.reload_from_disk(&p.file).map_err(|e| e.to_string())?;
                Ok(EditOutcome::both(text, vec![p.file.clone()]))
            },
        )?;
        Ok(json!({
            "text": rec.payload,
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
            "buffer_revision": rec.buffer_revision,
        }))
    }

    fn keep_mine(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            file: String,
            text: String,
            #[serde(default)]
            base: Option<String>,
            #[serde(default)]
            expected_session_id: Option<u64>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let rec = self.core.edit_session(
            EditRequest::optional(
                p.expected_session_id,
                EditScope::Story {
                    file: Some(p.file.clone()),
                },
            ),
            |ws, _| {
                if let Some(base) = &p.base {
                    ws.remember_base(&p.file, base);
                }
                let disk = ws.keep_mine(&p.file, &p.text).map_err(|e| e.to_string())?;
                Ok(EditOutcome::buffer(disk, vec![p.file.clone()]))
            },
        )?;
        Ok(json!({
            "disk": rec.payload,
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
            "buffer_revision": rec.buffer_revision,
        }))
    }

    fn restore_files(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            changes: Vec<FileChange>,
            #[serde(default)]
            expected_session_id: Option<u64>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let core = &self.core;
        // 本番 `story.rs::restore_files` と同一のファイル別排他チェックを使用
        let rec = core.edit_session(
            EditRequest::optional(p.expected_session_id, EditScope::System),
            |ws, _| {
                for change in &p.changes {
                    if ws.text(&change.path).is_some() {
                        core.refuse_during_auto(ws.root(), Some(&change.path))?;
                    }
                }
                let written = ws.restore_files(&p.changes).map_err(|e| e.to_string())?;
                let paths: Vec<String> = p.changes.iter().map(|c| c.path.clone()).collect();
                if !written.is_empty() {
                    Ok(EditOutcome::both(written, paths))
                } else if paths.is_empty() {
                    Ok(EditOutcome::unchanged(written))
                } else {
                    Ok(EditOutcome::disk(written, paths))
                }
            },
        )?;
        Ok(json!({
            "written": rec.payload,
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
            "buffer_revision": rec.buffer_revision,
            "changed_files": rec.changed_files,
        }))
    }

    fn parse_scope(scope: Option<&str>, file: Option<String>) -> Result<EditScope, String> {
        match scope.unwrap_or("notes") {
            "notes" => Ok(EditScope::Notes),
            "all_story" => Ok(EditScope::AllStory),
            "story" => Ok(EditScope::Story { file }),
            "buffer_only" => Ok(EditScope::BufferOnly),
            "system" => Ok(EditScope::System),
            other => Err(format!("未知のスコープです：{other}")),
        }
    }

    fn begin_long_read(&mut self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            expected_session_id: Option<u64>,
            #[serde(default)]
            required: Option<bool>,
            #[serde(default)]
            scope: Option<String>,
            #[serde(default)]
            file: Option<String>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let mut req = if p.required.unwrap_or(true) {
            LongReadRequest::required(p.expected_session_id)
        } else {
            LongReadRequest::optional(p.expected_session_id)
        };
        if let Some(ref sc) = p.scope {
            req = req.with_scope(Self::parse_scope(Some(sc.as_str()), p.file.clone())?);
        }
        let (ticket, text) = self.core.begin_long_read(req, |ws, _| {
            let f = p.file.as_deref().unwrap_or("story/01_intro.scn");
            Ok(ws.text(f).unwrap_or("").to_owned())
        })?;
        let tid = self.next_id("t");
        let resp = json!({
            "ticket_id": tid,
            "session_id": ticket.session_id,
            "disk_revision": ticket.disk_revision,
            "buffer_revision": ticket.buffer_revision,
            "text": text,
        });
        self.tickets.insert(tid, ticket);
        Ok(resp)
    }

    fn commit_with_ticket(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            ticket_id: String,
            #[serde(default)]
            scope: Option<String>,
            #[serde(default)]
            file: Option<String>,
            #[serde(default)]
            guard: Option<String>,
            #[serde(default)]
            op: Option<String>,
            #[serde(default)]
            line_id: Option<String>,
            #[serde(default)]
            comment_text: Option<String>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let ticket = self
            .tickets
            .get(&p.ticket_id)
            .ok_or_else(|| format!("不明なチケットです：{}", p.ticket_id))?;
        let scope = Self::parse_scope(p.scope.as_deref(), p.file.clone())?;
        let guard = match p.guard.as_deref().unwrap_or("both") {
            "none" => RevisionGuard::None,
            "disk" => RevisionGuard::Disk,
            "buffer" => RevisionGuard::Buffer,
            "both" => RevisionGuard::Both,
            other => return Err(format!("未知のガードです：{other}")),
        };
        let rec = self
            .core
            .commit_with_ticket(ticket, scope, guard, |ws, _| {
                match p.op.as_deref().unwrap_or("write_comment") {
                    "write_comment" => {
                        let lid = p.line_id.as_deref().unwrap_or("hu01");
                        let txt = p.comment_text.as_deref().unwrap_or("メモ");
                        let data = ws
                            .set_comment_checked(lid, txt, None, None)
                            .map_err(|e| e.to_string())?;
                        Ok(EditOutcome::disk(
                            json!({ "comments_count": data.comments.len() }),
                            vec!["notes/comments.yaml".to_owned()],
                        ))
                    }
                    "noop" => Ok(EditOutcome::unchanged(json!({ "noop": true }))),
                    other => Err(format!("未知のコミット操作です：{other}")),
                }
            })?;
        Ok(json!({
            "payload": rec.payload,
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
            "buffer_revision": rec.buffer_revision,
            "changed_files": rec.changed_files,
        }))
    }

    fn ai_window_write_draft(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            file: String,
            scene: String,
            body: Vec<String>,
            text: String,
            #[serde(default)]
            disk: Option<String>,
            #[serde(default)]
            expected_session_id: Option<u64>,
            #[serde(default)]
            owner: Option<String>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let owner = p.owner.unwrap_or_else(|| "ai".to_owned());
        let rec = self.core.edit_session(
            EditRequest::optional(
                p.expected_session_id,
                EditScope::Story {
                    file: Some(p.file.clone()),
                },
            ),
            |ws, generator| {
                refuse_stale_ai_window_story_write(
                    &owner,
                    ws,
                    &p.file,
                    p.disk.as_deref(),
                    Some(&p.text),
                )?;
                let prior = ws.text(&p.file).map(str::to_owned);
                if !ws.set_buffer(&p.file, &p.text) {
                    return Err(format!("作品フォルダに無いファイルです：{}", p.file));
                }
                let written = match ws.write_draft(
                    &p.file,
                    &p.scene,
                    &p.body,
                    "draft",
                    "dst-model",
                    p.disk.as_deref(),
                    generator,
                ) {
                    Ok(w) => w,
                    Err(e) => {
                        if let Some(prev) = prior {
                            let _ = ws.set_buffer(&p.file, &prev);
                        }
                        return Err(e.to_string());
                    }
                };
                if let Some(reason) = written.refused {
                    if let Some(prev) = prior {
                        let _ = ws.set_buffer(&p.file, &prev);
                    }
                    return Ok(EditOutcome::unchanged(
                        json!({ "kind": "refused", "reason": reason }),
                    ));
                }
                if let Some(deleted) = written.conflict {
                    if let Some(prev) = prior {
                        let _ = ws.set_buffer(&p.file, &prev);
                    }
                    return Ok(EditOutcome::unchanged(
                        json!({ "kind": "conflict", "deleted": deleted }),
                    ));
                }
                let Some(saved) = written.saved else {
                    if let Some(prev) = prior {
                        let _ = ws.set_buffer(&p.file, &prev);
                    }
                    return Ok(EditOutcome::unchanged(
                        json!({ "kind": "refused", "reason": "書けませんでした" }),
                    ));
                };
                Ok(EditOutcome::both(
                    json!({
                        "kind": "saved",
                        "text": saved.text,
                        "ids": written.ids,
                    }),
                    vec![p.file.clone()],
                ))
            },
        )?;
        Ok(json!({
            "result": rec.payload,
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
            "buffer_revision": rec.buffer_revision,
        }))
    }

    fn acquire_auto(&mut self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            expected_session_id: Option<u64>,
            file: String,
            #[serde(default)]
            branch: bool,
            #[serde(default)]
            settings: bool,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let root = self
            .core
            .read_session_required(p.expected_session_id, |ws, _| Ok(ws.root().to_owned()))?;
        let lease = self.core.acquire_auto_lease(
            p.expected_session_id,
            AutoTarget {
                root,
                file: p.file,
                branch: p.branch,
                settings: p.settings,
            },
        )?;
        let lid = self.next_id("auto");
        let sid = lease.session_id();
        self.auto_leases.insert(lid.clone(), lease);
        Ok(json!({ "lease_id": lid, "session_id": sid }))
    }

    fn edit_under_auto(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            lease_id: String,
            file: String,
            text: String,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let lease = self
            .auto_leases
            .get(&p.lease_id)
            .ok_or_else(|| format!("不明な自律リースです：{}", p.lease_id))?;
        let rec = self.core.edit_under_auto_lease(lease, |ws, generator| {
            let prior = ws.text(&p.file).map(str::to_owned);
            let seen = ws.disk_text(&p.file).map(str::to_owned);
            if !ws.set_buffer(&p.file, &p.text) {
                return Err(format!("作品フォルダに無いファイルです：{}", p.file));
            }
            let outcome = match ws.save(&p.file, seen.as_deref(), generator) {
                Ok(out) => out,
                Err(e) => {
                    if let Some(prev) = prior {
                        let _ = ws.set_buffer(&p.file, &prev);
                    }
                    return Err(e.to_string());
                }
            };
            match outcome {
                SaveOutcome::Saved(saved) => Ok(EditOutcome::both(
                    json!({ "kind": "saved", "text": saved.text }),
                    vec![p.file.clone()],
                )),
                SaveOutcome::Conflict { deleted } => {
                    // 競合時は直前のバッファへ戻し、未反映変更でリビジョンとメモリ状態が乖離しないようにする。
                    if let Some(prev) = prior {
                        let _ = ws.set_buffer(&p.file, &prev);
                    }
                    Ok(EditOutcome::unchanged(
                        json!({ "kind": "conflict", "deleted": deleted }),
                    ))
                }
            }
        })?;
        Ok(json!({
            "result": rec.payload,
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
            "buffer_revision": rec.buffer_revision,
        }))
    }

    fn release_auto(&mut self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            lease_id: String,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let removed = self.auto_leases.remove(&p.lease_id).is_some();
        Ok(json!({ "released": removed }))
    }

    fn acquire_batch(&mut self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            kind: Option<String>,
            #[serde(default)]
            lang: Option<String>,
            #[serde(default)]
            owner: Option<String>,
            #[serde(default)]
            run: Option<u64>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let root = self
            .core
            .read_session(None, |ws, _| Ok(ws.root().to_owned()))?;
        let kind = match p.kind.as_deref().unwrap_or("inspect") {
            "inspect" => BatchKind::Inspect,
            "translate" => BatchKind::Translate {
                lang: p.lang.unwrap_or_else(|| "en".to_owned()),
            },
            other => return Err(format!("未知のバッチ種別です：{other}")),
        };
        let bid = self.next_id("batch");
        let lease = self.core.acquire_batch_lease(BatchRunning {
            kind,
            root,
            batch_id: bid.clone(),
            owner: p.owner.unwrap_or_else(|| "main".to_owned()),
            run: p.run.unwrap_or(1),
        })?;
        self.batch_leases.insert(bid.clone(), lease);
        Ok(json!({ "lease_id": bid }))
    }

    fn release_batch(&mut self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            lease_id: String,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let removed = self.batch_leases.remove(&p.lease_id).is_some();
        Ok(json!({ "released": removed }))
    }

    fn create_plan(&mut self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            kind: Option<String>,
            #[serde(default)]
            owner: Option<String>,
            #[serde(default)]
            expected_session_id: Option<u64>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let owner = p.owner.unwrap_or_else(|| "main".to_owned());
        let (sid, root, project) = self
            .core
            .read_session_required(p.expected_session_id, |ws, meta| {
                Ok((meta.session_id, ws.root().to_owned(), ws.project().clone()))
            })?;
        let seq = next_prepared_seq();
        let pid = self.next_id("plan");
        match p.kind.as_deref().unwrap_or("batch") {
            "batch" => {
                self.core.insert_batch_plan(
                    pid.clone(),
                    PreparedBatchPlan {
                        created_seq: seq,
                        session_id: sid,
                        root,
                        owner,
                        project,
                        sources: ai::ContextSources::default(),
                        workspace_fingerprint: "fp".to_owned(),
                        non_summary_sources_fingerprint: "src".to_owned(),
                        plan: ai::BatchPlan {
                            plan_id: pid.clone(),
                            batch_id: format!("b-{seq}"),
                            expected_checkpoint_revision: None,
                            scope: ai::BatchScope::Project,
                            task_ids: vec![],
                            options: ai::BatchOptions::default(),
                            resuming_batch_id: None,
                            tasks: vec![],
                            jobs: vec![],
                            total_jobs: 0,
                            run_jobs: 0,
                            reused_jobs: 0,
                            skipped_fresh_jobs: 0,
                            cloud_confirm_tokens: vec![],
                        },
                        existing_checkpoint: None,
                    },
                )?;
            }
            "compare" => {
                let task = ai::effective_tasks_for(&project)
                    .into_iter()
                    .next()
                    .ok_or_else(|| "タスク定義がありません".to_owned())?;
                self.core.insert_compare_snapshot(
                    pid.clone(),
                    PreparedCompareSnapshot {
                        created_seq: seq,
                        group_id: pid.clone(),
                        session_id: sid,
                        root,
                        owner,
                        scene: None,
                        project,
                        sources: ai::ContextSources::default(),
                        slots: vec![
                            PreparedCompareSlot {
                                target: ai::RunTargetOverride::Role {
                                    role: ai::ModelRole::Fast,
                                },
                                task: task.clone(),
                                connection: Err("dst-mock".to_owned()),
                                digest: Some("d0".to_owned()),
                                consumed: false,
                            },
                            PreparedCompareSlot {
                                target: ai::RunTargetOverride::Role {
                                    role: ai::ModelRole::Writing,
                                },
                                task,
                                connection: Err("dst-mock".to_owned()),
                                digest: Some("d1".to_owned()),
                                consumed: false,
                            },
                        ],
                    },
                )?;
            }
            other => return Err(format!("未知のプラン種別です：{other}")),
        }
        Ok(json!({ "plan_id": pid, "session_id": sid }))
    }

    fn consume_plan(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            kind: Option<String>,
            plan_id: String,
            #[serde(default)]
            owner: Option<String>,
            #[serde(default)]
            slot_index: Option<usize>,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let owner = p.owner.unwrap_or_else(|| "main".to_owned());
        let cur_sid = self.core.current_session_id();
        match p.kind.as_deref().unwrap_or("batch") {
            "batch" => {
                let taken = self.core.take_batch_plan_if(&p.plan_id, |entry| {
                    if entry.owner != owner {
                        return Err("所有ウィンドウが異なります".to_owned());
                    }
                    if entry.session_id != cur_sid {
                        return Err("セッションが切り替わりました".to_owned());
                    }
                    Ok(())
                })?;
                Ok(json!({ "consumed": true, "session_id": taken.session_id }))
            }
            "compare" => {
                let idx = p.slot_index.unwrap_or(0);
                self.core.with_compare_snapshot_mut(&p.plan_id, |snap| {
                    if snap.owner != owner {
                        return Err("所有ウィンドウが異なります".to_owned());
                    }
                    if snap.session_id != cur_sid {
                        return Err("セッションが切り替わりました".to_owned());
                    }
                    let slot = snap
                        .slots
                        .get_mut(idx)
                        .ok_or_else(|| format!("スロット番号 {idx} が範囲外です"))?;
                    if slot.consumed {
                        return Err("このスロットはすでに消費済みです".to_owned());
                    }
                    slot.consumed = true;
                    Ok(json!({ "consumed": true, "slot_index": idx }))
                })
            }
            other => Err(format!("未知のプラン種別です：{other}")),
        }
    }

    /// 本番 `production.rs::adopt_comments` と同一の `Workspace::adopt_comments`＋Undo トークン発行経路を駆動する。
    fn register_production_undo(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            expected_session_id: Option<u64>,
            line_id: String,
            text: String,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let core = &self.core;
        let (ticket, (project, project_fp)) = core.begin_long_read(
            LongReadRequest::required(p.expected_session_id).with_scope(EditScope::Notes),
            |ws, _| {
                let proj = ws.project().clone();
                let fp = scn_app_core::compute_project_fingerprint(&proj);
                Ok((proj, fp))
            },
        )?;
        let ir = scn_lang::analyze(&project);
        let lines = collect_project_lines(&ir);
        let normalized_id = p.line_id.strip_prefix('^').unwrap_or(&p.line_id);
        let source_hash = lines
            .by_id
            .get(normalized_id)
            .and_then(|&idx| lines.lines.get(idx))
            .map(|l| l.source_hash.clone())
            .ok_or_else(|| format!("行 ID {normalized_id} が解析結果に見つかりません"))?;
        let items = [CommentAdoptItem {
            line_id: normalized_id.to_owned(),
            text: p.text,
            kind: Some("収録".to_owned()),
            mode: CommentAdoptMode::SkipIfExists,
            expected_source_hash: source_hash,
            expected_existing_text: None,
            expected_existing_kind: None,
            edited_by_user: false,
        }];
        let rec =
            core.commit_with_ticket(&ticket, EditScope::Notes, RevisionGuard::None, |ws, _| {
                if scn_app_core::compute_project_fingerprint(ws.project()) != project_fp {
                    return Err("採用中に本文が更新されました".to_owned());
                }
                let root = ws.root().to_owned();
                let rep = ws
                    .adopt_comments(&ir, &items, "acting_notes", "dst-model")
                    .map_err(|e| e.to_string())?;
                let Some(change) = rep.change.clone() else {
                    return Err("行コメントの採用対象がありませんでした".to_owned());
                };
                let tok = core.register_production_undo(
                    ticket.session_id,
                    root,
                    change,
                    rep.prior_provenance.clone(),
                )?;
                Ok(EditOutcome::disk(
                    (tok, rep.applied, rep.file.clone()),
                    vec![rep.file],
                ))
            })?;
        let (undo_token, applied, file) = rec.payload;
        Ok(json!({
            "undo_token": undo_token,
            "applied": applied,
            "file": file,
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
        }))
    }

    fn run_production_undo(&self, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct P {
            #[serde(default)]
            expected_session_id: Option<u64>,
            undo_token: String,
        }
        let p: P = serde_json::from_value(params).map_err(|e| format!("引数不正: {e}"))?;
        let rec =
            self.core
                .run_production_undo(p.expected_session_id, &p.undo_token, |ws, stored| {
                    ws.restore_production_file(&stored.change, &stored.prior_provenance)
                        .map_err(|e| e.to_string())
                })?;
        let comments_exists = self.core.read_session(Some(rec.session_id), |ws, _| {
            Ok(ws.root().join("notes/comments.yaml").exists())
        })?;
        Ok(json!({
            "restored": true,
            "comments_exists": comments_exists,
            "session_id": rec.session_id,
            "disk_revision": rec.disk_revision,
        }))
    }

    fn check_invariants(&self) -> Result<Value, String> {
        let mut violations = Vec::new();
        let active_auto = self.core.active_auto()?;
        let active_batch = self.core.active_batch()?;
        if let (Some(a), Some(b)) = (&active_auto, &active_batch)
            && a.root == b.root
        {
            violations.push("同一作品で AutoLease と BatchLease が共存している".to_owned());
        }
        self.core.read_session_opt(|slot| {
            let Some((ws, _)) = slot else {
                return Ok(());
            };
            for f in &ws.project().files {
                let dirty = ws.is_dirty(&f.path);
                let conflict = ws.has_pending_conflict(&f.path);
                if !dirty && !conflict {
                    let disk_path = ws.root().join(&f.path);
                    match fs::read_to_string(&disk_path) {
                        Ok(on_disk) => {
                            if f.text != on_disk {
                                violations.push(format!(
                                    "clean な {} のメモリ本文とディスク本文が不一致",
                                    f.path
                                ));
                            }
                        }
                        Err(e) => {
                            violations
                                .push(format!("clean な {} をディスクから読めない: {e}", f.path));
                        }
                    }
                }
            }
            Ok(())
        })?;
        Ok(json!({
            "ok": violations.is_empty(),
            "violations": violations,
        }))
    }
}

fn write_response(
    out: &mut impl Write,
    id: Option<Value>,
    result: Result<Value, String>,
) -> io::Result<()> {
    let payload = match result {
        Ok(data) => json!({ "id": id, "ok": true, "data": data }),
        Err(error) => json!({ "id": id, "ok": false, "error": error }),
    };
    let line = serde_json::to_string(&payload).unwrap_or_else(|_| {
        "{\"id\":null,\"ok\":false,\"error\":\"応答の JSON 化に失敗しました\"}".to_owned()
    });
    writeln!(out, "{line}")?;
    out.flush()
}

fn run() -> Result<(), String> {
    let mut harness = Harness::new()?;
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("stdin 読取エラー: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<RequestEnvelope>(trimmed) {
            Ok(req) => {
                let res = harness.handle(&req.action, req.params);
                write_response(&mut out, req.id, res).map_err(|e| e.to_string())?;
            }
            Err(e) => {
                write_response(&mut out, None, Err(format!("JSON パース失敗: {e}")))
                    .map_err(|io_err| io_err.to_string())?;
            }
        }
    }
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        let _ = writeln!(io::stderr(), "[scn_dst_harness] {err}");
        std::process::exit(1);
    }
}
