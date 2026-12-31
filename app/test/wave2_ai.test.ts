// Phase 6 Wave 2（T6-07〜T6-10、D104）フロントエンド純粋ロジックの単体テスト。

import assert from "node:assert/strict";
import test from "node:test";
import {
  batchCacheHitPercent,
  batchFindingKey,
  batchScopeLabel,
  buildBatchFindingImport,
  checkpointStats,
  classifyBatchTask,
  filterBatchFindings,
  isBatchTaskAllowedForScope,
} from "../src/ai/batch.ts";
import {
  canAdoptCompareSlot,
  compareNeedsCloudConfirm,
  compareSlotHasUnreadableFindings,
  defaultCompareSlots,
  isStandaloneCompareTask,
  toRunTargetOverride,
} from "../src/ai/compare.ts";
import {
  cacheHitPercent,
  describeHistoryReadoptPolicy,
  filterHistoryEntries,
  formatHistoryStats,
} from "../src/ai/history.ts";
import {
  autoCloudConfirmEntries,
  cloudDestinations,
  connectionOptions,
  formatTaskTargetValue,
  globalConnectionOptions,
  mergeManyFindings,
  parseTaskTargetValue,
  placeText,
  preparedFor,
} from "../src/ai/model.ts";
import type {
  AiBatchCheckpoint,
  AiCompareSlotPrepared,
  AiConnection,
  AiConnectionChoice,
  AiHistorySummary,
  AiPrepared,
  AiResolvedBatchFinding,
  AiRoleStatus,
  AiRunOutcome,
  AiTask,
  AiTaskInfo,
  FindingRecord,
  SceneSummary,
} from "../src/core/types.ts";
import { aiStatus } from "../src/preferences/connection.ts";

function makeTask(partial: Partial<AiTask> = {}): AiTask {
  return {
    id: "tone_check",
    path: "ai/tone_check.yaml",
    name: "口調チェック",
    level: "review",
    model: "local",
    context: [{ kind: "scene" }],
    output: "findings",
    scope: null,
    branch: null,
    checks: [],
    max_iterations: null,
    budget_tokens: null,
    prompt: "口調を点検してください",
    ...partial,
  };
}

function makeTaskInfo(
  taskPartial: Partial<AiTask> = {},
  infoPartial: Partial<AiTaskInfo> = {},
): AiTaskInfo {
  return {
    task: makeTask(taskPartial),
    connection: {
      name: "cloud",
      model: "claude-sonnet",
      destination: "https://api.anthropic.com/v1\tclaude-sonnet\tapi",
      execution_signature: "sig-low",
      effort: "low",
      cloud: true,
      allowed: true,
      confirm_before_send: true,
      context_tokens: 200_000,
      output_tokens: 8192,
    },
    connection_problem: null,
    source: "role",
    default_role: "precise",
    effective_role: "precise",
    role_override: null,
    override: null,
    unsupported: null,
    ...infoPartial,
  };
}

function makeRoleStatus(partial: Partial<AiRoleStatus> = {}): AiRoleStatus {
  return {
    role: "precise",
    label: "精密",
    connection: "cloud",
    model: "claude-sonnet",
    expected_via: "api",
    expected_provider: "anthropic",
    effort: "high",
    context_tokens: null,
    output_tokens: null,
    effective_model: "claude-sonnet",
    effective_effort: "high",
    effective_context_tokens: 200_000,
    effective_output_tokens: 8192,
    cloud: true,
    allowed: true,
    via: "api",
    destination: "https://api.anthropic.com/v1\tclaude-sonnet\tapi",
    execution_signature: "sig-high",
    has_key: true,
    needs_key: true,
    problem: null,
    task_names: ["口調チェック"],
    local_task_names: ["口調チェック"],
    ...partial,
  };
}

function makeScene(partial: Partial<SceneSummary> = {}): SceneSummary {
  return {
    id: "s010",
    title: "放課後",
    file: "story/ch01.scn",
    span: [0, 100],
    meta: {
      route: "tsumugi",
      status: null,
      summary: null,
      tags: [],
      extra: {},
    },
    is_stub: false,
    chars: 120,
    choices: 0,
    ...partial,
  };
}

