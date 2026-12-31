//! 接続先の解決（`project.toml` の宣言＋端末設定の上書き→呼び出せる [`Connection`]）とホスト判定。

use std::net::{Ipv4Addr, Ipv6Addr};

use reqwest::Url;
use serde::Serialize;

use super::{
    ANTHROPIC, ANTHROPIC_BASE_URL, ANTHROPIC_CONTEXT_TOKENS, CLI_CONTEXT_TOKENS, CLOUD_CONNECTION,
    DEFAULT_CONNECTION, DEFAULT_CONTEXT_TOKENS, DEFAULT_LOCAL_BASE_URL, Effort, EffortOverride,
    MachineSettings, ModelRole, OPENAI_COMPATIBLE, Provider, RoleProfile, RunTargetOverride, Via,
    broken_connection_error, non_empty_str,
};
use crate::ai::cli_common::validate_cli_model;
use crate::ai::context::TokenBudget;
use crate::ai::keys::KeyStore;
use crate::ai::schema::{effective_output_schema, effective_output_schema_for_output};
use crate::ai::task::{AiTask, TaskOutput};
use crate::project::{AiConnectionDecl, Settings};

/// 呼び出せる形にした接続先。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Connection {
    pub name: String,
    pub provider: Provider,
    /// API の URL（末尾の `/` を除く）。
    pub base_url: String,
    pub model: String,
    /// クラウド（ローカルとLAN以外）のエンドポイント。
    pub cloud: bool,
    /// エンドポイント（`<provider> <base_url>`）。キーチェーンのアカウントと、クラウドへの送信の許可の単位。
    pub endpoint: String,
    /// この端末で、クラウドへの送信が有効か（ローカルのエンドポイントでは常に真。クラウドも既定で真、環境設定で無効にできる）。
    pub allowed: bool,
    /// クラウドへ送る前に毎回送信内容を確認するか（ローカルは常に偽。既定は偽。D093）。
    pub confirm_before_send: bool,
    /// コンテキスト長（トークン数）。
    pub context_tokens: u64,
    /// 出力トークンの上限（端末の上書きか `project.toml` の値。無ければコンテキスト長から決める。T4-10）。
    pub output_tokens: Option<u64>,
    /// 構造化出力（JSON Schema の強制）を使う（OpenAI 互換 API・Codex CLI・AGY CLI。T4-2、D094）。
    pub structured_output: bool,
    /// 思考量（この端末の上書き。無ければ送らない。T4-28）。
    pub effort: Option<Effort>,
    /// この端末での呼び方（API キーか外部 CLI。T4-26、D094）。
    pub via: Via,
    /// 外部 CLI の場所（この端末で書いたもの。無ければ探す。T4-26、D094）。
    pub cli: Option<String>,
}

impl Connection {
    /// コンテキスト長と出力トークンの上限（文脈の組み立てに渡す。T4-10）。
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

    /// 指定タスクの出力形式に対して、実際に構造化出力（JSON Schema）を付けて送るか（D094・D102）。
    pub fn sends_structured_output(&self, output: TaskOutput) -> bool {
        effective_output_schema_for_output(self, output).is_some()
    }

    /// 指定タスク全体（`DiffScope` を含む）に対して、実際に構造化出力を付けて送るか（D102）。
    pub fn sends_structured_output_for_task(&self, task: &AiTask) -> bool {
        effective_output_schema(self, task).is_some()
    }

    /// 表示・出自記録用のモデル名（CLI でモデル名を省略したときは `codex（既定）` などを返す）。
    pub fn model_label(&self) -> &str {
        if self.model.is_empty() && self.via.is_cli() {
            self.via.default_model_label()
        } else {
            &self.model
        }
    }

    /// 送信先（エンドポイント・モデル・CLI の実行ファイル・呼び方）。人がクラウドへ送ることを確認した単位（自律と同期。T4-1、D094）。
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

