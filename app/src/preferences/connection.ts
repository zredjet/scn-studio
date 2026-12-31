// AIの接続先の表示の判断（T3-5、D066）：使う前に足りないもの、タイトルバーの AI の様子（T4-17、U03）、試した結果の文。

import type {
  AiConnection,
  AiEffort,
  AiModels,
  AiProvider,
  AiTestResult,
  AiVia,
} from "../core/types.ts";

/** 外部 CLI 経由の呼び方か（D094）。 */
export function isCliVia(via: AiVia): boolean {
  return via !== "api";
}

/** 呼び方の表示名（D094）。 */
export function viaLabel(via: AiVia): string {
  switch (via) {
    case "api":
      return "APIキー";
    case "claude-code":
      return "Claude Code";
    case "codex":
      return "Codex";
    case "agy":
      return "AGY";
  }
}

/** 呼び方に対応する既定の CLI コマンド名（API では null。D094）。 */
export function viaCliName(via: AiVia): string | null {
  switch (via) {
    case "api":
      return null;
    case "claude-code":
      return "claude";
    case "codex":
      return "codex";
    case "agy":
      return "agy";
  }
}

/** 構造化出力（JSON Schema）に対応している接続先か（T4-2・D094・D102：API は OpenAI 互換・Anthropic 両対応）。 */
export function canStructureOutput(c: AiConnection): boolean {
  return c.via === "api" || c.via === "codex" || c.via === "agy";
}

/** 「接続を試す」の様子。 */
export type TestState =
  | { readonly kind: "running" }
  | { readonly kind: "ok"; readonly result: AiTestResult }
  | { readonly kind: "failed"; readonly message: string }
  | { readonly kind: "cancelled" };

/** 試した結果と、試したときの接続先（エンドポイントとモデル）。 */
export interface TestRecord {
  readonly target: string;
  readonly state: TestState;
}

/** 試した結果が今の接続先のものかを見分けるマーク（種類・呼び方・CLI の場所・エンドポイント・モデル）。 */
export function testTarget(connection: AiConnection): string {
  return `${connection.provider}\n${connection.via}\n${connection.cli ?? ""}\n${connection.endpoint ?? ""}\n${connection.model ?? ""}`;
}

/** 今の接続先で試した結果。設定が変わった後の、前の設定の結果は返さない。 */
export function currentTest(
  connection: AiConnection,
  tests: ReadonlyMap<string, TestRecord>,
): TestState | undefined {
  const record = tests.get(connection.name);
  return record !== undefined && record.target === testTarget(connection)
    ? record.state
    : undefined;
}

export function placeLabel(connection: AiConnection): string {
  return connection.cloud ? "クラウド" : "ローカル";
}

/** 使う前に足りないもの。無ければ null。 */
export function readiness(connection: AiConnection): string | null {
  if (connection.problem !== null) return connection.problem;
  if (connection.cloud && !connection.allowed)
    return "この端末からクラウドへ送らない設定になっています";
  if (connection.needs_key && !connection.has_key) return "キーがありません";
  return null;
}

/** 接続先のマークの形（色だけで区別しない。U03）：● 接続中・○ つながらない／まだ・鍵 送ることを未許可。 */
export type ConnectionMark = "on" | "off" | "lock";

/** タイトルバーの AI の様子の、接続先1つ（U03、D086：接続先は名前ごとに並べる）。 */
export interface ConnectionStatus {
  readonly name: string;
  /** ローカルかクラウドか。 */
  readonly place: string;
  readonly mark: ConnectionMark;
  /** 様子の言葉。 */
  readonly state: string;
  /** モデル・エンドポイント・応答の速さ。 */
  readonly detail: string;
  /** 使う前に足りないもの（無ければ null）。 */
  readonly missing: string | null;
  readonly isDefault: boolean;
}

/** タイトルバーの AI の様子。 */
export interface AiStatus {
  readonly connections: readonly ConnectionStatus[];
  /** 全タスク一括で選んでいる接続先（null なら役割またはタスク定義どおり。D093・D104）。 */
  readonly activeConnection: string | null;
  /** 有効な役割プロファイルが 1 件以上設定されているか（T6-07）。 */
  readonly hasActiveRoles?: boolean;
  /** タスク個別の接続先・役割上書きの件数（D093・D104）。 */
  readonly taskOverrideCount: number;
  /** 実行中の数（AI実行・比較・一括点検・自律）。 */
  readonly running: number;
  /** ボタンのツールチップと読み上げ。 */
  readonly title: string;
}