test("T6-07: role target parsing, labels, options, and execution_signature invalidation", () => {
  assert.deepEqual(parseTaskTargetValue(""), { connection: null, role: null });
  assert.deepEqual(parseTaskTargetValue("role:fast"), {
    connection: null,
    role: "fast",
  });
  assert.deepEqual(parseTaskTargetValue("role:precise"), {
    connection: null,
    role: "precise",
  });
  assert.deepEqual(parseTaskTargetValue("local"), {
    connection: "local",
    role: null,
  });

  const infoRole = makeTaskInfo(
    {},
    { source: "role", effective_role: "precise" },
  );
  assert.equal(formatTaskTargetValue(infoRole), "");
  assert.equal(placeText(infoRole), "クラウド · 精密");

  const infoRoleOverride = makeTaskInfo(
    {},
    { source: "role", effective_role: "fast", role_override: "fast" },
  );
  assert.equal(formatTaskTargetValue(infoRoleOverride), "role:fast");
  assert.equal(placeText(infoRoleOverride), "クラウド · 個別(高速)");

  // バックエンドが source: "machine" + role_override を返した場合も個別役割バッジを表示する。
  const infoMachineRoleOverride = makeTaskInfo(
    {},
    { source: "machine", effective_role: "fast", role_override: "fast" },
  );
  assert.equal(placeText(infoMachineRoleOverride), "クラウド · 個別(高速)");

  // cloudDestinations は execution_signature を優先して返す（summarize 等のトークン照合用）。
  assert.deepEqual(cloudDestinations([infoRole]), ["sig-low"]);

  const choices: AiConnectionChoice[] = [
    { name: "local", cloud: false, ready: true },
    { name: "cloud", cloud: true, ready: true },
  ];
  assert.match(
    globalConnectionOptions(choices, null, true)[0]?.label ?? "",
    /役割プロファイル/,
  );
  assert.doesNotMatch(
    globalConnectionOptions(choices, null, false)[0]?.label ?? "",
    /役割プロファイル/,
  );

  const roles = [
    makeRoleStatus({
      role: "fast",
      label: "高速",
      connection: "local",
      effective_model: "qwen3",
    }),
    makeRoleStatus({
      role: "precise",
      label: "精密",
      connection: "cloud",
      effective_model: "claude-sonnet",
    }),
  ];
  const opts = connectionOptions(infoRole, choices, null, roles);
  assert.match(opts[0]?.label ?? "", /役割のまま（精密：cloud）/);
  assert.ok(opts.some((o) => o.value === "role:fast"));
  assert.ok(opts.some((o) => o.value === "role:precise"));

  // execution_signature 変化（思考量だけ変更）で事前確認が無効化される。
  const prepared: AiPrepared = {
    digest: "d1",
    role: "precise",
    assembled: {
      task: "tone_check",
      scene: "s010",
      context_tokens: 200_000,
      output_tokens: 8192,
      limit: 191_808,
      sections: [],
      trimmed: [],
      notes: [],
      system: "s",
      user: "u",
      tokens: 100,
      problem: null,
    },
    connection: {
      name: "cloud",
      model: "claude-sonnet",
      destination: "https://api.anthropic.com/v1\tclaude-sonnet\tapi",
      execution_signature: "sig-low",
      cloud: true,
      allowed: true,
      structured: true,
      effort: "low",
    },
  };
  assert.equal(
    preparedFor(
      prepared,
      "tone_check",
      "s010",
      prepared.connection.destination,
      "sig-low",
    ),
    true,
  );
  assert.equal(
    preparedFor(
      prepared,
      "tone_check",
      "s010",
      prepared.connection.destination,
      "sig-high",
    ),
    false,
  );

  // autoCloudConfirmEntries は execution_signature を優先して含める。
  assert.deepEqual(autoCloudConfirmEntries([infoRole]), [
    "tone_check\tsig-low",
  ]);

  const fakeConn: AiConnection = {
    name: "local",
    in_project: false,
    provider: "openai-compatible",
    project_provider: null,
    override_provider: null,
    base_url: "http://localhost:11434/v1",
    model: "qwen3",
    project_base_url: null,
    project_model: null,
    override_base_url: null,
    override_model: null,
    cloud: false,
    endpoint: "http://localhost:11434/v1",
    destination: "http://localhost:11434/v1\tqwen3\tapi",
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
    structured_output: true,
    project_structured_output: null,
    override_structured_output: null,
    effort: null,
    problem: null,
    url_hint: null,
    is_default: true,
    test_preview: null,
  };
  const statusWithRoles = aiStatus([fakeConn], new Map(), 2, null, 1, true);
  assert.equal(statusWithRoles.hasActiveRoles, true);
  assert.match(statusWithRoles.title, /役割プロファイル有効/);
  assert.match(statusWithRoles.title, /実行中 2/);
});

