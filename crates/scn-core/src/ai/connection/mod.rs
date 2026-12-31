//! 接続先の解決（T3-5、D066）：作品フォルダの `project.toml` の `[ai.<名前>]` に、端末の設定（URL・モデルの
//! 上書きと、クラウドへの送信の許可）を重ね、呼び出せる形にする。

mod machine;
mod resolve;
mod routing;
mod status;

use serde::{Deserialize, Serialize};

pub use machine::{
    CliOverride, CloudSettings, MachineSettings, Override, RoleProfile, TaskConnectionSource,
    TaskOverride, TaskTargetOverride, read_machine_settings, write_machine_settings,
};
pub use resolve::{
    Connection, builtin_connection_decls, claude_code_capable, effective_decls,
    effective_decls_excluding, effective_decls_for, is_local_host, is_loopback_host,
    is_placeholder_model, reject_placeholder_model, resolve, resolve_for_models,
    resolve_target_override, resolve_with_role_overlay,
};
pub use routing::{
    ResolvedTaskConnection, default_connection, default_role_for_task,
    effective_default_connection, ready_connections, ready_connections_excluding, task_connection,
    task_connection_detailed_for, task_connection_detailed_with_keys, task_connection_for,
    task_connection_name, task_connection_resolved, task_connection_resolved_for,
    task_connection_with_keys,
};
pub use status::{
    ConnectionStatus, RoleStatus, connection_statuses, connection_statuses_excluding,
    connection_statuses_for, role_statuses_for,
};

/// OpenAI 互換の API（チャットの補完）。Ollama、LM Studio、llama.cpp のサーバー、互換のクラウドをまとめて扱う。
pub const OPENAI_COMPATIBLE: &str = "openai-compatible";
/// Anthropic の Messages API（ネイティブのアダプタ）。
pub const ANTHROPIC: &str = "anthropic";
/// `provider = "anthropic"` で `base_url` を書かないときの URL。
pub const ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com/v1";
/// コンテキスト長（`context_tokens`）を書かないときの既定（OpenAI 互換。ローカルの LLM の短い文脈でも動くように）。
pub const DEFAULT_CONTEXT_TOKENS: u64 = 8192;
/// コンテキスト長を書かないときの既定（Messages API）。
pub const ANTHROPIC_CONTEXT_TOKENS: u64 = 200_000;
/// コンテキスト長を書かないときの既定（外部 CLI：Claude Code・Codex・AGY。D094）。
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

/// 思考量（T4-28、D088）。送り方は接続先ごとに変わる（OpenAI 互換は `reasoning_effort`、Messages API は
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

/// 用途別の役割プロファイル（Phase 6 Wave 2、T6-07、D104）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole {
    /// 高速（要約・表記・分類・言い換え・問い返し）。
    Fast,
    /// 執筆（下書き・続き・掛け合い・あらすじ・ネタ出し・案出し）。
    Writing,
    /// 精密（口調・設定矛盾・構造点検・影響スキャン・一括見直し・指摘修正）。
    Precise,
}

impl ModelRole {
    pub const ALL: [Self; 3] = [Self::Fast, Self::Writing, Self::Precise];

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "fast" => Some(Self::Fast),
            "writing" => Some(Self::Writing),
            "precise" => Some(Self::Precise),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Writing => "writing",
            Self::Precise => "precise",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fast => "高速",
            Self::Writing => "執筆",
            Self::Precise => "精密",
        }
    }
}

/// 役割・比較スロットにおける思考量の上書き（非推論モデル向けに親接続先の `effort` を明示無効化できる。T6-07・T6-09、D104）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffortOverride {
    /// 接続先の設定をそのまま引き継ぐ。
    #[default]
    Inherit,
    /// 接続先に `effort` があっても送らない。
    Off,
    Low,
    Medium,
    High,
}

impl EffortOverride {
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn is_inherit(&self) -> bool {
        matches!(self, Self::Inherit)
    }

    pub fn apply(self, base: Option<Effort>) -> Option<Effort> {
        match self {
            Self::Inherit => base,
            Self::Off => None,
            Self::Low => Some(Effort::Low),
            Self::Medium => Some(Effort::Medium),
            Self::High => Some(Effort::High),
        }
    }
}

/// 並列比較などで特定の役割または接続先＋モデルを直接指定するターゲット（T6-09、D104）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunTargetOverride {
    Role {
        role: ModelRole,
    },
    Connection {
        connection: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_via: Option<Via>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_provider: Option<Provider>,
        #[serde(default, skip_serializing_if = "EffortOverride::is_inherit")]
        effort: EffortOverride,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_tokens: Option<u64>,
    },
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

    /// 設定・送信先で使う識別子。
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

    /// 構造化出力（JSON Schema の強制）に対応しているか（D094・D102：API は OpenAI 互換・Anthropic 両対応）。
    pub fn supports_structured_output(self, _provider: Provider) -> bool {
        match self {
            Self::Api | Self::Codex | Self::Agy => true,
            Self::ClaudeCode => false,
        }
    }
}

pub(super) fn non_empty_str(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

pub(super) fn non_empty(value: Option<&str>) -> Option<String> {
    non_empty_str(value).map(str::to_owned)
}

pub(super) fn broken_connection_error(name: &str) -> String {
    format!("[ai.{name}] の定義に誤りがあります（project.toml を直します）")
}
