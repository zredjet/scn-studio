//! 接続先の解決（T3-5、D066）：作品フォルダの `project.toml` の `[ai.<名前>]` に、端末の設定（URL・モデルの
//! 上書きと、クラウドへの送信の許可）を重ね、呼び出せる形にする。

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use reqwest::Url;
use serde::{Deserialize, Serialize};

use super::cli_common::validate_cli_model;
use super::client::{missing_path_hint, request_preview, test_request};
use super::codex::strict_schema as codex_strict_schema;
use super::context::TokenBudget;
use super::keys::KeyStore;
use super::run::output_schema;
use super::task::{AiTask, TaskOutput};
use crate::project::{AiConnectionDecl, Settings};

/// OpenAI 互換の API（チャットの補完）。Ollama、LM Studio、llama.cpp のサーバー、互換のクラウドをまとめて扱う。
pub const OPENAI_COMPATIBLE: &str = "openai-compatible";
/// Anthropic の Messages API（ネイティブのアダプタ）。
pub const ANTHROPIC: &str = "anthropic";
/// `provider = "anthropic"` で `base_url` を書かないときの URL。
pub const ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com/v1";
/// 文脈の長さ（`context_tokens`）を書かないときの既定（OpenAI 互換。ローカルの LLM の短い文脈でも動くように）。
pub const DEFAULT_CONTEXT_TOKENS: u64 = 8192;
/// 文脈の長さを書かないときの既定（Messages API）。
pub const ANTHROPIC_CONTEXT_TOKENS: u64 = 200_000;
/// 文脈の長さを書かないときの既定（外部 CLI：Claude Code・Codex・AGY。D094）。
pub const CLI_CONTEXT_TOKENS: u64 = 200_000;
/// 既定の接続先の名前（設計検討書「接続」：既定はローカル）。
pub const DEFAULT_CONNECTION: &str = "local";
/// 組み込みのクラウド接続先の名前（D093）。
pub const CLOUD_CONNECTION: &str = "cloud";
/// 組み込みのローカル接続先で `base_url` を書かないときの既定（Ollama の既定。LM Studio 等は環境設定で上書きする）。
pub const DEFAULT_LOCAL_BASE_URL: &str = "http://localhost:11434/v1";
/// 端末の設定のファイル名（アプリの設定のフォルダに置く。作品フォルダには置かない）。
pub const MACHINE_SETTINGS_FILE: &str = "ai.toml";

/// 接続の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    OpenaiCompatible,
    Anthropic,
}

impl Provider {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            OPENAI_COMPATIBLE => Some(Self::OpenaiCompatible),
            ANTHROPIC => Some(Self::Anthropic),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::OpenaiCompatible => OPENAI_COMPATIBLE,
            Self::Anthropic => ANTHROPIC,
        }
    }
}

/// 考える量（T4-28、D088）。送り方は接続先ごとに変わる（OpenAI 互換は `reasoning_effort`、Messages API は
/// `output_config.effort`、Claude Code は `--effort`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// この端末での呼び方（T4-26、N3、D094）。接続先の種類によらず、API キーかログイン済みの CLI を選べる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Via {
    /// API（キーで呼ぶ）。
    #[default]
    Api,
    /// Claude Code の CLI（`claude -p`。CLI のログインを使い、キーをこのアプリに置かない）。
    ClaudeCode,
    /// Codex の CLI（`codex exec`。CLI のログインを使い、キーをこのアプリに置かない）。
    Codex,
    /// Antigravity の CLI（`agy`。CLI のログインを使い、キーをこのアプリに置かない）。
    Agy,
}

impl Via {
    /// 外部 CLI で呼ぶか。
    pub fn is_cli(self) -> bool {
        !matches!(self, Self::Api)
    }