/** 接続先1つの様子。使う前に足りないものを、試した結果より先に通知する。 */
export function connectionStatus(
  c: AiConnection,
  tests: ReadonlyMap<string, TestRecord>,
): ConnectionStatus {
  const missing = readiness(c);
  const test = currentTest(c, tests);
  const [mark, state]: [ConnectionMark, string] =
    c.problem !== null
      ? ["off", "未設定"]
      : c.cloud && !c.allowed
        ? ["lock", "送信を無効化"]
        : missing !== null
          ? ["off", missing]
          : test === undefined || test.kind === "cancelled"
            ? ["off", "まだ試していません"]
            : test.kind === "running"
              ? ["off", "試しています"]
              : test.kind === "failed"
                ? ["off", "つながらない"]
                : ["on", "接続中"];
  const parts = isCliVia(c.via)
    ? [c.model ?? `${viaLabel(c.via)}（既定）`, `${viaLabel(c.via)}（CLI）`]
    : [c.model ?? "モデル未設定", c.base_url ?? "URL なし"];
  if (test?.kind === "ok")
    parts.push(`応答 ${(test.result.elapsed_ms / 1000).toFixed(2)}秒`);
  if (c.problem !== null) parts.push(c.problem);
  return {
    name: c.name,
    place: c.endpoint === null ? "設定に誤り" : placeLabel(c),
    mark,
    state,
    detail: parts.join(" · "),
    missing,
    isDefault: c.is_default,
  };
}

/** タイトルバーの AI の様子（接続先は既定を先に、あとは書いた順）。 */
export function aiStatus(
  connections: readonly AiConnection[],
  tests: ReadonlyMap<string, TestRecord>,
  running: number,
  activeConnection: string | null = null,
  taskOverrideCount = 0,
  hasActiveRoles = false,
): AiStatus {
  const list = [
    ...connections.filter((c) => c.is_default),
    ...connections.filter((c) => !c.is_default),
  ].map((c) => connectionStatus(c, tests));
  const parts =
    list.length === 0
      ? ["接続先がありません"]
      : list.map((c) => `${c.name} ${c.state}`);
  const mode =
    activeConnection !== null
      ? `（一括：${activeConnection}）`
      : hasActiveRoles
        ? "（役割プロファイル有効）"
        : "";
  const title = `AIの接続${mode}：${parts.join("・")}${running > 0 ? `。実行中 ${running}` : ""}`;
  return {
    connections: list,
    activeConnection,
    hasActiveRoles,
    taskOverrideCount,
    running,
    title,
  };
}

/**
 * 試した応答の文。空なら、終わった理由を添える。推論モデル（T4-2）は、思考内容を除いたことと、思考で
 * 上限に達しても、つながっていることを添える。
 */
export function replyText(result: AiTestResult): string {
  const text = result.text.trim();
  const thought = result.thinking_chars.toLocaleString("ja-JP");
  if (text !== "")
    return result.thinking_chars > 0
      ? `応答「${text}」（思考内容 ${thought} 字は除きました）`
      : `応答「${text}」`;
  if (result.thinking_chars > 0)
    return `応答（思考内容 ${thought} 字だけで、回答の前に上限（${result.stop_reason ?? "なし"}）に達しました。つながっています。作品のタスクでは、コンテキスト長を十分に取ります）`;
  return result.stop_reason === null
    ? "応答（空）"
    : `応答（空。終わった理由：${result.stop_reason}）`;
}

/** 構造化出力の欄（T4-2）：project.toml のまま（null）・使う・使わない。 */
export type StructuredChoice = "project" | "on" | "off";

export function structuredChoice(value: boolean | null): StructuredChoice {
  return value === null ? "project" : value ? "on" : "off";
}

export function structuredValue(choice: StructuredChoice): boolean | null {
  return choice === "project" ? null : choice === "on";
}

/** 試した結果の数（トークン数・キャッシュヒット・時間。T6-02、D102）。 */
export function usageText(result: AiTestResult): string {
  const {
    input_tokens,
    output_tokens,
    cached_input_tokens = 0,
    cache_creation_input_tokens = 0,
    estimated,
  } = result.usage;
  const seconds = (result.elapsed_ms / 1000).toFixed(1);
  let cacheNote = "";
  if (input_tokens > 0) {
    if (cached_input_tokens > 0 && cache_creation_input_tokens > 0) {
      const pct = Math.min(
        100,
        Math.round((cached_input_tokens / input_tokens) * 100),
      );
      cacheNote = `（キャッシュ ${cached_input_tokens} / ${pct}%・作成 ${cache_creation_input_tokens}）`;
    } else if (cached_input_tokens > 0) {
      const pct = Math.min(
        100,
        Math.round((cached_input_tokens / input_tokens) * 100),
      );
      cacheNote = `（キャッシュ ${cached_input_tokens} / ${pct}%）`;
    } else if (cache_creation_input_tokens > 0) {
      cacheNote = `（キャッシュ作成 ${cache_creation_input_tokens}）`;
    }
  }
  return `入力 ${input_tokens}${cacheNote}・出力 ${output_tokens} トークン${estimated ? "（文字数からの見積もり）" : ""} · ${seconds}秒`;
}

