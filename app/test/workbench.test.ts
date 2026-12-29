// AI 実行画面（AiScreen）2 カラム統合ワークベンチの分類・対象解決テスト（T5-04、D097）。

import assert from "node:assert/strict";
import { test } from "node:test";
import {
  characterTabForTask,
  resolveTargetKey,
  standardNavTarget,
  workbenchKind,
} from "../src/ai/workbench.ts";
import type { AiTask } from "../src/core/types.ts";

function taskOf(overrides: Partial<AiTask>): AiTask {
  return {
    id: "custom",
    name: "テストタスク",
    path: "ai/custom.yaml",
    level: "propose",
    model: null,
    branch: null,
    context: [],
    prompt: "prompt",
    output: "findings",
    scope: null,
    checks: [],
    max_iterations: null,
    budget_tokens: null,
    ...overrides,
  };
}

test("workbenchKind：キャラ深掘り・プロット・ネタ出し・標準を正確に振り分ける", () => {
  assert.equal(
    workbenchKind(
      taskOf({ id: "character_candidates", output: "field_candidates" }),
    ),
    "character",
  );
  assert.equal(
    workbenchKind(
      taskOf({ id: "character_questions", output: "entry_questions" }),
    ),
    "character",
  );
  assert.equal(
    workbenchKind(taskOf({ id: "character_dialogue", output: "dialogue" })),
    "character",
  );
  assert.equal(
    workbenchKind(
      taskOf({ id: "character_impact_scan", output: "impact_findings" }),
    ),
    "character",
  );
  // ユーザー定義の別 ID タスクは組み込みアダプタに横取りされず、standard として自身の設定で実行できる。
  assert.equal(
    workbenchKind(
      taskOf({
        id: "custom_entry_task",
        output: "findings",
        context: [{ kind: "target_entry" }],
      }),
    ),
    "standard",
  );
  assert.equal(
    workbenchKind(
      taskOf({
        id: "custom_brainstorm",
        output: "idea_candidates",
      }),
    ),
    "standard",
  );
  assert.equal(
    workbenchKind(taskOf({ id: "draft_plot", output: "plot" })),
    "plot",
  );
  assert.equal(
    workbenchKind(taskOf({ id: "plot_sync", output: "plot" })),
    "plot",
  );
  assert.equal(
    workbenchKind(
      taskOf({ id: "plot_alternatives", output: "plot_candidates" }),
    ),
    "plot",
  );
  assert.equal(
    workbenchKind(
      taskOf({
        id: "plot_review",
        output: "findings",
        context: [{ kind: "plot_order" }],
      }),
    ),
    "plot",
  );
  assert.equal(
    workbenchKind(taskOf({ id: "idea_brainstorm", output: "idea_candidates" })),
    "brainstorm",
  );
  assert.equal(
    workbenchKind(taskOf({ id: "polish", output: "diff" })),
    "standard",
  );
  assert.equal(
    workbenchKind(
      taskOf({ id: "route_skeleton", level: "generate", output: "draft" }),
    ),
    "standard",
  );
  assert.equal(
    workbenchKind(taskOf({ id: "auto_write", level: "auto", output: "diff" })),
    "standard",
  );
});

test("characterTabForTask：キャラ系タスクIDと出力形式から初期サブタブを決める", () => {
  assert.equal(
    characterTabForTask(
      taskOf({ id: "character_candidates", output: "field_candidates" }),
    ),
    "candidates",
  );
  assert.equal(
    characterTabForTask(
      taskOf({ id: "character_questions", output: "entry_questions" }),
    ),
    "questions",
  );
  assert.equal(
    characterTabForTask(
      taskOf({ id: "character_from_answers", output: "field_candidates" }),
    ),
    "questions",
  );
  assert.equal(
    characterTabForTask(
      taskOf({ id: "character_dialogue", output: "dialogue" }),
    ),
    "dialogue",
  );
  assert.equal(
    characterTabForTask(
      taskOf({ id: "character_dialogue_reflect", output: "field_candidates" }),
    ),
    "dialogue",
  );
  assert.equal(
    characterTabForTask(
      taskOf({ id: "character_overhaul", output: "field_candidates" }),
    ),
    "overhaul",
  );
  assert.equal(
    characterTabForTask(
      taskOf({ id: "character_impact_scan", output: "impact_findings" }),
    ),
    "impact",
  );
});

test("standardNavTarget：標準タスクの関連画面ジャンプを判定する", () => {
  assert.equal(
    standardNavTarget(
      taskOf({
        id: "tone_check",
        output: "findings",
        context: [{ kind: "scene" }],
      }),
    ),
    "scene",
  );
  assert.equal(
    standardNavTarget(
      taskOf({ id: "route_skeleton", level: "generate", output: "draft" }),
    ),
    "flow",
  );
  assert.equal(
    standardNavTarget(taskOf({ id: "branch_ideas", output: "proposals" })),
    "flow",
  );
  assert.equal(
    standardNavTarget(taskOf({ id: "draft_entries", output: "entries" })),
    "bible",
  );
  assert.equal(
    standardNavTarget(taskOf({ id: "draft_concept", output: "concept" })),
    "concept",
  );
  assert.equal(
    standardNavTarget(taskOf({ id: "idea_sort", output: "ideas" })),
    "concept",
  );
  assert.equal(
    standardNavTarget(taskOf({ id: "concept_questions", output: "findings" })),
    "concept",
  );
  assert.equal(
    standardNavTarget(taskOf({ id: "auto", level: "auto", output: "diff" })),
    null,
  );
});

test("resolveTargetKey：有効な選択を維持し、削除・未選択時は先頭へフォールバックする", () => {
  const items = [{ id: "a" }, { id: "b" }];
  assert.equal(
    resolveTargetKey(items, "b", (x) => x.id),
    "b",
  );
  assert.equal(
    resolveTargetKey(items, null, (x) => x.id),
    "a",
  );
  assert.equal(
    resolveTargetKey(items, "missing", (x) => x.id),
    "a",
  );
  assert.equal(
    resolveTargetKey<{ readonly id: string }>([], "a", (x) => x.id),
    null,
  );
});