    /// 設定・送り先で使う識別子。
    pub fn name(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Agy => "agy",
        }
    }

    /// 対応する実行ファイル名（API では `None`）。
    pub fn cli_name(self) -> Option<&'static str> {
        match self {
            Self::Api => None,
            Self::ClaudeCode => Some("claude"),
            Self::Codex => Some("codex"),
            Self::Agy => Some("agy"),
        }
    }

    /// CLI でモデル名を省略したときの表示・記録用の名前。
    pub fn default_model_label(self) -> &'static str {
        match self {
            Self::Api => "",
            Self::ClaudeCode => "claude-code（既定）",
            Self::Codex => "codex（既定）",
            Self::Agy => "agy（既定）",
        }
    }

    /// 構造化出力（JSON Schema の強制）に対応しているか。
    pub fn supports_structured_output(self, provider: Provider) -> bool {
        match self {
            Self::Api => provider == Provider::OpenaiCompatible,
            Self::ClaudeCode => false,
            Self::Codex | Self::Agy => true,
        }
    }
}

/// 端末の設定（アプリの設定のフォルダの `ai.toml`）。チームで共有しないものだけを持つ。キーは持たない。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineSettings {
    /// この端末で、すべてのタスクに一括で使う接続先の名前（無ければタスク定義どおり。D093）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_connection: Option<String>,
    /// 接続先の名前ごとの上書き（すべての作品フォルダに効く）。
    #[serde(default)]
    pub connections: BTreeMap<String, Override>,
    #[serde(default)]
    pub cloud: CloudSettings,
    /// タスクの名前ごとの接続先の上書き（すべての作品フォルダに効く。T4-1）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tasks: BTreeMap<String, TaskOverride>,
}

/// 外部 CLI（呼び方ごと）の上書き（モデル・文脈の長さ・返す分の上限・構造化出力・考える量。D094）。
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

/// この端末での、接続先の種類・URL・モデル・文脈の長さ・返す分の上限の上書き。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override {
    /// 接続の種類の上書き（`openai-compatible` か `anthropic`。D093）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// 文脈の長さ（正の整数。T4-1）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    /// 返す分の上限（正の整数。T4-10）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    /// 構造化出力を使うか（T4-2）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_output: Option<bool>,
    /// 考える量（無ければ送らない。T4-28）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// 呼び方（無ければ API。T4-26、D094）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
    /// 互換用：旧版の Claude Code の CLI の場所（新形式では `cli_paths` を使う。T4-26）。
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

    /// 指定した呼び方で使う CLI の場所（旧版の `cli` は `ClaudeCode` に引き継ぐ）。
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

    /// 正規化した呼び方ごとの CLI の場所の一覧（旧版の `cli` も `ClaudeCode` に含める）。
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

    /// 現在の `via` に対応する上書き（モデル・トークン上限・構造化出力・考える量）を返す。
    fn effective_cli_override(&self, via: Via) -> Option<&CliOverride> {
        via.is_cli().then(|| self.via_overrides.get(&via)).flatten()
    }
}

/// この端末での、タスクの接続先の上書き（T4-1）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskOverride {
    /// 接続先の名前（`[ai.<名前>]`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// タスクの接続先をどこで決めたか（T4-1、D093）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskConnectionSource {
    /// この端末のタスク個別の上書き（`[tasks.<id>]`）。
    Machine,
    /// この端末の全タスク一括の接続先（`active_connection`）。
    Global,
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
    /// 以前の版の許可リスト（互換のため読めるように残す。D093 以降は `blocked` を使う）。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub allowed: BTreeSet<String>,
    /// この端末から送らないクラウドの行き先（[`Connection::endpoint`]。空ならすべて許可）。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub blocked: BTreeSet<String>,
    /// D094 以降の `cli <呼び方>` 行き先を明示的に許可した記録（旧版の `anthropic https://api.anthropic.com/v1` の
    /// ブロックから昇格したとき、黙って許可に戻さないために使う）。
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub cli_allowed: BTreeSet<String>,
    /// クラウドへ送る前に毎回送る中身を確認するか（既定は false：1クリックで即実行）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_before_send: bool,
}

