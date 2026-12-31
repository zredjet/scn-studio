//! タスクごとの接続先ルーティング（個別上書き［接続先／役割］→ 一括 → 役割プロファイル → タスク定義 → 既定 → 自動フォールバック。T6-07、D104）。

use std::collections::BTreeSet;

use super::{
    CLOUD_CONNECTION, Connection, DEFAULT_CONNECTION, MachineSettings, ModelRole,
    TaskConnectionSource, TaskTargetOverride, broken_connection_error, effective_decls,
    effective_decls_excluding, is_placeholder_model, reject_placeholder_model, resolve,
    resolve_for_models, resolve_with_role_overlay,
};
use crate::ai::keys::KeyStore;
use crate::ai::task::{AiTask, TaskLevel, TaskOutput};
use crate::project::{AiConnectionDecl, Settings};

/// タスク接続先解決の詳細結果（T6-07、D104）。
#[derive(Debug, Clone)]
pub struct ResolvedTaskConnection {
    pub connection: Result<Connection, String>,
    pub source: Option<TaskConnectionSource>,
    pub default_role: ModelRole,
    pub effective_role: Option<ModelRole>,
    pub role_override: Option<ModelRole>,
}

/// タスク種別に対する既定の役割プロファイルを決定する（全 31 組み込みタスク＋独自タスク対応。T6-07・T6-11・T6-12、D104・D105）。
/// 組み込み ID のタスクでも、作品側の `ai/*.yaml` で `output` が大きく書き換えられていれば出力種別から分類する。
pub fn default_role_for_task(task: &AiTask) -> ModelRole {
    match (task.id.as_str(), task.output) {
        // 高速（軽量要約・表記・分類・言い換え・問い返し）
        ("scene_summary", TaskOutput::Summary)
        | ("wording_check", TaskOutput::Findings)
        | ("idea_sort", TaskOutput::Ideas)
        | ("rephrase", TaskOutput::Diff)
        | ("concept_questions", TaskOutput::Findings)
        | ("character_questions", TaskOutput::EntryQuestions) => ModelRole::Fast,

        // 精密（口調・設定矛盾・構造点検・影響スキャン・一括見直し・指摘/診断修正）
        ("tone_check", TaskOutput::Findings)
        | ("setting_check", TaskOutput::Findings)
        | ("thin_branches", TaskOutput::Findings)
        | ("plot_review", TaskOutput::Findings)
        | ("character_impact_scan", TaskOutput::ImpactFindings)
        | ("character_overhaul", TaskOutput::FieldCandidates)
        | ("impact_fix_scene", TaskOutput::Diff)
        | ("finding_fix_scene", TaskOutput::Diff) => ModelRole::Precise,

        // 執筆（本文下書き・続き・掛け合い・あらすじ・ネタ出し・案出し・カード案・分岐案・企画/設定下書き）
        ("draft_stub", TaskOutput::Draft)
        | ("draft_chapter", TaskOutput::Draft)
        | ("continue_scene", TaskOutput::ContinuationCandidates)
        | ("draft_plot", TaskOutput::Plot)
        | ("plot_sync", TaskOutput::Plot)
        | ("plot_alternatives", TaskOutput::PlotCandidates)
        | ("route_skeleton", TaskOutput::Draft)
        | ("branch_ideas", TaskOutput::Proposals)
        | ("idea_brainstorm", TaskOutput::IdeaCandidates)
        | ("character_dialogue", TaskOutput::Dialogue)
        | ("character_candidates", TaskOutput::FieldCandidates)
        | ("character_from_answers", TaskOutput::FieldCandidates)
        | ("character_dialogue_reflect", TaskOutput::FieldCandidates)
        | ("draft_concept", TaskOutput::Concept)
        | ("draft_entries", TaskOutput::Entries)
        | ("translate_scene", TaskOutput::Translations)
        | ("acting_notes", TaskOutput::ActingNotes) => ModelRole::Writing,

        // カスタムタスクまたは出力変更済みタスクは出力形式・段階から決定的に分類する。
        (_, TaskOutput::Summary | TaskOutput::Ideas | TaskOutput::EntryQuestions) => {
            ModelRole::Fast
        }
        (_, TaskOutput::Findings | TaskOutput::ImpactFindings) => ModelRole::Precise,
        (_, TaskOutput::Diff) if task.level == TaskLevel::Review => ModelRole::Precise,
        _ => ModelRole::Writing,
    }
}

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
/// `keys` が `Some` のときは、キーが必須の接続先（Anthropic の API）でキーチェーンにキーがあるかも確認する。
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

