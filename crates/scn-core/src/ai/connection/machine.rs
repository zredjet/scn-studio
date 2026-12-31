//! 端末の AI 設定（`ai.toml`）の型と読み書き。チームで共有しない上書きだけを持ち、API キーは持たない。

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize};

use super::{
    Effort, EffortOverride, MACHINE_SETTINGS_FILE, ModelRole, Provider, Via, non_empty,
    non_empty_str,
};

fn deserialize_roles<'de, D>(deserializer: D) -> Result<BTreeMap<ModelRole, RoleProfile>, D::Error>
where
    D: Deserializer<'de>,
{
    // 未知の役割キー（将来のバージョンの未知フィールドや未知列挙値を含む）があっても ai.toml 全体の読み込みを壊さない（前方互換。T6-07、D104）。
    let raw = BTreeMap::<String, toml::Value>::deserialize(deserializer)?;
    let mut out = BTreeMap::new();
    for (k, v) in raw {
        if let Some(role) = ModelRole::parse(&k) {
            let profile: RoleProfile = v.try_into().map_err(serde::de::Error::custom)?;
            out.insert(role, profile);
        }
    }
    Ok(out)
}

/// 役割別モデルプロファイル（不変の実行時オーバーレイ。T6-07、D104）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleProfile {
    /// 使う接続先の名前（`local` / `cloud` / 作品固有 `[ai.<名前>]`）。空・None なら未割当。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    /// 役割専用のモデル名オーバーレイ（空・None なら接続先のモデルをそのまま使用）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// `model` を保存した時点の接続先の呼び方（API⇔CLI 切替時のモデル誤送信を fail-closed 検知）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_via: Option<Via>,
    /// `model` を保存した時点の接続先の種類（OpenAI 互換⇔Anthropic 切替時の誤送信を検知）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_provider: Option<Provider>,
    /// 役割専用の思考量（Inherit / Off / Low / Medium / High）。
    #[serde(default, skip_serializing_if = "EffortOverride::is_inherit")]
    pub effort: EffortOverride,
    /// 任意：モデル差し替え時に接続先と異なるコンテキスト長が必要な場合の上書き。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    /// 任意：モデル差し替え時に接続先と異なる出力トークンの上限が必要な場合の上書き。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
}

impl RoleProfile {
    pub fn connection_name(&self) -> Option<&str> {
        non_empty_str(self.connection.as_deref())
    }

    pub fn model_override(&self) -> Option<&str> {
        non_empty_str(self.model.as_deref())
    }

    pub fn is_assigned(&self) -> bool {
        self.connection_name().is_some()
    }
}

/// 端末の設定（アプリの設定のフォルダの `ai.toml`）。チームで共有しないものだけを持つ。キーは持たない。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineSettings {
    /// この端末で、すべてのタスクに一括で使う接続先の名前（無ければ役割またはタスク定義どおり。D093・D104）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_connection: Option<String>,
    /// 接続先の名前ごとの上書き（すべての作品フォルダに効く）。
    #[serde(default)]
    pub connections: BTreeMap<String, Override>,
    #[serde(default)]
    pub cloud: CloudSettings,
    /// 用途別の役割モデルプロファイル（高速／執筆／精密。T6-07、D104）。
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "deserialize_roles"
    )]
    pub roles: BTreeMap<ModelRole, RoleProfile>,
    /// タスクの名前ごとの接続先または役割の上書き（すべての作品フォルダに効く。T4-1・T6-07）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tasks: BTreeMap<String, TaskOverride>,
}

/// 外部 CLI（呼び方ごと）の上書き（モデル・コンテキスト長・出力トークンの上限・構造化出力・思考量。D094）。
/// API キー接続の上書きと混ざらず、呼び方を切り替えてもモデル名やトークン上限が別 CLI へ漏れ出さないようにする。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_output: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
}

impl CliOverride {
    fn is_empty(&self) -> bool {
        self.model.is_none()
            && self.context_tokens.is_none()
            && self.output_tokens.is_none()
            && self.structured_output.is_none()
            && self.effort.is_none()
    }
}