impl MachineSettings {
    /// 接続先の上書きを置き換える。空の値と0の文脈の長さ・返す分の上限は上書きしない（すべて無ければ上書きを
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
    /// 旧版の `cli` フィールドは API へ戻すときも失わず `cli_paths[ClaudeCode]` へ移行する。ほかの上書きは残す。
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
    /// タスク個別の固定（`tasks`）は黙って消さず残す（解除は `clear_task_connections` で明示的に行う）。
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

    /// 有効なタスク個別の上書き件数（空文字のエントリは数えない）。
    pub fn task_override_count(&self) -> usize {
        self.tasks
            .values()
            .filter(|t| non_empty_str(t.model.as_deref()).is_some())
            .count()
    }

    /// タスク個別の接続先の上書きをすべて解除する（D093）。
    pub fn clear_task_connections(&mut self) {
        self.tasks.clear();
    }

    /// タスクの接続先の上書きを置き換える。空なら上書きをやめる（T4-1）。
    pub fn set_task_connection(&mut self, task: &str, connection: Option<&str>) {
        match non_empty(connection) {
            Some(model) => {
                self.tasks
                    .insert(task.to_owned(), TaskOverride { model: Some(model) });
            }
            None => {
                self.tasks.remove(task);
            }
        }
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

    /// クラウドへ送る前に毎回送る中身を確認するかを変える（D093）。
    pub fn set_cloud_confirm(&mut self, confirm: bool) {
        self.cloud.confirm_before_send = confirm;
    }
}

fn non_empty_str(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

fn non_empty(value: Option<&str>) -> Option<String> {
    non_empty_str(value).map(str::to_owned)
}

/// 端末の設定を読む。無ければ既定。読めなければ既定と、知らせる文。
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

/// 呼び出せる形にした接続先。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Connection {
    pub name: String,
    pub provider: Provider,
    /// API の URL（末尾の `/` を除く）。
    pub base_url: String,
    pub model: String,
    /// クラウド（ローカルとLAN以外）の行き先。
    pub cloud: bool,
    /// 行き先（`<provider> <base_url>`）。キーチェーンのアカウントと、クラウドへの送信の許可の単位。
    pub endpoint: String,
    /// この端末で、クラウドへの送信が有効か（ローカルの行き先では常に真。クラウドも既定で真、環境設定で無効にできる）。
    pub allowed: bool,
    /// クラウドへ送る前に毎回送る中身を確認するか（ローカルは常に偽。既定は偽。D093）。
    pub confirm_before_send: bool,
    /// 文脈の長さ（トークン数）。
    pub context_tokens: u64,
    /// 返す分の上限（端末の上書きか `project.toml` の値。無ければ文脈の長さから決める。T4-10）。
    pub output_tokens: Option<u64>,
    /// 構造化出力（JSON Schema の強制）を使う（OpenAI 互換 API・Codex CLI・AGY CLI。T4-2、D094）。
    pub structured_output: bool,
    /// 考える量（この端末の上書き。無ければ送らない。T4-28）。
    pub effort: Option<Effort>,
    /// この端末での呼び方（API キーか外部 CLI。T4-26、D094）。
    pub via: Via,
    /// 外部 CLI の場所（この端末で書いたもの。無ければ探す。T4-26、D094）。
    pub cli: Option<String>,
}

impl Connection {
    /// 文脈の長さと返す分の上限（文脈の組み立てに渡す。T4-10）。
    pub fn budget(&self) -> TokenBudget {
        TokenBudget {
            context_tokens: self.context_tokens,
            output_tokens: self.output_tokens,
        }
    }

    /// キーが必須の接続先か（Messages API を API キーで呼ぶときだけ。CLI はキーを使わない）。
    pub fn needs_key(&self) -> bool {
        self.provider == Provider::Anthropic && self.via == Via::Api
    }

    /// 構造化出力に対応している接続先か。
    pub fn supports_structured_output(&self) -> bool {
        self.via.supports_structured_output(self.provider)
    }