test("T6-08: history stats, cache hit zero-division safety, filtering, and re-adopt policy", () => {
  assert.equal(cacheHitPercent(0, 0), null);
  assert.equal(cacheHitPercent(1000, 0), null);
  assert.equal(cacheHitPercent(1000, 750), 75);
  assert.equal(cacheHitPercent(100, 999), 100);

  const statsText = formatHistoryStats({
    total_runs: 4,
    input_tokens: 2000,
    output_tokens: 500,
    cached_input_tokens: 1500,
    cache_creation_input_tokens: 200,
  });
  assert.match(statsText, /全 4 回/);
  assert.match(statsText, /75%/);

  const items: AiHistorySummary[] = [
    {
      id: "h1",
      at: "2026-12-30T01:00:00Z",
      group_id: null,
      task_id: "tone_check",
      task_name: "口調チェック",
      task_level: "review",
      task_output: "findings",
      target: { kind: "scene", scene: "s010", file: "story/ch01.scn" },
      target_label: "s010",
      connection: "cloud",
      model: "claude-sonnet",
      role: "precise",
      via: "api",
      effort: "high",
      kind: "normal",
      status: "指摘 2件",
      usage: { input_tokens: 1000, output_tokens: 100, estimated: false },
      elapsed_ms: 1200,
      repaired: false,
      error: null,
      has_payload: true,
      payload_omitted: false,
    },
    {
      id: "h2",
      at: "2026-12-30T02:00:00Z",
      group_id: "cmp-1",
      task_id: "scene_summary",
      task_name: "シーン要約",
      task_level: "review",
      task_output: "summary",
      target: { kind: "scene", scene: "s011", file: "story/ch01.scn" },
      target_label: "s011",
      connection: "local",
      model: "qwen3",
      role: "fast",
      via: "api",
      effort: null,
      kind: "compare",
      status: "要約を作りました",
      usage: { input_tokens: 500, output_tokens: 50, estimated: false },
      elapsed_ms: 400,
      repaired: false,
      error: null,
      has_payload: true,
      payload_omitted: false,
    },
  ];
  assert.equal(
    filterHistoryEntries(items, { kind: "compare", task: "all", query: "" })
      .length,
    1,
  );
  assert.equal(
    filterHistoryEntries(items, { kind: "all", task: "all", query: "sonnet" })
      .length,
    1,
  );

  const scenes = [
    makeScene({ id: "s010", is_stub: false }),
    makeScene({ id: "s020", is_stub: true }),
  ];
  assert.equal(
    describeHistoryReadoptPolicy(
      { kind: "diff", scope: { kind: "selection" }, proposals: [] },
      scenes,
      "s010",
    ).canDirectAdopt,
    false,
  );
  assert.equal(
    describeHistoryReadoptPolicy(
      {
        kind: "diff",
        scope: { kind: "line_ids" },
        proposals: [
          {
            line: "selection",
            before: "元",
            after: "案",
            reason: null,
          },
        ],
      },
      scenes,
      "s010",
    ).canDirectAdopt,
    false,
  );
  assert.equal(
    describeHistoryReadoptPolicy(
      { kind: "diff", scope: { kind: "line_ids" }, proposals: [] },
      scenes,
      "s010",
    ).canDirectAdopt,
    true,
  );
  assert.equal(
    describeHistoryReadoptPolicy(
      { kind: "draft", lines: ["a"] },
      scenes,
      "s020",
    ).canDirectAdopt,
    true,
  );
  assert.equal(
    describeHistoryReadoptPolicy(
      { kind: "draft", lines: ["a"] },
      scenes,
      "s010",
    ).canDirectAdopt,
    false,
  );
});

