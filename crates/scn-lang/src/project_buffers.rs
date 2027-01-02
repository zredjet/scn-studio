//! 開いている作品フォルダのメモリ内バッファ・ディスク基準値・外部変更取込（LSP・ワークスペース共通基盤、T8-12 / D107）。
//!
//! `scn-lsp` はこの軽量な [`ProjectBuffers`] のみを直接利用し、`scn-workspace` の [`Workspace`] は
//! 内部フィールドとして [`ProjectBuffers`] を包含・委譲することで二重実装ゼロを保つ。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::comments::COMMENTS_FILE;
use crate::i18n::I18N_DIR;
use crate::ideas::is_idea_path;
use crate::layout::LAYOUT_FILE;
use crate::project::{Project, ProjectError, SourceFile, load_project, scn_paths};
use crate::provenance::PROVENANCE_FILE;
use crate::review::REVIEW_FILE;
use crate::synopsis::is_plot_path;

/// 設定ファイル（変われば設定を読み直す）。`bible/` の中はすべて。
const SETTINGS_FILES: [&str; 4] = [
    "project.toml",
    "variables.yaml",
    "assets/catalog.yaml",
    "concept.md",
];

/// 外部の変更を取り込んだ結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// 何もしない（自分で書いた変更、同じ内容、本文でも設定でもないファイル）。
    None,
    /// 保存していない変更が無いので、読み込み直した。
    Reloaded { file: String, text: String },
    /// 本文のファイルが外部で足された。
    Added { file: String, text: String },
    /// 本文のファイルが外部で消された（保存していない変更は無かった）。
    Removed { file: String },
    /// 保存していない変更があるのに、外部で変わった（`deleted` なら消された）。選ばせる。
    Conflict { file: String, deleted: bool },
    /// 本文のファイルが外部で変わったが、読めない（UTF-8 でない、書いている途中など）。取り込まずに通知する。
    Unreadable { file: String },
    /// フロー図の配置（`layout.json`）が変わった（`git pull` など）。アプリは読み直す（D048）。
    Layout,
    /// 設定ファイル（`project.toml`、変数、素材カタログ、設定 DB、企画書）が変わったので、設定を読み直した。
    Settings,
    /// アイデアメモ（`ideas/*.md`）が外部で変わった。アプリはメモの一覧を読み直す（T2-6）。
    Ideas,
    /// あらすじ（`plot/*.md`）が外部で変わった。アプリはあらすじを読み直す（T4-36）。
    Plot,
    /// 出自の記録（`ai/provenance.jsonl`）が変わった（外部のエージェントが書き足した、`git pull` など）。
    /// アプリは AI の行のマークを取り直す（T3-4）。
    Provenance,
    /// 外部の AI エージェントの提案（`ai/proposals/*.md`）が変わった。アプリは提案の一覧を読み直す（T3-8）。
    Proposals,
    /// 行コメント（`notes/comments.yaml`）や多言語翻訳（`i18n/*.yaml`）が変わった（T5-15）。
    Notes,
}

/// ディスクの本文のファイルを読んだ結果。
pub enum DiskRead {
    Text(String),
    /// 無い。
    Missing,
    /// あるが読めない（UTF-8 でない、読む権限が無い、書いている途中など）。消されたとは扱わない。
    Unreadable,
}

pub fn read_disk(path: &Path) -> DiskRead {
    match fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).map_or(DiskRead::Unreadable, DiskRead::Text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => DiskRead::Missing,
        Err(_) => DiskRead::Unreadable,
    }
}

fn buf_error(path: &Path, kind: io::ErrorKind, message: &str) -> ProjectError {
    ProjectError::Write {
        path: path.to_owned(),
        source: io::Error::new(kind, message.to_owned()),
    }
}

fn not_open(path: &Path) -> ProjectError {
    buf_error(path, io::ErrorKind::NotFound, "開いていないファイルです")
}

