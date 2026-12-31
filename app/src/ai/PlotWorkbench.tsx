// AI 実行画面のプロット AI ワークベンチ（T5-04、D097）。
// 上部の対象バーでルート（列）と基準シーンを選び、広い中央ペインで PlotAiPanel の
// あらすじ下書き・同期・カードへの分割・カード案・点検・ネタ出しを直接実行・比較・採用できるようにする。

import { useEffect, useMemo, useState } from "react";
import {
  addStub,
  adoptPlotDraft,
  editSceneCard,
  readSynopses,
  restoreFiles,
  writeAiSkeleton,
} from "../core/api.ts";
import type {
  FileChange,
  IrDiagnostic,
  PlotCandidate,
  PriorFieldProvenance,
  SceneSummary,
  Summary,
  Synopsis,
} from "../core/types.ts";
import { type StubAt, StubDialog } from "../graph/FlowEditDialogs.tsx";
import { type PlotAi, PlotAiPanel } from "../graph/PlotAiPanel.tsx";
import {
  buildPlot,
  pushUndo,
  slotText,
  type UndoEntry,
} from "../graph/plot.ts";
import type { FindingFixAi } from "./FindingFixDrawer.tsx";
import { resolveTargetKey } from "./workbench.ts";

interface Props {
  readonly summary: Summary;
  readonly sessionId?: number | null;
  readonly chapters: readonly string[];
  readonly dirtyChapters: ReadonlySet<string>;
  readonly plotVersion: number;
  readonly settingsVersion: number;
  readonly plotAi: PlotAi;
  /** プロット画面と共有する骨格候補の採用済み状態（画面・タスク切替をまたいで保持）。 */
  readonly adoptedSkeleton: {
    readonly run: number;
    readonly ids: ReadonlySet<string>;
  } | null;
  readonly onMarkAdoptedSkeleton: (
    run: number,
    addedIds: readonly string[],
  ) => ReadonlySet<string>;
  readonly onPlotWritten: () => void;
  readonly onIdeasWritten: () => void;
  readonly onStoryWritten: (result: {
    readonly file: string;
    readonly text: string;
    readonly summary: Summary;
    readonly checks: readonly IrDiagnostic[];
  }) => void;
  readonly onOpenScene: (scene: SceneSummary) => void;
  readonly onOpenPlot: (target?: {
    readonly file: string | null;
    readonly route: string | null;
  }) => void;
  readonly findingFix?: FindingFixAi;
}

