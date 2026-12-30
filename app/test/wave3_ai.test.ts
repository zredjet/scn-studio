// Phase 6 Wave 3（T6-11 AI 多言語翻訳・T6-12 AI 収録演技メモ、D105）フロントエンド純粋ロジックの単体テスト。

import assert from "node:assert/strict";
import test from "node:test";
import { buildAiWindowContext } from "../src/ai/aiWindowSync.ts";
import { classifyBatchTask } from "../src/ai/batch.ts";
import { isStandaloneCompareTask } from "../src/ai/compare.ts";
import { describeHistoryReadoptPolicy } from "../src/ai/history.ts";
import { historyStatus, preparedFor } from "../src/ai/model.ts";
import {
  buildActingNotesRequestJson,
  buildCommentAdoptItems,
  buildTranslateRequestJson,
  buildTranslationAdoptItems,
  defaultLangLabel,
  defaultSelectedActingNoteLines,
  defaultSelectedTranslationLines,
  extractRefineTargetLineId,
  formatBatchKindRunningMessage,
  groupTranslateBatchProposals,
  isSafeAutoAdoptTranslation,
  isValidLangCode,
  mergeRefinedActingNotes,
  mergeRefinedTranslations,
  parseActingNotesRequestJson,
  parseTranslateRequestJson,
  sanitizeDestinationLabel,
  translateBatchScopeLabel,
  translateBatchStats,
  translationOriginLabel,
  validateTranslationDraft,
} from "../src/ai/production.ts";
import {
  actingNotesRefineOptions,
  translationsRefineOptions,
} from "../src/ai/refineFormat.ts";
import { workbenchKind } from "../src/ai/workbench.ts";
import type {
  ActingNoteProposalItem,
  AiPrepared,
  AiTask,
  LiveActingNoteCheck,
  LiveTranslationCheck,
  TranslateBatchCheckpoint,
  TranslationProposalItem,
} from "../src/core/types.ts";

function makeTask(partial: Partial<AiTask> = {}): AiTask {
  return {
    id: "translate_scene",
    path: "ai/translate_scene.yaml",
    name: "多言語翻訳",
    level: "propose",
    model: "cloud",
    context: [{ kind: "scene" }],
    output: "translations",
    scope: null,
    branch: null,
    checks: [],
    max_iterations: null,
    budget_tokens: null,
    prompt: "翻訳してください",
    ...partial,
  };
}

function makeTranslationItem(
  partial: Partial<TranslationProposalItem> = {},
): TranslationProposalItem {
  return {
    line: "L001",
    line_kind: "say",
    speaker: "つむぎ",
    source_text: "こんにちは。",
    source_hash: "sha256:aaa",
    text: "Hello.",
    note: null,
    baseline_text: null,
    baseline_state: "untranslated",
    baseline_origin: null,
    protected_existing: false,
    warnings: [],
    ...partial,
  };
}

function makeActingNoteItem(
  partial: Partial<ActingNoteProposalItem> = {},
): ActingNoteProposalItem {
  return {
    line: "L001",
    line_kind: "say",
    speaker: "つむぎ",
    source_text: "……待ってたよ。",
    source_hash: "sha256:bbb",
    emotion: "ほっとした笑顔",
    tempo: "一拍置いてゆっくり",
    note: "安堵を隠さず少し息を混ぜる",
    formatted:
      "感情：ほっとした笑顔 / テンポ：一拍置いてゆっくり / 安堵を隠さず少し息を混ぜる",
    existing_text: null,
    existing_kind: null,
    existing_origin: null,
    ...partial,
  };
}

test("T6-11: language code validation and default labels", () => {
  assert.equal(isValidLangCode("en"), true);
  assert.equal(isValidLangCode("zh-CN"), true);
  assert.equal(isValidLangCode("pt_BR"), true);
  assert.equal(isValidLangCode("  ja  "), true);
  assert.equal(isValidLangCode(""), false);
  assert.equal(isValidLangCode("../en"), false);
  assert.equal(isValidLangCode("-en"), false);
  assert.equal(isValidLangCode("a/b"), false);
  assert.equal(isValidLangCode("CON"), false);
  assert.equal(isValidLangCode("nul"), false);
  assert.equal(isValidLangCode("com1"), false);
  assert.equal(isValidLangCode("lpt9"), false);
  assert.equal(isValidLangCode("a".repeat(33)), false);

  assert.equal(defaultLangLabel("en"), "English");
  assert.equal(defaultLangLabel("zh-cn"), "簡体字中国語");
  assert.equal(defaultLangLabel("vi"), null);
});

