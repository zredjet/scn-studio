//! 環境設定画面向けの接続先ステータス（[`ConnectionStatus`]）の組み立て。

use std::collections::BTreeMap;

use serde::Serialize;

use super::{
    Connection, Effort, EffortOverride, MachineSettings, ModelRole, OPENAI_COMPATIBLE, Override,
    Provider, Via, broken_connection_error, default_role_for_task, effective_decls_excluding,
    effective_default_connection, reject_placeholder_model, resolve, resolve_for_models,
    resolve_with_role_overlay,
};
use crate::ai::client::{missing_path_hint, request_preview, test_request};
use crate::ai::keys::KeyStore;
use crate::ai::task::AiTask;
use crate::project::{AiConnectionDecl, Settings};

/// 環境設定の画面に出す接続先の様子。キーそのものは持たない（フロントに渡さない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectionStatus {
    pub name: String,
    /// `project.toml` に書かれた接続先か（偽なら組み込みの `local`・`cloud`。D093）。
    pub in_project: bool,
    /// 使う接続の種類（書かれていなければ `openai-compatible`）。
    pub provider: String,
    /// `project.toml` に書かれた接続の種類（組み込みでは None）。
    pub project_provider: Option<String>,
    /// この端末の接続の種類の上書き（D093）。
    pub override_provider: Option<Provider>,
    /// 使う URL とモデル（上書きを重ねたもの）。解決できなければ、URL は model を除いて解決した整えたもの（それも
    /// できなければ書かれた値）、モデルは書かれた値。
    pub base_url: Option<String>,
    pub model: Option<String>,
    /// `project.toml` に書かれた値。
    pub project_base_url: Option<String>,
    pub project_model: Option<String>,
    /// この端末の上書き。
    pub override_base_url: Option<String>,
    pub override_model: Option<String>,
    pub cloud: bool,
    /// エンドポイント（URL を解決できたとき）。
    pub endpoint: Option<String>,
    /// 送信先（エンドポイント・モデル・呼び方。解決でき、仮モデル名でないとき。接続テストの確認照合に使う。D093）。
    pub destination: Option<String>,
    pub allowed: bool,
    /// クラウドへ送る前に毎回送信内容を確認するか（D093）。
    pub confirm_before_send: bool,
    /// キーチェーンにキーがある。
    pub has_key: bool,
    /// キーが要る（Messages API。OpenAI 互換は、キーがあれば送る）。
    pub needs_key: bool,
    /// コンテキスト長（解決できたときだけ）、`project.toml` の値、この端末の上書き（T4-1）。
    pub context_tokens: Option<u64>,
    pub project_context_tokens: Option<u64>,
    pub override_context_tokens: Option<u64>,
    /// 出力トークンの上限（解決できたときだけ。書いていなければコンテキスト長から決めた値）、`project.toml` の値、この端末の
    /// 上書き（T4-10）。
    pub output_tokens: Option<u64>,
    pub project_output_tokens: Option<u64>,
    pub override_output_tokens: Option<u64>,
    /// 構造化出力を使うか（解決できたときだけ）、`project.toml` の値、この端末の上書き（T4-2）。
    pub structured_output: Option<bool>,
    pub project_structured_output: Option<bool>,
    pub override_structured_output: Option<bool>,
    /// 思考量（この端末の上書き。T4-28）。
    pub effort: Option<Effort>,
    /// この端末での呼び方と、書いた CLI の場所（T4-26、D094）。
    pub via: Via,
    pub cli: Option<String>,
    /// 呼び方ごとに保存した CLI の場所（タブ切替時の復元用。D094）。
    pub cli_paths: BTreeMap<Via, String>,
    /// 外部 CLI（Claude Code・Codex・AGY）を選べる接続先か（破損宣言でなければ常に真。D094）。
    pub cli_supported: bool,
    /// 解決できない理由。
    pub problem: Option<String>,
    /// URL の書き方の通知（パスが無い。[`missing_path_hint`]）。
    pub url_hint: Option<String>,
    pub is_default: bool,
    /// 「接続を試す」で送る内容（解決できたときだけ）。
    pub test_preview: Option<String>,
}

