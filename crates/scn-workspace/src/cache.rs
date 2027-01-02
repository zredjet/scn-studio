//! `.cache/` 配下の派生データ（要約・AI 実行履歴・バッチ状態）の安全なトランザクション永続化（T6-08・T6-10、D104）。
//!
//! - 作品フォルダ内の別名を含め、`.cache` ディレクトリおよび対象・ロック・一時ファイルのシンボリックリンクや特殊ファイル（FIFO・デバイス・ディレクトリ）を拒否する。
//! - プロセス内 `Mutex` と OS ファイルロック（`File::try_lock`、ロックファイルは削除せず保持）で複数ウィンドウ・複数プロセスからの同時書込を直列化する。
//! - ロック保持中にディスクを再読込してマージし、`create_new(true)` 一時ファイル＋必須 `sync_all`＋原子的リネームで置換する。

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;

use scn_lang::project::ensure_inside_root;

/// `.cache` フォルダ名。
pub const CACHE_DIR: &str = ".cache";

/// 読み取り専用ファイルの読み込み結果。
#[derive(Debug)]
pub enum CacheRead<T> {
    Missing,
    Ok(T),
    Corrupt(String),
    Error(String),
}

/// ロック内更新時に壊れた JSON をどう扱うか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorruptPolicy {
    /// 壊れたファイルを上書きせずエラーにする（`ai-history.json`・`ai-batch-state.json` 再開向け）。
    FailClosed,
    /// 既定値から再構築する（派生キャッシュ `summaries.json`・明示的な新規バッチ開始向け）。
    RebuildDefault,
}

fn validate_cache_file_name(file_name: &str) -> Result<(), String> {
    if file_name.is_empty()
        || file_name.starts_with('.')
        || file_name.contains(['/', '\\', '\0'])
        || file_name.chars().any(char::is_control)
    {
        return Err(format!("安全でないキャッシュファイル名です：{file_name}"));
    }
    Ok(())
}

/// `.cache` ファイル読み込みの防御的サイズ上限（16 MiB）。
const MAX_CACHE_READ_BYTES: u64 = 16 * 1024 * 1024;

fn reject_non_regular_file(path: &Path, label: &str) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{label} がシンボリックリンクのため読み書きできません"
                ));
            }
            if meta.is_dir() {
                return Err(format!("{label} がフォルダのため読み書きできません"));
            }
            if !meta.file_type().is_file() {
                return Err(format!(
                    "{label} が通常ファイルではないため読み書きできません"
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{label} を確認できません：{e}")),
    }
}

fn verify_open_regular_file(file: &File, path: &Path, label: &str) -> Result<fs::Metadata, String> {
    let meta = file
        .metadata()
        .map_err(|e| format!("{label} を確認できません：{e}"))?;
    if !meta.file_type().is_file() {
        return Err(format!(
            "{label} が通常ファイルではないため読み書きできません"
        ));
    }
    // 開封直後にもパス側がシンボリックリンクへ差し替えられていないか検証する。
    reject_non_regular_file(path, label)?;
    Ok(meta)
}

fn check_cache_dir(root: &Path, create: bool) -> Result<Option<PathBuf>, String> {
    let cache_dir = root.join(CACHE_DIR);
    ensure_inside_root(root, &cache_dir).map_err(|e| e.to_string())?;
    match fs::symlink_metadata(&cache_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{CACHE_DIR} がシンボリックリンクのため読み書きできません"
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "{CACHE_DIR} がフォルダではないため読み書きできません"
                ));
            }
            ensure_inside_root(root, &cache_dir).map_err(|e| e.to_string())?;
            Ok(Some(cache_dir))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !create {
                return Ok(None);
            }
            match fs::create_dir(&cache_dir) {
                Ok(()) => {}
                Err(ce) if ce.kind() == io::ErrorKind::AlreadyExists => {}
                Err(ce) => return Err(format!("{CACHE_DIR} を作れません：{ce}")),
            }
            let meta = fs::symlink_metadata(&cache_dir)
                .map_err(|me| format!("{CACHE_DIR} を確認できません：{me}"))?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(format!(
                    "{CACHE_DIR} がシンボリックリンクまたは通常ファイルのため読み書きできません"
                ));
            }
            ensure_inside_root(root, &cache_dir).map_err(|e| e.to_string())?;
            Ok(Some(cache_dir))
        }
        Err(e) => Err(format!("{CACHE_DIR} を確認できません：{e}")),
    }
}