test("T6-11 & T6-12: request JSON build/parse round-trip and malformed handling", () => {
  const trRaw = buildTranslateRequestJson({
    lang: "  en ",
    langLabel: " English ",
    mode: "include_unmeasured",
    lineIds: ["L001", "L002"],
    instructions: "  自然な会話調で  ",
  });
  const trParsed = parseTranslateRequestJson(trRaw);
  assert.deepEqual(trParsed, {
    kind: "translate_scene",
    lang: "en",
    lang_label: "English",
    mode: "include_unmeasured",
    line_ids: ["L001", "L002"],
    instructions: "自然な会話調で",
  });
  assert.equal(parseTranslateRequestJson("not-json"), null);
  assert.equal(
    parseTranslateRequestJson(JSON.stringify({ kind: "acting_notes" })),
    null,
  );
  assert.equal(
    parseTranslateRequestJson(
      JSON.stringify({ kind: "translate_scene", lang: "  " }),
    ),
    null,
  );

  const anRaw = buildActingNotesRequestJson({
    scope: "dialogue_and_narration",
    onlyUncommented: false,
    speakers: ["つむぎ", "ハル"],
    direction: " 落ち着いたトーン ",
  });
  const anParsed = parseActingNotesRequestJson(anRaw);
  assert.deepEqual(anParsed, {
    kind: "acting_notes",
    scope: "dialogue_and_narration",
    only_uncommented: false,
    speakers: ["つむぎ", "ハル"],
    direction: "落ち着いたトーン",
    line_ids: null,
  });
  assert.equal(parseActingNotesRequestJson(trRaw), null);
});