test("T6-09: compare eligibility, default slots, target conversion, and exclusive adoption", () => {
  assert.equal(isStandaloneCompareTask(makeTask({ id: "tone_check" })), true);
  assert.equal(
    isStandaloneCompareTask(makeTask({ id: "auto_draft", level: "auto" })),
    false,
  );
  assert.equal(
    isStandaloneCompareTask(
      makeTask({ id: "finding_fix_scene", output: "diff" }),
    ),
    false,
  );
  assert.equal(
    isStandaloneCompareTask(
      makeTask({ id: "rephrase", output: "diff", scope: "selection" }),
    ),
    false,
  );
  assert.equal(
    isStandaloneCompareTask(
      makeTask({
        id: "character_overhaul",
        output: "field_candidates",
        context: [{ kind: "target_entry" }],
      }),
    ),
    false,
  );

  const slots = defaultCompareSlots(
    [
      makeRoleStatus({ role: "fast", connection: "local" }),
      makeRoleStatus({ role: "precise", connection: "cloud" }),
    ],
    [
      { name: "local", cloud: false, ready: true },
      { name: "cloud", cloud: true, ready: true },
    ],
  );
  assert.equal(slots.length, 2);
  assert.equal(slots[0]?.kind, "role");
  assert.equal(slots[1]?.kind, "role");

  assert.deepEqual(
    toRunTargetOverride({
      id: "s1",
      kind: "connection",
      connection: "cloud",
      model: "  ",
      effort: "off",
    }),
    {
      kind: "connection",
      connection: "cloud",
      model: null,
      effort: "off",
    },
  );

  // モデル上書き時は接続先の via / provider を expected_via / expected_provider として付与する。
  assert.deepEqual(
    toRunTargetOverride(
      {
        id: "s2",
        kind: "connection",
        connection: "cloud",
        model: "claude-opus-4-6",
        effort: "high",
      },
      [
        {
          name: "cloud",
          cloud: true,
          ready: true,
          via: "api",
          provider: "anthropic",
        },
      ],
    ),
    {
      kind: "connection",
      connection: "cloud",
      model: "claude-opus-4-6",
      expected_via: "api",
      expected_provider: "anthropic",
      effort: "high",
    },
  );
  assert.deepEqual(
    toRunTargetOverride(
      {
        id: "s3",
        kind: "connection",
        connection: "codex-conn",
        model: "gpt-5.4",
        effort: "medium",
      },
      [
        {
          name: "codex-conn",
          cloud: true,
          ready: true,
          via: "codex",
          provider: null,
        },
      ],
    ),
    {
      kind: "connection",
      connection: "codex-conn",
      model: "gpt-5.4",
      expected_via: "codex",
      expected_provider: null,
      effort: "medium",
    },
  );

  // 排他採用状態マシン（allowSameSlotRepeat は同一採用済みスロットのみ追加採用可・他スロットはロック維持）
  assert.equal(canAdoptCompareSlot({ status: "idle" }, 0, "done"), true);
  assert.equal(canAdoptCompareSlot({ status: "idle" }, 0, "running"), false);
  assert.equal(
    canAdoptCompareSlot({ status: "adopting", slotIndex: 0 }, 1, "done"),
    false,
  );
  assert.equal(
    canAdoptCompareSlot(
      { status: "adopted", slotIndex: 0, label: "採用", undo: null },
      1,
      "done",
    ),
    false,
  );
  assert.equal(
    canAdoptCompareSlot(
      { status: "adopted", slotIndex: 0, label: "採用", undo: null },
      0,
      "done",
      true,
    ),
    true,
  );
  assert.equal(
    canAdoptCompareSlot(
      { status: "adopted", slotIndex: 0, label: "採用", undo: null },
      1,
      "done",
      true,
    ),
    false,
  );

  // 読取不能な指摘応答（findings 0 件かつ unread あり）を検知して誤反映を防ぐ。
  const unreadableOutcome: AiRunOutcome = {
    task: "tone_check",
    scene: "s010",
    connection: "local",
    model: "qwen3",
    findings: [],
    summary: null,
    proposals: [],
    draft: [],
    branches: [],
    skeleton: [],
    ideas: [],
    idea_candidates: [],
    concept: null,
    entries: null,
    plot: null,
    plot_candidates: [],
    field_candidates: [],
    entry_questions: [],
    dialogue: null,
    impact_findings: [],
    continuation_candidates: [],
    unread: ["JSON パース失敗"],
    text: "broken output",
    completion: {
      usage: { input_tokens: 10, output_tokens: 5, estimated: false },
      stop_reason: "stop",
    },
    summary_problem: null,
  };
  assert.equal(
    compareSlotHasUnreadableFindings(unreadableOutcome, "findings"),
    true,
  );
  assert.equal(
    compareSlotHasUnreadableFindings(
      { ...unreadableOutcome, unread: [] },
      "findings",
    ),
    false,
  );

  const prepSlots: AiCompareSlotPrepared[] = [
    {
      slot_index: 0,
      target: { kind: "role", role: "fast" },
      ready: true,
      error: null,
      digest: "d0",
      assembled: null,
      role: "fast",
      connection: {
        name: "local",
        model: "qwen3",
        destination: "d0",
        execution_signature: "s0",
        cloud: false,
        allowed: true,
        confirm_before_send: false,
        structured: true,
        effort: null,
        context_tokens: 8192,
        output_tokens: 2048,
      },
    },
    {
      slot_index: 1,
      target: { kind: "role", role: "precise" },
      ready: true,
      error: null,
      digest: "d1",
      assembled: null,
      role: "precise",
      connection: {
        name: "cloud",
        model: "claude-sonnet",
        destination: "d1",
        execution_signature: "s1",
        cloud: true,
        allowed: true,
        confirm_before_send: true,
        structured: true,
        effort: "high",
        context_tokens: 200_000,
        output_tokens: 8192,
      },
    },
  ];
  assert.equal(compareNeedsCloudConfirm(prepSlots), true);
  assert.equal(compareNeedsCloudConfirm(prepSlots.slice(0, 1)), false);
});

