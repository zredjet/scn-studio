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
  buildQuestionsRequest,
  candidateFieldKey,
  defaultBatchAdoptMode,
  dialogueToIdea,
  editableTypeFields,
  findExactCharacterTask,
  isEmptyFieldValue,
  isFieldCompatibleWithType,
  isListSubset,
  parseDialogueReflectSource,
  parseDialogueRequestMeta,
  pendingCandidateFields,
  questionToIdea,
  requestEntryPath,
  requestKind,
  resolveAspectKeys,
  valuesEqual,
} from "../src/bible/characterDev.ts";
import { BODY_KEY } from "../src/bible/origin.ts";
import type {
  AiTask,
  AiTaskInfo,
  FieldCandidate,
  FieldDef,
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
  });
});