/// この端末での、接続先の種類・URL・モデル・コンテキスト長・出力トークンの上限の上書き。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override {
    /// 接続の種類の上書き（`openai-compatible` か `anthropic`。D093）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// コンテキスト長（正の整数。T4-1）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    /// 出力トークンの上限（正の整数。T4-10）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    /// 構造化出力を使うか（T4-2）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_output: Option<bool>,
    /// 思考量（無ければ送らない。T4-28）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// 呼び方（無ければ API。T4-26、D094）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
    /// 互換用：旧バージョンの Claude Code の CLI の場所（新形式では `cli_paths` を使う。T4-26）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli: Option<String>,
    /// 呼び方ごとの CLI の場所（`claude-code`・`codex`・`agy`。無ければ探す。D094）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cli_paths: BTreeMap<Via, String>,
    /// 外部 CLI ごとの上書き（API の上書きと分離して保持する。D094）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub via_overrides: BTreeMap<Via, CliOverride>,
}

impl Override {
    fn is_empty(&self) -> bool {
        self.provider.is_none()
            && self.base_url.is_none()
            && self.model.is_none()
            && self.context_tokens.is_none()
            && self.output_tokens.is_none()
            && self.structured_output.is_none()
            && self.effort.is_none()
            && self.via.is_none()
            && self.cli.is_none()
            && self.cli_paths.is_empty()
            && self.via_overrides.is_empty()
    }

    /// 指定した呼び方で使う CLI の場所（旧バージョンの `cli` は `ClaudeCode` に引き継ぐ）。
    pub fn cli_for(&self, via: Via) -> Option<String> {
        if !via.is_cli() {
            return None;
        }
        non_empty(self.cli_paths.get(&via).map(String::as_str)).or_else(|| {
            (via == Via::ClaudeCode)
                .then(|| non_empty(self.cli.as_deref()))
                .flatten()
        })
    }

    /// 正規化した呼び方ごとの CLI の場所の一覧（旧バージョンの `cli` も `ClaudeCode` に含める）。
    pub fn normalized_cli_paths(&self) -> BTreeMap<Via, String> {
        let mut out = BTreeMap::new();
        for (&via, path) in &self.cli_paths {
            if via.is_cli()
                && let Some(trimmed) = non_empty(Some(path.as_str()))
            {
                out.insert(via, trimmed);
            }
        }
        if !out.contains_key(&Via::ClaudeCode)
            && let Some(trimmed) = non_empty(self.cli.as_deref())
        {
            out.insert(Via::ClaudeCode, trimmed);
        }
        out
    }

    /// 現在の `via` に対応する上書き（モデル・トークン上限・構造化出力・思考量）を返す。
    pub(super) fn effective_cli_override(&self, via: Via) -> Option<&CliOverride> {
        via.is_cli().then(|| self.via_overrides.get(&via)).flatten()
    }
}

/// この端末での、タスクの接続先または役割の上書き（T4-1・T6-07、D104）。
/// `model` と `role` は排他であり、同時指定は読み込み・解決時に fail-closed エラーとする。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskOverride {
    /// 接続先の名前（`[ai.<名前>]`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 役割プロファイル（`fast` / `writing` / `precise`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<ModelRole>,
}

/// 正規化されたタスク個別上書き（接続先または役割）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskTargetOverride<'a> {
    Connection(&'a str),
    Role(ModelRole),
}

/// タスクの接続先をどこで決めたか（T4-1、D093、T6-07、D104）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskConnectionSource {
    /// この端末のタスク個別の上書き（`[tasks.<id>]`：接続先または役割）。
    Machine,
    /// この端末の全タスク一括の接続先（`active_connection`）。
    Global,
    /// この端末の役割別プロファイル（`[roles.<role>]`。T6-07、D104）。
    Role,
    /// タスク定義の接続先が未設定だったため、設定済みの接続先へ自動で切り替えた。
    Fallback,
    /// タスクの定義の `model`。
    Task,
    /// 既定の接続先。
    Default,
}