/**
 * コンテキスト長の上書きの欄（T4-1）を読む。空なら上書きなし（null）、正の整数でなければ `invalid`。
 * 「32,768」のような桁区切りと全角の数字も読む。
 */
export function parseContextTokens(text: string): number | null | "invalid" {
  const plain = text
    .trim()
    .replace(/[０-９]/g, (d) => String.fromCharCode(d.charCodeAt(0) - 0xfee0))
    .replace(/[,，]/g, "");
  if (plain === "") return null;
  if (!/^\d+$/.test(plain)) return "invalid";
  const n = Number(plain);
  return Number.isSafeInteger(n) && n > 0 ? n : "invalid";
}

/** 出力トークンの上限の上書きの欄（T4-10）を読む。読み方はコンテキスト長の欄と同じ。 */
export const parseOutputTokens = parseContextTokens;

/**
 * 出力トークンの上限が、コンテキスト長以上で文脈に使えるトークンが残らないときの通知（T4-10）。どちらかが分からなければ
 * `null`。
 */
export function outputTokensProblem(
  contextTokens: number | null,
  outputTokens: number | null,
): string | null {
  if (contextTokens === null || outputTokens === null) return null;
  return outputTokens >= contextTokens
    ? `出力トークンの上限（${outputTokens.toLocaleString("ja-JP")}）がコンテキスト長（${contextTokens.toLocaleString("ja-JP")}）以上です。文脈に使えるトークンが残らないので、タスクを実行できません`
    : null;
}

/** 思考量の欄（既定は送らない。T4-28）。 */
export type EffortChoice = "default" | AiEffort;

export function effortChoice(value: AiEffort | null): EffortChoice {
  return value ?? "default";
}

export function effortValue(choice: EffortChoice): AiEffort | null {
  return choice === "default" ? null : choice;
}

/** 思考量の見せ方。 */
export function effortLabel(value: AiEffort | null): string {
  switch (value) {
    case null:
      return "既定（送らない）";
    case "low":
      return "低";
    case "medium":
      return "中";
    case "high":
      return "高";
  }
}

/** 接続の種類の欄（D093）：既定（project.toml／組み込み）のまま・OpenAI 互換・Anthropic。 */
export type ProviderChoice = "default" | AiProvider;

export function providerChoice(value: AiProvider | null): ProviderChoice {
  return value ?? "default";
}

export function providerValue(choice: ProviderChoice): AiProvider | null {
  return choice === "default" ? null : choice;
}

/** 「この端末での上書き」の欄の今の内容（T4-12、D093）。 */
export interface OverrideDraft {
  readonly provider?: ProviderChoice;
  readonly url: string;
  readonly model: string;
  readonly tokens: string;
  readonly output: string;
  readonly structured: StructuredChoice;
  readonly effort: EffortChoice;
}

/** 上書きの欄の内容から、保存するときの値。 */
export interface OverrideValues {
  readonly provider: AiProvider | null;
  readonly base_url: string | null;
  readonly model: string | null;
  readonly context_tokens: number | null;
  readonly output_tokens: number | null;
  readonly structured_output: boolean | null;
  readonly effort: AiEffort | null;
}

const DEFAULT_OPENAI_CONTEXT_TOKENS = 8192;
const DEFAULT_ANTHROPIC_CONTEXT_TOKENS = 200_000;
const DEFAULT_CLI_CONTEXT_TOKENS = 200_000;

/**
 * 接続先が `project.toml` のコンテキスト長・出力トークンの上限を引き継ぐか（Rust の `inherit_decl_budget` と同じ規則。D094）。
 * Codex・AGY・Anthropic 以外の Claude Code、および provider 上書き時は引き継がない。
 */
export function inheritsProjectBudget(
  connection: AiConnection,
  nextProvider: string = connection.provider,
): boolean {
  const declProvider =
    connection.project_provider ??
    (connection.in_project
      ? "openai-compatible"
      : connection.name === "cloud"
        ? "anthropic"
        : "openai-compatible");
  const providerChanged = nextProvider !== declProvider;
  if (providerChanged) return false;
  if (connection.via === "api") return true;
  if (connection.via === "claude-code") return declProvider === "anthropic";
  return false;
}