    /// 指定タスクの出力形式に対して、実際に構造化出力（JSON Schema）を付けて送るか（D094）。
    /// Codex の `entries` のように strict JSON Schema へ変換できないタスクは `false` になる。
    pub fn sends_structured_output(&self, output: TaskOutput) -> bool {
        if !self.structured_output || !self.supports_structured_output() {
            return false;
        }
        let Some(schema) = output_schema(output) else {
            return false;
        };
        match self.via {
            Via::Api => self.provider == Provider::OpenaiCompatible,
            Via::ClaudeCode => false,
            Via::Codex => codex_strict_schema(&schema.schema).is_some(),
            Via::Agy => true,
        }
    }

    /// 表示・出自記録用のモデル名（CLI でモデル名を省略したときは `codex（既定）` などを返す）。
    pub fn model_label(&self) -> &str {
        if self.model.is_empty() && self.via.is_cli() {
            self.via.default_model_label()
        } else {
            &self.model
        }
    }

    /// 送り先（行き先・モデル・CLI の実行ファイル・呼び方）。人がクラウドへ送ることを確かめた単位（自律と同期。T4-1、D094）。
    pub fn destination(&self) -> String {
        match self.via {
            Via::Api => format!("{}\n{}", self.endpoint, self.model),
            cli_via => format!(
                "{}\n{}\n{}\n{}",
                self.endpoint,
                self.model_label(),
                self.cli.as_deref().unwrap_or(""),
                cli_via.name()
            ),
        }
    }
}

/// ひな形やサンプルに書かれた仮のモデル名（`[ローカルモデル名]` など）か。
/// 自動フォールバックの「設定済みか」の判定だけに使う（`resolve` 自体は拒まない）。
pub fn is_placeholder_model(model: &str) -> bool {
    let m = model.trim();
    m.starts_with('[') && m.ends_with(']') && m.len() >= 2
}

/// 組み込みの接続先（`local` と `cloud`。`project.toml` に書いていなくても使える。D093）。
pub fn builtin_connection_decls() -> Vec<AiConnectionDecl> {
    vec![
        AiConnectionDecl {
            name: DEFAULT_CONNECTION.to_owned(),
            provider: Some(OPENAI_COMPATIBLE.to_owned()),
            base_url: Some(DEFAULT_LOCAL_BASE_URL.to_owned()),
            ..AiConnectionDecl::default()
        },
        AiConnectionDecl {
            name: CLOUD_CONNECTION.to_owned(),
            provider: Some(ANTHROPIC.to_owned()),
            ..AiConnectionDecl::default()
        },
    ]
}

/// `project.toml` の接続先に、未記載の組み込み接続先（`local`・`cloud`）を補った一覧（D093）。
/// `project.toml` に同名の接続先（または型エラー等で読み飛ばした `broken`）があれば組み込みで置き換えない。
pub fn effective_decls_excluding(
    project_decls: &[AiConnectionDecl],
    broken: &[String],
) -> Vec<AiConnectionDecl> {
    let mut out = project_decls.to_vec();
    for builtin in builtin_connection_decls() {
        if !out.iter().any(|d| d.name == builtin.name) && !broken.iter().any(|b| b == &builtin.name)
        {
            out.push(builtin);
        }
    }
    out
}

/// `project.toml` の接続先に、未記載の組み込み接続先（`local`・`cloud`）を補った一覧（D093）。
pub fn effective_decls(project_decls: &[AiConnectionDecl]) -> Vec<AiConnectionDecl> {
    effective_decls_excluding(project_decls, &[])
}

/// `Settings` から有効な接続先一覧を返す（破損した `[ai.<名前>]` は組み込みで置き換えない。D093）。
pub fn effective_decls_for(settings: &Settings) -> Vec<AiConnectionDecl> {
    effective_decls_excluding(&settings.ai, &settings.broken_ai)
}

/// 接続先の宣言に端末の上書きを重ね、呼び出せる形にする。足りない・誤った値は、知らせる文で返す。
pub fn resolve(decl: &AiConnectionDecl, machine: &MachineSettings) -> Result<Connection, String> {
    resolve_with(decl, machine, true)
}

/// モデルの一覧を読むための解決（T4-23、N4）：`resolve` と同じで、`model` が無くてもよい（無ければ空）。
pub fn resolve_for_models(
    decl: &AiConnectionDecl,
    machine: &MachineSettings,
) -> Result<Connection, String> {
    resolve_with(decl, machine, false)
}

fn resolve_with(
    decl: &AiConnectionDecl,
    machine: &MachineSettings,
    needs_model: bool,
) -> Result<Connection, String> {
    let name = &decl.name;
    let over = machine.connections.get(name);
    let via = over.and_then(|o| o.via).unwrap_or_default();
    let decl_provider_name = decl.provider.as_deref().unwrap_or(OPENAI_COMPATIBLE);
    let decl_provider = Provider::parse(decl_provider_name);
    let provider = match over.and_then(|o| o.provider) {
        Some(p) => p,
        None => decl_provider.ok_or_else(|| {
            format!(
                "[ai.{name}] の provider「{decl_provider_name}」には対応していません（{OPENAI_COMPATIBLE} か {ANTHROPIC}）"
            )
        })?,
    };
    let provider_changed = over
        .and_then(|o| o.provider)
        .is_some_and(|p| decl_provider != Some(p));
    let raw_base_url = over
        .and_then(|o| o.base_url.clone())
        .or_else(|| (!provider_changed).then(|| decl.base_url.clone()).flatten())
        .or_else(|| match provider {
            Provider::Anthropic => Some(ANTHROPIC_BASE_URL.to_owned()),
            Provider::OpenaiCompatible if name == DEFAULT_CONNECTION => {
                Some(DEFAULT_LOCAL_BASE_URL.to_owned())
            }
            Provider::OpenaiCompatible => None,
        });
    let (base_url, parsed_url) = if via.is_cli() {
        // CLI は自身に設定された行き先へ送るため、`base_url` が未設定でも失敗させない（D094）。
        let normalized = raw_base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|written| {
                Url::parse(written)
                    .ok()
                    .filter(|u| matches!(u.scheme(), "http" | "https"))
                    .map(|u| u.as_str().trim_end_matches('/').to_owned())
            })
            .unwrap_or_default();
        (normalized, None)
    } else {
        let written =
            raw_base_url.ok_or_else(|| format!("[ai.{name}] に base_url がありません"))?;
        let written = written.trim();
        let url = Url::parse(written).map_err(|e| {
            format!("[ai.{name}] の base_url「{written}」を URL として読めません：{e}")
        })?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(format!(
                "[ai.{name}] の base_url は http か https の URL で書きます"
            ));
        }
        // 読んだ URL の書き方にそろえる（`HTTP:/host` のような書き方でも、行き先と http の判断を誤らないため）。
        let normalized = url.as_str().trim_end_matches('/').to_owned();
        (normalized, Some(url))
    };
    let cli_over = over.and_then(|o| o.effective_cli_override(via));
    // CLI（Codex・AGY、および Anthropic 以外からの Claude Code）では、project.toml の別プロバイダ向け
    // モデル名を引き継いで誤送信しない（呼び方ごとの端末上書きがあればそれを使い、無ければ CLI の既定モデルを使う。D094）。
    let inherit_decl_model = match via {
        Via::Api => !provider_changed,
        Via::ClaudeCode => {
            !provider_changed
                && decl_provider == Some(Provider::Anthropic)
                && decl
                    .model
                    .as_deref()
                    .is_some_and(|m| !is_placeholder_model(m))
        }
        Via::Codex | Via::Agy => false,
    };
    let model = if via.is_cli() {
        cli_over.and_then(|o| o.model.clone())
    } else {
        over.and_then(|o| o.model.clone())
    }
    .or_else(|| inherit_decl_model.then(|| decl.model.clone()).flatten())
    .map(|m| m.trim().to_owned())
    .filter(|m| !m.is_empty());
    let model = match model {
        Some(model) => model,
        None if needs_model && !via.is_cli() => {
            return Err(format!(
                "[ai.{name}] に model がありません（環境設定の「AIの接続」で設定します）"
            ));
        }
        None => String::new(),
    };
    if via.is_cli() {
        validate_cli_model(&model).map_err(|e| format!("[ai.{name}] {e}"))?;
    }
    // CLI 経由は常に外部サービスへ送るためクラウド扱いとし、行き先も `cli <呼び方>` で分ける（D094）。
    let cloud = via.is_cli()
        || provider == Provider::Anthropic
        || !parsed_url
            .as_ref()
            .is_some_and(|u| u.host().is_some_and(|h| is_local_host(&h)));
    let endpoint = if via.is_cli() {
        format!("cli {}", via.name())
    } else {
        format!("{} {base_url}", provider.name())
    };
    // D094 以前の Claude Code は `anthropic https://api.anthropic.com/v1` で送信ブロックしていたため、
    // 明示的に `cli claude-code` を再許可するまではブロック状態を引き継ぐ（fail-closed）。
    let legacy_claude_blocked = via == Via::ClaudeCode
        && machine
            .cloud
            .blocked
            .contains(&format!("{ANTHROPIC} {ANTHROPIC_BASE_URL}"))
        && !machine.cloud.cli_allowed.contains(&endpoint);
    let allowed = !cloud || (!machine.cloud.blocked.contains(&endpoint) && !legacy_claude_blocked);
    let confirm_before_send = cloud && machine.cloud.confirm_before_send;
    let inherit_decl_budget = match via {
        Via::Api => !provider_changed,
        Via::ClaudeCode => !provider_changed && decl_provider == Some(Provider::Anthropic),
        Via::Codex | Via::Agy => false,
    };
    let context_tokens = if via.is_cli() {
        cli_over.and_then(|o| o.context_tokens)
    } else {
        over.and_then(|o| o.context_tokens)
    }
    .filter(|&n| n > 0)
    .or_else(|| inherit_decl_budget.then_some(decl.context_tokens).flatten())
    .unwrap_or(if via.is_cli() {
        CLI_CONTEXT_TOKENS
    } else {
        match provider {
            Provider::OpenaiCompatible => DEFAULT_CONTEXT_TOKENS,
            Provider::Anthropic => ANTHROPIC_CONTEXT_TOKENS,
        }
    });
    let output_tokens = if via.is_cli() {
        cli_over.and_then(|o| o.output_tokens)
    } else {
        over.and_then(|o| o.output_tokens)
    }
    .filter(|&n| n > 0)
    .or_else(|| inherit_decl_budget.then_some(decl.output_tokens).flatten());
    let structured_output = via.supports_structured_output(provider)
        && if via.is_cli() {
            cli_over.and_then(|o| o.structured_output)
        } else {
            over.and_then(|o| o.structured_output).or_else(|| {
                (!provider_changed)
                    .then_some(decl.structured_output)
                    .flatten()
            })
        }
        .unwrap_or(false);
    let effort = if via.is_cli() {
        cli_over.and_then(|o| o.effort)
    } else {
        over.and_then(|o| o.effort)
    };
    Ok(Connection {
        name: name.clone(),
        provider,
        base_url,
        model,
        cloud,
        endpoint,
        allowed,
        confirm_before_send,
        context_tokens,
        output_tokens,
        structured_output,
        effort,
        via,
        cli: over.and_then(|o| o.cli_for(via)),
    })
}

