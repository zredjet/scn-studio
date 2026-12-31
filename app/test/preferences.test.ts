// 環境設定の AI の接続先（T3-5、D066）の判断のテスト：使う前に足りないもの、タイトルバーの表示、結果の文。

import assert from "node:assert/strict";
import { test } from "node:test";
import type { AiConnection } from "../src/core/types.ts";
import {
  aiStatus,
  canListModels,
  canStructureOutput,
  cliCheckTarget,
  cliCheckText,
  connectionStatus,
  currentCliCheck,
  currentModelList,
  currentTest,
  effortChoice,
  effortLabel,
  effortValue,
  inheritsProjectBudget,
  modelListBusy,
  modelListKey,
  modelListOf,
  modelListText,
  type OverrideDraft,
  outputTokensProblem,
  overrideOutputProblem,
  overrideSave,
  parseContextTokens,
  parseOutputTokens,
  providerChoice,
  providerValue,
  readiness,
  replyText,
  structuredChoice,
  structuredValue,
  type TestRecord,
  type TestState,
  testTarget,
  usageText,
} from "../src/preferences/connection.ts";

function connection(over: Partial<AiConnection>): AiConnection {
  return {
    name: "local",
    in_project: true,
    provider: "openai-compatible",
    project_provider: "openai-compatible",
    override_provider: null,
    base_url: "http://localhost:11434/v1",
    model: "qwen3",
    project_base_url: "http://localhost:11434/v1",
    project_model: "qwen3",
    override_base_url: null,
    override_model: null,
    cloud: false,
    endpoint: "openai-compatible http://localhost:11434/v1",
    destination: "openai-compatible http://localhost:11434/v1\nqwen3",
    allowed: true,
    confirm_before_send: false,
    has_key: false,
    needs_key: false,
    via: "api",
    cli: null,
    cli_supported: true,
    context_tokens: 8192,
    project_context_tokens: null,
    override_context_tokens: null,
    output_tokens: 2048,
    project_output_tokens: null,
    override_output_tokens: null,
    structured_output: false,
    project_structured_output: null,
    override_structured_output: null,
    effort: null,
    problem: null,
    url_hint: null,
    is_default: true,
    test_preview: "POST http://localhost:11434/v1/chat/completions",
    ...over,
  };
}

test("使う前に足りないもの：設定の誤り、クラウドの許可、キーの順", () => {
  assert.equal(readiness(connection({})), null);
  assert.equal(
    readiness(connection({ problem: "[ai.local] に model がありません" })),
    "[ai.local] に model がありません",
  );
  const cloud = connection({
    name: "cloud",
    provider: "anthropic",
    cloud: true,
    allowed: false,
    needs_key: true,
  });
  assert.equal(
    readiness(cloud),
    "この端末からクラウドへ送らない設定になっています",
  );
  assert.equal(readiness({ ...cloud, allowed: true }), "キーがありません");
  assert.equal(readiness({ ...cloud, allowed: true, has_key: true }), null);
});