/**
 * 出力トークンの上限がコンテキスト長以上なら、その通知（T4-10、R221、D093、D094）。保存したときに効く値で比べる（欄が空なら
 * 引き継ぐ設定だけ project.toml の値を使い、Codex・AGY 等は CLI 既定の 200,000 で比べる）。
 * どちらの欄も空なら比べない（project.toml だけの食い違いで、ほかの上書きを止めない）。
 */
export function overrideOutputProblem(
  connection: AiConnection,
  draft: Pick<OverrideDraft, "provider" | "tokens" | "output">,
): string | null {
  if (draft.tokens.trim() === "" && draft.output.trim() === "") return null;
  const tokens = parseContextTokens(draft.tokens);
  const output = parseOutputTokens(draft.output);
  const declProvider =
    connection.project_provider ??
    (connection.in_project
      ? "openai-compatible"
      : connection.name === "cloud"
        ? "anthropic"
        : "openai-compatible");
  const nextProvider =
    connection.via === "api" && draft.provider !== undefined
      ? (providerValue(draft.provider) ?? declProvider)
      : connection.provider;
  const inherits = inheritsProjectBudget(connection, nextProvider);
  const providerSwitching =
    connection.via === "api" && nextProvider !== connection.provider;
  const defaultContext = isCliVia(connection.via)
    ? DEFAULT_CLI_CONTEXT_TOKENS
    : nextProvider === "anthropic"
      ? DEFAULT_ANTHROPIC_CONTEXT_TOKENS
      : nextProvider === "openai-compatible"
        ? DEFAULT_OPENAI_CONTEXT_TOKENS
        : null;
  const effectiveContext =
    tokens === "invalid"
      ? null
      : (tokens ??
        (inherits ? connection.project_context_tokens : null) ??
        (providerSwitching
          ? defaultContext
          : connection.override_context_tokens === null
            ? (connection.context_tokens ??
              (isCliVia(connection.via) ? defaultContext : null))
            : isCliVia(connection.via) && !inherits
              ? defaultContext
              : null));
  const effectiveOutput =
    output === "invalid"
      ? null
      : (output ?? (inherits ? connection.project_output_tokens : null));
  return outputTokensProblem(effectiveContext, effectiveOutput);
}

/**
 * 上書きの欄を離れたときに保存するか（T4-12、Z1）。今の上書きと同じなら `unchanged`、欄が正しくないか出力トークンの上限の
 * 上限がコンテキスト長以上なら `invalid`（保存しない）、それ以外は保存する値。`sent`（最後に保存を依頼した値）が
 * あれば、接続先の今の上書きではなくそれと比べる（保存した後、接続先を取り直す前に、同じ値を2回書いたり、
 * 打ち直した前の値を書きそびれたりしないように）。
 */
export function overrideSave(
  connection: AiConnection,
  draft: OverrideDraft,
  sent: OverrideValues | null = null,
):
  | { readonly kind: "unchanged" }
  | { readonly kind: "invalid" }
  | { readonly kind: "save"; readonly values: OverrideValues } {
  const tokens = parseContextTokens(draft.tokens);
  const output = parseOutputTokens(draft.output);
  if (
    tokens === "invalid" ||
    output === "invalid" ||
    overrideOutputProblem(connection, draft) !== null
  ) {
    return { kind: "invalid" };
  }
  const values: OverrideValues = {
    provider: providerValue(draft.provider ?? "default"),
    base_url: draft.url.trim() === "" ? null : draft.url.trim(),
    model: draft.model.trim() === "" ? null : draft.model.trim(),
    context_tokens: tokens,
    output_tokens: output,
    structured_output: structuredValue(draft.structured),
    effort: effortValue(draft.effort),
  };
  const base: OverrideValues = sent ?? {
    provider: connection.override_provider,
    base_url: connection.override_base_url,
    model: connection.override_model,
    context_tokens: connection.override_context_tokens,
    output_tokens: connection.override_output_tokens,
    structured_output: connection.override_structured_output,
    effort: connection.effort,
  };
  const same =
    values.provider === base.provider &&
    values.base_url === base.base_url &&
    values.model === base.model &&
    values.context_tokens === base.context_tokens &&
    values.output_tokens === base.output_tokens &&
    values.structured_output === base.structured_output &&
    values.effort === base.effort;
  return same ? { kind: "unchanged" } : { kind: "save", values };
}