fn in_process_mutex(key: PathBuf) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let table = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = match table.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    Arc::clone(map.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

struct AcquiredOsLock {
    file: File,
    // プロセス内ミューテックスの所有権（先に Drop されないよう OS ロック解放後に解放される順）
    _arc: Arc<Mutex<()>>,
}

impl Drop for AcquiredOsLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn with_cache_lock<R>(
    cache_dir: &Path,
    file_name: &str,
    body: impl FnOnce() -> Result<R, String>,
) -> Result<R, String> {
    let canon_dir = fs::canonicalize(cache_dir).unwrap_or_else(|_| cache_dir.to_owned());
    let proc_lock = in_process_mutex(canon_dir.join(file_name));
    let _proc_guard = match proc_lock.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };

    let lock_path = cache_dir.join(format!(".{file_name}.lock"));
    let lock_label = format!("{CACHE_DIR}/.{file_name}.lock");
    reject_non_regular_file(&lock_path, &lock_label)?;

    // OS の排他ファイルロック（`File::try_lock`）を永続ロックファイル上で取得する。
    // ロックファイルを削除しないため、異常終了時の OS 自動解放と他プロセス競合の双方で安全。
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| format!("{lock_label} を開けません：{e}"))?;
    verify_open_regular_file(&lock_file, &lock_path, &lock_label)?;

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match lock_file.try_lock() {
            Ok(()) => {
                let _guard = AcquiredOsLock {
                    file: lock_file,
                    _arc: Arc::clone(&proc_lock),
                };
                return body();
            }
            Err(fs::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(format!(
                        "{CACHE_DIR}/{file_name} への同時書き込みロック待ちがタイムアウトしました"
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(fs::TryLockError::Error(e)) => {
                return Err(format!("{lock_label} をロックできません：{e}"));
            }
        }
    }
}

fn is_retryable_rename_error(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock | io::ErrorKind::ResourceBusy
    ) || matches!(e.raw_os_error(), Some(32 | 33))
}

fn atomic_write_bytes(cache_dir: &Path, file_name: &str, bytes: &[u8]) -> Result<(), String> {
    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let target = cache_dir.join(file_name);
    let label = format!("{CACHE_DIR}/{file_name}");
    reject_non_regular_file(&target, &label)?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let mut temp_path = PathBuf::new();
    let mut created_file = None;
    for _ in 0..32 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = cache_dir.join(format!(
            ".{file_name}.{}.{nanos:x}.{seq}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temp_path = candidate;
                created_file = Some(file);
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{label} の一時ファイルを作れません：{e}")),
        }
    }
    let Some(mut file) = created_file else {
        return Err(format!("{label} の一時ファイル名を確保できません"));
    };

    let write_res = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = write_res {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("{label} を書けません：{e}"));
    }

    // 置換直前にも対象がシンボリックリンク・特殊ファイルへ差し替えられていないことを検証する。
    if let Err(e) = reject_non_regular_file(&target, &label) {
        let _ = fs::remove_file(&temp_path);
        return Err(e);
    }

    // Windows でのウイルス対策ソフト・別ハンドルとの一時共有競合に備え、短時間リトライする（削除→リネームの非原子的フォールバックは禁止）。
    let mut last_err = None;
    for attempt in 0..6 {
        match fs::rename(&temp_path, &target) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) if attempt < 5 && is_retryable_rename_error(&e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(10 * (attempt + 1)));
            }
            Err(e) => {
                last_err = Some(e);
                break;
            }
        }
    }
    if let Some(e) = last_err {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("{label} を置き換えられません：{e}"));
    }
    Ok(())
}

fn read_target_json<T: DeserializeOwned>(target: &Path, label: &str) -> CacheRead<T> {
    if let Err(e) = reject_non_regular_file(target, label) {
        return CacheRead::Error(e);
    }
    let file = match OpenOptions::new().read(true).open(target) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return CacheRead::Missing,
        Err(e) => return CacheRead::Error(format!("{label} を読めません：{e}")),
    };
    let meta = match verify_open_regular_file(&file, target, label) {
        Ok(m) => m,
        Err(e) => return CacheRead::Error(e),
    };
    if meta.len() > MAX_CACHE_READ_BYTES {
        return CacheRead::Corrupt(format!(
            "{label} のサイズが大きすぎるため読み込めません（上限 {} MiB）",
            MAX_CACHE_READ_BYTES / (1024 * 1024)
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_CACHE_READ_BYTES) as usize);
    let mut limited = file.take(MAX_CACHE_READ_BYTES + 1);
    if let Err(e) = limited.read_to_end(&mut bytes) {
        return CacheRead::Error(format!("{label} を読めません：{e}"));
    }
    if bytes.len() as u64 > MAX_CACHE_READ_BYTES {
        return CacheRead::Corrupt(format!(
            "{label} のサイズが大きすぎるため読み込めません（上限 {} MiB）",
            MAX_CACHE_READ_BYTES / (1024 * 1024)
        ));
    }
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => return CacheRead::Corrupt(format!("{label} は UTF-8 で書かれていません")),
    };
    match serde_json::from_str::<T>(text.trim_start_matches('\u{feff}')) {
        Ok(val) => CacheRead::Ok(val),
        Err(e) => CacheRead::Corrupt(format!("{label} の JSON を読めません：{e}")),
    }
}