test("タイトルバーの AI の様子：接続先ごとのマークと言葉（U03）", () => {
  const tests = new Map<string, TestRecord>();
  const none = aiStatus([], tests, 0);
  assert.deepEqual(none.connections, []);
  assert.match(none.title, /接続先がありません/);
  const list = [
    connection({
      name: "cloud",
      provider: "anthropic",
      cloud: true,
      allowed: false,
      needs_key: true,
      is_default: false,
    }),
    connection({}),
  ];
  const record = (name: string, state: TestState): TestRecord => {
    const c = list.find((x) => x.name === name);
    assert.ok(c);
    return { target: testTarget(c), state };
  };
  // 既定の接続先を先に並べる。クラウドで未許可は鍵のマーク。
  const shown = aiStatus(list, tests, 0);
  assert.deepEqual(
    shown.connections.map((c) => [c.name, c.place, c.mark, c.state]),
    [
      ["local", "ローカル", "off", "まだ試していません"],
      ["cloud", "クラウド", "lock", "送信を無効化"],
    ],
  );
  assert.equal(
    shown.title,
    "AIの接続：local まだ試していません・cloud 送信を無効化",
  );
  tests.set("local", record("local", { kind: "running" }));
  assert.equal(aiStatus(list, tests, 0).connections[0]?.state, "試しています");
  tests.set("local", record("local", { kind: "failed", message: "x" }));
  assert.equal(aiStatus(list, tests, 0).connections[0]?.state, "つながらない");
  tests.set("local", record("local", { kind: "cancelled" }));
  assert.equal(aiStatus(list, tests, 0).connections[0]?.mark, "off");
  tests.set(
    "local",
    record("local", {
      kind: "ok",
      result: {
        text: "はい",
        usage: { input_tokens: 1, output_tokens: 1, estimated: false },
        stop_reason: "stop",
        thinking_chars: 0,
        elapsed_ms: 120,
      },
    }),
  );
  const ok = aiStatus(list, tests, 2);
  assert.equal(ok.connections[0]?.mark, "on");
  assert.equal(ok.connections[0]?.state, "接続中");
  assert.equal(
    ok.connections[0]?.detail,
    "qwen3 · http://localhost:11434/v1 · 応答 0.12秒",
  );
  assert.match(ok.title, /。実行中 2$/);
  // 許可したクラウドでキーが無ければ、輪のマークと理由。
  const keyless = connectionStatus(
    { ...list[0], allowed: true } as AiConnection,
    tests,
  );
  assert.deepEqual([keyless.mark, keyless.state], ["off", "キーがありません"]);
  // 設定の誤りは、試した結果より先に通知する。
  const broken = connectionStatus(
    connection({ model: null, problem: "model がありません" }),
    new Map(),
  );
  assert.deepEqual([broken.mark, broken.state], ["off", "未設定"]);
  assert.match(broken.detail, /モデル未設定 · .* · model がありません/);
  // 一括切替中のタイトルと件数（D093）。
  const globalMode = aiStatus(list, tests, 0, "local", 2);
  assert.equal(globalMode.activeConnection, "local");
  assert.equal(globalMode.taskOverrideCount, 2);
  assert.match(globalMode.title, /^AIの接続（一括：local）：/);
});

test("試した結果の文：トークン数と、見積もりかどうかと、時間", () => {
  const result = {
    text: "はい",
    usage: { input_tokens: 23, output_tokens: 2, estimated: true },
    stop_reason: null,
    thinking_chars: 0,
    elapsed_ms: 1234,
  };
  assert.equal(
    usageText(result),
    "入力 23・出力 2 トークン（文字数からの見積もり） · 1.2秒",
  );
  assert.equal(
    usageText({ ...result, usage: { ...result.usage, estimated: false } }),
    "入力 23・出力 2 トークン · 1.2秒",
  );
});

test("設定が変わった後は、前の設定で試した結果を見せない", () => {
  const before = connection({});
  const tests = new Map<string, TestRecord>([
    [
      "local",
      { target: testTarget(before), state: { kind: "failed", message: "x" } },
    ],
  ]);
  assert.equal(currentTest(before, tests)?.kind, "failed");
  // project.toml か上書きで、モデルや URL が変わった。
  const otherModel = connection({ model: "gemma" });
  assert.equal(currentTest(otherModel, tests), undefined);
  assert.equal(connectionStatus(otherModel, tests).state, "まだ試していません");
  const otherUrl = connection({
    endpoint: "openai-compatible http://localhost:1234/v1",
  });
  assert.equal(currentTest(otherUrl, tests), undefined);
});

test("応答の文：空なら終わった理由を添える", () => {
  const result = {
    text: " はい\n",
    usage: { input_tokens: 1, output_tokens: 1, estimated: false },
    stop_reason: "stop",
    thinking_chars: 0,
    elapsed_ms: 1,
  };
  assert.equal(replyText(result), "応答「はい」");
  // 推論モデル（T4-2）：除いた思考内容と、思考で上限に達してもつながっていること。
  assert.equal(
    replyText({ ...result, thinking_chars: 1200 }),
    "応答「はい」（思考内容 1,200 字は除きました）",
  );
  assert.match(
    replyText({
      ...result,
      text: "",
      stop_reason: "length",
      thinking_chars: 80,
    }),
    /思考内容 80 字だけで、回答の前に上限（length）に達しました。つながっています/,
  );
  assert.equal(
    replyText({ ...result, text: "", stop_reason: "length" }),
    "応答（空。終わった理由：length）",
  );
  assert.equal(
    replyText({ ...result, text: "", stop_reason: null }),
    "応答（空）",
  );
});

