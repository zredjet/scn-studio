// 章・ルート・作品全体の一括バッチ AI 点検パネル（進捗・キャッシュ効率・途中再開・集約指摘 → 1 クリック修正案。T6-10、D104）。

import { useEffect, useMemo, useRef, useState } from "react";
import type {
  AiBatchActiveRun,
  AiBatchCheckpoint,
  AiBatchOptions,
  AiBatchPlan,
  AiBatchProgressEvent,
  AiBatchScope,
  AiResolvedBatchFinding,
  AiTaskInfo,
  SceneSummary,
} from "../core/types.ts";
import type { AiAdoptAdapter } from "./adoptTypes.ts";
import {
  batchCacheHitPercent,
  batchScopeLabel,
  buildBatchFindingImport,
  checkpointStats,
  classifyBatchTask,
  filterBatchFindings,
  isBatchTaskAllowedForScope,
} from "./batch.ts";
import { FindingFixDrawer } from "./FindingFixDrawer.tsx";
import {
  optionsForAiFinding,
  type PersistentUndoRecord,
} from "./findingFix.ts";
import {
  AUTO_REPAIR_CONFIRM_NOTE,
  ROLE_LABEL,
  routeNames,
  SEVERITY_LABEL,
  tokensText,
} from "./model.ts";
import { formatBatchKindRunningMessage } from "./production.ts";

const DEFAULT_BATCH_TASK_IDS = ["tone_check", "setting_check", "wording_check"];

interface Props {
  readonly tasks: readonly AiTaskInfo[];
  readonly chapters: readonly string[];
  readonly scenes: readonly SceneSummary[];
  readonly loading: boolean;
  readonly planning: boolean;
  readonly running: boolean;
  readonly error: string | null;
  readonly notice: string | null;
  readonly checkpoint: AiBatchCheckpoint | null;
  readonly findings: readonly AiResolvedBatchFinding[];
  readonly problem: string | null;
  readonly gitignoreWarning: string | null;
  readonly activeElsewhere: AiBatchActiveRun | null;
  readonly pendingPlan: AiBatchPlan | null;
  readonly progress: AiBatchProgressEvent | null;
  readonly onPlanAndRun: (params: {
    readonly scope: AiBatchScope;
    readonly taskIds: readonly string[];
    readonly options: AiBatchOptions;
    readonly resume: boolean;
    readonly previewOnly?: boolean;
  }) => void;
  readonly onConfirmPlan: () => void;
  readonly onDismissPlan: () => void;
  readonly onCancel: () => void;
  readonly onClear: () => void;
  readonly onReload?: () => void;
  readonly adopt: AiAdoptAdapter;
}