/// クラウドへの送信の設定（D093：既定ですべて許可・確認なし。必要なら接続先ごとに無効化、または毎回確認を有効にできる）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudSettings {
    /// 以前のバージョンの許可リスト（互換のため読めるように残す。D093 以降は `blocked` を使う）。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub allowed: BTreeSet<String>,
    /// この端末から送らないクラウドのエンドポイント（[`super::Connection::endpoint`]。空ならすべて許可）。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub blocked: BTreeSet<String>,
    /// D094 以降の `cli <呼び方>` エンドポイントを明示的に許可した記録（旧バージョンの `anthropic https://api.anthropic.com/v1` の
    /// ブロックから昇格したとき、通知なしに許可に戻さないために使う）。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub cli_allowed: BTreeSet<String>,
    /// クラウドへ送る前に毎回送信内容を確認するか（既定は false：1クリックで即実行）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_before_send: bool,
}

impl MachineSettings {
    /// 接続先の上書きを置き換える。空の値と0のコンテキスト長・出力トークンの上限は上書きしない（すべて無ければ上書きを
    /// やめる）。外部 CLI が選ばれているときは、API の上書きを壊さずにその CLI 専用の上書き（`via_overrides`）を書く。
    pub fn set_override(&mut self, name: &str, value: Override) {
        let mut item = self.connections.get(name).cloned().unwrap_or_default();
        let active_via = item.via.unwrap_or_default();
        if active_via.is_cli() {
            let cli_over = CliOverride {
                model: non_empty(value.model.as_deref()),
                context_tokens: value.context_tokens.filter(|&n| n > 0),
                output_tokens: value.output_tokens.filter(|&n| n > 0),
                structured_output: value.structured_output,
                effort: value.effort,
            };
            if cli_over.is_empty() {
                item.via_overrides.remove(&active_via);
            } else {
                item.via_overrides.insert(active_via, cli_over);
            }
        } else {
            item.provider = value.provider;
            item.base_url = non_empty(value.base_url.as_deref());
            item.model = non_empty(value.model.as_deref());
            item.context_tokens = value.context_tokens.filter(|&n| n > 0);
            item.output_tokens = value.output_tokens.filter(|&n| n > 0);
            item.structured_output = value.structured_output;
            item.effort = value.effort;
        }
        if item.is_empty() {
            self.connections.remove(name);
        } else {
            self.connections.insert(name.to_owned(), item);
        }
    }

    /// 呼び方と CLI の場所を変える（T4-26、D094）。呼び方ごとに場所を保存し、別の CLI へ漏れ出さないようにする。
    /// 旧バージョンの `cli` フィールドは API へ戻すときも失わず `cli_paths[ClaudeCode]` へ移行する。ほかの上書きは残す。
    pub fn set_via(&mut self, name: &str, via: Via, cli: Option<&str>) {
        let mut item = self.connections.get(name).cloned().unwrap_or_default();
        // 旧形式の `cli` が残っていれば、`cli_paths[ClaudeCode]` へ退避してから消す。
        if let Some(legacy) = non_empty(item.cli.take().as_deref()) {
            item.cli_paths.entry(Via::ClaudeCode).or_insert(legacy);
        }
        item.via = (via != Via::Api).then_some(via);
        if via.is_cli() {
            match non_empty(cli) {
                Some(path) => {
                    item.cli_paths.insert(via, path);
                }
                None => {
                    item.cli_paths.remove(&via);
                }
            }
        }
        if item.is_empty() {
            self.connections.remove(name);
        } else {
            self.connections.insert(name.to_owned(), item);
        }
    }

    /// すべてのタスクに一括で使う接続先を変える（空・None ならタスク定義どおり。D093）。
    /// タスク個別の固定（`tasks`）は通知なしに消さず残す（解除は `clear_task_connections` で明示的に行う）。
    pub fn set_active_connection(&mut self, connection: Option<&str>) {
        self.active_connection = non_empty(connection);
    }