test("コンテキスト長の上書きの欄（T4-1）：空は上書きなし、正の整数、桁区切りと全角", () => {
  assert.equal(parseContextTokens(""), null);
  assert.equal(parseContextTokens("  "), null);
  assert.equal(parseContextTokens("32768"), 32768);
  assert.equal(parseContextTokens("32,768"), 32768);
  assert.equal(parseContextTokens("３２７６８"), 32768);
  assert.equal(parseContextTokens("0"), "invalid");
  assert.equal(parseContextTokens("-1"), "invalid");
  assert.equal(parseContextTokens("8k"), "invalid");
  assert.equal(parseContextTokens("1.5"), "invalid");
});

test("出力トークンの上限の欄（T4-10）：読み方はコンテキスト長と同じ。コンテキスト長以上なら通知する", () => {
  assert.equal(parseOutputTokens(""), null);
  assert.equal(parseOutputTokens("16,384"), 16384);
  assert.equal(parseOutputTokens("0"), "invalid");
  assert.equal(outputTokensProblem(262144, 16384), null);
  assert.equal(outputTokensProblem(null, 16384), null);
  assert.equal(outputTokensProblem(8192, null), null);
  assert.equal(
    outputTokensProblem(8192, 8192),
    "出力トークンの上限（8,192）がコンテキスト長（8,192）以上です。文脈に使えるトークンが残らないので、タスクを実行できません",
  );
});

test("構造化出力の欄（T4-2）：project.toml のまま・使う・使わない", () => {
  assert.equal(structuredChoice(null), "project");
  assert.equal(structuredChoice(true), "on");
  assert.equal(structuredChoice(false), "off");
  for (const choice of ["project", "on", "off"] as const) {
    assert.equal(structuredChoice(structuredValue(choice)), choice);
  }
});

const EMPTY: OverrideDraft = {
  url: "",
  model: "",
  tokens: "",
  output: "",
  structured: "project",
  effort: "default",
};

test("上書きの欄を離れたときに保存するか（T4-12、Z1）：変わっていなければ保存しない", () => {
  assert.deepEqual(overrideSave(connection({}), EMPTY), { kind: "unchanged" });
  const overridden = connection({
    override_base_url: "http://127.0.0.1:1234/v1",
    override_context_tokens: 32768,
    override_structured_output: true,
  });
  assert.deepEqual(
    overrideSave(overridden, {
      ...EMPTY,
      url: "  http://127.0.0.1:1234/v1 ",
      tokens: "32,768",
      structured: "on",
    }),
    { kind: "unchanged" },
  );
});

test("上書きの欄を離れたときに保存するか：保存する値（空は上書きなし、前後の空白を除く）", () => {
  assert.deepEqual(
    overrideSave(connection({}), {
      url: " http://127.0.0.1:1234/v1 ",
      model: "qwen3-32b",
      tokens: "２６２１４４",
      output: "16384",
      structured: "off",
      effort: "high",
    }),
    {
      kind: "save",
      values: {
        provider: null,
        base_url: "http://127.0.0.1:1234/v1",
        model: "qwen3-32b",
        context_tokens: 262144,
        output_tokens: 16384,
        structured_output: false,
        effort: "high",
      },
    },
  );
  // 上書きをやめた欄（空にした）は null で保存する。
  assert.deepEqual(overrideSave(connection({ override_model: "old" }), EMPTY), {
    kind: "save",
    values: {
      provider: null,
      base_url: null,
      model: null,
      context_tokens: null,
      output_tokens: null,
      structured_output: null,
      effort: null,
    },
  });
});

test("上書きの欄を離れたときに保存するか：正しくない欄、出力トークンの上限がコンテキスト長以上なら保存しない", () => {
  assert.deepEqual(overrideSave(connection({}), { ...EMPTY, tokens: "abc" }), {
    kind: "invalid",
  });
  assert.deepEqual(overrideSave(connection({}), { ...EMPTY, output: "0" }), {
    kind: "invalid",
  });
  // 欄のコンテキスト長と比べる。
  assert.deepEqual(
    overrideSave(connection({}), { ...EMPTY, tokens: "8192", output: "8192" }),
    { kind: "invalid" },
  );
  // コンテキスト長の欄が空なら、project.toml の値と比べる。
  assert.deepEqual(
    overrideSave(connection({ project_context_tokens: 4096 }), {
      ...EMPTY,
      output: "8192",
    }),
    { kind: "invalid" },
  );
});

