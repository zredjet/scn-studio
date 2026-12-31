//! 外部 CLI（Claude Code・Codex・AGY）を呼び出すための共通部品（T4-26、D094）。
//!
//! - PATH の補完（macOS の GUI アプリはシェルの PATH を受け継がないため、よく入る場所と CLI の隣のフォルダを足す）。
//! - Windows ではコンソールのウィンドウを出さず（`CREATE_NO_WINDOW`）、止めるときは子プロセスごと止める（`taskkill /T /F`）。
//! - Unix（macOS）でも独立プロセスグループ（`process_group(0)`）で起動し、キャンセル・タイムアウト・安全停止時に
//!   ラッパー配下の子プロセスごと停止する。
//! - 呼び出しごとに一意・非公開（Unix `0o700`）な空の作業フォルダおよび一時フォルダを `create_dir` で新規作成し
//!   （シンボリックリンクや既存ディレクトリは拒否）、終了時に自動削除する。
//! - 異なるプロバイダの API キー環境変数は遮断し、`NO_COLOR=1` でカラー制御文字を抑止する。
//! - 標準入力の配送エラー検出・上限付き非 UTF-8 安全な標準出力ストリーミング・上限超過後も EOF まで吸い上げる
//!   標準エラー回収・終端イベントからの固定期限管理を提供する。

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::client::{AiError, CallOptions, ChatRequest, Role};
use super::connection::Via;

/// 標準エラーや短いコマンド出力から保持する量の上限（超過分はパイプを閉じずに破棄する）。
pub(crate) const MAX_STDERR_BYTES: usize = 64 * 1024;
/// 標準出力の 1 行の最大バイト数。
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
/// 標準出力全体の最大バイト数。
const MAX_STREAM_BYTES: usize = 64 * 1024 * 1024;
/// 終わりの行を受け取った後、CLI が終わるのを待つ固定の上限時間。
pub(crate) const AFTER_RESULT: Duration = Duration::from_secs(2);
/// Windows の `CREATE_NO_WINDOW`（コンソールのウィンドウを出さない）。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// CLI に渡すモデル名を検証する（オプション注入や制御文字・改行の混入を防ぐ）。
pub(crate) fn validate_cli_model(model: &str) -> Result<(), AiError> {
    let model = model.trim();
    if model.is_empty() {
        return Ok(());
    }
    if model.starts_with('-') || model.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(AiError::Protocol(format!(
            "CLI のモデル名「{model}」は使えません（ハイフン始まり・空白・制御文字は指定できません）"
        )));
    }
    Ok(())
}

/// 実行ファイルとして使えるか（Unix では実行権限ビットも確認する）。
fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 相対パスを現在の作業ディレクトリ基準の絶対パスへ解決する（実行時に `current_dir` を切り替えても見失わないため）。
fn absolutize(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path
    }
}

/// Windows の `canonicalize` が返す `\\?\` プレフィックスを除く（`cmd.exe` が `PATH` で誤解釈するのを防ぐ）。
fn strip_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(s) = path.to_str()
            && let Some(stripped) = s.strip_prefix(r"\\?\")
        {
            return PathBuf::from(stripped);
        }
    }
    path
}

/// CLI の場所：書いた場所があればそこ（相対パスは絶対化。無ければ見つからない）、無ければ PATH とよく入る場所を探す。
pub(crate) fn find_cli_named(
    written: Option<&str>,
    unix_name: &str,
    win_names: &[&str],
) -> Option<PathBuf> {
    if let Some(path) = written.map(str::trim).filter(|p| !p.is_empty()) {
        let abs = absolutize(PathBuf::from(path));
        return abs.is_file().then_some(abs);
    }
    let names: &[&str] = if cfg!(windows) {
        win_names
    } else {
        &[unix_name]
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .filter(|d| !d.as_os_str().is_empty())
                .map(absolutize)
                .collect()
        })
        .unwrap_or_default();
    dirs.extend(known_dirs());
    dirs.iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| is_executable_file(path))
}

/// CLI とランタイムがよく入る場所。
pub(crate) fn known_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        let home = PathBuf::from(home);
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".claude/local"));
        dirs.push(home.join(".antigravity/antigravity/bin"));
        dirs.push(home.join(".npm-global/bin"));
        dirs.push(home.join(".volta/bin"));
        dirs.push(home.join(".cargo/bin"));
        if cfg!(windows) {
            dirs.push(home.join("AppData/Roaming/npm"));
            dirs.push(home.join("AppData/Local/Programs/Antigravity/bin"));
        }
    }
    if !cfg!(windows) {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
    }
    dirs
}

