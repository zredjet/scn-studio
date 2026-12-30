// 複数モデル並列比較パネル（2〜3 スロット、CSS Container Queries 横並び・排他採用・副作用ゼロ。T6-09、D104）。

import { useEffect, useMemo, useRef, useState } from "react";
import {
  adoptPlotDraft,
  copyText,
  previewConceptDraft,
  previewEntriesDraft,
  readBible,
  readSynopses,
  restoreProductionFile,
} from "../core/api.ts";
import type {
  AiConnectionChoice,
  AiEffortOverride,
  AiModelRole,
  AiProposalView,
  AiRoleStatus,
  AiRunOutcome,
  AiTask,
  AiTaskInfo,
  EntryDraft,
  FieldAdoptItem,
  FieldsWritten,
  FindingRecord,
  SceneSummary,
} from "../core/types.ts";
import { effortLabel } from "../preferences/connection.ts";
import type { AiAdoptAdapter } from "./adoptTypes.ts";
import { BranchProposals } from "./BranchProposals.tsx";
import {
  type CompareAdoptionState,
  type CompareRequest,
  type CompareSlotConfig,
  type CompareSlotState,
  canAdoptCompareSlot,
  compareSlotHasUnreadableFindings,
  compareSlotTitle,
  defaultCompareSlots,
  isStandaloneCompareTask,
} from "./compare.ts";
import { FieldProposals, PendingEntriesPanel } from "./FieldProposals.tsx";
import { FindingFixDrawer } from "./FindingFixDrawer.tsx";
import { proposalValueText } from "./fields.ts";
import { optionsForAiFinding } from "./findingFix.ts";
import { formatElapsedMs } from "./history.ts";
import {
  AUTO_REPAIR_CONFIRM_NOTE,
  EFFORT_OVERRIDE_LABEL,
  effortNote,
  estimateText,
  isSkeleton,
  needsScene,
  type ProposalSet,
  plotRequestArg,
  plotRequestRoute,
  ROLE_LABEL,
  routeNames,
  SEVERITY_LABEL,
  STRUCTURED_NOTE,
  supportsJsonRepair,
  tokensText,
  trimmedText,
} from "./model.ts";
import {
  ActingNoteProposalReview,
  TranslationProposalReview,
} from "./ProductionProposalList.tsx";
import { ProposalPanel } from "./ProposalPanel.tsx";
import {
  parseTranslateRequestJson,
  sanitizeDestinationLabel,
} from "./production.ts";
import { StreamingPreview } from "./StreamingPreview.tsx";
import type { PendingCompareConfirm } from "./useAiCompare.ts";

const EFFORT_CHOICES: readonly AiEffortOverride[] = [
  "inherit",
  "off",
  "low",
  "medium",
  "high",
];

interface Props {
  readonly tasks: readonly AiTaskInfo[];
  readonly connections: readonly AiConnectionChoice[];
  readonly roles: readonly AiRoleStatus[];
  readonly scenes: readonly SceneSummary[];
  readonly currentScene: string | null;
  /** エディタ／キャラ詳細／プロット表示から渡されたコンテキスト比較依頼（null なら単体選択）。 */
  readonly contextRequest: CompareRequest | null;
  readonly onClearContextRequest: () => void;
  readonly preparing: boolean;
  readonly prepareError: string | null;
  readonly pendingConfirm: PendingCompareConfirm | null;
  readonly activeRequest: CompareRequest | null;
  readonly activeOutput?: AiTask["output"];
  readonly activeGroupId?: string | null;
  readonly historyWarning?: string | null;
  readonly slots: readonly CompareSlotState[];
  readonly runningCount: number;
  readonly adoption: CompareAdoptionState;
  readonly onAdoptionChange: (next: CompareAdoptionState) => void;
  readonly onStartCompare: (
    request: CompareRequest,
    configs: readonly CompareSlotConfig[],
    output?: AiTaskInfo["task"]["output"],
    forceConfirm?: boolean,
    connections?: readonly AiConnectionChoice[],
  ) => void;
  readonly onConfirmRun: () => void;
  readonly onDismissConfirm: () => void;
  readonly onCancelSlot: (slotIndex: number) => void;
  readonly onCancelAll: () => void;
  readonly adopt: AiAdoptAdapter;
}