test("T6-10: batch task eligibility, scope gating, cache hit rate, and clean-scene finding replacement", () => {
  const tone = makeTask({
    id: "tone_check",
    output: "findings",
    context: [{ kind: "scene" }],
  });
  const sum = makeTask({
    id: "scene_summary",
    output: "summary",
    context: [{ kind: "scene" }],
  });
  const thin = makeTask({
    id: "thin_branches",
    output: "findings",
    context: [{ kind: "all_summaries" }],
  });
  const draft = makeTask({
    id: "draft_stub",
    output: "draft",
    context: [{ kind: "scene" }],
  });

  assert.equal(classifyBatchTask(tone), "scene_batch");
  assert.equal(classifyBatchTask(sum), "scene_batch");
  assert.equal(classifyBatchTask(thin), "project_batch");
  assert.equal(classifyBatchTask(draft), "not_eligible");
  // concept_questions / plot_review および scene 要求付き thin_branches はバッチ対象外（Rust と完全一致）。
  assert.equal(
    classifyBatchTask(
      makeTask({
        id: "concept_questions",
        output: "findings",
        context: [{ kind: "concept" }],
      }),
    ),
    "not_eligible",
  );
  assert.equal(
    classifyBatchTask(
      makeTask({
        id: "plot_review",
        output: "findings",
        context: [{ kind: "all_summaries" }],
      }),
    ),
    "not_eligible",
  );
  assert.equal(
    classifyBatchTask(
      makeTask({
        id: "thin_branches",
        output: "findings",
        context: [{ kind: "scene" }],
      }),
    ),
    "not_eligible",
  );

  assert.equal(
    isBatchTaskAllowedForScope(thin, {
      kind: "chapter",
      file: "story/ch01.scn",
    }),
    false,
  );
  assert.equal(
    isBatchTaskAllowedForScope(thin, { kind: "route", route: "tsumugi" }),
    false,
  );
  assert.equal(isBatchTaskAllowedForScope(thin, { kind: "project" }), true);
  assert.equal(
    isBatchTaskAllowedForScope(tone, { kind: "route", route: null }),
    true,
  );
  assert.equal(
    batchScopeLabel({ kind: "route", route: null }),
    "共通ルート（route 未指定）",
  );

  assert.equal(
    batchCacheHitPercent({
      input_tokens: 0,
      output_tokens: 0,
      estimated: false,
    }),
    null,
  );
  assert.equal(
    batchCacheHitPercent({
      input_tokens: 4000,
      output_tokens: 200,
      cached_input_tokens: 3200,
      estimated: false,
    }),
    80,
  );

  // 問題解消（0件）シーン s010 の古いエディタ指摘を確実に消去し、新規指摘 s011 を追加できる。
  const cp: AiBatchCheckpoint = {
    schema_version: 1,
    batch_id: "b1",
    started_at: "2026-12-30T01:00:00Z",
    updated_at: "2026-12-30T01:01:00Z",
    scope: { kind: "chapter", file: "story/ch01.scn" },
    task_ids: ["tone_check"],
    options: { skip_stubs: true, skip_fresh_summaries: true },
    totals: { input_tokens: 2000, output_tokens: 200, estimated: false },
    items: {
      "tone_check\ts010": {
        key: "tone_check\ts010",
        task_id: "tone_check",
        task_name: "口調チェック",
        task_output: "findings",
        scene_id: "s010",
        file: "story/ch01.scn",
        scene_title: "放課後",
        input_digest: "d10",
        execution_signature: "sig",
        connection: "local",
        model: "qwen3",
        fixed_prefix: true,
        status: { kind: "done" },
        findings: [],
        summary_updated: false,
        usage: { input_tokens: 1000, output_tokens: 100, estimated: false },
        repaired: false,
      },
      "tone_check\ts011": {
        key: "tone_check\ts011",
        task_id: "tone_check",
        task_name: "口調チェック",
        task_output: "findings",
        scene_id: "s011",
        file: "story/ch01.scn",
        scene_title: "帰り道",
        input_digest: "d11",
        execution_signature: "sig",
        connection: "local",
        model: "qwen3",
        fixed_prefix: true,
        status: { kind: "done" },
        findings: [],
        summary_updated: false,
        usage: { input_tokens: 1000, output_tokens: 100, estimated: false },
        repaired: false,
      },
    },
  };
  assert.deepEqual(checkpointStats(cp), { done: 2, skipped: 0, failed: 0 });

  const resolvedItems: AiResolvedBatchFinding[] = [
    {
      key: "tone_check\ts011",
      task_id: "tone_check",
      task_name: "口調チェック",
      scene_id: "s011",
      scene_title: "帰り道",
      model: "qwen3",
      connection: "local",
      resolved: {
        finding: {
          line: "L99",
          scene: "s011",
          severity: "warning",
          message: "一人称ぶれ",
          file: "story/ch01.scn",
          span: [10, 30],
          unresolved: false,
        },
        stale: false,
        stale_reason: null,
      },
    },
  ];
  assert.equal(
    filterBatchFindings(
      resolvedItems,
      { severity: "all", taskId: "all", chapter: "all", hideStale: true },
      new Set(),
    ).length,
    1,
  );

  const imported = buildBatchFindingImport(cp, resolvedItems, new Set());
  const existingEditorFindings: FindingRecord[] = [
    {
      id: "old-s010",
      run: 1,
      task: "tone_check",
      taskName: "口調チェック",
      target: "s010",
      source: "local · qwen3",
      finding: {
        line: "L01",
        scene: "s010",
        severity: "warning",
        message: "修正済みの古い指摘",
        file: "story/ch01.scn",
        span: [0, 10],
        unresolved: false,
      },
    },
  ];
  const merged = mergeManyFindings(
    existingEditorFindings,
    imported.records,
    imported.replaceKeys,
  );
  assert.equal(merged.length, 1);
  assert.equal(merged[0]?.target, "s011");

  // batchFindingKey は配列位置に依存しない内容ベースキーで、並びが変わっても同一指摘を指す。
  const keyA = batchFindingKey(resolvedItems[0] as AiResolvedBatchFinding);
  const keyB = batchFindingKey({
    ...(resolvedItems[0] as AiResolvedBatchFinding),
  });
  assert.equal(keyA, keyB);
});