test("T6-11: translation protection rules, safe-only adoption, live check gating, and immutable baselines", () => {
  const untranslated = makeTranslationItem({ line: "L1" });
  const staleAi = makeTranslationItem({
    line: "L2",
    baseline_text: "Old AI",
    baseline_state: "stale",
    baseline_origin: "ai",
    protected_existing: false,
  });
  const staleHuman = makeTranslationItem({
    line: "L3",
    baseline_text: "Human translation",
    baseline_state: "stale",
    baseline_origin: "human",
    protected_existing: true,
  });
  const staleAiEdited = makeTranslationItem({
    line: "L4",
    baseline_text: "Edited AI translation",
    baseline_state: "stale",
    baseline_origin: "ai-edited",
    protected_existing: true,
  });
  const unmeasured = makeTranslationItem({
    line: "L5",
    baseline_text: "Legacy translation",
    baseline_state: "unmeasured",
    baseline_origin: null,
    protected_existing: true,
  });
  const fresh = makeTranslationItem({
    line: "L6",
    baseline_text: "Fresh AI",
    baseline_state: "fresh",
    baseline_origin: "ai",
    protected_existing: true,
  });
  const withWarning = makeTranslationItem({
    line: "L7",
    warnings: ["変数 {name} が訳文に見当たりません"],
  });

  const all = [
    untranslated,
    staleAi,
    staleHuman,
    staleAiEdited,
    unmeasured,
    fresh,
    withWarning,
  ];

  // 既定の安全選択は未訳と AI 旧訳のみ（警告・人間訳・ai-edited・未計測・最新訳はすべて除外）。
  assert.equal(isSafeAutoAdoptTranslation(untranslated), true);
  assert.equal(isSafeAutoAdoptTranslation(staleAi), true);
  assert.equal(isSafeAutoAdoptTranslation(staleHuman), false);
  assert.equal(isSafeAutoAdoptTranslation(staleAiEdited), false);
  assert.equal(isSafeAutoAdoptTranslation(unmeasured), false);
  assert.equal(isSafeAutoAdoptTranslation(fresh), false);
  assert.equal(isSafeAutoAdoptTranslation(withWarning), false);
  assert.deepEqual([...defaultSelectedTranslationLines(all)].sort(), [
    "L1",
    "L2",
  ]);

  // safeOnly: true は明示選択・上書き許可があっても保護行・警告行を一切含めない。
  const safeBuilt = buildTranslationAdoptItems({
    items: all,
    selectedLines: new Set(["L1", "L2", "L3", "L4", "L7"]),
    allowReplaceLines: new Set(["L3", "L4"]),
    safeOnly: true,
  });
  assert.deepEqual(
    safeBuilt.map((x) => x.line_id),
    ["L1", "L2"],
  );
  assert.equal(safeBuilt[0]?.allow_replace_protected, false);

  // 保護行は明示 allowReplaceLines が無いと採用リストに入らず、あれば明示許可付きで採用対象になる。
  const explicitBuilt = buildTranslationAdoptItems({
    items: all,
    selectedLines: new Set(["L1", "L3", "L4", "L7"]),
    editedTexts: new Map([
      ["L1", "  Hi there!  "],
      ["L3", "Updated human"],
    ]),
    allowReplaceLines: new Set(["L3"]),
  });
  assert.deepEqual(
    explicitBuilt.map((x) => ({
      id: x.line_id,
      text: x.text,
      hash: x.expected_source_hash,
      cur: x.expected_current_text,
      allow: x.allow_replace_protected,
    })),
    [
      {
        id: "L1",
        text: "Hi there!",
        hash: "sha256:aaa",
        cur: null,
        allow: false,
      },
      {
        id: "L3",
        text: "Updated human",
        hash: "sha256:aaa",
        cur: "Human translation",
        allow: true,
      },
      {
        id: "L7",
        text: "Hello.",
        hash: "sha256:aaa",
        cur: null,
        allow: false,
      },
    ],
  );

  // ライブ照合で不適合（原文変更）になった行や、後から人手訳が入って保護化された行は防御される。
  const liveChecks: Record<string, LiveTranslationCheck> = {
    L1: {
      line: "L1",
      source_changed: true,
      concurrent_edit: false,
      adoptable: false,
      reason: "原文が変更されました",
      live_state: "stale",
      live_origin: null,
      live_text: null,
      protected_existing: false,
    },
    L2: {
      line: "L2",
      source_changed: false,
      concurrent_edit: true,
      adoptable: true,
      reason: null,
      live_state: "fresh",
      live_origin: "human",
      live_text: "Concurrent human edit",
      protected_existing: true,
    },
  };
  assert.deepEqual(
    [...defaultSelectedTranslationLines([untranslated, staleAi], liveChecks)],
    [],
  );
  const liveBlocked = buildTranslationAdoptItems({
    items: [untranslated, staleAi],
    selectedLines: new Set(["L1", "L2"]),
    liveChecks,
  });
  assert.equal(liveBlocked.length, 0);

  // 不変ベースライン維持：liveCheck があっても expected_current_text は提案時の baseline_text のまま送る。
  const liveOverridden = buildTranslationAdoptItems({
    items: [staleAi],
    selectedLines: new Set(["L2"]),
    allowReplaceLines: new Set(["L2"]),
    liveChecks,
  });
  assert.equal(liveOverridden.length, 1);
  assert.equal(liveOverridden[0]?.expected_current_text, "Old AI");
  assert.equal(liveOverridden[0]?.expected_source_hash, "sha256:aaa");
  assert.equal(liveOverridden[0]?.allow_replace_protected, true);
});