export function ComparePanel({
  tasks,
  connections,
  roles,
  scenes,
  currentScene,
  contextRequest,
  onClearContextRequest,
  preparing,
  prepareError,
  pendingConfirm,
  activeRequest,
  activeOutput,
  activeGroupId = null,
  historyWarning = null,
  slots,
  runningCount,
  adoption,
  onAdoptionChange,
  onStartCompare,
  onConfirmRun,
  onDismissConfirm,
  onCancelSlot,
  onCancelAll,
  adopt,
}: Props) {
  const standaloneTasks = useMemo(
    () => tasks.filter((t) => isStandaloneCompareTask(t.task)),
    [tasks],
  );
  const existingRoutes = useMemo(() => routeNames(scenes), [scenes]);
  const [selectedTaskId, setSelectedTaskId] = useState<string>(
    () => standaloneTasks[0]?.task.id ?? "",
  );
  const [selectedScene, setSelectedScene] = useState<string>(
    () => currentScene ?? scenes[0]?.id ?? "",
  );
  const [selectedRoute, setSelectedRoute] = useState<string>("");
  const [slotConfigs, setSlotConfigs] = useState<CompareSlotConfig[]>(() =>
    defaultCompareSlots(roles, connections),
  );
  const [slotSeq, setSlotSeq] = useState(3);
  const [notice, setNotice] = useState<string | null>(null);
  const [undoBusy, setUndoBusy] = useState(false);
  const [previewRefreshSeq, setPreviewRefreshSeq] = useState(0);
  const adoptingRef = useRef(false);
  const prevCurrentSceneRef = useRef(currentScene);
  const prevContextRequestRef = useRef(contextRequest);

  // タスク一覧が後から届いたときの既定タスク補完。
  useEffect(() => {
    const first = standaloneTasks[0];
    if (
      first !== undefined &&
      !standaloneTasks.some((t) => t.task.id === selectedTaskId)
    ) {
      setSelectedTaskId(first.task.id);
    }
  }, [standaloneTasks, selectedTaskId]);

  // エディタの現在シーンが変化したときだけ追従し、手動選択を直後に上書きしない。
  useEffect(() => {
    if (
      currentScene !== prevCurrentSceneRef.current &&
      currentScene !== null &&
      scenes.some((s) => s.id === currentScene)
    ) {
      setSelectedScene(currentScene);
    }
    prevCurrentSceneRef.current = currentScene;
  }, [currentScene, scenes]);

  // 選択中シーンが一覧に存在しないときだけ先頭へ補完する。
  useEffect(() => {
    const firstScene = scenes[0];
    if (
      firstScene !== undefined &&
      !scenes.some((s) => s.id === selectedScene)
    ) {
      setSelectedScene(firstScene.id);
    }
  }, [scenes, selectedScene]);

  // コンテキスト比較の差し替え時は古い送信確認パネルを閉じる。
  useEffect(() => {
    if (contextRequest !== prevContextRequestRef.current) {
      prevContextRequestRef.current = contextRequest;
      onDismissConfirm();
    }
  }, [contextRequest, onDismissConfirm]);

  const effectiveTaskInfo = useMemo(() => {
    const id = contextRequest?.taskId ?? selectedTaskId;
    return tasks.find((t) => t.task.id === id) ?? null;
  }, [contextRequest, selectedTaskId, tasks]);

  const frozenTaskInfo = useMemo(() => {
    if (activeRequest === null) return null;
    return tasks.find((t) => t.task.id === activeRequest.taskId) ?? null;
  }, [activeRequest, tasks]);

  const resolvedActiveOutput = activeOutput ?? frozenTaskInfo?.task.output;

  const reqNeedsScene =
    contextRequest === null &&
    effectiveTaskInfo !== null &&
    needsScene(effectiveTaskInfo.task);
  const reqIsSkeleton =
    contextRequest === null &&
    effectiveTaskInfo !== null &&
    isSkeleton(effectiveTaskInfo.task);
  const reqIsPlot =
    contextRequest === null &&
    effectiveTaskInfo !== null &&
    effectiveTaskInfo.task.output === "plot";

  const canRun =
    !preparing &&
    runningCount === 0 &&
    effectiveTaskInfo !== null &&
    slotConfigs.length >= 2 &&
    slotConfigs.length <= 3 &&
    (!reqNeedsScene || selectedScene !== "") &&
    (!reqIsSkeleton || selectedRoute.trim() !== "");

  const buildRequest = (): CompareRequest | null => {
    if (contextRequest !== null) return contextRequest;
    if (effectiveTaskInfo === null) return null;
    const cleanRoute = selectedRoute.trim();
    const routeArg = reqIsSkeleton
      ? cleanRoute
      : reqIsPlot
        ? plotRequestArg(cleanRoute === "" ? null : cleanRoute, "")
        : null;
    return {
      taskId: effectiveTaskInfo.task.id,
      taskName: effectiveTaskInfo.task.name,
      scene: reqNeedsScene ? selectedScene : null,
      route: routeArg,
    };
  };

  const handleRun = (forceConfirm = false) => {
    const req = buildRequest();
    if (req === null || effectiveTaskInfo === null) return;
    setNotice(null);
    onStartCompare(
      req,
      slotConfigs,
      effectiveTaskInfo.task.output,
      forceConfirm,
      connections,
    );
  };

  const addSlot = () => {
    if (slotConfigs.length >= 3) return;
    onDismissConfirm();
    const nextId = `slot-${slotSeq}`;
    setSlotSeq((n) => n + 1);
    const fallbackConn = connections[0]?.name ?? "local";
    setSlotConfigs((prev) => [
      ...prev,
      {
        id: nextId,
        kind: "connection",
        connection: fallbackConn,
        model: "",
        effort: "inherit",
      },
    ]);
  };

  const removeSlot = (index: number) => {
    if (slotConfigs.length <= 2) return;
    onDismissConfirm();
    setSlotConfigs((prev) => prev.filter((_, i) => i !== index));
  };

  const updateSlot = (index: number, next: CompareSlotConfig) => {
    onDismissConfirm();
    setSlotConfigs((prev) => prev.map((s, i) => (i === index ? next : s)));
  };

  const handleUndoAdopted = async () => {
    if (adoption.status !== "adopted" || adoption.undo === null) return;
    setUndoBusy(true);
    setNotice(null);
    try {
      if (adoption.undo.kind === "persistent") {
        const err = await adopt.findingFix.onUndoRecord(adoption.undo.record);
        if (err !== null) {
          setNotice(`取り消しに失敗しました：${err}`);
        } else {
          onAdoptionChange({ status: "idle" });
          setPreviewRefreshSeq((n) => n + 1);
          setNotice("採用を取り消しました。別スロットを採用できます");
        }
      } else if (adoption.undo.kind === "production") {
        try {
          await restoreProductionFile({
            undoToken: adoption.undo.undoToken,
            expectedSessionId: adopt.sessionId,
          });
          adopt.onProductionMutated?.({
            file: adoption.undo.file,
            lang: adoption.undo.lang ?? null,
          });
          onAdoptionChange({ status: "idle" });
          setPreviewRefreshSeq((n) => n + 1);
          setNotice("採用を取り消しました。別スロットを採用できます");
        } catch (err: unknown) {
          setNotice(`取り消しに失敗しました：${String(err)}`);
        }
      } else {
        const res = await adopt.onUndoSummary({
          scene: adoption.undo.scene,
          changes: adoption.undo.changes,
          priorSummaryCache: adoption.undo.priorSummaryCache,
          writtenSummaryCache: adoption.undo.writtenSummaryCache ?? null,
          skipStoryRestore: adoption.undo.storyRestored === true,
        });
        if (res.error !== null) {
          if (res.storyRestored) {
            onAdoptionChange({
              ...adoption,
              undo: { ...adoption.undo, storyRestored: true },
            });
          }
          setNotice(`取り消しに失敗しました：${res.error}`);
        } else {
          onAdoptionChange({ status: "idle" });
          setNotice("採用を取り消しました。別スロットを採用できます");
        }
      }
    } finally {
      setUndoBusy(false);
    }
  };

  const assignedRoles = roles.filter((r) => r.connection !== null);

  return (
    <div className="ai-compare-view">
      <section className="ai-compare-setup" aria-label="並列比較の設定">
        {contextRequest !== null ? (
          <div className="ai-compare-context-banner">
            <div>
              <strong>
                コンテキスト比較：
                {contextRequest.label ??
                  effectiveTaskInfo?.task.name ??
                  contextRequest.taskId}
              </strong>
              {contextRequest.scene && (
                <span className="t-small t-2">
                  {" "}
                  · シーン {contextRequest.scene}
                </span>
              )}
            </div>
            <button
              type="button"
              className="btn btn-sm"
              disabled={runningCount > 0}
              onClick={onClearContextRequest}
            >
              通常タスク選択へ戻す
            </button>
          </div>
        ) : (
          <div className="ai-compare-task-row">
            <label className="ai-role-field">
              <span className="t-small t-2">比較するタスク</span>
              <select
                className="select"
                value={selectedTaskId}
                disabled={runningCount > 0 || preparing}
                onChange={(e) => {
                  onDismissConfirm();
                  setSelectedTaskId(e.target.value);
                }}
              >
                {standaloneTasks.map((t) => (
                  <option key={t.task.id} value={t.task.id}>
                    {t.task.name}（{t.task.id}）
                  </option>
                ))}
              </select>
            </label>
            {reqNeedsScene && (
              <label className="ai-role-field">
                <span className="t-small t-2">対象シーン</span>
                <select
                  className="select"
                  value={selectedScene}
                  disabled={runningCount > 0 || preparing}
                  onChange={(e) => {
                    onDismissConfirm();
                    setSelectedScene(e.target.value);
                  }}
                >
                  {scenes.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.id} · {s.title}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {reqIsPlot && (
              <label className="ai-role-field">
                <span className="t-small t-2">対象ルート</span>
                <select
                  className="select"
                  value={selectedRoute}
                  disabled={runningCount > 0 || preparing}
                  onChange={(e) => {
                    onDismissConfirm();
                    setSelectedRoute(e.target.value);
                  }}
                >
                  <option value="">共通あらすじ（全体）</option>
                  {existingRoutes.map((r) => (
                    <option key={r} value={r}>
                      {r}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {reqIsSkeleton && (
              <label className="ai-role-field">
                <span className="t-small t-2">対象ルート名（必須）</span>
                <input
                  type="text"
                  className="input"
                  list="cmp-route-names"
                  placeholder="例：akira"
                  value={selectedRoute}
                  disabled={runningCount > 0 || preparing}
                  onChange={(e) => {
                    onDismissConfirm();
                    setSelectedRoute(e.target.value);
                  }}
                />
                <datalist id="cmp-route-names">
                  {existingRoutes.map((r) => (
                    <option key={r} value={r} />
                  ))}
                </datalist>
              </label>
            )}
          </div>
        )}

        <div className="ai-compare-slots-config">
          {slotConfigs.map((cfg, idx) => {
            const selectVal =
              cfg.kind === "role" ? `role:${cfg.role}` : cfg.connection;
            return (
              <div key={cfg.id} className="ai-compare-slot-cfg">
                <div className="ai-compare-slot-cfg-head">
                  <span className="t-small">スロット {idx + 1}</span>
                  {slotConfigs.length > 2 && (
                    <button
                      type="button"
                      className="btn btn-link btn-sm"
                      disabled={runningCount > 0 || preparing}
                      onClick={() => removeSlot(idx)}
                    >
                      削除
                    </button>
                  )}
                </div>
                <select
                  className="select"
                  aria-label={`スロット ${idx + 1} の接続先または役割`}
                  value={selectVal}
                  disabled={runningCount > 0 || preparing}
                  onChange={(e) => {
                    const v = e.target.value;
                    if (v.startsWith("role:")) {
                      const role = v.slice(5) as AiModelRole;
                      updateSlot(idx, { id: cfg.id, kind: "role", role });
                    } else {
                      updateSlot(idx, {
                        id: cfg.id,
                        kind: "connection",
                        connection: v,
                        model:
                          cfg.kind === "connection" && cfg.connection === v
                            ? cfg.model
                            : "",
                        effort:
                          cfg.kind === "connection" ? cfg.effort : "inherit",
                      });
                    }
                  }}
                >
                  {assignedRoles.length > 0 && (
                    <optgroup label="役割プロファイル">
                      {assignedRoles.map((r) => (
                        <option key={`role:${r.role}`} value={`role:${r.role}`}>
                          役割：{ROLE_LABEL[r.role]}（{r.connection}
                          {r.effective_model ? ` · ${r.effective_model}` : ""}）
                        </option>
                      ))}
                    </optgroup>
                  )}
                  <optgroup label="接続先">
                    {connections.map((c) => (
                      <option key={c.name} value={c.name}>
                        {c.name}（{c.cloud ? "クラウド" : "ローカル"}）
                      </option>
                    ))}
                  </optgroup>
                </select>
                {cfg.kind === "connection" && (
                  <div className="ai-compare-slot-extra">
                    <input
                      type="text"
                      className="input"
                      placeholder="モデル上書き（空欄＝既定）"
                      value={cfg.model}
                      disabled={runningCount > 0 || preparing}
                      onChange={(e) =>
                        updateSlot(idx, { ...cfg, model: e.target.value })
                      }
                    />
                    <select
                      className="select"
                      aria-label={`スロット ${idx + 1} の考える量`}
                      value={cfg.effort}
                      disabled={runningCount > 0 || preparing}
                      onChange={(e) =>
                        updateSlot(idx, {
                          ...cfg,
                          effort: e.target.value as AiEffortOverride,
                        })
                      }
                    >
                      {EFFORT_CHOICES.map((opt) => (
                        <option key={opt} value={opt}>
                          考える量：{EFFORT_OVERRIDE_LABEL[opt]}
                        </option>
                      ))}
                    </select>
                  </div>
                )}
              </div>
            );
          })}
          {slotConfigs.length < 3 && (
            <button
              type="button"
              className="btn btn-sm ai-compare-add-slot"
              disabled={runningCount > 0 || preparing}
              onClick={addSlot}
            >
              + 3 つ目のモデルを追加
            </button>
          )}
        </div>

        <div className="ai-actions">
          {runningCount > 0 ? (
            <button type="button" className="btn btn-sm" onClick={onCancelAll}>
              すべてのスロットを取り消す（実行中 {runningCount}）
            </button>
          ) : (
            <>
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={!canRun}
                onClick={() => handleRun(false)}
              >
                {preparing ? "準備しています…" : "並列比較を実行"}
              </button>
              <button
                type="button"
                className="btn btn-sm"
                disabled={!canRun}
                onClick={() => handleRun(true)}
              >
                送る中身を確認してから実行
              </button>
            </>
          )}
          <span className="t-caption t-3">
            比較実行中はファイル・要約キャッシュへ自動書き込みしません（結果を選んで採用）
          </span>
        </div>
      </section>

      {prepareError !== null && (
        <p className="notice notice-warn">{prepareError}</p>
      )}
      {historyWarning !== null && (
        <p className="notice notice-warn">{historyWarning}</p>
      )}
      {notice !== null && <p className="notice">{notice}</p>}

      {adoption.status === "adopted" && (
        <div className="notice ai-undo-bar">
          <span>
            スロット {adoption.slotIndex + 1} を採用済み：{adoption.label}
          </span>
          {adoption.undo !== null ? (
            <button
              type="button"
              className="btn btn-sm"
              disabled={undoBusy}
              onClick={() => void handleUndoAdopted()}
            >
              採用を取り消して他スロットを解除
            </button>
          ) : (
            <span className="t-caption t-3">
              （この採用は 1 手 Undo 対象外です）
            </span>
          )}
        </div>
      )}

      {pendingConfirm !== null && (
        <div className="ai-confirm">
          <p>
            <strong>並列比較の送信確認</strong>（
            {pendingConfirm.prepared.slots.length}
            スロット）
          </p>
          {pendingConfirm.prepared.slots.map((ps) => (
            <div key={ps.slot_index} className="ai-compare-confirm-slot">
              <p>
                <strong>スロット {ps.slot_index + 1}</strong>：
                {ps.ready && ps.connection !== null
                  ? `${ps.connection.name} · ${ps.connection.model}${sanitizeDestinationLabel(ps.connection.destination) !== "" ? ` · ${sanitizeDestinationLabel(ps.connection.destination)}` : ""}（${ps.connection.cloud ? "クラウド" : "ローカル"}）`
                  : `実行不可：${ps.error ?? "不明な誤り"}`}
              </p>
              {ps.assembled !== null && (
                <>
                  <p className="context-faint">{estimateText(ps.assembled)}</p>
                  {trimmedText(ps.assembled).map((t) => (
                    <p key={t} className="context-faint ai-prepared-note">
                      {t}
                    </p>
                  ))}
                </>
              )}
              {ps.connection !== null &&
                effortNote(ps.connection.effort) !== null && (
                  <p className="context-faint ai-prepared-note">
                    {effortNote(ps.connection.effort)}
                  </p>
                )}
              {ps.connection?.structured && (
                <p className="context-faint ai-prepared-note">
                  {STRUCTURED_NOTE}
                </p>
              )}
            </div>
          ))}
          {pendingConfirm.prepared.production_meta != null && (
            <>
              <p className="t-small t-2">
                対象行：
                {pendingConfirm.prepared.production_meta.target_line_ids.length}{" "}
                / {pendingConfirm.prepared.production_meta.total_eligible_lines}{" "}
                行（全スロット共通チャンク）
              </p>
              {pendingConfirm.prepared.production_meta.disclosure_categories
                .length > 0 && (
                <p className="t-caption t-2">
                  送信カテゴリ：
                  {pendingConfirm.prepared.production_meta.disclosure_categories.join(
                    "・",
                  )}
                </p>
              )}
              {pendingConfirm.prepared.production_meta.has_yaml_comments && (
                <p className="notice notice-warn">
                  対象の YAML ファイルに手書きの #
                  コメントがあります。採用時に再整形されます。
                </p>
              )}
            </>
          )}
          {pendingConfirm.output !== undefined &&
            supportsJsonRepair(pendingConfirm.output) && (
              <p className="context-faint ai-prepared-note">
                {AUTO_REPAIR_CONFIRM_NOTE}
              </p>
            )}
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-primary btn-sm"
              onClick={onConfirmRun}
            >
              実行可能なスロットへ送る
            </button>
            <button
              type="button"
              className="btn btn-sm"
              onClick={onDismissConfirm}
            >
              やめる
            </button>
          </div>
        </div>
      )}

      {slots.length > 0 && (
        <div className="ai-compare-grid-wrap">
          <section
            className="ai-compare-grid"
            data-columns={slots.length}
            aria-label="並列比較の結果"
          >
            {slots.map((slot) => (
              <CompareSlotColumn
                key={`${activeGroupId ?? "cmp"}-${slot.slotIndex}-${slot.run ?? "none"}`}
                slot={slot}
                groupKey={activeGroupId ?? "cmp"}
                request={activeRequest}
                taskInfo={frozenTaskInfo}
                resolvedOutput={resolvedActiveOutput}
                previewRefreshSeq={previewRefreshSeq}
                adoptingRef={adoptingRef}
                adoption={adoption}
                adopt={adopt}
                onAdoptionChange={onAdoptionChange}
                onCancel={() => onCancelSlot(slot.slotIndex)}
                onNotice={setNotice}
              />
            ))}
          </section>
        </div>
      )}
    </div>
  );
}

function CompareSlotColumn({
  slot,
  groupKey,
  request,
  taskInfo,
  resolvedOutput,
  previewRefreshSeq,
  adoptingRef,
  adoption,
  adopt,
  onAdoptionChange,
  onCancel,
  onNotice,
}: {
  readonly slot: CompareSlotState;
  readonly groupKey: string;
  readonly request: CompareRequest | null;
  readonly taskInfo: AiTaskInfo | null;
  readonly resolvedOutput: AiTask["output"] | undefined;
  readonly previewRefreshSeq: number;
  readonly adoptingRef: { current: boolean };
  readonly adoption: CompareAdoptionState;
  readonly adopt: AiAdoptAdapter;
  readonly onAdoptionChange: (next: CompareAdoptionState) => void;
  readonly onCancel: () => void;
  readonly onNotice: (msg: string | null) => void;
}) {
  const [conceptPreview, setConceptPreview] = useState<FieldsWritten | null>(
    null,
  );
  const [entriesPreview, setEntriesPreview] = useState<{
    readonly written: readonly FieldsWritten[];
    readonly pending: readonly EntryDraft[];
    readonly notes: readonly string[];
  } | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const sessionIdRef = useRef(adopt.sessionId);
  sessionIdRef.current = adopt.sessionId;

  const outcome = slot.outcome;
  const canAdoptSingle = canAdoptCompareSlot(
    adoption,
    slot.slotIndex,
    slot.status,
    false,
  );
  const canAdoptMulti = canAdoptCompareSlot(
    adoption,
    slot.slotIndex,
    slot.status,
    true,
  );
  const isAdoptedThis =
    adoption.status === "adopted" && adoption.slotIndex === slot.slotIndex;

  useEffect(() => {
    void previewRefreshSeq;
    setConceptPreview(null);
    setEntriesPreview(null);
    setCopied(null);
    if (outcome === null) return;
    let live = true;
    const capturedSession = sessionIdRef.current;
    if (outcome.concept !== null) {
      previewConceptDraft(
        outcome.concept,
        outcome.task,
        outcome.model,
        capturedSession,
      )
        .then((res) => {
          if (live && sessionIdRef.current === capturedSession) {
            setConceptPreview(res.written);
          }
        })
        .catch((err: unknown) => {
          if (live) onNotice(String(err));
        });
    } else if (outcome.entries !== null) {
      previewEntriesDraft(
        outcome.entries,
        outcome.task,
        outcome.model,
        null,
        capturedSession,
      )
        .then((res) => {
          if (live && sessionIdRef.current === capturedSession) {
            setEntriesPreview({
              written: res.written.files,
              pending: res.pending_entries,
              notes: res.written.notes,
            });
          }
        })
        .catch((err: unknown) => {
          if (live) onNotice(String(err));
        });
    }
    return () => {
      live = false;
    };
  }, [outcome, previewRefreshSeq, onNotice]);

  const connInfo = slot.prepared?.connection ?? null;
  const role = outcome?.role ?? slot.prepared?.role ?? null;
  const targetScene = outcome?.scene ?? request?.scene ?? null;
  const targetFile =
    targetScene !== null
      ? (adopt.scenes.find((s) => s.id === targetScene)?.file ?? null)
      : null;

  const doCopy = async (tag: string, text: string) => {
    const ok = await copyText(text);
    if (ok) {
      setCopied(tag);
      onNotice("クリップボードへコピーしました");
    }
  };

  return (
    <article
      className={isAdoptedThis ? "ai-compare-col is-adopted" : "ai-compare-col"}
    >
      <header className="ai-compare-col-head">
        <div className="ai-compare-col-title">
          <strong>{compareSlotTitle(slot.config, slot.slotIndex)}</strong>
          {isAdoptedThis && <span className="tag tag-ai">採用済み</span>}
          {outcome?.repaired && <span className="tag tag-warn">自動修復</span>}
        </div>
        <div className="ai-compare-col-meta t-caption t-2">
          {connInfo !== null && (
            <span>
              {connInfo.name} · {connInfo.model}
            </span>
          )}
          {role !== null && <span>役割：{ROLE_LABEL[role]}</span>}
          {connInfo?.effort != null && (
            <span>考える量：{effortLabel(connInfo.effort)}</span>
          )}
          {outcome?.elapsed_ms != null && (
            <span>{formatElapsedMs(outcome.elapsed_ms)}</span>
          )}
        </div>
        {outcome !== null && (
          <p className="t-caption t-3">
            {tokensText(outcome.completion.usage)}
          </p>
        )}
        {slot.status === "running" && (
          <button type="button" className="btn btn-sm" onClick={onCancel}>
            このスロットを取り消す
          </button>
        )}
      </header>

      <div className="ai-compare-col-body">
        {slot.status === "running" && slot.stream !== null && (
          <StreamingPreview running={slot.stream} output={resolvedOutput} />
        )}
        {slot.status === "cancelled" && (
          <p className="context-faint">取り消しました。</p>
        )}
        {slot.status === "failed" && (
          <p className="notice notice-warn">
            {slot.error ?? "実行に失敗しました"}
          </p>
        )}
        {slot.status === "done" && outcome !== null && (
          <CompareOutcomeBody
            slotIndex={slot.slotIndex}
            slotRunKey={`${groupKey}:${slot.run ?? slot.slotIndex}`}
            request={request}
            outcome={outcome}
            taskInfo={taskInfo}
            resolvedOutput={resolvedOutput}
            targetScene={targetScene}
            targetFile={targetFile}
            previewRefreshSeq={previewRefreshSeq}
            canAdoptSingle={canAdoptSingle}
            canAdoptMulti={canAdoptMulti}
            adoptingRef={adoptingRef}
            sessionIdRef={sessionIdRef}
            adoption={adoption}
            adopt={adopt}
            copied={copied}
            conceptPreview={conceptPreview}
            entriesPreview={entriesPreview}
            onUpdateConceptText={(nextText) =>
              setConceptPreview((prev) =>
                prev === null ? null : { ...prev, text: nextText },
              )
            }
            onUpdateEntryText={(file, nextText) =>
              setEntriesPreview((prev) =>
                prev === null
                  ? null
                  : {
                      ...prev,
                      written: prev.written.map((w) =>
                        w.file === file ? { ...w, text: nextText } : w,
                      ),
                    },
              )
            }
            onAdoptionChange={onAdoptionChange}
            onNotice={onNotice}
            onCopy={(tag, text) => void doCopy(tag, text)}
          />
        )}
      </div>
    </article>
  );
}

function parseCompareEntryPath(
  route: string | null | undefined,
): string | null {
  if (route == null || route.trim() === "") return null;
  try {
    const parsed = JSON.parse(route) as { entry?: unknown; path?: unknown };
    if (typeof parsed.entry === "string" && parsed.entry.trim() !== "") {
      return parsed.entry.trim();
    }
    if (typeof parsed.path === "string" && parsed.path.trim() !== "") {
      return parsed.path.trim();
    }
  } catch {
    return null;
  }
  return null;
}

function CompareOutcomeBody({
  slotIndex,
  slotRunKey,
  request,
  outcome,
  taskInfo,
  resolvedOutput,
  targetScene,
  targetFile,
  previewRefreshSeq,
  canAdoptSingle,
  canAdoptMulti,
  adoptingRef,
  sessionIdRef,
  adoption,
  adopt,
  copied,
  conceptPreview,
  entriesPreview,
  onUpdateConceptText,
  onUpdateEntryText,
  onAdoptionChange,
  onNotice,
  onCopy,
}: {
  readonly slotIndex: number;
  readonly slotRunKey: string;
  readonly request: CompareRequest | null;
  readonly outcome: AiRunOutcome;
  readonly taskInfo: AiTaskInfo | null;
  readonly resolvedOutput: AiTask["output"] | undefined;
  readonly targetScene: string | null;
  readonly targetFile: string | null;
  readonly previewRefreshSeq: number;
  readonly canAdoptSingle: boolean;
  readonly canAdoptMulti: boolean;
  readonly adoptingRef: { current: boolean };
  readonly sessionIdRef: { readonly current: number | null };
  readonly adoption: CompareAdoptionState;
  readonly adopt: AiAdoptAdapter;
  readonly copied: string | null;
  readonly conceptPreview: FieldsWritten | null;
  readonly entriesPreview: {
    readonly written: readonly FieldsWritten[];
    readonly pending: readonly EntryDraft[];
    readonly notes: readonly string[];
  } | null;
  readonly onUpdateConceptText: (nextText: string) => void;
  readonly onUpdateEntryText: (file: string, nextText: string) => void;
  readonly onAdoptionChange: (next: CompareAdoptionState) => void;
  readonly onNotice: (msg: string | null) => void;
  readonly onCopy: (tag: string, text: string) => void;
}) {
  const [skeletonChapter, setSkeletonChapter] = useState(
    adopt.chapters[0] ?? "",
  );
  const [skeletonNewName, setSkeletonNewName] = useState("");
  const [skeletonCreateNew, setSkeletonCreateNew] = useState(
    adopt.chapters.length === 0,
  );
  const lockedOtherSlot =
    adoption.status === "adopted" && adoption.slotIndex !== slotIndex;
  const lockedNote = lockedOtherSlot
    ? "他スロットが採用済みのためロック中（上の取り消しで解除できます）"
    : null;
  const canAdopt = canAdoptSingle;

  // 1. 本文差分（proposals）
  if (outcome.proposals.length > 0) {
    const selectionOnly =
      taskInfo?.task.scope === "selection" ||
      outcome.proposals.some((p) => p.line === "selection");
    if (selectionOnly) {
      return (
        <div className="ai-history-cards">
          {outcome.proposals.map((p, i) => (
            <div
              // biome-ignore lint/suspicious/noArrayIndexKey: 比較スロット内の提案順序は固定
              key={`${p.line}-${i}`}
              className="ai-result-card"
            >
              <p className="ai-history-pre">{p.after}</p>
              {p.reason && <p className="t-caption t-3">{p.reason}</p>}
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onCopy(`p-${i}`, p.after)}
              >
                {copied === `p-${i}` ? "コピー済み" : "コピー"}
              </button>
            </div>
          ))}
        </div>
      );
    }
    const set: ProposalSet = {
      id: `cmp-prop:${slotRunKey}:${outcome.task}`,
      label: taskInfo?.task.name ?? outcome.task,
      task: outcome.task,
      model: outcome.model,
      proposals: outcome.proposals,
    };
    return (
      <div>
        {lockedNote !== null && <p className="t-caption t-3">{lockedNote}</p>}
        <ProposalPanel
          set={set}
          version={adopt.savedVersion + adopt.textVersion}
          rejected={
            adopt.findingFix.rejectedProposals.get(set.id) ?? new Set<number>()
          }
          onToggleReject={adopt.findingFix.onToggleRejectProposal}
          onGoTo={adopt.findingFix.onGoToProposal}
          onAdopt={async (s: ProposalSet, views: readonly AiProposalView[]) => {
            if (!canAdopt || adoptingRef.current) {
              return lockedNote ?? "今は採用できません";
            }
            adoptingRef.current = true;
            onAdoptionChange({ status: "adopting", slotIndex });
            try {
              const res = await adopt.findingFix.onAdoptSceneProposals(
                s,
                views,
                {
                  blockDirty: true,
                  expectedFile: targetFile,
                  expectedScene: targetScene,
                },
              );
              if (res.changes.length > 0) {
                onAdoptionChange({
                  status: "adopted",
                  slotIndex,
                  label: `${set.label} の本文提案を採用しました`,
                  undo: {
                    kind: "persistent",
                    record: {
                      id: Date.now(),
                      kind: "story",
                      label: `${set.label} の本文提案を採用しました`,
                      changes: res.changes,
                      priorLineProvenance: res.priorLineProvenance,
                    },
                  },
                });
              } else {
                onAdoptionChange({ status: "idle" });
              }
              return res.message;
            } catch (err: unknown) {
              onAdoptionChange({ status: "idle" });
              throw err;
            } finally {
              adoptingRef.current = false;
            }
          }}
        />
      </div>
    );
  }

  // 2. 指摘（findings）
  if (resolvedOutput === "findings" || outcome.findings.length > 0) {
    const unreadable = compareSlotHasUnreadableFindings(
      outcome,
      resolvedOutput,
    );
    const records: FindingRecord[] = outcome.findings.map((f, i) => ({
      id: `cmp-find:${slotRunKey}:${i}`,
      run: 0,
      task: outcome.task,
      taskName: taskInfo?.task.name ?? outcome.task,
      target: targetScene,
      source: `${outcome.connection} · ${outcome.model}`,
      finding: f,
    }));
    return (
      <div className="ai-history-cards">
        {unreadable && (
          <div className="ai-result-card">
            <p className="notice notice-warn">
              応答を指摘形式として読み取れなかったため、エディタへの反映を抑止しています（
              {outcome.unread.length}件）。
            </p>
            <pre className="ai-preview">{outcome.text || "（空の応答）"}</pre>
          </div>
        )}
        <div className="ai-actions">
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={!canAdopt || unreadable}
            onClick={() => {
              if (!canAdopt || unreadable || adoptingRef.current) return;
              adopt.onImportFindings(records, [
                { task: outcome.task, target: targetScene },
              ]);
              onAdoptionChange({
                status: "adopted",
                slotIndex,
                label: `指摘 ${records.length} 件をエディタへ反映しました`,
                undo: null,
              });
              onNotice("選択したスロットの指摘をエディタへ反映しました");
            }}
          >
            この指摘をエディタへ反映（{records.length}件）
          </button>
        </div>
        {!unreadable && records.length === 0 ? (
          <p className="context-empty">指摘はありませんでした。</p>
        ) : (
          records.map((rec, i) => {
            const sceneSummary =
              rec.finding.scene !== null
                ? (adopt.scenes.find((s) => s.id === rec.finding.scene) ?? null)
                : null;
            const fixPlan = optionsForAiFinding({
              task: rec.task,
              finding: rec.finding,
              sceneSummary,
            });
            return (
              <div key={rec.id} className="ai-result-card ai-finding-card">
                <div className="ai-finding-head">
                  <span className={`tag tag-${rec.finding.severity}`}>
                    {SEVERITY_LABEL[rec.finding.severity]}
                  </span>
                  {rec.finding.line && (
                    <code className="t-caption">^{rec.finding.line}</code>
                  )}
                  <span className="grow" />
                  {rec.finding.file !== null && (
                    <button
                      type="button"
                      className="btn btn-link btn-sm"
                      onClick={() => adopt.onGoToFinding(rec.finding)}
                    >
                      移動
                    </button>
                  )}
                </div>
                <p>{rec.finding.message}</p>
                <FindingFixDrawer
                  findingKey={`cmp-fix:${slotRunKey}:${i}`}
                  originKind="finding_fix"
                  options={fixPlan.options}
                  blockedReason={fixPlan.blockedReason}
                  fixAi={adopt.findingFix}
                />
              </div>
            );
          })
        )}
      </div>
    );
  }

  // 3. シーン要約（summary）
  if (outcome.summary !== null) {
    const summaryText = outcome.summary;
    return (
      <div className="ai-result-card">
        <p className="ai-history-pre">{summaryText}</p>
        <div className="ai-actions">
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => onCopy("summary", summaryText)}
          >
            {copied === "summary" ? "コピー済み" : "コピー"}
          </button>
          {targetFile !== null && targetScene !== null && (
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={!canAdopt}
              onClick={async () => {
                if (!canAdopt || adoptingRef.current) return;
                adoptingRef.current = true;
                onAdoptionChange({ status: "adopting", slotIndex });
                try {
                  const res = await adopt.onAdoptSummary({
                    file: targetFile,
                    scene: targetScene,
                    summary: summaryText,
                  });
                  onNotice(res.message);
                  if (
                    res.ok &&
                    res.changes !== undefined &&
                    res.changes.length > 0
                  ) {
                    onAdoptionChange({
                      status: "adopted",
                      slotIndex,
                      label: `${targetScene} の summary を更新しました`,
                      undo: {
                        kind: "summary",
                        label: `${targetScene} の summary を更新しました`,
                        scene: targetScene,
                        changes: res.changes,
                        priorSummaryCache: res.priorSummaryCache ?? null,
                        writtenSummaryCache: res.writtenSummaryCache ?? null,
                      },
                    });
                  } else {
                    onAdoptionChange({ status: "idle" });
                  }
                } catch (err: unknown) {
                  onAdoptionChange({ status: "idle" });
                  onNotice(String(err));
                } finally {
                  adoptingRef.current = false;
                }
              }}
            >
              この要約を採用
            </button>
          )}
        </div>
      </div>
    );
  }

  // 4. 下書き（draft）
  if (outcome.draft.length > 0) {
    const draftText = outcome.draft.join("\n");
    const sceneObj =
      targetScene !== null
        ? adopt.scenes.find((s) => s.id === targetScene)
        : undefined;
    return (
      <div className="ai-result-card">
        <pre className="ai-preview">{draftText}</pre>
        <div className="ai-actions">
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => onCopy("draft", draftText)}
          >
            {copied === "draft" ? "コピー済み" : "コピー"}
          </button>
          {sceneObj?.is_stub === true &&
            targetFile !== null &&
            targetScene !== null && (
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={!canAdopt}
                onClick={async () => {
                  if (!canAdopt || adoptingRef.current) return;
                  adoptingRef.current = true;
                  onAdoptionChange({ status: "adopting", slotIndex });
                  try {
                    const res = await adopt.onWriteDraft({
                      file: targetFile,
                      scene: targetScene,
                      body: outcome.draft,
                      task: outcome.task,
                      model: outcome.model,
                    });
                    onNotice(res.message);
                    if (
                      res.ok &&
                      res.changes !== undefined &&
                      res.changes.length > 0
                    ) {
                      onAdoptionChange({
                        status: "adopted",
                        slotIndex,
                        label: `${targetScene} へ下書きを書き込みました`,
                        undo: {
                          kind: "persistent",
                          record: {
                            id: Date.now(),
                            kind: "story",
                            label: `${targetScene} へ下書きを書き込みました`,
                            changes: res.changes,
                            priorLineProvenance: res.priorLineProvenance ?? [],
                          },
                        },
                      });
                    } else {
                      onAdoptionChange({ status: "idle" });
                    }
                  } catch (err: unknown) {
                    onAdoptionChange({ status: "idle" });
                    onNotice(String(err));
                  } finally {
                    adoptingRef.current = false;
                  }
                }}
              >
                スタブへ採用
              </button>
            )}
        </div>
      </div>
    );
  }

  // 5. あらすじ（plot）
  if (outcome.plot !== null) {
    const plotText = outcome.plot;
    const targetPlotRoute = plotRequestRoute(request?.route ?? null);
    return (
      <div className="ai-result-card">
        <pre className="ai-preview">{plotText}</pre>
        <div className="ai-actions">
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => onCopy("plot", plotText)}
          >
            {copied === "plot" ? "コピー済み" : "コピー"}
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={!canAdopt}
            onClick={async () => {
              if (!canAdopt || adoptingRef.current) return;
              adoptingRef.current = true;
              const capturedSession = sessionIdRef.current;
              onAdoptionChange({ status: "adopting", slotIndex });
              try {
                const synopses = await readSynopses();
                if (sessionIdRef.current !== capturedSession) {
                  onAdoptionChange({ status: "idle" });
                  onNotice("作品が切り替わったため採用を中止しました");
                  return;
                }
                const existing = synopses.synopses.find(
                  (f) => f.route === targetPlotRoute,
                );
                const written = await adoptPlotDraft(
                  targetPlotRoute,
                  existing?.file ?? null,
                  existing?.text ?? null,
                  plotText,
                  outcome.task,
                  outcome.model,
                  capturedSession,
                );
                if (written.kind === "saved") {
                  adopt.findingFix.onPlotWritten();
                  onAdoptionChange({
                    status: "adopted",
                    slotIndex,
                    label: `${written.file} へあらすじを採用しました`,
                    undo: {
                      kind: "persistent",
                      record: {
                        id: Date.now(),
                        kind: "story",
                        label: `${written.file} のあらすじを更新しました`,
                        changes: [
                          {
                            path: written.file,
                            before: written.before,
                            after: written.text,
                          },
                        ],
                        priorFieldProvenance:
                          written.prior_provenance != null
                            ? [written.prior_provenance]
                            : [],
                      },
                    },
                  });
                } else {
                  onAdoptionChange({ status: "idle" });
                  onNotice(
                    "あらすじが他で更新されていたため採用できませんでした",
                  );
                }
              } catch (err: unknown) {
                onAdoptionChange({ status: "idle" });
                onNotice(String(err));
              } finally {
                adoptingRef.current = false;
              }
            }}
          >
            あらすじとして採用
          </button>
        </div>
      </div>
    );
  }

  // 6. 分岐案（branches）
  if (outcome.branches.length > 0) {
    return (
      <div>
        {lockedNote !== null && <p className="t-caption t-3">{lockedNote}</p>}
        <BranchProposals
          result={{
            kind: "ok",
            run: slotIndex + 1,
            scene: targetScene,
            summary: null,
            summaryProblem: null,
            proposals: [],
            model: outcome.model,
            written: null,
            wroteOk: false,
            skeleton: [],
            branches: outcome.branches,
            ideas: [],
            ideaCandidates: [],
            fields: [],
            created: [],
            notes: [],
            unread: [],
            tokens: "",
          }}
          scenes={adopt.scenes}
          hidden={adopt.findingFix.branchHidden}
          keyPrefix={`cmp-br:${slotRunKey}`}
          readOnly={!canAdopt}
          onReject={adopt.findingFix.onRejectBranch}
          onAdopt={async (proposal, key, model) => {
            if (!canAdopt || adoptingRef.current)
              return lockedNote ?? "今は採用できません";
            adoptingRef.current = true;
            onAdoptionChange({ status: "adopting", slotIndex });
            try {
              const res = await adopt.findingFix.onAdoptBranch(
                proposal,
                key,
                model,
                outcome.task,
              );
              if (res.ok && res.changes.length > 0) {
                onAdoptionChange({
                  status: "adopted",
                  slotIndex,
                  label: `分岐案「${proposal.name}」を採用しました`,
                  undo: {
                    kind: "persistent",
                    record: {
                      id: Date.now(),
                      kind: "story",
                      label: `分岐案「${proposal.name}」を採用しました`,
                      changes: res.changes,
                      priorLineProvenance: res.priorLineProvenance,
                      resetBranchKey: key,
                    },
                  },
                });
              } else {
                onAdoptionChange({ status: "idle" });
              }
              return res.message;
            } catch (err: unknown) {
              onAdoptionChange({ status: "idle" });
              throw err;
            } finally {
              adoptingRef.current = false;
            }
          }}
        />
      </div>
    );
  }

  // 7. 続き候補 / 掛け合い / アイデア候補 / 箱の案 / 項目候補 / 質問 / 企画書 / 設定DB / 骨格
  if (outcome.continuation_candidates.length > 0) {
    return (
      <div className="ai-history-cards">
        {outcome.continuation_candidates.map((c, i) => (
          <div
            // biome-ignore lint/suspicious/noArrayIndexKey: AI 候補配列は順序固定
            key={`${c.label}-${i}`}
            className="ai-result-card"
          >
            <strong>{c.label}</strong>
            {c.reason && <p className="t-caption t-3">{c.reason}</p>}
            <pre className="ai-preview">{c.text}</pre>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCopy(`cont-${i}`, c.text)}
            >
              {copied === `cont-${i}` ? "コピー済み" : "コピー"}
            </button>
          </div>
        ))}
      </div>
    );
  }

  if (outcome.dialogue !== null) {
    const text = outcome.dialogue;
    return (
      <div className="ai-result-card">
        <pre className="ai-preview">{text}</pre>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => onCopy("dialogue", text)}
        >
          {copied === "dialogue" ? "コピー済み" : "コピー"}
        </button>
      </div>
    );
  }

  if (outcome.idea_candidates.length > 0) {
    return (
      <div className="ai-history-cards">
        {lockedNote !== null && <p className="t-caption t-3">{lockedNote}</p>}
        {outcome.idea_candidates.map((c, i) => (
          <div
            // biome-ignore lint/suspicious/noArrayIndexKey: AI 候補配列は順序固定
            key={`${c.title}-${i}`}
            className="ai-result-card"
          >
            <strong>{c.title}</strong>
            <p className="ai-history-pre">{c.body}</p>
            <div className="ai-actions">
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onCopy(`idea-${i}`, `${c.title}\n${c.body}`)}
              >
                {copied === `idea-${i}` ? "コピー済み" : "コピー"}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={!canAdoptMulti}
                onClick={async () => {
                  if (!canAdoptMulti || adoptingRef.current) return;
                  adoptingRef.current = true;
                  const prevAdoption = adoption;
                  onAdoptionChange({ status: "adopting", slotIndex });
                  try {
                    const res = await adopt.onAddIdeas({
                      candidates: [c],
                      task: outcome.task,
                      model: outcome.model,
                    });
                    onNotice(res.message);
                    if (res.ok) {
                      onAdoptionChange({
                        status: "adopted",
                        slotIndex,
                        label: `アイデア「${c.title}」を追加しました`,
                        undo: null,
                      });
                    } else {
                      onAdoptionChange(prevAdoption);
                    }
                  } catch (err: unknown) {
                    onAdoptionChange(prevAdoption);
                    onNotice(String(err));
                  } finally {
                    adoptingRef.current = false;
                  }
                }}
              >
                アイデアメモに追加
              </button>
            </div>
          </div>
        ))}
      </div>
    );
  }

  if (outcome.plot_candidates.length > 0) {
    return (
      <div className="ai-history-cards">
        {outcome.plot_candidates.map((c, i) => (
          <div
            // biome-ignore lint/suspicious/noArrayIndexKey: AI 候補配列は順序固定
            key={`${c.title}-${i}`}
            className="ai-result-card"
          >
            <strong>{c.title}</strong>
            <p>{c.summary}</p>
            <p className="t-caption t-3">{c.reason}</p>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCopy(`pc-${i}`, `${c.title}\n${c.summary}`)}
            >
              {copied === `pc-${i}` ? "コピー済み" : "コピー"}
            </button>
          </div>
        ))}
      </div>
    );
  }

  if (outcome.field_candidates.length > 0) {
    const entryPath = parseCompareEntryPath(request?.route);
    return (
      <div className="ai-history-cards">
        {lockedNote !== null && <p className="t-caption t-3">{lockedNote}</p>}
        {outcome.field_candidates.map((c, i) => (
          <div
            // biome-ignore lint/suspicious/noArrayIndexKey: AI 候補配列は順序固定
            key={`${c.label}-${i}`}
            className="ai-result-card"
          >
            <strong>{c.label}</strong>
            {c.reason && <p className="t-caption t-3">{c.reason}</p>}
            <ul className="ai-field-cand-list">
              {c.fields.map((f) => (
                <li key={f.key}>
                  <code>{f.key}</code>：{proposalValueText(f.value)}
                </li>
              ))}
            </ul>
            <div className="ai-actions">
              <button
                type="button"
                className="btn btn-sm"
                onClick={() =>
                  onCopy(
                    `fc-${i}`,
                    c.fields
                      .map((f) => `${f.key}: ${proposalValueText(f.value)}`)
                      .join("\n"),
                  )
                }
              >
                {copied === `fc-${i}` ? "コピー済み" : "コピー"}
              </button>
              {entryPath !== null && (
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  disabled={!canAdoptMulti}
                  onClick={async () => {
                    if (!canAdoptMulti || adoptingRef.current) return;
                    adoptingRef.current = true;
                    const prevAdoption = adoption;
                    const capturedSession = sessionIdRef.current;
                    onAdoptionChange({ status: "adopting", slotIndex });
                    try {
                      const bible = await readBible();
                      if (sessionIdRef.current !== capturedSession) {
                        onAdoptionChange(prevAdoption);
                        onNotice("作品が切り替わったため採用を中止しました");
                        return;
                      }
                      const ef = bible.files.find((f) => f.path === entryPath);
                      if (ef == null || ef.text === null) {
                        onAdoptionChange(prevAdoption);
                        onNotice(
                          `${entryPath} が見つからないため採用できません`,
                        );
                        return;
                      }
                      const items: FieldAdoptItem[] = c.fields.map((f) => ({
                        key: f.key,
                        value: f.value,
                        mode: "replace",
                      }));
                      const res = await adopt.findingFix.onAdoptEntryBatch({
                        entryPath,
                        seen: ef.text,
                        items,
                        taskId: outcome.task,
                        model: outcome.model,
                      });
                      if (res.error !== null) {
                        onAdoptionChange(prevAdoption);
                        onNotice(res.error);
                      } else if (res.changes.length > 0) {
                        onNotice(`${entryPath} へ「${c.label}」を採用しました`);
                        onAdoptionChange({
                          status: "adopted",
                          slotIndex,
                          label: `${entryPath} へ候補を採用しました`,
                          undo: {
                            kind: "persistent",
                            record: {
                              id: Date.now(),
                              kind: "bible",
                              label: `${entryPath} へ候補を採用しました`,
                              changes: res.changes,
                              priorFieldProvenance: res.priorProvenance,
                            },
                          },
                        });
                      } else {
                        onAdoptionChange(prevAdoption);
                      }
                    } catch (err: unknown) {
                      onAdoptionChange(prevAdoption);
                      onNotice(String(err));
                    } finally {
                      adoptingRef.current = false;
                    }
                  }}
                >
                  この候補を反映
                </button>
              )}
            </div>
          </div>
        ))}
      </div>
    );
  }

  if (outcome.concept !== null) {
    const runKey = `cmp-fld:${slotRunKey}`;
    return conceptPreview === null ? (
      <p className="context-faint">企画書の差分を照らし合わせています…</p>
    ) : (
      <FieldProposals
        written={conceptPreview}
        run={runKey}
        readOnly={lockedNote ?? undefined}
        decisions={adopt.findingFix.fieldDecisions}
        onReject={(p) => adopt.findingFix.onRejectField(runKey, p)}
        onAdopt={async (p) => {
          if (!canAdoptMulti || adoptingRef.current)
            return lockedNote ?? "今は採用できません";
          adoptingRef.current = true;
          const beforeText = conceptPreview.text;
          try {
            const res = await adopt.findingFix.onAdoptField(
              runKey,
              p,
              conceptPreview,
              outcome.task,
              outcome.model,
            );
            if (res.error === null) {
              const changes = res.changes ?? [];
              const beforeOnDisk = changes[0]?.before;
              const safeToAdvanceSeen =
                changes.length === 0 ||
                beforeOnDisk === beforeText ||
                (beforeOnDisk === null && beforeText === "");
              if (res.newText !== undefined && safeToAdvanceSeen) {
                onUpdateConceptText(res.newText);
              }
              if (changes.length > 0) {
                onAdoptionChange({
                  status: "adopted",
                  slotIndex,
                  label: `企画書の ${p.key} を採用しました`,
                  undo: {
                    kind: "persistent",
                    record: {
                      id: Date.now(),
                      kind: "bible",
                      label: `企画書の ${p.key} を採用しました`,
                      changes,
                      priorFieldProvenance: res.priorProvenance ?? [],
                      resetField: { run: runKey, proposal: p, beforeText },
                    },
                  },
                });
              }
            }
            return res.error;
          } finally {
            adoptingRef.current = false;
          }
        }}
      />
    );
  }

  if (outcome.entries !== null) {
    return entriesPreview === null ? (
      <p className="context-faint">設定DBの差分を照らし合わせています…</p>
    ) : (
      <div className="ai-history-cards">
        {entriesPreview.notes.map((n) => (
          <p key={n} className="context-faint ai-prepared-note">
            {n}
          </p>
        ))}
        {entriesPreview.written.map((w) => {
          const runKey = `cmp-fld:${slotRunKey}:${w.file}`;
          return (
            <FieldProposals
              key={w.file}
              written={w}
              run={runKey}
              readOnly={lockedNote ?? undefined}
              decisions={adopt.findingFix.fieldDecisions}
              onReject={(p) => adopt.findingFix.onRejectField(runKey, p)}
              onAdopt={async (p) => {
                if (!canAdoptMulti || adoptingRef.current)
                  return lockedNote ?? "今は採用できません";
                adoptingRef.current = true;
                const beforeText = w.text;
                try {
                  const res = await adopt.findingFix.onAdoptField(
                    runKey,
                    p,
                    w,
                    outcome.task,
                    outcome.model,
                  );
                  if (res.error === null) {
                    const changes = res.changes ?? [];
                    const beforeOnDisk = changes[0]?.before;
                    const safeToAdvanceSeen =
                      changes.length === 0 ||
                      beforeOnDisk === beforeText ||
                      (beforeOnDisk === null && beforeText === "");
                    if (res.newText !== undefined && safeToAdvanceSeen) {
                      onUpdateEntryText(w.file, res.newText);
                    }
                    if (changes.length > 0) {
                      onAdoptionChange({
                        status: "adopted",
                        slotIndex,
                        label: `${w.file} の ${p.key} を採用しました`,
                        undo: {
                          kind: "persistent",
                          record: {
                            id: Date.now(),
                            kind: "bible",
                            label: `${w.file} の ${p.key} を採用しました`,
                            changes,
                            priorFieldProvenance: res.priorProvenance ?? [],
                            resetField: {
                              run: runKey,
                              proposal: p,
                              beforeText,
                            },
                          },
                        },
                      });
                    }
                  }
                  return res.error;
                } finally {
                  adoptingRef.current = false;
                }
              }}
            />
          );
        })}
        {entriesPreview.pending.length > 0 && (
          <PendingEntriesPanel
            entries={entriesPreview.pending}
            readOnly={lockedNote ?? undefined}
            onCreate={async (entry) => {
              if (!canAdoptMulti || adoptingRef.current)
                return lockedNote ?? "今は採用できません";
              adoptingRef.current = true;
              try {
                const res = await adopt.findingFix.onCreateEntry(
                  entry,
                  outcome.task,
                  outcome.model,
                );
                if (res.created !== undefined) {
                  onAdoptionChange({
                    status: "adopted",
                    slotIndex,
                    label: `${res.created.path} を作成しました`,
                    undo: {
                      kind: "persistent",
                      record: {
                        id: Date.now(),
                        kind: "created_entry",
                        label: `${res.created.path} を作成しました`,
                        path: res.created.path,
                        expectedText: res.created.text,
                        priorFieldProvenance: res.created.priorProvenance,
                      },
                    },
                  });
                }
                return res.error;
              } finally {
                adoptingRef.current = false;
              }
            }}
          />
        )}
      </div>
    );
  }

  if (outcome.skeleton.length > 0) {
    const skRoute = plotRequestRoute(request?.route ?? null);
    return (
      <div className="ai-history-cards">
        {lockedNote !== null && <p className="t-caption t-3">{lockedNote}</p>}
        {outcome.skeleton.map((s) => (
          <div key={s.id} className="ai-result-card">
            <strong>
              {s.id} · {s.title}
            </strong>
            {s.summary && <p className="t-small t-2">{s.summary}</p>}
          </div>
        ))}
        <div className="ai-skeleton-adopt">
          <label className="ai-allow">
            <input
              type="checkbox"
              checked={skeletonCreateNew}
              disabled={!canAdopt}
              onChange={(e) => setSkeletonCreateNew(e.target.checked)}
            />
            <span>新しい章を作って書き込む（新規章は 1 手 Undo 不可）</span>
          </label>
          {skeletonCreateNew ? (
            <input
              type="text"
              className="input"
              placeholder="新しい章名（例：ch05）"
              value={skeletonNewName}
              disabled={!canAdopt}
              onChange={(e) => setSkeletonNewName(e.target.value)}
            />
          ) : (
            <select
              className="select"
              value={skeletonChapter}
              disabled={!canAdopt}
              onChange={(e) => setSkeletonChapter(e.target.value)}
            >
              {adopt.chapters.map((ch) => (
                <option key={ch} value={ch}>
                  {ch}
                </option>
              ))}
            </select>
          )}
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={
                !canAdopt ||
                (skeletonCreateNew
                  ? skeletonNewName.trim() === ""
                  : skeletonChapter === "")
              }
              onClick={async () => {
                if (!canAdopt || adoptingRef.current) return;
                adoptingRef.current = true;
                onAdoptionChange({ status: "adopting", slotIndex });
                try {
                  const res = await adopt.onWriteSkeleton({
                    file: skeletonCreateNew ? null : skeletonChapter,
                    newChapter: skeletonCreateNew
                      ? skeletonNewName.trim()
                      : null,
                    scenes: outcome.skeleton,
                    route: skRoute,
                    task: outcome.task,
                    model: outcome.model,
                  });
                  onNotice(res.message);
                  if (res.ok) {
                    onAdoptionChange({
                      status: "adopted",
                      slotIndex,
                      label: "ルートの骨格を章末へ追加しました",
                      undo:
                        res.changes !== undefined && res.changes.length > 0
                          ? {
                              kind: "persistent",
                              record: {
                                id: Date.now(),
                                kind: "story",
                                label: "ルートの骨格を章末へ追加しました",
                                changes: res.changes,
                                priorLineProvenance:
                                  res.priorLineProvenance ?? [],
                              },
                            }
                          : null,
                    });
                  } else {
                    onAdoptionChange({ status: "idle" });
                  }
                } catch (err: unknown) {
                  onAdoptionChange({ status: "idle" });
                  onNotice(String(err));
                } finally {
                  adoptingRef.current = false;
                }
              }}
            >
              骨格を書き込む
            </button>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() =>
                onCopy(
                  "skeleton",
                  outcome.skeleton
                    .map((s) => `${s.id} ${s.title}: ${s.summary ?? ""}`)
                    .join("\n"),
                )
              }
            >
              {copied === "skeleton" ? "コピー済み" : "骨格一覧をコピー"}
            </button>
          </div>
        </div>
      </div>
    );
  }

  if (outcome.entry_questions.length > 0) {
    return (
      <div className="ai-history-cards">
        {outcome.entry_questions.map((q, i) => (
          <div
            // biome-ignore lint/suspicious/noArrayIndexKey: AI 質問配列は順序固定
            key={`${q.question}-${i}`}
            className="ai-result-card"
          >
            <p>{q.question}</p>
            {q.intent && <p className="t-caption t-3">{q.intent}</p>}
          </div>
        ))}
      </div>
    );
  }

  if (outcome.ideas.length > 0) {
    return (
      <div className="ai-history-cards">
        {outcome.ideas.map((item, i) => (
          <div
            // biome-ignore lint/suspicious/noArrayIndexKey: AI 分類配列は順序固定
            key={`${item.file}-${i}`}
            className="ai-result-card"
          >
            <strong>{item.file}</strong>
            {item.status && <p className="t-small">状態：{item.status}</p>}
            {item.tags.length > 0 && (
              <p className="t-caption t-3">{item.tags.join("・")}</p>
            )}
          </div>
        ))}
      </div>
    );
  }

  if (
    resolvedOutput === "translations" ||
    (outcome.translations?.length ?? 0) > 0
  ) {
    const trItems = outcome.translations ?? [];
    const trLang = parseTranslateRequestJson(request?.route)?.lang ?? "en";
    const missing = outcome.missing_line_ids ?? [];
    return (
      <div className="ai-history-cards">
        {outcome.unread.length > 0 && (
          <div className="notice notice-warn">
            {outcome.unread.map((u) => (
              <p key={u} className="t-caption">
                {u}
              </p>
            ))}
          </div>
        )}
        {missing.length > 0 && (
          <p className="notice notice-warn">
            {missing.length} 行の訳文が応答から欠落しました（
            {missing
              .slice(0, 5)
              .map((id) => `^${id}`)
              .join("、")}
            ）。
          </p>
        )}
        {trItems.length === 0 && outcome.text !== "" ? (
          <div className="ai-result-card">
            <pre className="ai-preview">{outcome.text}</pre>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCopy("tr-raw", outcome.text)}
            >
              {copied === "tr-raw" ? "コピー済み" : "コピー"}
            </button>
          </div>
        ) : (
          <TranslationProposalReview
            lang={trLang}
            items={trItems}
            resetKey={`cmp-tr:${slotRunKey}:${trLang}:${previewRefreshSeq}`}
            taskId={outcome.task}
            model={outcome.model}
            sessionId={adopt.sessionId}
            hasYamlComments={
              outcome.production_meta?.has_yaml_comments === true
            }
            disabled={!canAdopt}
            lockedNote={lockedNote}
            onNotice={onNotice}
            onBeforeAdopt={() => {
              if (!canAdopt || adoptingRef.current) return false;
              adoptingRef.current = true;
              onAdoptionChange({ status: "adopting", slotIndex });
              return true;
            }}
            onAdoptEnd={(applied) => {
              adoptingRef.current = false;
              if (!applied) {
                onAdoptionChange({ status: "idle" });
              }
            }}
            onAdopted={(report, appliedIds) => {
              adopt.onProductionMutated?.({ file: report.file, lang: trLang });
              onAdoptionChange({
                status: "adopted",
                slotIndex,
                label: `${report.file} へ ${appliedIds.length} 行の翻訳を採用しました`,
                undo:
                  report.undo_token != null
                    ? {
                        kind: "production",
                        label: `${report.file} へ ${appliedIds.length} 行の翻訳を採用しました`,
                        undoToken: report.undo_token,
                        file: report.file,
                        lang: trLang,
                      }
                    : null,
              });
            }}
          />
        )}
      </div>
    );
  }

  if (
    resolvedOutput === "acting_notes" ||
    (outcome.acting_notes?.length ?? 0) > 0
  ) {
    const anItems = outcome.acting_notes ?? [];
    return (
      <div className="ai-history-cards">
        {outcome.unread.length > 0 && (
          <div className="notice notice-warn">
            {outcome.unread.map((u) => (
              <p key={u} className="t-caption">
                {u}
              </p>
            ))}
          </div>
        )}
        {anItems.length === 0 && outcome.text !== "" ? (
          <div className="ai-result-card">
            <pre className="ai-preview">{outcome.text}</pre>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCopy("an-raw", outcome.text)}
            >
              {copied === "an-raw" ? "コピー済み" : "コピー"}
            </button>
          </div>
        ) : (
          <ActingNoteProposalReview
            items={anItems}
            resetKey={`cmp-an:${slotRunKey}:${previewRefreshSeq}`}
            taskId={outcome.task}
            model={outcome.model}
            sessionId={adopt.sessionId}
            hasYamlComments={
              outcome.production_meta?.has_yaml_comments === true
            }
            disabled={!canAdopt}
            lockedNote={lockedNote}
            onNotice={onNotice}
            onBeforeAdopt={() => {
              if (!canAdopt || adoptingRef.current) return false;
              adoptingRef.current = true;
              onAdoptionChange({ status: "adopting", slotIndex });
              return true;
            }}
            onAdoptEnd={(applied) => {
              adoptingRef.current = false;
              if (!applied) {
                onAdoptionChange({ status: "idle" });
              }
            }}
            onAdopted={(report) => {
              adopt.onProductionMutated?.({ file: report.file });
              onAdoptionChange({
                status: "adopted",
                slotIndex,
                label: `${report.file} へ ${report.applied.length} 件の演技メモを採用しました`,
                undo:
                  report.undo_token != null
                    ? {
                        kind: "production",
                        label: `${report.file} へ ${report.applied.length} 件の演技メモを採用しました`,
                        undoToken: report.undo_token,
                        file: report.file,
                      }
                    : null,
              });
            }}
          />
        )}
      </div>
    );
  }

  // フォールバック：読み取れなかった応答など
  return (
    <div className="ai-result-card">
      {outcome.unread.length > 0 && (
        <p className="notice notice-warn">
          構造化出力の一部を読み取れませんでした（{outcome.unread.length}件）
        </p>
      )}
      <pre className="ai-preview">{outcome.text || "（空の応答）"}</pre>
      {outcome.text !== "" && (
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => onCopy("raw", outcome.text)}
        >
          {copied === "raw" ? "コピー済み" : "コピー"}
        </button>
      )}
    </div>
  );
}
