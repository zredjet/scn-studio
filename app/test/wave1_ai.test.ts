// Phase 6 Wave 1（T6-05・T6-06、D103）フロントエンド単体テスト：
// - ストリーミング途中表示の状態機械（seq 順序・欠番・attempt リセット・Codex 置換・思考分離・UTF-16 サロゲート安全な 64 KiB 上限）
// - 軽量リファインの整形（全 8 種結果カード）・クラウド確認キー分離・予算連動文字上限・IME 確定ガード
// - 全 AI 指摘カード＆検証診断からの修正ルーティング（plot_review 主アクション・unresolved fail-closed・W702 安全追記・standaloneTaskGuide）

import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  buildFindingFixRequest,
  diagnosticKeyOf,
  extractProposedEnding,
  optionsForAiFinding,
  optionsForDiagnosticPlan,
  resolveEntryOverhaulCandidate,
  validateBranchProposalForFix,
} from "../src/ai/findingFix.ts";
import { isNormalRun, progressText, type RunState } from "../src/ai/model.ts";
import {
  continuationRefineOptions,
  dialogueRefineOptions,
  draftLinesRefineOptions,
  estimateMaxRefinePreviousChars,
  extractSceneSlice,
  fieldCandidatesRefineOptions,
  ideaCandidatesRefineOptions,
  plotCandidatesRefineOptions,
  plotRefineOptions,
  proposalsRefineOptions,
  refineConfirmKey,
  sanitizeRefineTargetLabel,
} from "../src/ai/refineFormat.ts";
import {
  applyStreamProgress,
  capStreamPreview,
  initialStreamState,
  isJsonOutputTask,
  MAX_STREAM_PREVIEW_BYTES,
  MAX_STREAM_PREVIEW_UNITS,
} from "../src/ai/streaming.ts";
import { standaloneTaskGuide } from "../src/ai/workbench.ts";
import { isComposingKey } from "../src/bible/fields.ts";
import type {
  AiFinding,
  AiTask,
  DiagnosticFixPlan,
  FieldDef,
  FieldsWritten,
  SceneSummary,
} from "../src/core/types.ts";