    /// 正規化した一括の接続先（空白だけの値も None とみなす）。
    pub fn active_connection(&self) -> Option<&str> {
        non_empty_str(self.active_connection.as_deref())
    }

    /// 正規化したタスク個別の接続先上書き（空白だけの値も None とみなす）。
    pub fn task_connection_override(&self, task: &str) -> Option<&str> {
        self.tasks
            .get(task)
            .and_then(|t| non_empty_str(t.model.as_deref()))
    }

    /// 正規化したタスク個別の役割上書き（T6-07、D104）。
    pub fn task_role_override(&self, task: &str) -> Option<ModelRole> {
        self.tasks.get(task).and_then(|t| t.role)
    }

    /// タスク個別の上書きを排他チェック付きで返す（接続先と役割の同時指定は fail-closed エラー）。
    pub fn task_override(&self, task: &str) -> Result<Option<TaskTargetOverride<'_>>, String> {
        let Some(over) = self.tasks.get(task) else {
            return Ok(None);
        };
        let model = non_empty_str(over.model.as_deref());
        match (model, over.role) {
            (Some(_), Some(_)) => Err(format!(
                "AIの端末設定 [tasks.{task}] に接続先（model）と役割（role）が同時に指定されています（どちらか一方にします）"
            )),
            (Some(conn), None) => Ok(Some(TaskTargetOverride::Connection(conn))),
            (None, Some(role)) => Ok(Some(TaskTargetOverride::Role(role))),
            (None, None) => Ok(None),
        }
    }

    /// 有効なタスク個別の上書き件数（接続先上書きと役割上書きの双方を数える。T6-07、D104）。
    pub fn task_override_count(&self) -> usize {
        self.tasks
            .values()
            .filter(|t| non_empty_str(t.model.as_deref()).is_some() || t.role.is_some())
            .count()
    }

    /// タスク個別の接続先・役割の上書きをすべて解除する（D093・D104）。
    pub fn clear_task_connections(&mut self) {
        self.tasks.clear();
    }

    /// タスクの接続先の上書きを置き換える。空なら上書きをやめる（役割上書きは排他解除。T4-1・T6-07）。
    pub fn set_task_connection(&mut self, task: &str, connection: Option<&str>) {
        match non_empty(connection) {
            Some(model) => {
                self.tasks.insert(
                    task.to_owned(),
                    TaskOverride {
                        model: Some(model),
                        role: None,
                    },
                );
            }
            None => {
                self.tasks.remove(task);
            }
        }
    }

    /// タスクの役割の上書きを置き換える。None なら上書きをやめる（接続先上書きは排他解除。T6-07、D104）。
    pub fn set_task_role(&mut self, task: &str, role: Option<ModelRole>) {
        match role {
            Some(role) => {
                self.tasks.insert(
                    task.to_owned(),
                    TaskOverride {
                        model: None,
                        role: Some(role),
                    },
                );
            }
            None => {
                self.tasks.remove(task);
            }
        }
    }

    /// 指定した役割に割り当てられた有効なプロファイルを返す（接続先が空なら未割当とみなす）。
    pub fn role_profile(&self, role: ModelRole) -> Option<&RoleProfile> {
        self.roles.get(&role).filter(|p| p.is_assigned())
    }

    /// 1 つ以上の役割プロファイルが有効に割り当てられているか。
    pub fn has_active_roles(&self) -> bool {
        self.roles.values().any(RoleProfile::is_assigned)
    }

    /// 役割プロファイルを設定・解除する。`connection` が空なら役割の割当を解除する（T6-07、D104）。
    pub fn set_role_profile(&mut self, role: ModelRole, profile: RoleProfile) {
        let Some(connection) = non_empty(profile.connection.as_deref()) else {
            self.roles.remove(&role);
            return;
        };
        let model = non_empty(profile.model.as_deref());
        let (expected_via, expected_provider) = if model.is_some() {
            (profile.expected_via, profile.expected_provider)
        } else {
            (None, None)
        };
        self.roles.insert(
            role,
            RoleProfile {
                connection: Some(connection),
                model,
                expected_via,
                expected_provider,
                effort: profile.effort,
                context_tokens: profile.context_tokens.filter(|&n| n > 0),
                output_tokens: profile.output_tokens.filter(|&n| n > 0),
            },
        );
    }

    /// クラウドへの送信を許可する・やめる（D093、D094：既定は許可。`allowed = false` で `blocked` に入れる）。
    pub fn set_cloud_allowed(&mut self, endpoint: &str, allowed: bool) {
        self.cloud.allowed.remove(endpoint);
        if allowed {
            self.cloud.blocked.remove(endpoint);
            if endpoint.starts_with("cli ") {
                self.cloud.cli_allowed.insert(endpoint.to_owned());
            }
        } else {
            self.cloud.blocked.insert(endpoint.to_owned());
            self.cloud.cli_allowed.remove(endpoint);
        }
    }

    /// クラウドへ送る前に毎回送信内容を確認するかを変える（D093）。
    pub fn set_cloud_confirm(&mut self, confirm: bool) {
        self.cloud.confirm_before_send = confirm;
    }
}