test("出力トークンの上限の通知：保存したときに効く値で比べ、どちらの欄も空なら比べない", () => {
  // どちらの欄も空なら、project.toml だけの食い違いでもほかの上書きを止めない。
  assert.equal(
    overrideOutputProblem(
      connection({ project_context_tokens: 4096, project_output_tokens: 8192 }),
      { tokens: "", output: "" },
    ),
    null,
  );
  // コンテキスト長の欄だけ書いたら、project.toml の出力トークンの上限と比べる。
  assert.notEqual(
    overrideOutputProblem(connection({ project_output_tokens: 8192 }), {
      tokens: "4096",
      output: "",
    }),
    null,
  );
  // 上書きしていなければ今のコンテキスト長と比べ、上書きしていれば比べない（欄を空にすると今の値は変わるため）。
  assert.notEqual(
    overrideOutputProblem(connection({ context_tokens: 8192 }), {
      tokens: "",
      output: "8192",
    }),
    null,
  );
  assert.equal(
    overrideOutputProblem(
      connection({ context_tokens: 8192, override_context_tokens: 8192 }),
      { tokens: "", output: "8192" },
    ),
    null,
  );
});

test("上書きの欄を離れたときに保存するか：最後に保存を依頼した値があれば、それと比べる", () => {
  const c = connection({});
  const draft: OverrideDraft = { ...EMPTY, model: "qwen3-32b" };
  const first = overrideSave(c, draft);
  assert.equal(first.kind, "save");
  const sent = first.kind === "save" ? first.values : null;
  // 接続先を取り直す前に同じ値で離れても、2回は書かない。
  assert.deepEqual(overrideSave(c, draft, sent), { kind: "unchanged" });
  // 取り直す前に前の値（空）へ打ち直したら、書く。
  assert.deepEqual(overrideSave(c, EMPTY, sent), {
    kind: "save",
    values: {
      provider: null,
      base_url: null,
      model: null,
      context_tokens: null,
      output_tokens: null,
      structured_output: null,
      effort: null,
    },
  });
});