describe("Phase 6 Wave 1 streaming preview state machine (T6-05)", () => {
  it("enforces monotonic seq, handles attempt transitions, Codex replace, and thinking isolation", () => {
    let state = initialStreamState();

    // 1. 思考中イベントは previewText へ混ぜない。
    state = applyStreamProgress(state, {
      run: 10,
      seq: 1,
      attempt: 1,
      phase: "thinking",
      chars: 40,
      thinking: true,
      delta: "",
      reset: false,
    });
    assert.equal(state.phase, "thinking");
    assert.equal(state.thinking, true);
    assert.equal(state.previewText, "");
    assert.equal(state.chars, 40);

    // 2. 本文チャンクを順に積む。
    state = applyStreamProgress(state, {
      run: 10,
      seq: 2,
      attempt: 1,
      phase: "text",
      chars: 5,
      thinking: false,
      delta: "灯「おはよ",
      reset: false,
    });
    state = applyStreamProgress(state, {
      run: 10,
      seq: 3,
      attempt: 1,
      phase: "text",
      chars: 8,
      thinking: false,
      delta: "、湊」",
      reset: false,
    });
    assert.equal(state.previewText, "灯「おはよ、湊」");
    assert.equal(state.lastSeq, 3);

    // 3. 重複・古い seq のイベントは完全に無視する。
    const beforeDup = state;
    state = applyStreamProgress(state, {
      run: 10,
      seq: 3,
      attempt: 1,
      phase: "text",
      chars: 10,
      thinking: false,
      delta: "重複",
      reset: false,
    });
    assert.equal(state, beforeDup);
    state = applyStreamProgress(state, {
      run: 10,
      seq: 2,
      attempt: 1,
      phase: "text",
      chars: 1,
      thinking: false,
      delta: "古いseq",
      reset: false,
    });
    assert.equal(state, beforeDup);

    // 4. Codex 等の途中書き直し（reset: true）はバッファを安全置換する。
    state = applyStreamProgress(state, {
      run: 10,
      seq: 4,
      attempt: 1,
      phase: "text",
      chars: 6,
      thinking: false,
      delta: "灯「遅いよ」",
      reset: true,
    });
    assert.equal(state.previewText, "灯「遅いよ」");

    // 5. JSON 自動修復（attempt 1 → 2）で暗黙リセットされ、古い attempt 1 遅延イベントは破棄される。
    state = applyStreamProgress(state, {
      run: 10,
      seq: 6, // 欠番があっても新しい seq なら受理
      attempt: 2,
      phase: "repairing",
      chars: 0,
      thinking: false,
      delta: "",
      reset: true,
    });
    assert.equal(state.attempt, 2);
    assert.equal(state.phase, "repairing");
    assert.equal(state.previewText, "");
    const afterRepairStart = state;
    state = applyStreamProgress(state, {
      run: 10,
      seq: 7,
      attempt: 1,
      phase: "text",
      chars: 99,
      thinking: false,
      delta: "遅延した試行1",
      reset: false,
    });
    assert.equal(state, afterRepairStart);

    // 6. 修復試行 2 の本文が正常に表示される。
    state = applyStreamProgress(state, {
      run: 10,
      seq: 8,
      attempt: 2,
      phase: "text",
      chars: 12,
      thinking: false,
      delta: '{"proposals":[]}',
      reset: false,
    });
    assert.equal(state.phase, "text");
    assert.equal(state.previewText, '{"proposals":[]}');
  });

  it("caps preview buffer strictly at 64 KiB UTF-8 bytes without splitting UTF-16 surrogate pairs", () => {
    const encoder = new TextEncoder();
    // 絵文字（UTF-8 4バイト・UTF-16 サロゲートペア = 2 code units）を大量に並べて上限超えを作る。
    const emoji = "🌸";
    const bigEmoji = `先頭${emoji.repeat(20_000)}`;
    const capped = capStreamPreview(bigEmoji, MAX_STREAM_PREVIEW_BYTES);
    assert.equal(capped.truncated, true);
    assert.ok(
      encoder.encode(capped.text).byteLength <= MAX_STREAM_PREVIEW_BYTES,
    );
    // 先頭が孤立下位サロゲート（0xDC00..0xDFFF）になっていないことを検証する。
    const firstCode = capped.text.charCodeAt(0);
    assert.ok(firstCode < 0xdc00 || firstCode > 0xdfff);
    assert.equal(capped.text.startsWith(emoji), true);

    // 日本語（UTF-8 3バイト）でも UTF-8 バイト上限 64 KiB を厳密に守る。
    const bigJa = "あ".repeat(30_000); // 90,000 UTF-8 bytes (> 65,536)
    const cappedJa = capStreamPreview(bigJa, MAX_STREAM_PREVIEW_UNITS);
    assert.equal(cappedJa.truncated, true);
    assert.ok(
      encoder.encode(cappedJa.text).byteLength <= MAX_STREAM_PREVIEW_BYTES,
    );
  });

  it("classifies JSON output tasks and formats repairing/thinking progress labels", () => {
    assert.equal(isJsonOutputTask("diff"), true);
    assert.equal(isJsonOutputTask("field_candidates"), true);
    assert.equal(isJsonOutputTask("plot"), false);
    assert.equal(isJsonOutputTask("dialogue"), false);
    assert.equal(isJsonOutputTask("draft"), false);

    const base: RunState = {
      run: 1,
      task: "tone_check",
      scene: "s010",
      chars: 120,
      thinking: false,
      phase: "repairing",
      attempt: 2,
    };
    assert.ok(progressText(base).includes("JSON 形式を整えています"));
    assert.ok(
      progressText({ ...base, phase: "thinking", thinking: true }).includes(
        "思考中です",
      ),
    );
  });
});

