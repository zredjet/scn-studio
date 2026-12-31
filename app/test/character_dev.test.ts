import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { historyStatus, type RunResult } from "../src/ai/model.ts";
import {
  adoptModeLabel,
  adoptModesForField,
  applyCandidateDecisions,
  availableAspects,
  buildAnswersRequest,
  buildCandidatesRequest,
  buildDialogueReflectRequest,
  buildDialogueRequest,
  buildDryRunDiffs,
  buildImpactFixEntryRequest,
  buildImpactFixSceneRequest,
  buildImpactFixSynopsisRequest,
  buildImpactScanRequest,
  buildOverhaulRequest,
  buildQuestionsRequest,
  candidateFieldKey,
  defaultBatchAdoptMode,
  dialogueToIdea,
  EMPTY_DIFFS,
  type EntryUndoRecord,
  editableTypeFields,
  filterImpactFindings,
  findExactCharacterTask,
  impactFindingMemoKey,
  impactFindingsBundleToIdea,
  impactFindingToIdea,
  impactFixKindOf,
  impactKindLabel,
  impactSeverityLabel,
  isEmptyFieldValue,
  isFieldCompatibleWithType,
  isImpactFixOverhaulRequest,
  isImpactFixPlotRequest,
  isListSubset,
  mergeStoryUndoSteps,
  parseDialogueReflectSource,
  parseDialogueRequestMeta,
  parseImpactScanRequest,
  pendingCandidateFields,
  popEntryUndo,
  pruneEntryRecordMap,
  pushEntryUndo,
  questionToIdea,
  relationshipCharactersOf,
  removeEntryUndoById,
  requestEntryPath,
  requestKind,
  resolveAspectKeys,
  resolveImpactDiffs,
  simulateAdoptValue,
  supportsDialogue,
  valuesEqual,
} from "../src/bible/characterDev.ts";
import { BODY_KEY } from "../src/bible/origin.ts";
import type {
  AiTask,
  AiTaskInfo,
  FieldCandidate,
  FieldDef,
  ImpactFinding,
} from "../src/core/types.ts";