/// 別のプロバイダ向けの API キー環境変数が子 CLI プロセスへ漏れないように除去する。
fn scrub_unrelated_credentials(command: &mut Command, via: Via) {
    let remove: &[&str] = match via {
        Via::Api => &[],
        Via::ClaudeCode => &["OPENAI_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY"],
        Via::Codex => &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
        ],
        Via::Agy => &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "OPENAI_API_KEY",
        ],
    };
    for key in remove {
        command.env_remove(key);
    }
}

/// CLI を起動する `Command`：子の PATH の先に CLI のフォルダ（リンク先含む）とよく入る場所を足し、
/// 独立プロセスグループ（Unix）または `CREATE_NO_WINDOW`（Windows）で起動する。
pub(crate) fn command(cli: &Path, via: Via) -> Command {
    let cli_abs = absolutize(cli.to_path_buf());
    let mut command = Command::new(&cli_abs);
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = cli_abs.parent().filter(|d| !d.as_os_str().is_empty()) {
        dirs.push(dir.to_owned());
    }
    if let Some(dir) = std::fs::canonicalize(&cli_abs)
        .ok()
        .map(strip_verbatim)
        .and_then(|p| p.parent().map(Path::to_owned))
        .filter(|d| !d.as_os_str().is_empty())
    {
        dirs.push(dir);
    }
    dirs.extend(known_dirs());
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path).filter(|d| !d.as_os_str().is_empty()));
    }
    if let Ok(path) = std::env::join_paths(dirs) {
        command.env("PATH", path);
    }
    command.env("NO_COLOR", "1");
    command.env_remove("FORCE_COLOR");
    command.env_remove("CLICOLOR_FORCE");
    scrub_unrelated_credentials(&mut command, via);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub(crate) fn spawn_error(label: &str, cli: &Path, e: &std::io::Error) -> AiError {
    if e.kind() == std::io::ErrorKind::NotFound {
        AiError::Connect(format!(
            "{label} の CLI（{}）が見つかりません",
            cli.display()
        ))
    } else {
        AiError::Connect(format!(
            "{label} の CLI（{}）を起動できません：{e}",
            cli.display()
        ))
    }
}

/// CLI を止める。Windows では `taskkill /T /F`、Unix では独立プロセスグループ全体へ SIGKILL を送り、
/// ラッパー配下の子プロセスごと停止する。
pub(crate) fn stop(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(unix)]
    {
        let pgid = format!("-{}", child.id());
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &pgid])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// 出力が閉じた後、CLI が終わるのを少しだけ待つ（終わらなければ止める）。強制停止した場合は `false`。
pub(crate) fn wait_briefly(child: &mut Child) -> (bool, String) {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (status.success(), status.to_string()),
            Ok(None) if started.elapsed() > AFTER_RESULT => {
                stop(child);
                return (false, "止めました".to_owned());
            }
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => return (false, e.to_string()),
        }
    }
}

/// パイプを `limit` バイトまで保持しつつ、超過後もパイプを閉じずに EOF まで吸い上げる（`SIGPIPE` / `EPIPE` を防ぐ）。
fn read_bounded_and_drain(mut reader: impl Read, limit: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() < limit {
                    let take = n.min(limit - out.len());
                    if let Some(slice) = buf.get(..take) {
                        out.extend_from_slice(slice);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    out
}

/// 短い確認コマンド（`--version`・ログイン確認・モデル一覧など）の結果。
pub(crate) struct SimpleOutput {
    pub success: bool,
    pub status: String,
    pub stdout: String,
    pub stderr: String,
}

/// 短い確認コマンドを空の一時作業フォルダ＋タイムアウト付きで実行する。
pub(crate) fn run_output(
    cli: &Path,
    via: Via,
    args: &[&str],
    label: &str,
    timeout: Duration,
    max_stdout: usize,
) -> Result<SimpleOutput, AiError> {
    let work = WorkDir::new("scn-studio-cli-check")?;
    let mut child = command(cli, via)
        .args(args)
        .current_dir(work.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(label, cli, &e))?;
    let (out_tx, out_rx) = mpsc::channel::<String>();
    if let Some(stdout) = child.stdout.take() {
        thread::spawn(move || {
            let bytes = read_bounded_and_drain(stdout, max_stdout);
            let _ = out_tx.send(String::from_utf8_lossy(&bytes).into_owned());
        });
    }
    let (err_tx, err_rx) = mpsc::channel::<String>();
    if let Some(stderr) = child.stderr.take() {
        thread::spawn(move || {
            let bytes = read_bounded_and_drain(stderr, MAX_STDERR_BYTES);
            let _ = err_tx.send(String::from_utf8_lossy(&bytes).into_owned());
        });
    }
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out_rx.recv_timeout(AFTER_RESULT).unwrap_or_default();
                let stderr = err_rx.recv_timeout(AFTER_RESULT).unwrap_or_default();
                return Ok(SimpleOutput {
                    success: status.success(),
                    status: status.to_string(),
                    stdout,
                    stderr,
                });
            }
            Ok(None) if started.elapsed() > timeout => {
                stop(&mut child);
                return Err(AiError::Timeout);
            }
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                stop(&mut child);
                return Err(AiError::Connect(e.to_string()));
            }
        }
    }
}