/// 接続先の様子の一覧と、キーチェーンを読めなかったときの通知（組み込みの `local`・`cloud` も含む。D093）。
/// `broken` に含まれる破損宣言は組み込みで置き換えず、誤りとしてそのまま見せる。
pub fn connection_statuses_excluding(
    project_decls: &[AiConnectionDecl],
    broken: &[String],
    machine: &MachineSettings,
    keys: &dyn KeyStore,
) -> (Vec<ConnectionStatus>, Option<String>) {
    let decls = effective_decls_excluding(project_decls, broken);
    let default = effective_default_connection(project_decls, &decls, machine);
    let mut key_problem = None;
    let mut statuses: Vec<ConnectionStatus> = decls
        .iter()
        .map(|decl| {
            let in_project = project_decls.iter().any(|d| d.name == decl.name);
            let over = machine.connections.get(&decl.name);
            let decl_provider =
                Provider::parse(decl.provider.as_deref().unwrap_or(OPENAI_COMPATIBLE));
            let provider_changed = over
                .and_then(|o| o.provider)
                .is_some_and(|p| decl_provider != Some(p));
            let resolved = resolve(decl, machine).and_then(reject_placeholder_model);
            let place = resolved
                .as_ref()
                .ok()
                .cloned()
                .or_else(|| resolve_for_models(decl, machine).ok());
            // CLI 経由で呼ぶなら、キーは使わないのでキーチェーンへ問い合わせない（T4-26、D093、D094）。
            let via = place
                .as_ref()
                .map(|c| c.via)
                .or_else(|| over.and_then(|o| o.via))
                .unwrap_or(Via::Api);
            let cli_over = over.and_then(|o| o.effective_cli_override(via));
            let active_over_model = if via.is_cli() {
                cli_over.and_then(|o| o.model.clone())
            } else {
                over.and_then(|o| o.model.clone())
            };
            let active_over_context = if via.is_cli() {
                cli_over.and_then(|o| o.context_tokens)
            } else {
                over.and_then(|o| o.context_tokens)
            };
            let active_over_output = if via.is_cli() {
                cli_over.and_then(|o| o.output_tokens)
            } else {
                over.and_then(|o| o.output_tokens)
            };
            let active_over_structured = if via.is_cli() {
                cli_over.and_then(|o| o.structured_output)
            } else {
                over.and_then(|o| o.structured_output)
            };
            let active_effort = if via.is_cli() {
                cli_over.and_then(|o| o.effort)
            } else {
                over.and_then(|o| o.effort)
            };
            let (
                base_url,
                model,
                cloud,
                endpoint,
                destination,
                allowed,
                confirm_before_send,
                provider,
            ) = match &resolved {
                Ok(c) => (
                    (!c.base_url.is_empty()).then(|| c.base_url.clone()),
                    (!c.model.is_empty()).then(|| c.model.clone()),
                    c.cloud,
                    Some(c.endpoint.clone()),
                    Some(c.destination()),
                    c.allowed,
                    c.confirm_before_send,
                    c.provider.name().to_owned(),
                ),
                Err(_) => (
                    place
                        .as_ref()
                        .filter(|c| !c.base_url.is_empty())
                        .map(|c| c.base_url.clone())
                        .or_else(|| {
                            over.and_then(|o| o.base_url.clone()).or_else(|| {
                                (!provider_changed).then(|| decl.base_url.clone()).flatten()
                            })
                        }),
                    active_over_model.clone().or_else(|| {
                        (!via.is_cli() && !provider_changed)
                            .then(|| decl.model.clone())
                            .flatten()
                    }),
                    place.as_ref().map_or(via.is_cli(), |c| c.cloud),
                    place
                        .as_ref()
                        .map(|c| c.endpoint.clone())
                        .or_else(|| via.is_cli().then(|| format!("cli {}", via.name()))),
                    None,
                    place.as_ref().is_none_or(|c| c.allowed),
                    place.as_ref().is_some_and(|c| c.confirm_before_send),
                    place
                        .as_ref()
                        .map(|c| c.provider.name().to_owned())
                        .or_else(|| over.and_then(|o| o.provider).map(|p| p.name().to_owned()))
                        .or_else(|| decl.provider.clone())
                        .unwrap_or_else(|| OPENAI_COMPATIBLE.to_owned()),
                ),
            };
            let has_key = match &endpoint {
                Some(endpoint) if !via.is_cli() => match keys.get(endpoint) {
                    Ok(key) => key.is_some(),
                    Err(e) => {
                        key_problem.get_or_insert_with(|| e.to_string());
                        false
                    }
                },
                _ => false,
            };
            let needs_key = place.as_ref().is_some_and(Connection::needs_key);
            ConnectionStatus {
                name: decl.name.clone(),
                in_project,
                provider,
                project_provider: in_project.then(|| decl.provider.clone()).flatten(),
                override_provider: over.and_then(|o| o.provider),
                base_url,
                model,
                project_base_url: in_project.then(|| decl.base_url.clone()).flatten(),
                project_model: in_project.then(|| decl.model.clone()).flatten(),
                override_base_url: over.and_then(|o| o.base_url.clone()),
                override_model: active_over_model,
                cloud,
                endpoint,
                destination,
                allowed,
                confirm_before_send,
                has_key,
                needs_key,
                context_tokens: place.as_ref().map(|c| c.context_tokens),
                project_context_tokens: in_project.then_some(decl.context_tokens).flatten(),
                override_context_tokens: active_over_context,
                output_tokens: place.as_ref().map(|c| c.budget().output()),
                project_output_tokens: in_project.then_some(decl.output_tokens).flatten(),
                override_output_tokens: active_over_output,
                structured_output: place.as_ref().map(|c| c.structured_output),
                project_structured_output: in_project.then_some(decl.structured_output).flatten(),
                override_structured_output: active_over_structured,
                effort: active_effort,
                via,
                cli: over.and_then(|o| o.cli_for(via)),
                cli_paths: over.map(Override::normalized_cli_paths).unwrap_or_default(),
                cli_supported: true,
                test_preview: resolved
                    .as_ref()
                    .ok()
                    .map(|c| request_preview(c, &test_request())),
                url_hint: place
                    .as_ref()
                    .and_then(missing_path_hint)
                    .map(str::to_owned),
                problem: resolved.err(),
                is_default: default == Some(decl.name.as_str()),
            }
        })
        .collect();
    for name in broken {
        if statuses.iter().any(|s| &s.name == name) {
            continue;
        }
        let over = machine.connections.get(name);
        statuses.push(ConnectionStatus {
            name: name.clone(),
            in_project: true,
            provider: over
                .and_then(|o| o.provider)
                .map_or_else(|| OPENAI_COMPATIBLE.to_owned(), |p| p.name().to_owned()),
            project_provider: None,
            override_provider: over.and_then(|o| o.provider),
            base_url: over.and_then(|o| o.base_url.clone()),
            model: over.and_then(|o| o.model.clone()),
            project_base_url: None,
            project_model: None,
            override_base_url: over.and_then(|o| o.base_url.clone()),
            override_model: over.and_then(|o| o.model.clone()),
            cloud: false,
            endpoint: None,
            destination: None,
            allowed: true,
            confirm_before_send: false,
            has_key: false,
            needs_key: false,
            context_tokens: None,
            project_context_tokens: None,
            override_context_tokens: over.and_then(|o| o.context_tokens),
            output_tokens: None,
            project_output_tokens: None,
            override_output_tokens: over.and_then(|o| o.output_tokens),
            structured_output: None,
            project_structured_output: None,
            override_structured_output: over.and_then(|o| o.structured_output),
            effort: over.and_then(|o| o.effort),
            via: Via::Api,
            cli: None,
            cli_paths: over.map(Override::normalized_cli_paths).unwrap_or_default(),
            cli_supported: false,
            problem: Some(broken_connection_error(name)),
            url_hint: None,
            is_default: false,
            test_preview: None,
        });
    }
    (statuses, key_problem)
}