const FULL_FIELDS: readonly FieldDef[] = [
  { key: "id", label: "ID", type: "text", kind: { kind: "text" }, options: [] },
  {
    key: "name",
    label: "名前",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
  {
    key: "status",
    label: "状態",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
  {
    key: "role",
    label: "役割",
    type: "select",
    kind: { kind: "select" },
    options: ["主人公", "ヒロイン"],
  },
  {
    key: "first_person",
    label: "一人称",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
  {
    key: "speech",
    label: "口調メモ",
    type: "longtext",
    kind: { kind: "longtext" },
    options: [],
  },
  {
    key: "catchphrase",
    label: "口癖",
    type: "list<text>",
    kind: { kind: "list", item: { kind: "text" } },
    options: [],
  },
  {
    key: "personality",
    label: "性格",
    type: "longtext",
    kind: { kind: "longtext" },
    options: [],
  },
  {
    key: "want",
    label: "欲求",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
  {
    key: "need",
    label: "本当に必要なもの",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
  {
    key: "conflict",
    label: "葛藤",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
  {
    key: "secret",
    label: "秘密",
    type: "longtext",
    kind: { kind: "longtext" },
    options: [],
  },
  {
    key: "related",
    label: "関わりの深い人物",
    type: "list<ref<character>>",
    kind: { kind: "list", item: { kind: "ref", target: "character" } },
    options: [],
  },
  {
    key: "custom_quirk",
    label: "癖",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
];

const MINIMAL_FIELDS: readonly FieldDef[] = [
  {
    key: "first_person",
    label: "一人称",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
  {
    key: "speech",
    label: "口調メモ",
    type: "longtext",
    kind: { kind: "longtext" },
    options: [],
  },
  {
    key: "want",
    label: "欲求",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
  {
    key: "conflict",
    label: "葛藤",
    type: "text",
    kind: { kind: "text" },
    options: [],
  },
];

function mockTaskInfo(
  id: string,
  output: AiTask["output"],
  level: AiTask["level"],
): AiTaskInfo {
  return {
    task: {
      id,
      path: `ai/${id}.yaml`,
      name: id,
      level,
      model: "cloud",
      context: [{ kind: "target_entry" }],
      output,
      scope: null,
      branch: null,
      checks: [],
      max_iterations: null,
      budget_tokens: null,
      prompt: "test",
    },
    connection: null,
    connection_problem: null,
    source: null,
    override: null,
    unsupported: null,
  };
}

describe("characterDev (T4-39 / D095 + tri-review regressions)", () => {
  it("filters protected keys and intersects aspect presets with actual TypeDef", () => {
    const editable = editableTypeFields(FULL_FIELDS);
    assert.equal(
      editable.some(
        (f) => f.key === "id" || f.key === "name" || f.key === "status",
      ),
      false,
    );

    const minimalAspects = availableAspects(MINIMAL_FIELDS);
    const core = minimalAspects.find((a) => a.id === "core");
    assert.deepEqual(core?.matchedKeys, ["want", "conflict"]);
    assert.equal(
      minimalAspects.find((a) => a.id === "person"),
      undefined,
    );
    const rel = minimalAspects.find((a) => a.id === "relations");
    assert.deepEqual(rel?.matchedKeys, [BODY_KEY]);

    assert.deepEqual(
      resolveAspectKeys(
        ["want", "custom_quirk", "missing", "id", BODY_KEY],
        FULL_FIELDS,
      ),
      ["want", "custom_quirk", BODY_KEY],
    );
  });

  it("enforces exact ID + output + level matching (no cross-task fallback or auto-write hijack)", () => {
    const tasks = [
      mockTaskInfo("character_candidates", "field_candidates", "propose"),
      mockTaskInfo("character_dialogue_reflect", "field_candidates", "propose"),
      // character_from_answers is intentionally absent (e.g. broken YAML omitted by core)
      // character_questions is overwritten with a dangerous generate/concept task
      mockTaskInfo("character_questions", "concept", "generate"),
    ];
    assert.equal(
      findExactCharacterTask(
        tasks,
        "character_candidates",
        "field_candidates",
        "propose",
      )?.task.id,
      "character_candidates",
    );
    // Must fail closed (null) instead of falling back to character_candidates!
    assert.equal(
      findExactCharacterTask(
        tasks,
        "character_from_answers",
        "field_candidates",
        "propose",
      ),
      null,
    );
    // Incompatible override must fail closed (null) instead of executing concept draft!
    assert.equal(
      findExactCharacterTask(
        tasks,
        "character_questions",
        "entry_questions",
        "review",
      ),
      null,
    );
    assert.equal(
      findExactCharacterTask(
        null,
        "character_candidates",
        "field_candidates",
        "propose",
      ),
      null,
    );
  });

  it("selects non-destructive adoption modes for longtext, body, and list subsets", () => {
    const textField = FULL_FIELDS.find((f) => f.key === "want");
    const longField = FULL_FIELDS.find((f) => f.key === "speech");
    const listField = FULL_FIELDS.find((f) => f.key === "catchphrase");

    // Empty fields -> replace ("採用")
    assert.deepEqual(adoptModesForField("speech", longField, ""), ["replace"]);
    assert.deepEqual(adoptModesForField("catchphrase", listField, []), [
      "replace",
    ]);
    assert.equal(adoptModeLabel("replace", true), "採用");

    // Filled fields
    assert.deepEqual(adoptModesForField("want", textField, "既存の欲求"), [
      "replace",
    ]);
    assert.deepEqual(adoptModesForField("speech", longField, "既存の口調"), [
      "replace",
      "append",
    ]);
    assert.deepEqual(adoptModesForField(BODY_KEY, undefined, "既存本文"), [
      "replace",
      "append",
    ]);
    assert.deepEqual(
      adoptModesForField("catchphrase", listField, ["既存"], ["新規"]),
      ["add_unique", "replace"],
    );
    // Subset list omits no-op add_unique (only replace remains if list differs)
    assert.deepEqual(
      adoptModesForField("catchphrase", listField, ["a", "b"], ["a"]),
      ["replace"],
    );
    assert.deepEqual(
      adoptModesForField("catchphrase", listField, ["a", "b"], ["a", "b"]),
      [],
    );

    assert.equal(adoptModeLabel("replace", false), "置き換え");
    assert.equal(adoptModeLabel("append", false), "末尾に追記");
    assert.equal(adoptModeLabel("add_unique", false), "追加");

    // Batch adopt defaults: non-destructive append for filled longtext AND body, add_unique for filled lists
    assert.equal(
      defaultBatchAdoptMode("speech", longField, "既存の口調"),
      "append",
    );
    assert.equal(
      defaultBatchAdoptMode(BODY_KEY, undefined, "既存本文"),
      "append",
    );
    assert.equal(
      defaultBatchAdoptMode("catchphrase", listField, ["既存"]),
      "add_unique",
    );
    assert.equal(defaultBatchAdoptMode("want", textField, "既存"), "replace");
    assert.equal(defaultBatchAdoptMode("speech", longField, ""), "replace");
  });

  it("handles CRLF equivalence, list subsets, schema compatibility, and competing adoptions", () => {
    assert.equal(isEmptyFieldValue(undefined), true);
    assert.equal(isEmptyFieldValue(null), true);
    assert.equal(isEmptyFieldValue("   "), true);
    assert.equal(isEmptyFieldValue([]), true);
    assert.equal(isEmptyFieldValue("あ"), false);

    // CRLF vs LF equivalence
    assert.equal(valuesEqual("one\r\ntwo\r\n", "one\ntwo"), true);
    assert.equal(valuesEqual(["a\r\nb"], ["a\nb"]), true);
    assert.equal(valuesEqual(undefined, "x"), false);
    assert.equal(valuesEqual(10, 10), true);
    assert.equal(valuesEqual(true, false), false);
    assert.equal(valuesEqual(["a", "b"], ["b", "a"]), false);
    assert.equal(isListSubset(["a", "b"], ["b"]), true);
    assert.equal(isListSubset(["a", "b"], ["b", "a"]), true);
    assert.equal(isListSubset(["a", "b"], ["b", "c"]), false);

    const fieldMap = new Map(
      editableTypeFields(FULL_FIELDS).map((f) => [f.key, f]),
    );
    assert.equal(isFieldCompatibleWithType("want", "文字列", fieldMap), true);
    assert.equal(isFieldCompatibleWithType("role", "ヒロイン", fieldMap), true);
    assert.equal(isFieldCompatibleWithType("role", "無効", fieldMap), false);
    assert.equal(
      isFieldCompatibleWithType("deleted_key", "x", fieldMap),
      false,
    );
    assert.equal(isFieldCompatibleWithType(BODY_KEY, "本文", fieldMap), true);
    assert.equal(isFieldCompatibleWithType(BODY_KEY, ["bad"], fieldMap), false);

    // pendingCandidateFields skips CRLF-equal body, no-op list subset, schema-incompatible keys, and decided items
    const candidate: FieldCandidate = {
      label: "切り口1",
      reason: "狙い",
      fields: [
        { key: BODY_KEY, value: "one\ntwo" },
        { key: "catchphrase", value: ["既存"] },
        { key: "deleted_key", value: "消えた項目" },
        { key: "conflict", value: "新しい葛藤" },
        { key: "secret", value: "却下済み" },
      ],
    };
    const decisions = new Map<string, "adopted" | "rejected">([
      [candidateFieldKey(5, 0, "secret"), "rejected"],
    ]);
    const pending = pendingCandidateFields(
      5,
      0,
      candidate,
      (k) =>
        k === BODY_KEY
          ? "one\r\ntwo\r\n"
          : k === "catchphrase"
            ? ["既存", "もう1つ"]
            : undefined,
      decisions,
      fieldMap,
    );
    assert.deepEqual(
      pending.map((f) => f.key),
      ["conflict"],
    );

    // Adopting candidate 1's `want` with replace clears candidate 0's prior adopted badge on `want`
    const d1 = applyCandidateDecisions(
      new Map(),
      9,
      0,
      [{ key: "want", mode: "replace" }],
      "adopted",
    );
    assert.equal(d1.get(candidateFieldKey(9, 0, "want")), "adopted");
    const d2 = applyCandidateDecisions(
      d1,
      9,
      1,
      [{ key: "want", mode: "replace" }],
      "adopted",
    );
    assert.equal(d2.get(candidateFieldKey(9, 0, "want")), undefined);
    assert.equal(d2.get(candidateFieldKey(9, 1, "want")), "adopted");
  });

  it("builds requests and restores dialogue metadata & reflect source cleanly", () => {
    const entry = "bible/entries/character/akari.md";
    const cReq = buildCandidatesRequest({
      entry,
      aspect: null,
      keys: ["want", "conflict"],
      direction: "   ",
      count: 3,
    });
    assert.deepEqual(JSON.parse(cReq), {
      kind: "candidates",
      entry,
      aspect: null,
      keys: ["want", "conflict"],
      direction: null,
      count: 3,
    });
    assert.equal(requestEntryPath(cReq), entry);
    assert.equal(requestKind(cReq), "candidates");

    const qReq = buildQuestionsRequest({ entry, focus: "" });
    assert.deepEqual(JSON.parse(qReq), { entry, focus: null, count: 4 });
    assert.equal(requestEntryPath(qReq), entry);

    const aReq = buildAnswersRequest({
      entry,
      answers: [
        { question: "Q1", answer: "  回答1  ", keys: ["want"] },
        { question: "Q2", answer: "   ", keys: [] },
      ],
      memo: "補足",
    });
    assert.equal(requestKind(aReq), "answers");

    const dReq = buildDialogueRequest({
      entry,
      partnerEntry: "bible/entries/character/tsumugi.md",
      partnerName: null,
      topic: "帰り道",
    });
    const meta = parseDialogueRequestMeta(dReq, [
      { path: "bible/entries/character/tsumugi.md", id: "tsumugi", name: "紬" },
    ]);
    assert.deepEqual(meta, { partnerLabel: "紬", topic: "帰り道" });
    // Even if partner entry was deleted later, fallback still identifies it
    assert.equal(parseDialogueRequestMeta(dReq, []).partnerLabel, "tsumugi");
    const customDlg = buildDialogueRequest({
      entry,
      partnerEntry: null,
      partnerName: "担任の先生",
      topic: "",
    });
    assert.deepEqual(parseDialogueRequestMeta(customDlg, []), {
      partnerLabel: "担任の先生",
      topic: "",
    });

    const rReq = buildDialogueReflectRequest({
      entry,
      dialogue: "灯「いくよ！」",
      keys: ["speech", "catchphrase"],
    });
    assert.equal(requestKind(rReq), "dialogue_reflect");
    assert.equal(parseDialogueReflectSource(rReq), "灯「いくよ！」");
    assert.equal(requestEntryPath("bible/entries/character/akari.md"), entry);
    assert.equal(requestEntryPath("[]"), null);
    assert.equal(requestEntryPath("123"), null);
    assert.equal(requestEntryPath("{}"), null);
    assert.equal(requestEntryPath(null), null);
  });

  it("formats memos and AI history statuses including empty and null outcomes", () => {
    const qIdea = questionToIdea("灯", {
      question: "本当に守りたいものは？",
      intent: null,
      keys: ["want"],
    });
    assert.equal(qIdea.body, "本当に守りたいものは？");

    const dIdea = dialogueToIdea("灯", null, "", "灯「ひとりごと」");
    assert.equal(dIdea.title, "灯の試し掛け合い");
    assert.equal(dIdea.body, "灯「ひとりごと」");

    const okEmpty: RunResult = {
      kind: "ok",
      run: 1,
      scene: null,
      summary: null,
      summaryProblem: null,
      proposals: [],
      model: "m",
      written: null,
      wroteOk: true,
      skeleton: [],
      branches: [],
      ideas: [],
      ideaCandidates: [],
      fields: [],
      created: [],
      notes: [],
      fieldCandidates: [],
      entryQuestions: [],
      dialogue: null,
      unread: [],
      tokens: "10",
    };
    assert.equal(historyStatus(okEmpty, 0, "field_candidates"), "設定の案なし");
    assert.equal(historyStatus(okEmpty, 0, "entry_questions"), "質問なし");
    assert.equal(historyStatus(okEmpty, 0, "dialogue"), "掛け合いを読めません");
    assert.equal(
      historyStatus(
        { kind: "failed", run: 2, scene: null, message: "err" },
        0,
        "dialogue",
      ),
      "失敗",
    );
    assert.equal(
      historyStatus(
        { kind: "cancelled", run: 3, scene: null },
        0,
        "field_candidates",
      ),
      "取り消し",
    );
    assert.equal(
      historyStatus({ ...okEmpty, impactFindings: [] }, 0, "impact_findings"),
      "影響の矛盾なし",
    );
    assert.equal(
      historyStatus(
        {
          ...okEmpty,
          impactFindings: [
            {
              target_kind: "scene",
              target_id: "s010",
              target_label: "s010「放課後」",
              file: "story/chapter01.scn",
              span: [0, 10],
              line: "k3fa",
              severity: "error",
              message: "一人称が矛盾",
              suggestion: "直す",
              unresolved: false,
            },
          ],
        },
        0,
        "impact_findings",
      ),
      "影響の指摘 1件",
    );
  });

  it("builds Stage 2 overhaul requests, simulates dry-run diffs, and manages per-entry Undo stacks", () => {
    const req = buildOverhaulRequest({
      entry: "bible/entries/character/akari.md",
      direction: "  優等生から皮肉屋へ路線変更  ",
      keepKeys: ["first_person", "role"],
      count: 2,
    });
    assert.equal(requestEntryPath(req), "bible/entries/character/akari.md");
    assert.equal(requestKind(req), "overhaul");
    assert.deepEqual(JSON.parse(req), {
      kind: "overhaul",
      entry: "bible/entries/character/akari.md",
      direction: "優等生から皮肉屋へ路線変更",
      keep_keys: ["first_person", "role"],
      keys: [],
      count: 2,
    });

    assert.equal(simulateAdoptValue("want", "replace", "旧", "新"), "新");
    assert.equal(
      simulateAdoptValue("speech", "append", "旧口調\n", "追記口調"),
      "旧口調\n追記口調",
    );
    assert.equal(
      simulateAdoptValue(BODY_KEY, "append", "旧本文\n\n", "追記本文"),
      "旧本文\n\n追記本文",
    );
    assert.deepEqual(
      simulateAdoptValue(
        "aliases",
        "add_unique",
        ["灯", "あかり"],
        ["あかり", "アカリ"],
      ),
      ["灯", "あかり", "アカリ"],
    );

    const diffs = buildDryRunDiffs(
      [
        { key: "want", value: "同じ値", mode: "replace" },
        { key: "conflict", value: "新しい葛藤", mode: "replace" },
        { key: "aliases", value: ["灯"], mode: "add_unique" },
        { key: "speech", value: "皮肉を混ぜる", mode: "append" },
      ],
      (k) => {
        if (k === "want") return "同じ値";
        if (k === "conflict") return "古い葛藤";
        if (k === "aliases") return ["灯"];
        if (k === "speech") return "丁寧語";
        return undefined;
      },
    );
    assert.deepEqual(diffs, [
      { key: "conflict", before: "古い葛藤", after: "新しい葛藤" },
      { key: "speech", before: "丁寧語", after: "丁寧語\n皮肉を混ぜる" },
    ]);

    let undoMap: Readonly<Record<string, readonly EntryUndoRecord[]>> = {};
    for (let i = 1; i <= 17; i += 1) {
      undoMap = pushEntryUndo(undoMap, {
        id: i,
        entryPath: "bible/entries/character/akari.md",
        label: `採用 ${i}`,
        changes: [],
        priorProvenance: [],
        diffs: [],
        snapshotFile: null,
      });
    }
    assert.equal(undoMap["bible/entries/character/akari.md"]?.length, 15);
    assert.equal(undoMap["bible/entries/character/akari.md"]?.[0]?.id, 3);
    const popped = popEntryUndo(undoMap, "bible/entries/character/akari.md");
    assert.equal(popped.popped?.id, 17);
    assert.equal(popped.next["bible/entries/character/akari.md"]?.length, 14);
    const emptyPop = popEntryUndo({}, "bible/entries/character/none.md");
    assert.equal(emptyPop.popped, null);
  });

  it("builds Stage 3 impact scan requests, filters findings, and converts findings to idea memos", () => {
    const reqWithDiffs = buildImpactScanRequest({
      entry: "bible/entries/character/akari.md",
      diffs: [{ key: "first_person", before: "私", after: "僕" }],
      beforeText: "---\nid: akari\n---\n",
      changeSummary: "  一人称を変更  ",
      focus: "  序盤の台詞  ",
    });
    assert.equal(
      requestEntryPath(reqWithDiffs),
      "bible/entries/character/akari.md",
    );
    assert.deepEqual(JSON.parse(reqWithDiffs), {
      entry: "bible/entries/character/akari.md",
      diffs: [{ key: "first_person", before: "私", after: "僕" }],
      before_text: null,
      change_summary: "一人称を変更",
      focus: "序盤の台詞",
    });

    const firstFinding: ImpactFinding = {
      target_kind: "scene",
      target_id: "s010",
      target_label: "s010「屋上」",
      file: "story/chapter01.scn",
      span: [10, 30],
      line: "k3fa",
      severity: "error",
      message: "台詞の一人称が『私』のまま",
      suggestion: "『僕』に直す",
      unresolved: false,
    };
    const findings: readonly ImpactFinding[] = [
      firstFinding,
      {
        target_kind: "synopsis",
        target_id: "灯",
        target_label: "あらすじ（灯）",
        file: "plot/akari.md",
        span: null,
        line: null,
        severity: "warning",
        message: "性格描写が旧設定のまま",
        suggestion: null,
        unresolved: false,
      },
      {
        target_kind: "foreshadow",
        target_id: "hairpin",
        target_label: "髪留め",
        file: "bible/entries/foreshadow/hairpin.md",
        span: null,
        line: null,
        severity: "info",
        message: "動機の再確認が必要",
        suggestion: "truth を見直す",
        unresolved: false,
      },
    ];
    assert.equal(impactKindLabel("foreshadow"), "伏線");
    assert.equal(impactKindLabel("relationship"), "関係");
    assert.equal(impactSeverityLabel("error"), "矛盾");
    assert.equal(filterImpactFindings(findings, "all").length, 3);
    assert.equal(filterImpactFindings(findings, "error").length, 1);
    assert.equal(filterImpactFindings(findings, "scene").length, 1);
    assert.equal(filterImpactFindings(findings, "synopsis").length, 1);
    assert.equal(filterImpactFindings(findings, "bible").length, 1);

    const singleIdea = impactFindingToIdea("灯", firstFinding);
    assert.deepEqual(singleIdea.tags, ["影響スキャン", "灯"]);
    assert.match(singleIdea.body, /story\/chapter01\.scn（\^k3fa）/);
    assert.match(singleIdea.body, /修正方法のヒント：『僕』に直す/);

    const bundleIdea = impactFindingsBundleToIdea("灯", findings);
    assert.equal(bundleIdea.title, "灯の設定変更・影響範囲メモ（3件）");
    assert.match(bundleIdea.body, /1\. \[シーン \/ 矛盾\]/);
    assert.match(bundleIdea.body, /3\. \[伏線 \/ 補足\]/);
  });

  it("tri-review regressions: stable diff refs, cross-entry guard, undo ID removal, type alignment, memo keys, and historyStatus", () => {
    // 1. manual モードは毎回同一の EMPTY_DIFFS 参照を返す（無限 IPC ループ防止）。
    const m1 = resolveImpactDiffs({
      entryPath: "bible/entries/character/akari.md",
      source: "manual",
      dryRunDiffs: null,
      lastAdoptDiffs: EMPTY_DIFFS,
      scopeEntryPath: "bible/entries/character/akari.md",
      scopeDiffs: [{ key: "want", before: "a", after: "b" }],
    });
    const m2 = resolveImpactDiffs({
      entryPath: "bible/entries/character/akari.md",
      source: "manual",
      dryRunDiffs: null,
      lastAdoptDiffs: EMPTY_DIFFS,
      scopeEntryPath: "bible/entries/character/akari.md",
      scopeDiffs: [{ key: "want", before: "a", after: "b" }],
    });
    assert.equal(m1.explicitDiffs, EMPTY_DIFFS);
    assert.equal(m1.explicitDiffs, m2.explicitDiffs);
    assert.equal(m1.activeDiffs, EMPTY_DIFFS);
    assert.equal(m1.waitingScope, false);

    // 2. 別キャラの古い scope は同期的に遮断し、差分取得待ち状態にする。
    const stale = resolveImpactDiffs({
      entryPath: "bible/entries/character/tsumugi.md",
      source: "recent",
      dryRunDiffs: null,
      lastAdoptDiffs: EMPTY_DIFFS,
      scopeEntryPath: "bible/entries/character/akari.md",
      scopeDiffs: [{ key: "want", before: "akari-only", after: "changed" }],
    });
    assert.equal(stale.waitingScope, true);
    assert.deepEqual(stale.activeDiffs, []);

    // 3. 指定 ID の Undo だけを削除し、重複削除・削除済みパスの剪定を安全に行う。
    const rec1: EntryUndoRecord = {
      id: 1,
      entryPath: "bible/entries/character/akari.md",
      label: "1",
      changes: [],
      priorProvenance: [],
      diffs: [],
      snapshotFile: null,
    };
    const rec2: EntryUndoRecord = { ...rec1, id: 2, label: "2" };
    let map = pushEntryUndo(pushEntryUndo({}, rec1), rec2);
    map = removeEntryUndoById(map, "bible/entries/character/akari.md", 2);
    assert.deepEqual(
      map["bible/entries/character/akari.md"]?.map((r) => r.id),
      [1],
    );
    // すでに消した ID を再度消しても残りの 1 を誤削除しない。
    map = removeEntryUndoById(map, "bible/entries/character/akari.md", 2);
    assert.deepEqual(
      map["bible/entries/character/akari.md"]?.map((r) => r.id),
      [1],
    );
    const pruned = pruneEntryRecordMap(
      {
        "bible/entries/character/akari.md": "keep",
        "bible/entries/character/deleted.md": "drop",
      },
      new Set(["bible/entries/character/akari.md"]),
    );
    assert.deepEqual(pruned, { "bible/entries/character/akari.md": "keep" });

    // 4. 非文字列 longtext への append 抑止・multiselect 選択肢検査・空→空ドライラン除外。
    const longtextDef: FieldDef = {
      key: "speech",
      label: "口調",
      type: "longtext",
      kind: { kind: "longtext" },
      options: [],
    };
    const multiDef: FieldDef = {
      key: "tags",
      label: "属性",
      type: "multiselect",
      kind: { kind: "multiselect" },
      options: ["明", "暗"],
    };
    const fMap = new Map<string, FieldDef>([
      [longtextDef.key, longtextDef],
      [multiDef.key, multiDef],
    ]);
    assert.deepEqual(adoptModesForField("speech", longtextDef, 123, "追記"), [
      "replace",
    ]);
    assert.equal(isFieldCompatibleWithType("tags", ["明"], fMap), true);
    assert.equal(isFieldCompatibleWithType("tags", ["不正"], fMap), false);
    const dryDiffs = buildDryRunDiffs(
      [
        { key: "speech", value: "追記", mode: "append" },
        { key: BODY_KEY, value: "", mode: "replace" },
      ],
      (k) => (k === "speech" ? 123 : ""),
    );
    assert.deepEqual(dryDiffs, []);

    // 5. メモ保存キーは元のインデックス基準で衝突せず、未解決行IDはメモに注記を残す。
    assert.notEqual(impactFindingMemoKey(7, 0), impactFindingMemoKey(7, 1));
    const unresolvedLineFinding: ImpactFinding = {
      target_kind: "scene",
      target_id: "s010",
      target_label: "s010「屋上」",
      file: "story/chapter01.scn",
      span: [0, 10],
      line: "zzzz99",
      severity: "warning",
      message: "行IDだけ見つからない",
      suggestion: null,
      unresolved: true,
    };
    const unresolvedIdea = impactFindingToIdea("灯", unresolvedLineFinding);
    assert.match(unresolvedIdea.body, /行ID \^zzzz99 は未解決・シーン先頭/);

    // 6. historyStatus は unread を持つ空結果を読取失敗として区別する。
    const baseOk: Extract<RunResult, { readonly kind: "ok" }> = {
      kind: "ok",
      run: 1,
      scene: null,
      summary: null,
      summaryProblem: null,
      proposals: [],
      written: null,
      wroteOk: true,
      model: "m",
      branches: [],
      skeleton: [],
      ideas: [],
      ideaCandidates: [],
      fields: [],
      created: [],
      notes: [],
      fieldCandidates: [],
      entryQuestions: [],
      dialogue: null,
      impactFindings: [],
      unread: ["壊れた応答"],
      tokens: "100",
    };
    assert.equal(
      historyStatus(baseOk, 0, "impact_findings"),
      "影響の指摘を読めません",
    );
    assert.equal(
      historyStatus({ ...baseOk, unread: [] }, 0, "impact_findings"),
      "影響の矛盾なし",
    );
  });

  it("supports T5-06 multi-type aspect presets, custom fallback, dialogue gating, and relationship speaker resolution", () => {
    assert.equal(supportsDialogue("character", "character"), true);
    assert.equal(supportsDialogue("relationship", "character"), true);
    assert.equal(supportsDialogue("foreshadow", "character"), false);
    assert.equal(supportsDialogue("world_rule", "character"), false);
    assert.equal(supportsDialogue("actor", "actor"), true);

    // 伏線（foreshadow）の型別プリセット。
    const fsFields: FieldDef[] = [
      {
        key: "setup",
        label: "仕込み",
        type: "list<ref<scene>>",
        kind: { kind: "list", item: { kind: "ref", target: "scene" } },
        options: [],
      },
      {
        key: "payoff",
        label: "回収",
        type: "ref<scene>",
        kind: { kind: "ref", target: "scene" },
        options: [],
      },
      {
        key: "hint",
        label: "仕込む内容",
        type: "longtext",
        kind: { kind: "longtext" },
        options: [],
      },
      {
        key: "truth",
        label: "明かすこと",
        type: "longtext",
        kind: { kind: "longtext" },
        options: [],
      },
    ];
    const fsAspects = availableAspects(fsFields, "foreshadow");
    assert.deepEqual(
      fsAspects.map((a) => a.id),
      ["core", "placement"],
    );
    assert.deepEqual(fsAspects[0]?.matchedKeys, ["hint", "truth"]);

    // ユーザー独自型でも自動プリセット（主な項目・詳細・本文）を生成する。
    const customFields: FieldDef[] = [
      {
        key: "rank",
        label: "階級",
        type: "text",
        kind: { kind: "text" },
        options: [],
      },
      {
        key: "lore",
        label: "伝承",
        type: "longtext",
        kind: { kind: "longtext" },
        options: [],
      },
    ];
    const customAspects = availableAspects(customFields, "magic_guild");
    assert.deepEqual(
      customAspects.map((a) => a.id),
      ["main", "details"],
    );
    assert.deepEqual(customAspects[0]?.matchedKeys, ["rank"]);
    assert.deepEqual(customAspects[1]?.matchedKeys, ["lore", BODY_KEY]);

    // 関係エントリ（relationship）から参照キャラクターを定義順に抽出・重複除去する。
    const relFields: FieldDef[] = [
      {
        key: "from",
        label: "人物",
        type: "ref<character>",
        kind: { kind: "ref", target: "character" },
        options: [],
      },
      {
        key: "to",
        label: "相手",
        type: "ref<character>",
        kind: { kind: "ref", target: "character" },
        options: [],
      },
    ];
    const chars = [
      { id: "akari", name: "灯", path: "bible/entries/character/akari.md" },
      { id: "minato", name: "湊", path: "bible/entries/character/minato.md" },
    ];
    const resolved = relationshipCharactersOf(
      relFields,
      { from: "akari", to: "minato" },
      chars,
    );
    assert.deepEqual(
      resolved.map((c) => c.id),
      ["akari", "minato"],
    );
    const sameRef = relationshipCharactersOf(
      relFields,
      { from: "akari", to: "akari" },
      chars,
    );
    assert.deepEqual(
      sameRef.map((c) => c.id),
      ["akari"],
    );
  });

  it("builds T5-05 impact-to-fix requests for scene, entry, and synopsis findings and isolates caches", () => {
    const diffs = [
      { key: "first_person", before: "わたし", after: "ぼく" },
    ] as const;

    const sceneFinding: ImpactFinding = {
      target_kind: "scene",
      target_id: "s010",
      target_label: "s010「放課後」",
      file: "story/chapter01.scn",
      span: [0, 20],
      line: "a1b5",
      severity: "error",
      message: "一人称が旧設定のまま",
      suggestion: "ぼくへ変える",
      unresolved: false,
    };
    assert.equal(impactFixKindOf(sceneFinding), "scene");
    const sceneReq = buildImpactFixSceneRequest({
      entry: "bible/entries/character/akari.md",
      diffs,
      changeSummary: "一人称変更",
      finding: sceneFinding,
    });
    assert.deepEqual(JSON.parse(sceneReq), {
      kind: "impact_fix_scene",
      entry: "bible/entries/character/akari.md",
      diffs: [{ key: "first_person", before: "わたし", after: "ぼく" }],
      change_summary: "一人称変更",
      scene: "s010",
      line: "a1b5",
      message: "一人称が旧設定のまま",
      suggestion: "ぼくへ変える",
    });

    // 未解決（unresolved: true）のシーン指摘も含め、未解決指摘は誤修正防止のため fail-closed で拒否する。
    const lineUnresolvedScene: ImpactFinding = {
      ...sceneFinding,
      line: "zzzz",
      unresolved: true,
    };
    assert.equal(impactFixKindOf(lineUnresolvedScene), null);
    assert.equal(
      JSON.parse(
        buildImpactFixSceneRequest({
          entry: "bible/entries/character/akari.md",
          diffs,
          changeSummary: "",
          finding: lineUnresolvedScene,
        }),
      ).line,
      null,
    );

    // 未解決の非シーン指摘は修正案を作れない（fail-closed）。
    const unresolvedEntry: ImpactFinding = {
      target_kind: "foreshadow",
      target_id: "missing",
      target_label: "不明",
      file: null,
      span: null,
      line: null,
      severity: "warning",
      message: "未解決",
      suggestion: null,
      unresolved: true,
    };
    assert.equal(impactFixKindOf(unresolvedEntry), null);

    // 他エントリ指摘は source_entry 付きの overhaul リクエストになり通常キャッシュと分離される。
    const entryFinding: ImpactFinding = {
      target_kind: "foreshadow",
      target_id: "hairpin",
      target_label: "髪留め",
      file: "bible/entries/foreshadow/hairpin.md",
      span: null,
      line: null,
      severity: "warning",
      message: "持ち主の設定とずれている",
      suggestion: "真相を合わせる",
      unresolved: false,
    };
    assert.equal(impactFixKindOf(entryFinding), "entry");
    const entryReq = buildImpactFixEntryRequest({
      sourceEntry: "bible/entries/character/akari.md",
      sourceName: "灯",
      diffs,
      changeSummary: "設定変更",
      finding: entryFinding,
    });
    assert.equal(isImpactFixOverhaulRequest(entryReq), true);
    assert.equal(
      isImpactFixOverhaulRequest(
        buildOverhaulRequest({
          entry: "bible/entries/character/akari.md",
          direction: "通常見直し",
          keepKeys: [],
        }),
      ),
      false,
    );

    // あらすじ指摘は impact_fix: true 付きの plot_sync リクエストになりプロット画面と分離される。
    const synFinding: ImpactFinding = {
      target_kind: "synopsis",
      target_id: "akari",
      target_label: "灯ルート",
      file: "plot/akari.md",
      span: null,
      line: null,
      severity: "warning",
      message: "あらすじの動機が古い",
      suggestion: "新しい葛藤に書き直す",
      unresolved: false,
    };
    assert.equal(impactFixKindOf(synFinding), "synopsis");
    const synReq = buildImpactFixSynopsisRequest({
      sourceName: "灯",
      diffs,
      changeSummary: "一人称と動機を変更",
      finding: synFinding,
      fieldLabels: { first_person: "一人称" },
    });
    assert.equal(isImpactFixPlotRequest(synReq), true);
    assert.equal(
      isImpactFixPlotRequest(JSON.stringify({ route: "akari", direction: "" })),
      false,
    );

    // tri-review 回帰：Object.prototype 名の独自型でも availableAspects がクラッシュしないこと。
    const protoAspects = availableAspects(
      [
        {
          key: "summary",
          label: "概要",
          type: "text",
          kind: { kind: "text" },
          options: [],
        },
      ],
      "constructor",
    );
    assert.ok(protoAspects.length > 0);

    // tri-review 回帰：parseImpactScanRequest で凍結差分・補足を復元できること。
    const parsedScan = parseImpactScanRequest(
      JSON.stringify({
        entry: "bible/entries/character/akari.md",
        diffs,
        change_summary: "一人称を変更",
      }),
    );
    assert.deepEqual(parsedScan, { diffs, changeSummary: "一人称を変更" });
    assert.equal(parseImpactScanRequest("invalid json"), null);

    // tri-review 回帰：複数ステップで採用したシーン修正の Undo を 1 回の原子的復元へ合成し、最古の出自を保持すること。
    const mergedUndo = mergeStoryUndoSteps([
      {
        changes: [
          {
            path: "story/01.scn",
            before: "T0",
            after: "T1",
          },
        ],
        priorLineProvenance: [
          { line: "a1b3", origin: null, task: "", model: "" },
        ],
      },
      {
        changes: [
          {
            path: "story/01.scn",
            before: "T1",
            after: "T2",
          },
        ],
        priorLineProvenance: [
          { line: "a1b3", origin: "ai", task: "impact_fix_scene", model: "m" },
          { line: "a1b4", origin: "ai-edited", task: "rephrase", model: "m0" },
        ],
      },
    ]);
    assert.deepEqual(mergedUndo.changes, [
      { path: "story/01.scn", before: "T0", after: "T2" },
    ]);
    assert.deepEqual(mergedUndo.priorLineProvenance, [
      { line: "a1b3", origin: null, task: "", model: "" },
      { line: "a1b4", origin: "ai-edited", task: "rephrase", model: "m0" },
    ]);
  });
});