/// `<cli> --version` を実行して先頭行を返す。
pub(crate) fn run_version(
    cli: &Path,
    via: Via,
    label: &str,
    timeout: Duration,
) -> Result<String, AiError> {
    let output = run_output(cli, via, &["--version"], label, timeout, MAX_STDERR_BYTES)?;
    let version = output
        .stdout
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned();
    if output.success && !version.is_empty() {
        Ok(version)
    } else {
        Err(AiError::Server(format!(
            "{label} の CLI（{}）がバージョンを返しませんでした（{}）",
            cli.display(),
            output.status
        )))
    }
}

/// 呼び出しごとに一意・非公開（Unix `0o700`）なディレクトリを `create_dir` で新規作成する（既存やシンボリックリンクは拒否）。
fn create_private_unique_dir(prefix: &str) -> Result<PathBuf, AiError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let base = std::env::temp_dir();
    for _ in 0..32 {
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u32(std::process::id());
        hasher.write_u64(seq);
        hasher.write_u128(nanos);
        let token = hasher.finish();
        let dir = base.join(format!("{prefix}-{}-{token:016x}", std::process::id()));
        #[cfg(unix)]
        let created = {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().mode(0o700).create(&dir)
        };
        #[cfg(not(unix))]
        let created = std::fs::create_dir(&dir);
        match created {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(AiError::Connect(format!(
                    "作業用のフォルダを作れません：{e}"
                )));
            }
        }
    }
    Err(AiError::Connect(
        "作業用のフォルダを一意に作れませんでした".to_owned(),
    ))
}

/// 呼び出しごとの一時ファイル（指示・JSON Schema 等）を置く非公開フォルダ。Drop で自動削除する。
pub(crate) struct TempDir(pub PathBuf);