/// `Settings` から接続先の様子の一覧を返す（破損宣言は組み込みで置き換えない。D093）。
pub fn connection_statuses_for(
    settings: &Settings,
    machine: &MachineSettings,
    keys: &dyn KeyStore,
) -> (Vec<ConnectionStatus>, Option<String>) {
    connection_statuses_excluding(&settings.ai, &settings.broken_ai, machine, keys)
}

/// 環境設定の画面に出す役割別モデルプロファイルの様子（T6-07、D104）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoleStatus {
    pub role: ModelRole,
    pub label: String,
    pub connection: Option<String>,
    pub model: Option<String>,
    pub expected_via: Option<Via>,
    pub expected_provider: Option<Provider>,
    pub effort: EffortOverride,
    pub context_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// 解決できた場合の実効値。
    pub effective_model: Option<String>,
    pub effective_effort: Option<Effort>,
    pub effective_context_tokens: Option<u64>,
    pub effective_output_tokens: Option<u64>,
    pub cloud: Option<bool>,
    pub allowed: bool,
    pub via: Option<Via>,
    pub destination: Option<String>,
    pub execution_signature: Option<String>,
    pub has_key: bool,
    pub needs_key: bool,
    pub problem: Option<String>,
    /// この役割の既定対象タスク名一覧。
    pub task_names: Vec<String>,
    /// 元定義が `local` のためクラウド割当時に送信先がクラウドへ切り替わるタスク名一覧。
    pub local_task_names: Vec<String>,
}