/// Claude Code（CLI）で呼べる接続先か：Messages API で、URL が既定（`https://api.anthropic.com/v1`）のもの（T4-26）。
pub fn claude_code_capable(provider: Provider, base_url: &str) -> bool {
    provider == Provider::Anthropic && base_url.trim_end_matches('/') == ANTHROPIC_BASE_URL
}

/// 端末の外へ出ない行き先か（この端末と、LAN の中）。localhost、`*.localhost`、`*.local`、ループバック、
/// プライベートとリンクローカルのアドレス。
pub fn is_local_host(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local")
        }
        url::Host::Ipv4(ip) => is_local_v4(*ip),
        url::Host::Ipv6(ip) => is_local_v6(*ip),
    }
}

/// ループバック（この端末自身：`localhost`・`*.localhost`・`127.0.0.0/8`・`::1`）か。
/// クラウド扱いの接続（Anthropic 互換など）でもループバック宛てだけは OS のプロキシ設定を通さずに接続する
/// （企業プロキシ経由で届く LAN 内や `*.local` のゲートウェイには適用しない）。
pub fn is_loopback_host(host: &url::Host<&str>) -> bool {
    match host {
        url::Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost")
        }
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

fn is_local_v4(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified()
}

fn is_local_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_local_v4(v4);
    }
    let first = ip.segments().first().copied().unwrap_or(0);
    ip.is_loopback()
        || ip.is_unspecified()
        // 一意のローカル（fc00::/7）とリンクローカル（fe80::/10）
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
}