test("T6-12: acting note default selection, existing comment modes, and live check gating", () => {
  const fresh = makeActingNoteItem({ line: "A1" });
  const hasExisting = makeActingNoteItem({
    line: "A2",
    existing_text: "ここで少し微笑む",
    existing_kind: "演出",
    existing_origin: "human",
  });
  const unadoptable = makeActingNoteItem({ line: "A3" });
  const liveChecks: Record<string, LiveActingNoteCheck> = {
    A3: {
      line: "A3",
      source_changed: true,
      concurrent_edit: false,
      adoptable: false,
      reason: "原文が変更されました",
      live_text: null,
      live_kind: null,
      live_origin: null,
    },
  };

  // 既存メモがある行（A2）とライブ不適合行（A3）は既定で未選択。
  assert.deepEqual(
    [
      ...defaultSelectedActingNoteLines(
        [fresh, hasExisting, unadoptable],
        liveChecks,
      ),
    ],
    ["A1"],
  );

  // 既存メモ無しは skip_if_exists、既存メモ有りは既定 append（個別モード上書き可）。
  const built = buildCommentAdoptItems({
    items: [fresh, hasExisting, unadoptable],
    selectedLines: new Set(["A1", "A2", "A3"]),
    editedTexts: new Map([["A2", "感情：穏やか / 語尾を柔らかく"]]),
    modeByLine: new Map([["A2", "replace"]]),
    liveChecks,
  });
  assert.deepEqual(built, [
    {
      line_id: "A1",
      text: fresh.formatted,
      kind: "収録",
      mode: "skip_if_exists",
      expected_source_hash: "sha256:bbb",
      expected_existing_text: null,
      expected_existing_kind: null,
      edited_by_user: false,
    },
    {
      line_id: "A2",
      text: "感情：穏やか / 語尾を柔らかく",
      kind: "収録",
      mode: "replace",
      expected_source_hash: "sha256:bbb",
      expected_existing_text: "ここで少し微笑む",
      expected_existing_kind: "演出",
      edited_by_user: true,
    },
  ]);
});

test("T6-11: translate batch labels, stats, scene grouping, and active-run messages", () => {
  assert.equal(
    translateBatchScopeLabel({ kind: "scene", scene_id: "s010" }),
    "シーン：s010",
  );
  assert.equal(
    translateBatchScopeLabel({ kind: "chapter", file: "story/ch01.scn" }),
    "章：story/ch01.scn",
  );
  assert.equal(
    translateBatchScopeLabel({
      kind: "route",
      route: "tsumugi",
      include_common: true,
    }),
    "ルート：tsumugi（共通含む）",
  );
  assert.equal(
    translateBatchScopeLabel({ kind: "route", route: null }),
    "共通ルート（route 未指定）",
  );
  assert.equal(translateBatchScopeLabel({ kind: "project" }), "作品全体");

  const cp: TranslateBatchCheckpoint = {
    schema_version: 1,
    revision: 3,
    batch_id: "tb-1",
    lang: "en",
    lang_label: "English",
    mode: "untranslated_and_stale",
    scope: { kind: "project" },
    skip_stubs: true,
    instructions_hash: "sha256:inst",
    created_at: "2026-12-30T00:00:00Z",
    updated_at: "2026-12-30T00:05:00Z",
    status: "completed",
    execution_signature: "sig-1",
    stopped_reason: null,
    usage_total: {
      input_tokens: 1000,
      output_tokens: 400,
      cached_input_tokens: 800,
      estimated: false,
    },
    jobs: [
      {
        key: "s010#0",
        scene_id: "s010",
        scene_title: "放課後",
        file: "story/ch01.scn",
        chunk_index: 0,
        chunk_total: 2,
        line_ids: ["L1"],
        line_source_hashes: { L1: "sha256:aaa" },
        input_digest: "d0",
        status: { kind: "done" },
        repaired: false,
        fixed_prefix: true,
        proposals: [
          {
            item: makeTranslationItem({ line: "L1" }),
            resolution: "pending",
          },
        ],
        model: "claude-sonnet",
      },
      {
        key: "s010#1",
        scene_id: "s010",
        scene_title: "放課後",
        file: "story/ch01.scn",
        chunk_index: 1,
        chunk_total: 2,
        line_ids: ["L2", "L3"],
        line_source_hashes: { L2: "sha256:aaa", L3: "sha256:ccc" },
        input_digest: "d1",
        status: { kind: "partial", missing_line_ids: ["L3"] },
        repaired: false,
        fixed_prefix: true,
        proposals: [
          {
            item: makeTranslationItem({ line: "L2" }),
            resolution: "adopted",
          },
        ],
        model: "claude-sonnet",
      },
      {
        key: "s020#0",
        scene_id: "s020",
        scene_title: "帰り道",
        file: "story/ch01.scn",
        chunk_index: 0,
        chunk_total: 1,
        line_ids: ["L4"],
        line_source_hashes: { L4: "sha256:ddd" },
        input_digest: "d2",
        status: { kind: "failed", code: "timeout", message: "timeout" },
        repaired: false,
        fixed_prefix: true,
        proposals: [
          {
            item: makeTranslationItem({ line: "L4" }),
            resolution: "rejected",
          },
        ],
      },
    ],
  };

  assert.deepEqual(translateBatchStats(cp), {
    totalChunks: 3,
    doneChunks: 1,
    partialChunks: 1,
    skippedChunks: 0,
    failedChunks: 1,
    pendingChunks: 0,
    pendingProposals: 1,
    adoptedProposals: 1,
    rejectedProposals: 1,
  });

  const groups = groupTranslateBatchProposals(cp);
  assert.equal(groups.length, 2);
  assert.equal(groups[0]?.sceneId, "s010");
  assert.deepEqual(
    groups[0]?.proposals.map((p) => p.item.line),
    ["L1", "L2"],
  );
  assert.equal(groups[1]?.sceneId, "s020");

  assert.equal(formatBatchKindRunningMessage(null), null);
  assert.match(
    formatBatchKindRunningMessage({
      run: 1,
      owner: "main",
      batch_id: "tb-1",
      kind: { kind: "translate", lang: "en" },
    }) ?? "",
    /一括翻訳（en）/,
  );
  assert.match(
    formatBatchKindRunningMessage({
      run: 2,
      owner: "ai",
      batch_id: "b-1",
      kind: { kind: "inspect" },
    }) ?? "",
    /一括バッチ点検/,
  );

  assert.equal(translationOriginLabel("ai"), "AI生成");
  assert.equal(translationOriginLabel("ai-edited"), "AI・人手編集");
  assert.equal(translationOriginLabel("human"), "人手");
  assert.equal(translationOriginLabel(null), "人手（未記録）");
});