/** 接続先に入っているモデルの一覧を読んだ様子（T4-23、N4）。`base` はコアが依頼した URL（読んでいる間と、コアが
 * 解決できなかった失敗は、押したときの URL）。 */
export type ModelList =
  | { readonly kind: "loading"; readonly base: string | null }
  | {
      readonly kind: "done";
      readonly base: string;
      readonly names: readonly string[];
    }
  | {
      readonly kind: "failed";
      readonly base: string | null;
      readonly message: string;
    };

/** モデル一覧を照合するキー（API は URL、AGY CLI は `agy:<cli>`。D094）。 */
export function modelListKey(c: AiConnection): string | null {
  if (c.via === "agy") return `agy:${c.cli ?? ""}`;
  if (c.via === "api") return c.base_url;
  return null;
}

/** 一覧を読んでいて、読み直せないか（URL や CLI の場所が変わったら、読み直せる。古い返事は捨てるので）。 */
export function modelListBusy(
  c: AiConnection,
  list: ModelList | null,
): boolean {
  return list?.kind === "loading" && list.base === modelListKey(c);
}

/** コアの返事を一覧の様子にする。 */
export function modelListOf(reply: AiModels): ModelList {
  return reply.names !== null
    ? { kind: "done", base: reply.base_url, names: reply.names }
    : { kind: "failed", base: reply.base_url, message: reply.error ?? "" };
}

/** モデルの一覧を読める接続先か（OpenAI 互換・キーのある Anthropic API・AGY CLI。D093、D094）。 */
export function canListModels(c: AiConnection): boolean {
  if (c.endpoint === null) return false;
  if (c.cloud && !c.allowed) return false;
  if (c.via === "agy") return true;
  if (c.via !== "api") return false;
  if (c.base_url === null) return false;
  if (c.needs_key && !c.has_key) return false;
  return true;
}

/** 今の接続先の一覧（一覧非対応の接続先や、別の URL・CLI 向けの読込中・結果は見せない。D094）。 */
export function currentModelList(
  c: AiConnection,
  list: ModelList | null,
): ModelList | null {
  if (list === null || !canListModels(c)) return null;
  const key = modelListKey(c);
  if (list.kind === "loading") {
    return list.base === key ? list : null;
  }
  return list.base === key ? list : null;
}

/** 一覧の通知（読んでいる・何個から選べる・無い・読めない）。 */
export function modelListText(list: ModelList): string {
  switch (list.kind) {
    case "loading":
      return "モデルの一覧を読んでいます";
    case "done":
      return list.names.length === 0
        ? "接続先にモデルがありません（Ollama は pull、LM Studio はダウンロードしてから読み直します）"
        : `この接続先に入っている ${list.names.length} 個から選べます`;
    case "failed":
      return `モデルの一覧を読めません：${list.message}`;
  }
}

/** 外部 CLI を確認した様子（T4-26、D094）。 */
export type CliCheck =
  | { readonly kind: "checking" }
  | {
      readonly kind: "found";
      readonly path: string;
      readonly version: string;
      readonly logged_in: boolean | null;
    }
  | { readonly kind: "failed"; readonly message: string };

/** CLI の確認結果と対象（呼び方＋正規化パス）の組。別 CLI や別パスへ編集したら古い結果を見せない。 */
export interface CliCheckRecord {
  readonly target: string;
  readonly state: CliCheck;
}

export function cliCheckTarget(via: AiVia, cli: string): string {
  return `${via}\n${cli.trim()}`;
}

export function currentCliCheck(
  via: AiVia,
  cli: string,
  record: CliCheckRecord | null,
): CliCheck | null {
  if (record === null || !isCliVia(via)) return null;
  return record.target === cliCheckTarget(via, cli) ? record.state : null;
}

/** 外部 CLI を確認した様子の文（ログインの様子が分からなければ「接続を試す」で確認する。T4-26、D094）。 */
export function cliCheckText(
  check: CliCheck,
  via: AiVia = "claude-code",
): string {
  switch (check.kind) {
    case "checking":
      return "CLI を確認しています";
    case "found": {
      const loginHint =
        via === "codex"
          ? "ログインしていません。ターミナルで codex login を実行してログインします"
          : via === "agy"
            ? "ログインしていません。ターミナルで agy login を実行してログインします"
            : "ログインしていません。ターミナルで claude を起動してログインします";
      const login =
        check.logged_in === true
          ? "ログイン済み"
          : check.logged_in === false
            ? loginHint
            : "ログインは「接続を試す」で確認します";
      return `見つかりました：${check.path}（${check.version}）。${login}`;
    }
    case "failed":
      return `CLI を確認できません：${check.message}`;
  }
}