/// 仮のモデル名（`[ローカルモデル名]` など）を実行前に拒む（D093）。
pub fn reject_placeholder_model(conn: Connection) -> Result<Connection, String> {
    if is_placeholder_model(&conn.model) {
        return Err(format!(
            "[ai.{}] のモデルが仮の名前（{}）のままです（環境設定の「AIの接続」で設定します）",
            conn.name, conn.model
        ));
    }
    Ok(conn)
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

fn broken_connection_error(name: &str) -> String {
    format!("[ai.{name}] の定義に誤りがあります（project.toml を直します）")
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
    /// 行き先（URL を解決できたとき）。
    pub endpoint: Option<String>,
    /// 送り先（行き先・モデル・呼び方。解決でき、仮モデル名でないとき。接続テストの確認照合に使う。D093）。
    pub destination: Option<String>,
    pub allowed: bool,
    /// クラウドへ送る前に毎回送る中身を確認するか（D093）。
    pub confirm_before_send: bool,
    /// キーチェーンにキーがある。
    pub has_key: bool,
    /// キーが要る（Messages API。OpenAI 互換は、キーがあれば送る）。
    pub needs_key: bool,
    /// 文脈の長さ（解決できたときだけ）、`project.toml` の値、この端末の上書き（T4-1）。
    pub context_tokens: Option<u64>,
    pub project_context_tokens: Option<u64>,
    pub override_context_tokens: Option<u64>,
    /// 返す分の上限（解決できたときだけ。書いていなければ文脈の長さから決めた値）、`project.toml` の値、この端末の
    /// 上書き（T4-10）。
    pub output_tokens: Option<u64>,
    pub project_output_tokens: Option<u64>,
    pub override_output_tokens: Option<u64>,
    /// 構造化出力を使うか（解決できたときだけ）、`project.toml` の値、この端末の上書き（T4-2）。
    pub structured_output: Option<bool>,
    pub project_structured_output: Option<bool>,
    pub override_structured_output: Option<bool>,
    /// 考える量（この端末の上書き。T4-28）。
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
    /// URL の書き方の知らせ（パスが無い。[`missing_path_hint`]）。
    pub url_hint: Option<String>,
    pub is_default: bool,
    /// 「接続を試す」で送る中身（解決できたときだけ）。
    pub test_preview: Option<String>,
}

/// 接続先の様子の一覧と、キーチェーンを読めなかったときの知らせ（組み込みの `local`・`cloud` も含む。D093）。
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

/// 接続先の様子の一覧と、キーチェーンを読めなかったときの知らせ（組み込みの `local`・`cloud` も常に含む。D093）。
pub fn connection_statuses(
    project_decls: &[AiConnectionDecl],
    machine: &MachineSettings,
    keys: &dyn KeyStore,
) -> (Vec<ConnectionStatus>, Option<String>) {
    connection_statuses_excluding(project_decls, &[], machine, keys)
}