    /// 実行条件の非可逆フィンガープリント（エンドポイント・接続先名・モデル・思考量・トークン上限・構造化出力を含む。T6-07〜T6-10、D104）。
    /// 生 URL のクエリ／認証情報や CLI 絶対パスを `.cache/` に書かずに設定変化を厳密検知する。
    pub fn execution_signature(&self) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let dest = self.destination();
        let effort = self.effort.map_or("", Effort::name);
        let ctx = self.context_tokens.to_string();
        let out = self.budget().output().to_string();
        let structured = if self.structured_output { "1" } else { "0" };
        let cloud = if self.cloud { "1" } else { "0" };
        for part in [
            self.name.as_str(),
            self.provider.name(),
            self.via.name(),
            self.base_url.as_str(),
            dest.as_str(),
            cloud,
            effort,
            ctx.as_str(),
            out.as_str(),
            structured,
        ] {
            for b in part.bytes().chain(std::iter::once(0x1f)) {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
        format!("sig-{hash:016x}")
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

/// 接続先の宣言に端末の上書きを重ね、呼び出せる形にする。足りない・誤った値は、通知する文で返す。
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
        // CLI は自身に設定されたエンドポイントへ送るため、`base_url` が未設定でも失敗させない（D094）。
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
        // 読んだ URL の書き方にそろえる（`HTTP:/host` のような書き方でも、エンドポイントと http の判断を誤らないため）。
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
    // CLI 経由は常に外部サービスへ送るためクラウド扱いとし、エンドポイントも `cli <呼び方>` で分ける（D094）。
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

/// 端末の外へ出ないエンドポイントか（この端末と、LAN の中）。localhost、`*.localhost`、`*.local`、ループバック、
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

#[allow(clippy::too_many_arguments)]
fn apply_overlay(
    mut base: Connection,
    model_override: Option<&str>,
    expected_via: Option<Via>,
    expected_provider: Option<Provider>,
    effort_override: EffortOverride,
    context_tokens: Option<u64>,
    output_tokens: Option<u64>,
    owner_label: &str,
) -> Result<Connection, String> {
    if let Some(model) = non_empty_str(model_override) {
        let Some(via) = expected_via else {
            return Err(format!(
                "{owner_label} のモデル「{model}」に呼び方（expected_via）の記録がありません（環境設定でモデルを選び直します）"
            ));
        };
        if via != base.via {
            return Err(format!(
                "{owner_label} のモデル「{model}」は呼び方 {} 向けに設定されていますが、接続先「{}」は現在 {} です（環境設定でモデルを選び直します）",
                via.name(),
                base.name,
                base.via.name()
            ));
        }
        if base.via == Via::Api {
            let Some(provider) = expected_provider else {
                return Err(format!(
                    "{owner_label} のモデル「{model}」に種類（expected_provider）の記録がありません（環境設定でモデルを選び直します）"
                ));
            };
            if provider != base.provider {
                return Err(format!(
                    "{owner_label} のモデル「{model}」は種類 {} 向けに設定されていますが、接続先「{}」は現在 {} です（環境設定でモデルを選び直します）",
                    provider.name(),
                    base.name,
                    base.provider.name()
                ));
            }
        }
        base.model = model.to_owned();
    }
    if base.model.is_empty() && !base.via.is_cli() {
        return Err(format!(
            "{owner_label}（接続先「{}」）に model がありません（環境設定の「AIの接続」で設定します）",
            base.name
        ));
    }
    if base.via.is_cli() {
        validate_cli_model(&base.model).map_err(|e| format!("{owner_label}：{e}"))?;
    }
    base = reject_placeholder_model(base)?;
    base.effort = effort_override.apply(base.effort);
    if let Some(ctx) = context_tokens.filter(|&n| n > 0) {
        base.context_tokens = ctx;
    }
    if let Some(out) = output_tokens.filter(|&n| n > 0) {
        base.output_tokens = Some(out);
    }
    Ok(base)
}

/// 接続先宣言に役割プロファイルの不変オーバーレイを重ねて解決する（`machine.connections` は一切変更しない。T6-07、D104）。
pub fn resolve_with_role_overlay(
    decl: &AiConnectionDecl,
    machine: &MachineSettings,
    role: ModelRole,
    profile: &RoleProfile,
) -> Result<Connection, String> {
    let base = resolve_for_models(decl, machine)?;
    let owner_label = format!("役割「{}」", role.label());
    apply_overlay(
        base,
        profile.model_override(),
        profile.expected_via,
        profile.expected_provider,
        profile.effort,
        profile.context_tokens,
        profile.output_tokens,
        &owner_label,
    )
}

/// 並列比較などの明示ターゲット指定（役割または接続先＋モデル／思考量）を fail-closed で解決する（T6-09、D104）。
pub fn resolve_target_override(
    settings: &Settings,
    machine: &MachineSettings,
    keys: Option<&dyn KeyStore>,
    target: &RunTargetOverride,
) -> Result<(Connection, Option<ModelRole>), String> {
    let decls = effective_decls_for(settings);
    let (conn, role) = match target {
        RunTargetOverride::Role { role } => {
            let Some(profile) = machine.role_profile(*role) else {
                return Err(format!(
                    "役割「{}」に接続先が割り当てられていません（環境設定の「AIの接続」で設定します）",
                    role.label()
                ));
            };
            let Some(name) = profile.connection_name() else {
                return Err(format!("役割「{}」に接続先がありません", role.label()));
            };
            if settings.broken_ai.iter().any(|b| b == name) {
                return Err(broken_connection_error(name));
            }
            let decl = decls.iter().find(|d| d.name == name).ok_or_else(|| {
                format!(
                    "役割「{}」に選んだ接続先「{name}」がこの作品にありません（環境設定で選び直します）",
                    role.label()
                )
            })?;
            (
                resolve_with_role_overlay(decl, machine, *role, profile)?,
                Some(*role),
            )
        }
        RunTargetOverride::Connection {
            connection,
            model,
            expected_via,
            expected_provider,
            effort,
            context_tokens,
            output_tokens,
        } => {
            let name = connection.trim();
            if name.is_empty() {
                return Err("比較する接続先を選んでください".to_owned());
            }
            if settings.broken_ai.iter().any(|b| b == name) {
                return Err(broken_connection_error(name));
            }
            let decl = decls
                .iter()
                .find(|d| d.name == name)
                .ok_or_else(|| format!("接続先「{name}」がこの作品にありません"))?;
            let base = resolve_for_models(decl, machine)?;
            let conn = apply_overlay(
                base,
                model.as_deref(),
                *expected_via,
                *expected_provider,
                *effort,
                *context_tokens,
                *output_tokens,
                &format!("接続先「{name}」"),
            )?;
            (conn, None)
        }
    };
    if conn.cloud && !conn.allowed {
        return Err(crate::ai::client::AiError::CloudNotAllowed(conn.name).to_string());
    }
    if conn.needs_key()
        && let Some(store) = keys
    {
        match store.get(&conn.endpoint) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(crate::ai::client::AiError::NoKey(conn.name).to_string()),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok((conn, role))
}