test("モデルの一覧（T4-23・D093）：ローカル・クラウドとも有効で、無効化・キー不足・CLI経由は読まない", () => {
  assert.equal(canListModels(connection({})), true);
  assert.equal(canListModels(connection({ cloud: true })), true);
  assert.equal(
    canListModels(connection({ cloud: true, allowed: false })),
    false,
  );
  assert.equal(
    canListModels(
      connection({
        provider: "anthropic",
        cloud: true,
        needs_key: true,
        has_key: false,
      }),
    ),
    false,
  );
  assert.equal(
    canListModels(
      connection({
        provider: "anthropic",
        cloud: true,
        needs_key: true,
        has_key: true,
      }),
    ),
    true,
  );
  assert.equal(
    canListModels(
      connection({
        provider: "anthropic",
        cloud: true,
        via: "claude-code",
      }),
    ),
    false,
  );
  assert.equal(
    canListModels(
      connection({
        cloud: true,
        via: "codex",
        endpoint: "cli codex",
        base_url: null,
      }),
    ),
    false,
  );
  // AGY CLI は base_url なしでも `agy models` でモデル一覧を読める（無効化時は不可。D094）。
  assert.equal(
    canListModels(
      connection({
        cloud: true,
        via: "agy",
        endpoint: "cli agy",
        base_url: null,
      }),
    ),
    true,
  );
  assert.equal(
    canListModels(
      connection({
        cloud: true,
        allowed: false,
        via: "agy",
        endpoint: "cli agy",
        base_url: null,
      }),
    ),
    false,
  );
  const agyConn = connection({
    cloud: true,
    via: "agy",
    cli: "/opt/agy",
    endpoint: "cli agy",
    base_url: null,
  });
  assert.equal(modelListKey(agyConn), "agy:/opt/agy");
  const agyList = modelListOf({
    base_url: "agy:/opt/agy",
    names: ["gemini-4-hydrogen-low"],
    error: null,
  });
  assert.equal(currentModelList(agyConn, agyList), agyList);
  assert.equal(
    currentModelList({ ...agyConn, cli: "/other/agy" }, agyList),
    null,
  );
  assert.equal(
    modelListBusy(agyConn, { kind: "loading", base: "agy:/opt/agy" }),
    true,
  );
  assert.equal(canListModels(connection({ base_url: null })), false);

  // 一覧は、コアが依頼した URL のもの。
  const list = modelListOf({
    base_url: "http://localhost:11434/v1",
    names: ["gemma3:12b", "qwen3:8b"],
    error: null,
  });
  assert.deepEqual(list, {
    kind: "done",
    base: "http://localhost:11434/v1",
    names: ["gemma3:12b", "qwen3:8b"],
  });
  assert.equal(currentModelList(connection({}), list), list);
  assert.equal(
    currentModelList(
      connection({ base_url: "http://127.0.0.1:1234/v1" }),
      list,
    ),
    null,
  );
  assert.equal(currentModelList(connection({}), null), null);
  // 読込中は一致する接続先（URL / AGY CLI）だけに見せ、別 URL や別 via へ漏れ出さない。
  const loading = {
    kind: "loading",
    base: "http://localhost:11434/v1",
  } as const;
  assert.equal(currentModelList(connection({}), loading), loading);
  assert.equal(
    currentModelList(connection({ base_url: "http://other/v1" }), loading),
    null,
  );
  assert.equal(
    currentModelList(
      connection({ via: "codex", endpoint: "cli codex", cloud: true }),
      { kind: "loading", base: "agy:" },
    ),
    null,
  );
  assert.equal(modelListBusy(connection({}), loading), true);
  assert.equal(modelListBusy(connection({ base_url: "x" }), loading), false);
  assert.equal(modelListBusy(connection({}), list), false);
  const failed = {
    kind: "failed",
    base: "http://localhost:11434/v1",
    message: "m",
  } as const;
  assert.equal(currentModelList(connection({}), failed), failed);
  assert.equal(currentModelList(connection({ base_url: "x" }), failed), null);
  assert.deepEqual(
    modelListOf({
      base_url: "http://a/v1",
      names: null,
      error: "応答がありません",
    }),
    { kind: "failed", base: "http://a/v1", message: "応答がありません" },
  );

  assert.equal(modelListText(list), "この接続先に入っている 2 個から選べます");
  assert.match(
    modelListText({ kind: "done", base: "x", names: [] }),
    /^接続先にモデルがありません/,
  );
  assert.equal(
    modelListText({
      kind: "failed",
      base: "x",
      message: "応答がありません（タイムアウト）",
    }),
    "モデルの一覧を読めません：応答がありません（タイムアウト）",
  );
  assert.equal(
    modelListText({ kind: "loading", base: null }),
    "モデルの一覧を読んでいます",
  );
});

test("外部 CLI を確認した文（T4-26、D094）：Claude Code・Codex・AGY のログイン案内", () => {
  assert.equal(cliCheckText({ kind: "checking" }), "CLI を確認しています");
  const found = {
    kind: "found",
    path: "/usr/local/bin/claude",
    version: "2.1.0 (Claude Code)",
  } as const;
  assert.equal(
    cliCheckText({ ...found, logged_in: true }),
    "見つかりました：/usr/local/bin/claude（2.1.0 (Claude Code)）。ログイン済み",
  );
  assert.match(
    cliCheckText({ ...found, logged_in: false }, "claude-code"),
    /claude を起動してログイン/,
  );
  assert.match(
    cliCheckText({ ...found, logged_in: false }, "codex"),
    /codex login を実行してログイン/,
  );
  assert.match(
    cliCheckText({ ...found, logged_in: false }, "agy"),
    /agy login を実行してログイン/,
  );
  assert.match(
    cliCheckText({ ...found, logged_in: null }, "codex"),
    /「接続を試す」で確認します$/,
  );
  assert.equal(
    cliCheckText({ kind: "failed", message: "claude が見つかりません" }),
    "CLI を確認できません：claude が見つかりません",
  );
});