/// 3 役割（高速／執筆／精密）の解決済み状態一覧を返す（T6-07、D104）。
pub fn role_statuses_for(
    settings: &Settings,
    machine: &MachineSettings,
    keys: &dyn KeyStore,
    tasks: &[AiTask],
) -> (Vec<RoleStatus>, Option<String>) {
    let decls = effective_decls_excluding(&settings.ai, &settings.broken_ai);
    // 役割未割当時（端末の役割・一括・個別上書きを除いた既定解決）にローカル接続へ解決されるタスクを正確に集計する。
    let mut base_machine = machine.clone();
    base_machine.roles.clear();
    base_machine.active_connection = None;
    base_machine.tasks.clear();
    let default_decl_name =
        super::effective_default_connection(&settings.ai, &decls, &base_machine);
    let mut key_problem = None;
    let statuses = ModelRole::ALL
        .into_iter()
        .map(|role| {
            let task_names: Vec<String> = tasks
                .iter()
                .filter(|t| default_role_for_task(t) == role)
                .map(|t| t.name.clone())
                .collect();
            let local_task_names: Vec<String> = tasks
                .iter()
                .filter(|t| {
                    if default_role_for_task(t) != role {
                        return false;
                    }
                    let target_name = t.model.as_deref().or(default_decl_name);
                    target_name
                        .and_then(|n| decls.iter().find(|d| d.name == n))
                        .and_then(|d| super::resolve_for_models(d, &base_machine).ok())
                        .is_some_and(|c| !c.cloud)
                })
                .map(|t| t.name.clone())
                .collect();
            let Some(profile) = machine.role_profile(role) else {
                return RoleStatus {
                    role,
                    label: role.label().to_owned(),
                    connection: None,
                    model: None,
                    expected_via: None,
                    expected_provider: None,
                    effort: EffortOverride::Inherit,
                    context_tokens: None,
                    output_tokens: None,
                    effective_model: None,
                    effective_effort: None,
                    effective_context_tokens: None,
                    effective_output_tokens: None,
                    cloud: None,
                    allowed: true,
                    via: None,
                    destination: None,
                    execution_signature: None,
                    has_key: false,
                    needs_key: false,
                    problem: None,
                    task_names,
                    local_task_names,
                };
            };
            let conn_name = profile.connection_name().map(str::to_owned);
            let resolved = match conn_name.as_deref() {
                Some(name) if settings.broken_ai.iter().any(|b| b == name) => {
                    Err(broken_connection_error(name))
                }
                Some(name) => match decls.iter().find(|d| d.name == name) {
                    Some(decl) => resolve_with_role_overlay(decl, machine, role, profile),
                    None => Err(format!(
                        "接続先「{name}」がこの作品にありません（選び直すか解除します）"
                    )),
                },
                None => Err("接続先が未指定です".to_owned()),
            };
            let (has_key, needs_key) = match &resolved {
                Ok(c) if c.needs_key() => match keys.get(&c.endpoint) {
                    Ok(k) => (k.is_some(), true),
                    Err(e) => {
                        key_problem.get_or_insert_with(|| e.to_string());
                        (false, true)
                    }
                },
                _ => (false, false),
            };
            RoleStatus {
                role,
                label: role.label().to_owned(),
                connection: conn_name,
                model: profile.model_override().map(str::to_owned),
                expected_via: profile.expected_via,
                expected_provider: profile.expected_provider,
                effort: profile.effort,
                context_tokens: profile.context_tokens,
                output_tokens: profile.output_tokens,
                effective_model: resolved.as_ref().ok().map(|c| c.model_label().to_owned()),
                effective_effort: resolved.as_ref().ok().and_then(|c| c.effort),
                effective_context_tokens: resolved.as_ref().ok().map(|c| c.context_tokens),
                effective_output_tokens: resolved.as_ref().ok().map(|c| c.budget().output()),
                cloud: resolved.as_ref().ok().map(|c| c.cloud),
                allowed: resolved.as_ref().is_ok_and(|c| c.allowed),
                via: resolved.as_ref().ok().map(|c| c.via),
                destination: resolved.as_ref().ok().map(Connection::destination),
                execution_signature: resolved.as_ref().ok().map(Connection::execution_signature),
                has_key,
                needs_key,
                problem: resolved.err(),
                task_names,
                local_task_names,
            }
        })
        .collect();
    (statuses, key_problem)
}

/// 接続先の様子の一覧と、キーチェーンを読めなかったときの通知（組み込みの `local`・`cloud` も常に含む。D093）。
pub fn connection_statuses(
    project_decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    keys: &dyn KeyStore,
) -> (Vec<ConnectionStatus>, Option<String>) {
    connection_statuses_excluding(project_decls, &[], machine, keys)
}