/// `.cache/<file_name>` を安全に読み込む（シンボリックリンク拒否・作品ルート境界検証）。
pub fn read_cache_json<T: DeserializeOwned>(root: &Path, file_name: &str) -> CacheRead<T> {
    if let Err(e) = validate_cache_file_name(file_name) {
        return CacheRead::Error(e);
    }
    let cache_dir = match check_cache_dir(root, false) {
        Ok(Some(dir)) => dir,
        Ok(None) => return CacheRead::Missing,
        Err(e) => return CacheRead::Error(e),
    };
    let target = cache_dir.join(file_name);
    let label = format!("{CACHE_DIR}/{file_name}");
    read_target_json(&target, &label)
}

/// `.cache/<file_name>` をロック保持下で再読込 → 更新 → 原子的置換する。
/// `mutate` が `Ok((false, r))` を返した場合はディスクへ書き込まず `Ok(r)` を返す。
pub fn update_cache_json<T, R>(
    root: &Path,
    file_name: &str,
    corrupt_policy: CorruptPolicy,
    mutate: impl FnOnce(&mut T) -> Result<(bool, R), String>,
) -> Result<R, String>
where
    T: Default + Serialize + DeserializeOwned,
{
    validate_cache_file_name(file_name)?;
    let cache_dir =
        check_cache_dir(root, true)?.ok_or_else(|| format!("{CACHE_DIR} を準備できません"))?;
    let target = cache_dir.join(file_name);
    let label = format!("{CACHE_DIR}/{file_name}");

    with_cache_lock(&cache_dir, file_name, || {
        let mut value = match read_target_json::<T>(&target, &label) {
            CacheRead::Missing => T::default(),
            CacheRead::Ok(v) => v,
            CacheRead::Corrupt(msg) => match corrupt_policy {
                CorruptPolicy::FailClosed => return Err(msg),
                CorruptPolicy::RebuildDefault => T::default(),
            },
            CacheRead::Error(msg) => return Err(msg),
        };
        let (dirty, out) = mutate(&mut value)?;
        if dirty {
            let mut text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
            text.push('\n');
            atomic_write_bytes(&cache_dir, file_name, text.as_bytes())?;
        }
        Ok(out)
    })
}

/// `.cache/<file_name>` をロック保持下で安全に上書きする（新規作成または明示置換）。
pub fn write_cache_json<T: Serialize>(
    root: &Path,
    file_name: &str,
    value: &T,
) -> Result<(), String> {
    validate_cache_file_name(file_name)?;
    let cache_dir =
        check_cache_dir(root, true)?.ok_or_else(|| format!("{CACHE_DIR} を準備できません"))?;
    with_cache_lock(&cache_dir, file_name, || {
        let mut text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
        text.push('\n');
        atomic_write_bytes(&cache_dir, file_name, text.as_bytes())
    })
}

/// `.cache/<file_name>` を安全に削除する（破損ファイルの明示クリアにも使用。シンボリックリンクは削除しない）。
pub fn remove_cache_file(root: &Path, file_name: &str) -> Result<(), String> {
    validate_cache_file_name(file_name)?;
    let Some(cache_dir) = check_cache_dir(root, false)? else {
        return Ok(());
    };
    let target = cache_dir.join(file_name);
    let label = format!("{CACHE_DIR}/{file_name}");
    with_cache_lock(&cache_dir, file_name, || {
        reject_non_regular_file(&target, &label)?;
        match fs::remove_file(&target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("{label} を削除できません：{e}")),
        }
    })
}

/// Git リポジトリ内で `.cache/` が除外されていない・または追跡済みの場合に警告文を返す（作品ファイルは一切書き換えない）。
pub fn cache_gitignore_warning(root: &Path, file_name: &str) -> Option<String> {
    if validate_cache_file_name(file_name).is_err() {
        return None;
    }
    let inside = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
        .ok()
        .is_some_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true");
    if !inside {
        return None;
    }
    let rel = format!("{CACHE_DIR}/{file_name}");
    let tracked = Command::new("git")
        .current_dir(root)
        .args(["ls-files", "--error-unmatch", "--", &rel])
        .output()
        .ok()
        .is_some_and(|o| o.status.success());
    if tracked {
        return Some(format!(
            "{rel} が Git に追跡されています。.gitignore へ .cache/ を追加し、追跡から外すことをおすすめします"
        ));
    }
    let ignored = Command::new("git")
        .current_dir(root)
        .args(["check-ignore", "-q", "--", &rel])
        .output()
        .ok()
        .is_some_and(|o| o.status.success());
    if !ignored {
        return Some(
            ".cache/ が .gitignore に含まれていないため、AI の履歴やバッチ状態が Git にコミットされる恐れがあります"
                .to_owned(),
        );
    }
    None
}