describe("Phase 6 Wave 1 lightweight refine formatters and guards (T6-05)", () => {
  it("formats all 8 refineable result card kinds and distinguishes confirm keys", () => {
    assert.equal(
      fieldCandidatesRefineOptions([
        {
          label: "控えめ案",
          reason: "静かな印象",
          fields: [{ key: "tone", value: "丁寧" }],
        },
        {
          label: "強気案",
          reason: null,
          fields: [{ key: "tone", value: "ぶっきらぼう" }],
        },
      ]).length,
      3, // 全体 + 2 候補
    );
    assert.equal(
      continuationRefineOptions([
        { label: "静か", reason: "余韻", text: "風が吹いた。" },
        { label: "緊迫", reason: null, text: "足音が近づいた。" },
      ]).length,
      3,
    );
    assert.equal(dialogueRefineOptions("灯「やあ」\n湊「うす」").length, 1);
    assert.equal(
      proposalsRefineOptions([
        {
          line: "a1b2",
          before: "元の文",
          after: "直した文",
          reason: "口調修正",
        },
        { line: "c3d4", before: null, after: "別案", reason: null },
      ]).length,
      1,
    );
    assert.equal(plotRefineOptions("ルートのあらすじ本文。").length, 1);
    assert.equal(
      plotCandidatesRefineOptions([
        { title: "屋上", summary: "合流する", reason: "転機" },
      ]).length,
      1,
    );
    assert.equal(
      ideaCandidatesRefineOptions([
        { title: "案A", body: "内容A", tags: ["伏線"] },
        { title: "案B", body: "内容B", tags: [] },
      ]).length,
      3,
    );
    assert.equal(
      draftLinesRefineOptions(["灯「おはよう」", "湊「眠い」"]).length,
      1,
    );

    // 確認キーは追加指示・対象・接続先のどれか 1 文字でも変われば別キーになる。
    const baseKey = refineConfirmKey({
      baseRequestKey: "rephrase:req1",
      instruction: "短くする",
      targetLabel: null,
      destination: "cloud",
    });
    const changedInstruction = refineConfirmKey({
      baseRequestKey: "rephrase:req1",
      instruction: "短くする！",
      targetLabel: null,
      destination: "cloud",
    });
    const changedTarget = refineConfirmKey({
      baseRequestKey: "rephrase:req1",
      instruction: "短くする",
      targetLabel: "案1",
      destination: "cloud",
    });
    assert.notEqual(baseKey, changedInstruction);
    assert.notEqual(baseKey, changedTarget);
  });

  it("scales previous-output char cap with model context budget and blocks IME Enter", () => {
    // 8K モデルでは概ね 2,000 文字前後、128K モデルでは 6,000 文字上限。
    const cap8k = estimateMaxRefinePreviousChars(8_192);
    assert.ok(cap8k >= 1_800 && cap8k <= 2_200, `cap8k=${cap8k}`);
    assert.equal(estimateMaxRefinePreviousChars(128_000), 6_000);

    assert.equal(
      isComposingKey({ nativeEvent: { isComposing: true }, keyCode: 13 }),
      true,
    );
    assert.equal(
      isComposingKey({ nativeEvent: { isComposing: false }, keyCode: 229 }),
      true,
    );
    assert.equal(
      isComposingKey({ nativeEvent: { isComposing: false }, keyCode: 13 }),
      false,
    );
  });
});