impl TempDir {
    pub(crate) fn new(prefix: &str) -> Result<Self, AiError> {
        Ok(Self(create_private_unique_dir(prefix)?))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// CLI を動かす、呼び出しごとに新規作成される空の非公開作業フォルダ（Drop で自動削除する）。
/// 実行間でファイルが残留せず、既存ディレクトリやシンボリックリンクも辿らない。
pub(crate) struct WorkDir {
    _root: TempDir,
    work: PathBuf,
}

impl WorkDir {
    pub(crate) fn new(leaf_name: &str) -> Result<Self, AiError> {
        let root = TempDir::new("scn-studio-work")?;
        let work = root.0.join(leaf_name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&work)
                .map_err(|e| AiError::Connect(format!("作業用のフォルダを作れません：{e}")))?;
        }
        #[cfg(not(unix))]
        {
            std::fs::create_dir(&work)
                .map_err(|e| AiError::Connect(format!("作業用のフォルダを作れません：{e}")))?;
        }
        Ok(Self { _root: root, work })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.work
    }
}

fn messages_prompt(request: &ChatRequest) -> String {
    match request.messages.as_slice() {
        [only] if only.role == Role::User => only.content.clone(),
        messages => messages
            .iter()
            .map(|m| match m.role {
                Role::User => m.content.clone(),
                Role::Assistant => format!("（あなたの前の返事）\n{}", m.content),
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

/// 標準入力で渡す依頼（指示を別ファイルで渡す CLI 用）。`/` で始まるときは見出しを添えてスラッシュコマンド誤認を防ぐ。
pub fn cli_prompt(request: &ChatRequest) -> String {
    let prompt = messages_prompt(request);
    if prompt.trim_start().starts_with('/') {
        format!("依頼：\n{prompt}")
    } else {
        prompt
    }
}

/// 指示専用の引数を持たない CLI（Codex・AGY）向けに、指示と依頼を標準入力の 1 本にまとめる。
pub fn combined_prompt(request: &ChatRequest) -> String {
    let body = messages_prompt(request);
    match request.system.as_deref().map(str::trim) {
        Some(system) if !system.is_empty() => format!("【指示】\n{system}\n\n【依頼】\n{body}"),
        _ => cli_prompt(request),
    }
}

/// プレビュー表示用に 1 引数を整形する。
pub(crate) fn preview_arg(arg: &str) -> String {
    if arg.is_empty() {
        "\"\"".to_owned()
    } else if arg.contains([' ', '\t', '\n', '"', '\'']) {
        format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        arg.to_owned()
    }
}

/// ストリームの 1 行を読んだあとの指示。
pub(crate) enum LineAction {
    Continue,
    /// 終わりの行を受け取った（その後、固定期限内に閉じなければ止めて完了にする）。
    Terminal,
    /// 安全条件に反するため即時停止してエラーにする。
    Refuse(String),
}

/// ストリーム実行の終了状態。
pub(crate) struct StreamDone {
    pub success: bool,
    pub status: String,
    pub stderr: String,
    /// 標準入力への書き込みに失敗した場合の理由。
    pub stdin_error: Option<String>,
}

/// 1 行をバイト上限付き・非 UTF-8 安全（lossy）で読む。EOF なら `Ok(None)`。
fn read_line_lossy(
    reader: &mut BufReader<impl Read>,
    remaining_stream: &mut usize,
) -> Result<Option<String>, ()> {
    let mut line = Vec::new();
    let mut truncated = false;
    loop {
        let buf = match reader.fill_buf() {
            Ok([]) => {
                if line.is_empty() {
                    return Ok(None);
                }
                break;
            }
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(()),
        };
        let newline = buf.iter().position(|&b| b == b'\n');
        let consume = newline.map_or(buf.len(), |i| i + 1);
        let content_end = newline.unwrap_or(buf.len());
        if !truncated && let Some(chunk) = buf.get(..content_end) {
            let room = MAX_LINE_BYTES
                .saturating_sub(line.len())
                .min(*remaining_stream);
            let take = chunk.len().min(room);
            if let Some(slice) = chunk.get(..take) {
                line.extend_from_slice(slice);
                *remaining_stream = remaining_stream.saturating_sub(take);
            }
            if take < chunk.len() {
                truncated = true;
            }
        }
        reader.consume(consume);
        if newline.is_some() {
            break;
        }
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(Some(String::from_utf8_lossy(&line).into_owned()))
}

/// CLI プロセスを起動し、標準入力を送り、標準出力を行単位で読みながらキャンセル・タイムアウト・強制停止を管理する。
#[allow(clippy::too_many_arguments)]
pub(crate) fn stream_lines(
    cli: &Path,
    via: Via,
    label: &str,
    args: &[String],
    work: &Path,
    stdin_bytes: Vec<u8>,
    options: &CallOptions,
    cancel: &AtomicBool,
    on_line: &mut dyn FnMut(&str) -> LineAction,
) -> Result<StreamDone, AiError> {
    let mut child = command(cli, via)
        .args(args)
        .current_dir(work)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(label, cli, &e))?;
    // 依頼を書いて閉じる（読み終える前に応答を書く CLI でも詰まらないよう、別のスレッドで実行し成否を受け取る）。
    let (stdin_tx, stdin_rx) = mpsc::channel::<Result<(), String>>();
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            let res = stdin
                .write_all(&stdin_bytes)
                .and_then(|()| stdin.flush())
                .map_err(|e| e.to_string());
            let _ = stdin_tx.send(res);
        });
    } else {
        let _ = stdin_tx.send(Ok(()));
    }
    let (tx, rx) = mpsc::channel::<String>();
    if let Some(stdout) = child.stdout.take() {
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut remaining = MAX_STREAM_BYTES;
            while let Ok(Some(line)) = read_line_lossy(&mut reader, &mut remaining) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    // 標準エラーは上限まで保持しつつ EOF まで吸い上げる（パイプ早期クローズによる SIGPIPE を防ぐ）。
    let (err_tx, err_rx) = mpsc::channel::<String>();
    if let Some(err) = child.stderr.take() {
        thread::spawn(move || {
            let bytes = read_bounded_and_drain(err, MAX_STDERR_BYTES);
            let _ = err_tx.send(String::from_utf8_lossy(&bytes).into_owned());
        });
    }
    let mut terminal_at: Option<Instant> = None;
    let after_limit = AFTER_RESULT.min(options.idle_timeout);
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            stop(&mut child);
            return Err(AiError::Cancelled);
        }
        if let Some(done_at) = terminal_at
            && done_at.elapsed() >= after_limit
        {
            stop(&mut child);
            break;
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                // 終端イベント受信後の余分な出力で期限を延長させない。
                if terminal_at.is_some() {
                    continue;
                }
                last = Instant::now();
                match on_line(&line) {
                    LineAction::Continue => {}
                    LineAction::Terminal => terminal_at = Some(Instant::now()),
                    LineAction::Refuse(message) => {
                        stop(&mut child);
                        return Err(AiError::Server(message));
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if terminal_at.is_none() && last.elapsed() > options.idle_timeout {
                    stop(&mut child);
                    return Err(AiError::Timeout);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let (success, status) = wait_briefly(&mut child);
    let stderr = err_rx
        .recv_timeout(AFTER_RESULT)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let stdin_error = match stdin_rx.recv_timeout(Duration::from_millis(200)) {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(e),
        Err(_) => Some("標準入力への書き込みが完了しませんでした".to_owned()),
    };
    Ok(StreamDone {
        success,
        status,
        stderr,
        stdin_error,
    })
}