export function PlotWorkbench({
  summary,
  sessionId = null,
  chapters,
  dirtyChapters,
  plotVersion,
  settingsVersion,
  plotAi,
  adoptedSkeleton,
  onMarkAdoptedSkeleton,
  onPlotWritten,
  onIdeasWritten,
  onStoryWritten,
  onOpenScene,
  onOpenPlot,
  findingFix,
}: Props) {
  const [synopses, setSynopses] = useState<readonly Synopsis[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [reloadSeq, setReloadSeq] = useState(0);
  const [selectedColumn, setSelectedColumn] = useState<string | null>(null);
  const [selectedSceneId, setSelectedSceneId] = useState<string | null>(null);
  const [undo, setUndo] = useState<readonly UndoEntry[]>([]);
  const [undoBusy, setUndoBusy] = useState(false);
  const [undoError, setUndoError] = useState<string | null>(null);
  const [stubOpen, setStubOpen] = useState<{
    readonly at: StubAt;
    readonly expectedScene: string;
    readonly expectedRoute: string | null;
    readonly candidate: PlotCandidate;
  } | null>(null);

  useEffect(() => {
    void plotVersion;
    void settingsVersion;
    void reloadSeq;
    let live = true;
    readSynopses()
      .then((list) => {
        if (!live) return;
        setSynopses(list.synopses);
        setLoadError(null);
      })
      .catch((e: unknown) => {
        if (live) setLoadError(`あらすじを読めませんでした：${String(e)}`);
      });
    return () => {
      live = false;
    };
  }, [plotVersion, settingsVersion, reloadSeq]);

  const plot = useMemo(
    () => buildPlot(summary, { synopses }),
    [summary, synopses],
  );
  const columns = plot.columns;
  const activeKey = resolveTargetKey(columns, selectedColumn, (c) => c.key);
  const activeColumn =
    activeKey === null
      ? null
      : (columns.find((c) => c.key === activeKey) ?? null);

  const scenesById = useMemo(
    () => new Map(summary.scenes.map((s) => [s.id, s])),
    [summary.scenes],
  );

  const columnScenes = useMemo(
    () =>
      activeColumn === null
        ? []
        : summary.scenes.filter(
            (s) => (s.meta.route ?? "") === activeColumn.key,
          ),
    [summary.scenes, activeColumn],
  );

  const activeSceneId = resolveTargetKey(
    columnScenes,
    selectedSceneId,
    (s) => s.id,
  );
  const activeScene =
    activeSceneId === null ? null : (scenesById.get(activeSceneId) ?? null);

  // 共有採用済み ID と現在の実在シーン ID を合算し、すでに本文にある候補を再追加させない。
  const adoptedSet = useMemo(() => {
    const run = plotAi.skeleton.result?.run;
    const merged = new Set<string>(summary.scenes.map((s) => s.id));
    if (run !== undefined && adoptedSkeleton?.run === run) {
      for (const id of adoptedSkeleton.ids) merged.add(id);
    }
    return merged;
  }, [adoptedSkeleton, plotAi.skeleton.result?.run, summary.scenes]);

  const recordUndo = (
    label: string,
    changes: readonly FileChange[] | undefined,
    priorFieldProvenance?: readonly PriorFieldProvenance[],
  ) => {
    if (changes === undefined || changes.length === 0) return;
    setUndo((u) =>
      pushUndo(u, { label, changes, layout: null, priorFieldProvenance }),
    );
    setUndoError(null);
  };

  const undoLast = async () => {
    const last = undo[undo.length - 1];
    if (last === undefined || undoBusy) return;
    setUndoBusy(true);
    setUndoError(null);
    try {
      const result = await restoreFiles(
        last.changes,
        undefined,
        last.priorFieldProvenance,
        sessionId,
      );
      for (const w of result.written) {
        onStoryWritten({
          file: w.file,
          text: w.text,
          summary: result.summary,
          checks: result.checks,
        });
      }
      if (last.changes.some((c) => c.path.startsWith("ideas/"))) {
        onIdeasWritten();
      }
      if (last.changes.some((c) => c.path.startsWith("plot/"))) {
        setReloadSeq((n) => n + 1);
        onPlotWritten();
      }
      setUndo((u) => u.slice(0, -1));
    } catch (e: unknown) {
      setUndoError(`取り消せません（${last.label}）：${String(e)}`);
    } finally {
      setUndoBusy(false);
    }
  };

  if (columns.length === 0 || activeColumn === null) {
    return (
      <div className="ai-workbench-empty">
        {loadError !== null && (
          <p className="notice notice-warn">{loadError}</p>
        )}
        <p className="context-empty">
          プロットの列（ルート）がまだありません。フロー画面のプロット表示であらすじやシーンを追加してください。
        </p>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => onOpenPlot()}
        >
          プロット表示を開く
        </button>
      </div>
    );
  }

  return (
    <div className="ai-workbench">
      {loadError !== null && <p className="notice notice-warn">{loadError}</p>}
      {undoError !== null && <p className="notice notice-warn">{undoError}</p>}
      <div className="ai-workbench-target">
        <label className="ai-scene-select">
          <span>対象のルート</span>
          <select
            className="select"
            value={activeColumn.key}
            onChange={(e) => setSelectedColumn(e.target.value)}
          >
            {columns.map((c) => (
              <option key={c.key} value={c.key}>
                {c.label}
              </option>
            ))}
          </select>
        </label>
        <label className="ai-scene-select">
          <span>基準シーン（カード案用）</span>
          <select
            className="select"
            value={activeSceneId ?? ""}
            disabled={columnScenes.length === 0}
            onChange={(e) =>
              setSelectedSceneId(e.target.value === "" ? null : e.target.value)
            }
          >
            {columnScenes.length === 0 ? (
              <option value="">この列にシーンがありません</option>
            ) : (
              columnScenes.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.id} {s.title}
                </option>
              ))
            )}
          </select>
        </label>
        {undo.length > 0 && (
          <button
            type="button"
            className="btn btn-sm"
            disabled={undoBusy}
            title={undo[undo.length - 1]?.label}
            onClick={() => void undoLast()}
          >
            元に戻す（{undo[undo.length - 1]?.label}）
          </button>
        )}
        <button
          type="button"
          className="btn btn-sm"
          onClick={() =>
            onOpenPlot({
              file: activeColumn.synopsis?.file ?? null,
              route: activeColumn.route,
            })
          }
        >
          プロットで開く
        </button>
      </div>

      {activeColumn.synopsis !== null &&
        activeColumn.synopsis.body.trim() !== "" && (
          <details className="ai-workbench-summary">
            <summary>
              現在のあらすじ（{activeColumn.label} ·{" "}
              {activeColumn.synopsis.file}）
            </summary>
            <p className="ai-workbench-synopsis">
              {activeColumn.synopsis.body}
            </p>
          </details>
        )}

      <div className="ai-workbench-panel">
        <PlotAiPanel
          ai={plotAi}
          columns={columns}
          column={activeColumn.key}
          controlledColumn
          selected={activeScene}
          sceneOf={(id) => scenesById.get(id)}
          adopted={adoptedSet}
          chapters={chapters}
          chapterFor={(column) =>
            [...plot.bands]
              .reverse()
              .find((b) =>
                b.cells.some((c) => c.column === column && c.cards.length > 0),
              )?.file ?? null
          }
          dirtyChapters={dirtyChapters}
          onAdoptPlot={async (draft, taskId, model) => {
            try {
              const written = await adoptPlotDraft(
                draft.route,
                draft.file,
                draft.seen,
                draft.proposed,
                taskId,
                model,
                sessionId,
              );
              if (written.kind === "saved") {
                recordUndo(
                  `あらすじ（${written.file}）を採用`,
                  [
                    {
                      path: written.file,
                      before: written.before,
                      after: written.text,
                    },
                  ],
                  written.prior_provenance != null
                    ? [written.prior_provenance]
                    : undefined,
                );
                setReloadSeq((n) => n + 1);
                onPlotWritten();
                return null;
              }
              return "あらすじが外部で変わっていたので、書きませんでした。もう一度依頼してください";
            } catch (e) {
              return String(e);
            }
          }}
          onAdoptSkeleton={async (scenes, route, file, taskId, run, model) => {
            try {
              const result = await writeAiSkeleton(
                file,
                null,
                scenes,
                route,
                taskId,
                model,
                true,
              );
              if (result.kind === "refused") return result.reason;
              if (result.kind === "conflict") {
                return "章が外部で変わっていたので、書きませんでした";
              }
              onStoryWritten({
                file: result.file,
                text: result.text,
                summary: result.summary,
                checks: result.checks,
              });
              recordUndo(
                `AIのカード（${scenes.length}）を足す`,
                result.changes,
              );
              const ids = onMarkAdoptedSkeleton(
                run,
                scenes.map((s) => s.id),
              );
              const curResult = plotAi.skeleton.result;
              if (
                curResult?.kind === "ok" &&
                curResult.run === run &&
                curResult.skeleton.length > 0 &&
                curResult.skeleton.every((s) => ids.has(s.id))
              ) {
                plotAi.onHide(run);
              }
              return null;
            } catch (e) {
              return String(e);
            }
          }}
          onAddCandidate={(candidate, at, route) => {
            const sc = scenesById.get(at.scene);
            if (sc === undefined || at.kind === "replace") return;
            if ((sc.meta.route ?? null) !== route) return;
            const slot = {
              key: "",
              file: sc.file,
              route,
              place: at,
            };
            setStubOpen({
              at: {
                file: sc.file,
                place: at,
                route,
                label: slotText(slot),
              },
              expectedScene: sc.id,
              expectedRoute: route,
              candidate,
            });
          }}
          onAdoptSummary={async (id, text, shown, expectedRoute) => {
            const sc = scenesById.get(id);
            if (sc === undefined) return `シーン ${id} がありません`;
            if ((sc.meta.route ?? null) !== expectedRoute) {
              return `${id} は別のルートへ移動しました。もう一度案を出してください`;
            }
            if ((sc.meta.summary ?? null) !== shown) {
              return `${id} の要約が、案を出した後に変わりました。もう一度依頼するか、カードで直します`;
            }
            if (dirtyChapters.has(sc.file)) {
              return `${sc.file} に保存していない変更があります。保存してから採用します`;
            }
            try {
              const result = await editSceneCard(sc.file, id, null, text);
              onStoryWritten(result);
              recordUndo(`${id} の要約をAIの案にする`, result.changes);
              return null;
            } catch (e) {
              return String(e);
            }
          }}
          onSelectScene={(id) => {
            const sc = scenesById.get(id);
            if (sc !== undefined) onOpenScene(sc);
          }}
          findingFix={findingFix}
        />
      </div>

      {stubOpen !== null && (
        <StubDialog
          chapters={chapters}
          dirtyChapters={dirtyChapters}
          defaultChapter={stubOpen.at.file}
          sceneIds={summary.scenes.map((s) => s.id)}
          at={stubOpen.at}
          candidate={stubOpen.candidate}
          onSubmit={async (file, id, title, text) => {
            const latestTarget = scenesById.get(stubOpen.expectedScene);
            if (
              latestTarget === undefined ||
              (latestTarget.meta.route ?? null) !== stubOpen.expectedRoute ||
              latestTarget.file !== stubOpen.at.file
            ) {
              return `${stubOpen.expectedScene} の場所やルートが変わりました。ダイアログを閉じてやり直してください`;
            }
            try {
              const result = await addStub(
                file,
                id,
                title,
                text === "" ? null : text,
                stubOpen.at.route,
                stubOpen.at.place,
                true,
              );
              onStoryWritten(result);
              recordUndo(`${id} を足す`, result.changes);
              return null;
            } catch (e) {
              return String(e);
            }
          }}
          onClose={() => setStubOpen(null)}
        />
      )}
    </div>
  );
}