fn resolve_role_entry(
    decls: &[AiConnectionDecl],
    broken: &[String],
    machine: &MachineSettings,
    keys: Option<&dyn KeyStore>,
    role: ModelRole,
    required: bool,
) -> Option<Result<Connection, String>> {
    let profile = match machine.role_profile(role) {
        Some(p) => p,
        None if required => {
            return Some(Err(format!(
                "この端末で選んだ役割「{}」に接続先が割り当てられていません（環境設定の「AIの接続」で設定するか、個別設定を解除します）",
                role.label()
            )));
        }
        None => return None,
    };
    let name = profile.connection_name()?;
    if broken.iter().any(|b| b == name) {
        return Some(Err(broken_connection_error(name)));
    }
    let Some(decl) = decls.iter().find(|d| d.name == name) else {
        return Some(Err(format!(
            "役割「{}」に選んだ接続先「{name}」がこの作品にありません（環境設定の「AIの接続」で選び直します）",
            role.label()
        )));
    };
    let conn = match resolve_with_role_overlay(decl, machine, role, profile) {
        Ok(c) => c,
        Err(e) => return Some(Err(e)),
    };
    // キーチェーン読取失敗時は fail-closed として返す（キー未設定時は呼び出し側・一覧の needs_key/NoKey で扱う）。
    if conn.needs_key()
        && conn.allowed
        && let Some(store) = keys
        && let Err(e) = store.get(&conn.endpoint)
    {
        return Some(Err(e.to_string()));
    }
    Some(Ok(conn))
}

