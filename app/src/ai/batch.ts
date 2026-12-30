// 章・ルート・作品全体の一括バッチ AI 点検（T6-10、D104）の純粋ロジック。

import type {
  AiBatchCheckpoint,
  AiBatchScope,
  AiBatchTaskEligibility,
  AiResolvedBatchFinding,
  AiTask,
  AiUsage,
  FindingRecord,
} from "../core/types.ts";

/** タスクが一括バッチ点検に適合するかを分類する（コア `classify_batch_task` と同一規則）。 */
export function classifyBatchTask(task: AiTask): AiBatchTaskEligibility {
  if (task.level === "auto" || task.prompt === null) {
    return "not_eligible";
  }
  if (
    task.id === "finding_fix_scene" ||
    task.id === "impact_fix_scene" ||
    task.id === "concept_questions" ||
    task.id === "plot_review"
  ) {
    return "not_eligible";
  }
  const needsScene = task.context.some(
    (c) => c.kind === "scene" || c.kind === "previous_summaries",
  );
  if (task.id === "thin_branches") {
    return task.output === "findings" && !needsScene
      ? "project_batch"
      : "not_eligible";
  }
  if (
    task.context.some(
      (c) => c.kind === "target_entry" || c.kind === "impact_scope",
    )
  ) {
    return "not_eligible";
  }
  if (task.output === "translations" || task.output === "acting_notes") {
    return "not_eligible";
  }
  if (task.output === "summary" && needsScene) return "scene_batch";
  if (task.output === "findings" && needsScene) return "scene_batch";
  if (task.output === "findings") return "project_batch";
  return "not_eligible";
}

/** 指定スコープでそのタスクを選択できるか（`project_batch` は `project` スコープのみ許可）。 */
export function isBatchTaskAllowedForScope(
  task: AiTask,
  scope: AiBatchScope,
): boolean {
  const kind = classifyBatchTask(task);
  if (kind === "scene_batch") return true;
  if (kind === "project_batch") return scope.kind === "project";
  return false;
}

/** バッチスコープの日本語表記。 */
export function batchScopeLabel(scope: AiBatchScope): string {
  switch (scope.kind) {
    case "chapter":
      return `章：${scope.file}`;
    case "route":
      if (scope.route == null || scope.route === "") {
        return "共通ルート（route 未指定）";
      }
      return scope.include_common
        ? `ルート：${scope.route}（共通含む）`
        : `ルート：${scope.route}`;
    case "project":
      return "作品全体";
  }
}

/** リアルタイムキャッシュヒット率（%）をゼロ除算安全に算出する。 */
export function batchCacheHitPercent(usage: AiUsage): number | null {
  const cached = usage.cached_input_tokens ?? 0;
  if (usage.input_tokens <= 0 || cached <= 0) return null;
  return Math.min(100, Math.round((cached / usage.input_tokens) * 100));
}

export interface BatchFindingFilter {
  readonly severity: "all" | "error" | "warning" | "info";
  readonly taskId: string;
  readonly chapter: string;
  readonly hideStale: boolean;
}

/** 集約指摘の内容ベース一意キー（配列順序変動でも却下・ドロワー識別子がずれない）。 */
export function batchFindingKey(
  item: AiResolvedBatchFinding,
  _index?: number,
): string {
  return `${item.key}\t${item.resolved.finding.line ?? ""}\t${item.resolved.finding.scene ?? ""}\t${item.resolved.finding.message}`;
}

/** 集約指摘を重大度・タスク・章・陳腐化・却下済みに応じて絞り込む。 */
export function filterBatchFindings(
  items: readonly AiResolvedBatchFinding[],
  filter: BatchFindingFilter,
  dismissed: ReadonlySet<string>,
): { readonly item: AiResolvedBatchFinding; readonly uiKey: string }[] {
  const out: {
    readonly item: AiResolvedBatchFinding;
    readonly uiKey: string;
  }[] = [];
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    if (item === undefined) continue;
    const uiKey = batchFindingKey(item, i);
    if (dismissed.has(uiKey)) continue;
    if (
      filter.severity !== "all" &&
      item.resolved.finding.severity !== filter.severity
    ) {
      continue;
    }
    if (filter.taskId !== "all" && item.task_id !== filter.taskId) continue;
    if (
      filter.chapter !== "all" &&
      item.resolved.finding.file !== filter.chapter
    ) {
      continue;
    }
    if (filter.hideStale && item.resolved.stale) continue;
    out.push({ item, uiKey });
  }
  return out;
}

/**
 * バッチ集約指摘をエディタの `FindingRecord[]` へ変換する。
 * 完了済み（`done`）の `findings` ジョブ（指摘 0 件のシーンも含む）をすべて `replaceKeys` に含めることで、
 * 問題が解消されたシーンの古いエディタ指摘を確実に消去する（T6-10、D104）。
 */
export function buildBatchFindingImport(
  checkpoint: AiBatchCheckpoint | null,
  items: readonly AiResolvedBatchFinding[],
  dismissed: ReadonlySet<string>,
): {
  readonly records: FindingRecord[];
  readonly replaceKeys: {
    readonly task: string;
    readonly target: string | null;
  }[];
} {
  const replaceMap = new Map<
    string,
    { readonly task: string; readonly target: string | null }
  >();
  if (checkpoint !== null) {
    for (const rec of Object.values(checkpoint.items)) {
      if (rec.task_output !== "findings" || rec.status.kind !== "done") {
        continue;
      }
      const target = rec.scene_id ?? null;
      replaceMap.set(`${rec.task_id}\0${target ?? ""}`, {
        task: rec.task_id,
        target,
      });
    }
  }
  const records: FindingRecord[] = [];
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    if (item === undefined) continue;
    const uiKey = batchFindingKey(item, i);
    if (dismissed.has(uiKey)) continue;
    const target = item.scene_id ?? null;
    replaceMap.set(`${item.task_id}\0${target ?? ""}`, {
      task: item.task_id,
      target,
    });
    records.push({
      id: `batch:${checkpoint?.batch_id ?? "cur"}:${uiKey}`,
      run: 0,
      task: item.task_id,
      taskName: item.task_name,
      target,
      source: `${item.connection} · ${item.model}`,
      finding: item.resolved.finding,
    });
  }
  return { records, replaceKeys: [...replaceMap.values()] };
}

/** チェックポイントに未完了・失敗・再開可能な項目が残っているか。 */
export function checkpointStats(cp: AiBatchCheckpoint): {
  readonly done: number;
  readonly skipped: number;
  readonly failed: number;
} {
  let done = 0;
  let skipped = 0;
  let failed = 0;
  for (const item of Object.values(cp.items)) {
    if (item.status.kind === "done") done += 1;
    else if (item.status.kind === "skipped") skipped += 1;
    else failed += 1;
  }
  return { done, skipped, failed };
}