/// 開いている作品フォルダのバッファ集合と外部変更監視状態。
pub struct ProjectBuffers {
    /// 開いたときに渡されたパス。
    root: PathBuf,
    /// 実際のパス（シンボリックリンクを解いたもの）。ファイルの監視の通知のパスと照合する。
    canonical: PathBuf,
    /// 本文のファイルは、保存していない編集を含む今の内容を持つ。
    project: Project,
    /// 本文のファイルの、ディスクの内容（読み込んだか、保存したか、取り込みを決めたときのもの）。
    /// `None` はディスクに無い（外部で消された）。
    disk: BTreeMap<String, Option<String>>,
    /// 保存していない変更があるのに外部で変わったファイルの、外部の内容（まだ取り込みを決めていない）。
    pending: BTreeMap<String, Option<String>>,
    /// 外部で消されて閉じたファイル。アプリにまだ送っていない編集があれば、「自分の変更を残す」で開き直す。
    removed: BTreeSet<String>,
    /// 最後に自分で書いた `layout.json` の内容。監視の通知で、ディスクの内容がこれと同じなら無視する。
    layout_written: Option<String>,
    /// 自分で書いた設定ファイルの内容。監視の通知でディスクの内容がこれと同じなら無視する。
    settings_written: BTreeMap<String, String>,
    /// 名前の変更で自分で移したエントリの元のパス（監視の通知を無視する。T2-8）。
    moved_away: BTreeSet<String>,
    /// 本文のファイルの、人が直し始めた元の内容（出自の記録で `ai-edited` 判定に使う。T3-4、D065）。
    base: BTreeMap<String, String>,
}

