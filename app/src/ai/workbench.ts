// AI 実行画面（AiScreen）ワークベンチのタスク分類・対象解決ロジック（T5-04、D097）。
// React と DOM に依存させず、ユニットテストで検証する。

import type { CharacterDevTab } from "../bible/CharacterDevPanel.tsx";
import type { AiTask } from "../core/types.ts";
import { isSkeleton, needsScene } from "./model.ts";

/** AI 実行画面の中央ワークベンチで表示する専用面の種類。 */
export type WorkbenchKind =
  | "character"
  | "plot"
  | "brainstorm"
  | "translation"
  | "acting_notes"
  | "standard";

/** 標準タスクのトップバーに出す関連画面への移動ボタンの種類。 */
export type StandardNavTarget = "scene" | "concept" | "bible" | "flow" | null;

/** 専用ワークベンチのアダプタに実際に紐付いているタスク ID 集合（カスタムタスクの誤上書きを防ぐ）。 */
export interface BoundWorkbenchTasks {
  readonly character: ReadonlySet<string>;
  readonly plot: ReadonlySet<string>;
  readonly brainstorm: string | null;
  readonly translation?: string | null;
  readonly actingNotes?: string | null;
}

/** 構造化リクエスト必須のため AiScreen 汎用単発実行から抑止する組み込みタスク ID（T6-06、D103）。 */
export const STANDALONE_BLOCKED_TASK_IDS: ReadonlySet<string> = new Set([
  "finding_fix_scene",
]);

/** 汎用単発実行で無効化・案内表示すべきタスクの案内文を返す。通常タスクは null。 */
export function standaloneTaskGuide(task: AiTask): string | null {
  if (STANDALONE_BLOCKED_TASK_IDS.has(task.id)) {
    return "このタスクは、AI の指摘カード（口調・設定・表記・分岐など）または検証画面の「修正案を出す」ボタンから実行します。";
  }
  return null;
}

/** 既定の組み込みキャラ・設定深掘りタスク ID。 */
export const DEFAULT_CHARACTER_WORKBENCH_IDS: ReadonlySet<string> = new Set([
  "character_candidates",
  "character_questions",
  "character_from_answers",
  "character_dialogue",
  "character_dialogue_reflect",
  "character_overhaul",
  "character_impact_scan",
  "impact_fix_scene",
]);

/** 既定の組み込みプロットワークベンチタスク ID。 */
export const DEFAULT_PLOT_WORKBENCH_IDS: ReadonlySet<string> = new Set([
  "draft_plot",
  "plot_sync",
  "plot_alternatives",
  "plot_review",
]);

export const DEFAULT_BOUND_WORKBENCH_TASKS: BoundWorkbenchTasks = {
  character: DEFAULT_CHARACTER_WORKBENCH_IDS,
  plot: DEFAULT_PLOT_WORKBENCH_IDS,
  brainstorm: "idea_brainstorm",
  translation: "translate_scene",
  actingNotes: "acting_notes",
};

/**
 * タスク定義から、AiScreen 中央領域で直接実行・比較・採用するワークベンチ種別を決める。
 * `bound` で実際に専用アダプタへ紐付いたタスク ID だけを専用ワークベンチへ振り分け、
 * ユーザーが定義した別 ID のカスタムタスクは `"standard"` として自身のプロンプト・接続先で実行できるようにする。
 */
export function workbenchKind(
  task: AiTask,
  bound: BoundWorkbenchTasks = DEFAULT_BOUND_WORKBENCH_TASKS,
): WorkbenchKind {
  if (bound.character.has(task.id)) return "character";
  if (bound.plot.has(task.id)) return "plot";
  if (bound.brainstorm !== null && task.id === bound.brainstorm) {
    return "brainstorm";
  }
  if (task.level !== "auto" && task.output === "translations") {
    return "translation";
  }
  if (task.level !== "auto" && task.output === "acting_notes") {
    return "acting_notes";
  }
  return "standard";
}

/** キャラ深掘り系タスクを選んだときに開くサブタブを決める。 */
export function characterTabForTask(task: AiTask): CharacterDevTab {
  if (task.id === "character_overhaul") return "overhaul";
  if (
    task.id === "character_impact_scan" ||
    task.id === "impact_fix_scene" ||
    task.output === "impact_findings"
  ) {
    return "impact";
  }
  if (
    task.id === "character_questions" ||
    task.id === "character_from_answers" ||
    task.output === "entry_questions"
  ) {
    return "questions";
  }
  if (
    task.id === "character_dialogue" ||
    task.id === "character_dialogue_reflect" ||
    task.output === "dialogue"
  ) {
    return "dialogue";
  }
  return "candidates";
}

/** 標準タスクのトップ対象バーに出す関連画面ジャンプ種別。 */
export function standardNavTarget(task: AiTask): StandardNavTarget {
  if (needsScene(task)) return "scene";
  if (isSkeleton(task) || task.output === "proposals") return "flow";
  if (task.output === "entries") return "bible";
  if (
    task.output === "concept" ||
    task.output === "ideas" ||
    task.id === "concept_questions"
  ) {
    return "concept";
  }
  return null;
}

/** 一覧から有効な選択キーを解決する（未選択や削除後は先頭へフォールバック）。 */
export function resolveTargetKey<T>(
  items: readonly T[],
  selectedKey: string | null,
  keyOf: (item: T) => string,
): string | null {
  if (items.length === 0) return null;
  if (selectedKey !== null && items.some((i) => keyOf(i) === selectedKey)) {
    return selectedKey;
  }
  const first = items[0];
  return first === undefined ? null : keyOf(first);
}