test("T6-11 & T6-12: cross-module integration (model, history, compare, batch, workbench, refine, windowSync)", () => {
  // preparedFor rejects nothing_to_do responses cleanly.
  const noTargets: AiPrepared = {
    nothing_to_do: true,
    nothing_to_do_reason: "未訳・原文変更済みの行はありません",
    digest: null,
    assembled: null,
    role: null,
    connection: null,
    production_meta: null,
  };
  assert.equal(
    preparedFor(noTargets, "translate_scene", "s010", "dest", "sig"),
    false,
  );

  // historyStatus handles translations & acting_notes incl. nothingToDo & missingLineIds.
  const baseOk = {
    kind: "ok" as const,
    run: 1,
    scene: "s010",
    model: "claude-sonnet",
    tokens: "100 / 50",
    summary: null,
    summaryProblem: null,
    written: null,
    wroteOk: true,
    proposals: [],
    branches: [],
    skeleton: [],
    ideas: [],
    ideaCandidates: [],
    fields: [],
    created: [],
    notes: [],
    plotCandidates: [],
    fieldCandidates: [],
    entryQuestions: [],
    dialogue: null,
    impactFindings: [],
    continuationCandidates: [],
    unread: [],
    text: "",
  };
  assert.equal(
    historyStatus({ ...baseOk, nothingToDo: true }, 0, "translations"),
    "対象行なし",
  );
  assert.equal(
    historyStatus(
      { ...baseOk, translations: [makeTranslationItem()] },
      0,
      "translations",
    ),
    "翻訳案 1行",
  );
  assert.equal(
    historyStatus(
      {
        ...baseOk,
        translations: [makeTranslationItem()],
        missingLineIds: ["L002"],
      },
      0,
      "translations",
    ),
    "翻訳案 1行（欠落 1行）",
  );
  assert.equal(
    historyStatus(
      {
        ...baseOk,
        actingNotes: [
          makeActingNoteItem(),
          makeActingNoteItem({ line: "L002" }),
        ],
      },
      0,
      "acting_notes",
    ),
    "演技メモ案 2件",
  );

  // describeHistoryReadoptPolicy covers Wave 3 payloads (empty = false, non-empty = true).
  assert.equal(
    describeHistoryReadoptPolicy(
      { kind: "translations", lang: "en", scene: "s010", items: [] },
      [],
      "s010",
    ).canDirectAdopt,
    false,
  );
  assert.equal(
    describeHistoryReadoptPolicy(
      {
        kind: "translations",
        lang: "en",
        scene: "s010",
        items: [makeTranslationItem()],
      },
      [],
      "s010",
    ).canDirectAdopt,
    true,
  );
  assert.equal(
    describeHistoryReadoptPolicy(
      { kind: "acting_notes", scene: "s010", items: [] },
      [],
      "s010",
    ).canDirectAdopt,
    false,
  );
  assert.equal(
    describeHistoryReadoptPolicy(
      {
        kind: "acting_notes",
        scene: "s010",
        items: [makeActingNoteItem()],
      },
      [],
      "s010",
    ).canDirectAdopt,
    true,
  );

  // Standalone compare & inspect batch exclude Wave 3 tasks (launched via workbenches / translate batch).
  const trTask = makeTask({ id: "translate_scene", output: "translations" });
  const anTask = makeTask({ id: "acting_notes", output: "acting_notes" });
  const customTrTask = makeTask({ id: "custom_tr", output: "translations" });
  assert.equal(isStandaloneCompareTask(trTask), false);
  assert.equal(isStandaloneCompareTask(anTask), false);
  assert.equal(classifyBatchTask(trTask), "not_eligible");
  assert.equal(classifyBatchTask(anTask), "not_eligible");

  // workbenchKind routes all non-auto translations/acting_notes tasks (including custom ones) to their workbenches.
  const bound = {
    character: new Set<string>(),
    plot: new Set<string>(),
    brainstorm: null,
    translation: "translate_scene",
    actingNotes: "acting_notes",
  };
  const customAnTask = makeTask({ id: "custom_an", output: "acting_notes" });
  const autoTrTask = makeTask({
    id: "auto_tr",
    level: "auto",
    output: "translations",
  });
  assert.equal(workbenchKind(trTask, bound), "translation");
  assert.equal(workbenchKind(anTask, bound), "acting_notes");
  assert.equal(workbenchKind(customTrTask, bound), "translation");
  assert.equal(workbenchKind(customAnTask, bound), "acting_notes");
  assert.equal(workbenchKind(autoTrTask, bound), "standard");

  // Refine formatting options.
  const trOpts = translationsRefineOptions([makeTranslationItem()]);
  assert.equal(trOpts.length, 1);
  assert.match(trOpts[0]?.previous ?? "", /L001/);
  const anOpts = actingNotesRefineOptions([makeActingNoteItem()]);
  assert.equal(anOpts.length, 1);
  assert.match(anOpts[0]?.previous ?? "", /L001/);

  // Window sync propagates notesVersion and production task requests.
  const ctx = buildAiWindowContext({
    projectRoot: "/tmp/p",
    screen: "text",
    currentScene: "s010",
    dirty: new Set(),
    openSeq: 1,
    savedVersion: 2,
    settingsVersion: 3,
    ideasVersion: 4,
    plotVersion: 5,
    notesVersion: 6,
    requestedTask: "translate_scene",
    requestedScene: "s010",
    requestedLang: "en",
    requestedSeq: 7,
  });
  assert.equal(ctx.notesVersion, 6);
  assert.equal(ctx.requestedTask, "translate_scene");
  assert.equal(ctx.requestedScene, "s010");
  assert.equal(ctx.requestedLang, "en");
  assert.equal(ctx.requestedSeq, 7);
});