export function BatchInspectPanel({
  tasks,
  chapters,
  scenes,
  loading,
  planning,
  running,
  error,
  notice,
  checkpoint,
  findings,
  problem,
  gitignoreWarning,
  activeElsewhere,
  pendingPlan,
  progress,
  onPlanAndRun,
  onConfirmPlan,
  onDismissPlan,
  onCancel,
  onClear,
  onReload,
  adopt,
}: Props) {
  const routes = useMemo(() => routeNames(scenes), [scenes]);
  const [scopeKind, setScopeKind] = useState<AiBatchScope["kind"]>("chapter");
  const [chapter, setChapter] = useState<string>(() => chapters[0] ?? "");
  const [route, setRoute] = useState<string>("");
  const [includeCommon, setIncludeCommon] = useState(false);
  const [skipStubs, setSkipStubs] = useState(true);
  const [skipFreshSummaries, setSkipFreshSummaries] = useState(true);

  const eligibleTasks = useMemo(
    () => tasks.filter((t) => classifyBatchTask(t.task) !== "not_eligible"),
    [tasks],
  );

  const initializedTasksRef = useRef(eligibleTasks.length > 0);
  const [selectedTaskIds, setSelectedTaskIds] = useState<readonly string[]>(
    () => {
      const defaults = eligibleTasks
        .filter((t) => DEFAULT_BATCH_TASK_IDS.includes(t.task.id))
        .map((t) => t.task.id);
      return defaults.length > 0
        ? defaults
        : eligibleTasks[0] !== undefined
          ? [eligibleTasks[0].task.id]
          : [];
    },
  );

  // 章・タスク一覧が後から届いたときの補完。
  useEffect(() => {
    const first = chapters[0];
    if (first !== undefined && !chapters.includes(chapter)) {
      setChapter(first);
    }
  }, [chapters, chapter]);

  useEffect(() => {
    const firstTask = eligibleTasks[0];
    if (!initializedTasksRef.current && firstTask !== undefined) {
      initializedTasksRef.current = true;
      const defaults = eligibleTasks
        .filter((t) => DEFAULT_BATCH_TASK_IDS.includes(t.task.id))
        .map((t) => t.task.id);
      setSelectedTaskIds(defaults.length > 0 ? defaults : [firstTask.task.id]);
    }
  }, [eligibleTasks]);

  const currentScope: AiBatchScope = useMemo(() => {
    if (scopeKind === "chapter") {
      return { kind: "chapter", file: chapter };
    }
    if (scopeKind === "route") {
      return {
        kind: "route",
        route: route === "" ? null : route,
        include_common: route !== "" && includeCommon,
      };
    }
    return { kind: "project" };
  }, [scopeKind, chapter, route, includeCommon]);

  // スコープ変更時に非対応タスク（project_batch）のチェックを外す。
  const effectiveSelectedTaskIds = useMemo(
    () =>
      selectedTaskIds.filter((id) => {
        const info = eligibleTasks.find((t) => t.task.id === id);
        return (
          info !== undefined &&
          isBatchTaskAllowedForScope(info.task, currentScope)
        );
      }),
    [selectedTaskIds, eligibleTasks, currentScope],
  );

  const toggleTask = (id: string) => {
    setSelectedTaskIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  // 集約指摘フィルタ＆却下＆Undo 状態
  const [severityFilter, setSeverityFilter] = useState<
    "all" | "error" | "warning" | "info"
  >("all");
  const [taskFilter, setTaskFilter] = useState<string>("all");
  const [chapterFilter, setChapterFilter] = useState<string>("all");
  const [hideStale, setHideStale] = useState(false);
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [undo, setUndo] = useState<PersistentUndoRecord | null>(null);
  const [undoBusy, setUndoBusy] = useState(false);
  const [localNotice, setLocalNotice] = useState<string | null>(null);

  useEffect(() => {
    void checkpoint?.batch_id;
    setDismissed(new Set());
  }, [checkpoint?.batch_id]);

  const filteredFindings = useMemo(
    () =>
      filterBatchFindings(
        findings,
        {
          severity: severityFilter,
          taskId: taskFilter,
          chapter: chapterFilter,
          hideStale,
        },
        dismissed,
      ),
    [findings, severityFilter, taskFilter, chapterFilter, hideStale, dismissed],
  );

  const findingTasks = useMemo(() => {
    const map = new Map<string, string>();
    for (const f of findings) {
      if (!map.has(f.task_id)) map.set(f.task_id, f.task_name);
    }
    return [...map.entries()];
  }, [findings]);

  const findingChapters = useMemo(() => {
    const set = new Set<string>();
    for (const f of findings) {
      if (f.resolved.finding.file !== null) set.add(f.resolved.finding.file);
    }
    return [...set].sort();
  }, [findings]);

  const cpStats = checkpoint !== null ? checkpointStats(checkpoint) : null;
  const failedItems = useMemo(
    () =>
      checkpoint !== null
        ? Object.values(checkpoint.items).filter(
            (item) => item.status.kind === "failed",
          )
        : [],
    [checkpoint],
  );

  const busy = running || planning;
  const canStartNew =
    !busy &&
    activeElsewhere === null &&
    effectiveSelectedTaskIds.length > 0 &&
    (scopeKind !== "chapter" || chapter !== "");

  const handleImportAll = () => {
    const { records, replaceKeys } = buildBatchFindingImport(
      checkpoint,
      findings,
      dismissed,
    );
    adopt.onImportFindings(records, replaceKeys);
    setLocalNotice(
      `集約指摘 ${records.length} 件をエディタへ反映しました（問題解消シーンの古いマークも更新）`,
    );
  };

  const handleUndo = async () => {
    if (undo === null) return;
    setUndoBusy(true);
    setLocalNotice(null);
    try {
      const err = await adopt.findingFix.onUndoRecord(undo);
      if (err !== null) setLocalNotice(err);
      else {
        setUndo(null);
        setLocalNotice("直前の修正を取り消しました");
      }
    } finally {
      setUndoBusy(false);
    }
  };

  return (
    <div className="ai-batch-view">
      {gitignoreWarning !== null && (
        <p className="notice notice-warn">{gitignoreWarning}</p>
      )}
      {activeElsewhere !== null && !running && (
        <p className="notice notice-warn">
          {formatBatchKindRunningMessage(activeElsewhere)}
        </p>
      )}
      {problem !== null && (
        <div className="notice notice-warn ai-history-corrupt">
          <span>{problem}</span>
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy || activeElsewhere !== null}
            onClick={onClear}
          >
            チェックポイントを消去して修復
          </button>
        </div>
      )}

      <section className="ai-batch-setup" aria-label="一括バッチ点検の設定">
        <div className="ai-batch-scope-row">
          <div
            className="ai-batch-scope-tabs"
            role="radiogroup"
            aria-label="点検範囲"
          >
            {(
              [
                ["chapter", "章単位"],
                ["route", "ルート単位"],
                ["project", "作品全体"],
              ] as const
            ).map(([k, label]) => (
              <label key={k} className="ai-batch-radio">
                <input
                  type="radio"
                  name="batch-scope"
                  checked={scopeKind === k}
                  disabled={busy}
                  onChange={() => setScopeKind(k)}
                />
                <span>{label}</span>
              </label>
            ))}
          </div>

          {scopeKind === "chapter" && (
            <select
              className="select"
              aria-label="対象の章"
              value={chapter}
              disabled={busy}
              onChange={(e) => setChapter(e.target.value)}
            >
              {chapters.map((ch) => (
                <option key={ch} value={ch}>
                  {ch}
                </option>
              ))}
            </select>
          )}

          {scopeKind === "route" && (
            <div className="ai-batch-route-opts">
              <select
                className="select"
                aria-label="対象のルート"
                value={route}
                disabled={busy}
                onChange={(e) => setRoute(e.target.value)}
              >
                <option value="">共通ルート（route 未指定）</option>
                {routes.map((r) => (
                  <option key={r} value={r}>
                    {r}
                  </option>
                ))}
              </select>
              {route !== "" && (
                <label className="ai-allow">
                  <input
                    type="checkbox"
                    checked={includeCommon}
                    disabled={busy}
                    onChange={(e) => setIncludeCommon(e.target.checked)}
                  />
                  <span>共通シーンも含める</span>
                </label>
              )}
            </div>
          )}
        </div>

        <div className="ai-batch-tasks">
          <span className="t-small t-2">実行する点検・要約タスク</span>
          <div className="ai-batch-task-grid">
            {eligibleTasks.map((info) => {
              const kind = classifyBatchTask(info.task);
              const allowed = isBatchTaskAllowedForScope(
                info.task,
                currentScope,
              );
              const checked =
                allowed && effectiveSelectedTaskIds.includes(info.task.id);
              return (
                <label
                  key={info.task.id}
                  className={
                    allowed
                      ? "ai-batch-task-chip"
                      : "ai-batch-task-chip is-disabled"
                  }
                >
                  <input
                    type="checkbox"
                    checked={checked}
                    disabled={busy || !allowed}
                    onChange={() => toggleTask(info.task.id)}
                  />
                  <span>{info.task.name}</span>
                  {kind === "project_batch" && (
                    <span className="tag">作品全体のみ</span>
                  )}
                  {info.effective_role != null && (
                    <span className="tag tag-ai">
                      {ROLE_LABEL[info.effective_role]}
                    </span>
                  )}
                  {info.connection !== null && (
                    <span className="t-caption t-3">
                      {info.connection.name}
                    </span>
                  )}
                </label>
              );
            })}
          </div>
        </div>

        <div className="ai-batch-options">
          <label className="ai-allow">
            <input
              type="checkbox"
              checked={skipStubs}
              disabled={busy}
              onChange={(e) => setSkipStubs(e.target.checked)}
            />
            <span>未執筆スタブシーンを除外する</span>
          </label>
          <label className="ai-allow">
            <input
              type="checkbox"
              checked={skipFreshSummaries}
              disabled={busy}
              onChange={(e) => setSkipFreshSummaries(e.target.checked)}
            />
            <span>シーン要約は最新キャッシュ済みをスキップする</span>
          </label>
        </div>

        <div className="ai-actions">
          {running ? (
            <button type="button" className="btn btn-sm" onClick={onCancel}>
              一括点検をキャンセル
            </button>
          ) : (
            <>
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={!canStartNew}
                onClick={() =>
                  onPlanAndRun({
                    scope: currentScope,
                    taskIds: effectiveSelectedTaskIds,
                    options: {
                      skip_stubs: skipStubs,
                      skip_fresh_summaries: skipFreshSummaries,
                    },
                    resume: false,
                  })
                }
              >
                {planning ? "計画を作成中…" : "一括点検を実行"}
              </button>
              <button
                type="button"
                className="btn btn-sm"
                disabled={!canStartNew}
                onClick={() =>
                  onPlanAndRun({
                    scope: currentScope,
                    taskIds: effectiveSelectedTaskIds,
                    options: {
                      skip_stubs: skipStubs,
                      skip_fresh_summaries: skipFreshSummaries,
                    },
                    resume: false,
                    previewOnly: true,
                  })
                }
              >
                計画を確認
              </button>
              {checkpoint !== null && (
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={busy || activeElsewhere !== null}
                  onClick={() =>
                    onPlanAndRun({
                      scope: checkpoint.scope,
                      taskIds: checkpoint.task_ids,
                      options: checkpoint.options,
                      resume: true,
                    })
                  }
                >
                  前回の設定で再開（完了済みスキップ）
                </button>
              )}
              {checkpoint !== null && (
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={busy || activeElsewhere !== null}
                  onClick={onClear}
                >
                  結果をクリア
                </button>
              )}
              {onReload !== undefined && (
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={loading || busy}
                  onClick={onReload}
                >
                  更新
                </button>
              )}
            </>
          )}
        </div>
      </section>

      {error !== null && <p className="notice notice-warn">{error}</p>}
      {notice !== null && <p className="notice">{notice}</p>}
      {localNotice !== null && <p className="notice">{localNotice}</p>}

      {pendingPlan !== null && (
        <div className="ai-confirm">
          <p>
            <strong>一括点検の実行計画</strong>（
            {batchScopeLabel(pendingPlan.scope)}）
          </p>
          <p className="t-small t-2">
            全 {pendingPlan.total_jobs} ジョブ · 新規実行 {pendingPlan.run_jobs}{" "}
            件 · 完了済み再利用 {pendingPlan.reused_jobs} 件 · 最新要約スキップ{" "}
            {pendingPlan.skipped_fresh_jobs} 件
          </p>
          <div className="ai-batch-plan-tasks">
            {pendingPlan.tasks.map((t) => (
              <div key={t.task_id} className="ai-batch-plan-row t-small">
                <strong>{t.task_name}</strong>
                <span>
                  {t.connection_name} · {t.model}（
                  {t.cloud ? "クラウド" : "ローカル"}）
                </span>
                {t.role !== null && (
                  <span className="tag tag-ai">{ROLE_LABEL[t.role]}</span>
                )}
                {t.fixed_prefix_eligible && (
                  <span className="tag">固定プレフィックス有効</span>
                )}
                <span>
                  実行 {t.run_count} / スキップ {t.skip_count}
                </span>
              </div>
            ))}
          </div>
          {pendingPlan.cloud_confirm_tokens.length > 0 && (
            <p className="notice notice-warn">
              クラウド送信前確認が有効なタスクが含まれています。送信先を確認のうえ実行してください。
            </p>
          )}
          <p className="context-faint ai-prepared-note">
            {AUTO_REPAIR_CONFIRM_NOTE}
          </p>
          <div className="ai-actions">
            {pendingPlan.run_jobs > 0 && (
              <button
                type="button"
                className="btn btn-primary btn-sm"
                onClick={onConfirmPlan}
              >
                確認して実行（{pendingPlan.run_jobs}件）
              </button>
            )}
            <button
              type="button"
              className="btn btn-sm"
              onClick={onDismissPlan}
            >
              閉じる
            </button>
          </div>
        </div>
      )}

      {running && progress !== null && (
        <section className="ai-batch-progress" aria-label="一括点検の進捗">
          <div className="ai-batch-progress-head">
            <strong>
              実行中：{progress.completed} / {progress.total}
            </strong>
            {progress.active_task_id !== null && (
              <span className="t-small t-2">
                {progress.active_task_id}
                {progress.active_scene_id !== null
                  ? ` · ${progress.active_scene_id}`
                  : " · 作品全体"}
              </span>
            )}
            <span className="grow" />
            {batchCacheHitPercent(progress.totals) !== null && (
              <span className="tag tag-ai">
                キャッシュ効率 {batchCacheHitPercent(progress.totals)}%
              </span>
            )}
          </div>
          <progress
            className="ai-batch-bar"
            aria-label="一括点検の進捗"
            value={progress.completed}
            max={Math.max(1, progress.total)}
          />
          <p className="t-caption t-2">{tokensText(progress.totals)}</p>
        </section>
      )}

      {checkpoint !== null && cpStats !== null && (
        <section className="ai-batch-summary" aria-label="一括点検の結果サマリ">
          <div className="ai-batch-summary-head">
            <strong>前回の結果：{batchScopeLabel(checkpoint.scope)}</strong>
            <span className="tag">完了 {cpStats.done}</span>
            {cpStats.skipped > 0 && (
              <span className="tag">スキップ {cpStats.skipped}</span>
            )}
            {cpStats.failed > 0 && (
              <span className="tag tag-warn">失敗 {cpStats.failed}</span>
            )}
            {batchCacheHitPercent(checkpoint.totals) !== null && (
              <span className="tag tag-ai">
                キャッシュ {batchCacheHitPercent(checkpoint.totals)}%
              </span>
            )}
          </div>
          <p className="t-caption t-2">{tokensText(checkpoint.totals)}</p>
          {checkpoint.stopped && (
            <p className="notice notice-warn">停止理由：{checkpoint.stopped}</p>
          )}
          {failedItems.length > 0 && (
            <details className="ai-batch-failed-details">
              <summary className="t-small">
                失敗したジョブ（{failedItems.length}件）
              </summary>
              <ul className="ai-field-cand-list">
                {failedItems.map((item) => (
                  <li key={item.key}>
                    <strong>{item.task_name}</strong>
                    {item.scene_id ? ` · ${item.scene_id}` : " · 作品全体"}：
                    {item.status.kind === "failed" ? item.status.message : ""}
                  </li>
                ))}
              </ul>
            </details>
          )}
        </section>
      )}

      {undo !== null && (
        <div className="notice ai-undo-bar">
          <span>{undo.label}</span>
          <button
            type="button"
            className="btn btn-sm"
            disabled={undoBusy}
            onClick={() => void handleUndo()}
          >
            取り消す
          </button>
        </div>
      )}

      <section className="ai-batch-findings" aria-label="集約された指摘一覧">
        <div className="ai-batch-findings-head">
          <h3 className="h-label">
            集約された指摘（{filteredFindings.length} / {findings.length} 件）
          </h3>
          <span className="grow" />
          {checkpoint !== null && (
            <button
              type="button"
              className="btn btn-sm"
              disabled={running || loading}
              onClick={handleImportAll}
            >
              エディタの表示へ反映
            </button>
          )}
        </div>

        <div className="ai-history-filters">
          <select
            className="select"
            aria-label="重大度で絞り込み"
            value={severityFilter}
            onChange={(e) =>
              setSeverityFilter(
                e.target.value as "all" | "error" | "warning" | "info",
              )
            }
          >
            <option value="all">すべての重大度</option>
            <option value="error">誤り</option>
            <option value="warning">警告</option>
            <option value="info">情報</option>
          </select>
          <select
            className="select"
            aria-label="タスクで絞り込み"
            value={taskFilter}
            onChange={(e) => setTaskFilter(e.target.value)}
          >
            <option value="all">すべてのタスク</option>
            {findingTasks.map(([id, name]) => (
              <option key={id} value={id}>
                {name}
              </option>
            ))}
          </select>
          <select
            className="select"
            aria-label="章で絞り込み"
            value={chapterFilter}
            onChange={(e) => setChapterFilter(e.target.value)}
          >
            <option value="all">すべての章</option>
            {findingChapters.map((ch) => (
              <option key={ch} value={ch}>
                {ch}
              </option>
            ))}
          </select>
          <label className="ai-allow">
            <input
              type="checkbox"
              checked={hideStale}
              onChange={(e) => setHideStale(e.target.checked)}
            />
            <span>本文変更ありを隠す</span>
          </label>
        </div>

        {filteredFindings.length === 0 ? (
          <p className="context-empty">
            {findings.length === 0
              ? loading
                ? "前回の結果を読み込んでいます…"
                : "集約された指摘はありません。"
              : "絞り込み条件に合う指摘がありません。"}
          </p>
        ) : (
          <div className="ai-history-cards">
            {filteredFindings.map(({ item, uiKey }) => {
              const f = item.resolved.finding;
              const sceneSummary =
                f.scene !== null
                  ? (adopt.scenes.find((s) => s.id === f.scene) ?? null)
                  : null;
              const fixPlan = optionsForAiFinding({
                task: item.task_id,
                finding: f,
                sceneSummary,
              });
              return (
                <article key={uiKey} className="ai-result-card ai-finding-card">
                  <div className="ai-finding-head">
                    <span className={`tag tag-${f.severity}`}>
                      {SEVERITY_LABEL[f.severity]}
                    </span>
                    <span className="tag">{item.task_name}</span>
                    {f.scene && <code className="t-caption">{f.scene}</code>}
                    {f.line && <code className="t-caption">^{f.line}</code>}
                    {item.resolved.stale && (
                      <span
                        className="tag tag-warn"
                        title={item.resolved.stale_reason ?? undefined}
                      >
                        本文変更あり
                      </span>
                    )}
                    <span className="grow" />
                    {f.file !== null && (
                      <button
                        type="button"
                        className="btn btn-link btn-sm"
                        onClick={() => adopt.onGoToFinding(f)}
                      >
                        移動
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn btn-link btn-sm"
                      onClick={() =>
                        setDismissed((prev) => new Set(prev).add(uiKey))
                      }
                    >
                      却下
                    </button>
                  </div>
                  <p>{f.message}</p>
                  {item.resolved.stale && item.resolved.stale_reason && (
                    <p className="t-caption t-3">
                      {item.resolved.stale_reason}
                    </p>
                  )}
                  <FindingFixDrawer
                    findingKey={`batch:${checkpoint?.batch_id ?? "cur"}:${uiKey}`}
                    originKind="finding_fix"
                    options={fixPlan.options}
                    blockedReason={fixPlan.blockedReason}
                    fixAi={adopt.findingFix}
                    onUndoRegistered={setUndo}
                  />
                </article>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