describe("Phase 6 Wave 1 finding/diagnostic fix routing and standalone guard (T6-06)", () => {
  const sampleScene: SceneSummary = {
    id: "s012",
    title: "放課後の屋上",
    file: "story/01.scn",
    span: [0, 100],
    meta: {
      route: "灯",
      summary: "屋上で話す",
      status: "draft",
      tags: [],
      extra: {},
    },
    is_stub: false,
    chars: 120,
    choices: 2,
  };
  const baseFinding: AiFinding = {
    scene: "s012",
    line: "k3f9",
    severity: "warning",
    message: "口調が設定とずれています",
    file: "story/01.scn",
    span: [10, 40],
    unresolved: false,
  };

  it("routes AI findings accurately, including plot_review root findings and unresolved fail-closed", () => {
    // 1. tone_check → 本文差分修正案
    const tonePlan = optionsForAiFinding({
      task: "tone_check",
      finding: baseFinding,
      sceneSummary: sampleScene,
    });
    assert.deepEqual(
      tonePlan.options.map((o) => o.kind),
      ["scene_diff"],
    );

    // 2. setting_check → 本文差分 + 設定DB修正の 2 択
    const settingPlan = optionsForAiFinding({
      task: "setting_check",
      finding: baseFinding,
      sceneSummary: sampleScene,
    });
    assert.deepEqual(
      settingPlan.options.map((o) => o.kind),
      ["scene_diff", "entry"],
    );

    // 3. plot_review（scene === null のルート全体指摘でも主アクション plot_sync が有効）
    const plotRootPlan = optionsForAiFinding({
      task: "plot_review",
      finding: {
        ...baseFinding,
        scene: null,
        line: null,
        file: null,
        span: null,
      },
      sceneSummary: null,
      route: "灯",
    });
    assert.equal(plotRootPlan.blockedReason, null);
    assert.deepEqual(
      plotRootPlan.options.map((o) => o.kind),
      ["plot"],
    );
    assert.equal(plotRootPlan.options[0]?.route, "灯");

    // 4. plot_review（非スタブシーン指定あり）→ 主 plot + 副 scene_diff
    const plotScenePlan = optionsForAiFinding({
      task: "plot_review",
      finding: baseFinding,
      sceneSummary: sampleScene,
      route: "灯",
    });
    assert.deepEqual(
      plotScenePlan.options.map((o) => o.kind),
      ["plot", "scene_diff"],
    );

    // 5. thin_branches → branch + scene_diff
    const thinPlan = optionsForAiFinding({
      task: "thin_branches",
      finding: baseFinding,
      sceneSummary: sampleScene,
    });
    assert.deepEqual(
      thinPlan.options.map((o) => o.kind),
      ["branch", "scene_diff"],
    );

    // 6. concept_questions → concept
    const conceptPlan = optionsForAiFinding({
      task: "concept_questions",
      finding: {
        ...baseFinding,
        scene: null,
        line: null,
        file: null,
        span: null,
      },
    });
    assert.deepEqual(
      conceptPlan.options.map((o) => o.kind),
      ["concept"],
    );

    // 7. unresolved === true は fail-closed で無効化
    const unresolvedPlan = optionsForAiFinding({
      task: "tone_check",
      finding: { ...baseFinding, unresolved: true },
      sceneSummary: sampleScene,
    });
    assert.equal(unresolvedPlan.options.length, 0);
    assert.ok(unresolvedPlan.blockedReason !== null);
  });

  it("maps core DiagnosticFixPlan actions, builds W504 branch request, and extracts W702 ending", () => {
    const plan: DiagnosticFixPlan = {
      identity: "W504\0story/01.scn\x00\x10",
      actions: [
        {
          kind: "branch_fix",
          label: "このシーンへつながる分岐案を出す",
          from_scene: null,
          target_scene: "s099",
          candidate_from_scenes: [
            { id: "s010", title: "導入", file: "story/01.scn" },
          ],
        },
      ],
      blocked_reason: null,
    };
    const mapped = optionsForDiagnosticPlan(
      {
        code: "W504",
        severity: "warning",
        file: "story/01.scn",
        span: [0, 20],
        message: "シーン s099 に到達できません",
      },
      plan,
    );
    assert.equal(mapped.options.length, 1);
    const firstOpt = mapped.options[0];
    assert.ok(firstOpt !== undefined);
    const req = buildFindingFixRequest(firstOpt, {
      selectedFromScene: "s010",
    });
    assert.equal(req.scene, "s010");
    assert.equal(req.fixHint?.target_scene_id, "s099");

    // W702 企画書提案から診断対象 1 件だけを安全抽出する。
    const written: FieldsWritten = {
      file: "concept.md",
      text: "---\nendings: []\n---\n",
      written: [],
      proposals: [
        {
          file: "concept.md",
          key: "endings",
          current: [{ id: "true_end", name: "真エンド", intent: "既存" }],
          proposed: [
            { id: "true_end", name: "壊れた名前", intent: "無視される" },
            { id: "secret_end", name: "隠し結末", intent: "裏ルート回収" },
          ],
        },
      ],
      notes: [],
      provenance_problem: null,
    };
    const extracted = extractProposedEnding([written], "secret_end");
    assert.deepEqual(extracted, {
      id: "secret_end",
      name: "隠し結末",
      intent: "裏ルート回収",
      seen: "---\nendings: []\n---\n",
    });
  });

  it("blocks finding_fix_scene from standalone execution on AiScreen", () => {
    const dummyTask: AiTask = {
      id: "finding_fix_scene",
      name: "指摘からシーンを直す",
      level: "propose",
      output: "diff",
      context: [],
      scope: null,
      model: null,
      budget_tokens: null,
      max_iterations: null,
      branch: null,
      checks: [],
      prompt: "fix",
      path: "ai/finding_fix_scene.yaml",
    };
    assert.ok(standaloneTaskGuide(dummyTask) !== null);
    assert.equal(
      standaloneTaskGuide({
        ...dummyTask,
        id: "tone_check",
        output: "findings",
      }),
      null,
    );
  });

  it("enforces Wave 1 tri-review regressions (slice, sanitize, confirmKey, plot route, W702, W504, overhaul replace, origin, diagKey)", () => {
    // 1. extractSceneSlice：12K 超の複数シーン章（CRLF 含む）から対象シーン単体だけを切り出す。
    const hugeOther = `${"あ".repeat(13_000)} ^aa01\r\n`;
    const chapter = [
      "## 導入 #s010\r\n",
      hugeOther,
      "## 屋上 #s020\r\n",
      "---\r\n",
      "status: stub\r\n",
      "---\r\n",
      "-> s030\r\n\r\n",
      "## 結び #s030\r\n",
      "終わり。 ^cc01\r\n",
    ].join("");
    const slice = extractSceneSlice(chapter, "s020");
    assert.ok(slice !== null);
    assert.ok(slice.includes("## 屋上 #s020"));
    assert.equal(slice.includes("^aa01"), false);
    assert.equal(slice.includes("^cc01"), false);
    assert.ok(slice.length < 200);
    assert.equal(extractSceneSlice(chapter, "s999"), null);

    // 2. sanitizeRefineTargetLabel：改行・制御文字を畳み、120 文字上限に収める。
    const sanitized = sanitizeRefineTargetLabel(
      `案1\n改行\x07付き${"あ".repeat(150)}`,
    );
    assert.ok(sanitized !== null);
    assert.equal(sanitized.includes("\n"), false);
    assert.equal(sanitized.includes("\x07"), false);
    assert.ok([...sanitized].length <= 120);

    // 3. refineConfirmKey：previous / stubBaseSceneText / fixHint の変化でも即無効化する。
    const k0 = refineConfirmKey({
      baseRequestKey: "k",
      instruction: "調整",
      targetLabel: null,
      destination: "cloud",
      previous: "v1",
      stubBaseSceneText: "## 仮 #s020",
      fixHint: { source: "tone_check", message: "A" },
    });
    assert.notEqual(
      k0,
      refineConfirmKey({
        baseRequestKey: "k",
        instruction: "調整",
        targetLabel: null,
        destination: "cloud",
        previous: "v2",
        stubBaseSceneText: "## 仮 #s020",
        fixHint: { source: "tone_check", message: "A" },
      }),
    );
    assert.notEqual(
      k0,
      refineConfirmKey({
        baseRequestKey: "k",
        instruction: "調整",
        targetLabel: null,
        destination: "cloud",
        previous: "v1",
        stubBaseSceneText: "## 仮 #s021",
        fixHint: { source: "tone_check", message: "A" },
      }),
    );
    assert.notEqual(
      k0,
      refineConfirmKey({
        baseRequestKey: "k",
        instruction: "調整",
        targetLabel: null,
        destination: "cloud",
        previous: "v1",
        stubBaseSceneText: "## 仮 #s020",
        fixHint: { source: "tone_check", message: "B" },
      }),
    );

    // 4. estimateMaxRefinePreviousChars が output_tokens 上書きを反映する。
    assert.equal(estimateMaxRefinePreviousChars(8_192, 4_096), 1_365);
    assert.equal(estimateMaxRefinePreviousChars(8_192, null), 2_048);

    // 5. draftLinesRefineOptions は LLM が付けた末尾 ^xxxx を除去する。
    const cleanedDraft = draftLinesRefineOptions(["灯「おはよう」 ^a1b2"]);
    assert.equal(cleanedDraft[0]?.previous, "灯「おはよう」");

    // 6. plot_review：列ルートより sceneSummary.meta.route を優先する。
    const plotMismatch = optionsForAiFinding({
      task: "plot_review",
      finding: baseFinding,
      sceneSummary: {
        ...sampleScene,
        meta: { ...sampleScene.meta, route: "紬" },
      },
      route: "灯",
    });
    assert.equal(plotMismatch.options[0]?.route, "紬");

    // 7. extractProposedEnding：明示的に別 ID を持つ 1 要素配列へ誤フォールバックしない。
    const mismatchedEnding: FieldsWritten = {
      file: "concept.md",
      text: "",
      written: [],
      proposals: [
        {
          file: "concept.md",
          key: "endings",
          current: [],
          proposed: [{ id: "other_end", name: "別エンド", intent: "別" }],
        },
      ],
      notes: [],
      provenance_problem: null,
    };
    assert.equal(extractProposedEnding([mismatchedEnding], "secret_end"), null);
    const blankIdEnding: FieldsWritten = {
      ...mismatchedEnding,
      proposals: [
        {
          file: "concept.md",
          key: "endings",
          current: [],
          proposed: [{ name: "隠し結末", intent: "裏" }],
        },
      ],
    };
    assert.equal(
      extractProposedEnding([blankIdEnding], "secret_end")?.name,
      "隠し結末",
    );

    // 8. validateBranchProposalForFix：W504 で行き先不一致・新規スタブ混入・分岐元不一致を除外する。
    const w504Opt = optionsForDiagnosticPlan(
      {
        code: "W504",
        severity: "warning",
        file: "story/01.scn",
        span: [0, 10],
        message: "到達不能",
      },
      {
        identity: "W504\0s099",
        actions: [
          {
            kind: "branch_fix",
            label: "接続",
            from_scene: null,
            target_scene: "s099",
            candidate_from_scenes: [
              { id: "s010", title: "導入", file: "story/01.scn" },
            ],
          },
        ],
        blocked_reason: null,
      },
    ).options[0];
    assert.ok(w504Opt !== undefined);
    assert.ok(
      validateBranchProposalForFix(
        {
          name: "誤ったエンドポイント",
          from: "s010",
          label: "別へ",
          effects: [],
          target: "s020",
          stubs: [],
          reason: null,
          problems: [],
        },
        w504Opt,
        "s010",
      ) !== null,
    );
    assert.ok(
      validateBranchProposalForFix(
        {
          name: "余計なスタブ",
          from: "s010",
          label: "接続",
          effects: [],
          target: "s099",
          stubs: [{ id: "s999", title: "仮", summary: null }],
          reason: null,
          problems: [],
        },
        w504Opt,
        "s010",
      ) !== null,
    );
    assert.equal(
      validateBranchProposalForFix(
        {
          name: "正常",
          from: "s010",
          label: "s099 へ進む",
          effects: [],
          target: "s099",
          stubs: [],
          reason: null,
          problems: [],
        },
        w504Opt,
        "s010",
      ),
      null,
    );

    // 9. resolveEntryOverhaulCandidate：リスト修正でも replace 優先＋不適合項目分離。
    const fieldMap = new Map<string, FieldDef>([
      [
        "payoff",
        {
          key: "payoff",
          label: "回収シーン",
          type: "list<ref<scene>>",
          kind: { kind: "list", item: { kind: "ref", target: "scene" } },
          options: [],
        },
      ],
    ]);
    const resolvedCand = resolveEntryOverhaulCandidate(
      {
        label: "修正案",
        reason: null,
        fields: [
          { key: "payoff", value: ["s030"] },
          { key: "unknown_field", value: "x" },
        ],
      },
      fieldMap,
      { payoff: ["s999_broken"] },
    );
    assert.deepEqual(resolvedCand.items, [
      { key: "payoff", value: ["s030"], mode: "replace" },
    ]);
    assert.deepEqual(resolvedCand.skippedKeys, ["unknown_field"]);

    // 10. isNormalRun：通常実行と修正ドロワー実行を厳密分離する。
    assert.equal(isNormalRun(null), false);
    assert.equal(
      isNormalRun({
        run: 1,
        task: "plot_sync",
        scene: null,
        chars: 0,
        thinking: false,
      }),
      true,
    );
    assert.equal(
      isNormalRun({
        run: 2,
        task: "plot_sync",
        scene: null,
        chars: 0,
        thinking: false,
        origin: { kind: "finding_fix", findingKey: "f1" },
      }),
      false,
    );
    assert.equal(
      isNormalRun({
        run: 3,
        task: "finding_fix_scene",
        scene: "s010",
        chars: 0,
        thinking: false,
        origin: { kind: "diagnostic_fix", diagnosticKey: "d1" },
      }),
      false,
    );

    // 11. diagnosticKeyOf：同一スパン上の複数 W806 診断を message 違いで一意に区別する。
    const kW806A = diagnosticKeyOf({
      code: "W806",
      severity: "warning",
      file: "bible/entries/foreshadow/hairpin.md",
      span: [10, 30],
      message: "参照先 s901 がありません",
    });
    const kW806B = diagnosticKeyOf({
      code: "W806",
      severity: "warning",
      file: "bible/entries/foreshadow/hairpin.md",
      span: [10, 30],
      message: "参照先 s902 がありません",
    });
    assert.notEqual(kW806A, kW806B);
  });
});
