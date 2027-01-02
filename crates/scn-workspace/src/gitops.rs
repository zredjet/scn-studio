//! Git の操作（T3-9、D070）：自律の大きな実行を、作品フォルダの Git のブランチ（`ai/<タスク>-<日時>`）で行い、
//! 人が確認してから取り込む。依存を足さずに `git` コマンドを呼ぶ。

use std::path::Path;
use std::process::Command;

use serde::Serialize;

/// Git の 1 コミットの概要（ファイル履歴比較用。T5-11、D099）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GitCommit {
    pub hash: String,
    pub short_hash: String,
    pub date: String,
    pub author: String,
    pub subject: String,
}

/// Windows 予約デバイス名（拡張子を除いた語幹で大文字小文字を区別しない）。
fn is_windows_reserved_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// 作品フォルダからの相対パスとして安全か検証する（フラグ注入・パススペック・トラバーサル・制御文字・Windows非互換を拒否）。
pub fn validate_rel_path(rel_path: &str) -> Result<String, String> {
    if rel_path.is_empty()
        || rel_path != rel_path.trim()
        || rel_path.starts_with('/')
        || rel_path.starts_with('\\')
        || rel_path.starts_with('-')
        || rel_path.contains(['\\', ':', '*', '?', '[', ']'])
        || rel_path.chars().any(char::is_control)
    {
        return Err(format!("安全でないファイルパスです：{rel_path}"));
    }
    for comp in rel_path.split('/') {
        if comp.is_empty()
            || comp == "."
            || comp == ".."
            || comp.ends_with(['.', ' '])
            || is_windows_reserved_name(comp)
        {
            return Err(format!("安全でないファイルパスです：{rel_path}"));
        }
    }
    Ok(rel_path.to_owned())
}

/// コミットハッシュ（4〜64 桁の 16 進文字のみ）を検証する（ref/フラグ注入防止）。
pub fn validate_commit_hash(rev: &str) -> Result<(), String> {
    if !(4..=64).contains(&rev.len()) || !rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("不正なコミットIDです：{rev}"));
    }
    Ok(())
}

/// 履歴読み取りの最大ファイルサイズ（16 MiB）。
const MAX_HISTORY_BYTES: usize = 16 * 1024 * 1024;

/// `git` を作品フォルダで実行し、標準出力を返す。失敗したら標準エラー（無ければ終了の様子）。
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("git を実行できません：{e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_owned())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if err.is_empty() {
            format!("git {} が失敗しました（{}）", args.join(" "), output.status)
        } else {
            err
        })
    }
}

/// 作品フォルダが Git の作業ツリーの中か。
pub fn is_repo(root: &Path) -> bool {
    git(root, &["rev-parse", "--is-inside-work-tree"]).is_ok_and(|out| out == "true")
}

/// 今のブランチ。
pub fn current_branch(root: &Path) -> Result<String, String> {
    git(root, &["rev-parse", "--abbrev-ref", "HEAD"])
}

/// 作品フォルダの中の、コミットしていない変更（`git status --porcelain` の行）。
pub fn uncommitted(root: &Path) -> Result<Vec<String>, String> {
    Ok(git(root, &["status", "--porcelain", "--", "."])?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect())
}

/// ブランチがあるか。
pub fn branch_exists(root: &Path, name: &str) -> bool {
    git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{name}"),
        ],
    )
    .is_ok()
}

/// ブランチの名前（`branch` のひな形の `{task}`・`{date}` を埋める。あれば `-2`・`-3` を足す）。
pub fn branch_name(root: &Path, template: &str, task: &str, date: &str) -> String {
    let base = template.replace("{task}", task).replace("{date}", date);
    let mut name = base.clone();
    let mut n = 2;
    while branch_exists(root, &name) {
        name = format!("{base}-{n}");
        n += 1;
    }
    name
}

/// 新しいブランチを今のコミットから作り、切り替える。
pub fn start_branch(root: &Path, name: &str) -> Result<(), String> {
    git(root, &["switch", "-c", name]).map(|_| ())
}

/// ブランチを切り替える。
pub fn switch(root: &Path, name: &str) -> Result<(), String> {
    git(root, &["switch", name]).map(|_| ())
}

/// Git の名前とメールアドレスが両方とも設定されていなければ、`scn-studio` の名前を使う引数。
fn identity(root: &Path) -> Vec<&'static str> {
    let set = |key: &str| git(root, &["config", key]).is_ok_and(|v| !v.is_empty());
    if set("user.name") && set("user.email") {
        Vec::new()
    } else {
        vec![
            "-c",
            "user.name=scn-studio",
            "-c",
            "user.email=scn-studio@localhost",
        ]
    }
}

