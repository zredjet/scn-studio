//! タスクごとの接続先ルーティング（個別上書き → 一括 → タスク定義 → 既定 → 自動フォールバック）。

use std::collections::BTreeSet;

use super::{
    CLOUD_CONNECTION, Connection, DEFAULT_CONNECTION, MachineSettings, TaskConnectionSource,
    broken_connection_error, effective_decls, effective_decls_excluding, is_placeholder_model,
    reject_placeholder_model, resolve, resolve_for_models,
};
use crate::ai::keys::KeyStore;
use crate::ai::task::AiTask;
use crate::project::{AiConnectionDecl, Settings};

/// 接続先 1 件が自動フォールバック候補としてそのまま呼べるか。
/// キーチェーンの読み取りに失敗した場合は `Err` を返し、「キーなし」と混同しない。
fn connection_ready_state(conn: &Connection, keys: Option<&dyn KeyStore>) -> Result<bool, String> {
    if !conn.allowed || is_placeholder_model(&conn.model) {
        return Ok(false);
    }
    if conn.via.is_cli() {
        return Ok(true);
    }
    if conn.needs_key() {
        if let Some(store) = keys {
            let has_key = store
                .get(&conn.endpoint)
                .map_err(|e| e.to_string())?
                .is_some();
            if !has_key {
                return Ok(false);
            }
            if conn.cloud && conn.base_url.starts_with("http://") {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    if conn.cloud && conn.base_url.starts_with("http://") {
        // http:// のクラウドにキーが入っている場合は送信時に Insecure で必ず失敗するため候補から外す。
        if let Some(store) = keys
            && store.get(&conn.endpoint).ok().flatten().is_some()
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 設定済みでそのまま呼び出せる接続先の名前を集める（自動フォールバックの判定に使う。D093）。
/// `keys` が `Some` のときは、キーが必須の接続先（Anthropic の API）でキーチェーンにキーがあるかも確かめる。
pub fn ready_connections_excluding(
    project_decls: &[AiConnectionDecl],
    broken: &[String],
    machine: &MachineSettings,
    keys: Option<&dyn KeyStore>,
) -> BTreeSet<String> {
    let decls = effective_decls_excluding(project_decls, broken);
    let mut ready = BTreeSet::new();
    for decl in &decls {
        let Ok(conn) = resolve(decl, machine) else {
            continue;
        };
        if connection_ready_state(&conn, keys).unwrap_or(false) {
            ready.insert(conn.name);
        }
    }
    ready
}

/// 設定済みでそのまま呼び出せる接続先の名前を集める（自動フォールバックの判定に使う。D093）。
pub fn ready_connections(
    project_decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    keys: Option<&dyn KeyStore>,
) -> BTreeSet<String> {
    ready_connections_excluding(project_decls, &[], machine, keys)
}

/// 自動フォールバック先を選ぶ：`local`（ローカル）→ そのほかのローカル/LAN →（`local_only` でなければ）`cloud` → そのほか。
fn pick_fallback<'a>(
    decls: &'a [AiConnectionDecl],
    machine: &MachineSettings,
    ready: &BTreeSet<String>,
    local_only: bool,
) -> Option<&'a str> {
    if ready.is_empty() {
        return None;
    }
    if ready.contains(DEFAULT_CONNECTION)
        && decls
            .iter()
            .find(|d| d.name == DEFAULT_CONNECTION)
            .is_some_and(|d| resolve(d, machine).is_ok_and(|c| !c.cloud))
    {
        return Some(DEFAULT_CONNECTION);
    }
    if let Some(d) = decls
        .iter()
        .find(|d| ready.contains(&d.name) && resolve(d, machine).is_ok_and(|c| !c.cloud))
    {
        return Some(&d.name);
    }
    if local_only {
        return None;
    }
    if ready.contains(CLOUD_CONNECTION) && decls.iter().any(|d| d.name == CLOUD_CONNECTION) {
        return Some(CLOUD_CONNECTION);
    }
    decls
        .iter()
        .find(|d| ready.contains(&d.name))
        .map(|d| d.name.as_str())
}

/// 作品に宣言があるときは作品の宣言から既定を選び、1件も宣言が無いときだけ組み込み（`local`）を使う（D093）。
pub fn effective_default_connection<'a>(
    project_decls: &'a [AiConnectionDecl],
    eff_decls: &'a [AiConnectionDecl],
    machine: &MachineSettings,
) -> Option<&'a str> {
    if !project_decls.is_empty() {
        default_connection(project_decls, machine)
    } else {
        default_connection(eff_decls, machine)
    }
}

/// タスクの接続先を解決する内部実装。
/// - 明示的な端末上書き（個別・一括）はキーチェーンを走査せず即座に解決する（仮モデル名は拒否）。
/// - 定義どおりのときは、まず本来の接続先だけを確かめ、未設定（モデル未設定・仮モデル・キー不足・送信無効）のときだけ
///   フォールバックする。未定義名・破損定義・不正 URL・キーチェーン読取失敗では黙ってフォールバックしない。
/// - 送信無効（`!allowed`）のクラウドからは別のクラウドへフォールバックしない（ローカルのみ）。
#[allow(clippy::too_many_arguments)]
fn resolve_task_connection(
    project_decls: &[AiConnectionDecl],
    broken: &[String],
    machine: &MachineSettings,
    keys: Option<&dyn KeyStore>,
    precomputed_ready: Option<&BTreeSet<String>>,
    task: &AiTask,
) -> (Result<Connection, String>, Option<TaskConnectionSource>) {
    let decls = effective_decls_excluding(project_decls, broken);
    if let Some(name) = machine.task_connection_override(&task.id) {
        if broken.iter().any(|b| b == name) {
            return (
                Err(broken_connection_error(name)),
                Some(TaskConnectionSource::Machine),
            );
        }
        let res = decls
            .iter()
            .find(|d| d.name == name)
            .ok_or_else(|| {
                format!(
                    "この端末でタスク「{}」に選んだ接続先「{name}」がありません（AI実行の画面で選び直します）",
                    task.name
                )
            })
            .and_then(|decl| resolve(decl, machine))
            .and_then(reject_placeholder_model);
        return (res, Some(TaskConnectionSource::Machine));
    }
    if let Some(name) = machine.active_connection() {
        if broken.iter().any(|b| b == name) {
            return (
                Err(broken_connection_error(name)),
                Some(TaskConnectionSource::Global),
            );
        }
        let res = decls
            .iter()
            .find(|d| d.name == name)
            .ok_or_else(|| {
                format!(
                    "この端末の一括の接続先「{name}」がありません（環境設定かタイトルバーで選び直します）"
                )
            })
            .and_then(|decl| resolve(decl, machine))
            .and_then(reject_placeholder_model);
        return (res, Some(TaskConnectionSource::Global));
    }
    let (primary_name, primary_source) = match task.model.as_deref() {
        Some(name) => (name, TaskConnectionSource::Task),
        None => match effective_default_connection(project_decls, &decls, machine) {
            Some(name) => (name, TaskConnectionSource::Default),
            None => return (Err("AI の接続先がありません".to_owned()), None),
        },
    };
    if broken.iter().any(|b| b == primary_name) {
        return (
            Err(broken_connection_error(primary_name)),
            Some(primary_source),
        );
    }
    let Some(primary_decl) = decls.iter().find(|d| d.name == primary_name) else {
        return (
            Err(format!(
                "{} の接続先「{primary_name}」がありません",
                task.path
            )),
            Some(primary_source),
        );
    };
    let (fallback_reason, primary_fallback_result) = match resolve(primary_decl, machine) {
        Ok(conn) => {
            if is_placeholder_model(&conn.model) {
                (Some(false), reject_placeholder_model(conn))
            } else if !conn.allowed {
                // 送信無効のクラウドからは、別のクラウドへ勝手に切り替えずローカルのみ候補にする。
                (Some(conn.cloud), Ok(conn))
            } else if conn.needs_key() {
                match keys {
                    Some(store) => match store.get(&conn.endpoint) {
                        Ok(Some(_)) => return (Ok(conn), Some(primary_source)),
                        Ok(None) => (Some(false), Ok(conn)),
                        // キーチェーンのアクセスエラーは「キーなし」と混同して別接続先へ切り替えない。
                        Err(e) => return (Err(e.to_string()), Some(primary_source)),
                    },
                    None => {
                        if let Some(ready) = precomputed_ready
                            && !ready.contains(primary_name)
                        {
                            (Some(false), Ok(conn))
                        } else {
                            return (Ok(conn), Some(primary_source));
                        }
                    }
                }
            } else {
                return (Ok(conn), Some(primary_source));
            }
        }
        Err(err) => {
            // model 未設定のときだけ自動フォールバックの対象にする（不正 URL や未知 provider はそのままエラー）。
            if resolve_for_models(primary_decl, machine).is_ok() {
                (Some(false), Err(err))
            } else {
                return (Err(err), Some(primary_source));
            }
        }
    };
    if let Some(local_only) = fallback_reason {
        let computed;
        let ready = match precomputed_ready {
            Some(r) => r,
            None => {
                computed = ready_connections_excluding(project_decls, broken, machine, keys);
                &computed
            }
        };
        if let Some(fallback_name) = pick_fallback(&decls, machine, ready, local_only)
            && let Some(decl) = decls.iter().find(|d| d.name == fallback_name)
            && let Ok(conn) = resolve(decl, machine).and_then(reject_placeholder_model)
        {
            return (Ok(conn), Some(TaskConnectionSource::Fallback));
        }
    }
    (primary_fallback_result, Some(primary_source))
}

/// タスクに使う接続先と、どこで決めたかを返す（D093。あらかじめ計算した `ready` を使って一覧を高速化する用）。
pub fn task_connection_resolved_for(
    settings: &Settings,
    machine: &MachineSettings,
    ready: &BTreeSet<String>,
    task: &AiTask,
) -> (Result<Connection, String>, Option<TaskConnectionSource>) {
    resolve_task_connection(
        &settings.ai,
        &settings.broken_ai,
        machine,
        None,
        Some(ready),
        task,
    )
}

/// タスクに使う接続先と、どこで決めたかを返す（D093）。
pub fn task_connection_resolved(
    project_decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    ready: &BTreeSet<String>,
    task: &AiTask,
) -> (Result<Connection, String>, Option<TaskConnectionSource>) {
    resolve_task_connection(project_decls, &[], machine, None, Some(ready), task)
}

/// タスクに使う接続先の名前と、どこで決めたか（設定のみを見る版。キーチェーンの有無は調べない。T4-1、D093）。
pub fn task_connection_name(
    decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    task: &AiTask,
) -> Option<(String, TaskConnectionSource)> {
    let (res, source) = resolve_task_connection(decls, &[], machine, None, None, task);
    match (res, source) {
        (Ok(conn), Some(source)) => Some((conn.name, source)),
        (Err(_), Some(TaskConnectionSource::Machine)) => machine
            .task_connection_override(&task.id)
            .map(|n| (n.to_owned(), TaskConnectionSource::Machine)),
        (Err(_), Some(TaskConnectionSource::Global)) => machine
            .active_connection()
            .map(|n| (n.to_owned(), TaskConnectionSource::Global)),
        (Err(_), Some(TaskConnectionSource::Task)) => {
            task.model.clone().map(|n| (n, TaskConnectionSource::Task))
        }
        (Err(_), Some(TaskConnectionSource::Default)) => {
            let eff = effective_decls(decls);
            effective_default_connection(decls, &eff, machine)
                .map(|n| (n.to_owned(), TaskConnectionSource::Default))
        }
        _ => None,
    }
}

/// タスクに使う接続先（設定のみを見る版。キーチェーンの有無は調べない。アプリ実行は [`task_connection_for`] を使う）。
pub fn task_connection(
    decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    task: &AiTask,
) -> Result<Connection, String> {
    resolve_task_connection(decls, &[], machine, None, None, task).0
}

/// キーチェーンの登録状況と破損宣言も踏まえてタスクの接続先を解決する（アプリ実行用。D093）。
pub fn task_connection_for(
    settings: &Settings,
    machine: &MachineSettings,
    keys: &dyn KeyStore,
    task: &AiTask,
) -> Result<(Connection, TaskConnectionSource), String> {
    let (res, source) = resolve_task_connection(
        &settings.ai,
        &settings.broken_ai,
        machine,
        Some(keys),
        None,
        task,
    );
    res.map(|c| (c, source.unwrap_or(TaskConnectionSource::Default)))
}

/// キーチェーンの登録状況も踏まえてタスクの接続先を解決する（D093）。
pub fn task_connection_with_keys(
    decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    keys: &dyn KeyStore,
    task: &AiTask,
) -> Result<(Connection, TaskConnectionSource), String> {
    let (res, source) = resolve_task_connection(decls, &[], machine, Some(keys), None, task);
    res.map(|c| (c, source.unwrap_or(TaskConnectionSource::Default)))
}

/// 既定の接続先：`[ai.local]` があればそれ、無ければ最初のローカルの接続先、無ければ最初の接続先。
pub fn default_connection<'a>(
    decls: &'a [AiConnectionDecl],
    machine: &MachineSettings,
) -> Option<&'a str> {
    if let Some(local) = decls.iter().find(|d| d.name == DEFAULT_CONNECTION) {
        return Some(&local.name);
    }
    decls
        .iter()
        .find(|d| resolve(d, machine).is_ok_and(|c| !c.cloud))
        .or_else(|| decls.first())
        .map(|d| d.name.as_str())
}