test("Tri-review regressions: live draft validation, rejected exclusion, edited_by_user, destination sanitize, and single-line refine merge", () => {
  // 1. validateTranslationDraft catches broken interpolations, stage commands (incl. full-width space), and ruby markers.
  assert.deepEqual(
    validateTranslationDraft(
      "おはよう、{=akari.名前}！",
      "Good morning, {=akari.名前}!",
    ),
    [],
  );
  const missingInterp = validateTranslationDraft(
    "おはよう、{=akari.名前}！",
    "Good morning, Akari!",
  );
  assert.ok(missingInterp.some((w) => w.includes("{=akari.名前}")));
  const fullWidthStage = validateTranslationDraft(
    "またね。",
    "See you{w\u30000.5} later《emphasis》.",
  );
  assert.ok(fullWidthStage.some((w) => w.includes("演出命令")));
  assert.ok(fullWidthStage.some((w) => w.includes("《》")));

  // 2. Rejected/adopted rows and user-edited drafts with warnings are excluded from safeOnly & default selection.
  const itemA = makeTranslationItem({
    line: "L1",
    source_text: "こんにちは、{=player}！",
    text: "Hello, {=player}!",
  });
  const itemB = makeTranslationItem({
    line: "L2",
    source_text: "ありがとう。",
    text: "Thank you.",
  });
  const itemC = makeTranslationItem({
    line: "L3",
    source_text: "おやすみ。",
    text: "Good night.",
    baseline_origin: "ai",
    baseline_state: "stale",
    baseline_text: "Old night.",
  });

  const resolutions = {
    L2: "rejected" as const,
    L3: "pending" as const,
  };
  const editedBroken = new Map([
    ["L1", "Hello without placeholder!"], // 埋め込み式欠落
    ["L3", "Sleep well."], // ユーザー手動編集（警告なし）
  ]);

  assert.equal(
    isSafeAutoAdoptTranslation(itemA, null, {
      draftText: editedBroken.get("L1"),
    }),
    false,
  );
  assert.equal(
    isSafeAutoAdoptTranslation(itemB, null, { resolution: "rejected" }),
    false,
  );
  assert.equal(
    isSafeAutoAdoptTranslation(itemC, null, {
      resolution: "pending",
      draftText: editedBroken.get("L3"),
    }),
    true,
  );

  const selected = defaultSelectedTranslationLines(
    [itemA, itemB, itemC],
    undefined,
    resolutions,
    editedBroken,
  );
  assert.deepEqual([...selected], ["L3"]);

  const safeAdopt = buildTranslationAdoptItems({
    items: [itemA, itemB, itemC],
    selectedLines: new Set(["L1", "L2", "L3"]),
    editedTexts: editedBroken,
    safeOnly: true,
    resolutions,
  });
  assert.equal(safeAdopt.length, 1);
  assert.equal(safeAdopt[0]?.line_id, "L3");
  assert.equal(safeAdopt[0]?.edited_by_user, true);
  assert.equal(safeAdopt[0]?.expected_origin, "ai");

  // 3. sanitizeDestinationLabel strips URL credentials, query strings, and fragments.
  assert.equal(
    sanitizeDestinationLabel(
      "https://user:secret@api.example.com/v1/chat?api_key=abc#frag",
    ),
    "https://api.example.com/v1/chat",
  );
  assert.equal(
    sanitizeDestinationLabel("claude-code · sonnet"),
    "claude-code · sonnet",
  );

  // 4. extractRefineTargetLineId & single-line refine merge preserve chunk order & other lines.
  assert.equal(extractRefineTargetLineId("^L001"), "L001");
  assert.equal(extractRefineTargetLineId("  ^a_01-b  "), "a_01-b");
  assert.equal(extractRefineTargetLineId(null), null);
  assert.equal(extractRefineTargetLineId("all"), null);

  const mergedTr = mergeRefinedTranslations(
    [itemA, itemB, itemC],
    [makeTranslationItem({ line: "L2", text: "Thanks a lot!" })],
  );
  assert.deepEqual(
    mergedTr.map((x) => `${x.line}:${x.text}`),
    ["L1:Hello, {=player}!", "L2:Thanks a lot!", "L3:Good night."],
  );
  assert.equal(mergeRefinedTranslations([itemA, itemB], []).length, 2);

  const an1 = makeActingNoteItem({ line: "A1", formatted: "old 1" });
  const an2 = makeActingNoteItem({ line: "A2", formatted: "old 2" });
  const mergedAn = mergeRefinedActingNotes(
    [an1, an2],
    [makeActingNoteItem({ line: "A1", formatted: "new 1" })],
  );
  assert.deepEqual(
    mergedAn.map((x) => `${x.line}:${x.formatted}`),
    ["A1:new 1", "A2:old 2"],
  );
  assert.equal(mergeRefinedActingNotes([an1, an2], []).length, 2);
});