impl ProjectBuffers {
    /// 作品フォルダを開く。
    pub fn open(root: &Path) -> Result<Self, ProjectError> {
        let project = load_project(root)?;
        let disk = project
            .files
            .iter()
            .map(|f| (f.path.clone(), Some(f.text.clone())))
            .collect();
        let base = project
            .files
            .iter()
            .map(|f| (f.path.clone(), f.text.clone()))
            .collect();
        Ok(Self {
            base,
            root: root.to_owned(),
            canonical: fs::canonicalize(root).unwrap_or_else(|_| root.to_owned()),
            project,
            disk,
            pending: BTreeMap::new(),
            removed: BTreeSet::new(),
            layout_written: None,
            settings_written: BTreeMap::new(),
            moved_away: BTreeSet::new(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 今の内容（保存していない編集を含む）。
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// 本文のファイルの今の内容。
    pub fn text(&self, file: &str) -> Option<&str> {
        self.file(file).map(|f| f.text.as_str())
    }

    fn file(&self, file: &str) -> Option<&SourceFile> {
        self.project.files.iter().find(|f| f.path == file)
    }

    /// 保存していない編集を受け取る。知らないファイルなら `false`。
    pub fn set_buffer(&mut self, file: &str, text: &str) -> bool {
        match self.project.files.iter_mut().find(|f| f.path == file) {
            Some(existing) => {
                text.clone_into(&mut existing.text);
                true
            }
            None => false,
        }
    }

    /// 知っているディスクの内容（外部で消されたか、開いていなければ `None`）。
    pub fn disk_text(&self, file: &str) -> Option<&str> {
        self.disk.get(file).and_then(|d| d.as_deref())
    }

    /// 保存していない変更があるか（今の内容がディスクの内容と違うか）。
    pub fn is_dirty(&self, file: &str) -> bool {
        match (self.text(file), self.disk.get(file)) {
            (Some(text), Some(Some(disk))) => text != disk,
            (Some(_), _) => true,
            (None, _) => false,
        }
    }

    /// まだ取り込みを決めていない外部変更（衝突）が残っているか。
    pub fn has_pending_conflict(&self, file: &str) -> bool {
        self.pending.contains_key(file)
    }

    /// 対象章に未保存編集・未解決の外部競合・ディスクとの不一致があるか判定する（T6-11・T6-12、D105）。
    pub fn has_unsaved_or_conflicted_chapter(&self, file: &str) -> bool {
        if self.is_dirty(file) || self.has_pending_conflict(file) {
            return true;
        }
        let Some(current) = self.text(file) else {
            return true;
        };
        match read_disk(&self.root.join(file)) {
            DiskRead::Text(on_disk) => on_disk != current,
            DiskRead::Missing | DiskRead::Unreadable => true,
        }
    }

    /// 人が直し始めた元の内容を記録する。
    pub fn remember_base(&mut self, file: &str, base: &str) {
        if self.file(file).is_some() {
            self.base.insert(file.to_owned(), base.to_owned());
        }
    }

    /// 作品フォルダの根からの相対パス（区切りは `/`）。作品フォルダの外なら `None`。
    pub fn relative(&self, path: &Path) -> Option<String> {
        let resolved = path
            .parent()
            .and_then(|p| fs::canonicalize(p).ok())
            .zip(path.file_name())
            .map(|(parent, name)| parent.join(name));
        let rel = [Some(path.to_owned()), resolved]
            .into_iter()
            .flatten()
            .find_map(|p| {
                p.strip_prefix(&self.canonical)
                    .or_else(|_| p.strip_prefix(&self.root))
                    .ok()
                    .map(Path::to_path_buf)
            })?;
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        Some(parts.join("/"))
    }

    /// 外部の変更（ファイルとフォルダの監視の通知）を取り込む（T2-10、D061）。
    pub fn external_changes(&mut self, path: &Path) -> Vec<Change> {
        if let Some(rel) = self.relative(path) {
            let parts: Vec<&str> = rel.split('/').collect();
            let folder = parts.first() == Some(&"story")
                && !rel.ends_with(".scn")
                && !parts.iter().any(|p| p.starts_with('.'))
                && !path.is_file();
            if folder {
                let prefix = format!("{rel}/");
                let mut files: BTreeSet<String> = self
                    .project
                    .files
                    .iter()
                    .map(|f| f.path.clone())
                    .filter(|p| p.starts_with(&prefix))
                    .collect();
                if path.is_dir() {
                    let (found, _) = scn_paths(path);
                    files.extend(found.iter().filter_map(|p| self.relative(p)));
                }
                return files
                    .iter()
                    .map(|file| self.story_change(file))
                    .filter(|change| *change != Change::None)
                    .collect();
            }
        }
        match self.external_change(path) {
            Change::None => Vec::new(),
            change => vec![change],
        }
    }

    /// 外部の変更（ファイルの監視の通知）を取り込む。
    pub fn external_change(&mut self, path: &Path) -> Change {
        let Some(rel) = self.relative(path) else {
            return Change::None;
        };
        let parts: Vec<&str> = rel.split('/').collect();
        let hidden = parts.last().is_some_and(|name| name.starts_with('.'));
        if hidden {
            return Change::None;
        }
        match parts.as_slice() {
            ["story", .., name]
                if name.ends_with(".scn") && !parts.iter().any(|p| p.starts_with('.')) =>
            {
                self.story_change(&rel)
            }
            [LAYOUT_FILE] => {
                let on_disk = fs::read(self.root.join(LAYOUT_FILE)).ok();
                let mine = self.layout_written.as_deref().map(str::as_bytes);
                if on_disk.is_some() && on_disk.as_deref() == mine {
                    Change::None
                } else {
                    self.layout_written = None;
                    Change::Layout
                }
            }
            _ if rel == PROVENANCE_FILE || rel == REVIEW_FILE => Change::Provenance,
            ["ai", "proposals", name] if name.ends_with(".md") => Change::Proposals,
            _ if rel == COMMENTS_FILE
                || matches!(parts.as_slice(), [dir, name] if *dir == I18N_DIR && name.ends_with(".yaml")) =>
            {
                let on_disk = fs::read(self.root.join(&rel)).ok();
                let mine = self.settings_written.get(&rel).map(String::as_bytes);
                if on_disk.is_some() && on_disk.as_deref() == mine {
                    return Change::None;
                }
                if on_disk.is_none() && self.moved_away.remove(&rel) {
                    self.settings_written.remove(&rel);
                    return Change::None;
                }
                self.settings_written.remove(&rel);
                self.moved_away.remove(&rel);
                Change::Notes
            }
            _ if is_idea_path(&rel) || is_plot_path(&rel) => {
                let on_disk = fs::read(self.root.join(&rel)).ok();
                let mine = self.settings_written.get(&rel).map(String::as_bytes);
                if on_disk.is_some() && on_disk.as_deref() == mine {
                    return Change::None;
                }
                self.settings_written.remove(&rel);
                if is_plot_path(&rel) {
                    Change::Plot
                } else {
                    Change::Ideas
                }
            }
            _ if SETTINGS_FILES.contains(&rel.as_str())
                || parts.first() == Some(&"bible")
                || matches!(parts.as_slice(), ["ai", name] if name.ends_with(".yaml")) =>
            {
                let on_disk = fs::read(self.root.join(&rel)).ok();
                let mine = self.settings_written.get(&rel).map(String::as_bytes);
                if on_disk.is_some() && on_disk.as_deref() == mine {
                    return Change::None;
                }
                if on_disk.is_none() && self.moved_away.contains(&rel) {
                    return Change::None;
                }
                self.settings_written.remove(&rel);
                self.moved_away.remove(&rel);
                match self.reload_settings() {
                    Ok(()) => Change::Settings,
                    Err(_) => Change::None,
                }
            }
            _ => Change::None,
        }
    }

    fn story_change(&mut self, file: &str) -> Change {
        let on_disk = match read_disk(&self.root.join(file)) {
            DiskRead::Text(text) => Some(text),
            DiskRead::Missing => None,
            DiskRead::Unreadable => {
                return Change::Unreadable {
                    file: file.to_owned(),
                };
            }
        };
        if self.file(file).is_none() {
            let Some(text) = on_disk else {
                return Change::None;
            };
            self.insert_file(file, &text);
            return Change::Added {
                file: file.to_owned(),
                text,
            };
        }
        if self.disk.get(file) == Some(&on_disk) || self.pending.get(file) == Some(&on_disk) {
            return Change::None;
        }
        if self.is_dirty(file) {
            let deleted = on_disk.is_none();
            self.pending.insert(file.to_owned(), on_disk);
            return Change::Conflict {
                file: file.to_owned(),
                deleted,
            };
        }
        match on_disk {
            Some(text) => {
                self.set_buffer(file, &text);
                self.synced(file, &text);
                Change::Reloaded {
                    file: file.to_owned(),
                    text,
                }
            }
            None => {
                self.remove_file(file);
                Change::Removed {
                    file: file.to_owned(),
                }
            }
        }
    }

    /// 「読み込み直す」：外部の内容にする。外部で消されていれば、ファイルを閉じて `None` を返す。
    pub fn reload_from_disk(&mut self, file: &str) -> Result<Option<String>, ProjectError> {
        let path = self.root.join(file);
        let on_disk = if let Some(pending) = self.pending.remove(file) {
            pending
        } else if self.file(file).is_some() {
            match read_disk(&path) {
                DiskRead::Text(text) => Some(text),
                DiskRead::Missing => None,
                DiskRead::Unreadable => {
                    return Err(buf_error(
                        &path,
                        io::ErrorKind::InvalidData,
                        "UTF-8で読めません",
                    ));
                }
            }
        } else if self.removed.contains(file) {
            return Ok(None);
        } else {
            return Err(not_open(&path));
        };
        match on_disk {
            Some(text) => {
                self.set_buffer(file, &text);
                self.synced(file, &text);
                Ok(Some(text))
            }
            None => {
                self.remove_file(file);
                Ok(None)
            }
        }
    }

    /// 「自分の変更を残す」：`text`（保存していない変更）のままにする。
    pub fn keep_mine(&mut self, file: &str, text: &str) -> Result<Option<String>, ProjectError> {
        if let Some(on_disk) = self.pending.remove(file) {
            self.disk.insert(file.to_owned(), on_disk);
        }
        if !self.set_buffer(file, text) {
            if !self.removed.remove(file) {
                return Err(not_open(&self.root.join(file)));
            }
            self.project.files.push(SourceFile {
                path: file.to_owned(),
                text: text.to_owned(),
            });
            self.project.files.sort_by(|a, b| a.path.cmp(&b.path));
            self.disk.insert(file.to_owned(), None);
        }
        Ok(self.disk.get(file).cloned().flatten())
    }

    /// 設定ファイルだけを再読み込みし、本文バッファはそのまま維持する。
    pub fn reload_settings(&mut self) -> Result<(), ProjectError> {
        let mut fresh = load_project(&self.root)?;
        fresh.files = std::mem::take(&mut self.project.files);
        self.project = fresh;
        Ok(())
    }

    // ---- ワークスペース（`scn-workspace`）専用の内部アクセス口 ----

    #[doc(hidden)]
    pub fn project_mut(&mut self) -> &mut Project {
        &mut self.project
    }

    #[doc(hidden)]
    pub fn canonical_root(&self) -> &Path {
        &self.canonical
    }

    #[doc(hidden)]
    pub fn disk_map(&self) -> &BTreeMap<String, Option<String>> {
        &self.disk
    }

    #[doc(hidden)]
    pub fn disk_map_mut(&mut self) -> &mut BTreeMap<String, Option<String>> {
        &mut self.disk
    }

    #[doc(hidden)]
    pub fn pending_map(&self) -> &BTreeMap<String, Option<String>> {
        &self.pending
    }

    #[doc(hidden)]
    pub fn pending_map_mut(&mut self) -> &mut BTreeMap<String, Option<String>> {
        &mut self.pending
    }

    #[doc(hidden)]
    pub fn removed_set(&self) -> &BTreeSet<String> {
        &self.removed
    }

    #[doc(hidden)]
    pub fn removed_set_mut(&mut self) -> &mut BTreeSet<String> {
        &mut self.removed
    }

    #[doc(hidden)]
    pub fn layout_written_mut(&mut self) -> &mut Option<String> {
        &mut self.layout_written
    }

    #[doc(hidden)]
    pub fn settings_written_mut(&mut self) -> &mut BTreeMap<String, String> {
        &mut self.settings_written
    }

    #[doc(hidden)]
    pub fn moved_away_mut(&mut self) -> &mut BTreeSet<String> {
        &mut self.moved_away
    }

    #[doc(hidden)]
    pub fn base_map(&self) -> &BTreeMap<String, String> {
        &self.base
    }

    #[doc(hidden)]
    pub fn base_map_mut(&mut self) -> &mut BTreeMap<String, String> {
        &mut self.base
    }

    #[doc(hidden)]
    pub fn synced(&mut self, file: &str, text: &str) {
        self.disk.insert(file.to_owned(), Some(text.to_owned()));
        self.base.insert(file.to_owned(), text.to_owned());
    }

    #[doc(hidden)]
    pub fn insert_file(&mut self, file: &str, text: &str) {
        self.project.files.push(SourceFile {
            path: file.to_owned(),
            text: text.to_owned(),
        });
        self.project.files.sort_by(|a, b| a.path.cmp(&b.path));
        self.synced(file, text);
        self.removed.remove(file);
    }

    #[doc(hidden)]
    pub fn remove_file(&mut self, file: &str) {
        self.project.files.retain(|f| f.path != file);
        self.disk.remove(file);
        self.base.remove(file);
        self.pending.remove(file);
        self.removed.insert(file.to_owned());
    }
}