test("複数 CLI（Codex・AGY・Claude Code）の構造化出力・試す対象・ステータス表示（D094）", () => {
  assert.equal(
    canStructureOutput(
      connection({ via: "api", provider: "openai-compatible" }),
    ),
    true,
  );
  assert.equal(
    canStructureOutput(connection({ via: "api", provider: "anthropic" })),
    true,
  );
  assert.equal(canStructureOutput(connection({ via: "claude-code" })), false);
  assert.equal(
    canStructureOutput(connection({ via: "codex", provider: "anthropic" })),
    true,
  );
  assert.equal(
    canStructureOutput(connection({ via: "agy", provider: "anthropic" })),
    true,
  );
  // CLI パスが変わっただけでも、前の接続テスト結果とは別対象になる。
  assert.notEqual(
    testTarget(connection({ via: "codex", cli: "/a/codex" })),
    testTarget(connection({ via: "codex", cli: "/b/codex" })),
  );
  assert.notEqual(
    testTarget(connection({ via: "codex" })),
    testTarget(connection({ via: "agy" })),
  );
  // CLI 経由でモデル省略時は既定モデル名と CLI 種別を表示する（API の URL を出さない）。
  const codexStatus = connectionStatus(
    connection({
      name: "cloud",
      cloud: true,
      via: "codex",
      endpoint: "cli codex",
      model: null,
      base_url: "http://localhost:11434/v1",
    }),
    new Map(),
  );
  assert.equal(codexStatus.place, "クラウド");
  assert.match(codexStatus.detail, /Codex（既定） · Codex（CLI）/);
  assert.doesNotMatch(codexStatus.detail, /localhost/);

  // 回帰：Codex・AGY では project.toml の 8192 コンテキスト長を引き継がないため、出力上限 16384 が誤って拒否されない。
  const localAsCodex = connection({
    name: "local",
    in_project: true,
    provider: "openai-compatible",
    project_provider: "openai-compatible",
    via: "codex",
    endpoint: "cli codex",
    cloud: true,
    context_tokens: 200_000,
    project_context_tokens: 8192,
    project_output_tokens: 2048,
  });
  assert.equal(inheritsProjectBudget(localAsCodex), false);
  assert.equal(
    overrideOutputProblem(localAsCodex, {
      provider: "default",
      tokens: "",
      output: "16384",
    }),
    null,
  );
  assert.equal(
    overrideSave(localAsCodex, { ...EMPTY, output: "16384" }).kind,
    "save",
  );
  // 200,000 以上なら正しくエラーにする。
  assert.notEqual(
    overrideOutputProblem(localAsCodex, {
      provider: "default",
      tokens: "",
      output: "200000",
    }),
    null,
  );

  // 回帰：CLI 確認結果は (via, 正規化パス) で照合し、同じパスの再読込では消えず、パス変更や via 切替では隠す。
  const rec = {
    target: cliCheckTarget("codex", " /opt/codex "),
    state: {
      kind: "found",
      path: "/opt/codex",
      version: "0.180.0",
      logged_in: true,
    },
  } as const;
  assert.equal(currentCliCheck("codex", "/opt/codex", rec), rec.state);
  assert.equal(currentCliCheck("codex", "/other/codex", rec), null);
  assert.equal(currentCliCheck("agy", "/opt/codex", rec), null);
  assert.equal(currentCliCheck("api", "/opt/codex", rec), null);
});

test("思考量の欄（T4-28）：既定は送らない。変えたら保存する", () => {
  assert.equal(effortChoice(null), "default");
  assert.equal(effortValue("default"), null);
  assert.equal(effortValue("medium"), "medium");
  assert.equal(effortLabel(null), "既定（送らない）");
  assert.equal(effortLabel("high"), "高");
  assert.deepEqual(
    overrideSave(connection({ effort: "low" }), { ...EMPTY, effort: "low" }),
    {
      kind: "unchanged",
    },
  );
  const saved = overrideSave(connection({ effort: "low" }), EMPTY);
  assert.equal(saved.kind === "save" ? saved.values.effort : "x", null);
});