/// 作品フォルダの変更をすべてコミットする（変更が無ければ何もしないで `false`）。Git の名前が設定されていなければ、
/// `scn-studio` の名前でコミットする。
pub fn commit_all(root: &Path, message: &str) -> Result<bool, String> {
    git(root, &["add", "-A", "--", "."])?;
    commit_staged(root, message)
}

/// 指定したファイル（作品フォルダからの相対パス）の変更だけをコミットする（変更が無ければ `false`）。ほかの
/// ファイルの変更は、ステージにあっても入れない。無いファイルは飛ばす。
pub fn commit_paths(root: &Path, paths: &[String], message: &str) -> Result<bool, String> {
    let paths: Vec<String> = paths
        .iter()
        .filter(|p| root.join(p.as_str()).is_file())
        .cloned()
        .collect();
    if paths.is_empty() {
        return Ok(false);
    }
    let mut add: Vec<&str> = vec!["add", "--"];
    add.extend(paths.iter().map(String::as_str));
    git(root, &add)?;
    let mut changed: Vec<&str> = vec!["diff", "--cached", "--quiet", "--"];
    changed.extend(paths.iter().map(String::as_str));
    if git(root, &changed).is_ok() {
        return Ok(false);
    }
    let mut args = identity(root);
    args.extend(["commit", "-m", message, "--only", "--"]);
    args.extend(paths.iter().map(String::as_str));
    git(root, &args).map(|_| true)
}

fn commit_staged(root: &Path, message: &str) -> Result<bool, String> {
    if git(root, &["diff", "--cached", "--quiet"]).is_ok() {
        return Ok(false);
    }
    let mut args = identity(root);
    args.extend(["commit", "-m", message]);
    git(root, &args).map(|_| true)
}

/// ブランチと基のブランチの差分のあらまし（`git diff --stat 基...ブランチ`）と、差分の本文。
pub fn diff(root: &Path, base: &str, branch: &str) -> Result<(String, String), String> {
    let range = format!("{base}...{branch}");
    Ok((
        git(root, &["diff", "--stat", &range])?,
        git(root, &["diff", &range])?,
    ))
}

/// ブランチを今のブランチに取り込む（マージのコミットを作る）。競合して取り込めなければ、取り込みをやめて
/// （`git merge --abort`）、作業ツリーを元に戻す。
pub fn merge(root: &Path, branch: &str) -> Result<(), String> {
    let mut args = identity(root);
    args.extend(["merge", "--no-ff", "--no-edit", branch]);
    git(root, &args)
        .map(|_| ())
        .map_err(|e| match git(root, &["merge", "--abort"]) {
            Ok(_) => format!("{e}\n（取り込みをやめて、元に戻しました）"),
            Err(_) => e,
        })
}

/// ブランチを消す（取り込まずに捨てる）。
pub fn delete_branch(root: &Path, branch: &str) -> Result<(), String> {
    git(root, &["branch", "-D", branch]).map(|_| ())
}

/// AI のブランチ（`ai/` で始まるもの）。
pub fn ai_branches(root: &Path) -> Result<Vec<String>, String> {
    Ok(git(
        root,
        &["branch", "--list", "ai/*", "--format=%(refname:short)"],
    )?
    .lines()
    .filter(|l| !l.trim().is_empty())
    .map(str::to_owned)
    .collect())
}

/// 指定ファイルの Git コミット履歴を新しい順に返す（最大 `limit` 件、既定上限 100。T5-11、D099）。
/// `--literal-pathspecs` を指定し、ファイルが存在したコミット（削除コミットを除外する `--diff-filter=d`）のみを返す。
pub fn file_history(root: &Path, rel_path: &str, limit: usize) -> Result<Vec<GitCommit>, String> {
    let safe_path = validate_rel_path(rel_path)?;
    // 未コミット（unborn HEAD）のリポジトリだけはエラーにせず空配列を返す。
    let has_head = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--verify", "--quiet", "HEAD"])
        .output()
        .map_err(|e| format!("git を実行できません：{e}"))?
        .status
        .success();
    if !has_head {
        return Ok(Vec::new());
    }
    let count = limit.clamp(1, 100).to_string();
    let output = Command::new("git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args([
            "log",
            "-n",
            &count,
            "--diff-filter=d",
            "--format=%H%x1f%h%x1f%cs%x1f%an%x1f%s",
            "--",
            &safe_path,
        ])
        .output()
        .map_err(|e| format!("git を実行できません：{e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            format!("git log が失敗しました（{}）", output.status)
        } else {
            err
        });
    }
    let out = String::from_utf8_lossy(&output.stdout);
    let mut commits = Vec::new();
    for line in out.lines() {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(5, '\x1f');
        let (Some(hash), Some(short_hash), Some(date), Some(author), Some(subject)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        if validate_commit_hash(hash).is_err() {
            continue;
        }
        commits.push(GitCommit {
            hash: hash.to_owned(),
            short_hash: short_hash.to_owned(),
            date: date.to_owned(),
            author: author.to_owned(),
            subject: subject.to_owned(),
        });
    }
    Ok(commits)
}

