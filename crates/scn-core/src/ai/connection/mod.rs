//! 接続先の解決（T3-5、D066）：作品フォルダの `project.toml` の `[ai.<名前>]` に、端末の設定（URL・モデルの
//! 上書きと、クラウドへの送信の許可）を重ね、呼び出せる形にする。

mod machine;
mod resolve;
mod routing;
mod status;

use serde::{Deserialize, Serialize};

pub use machine::{
    CliOverride, CloudSettings, MachineSettings, Override, TaskConnectionSource, TaskOverride,
    read_machine_settings, write_machine_settings,
};
pub use resolve::{
    Connection, builtin_connection_decls, claude_code_capable, effective_decls,
    effective_decls_excluding, effective_decls_for, is_local_host, is_loopback_host,
    is_placeholder_model, reject_placeholder_model, resolve, resolve_for_models,
};
pub use routing::{
    default_connection, effective_default_connection, ready_connections,
    ready_connections_excluding, task_connection, task_connection_for, task_connection_name,
    task_connection_resolved, task_connection_resolved_for, task_connection_with_keys,
};
pub use status::{
    ConnectionStatus, connection_statuses, connection_statuses_excluding, connection_statuses_for,
};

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

pub(super) fn non_empty_str(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

pub(super) fn non_empty(value: Option<&str>) -> Option<String> {
    non_empty_str(value).map(str::to_owned)
}

pub(super) fn broken_connection_error(name: &str) -> String {
    format!("[ai.{name}] の定義に誤りがあります（project.toml を直します）")
}