test("接続の種類の上書き（D093）：provider の変換・保存・試す対象の区別", () => {
  assert.equal(providerChoice(null), "default");
  assert.equal(providerChoice("anthropic"), "anthropic");
  assert.equal(providerValue("default"), null);
  assert.equal(providerValue("openai-compatible"), "openai-compatible");
  const changed = overrideSave(connection({}), {
    ...EMPTY,
    provider: "anthropic",
  });
  assert.equal(changed.kind, "save");
  if (changed.kind === "save") {
    assert.equal(changed.values.provider, "anthropic");
  }
  assert.deepEqual(
    overrideSave(connection({ override_provider: "anthropic" }), {
      ...EMPTY,
      provider: "anthropic",
    }),
    { kind: "unchanged" },
  );
  // provider や via が変わると、前のテスト結果は別対象になる。
  assert.notEqual(
    testTarget(connection({ provider: "openai-compatible" })),
    testTarget(connection({ provider: "anthropic" })),
  );
  assert.notEqual(
    testTarget(connection({ via: "api" })),
    testTarget(connection({ via: "claude-code" })),
  );
  // endpoint が解決できない壊れた URL・設定はモデル一覧を無効にし、表示も「設定に誤り」にする。
  assert.equal(
    canListModels(connection({ base_url: "ftp://bad", endpoint: null })),
    false,
  );
  assert.equal(
    connectionStatus(
      connection({
        base_url: "ftp://bad",
        endpoint: null,
        problem: "URL が不正",
      }),
      new Map(),
    ).place,
    "設定に誤り",
  );
  // provider 切替時は切り替え先プロバイダの既定コンテキスト長（anthropic=200000, openai=8192）で出力上限を検証する。
  const localConn = connection({
    name: "local",
    in_project: false,
    provider: "openai-compatible",
    project_provider: null,
    context_tokens: 8192,
  });
  assert.equal(
    overrideOutputProblem(localConn, {
      provider: "anthropic",
      tokens: "",
      output: "16384",
    }),
    null,
  );
  const switchedToAnthropic = overrideSave(localConn, {
    ...EMPTY,
    provider: "anthropic",
    output: "16384",
  });
  assert.equal(switchedToAnthropic.kind, "save");
  const cloudConn = connection({
    name: "cloud",
    in_project: false,
    provider: "anthropic",
    project_provider: null,
    context_tokens: 200000,
    cloud: true,
  });
  assert.notEqual(
    overrideOutputProblem(cloudConn, {
      provider: "openai-compatible",
      tokens: "",
      output: "10000",
    }),
    null,
  );
  assert.deepEqual(
    overrideSave(cloudConn, {
      ...EMPTY,
      provider: "openai-compatible",
      output: "10000",
    }),
    { kind: "invalid" },
  );
});

test("キャッシュヒット数・キャッシュ作成数の表示（T6-02、D102）", () => {
  const testResult = (
    input_tokens: number,
    output_tokens: number,
    cached_input_tokens = 0,
    cache_creation_input_tokens = 0,
  ) => ({
    text: "はい",
    thinking_chars: 0,
    stop_reason: "stop",
    usage: {
      input_tokens,
      output_tokens,
      cached_input_tokens,
      cache_creation_input_tokens,
      estimated: false,
    },
    elapsed_ms: 1200,
  });
  assert.equal(
    usageText(testResult(12400, 420, 9800, 0)),
    "入力 12400（キャッシュ 9800 / 79%）・出力 420 トークン · 1.2秒",
  );
  assert.equal(
    usageText(testResult(10000, 200, 0, 9800)),
    "入力 10000（キャッシュ作成 9800）・出力 200 トークン · 1.2秒",
  );
  // 読取と作成が同居するときは両方を併記する。
  assert.equal(
    usageText(testResult(1600, 40, 1000, 500)),
    "入力 1600（キャッシュ 1000 / 63%・作成 500）・出力 40 トークン · 1.2秒",
  );
  // input_tokens === 0 のときは 0 除算（NaN%）や作成表示を出さない。
  assert.equal(
    usageText(testResult(0, 10, 5, 100)),
    "入力 0・出力 10 トークン · 1.2秒",
  );
  // キャッシュが無いときは既存書式そのまま。
  assert.equal(
    usageText(testResult(120, 30, 0, 0)),
    "入力 120・出力 30 トークン · 1.2秒",
  );
});