/// 指定コミット時点の通常ファイル全文をそのまま返す（末尾改行を落とさない。T5-11、D099）。
/// - `rev` は実在するコミットオブジェクトであることを検証（ブランチ名やツリーオブジェクトを拒否）。
/// - `<rev>:./<safe_path>` で `-C <root>` 基準に固定（親リポジトリの同名ファイル漏洩を防止）。
/// - `ls-tree` で通常ファイル（モード `100644`/`100755`、シンボリックリンク `120000` やツリーを拒否）を確認し、
///   `cat-file blob` で `textconv` フィルタを経由せず生バイトを読む。
pub fn file_at_commit(root: &Path, rev: &str, rel_path: &str) -> Result<String, String> {
    validate_commit_hash(rev)?;
    let safe_path = validate_rel_path(rel_path)?;
    // 1. rev が実在するコミットオブジェクトであり、16進ブランチ名ではなくオブジェクトIDに解決されることを確認する。
    let resolved_hash = git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ],
    )
    .map_err(|_| format!("指定されたコミットが見つかりません（{rev}）"))?;
    if !resolved_hash
        .to_ascii_lowercase()
        .starts_with(&rev.to_ascii_lowercase())
    {
        return Err(format!("コミットハッシュとして認識できません（{rev}）"));
    }
    // 2. 指定パスがそのコミット時点で通常ファイル（100644/100755）であることを確認する。
    let tree_out = Command::new("git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args(["ls-tree", "--", &resolved_hash, &safe_path])
        .output()
        .map_err(|e| format!("git を実行できません：{e}"))?;
    if !tree_out.status.success() {
        let err = String::from_utf8_lossy(&tree_out.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            format!("指定コミットのファイルを確認できません（{rev}:{safe_path}）")
        } else {
            err
        });
    }
    let tree_text = String::from_utf8_lossy(&tree_out.stdout);
    let tree_line = tree_text
        .lines()
        .next()
        .ok_or_else(|| format!("指定コミットに {safe_path} は存在しません"))?;
    if !(tree_line.starts_with("100644 blob ") || tree_line.starts_with("100755 blob ")) {
        return Err(format!(
            "指定コミットの {safe_path} は通常ファイルではないため読めません"
        ));
    }
    // 3. `-C <root>` 基準の `./` アンカー付きでサイズを検証し、`cat-file blob` で生内容を読む。
    let spec = format!("{resolved_hash}:./{safe_path}");
    let size_str = git(root, &["cat-file", "-s", &spec])
        .map_err(|_| format!("指定コミットのファイルサイズを取得できません（{spec}）"))?;
    let size = size_str
        .trim()
        .parse::<usize>()
        .map_err(|_| "ファイルサイズを解釈できません".to_owned())?;
    if size > MAX_HISTORY_BYTES {
        return Err(format!(
            "ファイルが大きすぎるため履歴比較できません（上限 {} MiB）",
            MAX_HISTORY_BYTES / (1024 * 1024)
        ));
    }
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["cat-file", "blob", &spec])
        .output()
        .map_err(|e| format!("git を実行できません：{e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            format!("指定コミットのファイルを読めません（{spec}）")
        } else {
            err
        });
    }
    String::from_utf8(output.stdout)
        .map_err(|_| format!("{spec} は UTF-8 のテキストではありません"))
}

/// 日時の文字列（`20261008-1205`。協定世界時）。
pub fn date_stamp() -> String {
    let now = scn_lang::provenance::now();
    // `2026-10-08T12:05:00Z` から。
    let digits: String = now.chars().filter(char::is_ascii_digit).collect();
    let date = digits.get(..8).unwrap_or_default();
    let time = digits.get(8..12).unwrap_or_default();
    format!("{date}-{time}")
}