/// タスクの接続先を解決する内部実装。
/// - 優先順位：個別タスク上書き（接続先または役割）→ 一括接続先 → 役割プロファイル（設定済み時）→ タスク定義 → 既定 → 自動フォールバック。
/// - 送信無効（`!allowed`）のクラウドは仮モデル・モデル未設定より先に判定し、別クラウドへの自動フォールバックを一切許さない（D104）。
#[allow(clippy::too_many_arguments)]
fn resolve_task_connection(
    project_decls: &[AiConnectionDecl],
    broken: &[String],
    machine: &MachineSettings,
    keys: Option<&dyn KeyStore>,
    precomputed_ready: Option<&BTreeSet<String>>,
    task: &AiTask,
) -> ResolvedTaskConnection {
    let decls = effective_decls_excluding(project_decls, broken);
    let default_role = default_role_for_task(task);
    let role_override = machine.task_role_override(&task.id);

    // 1. タスク個別の上書き（接続先または役割・同時指定は fail-closed）。
    match machine.task_override(&task.id) {
        Err(err) => {
            return ResolvedTaskConnection {
                connection: Err(err),
                source: Some(TaskConnectionSource::Machine),
                default_role,
                effective_role: role_override,
                role_override,
            };
        }
        Ok(Some(TaskTargetOverride::Connection(name))) => {
            if broken.iter().any(|b| b == name) {
                return ResolvedTaskConnection {
                    connection: Err(broken_connection_error(name)),
                    source: Some(TaskConnectionSource::Machine),
                    default_role,
                    effective_role: None,
                    role_override: None,
                };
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
            return ResolvedTaskConnection {
                connection: res,
                source: Some(TaskConnectionSource::Machine),
                default_role,
                effective_role: None,
                role_override: None,
            };
        }
        Ok(Some(TaskTargetOverride::Role(role))) => {
            let res = resolve_role_entry(&decls, broken, machine, keys, role, true)
                .unwrap_or_else(|| Err(format!("役割「{}」を解決できません", role.label())));
            return ResolvedTaskConnection {
                connection: res,
                source: Some(TaskConnectionSource::Machine),
                default_role,
                effective_role: Some(role),
                role_override: Some(role),
            };
        }
        Ok(None) => {}
    }

    // 2. 全タスク一括の接続先（active_connection）。
    if let Some(name) = machine.active_connection() {
        if broken.iter().any(|b| b == name) {
            return ResolvedTaskConnection {
                connection: Err(broken_connection_error(name)),
                source: Some(TaskConnectionSource::Global),
                default_role,
                effective_role: None,
                role_override: None,
            };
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
        return ResolvedTaskConnection {
            connection: res,
            source: Some(TaskConnectionSource::Global),
            default_role,
            effective_role: None,
            role_override: None,
        };
    }

    // 3. 役割別プロファイル（既定の役割に有効な接続先が割り当てられている場合。fail-closed、別クラウドへ逃げない）。
    if let Some(res) = resolve_role_entry(&decls, broken, machine, keys, default_role, false) {
        return ResolvedTaskConnection {
            connection: res,
            source: Some(TaskConnectionSource::Role),
            default_role,
            effective_role: Some(default_role),
            role_override: None,
        };
    }

    // 4〜6. タスク定義 → 既定の接続先 → 自動フォールバック。
    let (primary_name, primary_source) = match task.model.as_deref() {
        Some(name) => (name, TaskConnectionSource::Task),
        None => match effective_default_connection(project_decls, &decls, machine) {
            Some(name) => (name, TaskConnectionSource::Default),
            None => {
                return ResolvedTaskConnection {
                    connection: Err("AI の接続先がありません".to_owned()),
                    source: None,
                    default_role,
                    effective_role: None,
                    role_override: None,
                };
            }
        },
    };
    if broken.iter().any(|b| b == primary_name) {
        return ResolvedTaskConnection {
            connection: Err(broken_connection_error(primary_name)),
            source: Some(primary_source),
            default_role,
            effective_role: None,
            role_override: None,
        };
    }
    let Some(primary_decl) = decls.iter().find(|d| d.name == primary_name) else {
        return ResolvedTaskConnection {
            connection: Err(format!(
                "{} の接続先「{primary_name}」がありません",
                task.path
            )),
            source: Some(primary_source),
            default_role,
            effective_role: None,
            role_override: None,
        };
    };
    let (fallback_reason, primary_fallback_result) = match resolve(primary_decl, machine) {
        Ok(conn) => {
            // 送信無効（!allowed）を仮モデルより先に判定し、ブロック済みクラウドから別クラウドへ逃げない（D104）。
            if !conn.allowed {
                let res = if is_placeholder_model(&conn.model) {
                    reject_placeholder_model(conn)
                } else {
                    Ok(conn)
                };
                (Some(res.as_ref().map_or(true, |c| c.cloud)), res)
            } else if is_placeholder_model(&conn.model) {
                (Some(false), reject_placeholder_model(conn))
            } else if conn.needs_key() {
                match keys {
                    Some(store) => match store.get(&conn.endpoint) {
                        Ok(Some(_)) => {
                            return ResolvedTaskConnection {
                                connection: Ok(conn),
                                source: Some(primary_source),
                                default_role,
                                effective_role: None,
                                role_override: None,
                            };
                        }
                        Ok(None) => (Some(false), Ok(conn)),
                        // キーチェーンのアクセスエラーは「キーなし」と混同して別接続先へ切り替えない。
                        Err(e) => {
                            return ResolvedTaskConnection {
                                connection: Err(e.to_string()),
                                source: Some(primary_source),
                                default_role,
                                effective_role: None,
                                role_override: None,
                            };
                        }
                    },
                    None => {
                        if let Some(ready) = precomputed_ready
                            && !ready.contains(primary_name)
                        {
                            (Some(false), Ok(conn))
                        } else {
                            return ResolvedTaskConnection {
                                connection: Ok(conn),
                                source: Some(primary_source),
                                default_role,
                                effective_role: None,
                                role_override: None,
                            };
                        }
                    }
                }
            } else {
                return ResolvedTaskConnection {
                    connection: Ok(conn),
                    source: Some(primary_source),
                    default_role,
                    effective_role: None,
                    role_override: None,
                };
            }
        }
        Err(err) => {
            // model 未設定のときだけ自動フォールバックの対象にする（不正 URL や未知 provider はそのままエラー）。
            // ただしブロック済みクラウドならローカルのみへ制限する（D104）。
            if let Ok(place) = resolve_for_models(primary_decl, machine) {
                let local_only = place.cloud && !place.allowed;
                (Some(local_only), Err(err))
            } else {
                return ResolvedTaskConnection {
                    connection: Err(err),
                    source: Some(primary_source),
                    default_role,
                    effective_role: None,
                    role_override: None,
                };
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
            return ResolvedTaskConnection {
                connection: Ok(conn),
                source: Some(TaskConnectionSource::Fallback),
                default_role,
                effective_role: None,
                role_override: None,
            };
        }
    }
    ResolvedTaskConnection {
        connection: primary_fallback_result,
        source: Some(primary_source),
        default_role,
        effective_role: None,
        role_override: None,
    }
}

/// 役割・キーチェーン・破損宣言を含めてタスクの接続先詳細を解決する（一覧・実行共通。T6-07、D104）。
pub fn task_connection_detailed_with_keys(
    settings: &Settings,
    machine: &MachineSettings,
    keys: &dyn KeyStore,
    precomputed_ready: Option<&BTreeSet<String>>,
    task: &AiTask,
) -> ResolvedTaskConnection {
    resolve_task_connection(
        &settings.ai,
        &settings.broken_ai,
        machine,
        Some(keys),
        precomputed_ready,
        task,
    )
}

/// 役割・事前計算済み `ready` を用いてタスクの接続先詳細を解決する（一覧高速化用。T6-07、D104）。
pub fn task_connection_detailed_for(
    settings: &Settings,
    machine: &MachineSettings,
    ready: &BTreeSet<String>,
    task: &AiTask,
) -> ResolvedTaskConnection {
    resolve_task_connection(
        &settings.ai,
        &settings.broken_ai,
        machine,
        None,
        Some(ready),
        task,
    )
}

/// タスクに使う接続先と、どこで決めたかを返す（D093。あらかじめ計算した `ready` を使って一覧を高速化する用）。
pub fn task_connection_resolved_for(
    settings: &Settings,
    machine: &MachineSettings,
    ready: &BTreeSet<String>,
    task: &AiTask,
) -> (Result<Connection, String>, Option<TaskConnectionSource>) {
    let detailed = task_connection_detailed_for(settings, machine, ready, task);
    (detailed.connection, detailed.source)
}

/// タスクに使う接続先と、どこで決めたかを返す（D093）。
pub fn task_connection_resolved(
    project_decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    ready: &BTreeSet<String>,
    task: &AiTask,
) -> (Result<Connection, String>, Option<TaskConnectionSource>) {
    let detailed = resolve_task_connection(project_decls, &[], machine, None, Some(ready), task);
    (detailed.connection, detailed.source)
}

/// タスクに使う接続先の名前と、どこで決めたか（設定のみを見るバージョン。キーチェーンの有無は調べない。T4-1、D093、T6-07）。
pub fn task_connection_name(
    decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    task: &AiTask,
) -> Option<(String, TaskConnectionSource)> {
    let detailed = resolve_task_connection(decls, &[], machine, None, None, task);
    match (detailed.connection, detailed.source) {
        (Ok(conn), Some(source)) => Some((conn.name, source)),
        (Err(_), Some(TaskConnectionSource::Machine)) => {
            if let Some(name) = machine.task_connection_override(&task.id) {
                Some((name.to_owned(), TaskConnectionSource::Machine))
            } else {
                machine
                    .task_role_override(&task.id)
                    .and_then(|role| machine.role_profile(role))
                    .and_then(super::RoleProfile::connection_name)
                    .map(|n| (n.to_owned(), TaskConnectionSource::Machine))
            }
        }
        (Err(_), Some(TaskConnectionSource::Global)) => machine
            .active_connection()
            .map(|n| (n.to_owned(), TaskConnectionSource::Global)),
        (Err(_), Some(TaskConnectionSource::Role)) => machine
            .role_profile(detailed.default_role)
            .and_then(super::RoleProfile::connection_name)
            .map(|n| (n.to_owned(), TaskConnectionSource::Role)),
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

/// タスクに使う接続先（設定のみを見るバージョン。キーチェーンの有無は調べない。アプリ実行は [`task_connection_for`] を使う）。
pub fn task_connection(
    decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    task: &AiTask,
) -> Result<Connection, String> {
    resolve_task_connection(decls, &[], machine, None, None, task).connection
}

/// キーチェーンの登録状況と破損宣言も踏まえてタスクの接続先を解決する（アプリ実行用。D093・D104）。
pub fn task_connection_for(
    settings: &Settings,
    machine: &MachineSettings,
    keys: &dyn KeyStore,
    task: &AiTask,
) -> Result<(Connection, TaskConnectionSource), String> {
    let detailed = resolve_task_connection(
        &settings.ai,
        &settings.broken_ai,
        machine,
        Some(keys),
        None,
        task,
    );
    detailed
        .connection
        .map(|c| (c, detailed.source.unwrap_or(TaskConnectionSource::Default)))
}

/// キーチェーンの登録状況も踏まえてタスクの接続先を解決する（D093・D104）。
pub fn task_connection_with_keys(
    decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    keys: &dyn KeyStore,
    task: &AiTask,
) -> Result<(Connection, TaskConnectionSource), String> {
    let detailed = resolve_task_connection(decls, &[], machine, Some(keys), None, task);
    detailed
        .connection
        .map(|c| (c, detailed.source.unwrap_or(TaskConnectionSource::Default)))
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