/// 端末の設定を読む。無ければ既定。読めなければ既定と、通知する文。
pub fn read_machine_settings(path: &Path) -> (MachineSettings, Option<String>) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (MachineSettings::default(), None);
        }
        Err(e) => {
            return (
                MachineSettings::default(),
                Some(format!(
                    "AIの端末の設定（{}）を読めません：{e}",
                    path.display()
                )),
            );
        }
    };
    match toml::from_str::<MachineSettings>(text.trim_start_matches('\u{feff}')) {
        Ok(mut settings) => {
            // D094 以前の ai.toml 互換移行：Claude Code で使っていたトップレベルの上書き（model・トークン・effort）を
            // `via_overrides[ClaudeCode]` へ引き継ぐ。
            for item in settings.connections.values_mut() {
                if item.via == Some(Via::ClaudeCode)
                    && !item.via_overrides.contains_key(&Via::ClaudeCode)
                {
                    let migrated = CliOverride {
                        model: non_empty(item.model.as_deref()),
                        context_tokens: item.context_tokens.filter(|&n| n > 0),
                        output_tokens: item.output_tokens.filter(|&n| n > 0),
                        structured_output: None,
                        effort: item.effort,
                    };
                    if !migrated.is_empty() {
                        item.via_overrides.insert(Via::ClaudeCode, migrated);
                    }
                }
            }
            // 同一タスクに model と role の両方が書かれた不整合は読み込み時に fail-closed 検知する（T6-07、D104）。
            for (task_id, over) in &settings.tasks {
                if non_empty_str(over.model.as_deref()).is_some() && over.role.is_some() {
                    return (
                        MachineSettings::default(),
                        Some(format!(
                            "AIの端末の設定（{}）の [tasks.{task_id}] に model と role が同時に書かれています（どちらか一方にします）",
                            path.display()
                        )),
                    );
                }
            }
            (settings, None)
        }
        Err(e) => (
            MachineSettings::default(),
            Some(format!(
                "AIの端末の設定（{}）を読めません：{}",
                path.display(),
                e.message()
            )),
        ),
    }
}

/// 端末の設定を原子的に書く（一時ファイルに書いて `sync_all` してから `rename` するため、
/// 読み込み側が途中の空ファイルを見ることはない）。
pub fn write_machine_settings(path: &Path, settings: &MachineSettings) -> Result<(), String> {
    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let body = toml::to_string(settings).map_err(|e| e.to_string())?;
    let text = format!(
        "# scn-studio の AI の接続の、この端末だけの設定（アプリが書きます。キーは OS のキーチェーンに置きます）\n{body}"
    );
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}：{e}", dir.display()))?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| MACHINE_SETTINGS_FILE.to_owned());
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_file_name(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    let write_res = std::fs::File::create(&temp)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, path));
    if write_res.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    write_res.map_err(|e| format!("{}：{e}", path.display()))
}
