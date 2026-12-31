// AI 収録演技メモワークベンチ（T6-12、D105）：
// シーン単位でキャラ設定・関係性・前後展開から感情・テンポ・演技ニュアンスを提案し、
// 既存メモの保護（追記／置換／スキップ選択）と 1 手 Undo 付きで `notes/comments.yaml` へ採用する。

import { useEffect, useMemo, useRef, useState } from "react";
import { restoreProductionFile, sceneInfo } from "../core/api.ts";
import type {
  ActingNotesScope,
  AiConnectionChoice,
  AiModelRole,
  AiPrepared,
  AiRoleStatus,
  AiTaskInfo,
  FindingFixHint,
  RefineRequest,
  SceneInfo,
  SceneSummary,
} from "../core/types.ts";
import { AiMark } from "../shell/AiMark.tsx";
import type { CompareRequest } from "./compare.ts";
import {
  AUTO_REPAIR_CONFIRM_NOTE,
  blocker,
  connectionBlocker,
  effortNote,
  estimateText,
  isNormalRun,
  needsCloudConfirm,
  preparedFor,
  progressText,
  type RunResult,
  type RunState,
  type SkeletonTarget,
  STRUCTURED_NOTE,
  type TaskRunner,
  trimmedText,
} from "./model.ts";
import { ActingNoteProposalReview } from "./ProductionProposalList.tsx";
import {
  ACTING_NOTES_SCOPE_LABEL,
  buildActingNotesRequestJson,
  extractRefineTargetLineId,
  sanitizeDestinationLabel,
} from "./production.ts";
import { RefineBar } from "./RefineBar.tsx";
import { actingNotesRefineOptions } from "./refineFormat.ts";
import { StreamingPreview } from "./StreamingPreview.tsx";

interface Props {
  readonly info: AiTaskInfo;
  readonly scenes: readonly SceneSummary[];
  readonly selectedScene: string | null;
  readonly onSelectScene: (sceneId: string | null) => void;
  readonly dirtyChapters: ReadonlySet<string>;
  readonly sessionId: number | null;
  readonly connections: readonly AiConnectionChoice[];
  readonly roles: readonly AiRoleStatus[];
  readonly activeConnection: string | null;
  readonly onChooseConnection: (
    task: string,
    connection: string | null,
    role?: AiModelRole | null,
  ) => Promise<void>;
  readonly running: RunState | null;
  readonly result: RunResult | undefined;
  readonly onPrepare: (
    task: string,
    scene: string | null,
    route?: string | null,
    refine?: RefineRequest | null,
    fixHint?: FindingFixHint | null,
  ) => Promise<AiPrepared>;
  readonly onRun: (
    info: AiTaskInfo,
    scene: string | null,
    digest: string | null,
    target?: SkeletonTarget,
  ) => void;
  readonly onCancel: () => void;
  readonly onOpenScene: (scene: SceneSummary) => void;
  readonly onProductionMutated?: (info: {
    readonly file: string;
    readonly lang?: string | null;
  }) => void;
  readonly onLaunchCompare?: (request: CompareRequest) => void;
}

interface ActingUndoBanner {
  readonly label: string;
  readonly undoToken: string;
  readonly file: string;
}

export function ActingNotesWorkbench({
  info,
  scenes,
  selectedScene,
  onSelectScene,
  dirtyChapters,
  sessionId,
  connections,
  roles,
  activeConnection,
  onChooseConnection,
  running,
  result,
  onPrepare,
  onRun,
  onCancel,
  onOpenScene,
  onProductionMutated,
  onLaunchCompare,
}: Props) {
  const effectiveScene = selectedScene ?? scenes[0]?.id ?? null;
  const currentSceneObj = useMemo(
    () => scenes.find((s) => s.id === effectiveScene) ?? null,
    [scenes, effectiveScene],
  );
  const currentSceneDirty =
    currentSceneObj !== null && dirtyChapters.has(currentSceneObj.file);

  const [scope, setScope] = useState<ActingNotesScope>("dialogue_only");
  const [onlyUncommented, setOnlyUncommented] = useState(true);
  const [selectedSpeakers, setSelectedSpeakers] = useState<readonly string[]>(
    [],
  );
  const [direction, setDirection] = useState("");
  const [explicitLineIds, setExplicitLineIds] = useState<
    readonly string[] | null
  >(null);
  const [sceneDetail, setSceneDetail] = useState<SceneInfo | null>(null);

  const [prepared, setPrepared] = useState<{
    readonly data: AiPrepared;
    readonly request: string;
  } | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [prepareError, setPrepareError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [noTargetsNotice, setNoTargetsNotice] = useState<string | null>(null);
  const prepareSeqRef = useRef(0);
  const activePrepareReqRef = useRef<string | null>(null);

  const [undo, setUndo] = useState<ActingUndoBanner | null>(null);
  const [undoBusy, setUndoBusy] = useState(false);
  const [localNotice, setLocalNotice] = useState<string | null>(null);

  // 対象シーンの登場キャラクターを取得して話者フィルタに使う。
  useEffect(() => {
    setSelectedSpeakers([]);
    setExplicitLineIds(null);
    if (effectiveScene === null) {
      setSceneDetail(null);
      return;
    }
    let live = true;
    sceneInfo(effectiveScene)
      .then((detail) => {
        if (live) setSceneDetail(detail);
      })
      .catch(() => {
        if (live) setSceneDetail(null);
      });
    return () => {
      live = false;
    };
  }, [effectiveScene]);

  // スコープ・未記入のみ・話者絞り込みが変わったら古いチャンク行 ID 固定を解除する。
  useEffect(() => {
    void effectiveScene;
    void scope;
    void onlyUncommented;
    void selectedSpeakers;
    setExplicitLineIds(null);
  }, [effectiveScene, scope, onlyUncommented, selectedSpeakers]);

  const requestJson = useMemo(
    () =>
      buildActingNotesRequestJson({
        scope,
        onlyUncommented,
        speakers: selectedSpeakers.length > 0 ? selectedSpeakers : null,
        direction,
        lineIds: explicitLineIds,
      }),
    [scope, onlyUncommented, selectedSpeakers, direction, explicitLineIds],
  );

  const currentDest = info.connection?.destination ?? null;
  const currentExecSig = info.connection?.execution_signature ?? null;
  const mustConfirm = needsCloudConfirm(info);

  useEffect(() => {
    void effectiveScene;
    void requestJson;
    void currentDest;
    void currentExecSig;
    void mustConfirm;
    if (
      activePrepareReqRef.current !== null &&
      activePrepareReqRef.current === requestJson
    ) {
      return;
    }
    prepareSeqRef.current += 1;
    activePrepareReqRef.current = null;
    setPrepared(null);
    setPrepareError(null);
    setConfirming(false);
    setPreparing(false);
    setNoTargetsNotice(null);
  }, [effectiveScene, requestJson, currentDest, currentExecSig, mustConfirm]);

  const shown =
    prepared !== null &&
    prepared.request === requestJson &&
    preparedFor(
      prepared.data,
      info.task.id,
      effectiveScene,
      currentDest,
      currentExecSig,
    )
      ? prepared.data
      : null;
  const shownRequest =
    shown !== null ? (prepared?.request ?? requestJson) : null;
  const blocked = blocker(info);
  const thisRunning = isNormalRun(running) && running?.task === info.task.id;
  const canRun =
    blocked === null &&
    running === null &&
    !preparing &&
    effectiveScene !== null &&
    !currentSceneDirty;

  const triggerPrepare = (overrideLineIds?: readonly string[] | null) => {
    if (effectiveScene === null) return;
    const req =
      overrideLineIds !== undefined
        ? buildActingNotesRequestJson({
            scope,
            onlyUncommented,
            speakers: selectedSpeakers.length > 0 ? selectedSpeakers : null,
            direction,
            lineIds: overrideLineIds,
          })
        : requestJson;
    activePrepareReqRef.current = req;
    const seq = ++prepareSeqRef.current;
    setPreparing(true);
    setPrepareError(null);
    setNoTargetsNotice(null);
    onPrepare(info.task.id, effectiveScene, req)
      .then((p) => {
        if (seq !== prepareSeqRef.current) return;
        if (p.nothing_to_do === true) {
          activePrepareReqRef.current = null;
          setNoTargetsNotice(p.nothing_to_do_reason);
          setConfirming(false);
          setPrepared(null);
        } else {
          setPrepared({ data: p, request: req });
        }
      })
      .catch((err: unknown) => {
        if (seq === prepareSeqRef.current) {
          activePrepareReqRef.current = null;
          setConfirming(false);
          setPrepareError(String(err));
        }
      })
      .finally(() => {
        if (seq === prepareSeqRef.current) setPreparing(false);
      });
  };

  const runNow = (overrideLineIds?: readonly string[] | null) => {
    if (!canRun || effectiveScene === null) return;
    const req =
      overrideLineIds !== undefined
        ? buildActingNotesRequestJson({
            scope,
            onlyUncommented,
            speakers: selectedSpeakers.length > 0 ? selectedSpeakers : null,
            direction,
            lineIds: overrideLineIds,
          })
        : requestJson;
    if (overrideLineIds !== undefined) {
      activePrepareReqRef.current = mustConfirm ? req : null;
      setExplicitLineIds(overrideLineIds);
    }
    setLocalNotice(null);
    setNoTargetsNotice(null);
    if (mustConfirm) {
      setConfirming(true);
      if (shown === null || shownRequest !== req) {
        triggerPrepare(overrideLineIds);
      }
      return;
    }
    setConfirming(false);
    onRun(info, effectiveScene, null, {
      route: req,
      file: null,
      newChapter: null,
    });
  };

  const activeResult =
    result !== undefined &&
    (result.kind !== "ok" || result.scene === effectiveScene)
      ? result
      : undefined;
  const resultItems =
    activeResult?.kind === "ok" ? (activeResult.actingNotes ?? []) : [];
  const resultMeta =
    activeResult?.kind === "ok" ? (activeResult.productionMeta ?? null) : null;

  const refineOptions = useMemo(
    () => actingNotesRefineOptions(resultItems),
    [resultItems],
  );
  const refineLineIds = useMemo(
    () => resultItems.map((it) => it.line),
    [resultItems],
  );
  const refineRequestJson = useMemo(
    () =>
      buildActingNotesRequestJson({
        scope,
        onlyUncommented,
        speakers: selectedSpeakers.length > 0 ? selectedSpeakers : null,
        direction,
        lineIds: refineLineIds.length > 0 ? refineLineIds : explicitLineIds,
      }),
    [
      scope,
      onlyUncommented,
      selectedSpeakers,
      direction,
      refineLineIds,
      explicitLineIds,
    ],
  );

  const refineRouteFor = (refine: RefineRequest | null | undefined): string => {
    const singleLineId = extractRefineTargetLineId(refine?.target_label);
    if (singleLineId !== null) {
      return buildActingNotesRequestJson({
        scope,
        onlyUncommented: false,
        speakers: null,
        direction,
        lineIds: [singleLineId],
      });
    }
    return refineRequestJson;
  };

  const refineRunner: TaskRunner = {
    info,
    running: thisRunning ? running : null,
    connections,
    roles,
    activeConnection,
    onChooseConnection,
    onPrepare: (taskId, sc, extra) =>
      onPrepare(
        taskId,
        sc,
        refineRouteFor(extra?.refine),
        extra?.refine ?? null,
        extra?.fixHint ?? null,
      ),
    onRun: (taskInfo, sc, digest, extra) =>
      onRun(taskInfo, sc, digest, {
        route: refineRouteFor(extra?.refine),
        file: null,
        newChapter: null,
        refine: extra?.refine ?? null,
        fixHint: extra?.fixHint ?? null,
        writePolicy: "propose",
        origin: extra?.origin,
      }),
    onCancel,
  };

  const toggleSpeaker = (id: string) => {
    setSelectedSpeakers((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  const handleUndo = async () => {
    if (undo === null || undoBusy) return;
    setUndoBusy(true);
    setLocalNotice(null);
    try {
      await restoreProductionFile({
        undoToken: undo.undoToken,
        expectedSessionId: sessionId,
      });
      onProductionMutated?.({ file: undo.file });
      setUndo(null);
      setLocalNotice("直前の演技メモ採用を取り消しました");
    } catch (err: unknown) {
      setLocalNotice(`取り消しに失敗しました：${String(err)}`);
    } finally {
      setUndoBusy(false);
    }
  };

  return (
    <div className="ai-workbench ai-prod-workbench">
      <section className="ai-prod-header-card" aria-label="収録演技メモの設定">
        <div className="ai-workbench-target">
          <label className="ai-scene-select">
            <span>対象のシーン</span>
            <select
              className="select"
              value={effectiveScene ?? ""}
              disabled={running !== null}
              onChange={(e) =>
                onSelectScene(e.target.value === "" ? null : e.target.value)
              }
            >
              <option value="">選んでください</option>
              {scenes.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.id} {s.title}
                </option>
              ))}
            </select>
          </label>
          <span className="grow" />
          <button
            type="button"
            className="btn btn-sm"
            disabled={currentSceneObj === null}
            onClick={() => {
              if (currentSceneObj !== null) onOpenScene(currentSceneObj);
            }}
          >
            本文で開く
          </button>
        </div>

        <div className="ai-prod-controls-row">
          <label className="ai-role-field">
            <span className="t-caption t-2">対象行の範囲</span>
            <select
              className="select"
              value={scope}
              disabled={running !== null}
              onChange={(e) => setScope(e.target.value as ActingNotesScope)}
            >
              {(["dialogue_only", "dialogue_and_narration"] as const).map(
                (k) => (
                  <option key={k} value={k}>
                    {ACTING_NOTES_SCOPE_LABEL[k]}
                  </option>
                ),
              )}
            </select>
          </label>

          <label className="ai-allow">
            <input
              type="checkbox"
              checked={onlyUncommented}
              disabled={running !== null}
              onChange={(e) => setOnlyUncommented(e.target.checked)}
            />
            <span>メモ未記入の行のみ提案する</span>
          </label>
        </div>

        {scope === "dialogue_and_narration" && (
          <p className="t-caption t-2">
            ※
            地の文に採用したメモはエディタの行メモ（notes/comments.yaml）として保存されます。収録台本（CSV/XLSX）の備考列に出力されるのは台詞行のみです。
          </p>
        )}

        {sceneDetail !== null && sceneDetail.characters.length > 0 && (
          <div className="ai-prod-speakers">
            <span className="t-caption t-2">
              対象キャラクターで絞る（未選択＝全員）
            </span>
            <div className="ai-batch-task-grid">
              {sceneDetail.characters.map((ch) => (
                <label key={ch.id} className="ai-batch-task-chip">
                  <input
                    type="checkbox"
                    checked={selectedSpeakers.includes(ch.id)}
                    disabled={running !== null}
                    onChange={() => toggleSpeaker(ch.id)}
                  />
                  <span>{ch.name}</span>
                  <span className="t-caption t-3">{ch.lines}行</span>
                </label>
              ))}
            </div>
          </div>
        )}

        <label className="ai-role-field">
          <span className="t-caption t-2">
            演出・収録ディレクションの補足（任意）
          </span>
          <input
            type="text"
            className="input"
            placeholder="例：全体を抑えめのトーンで／終盤に向けて徐々に焦りが出るように"
            value={direction}
            disabled={running !== null}
            onChange={(e) => setDirection(e.target.value)}
          />
        </label>
      </section>

      {currentSceneDirty && currentSceneObj !== null && (
        <p className="notice notice-warn">
          {currentSceneObj.file} に未保存の変更があります。行 ID
          と原文を正確に照合するため、保存してから演技メモを提案してください。
        </p>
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
      {localNotice !== null && <p className="notice">{localNotice}</p>}

      <div className="ai-actions">
        {thisRunning ? (
          <button type="button" className="btn btn-sm" onClick={onCancel}>
            取り消す
          </button>
        ) : (
          <>
            <button
              type="button"
              className="btn btn-primary"
              disabled={!canRun}
              title={blocked ?? undefined}
              onClick={() => runNow()}
            >
              <AiMark locked={connectionBlocker(info) !== null} />
              {preparing
                ? "文脈を組み立てています…"
                : explicitLineIds !== null
                  ? `指定行（${explicitLineIds.length}行）の演技メモを提案`
                  : "このシーンの演技メモを提案"}
            </button>
            <button
              type="button"
              className="btn btn-sm"
              disabled={
                effectiveScene === null ||
                currentSceneDirty ||
                preparing ||
                running !== null
              }
              onClick={() => {
                setConfirming(false);
                triggerPrepare();
              }}
            >
              送信内容を見る
            </button>
            {onLaunchCompare !== undefined && (
              <button
                type="button"
                className="btn btn-sm"
                disabled={
                  effectiveScene === null ||
                  currentSceneDirty ||
                  running !== null
                }
                title="同じチャンクを 2〜3 モデルで並列実行して演技メモを比較します"
                onClick={() => {
                  if (effectiveScene === null) return;
                  onLaunchCompare({
                    taskId: info.task.id,
                    taskName: info.task.name,
                    scene: effectiveScene,
                    route: requestJson,
                    label: `収録演技メモ（${effectiveScene}）`,
                  });
                }}
              >
                モデル比較
              </button>
            )}
            {explicitLineIds !== null && (
              <button
                type="button"
                className="btn btn-link btn-sm"
                onClick={() => setExplicitLineIds(null)}
              >
                チャンク指定を解除
              </button>
            )}
          </>
        )}
      </div>

      {thisRunning && running !== null && (
        <>
          <p className="t-small t-2">{progressText(running)}</p>
          <StreamingPreview running={running} output={info.task.output} />
        </>
      )}

      {noTargetsNotice !== null && <p className="notice">{noTargetsNotice}</p>}
      {prepareError !== null && (
        <p className="notice notice-warn">{prepareError}</p>
      )}

      {shown !== null && (
        <div className="ai-confirm">
          <p>
            <strong>
              {confirming
                ? `クラウド（${shown.connection.name} · ${shown.connection.model}${sanitizeDestinationLabel(shown.connection.destination) !== "" ? ` · ${sanitizeDestinationLabel(shown.connection.destination)}` : ""}）へ演技メモ依頼を送ります`
                : `送信内容（${shown.connection.name} · ${shown.connection.model}）`}
            </strong>
          </p>
          {shown.production_meta != null && (
            <>
              <p className="t-small t-2">
                対象行：{shown.production_meta.target_line_ids.length} /{" "}
                {shown.production_meta.total_eligible_lines} 行
                {shown.production_meta.remaining_line_ids.length > 0 &&
                  `（残り ${shown.production_meta.remaining_line_ids.length} 行は次のチャンク）`}
              </p>
              {shown.production_meta.disclosure_categories.length > 0 && (
                <p className="t-caption t-2">
                  送信カテゴリ：
                  {shown.production_meta.disclosure_categories.join("・")}
                </p>
              )}
              {shown.production_meta.has_yaml_comments && (
                <p className="notice notice-warn">
                  notes/comments.yaml に手書きの #
                  コメントがあります。採用して保存すると手書きコメント行は再整形で失われます。
                </p>
              )}
            </>
          )}
          <p className="context-faint">{estimateText(shown.assembled)}</p>
          {trimmedText(shown.assembled).map((t) => (
            <p key={t} className="context-faint ai-prepared-note">
              {t}
            </p>
          ))}
          {effortNote(shown.connection.effort) !== null && (
            <p className="context-faint ai-prepared-note">
              {effortNote(shown.connection.effort)}
            </p>
          )}
          {shown.connection.structured && (
            <p className="context-faint ai-prepared-note">{STRUCTURED_NOTE}</p>
          )}
          <p className="context-faint ai-prepared-note">
            {AUTO_REPAIR_CONFIRM_NOTE}
          </p>
          {shown.assembled.problem !== null && (
            <p className="notice notice-warn">{shown.assembled.problem}</p>
          )}
          <details>
            <summary>指示（system）と依頼（user）</summary>
            <pre className="ai-preview">{shown.assembled.system}</pre>
            <pre className="ai-preview">{shown.assembled.user}</pre>
          </details>
          {confirming && (
            <div className="ai-actions">
              <button
                type="button"
                className="btn btn-primary"
                disabled={
                  shown.assembled.problem !== null ||
                  running !== null ||
                  blocked !== null
                }
                onClick={() => {
                  const confirmedReq = shownRequest ?? requestJson;
                  setConfirming(false);
                  activePrepareReqRef.current = null;
                  onRun(info, effectiveScene, shown.digest, {
                    route: confirmedReq,
                    file: null,
                    newChapter: null,
                  });
                }}
              >
                送る
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setConfirming(false)}
              >
                やめる
              </button>
            </div>
          )}
        </div>
      )}

      {activeResult?.kind === "failed" && (
        <p className="notice notice-danger" role="alert">
          {activeResult.message}
        </p>
      )}
      {activeResult?.kind === "cancelled" && (
        <p className="notice">演技メモの提案を取り消しました。</p>
      )}
      {activeResult?.kind === "ok" && (
        <section className="ai-prod-results" aria-label="演技メモ提案の結果">
          <div className="ai-prod-results-head">
            <span className="t-small t-2">{activeResult.tokens}</span>
            {activeResult.refined === true && (
              <span className="tag tag-ai">リファイン</span>
            )}
          </div>

          {activeResult.nothingToDo === true && (
            <p className="notice">
              {activeResult.nothingToDoReason ??
                "提案が必要な対象行はありませんでした。"}
            </p>
          )}

          {activeResult.unread.length > 0 && (
            <div className="notice notice-warn">
              {activeResult.unread.map((u) => (
                <p key={u} className="t-caption">
                  {u}
                </p>
              ))}
            </div>
          )}

          {resultMeta != null && resultMeta.remaining_line_ids.length > 0 && (
            <div className="notice ai-prod-chunk-bar">
              <span>
                このシーンにはさらに {resultMeta.remaining_line_ids.length}{" "}
                行の対象が残っています。
              </span>
              <button
                type="button"
                className="btn btn-sm"
                disabled={!canRun}
                onClick={() => {
                  const nextIds =
                    resultMeta.next_chunk_line_ids !== undefined &&
                    resultMeta.next_chunk_line_ids.length > 0
                      ? resultMeta.next_chunk_line_ids
                      : resultMeta.remaining_line_ids;
                  runNow(nextIds);
                }}
              >
                次のチャンクを提案
              </button>
            </div>
          )}

          {resultItems.length > 0 && (
            <>
              <RefineBar
                runner={refineRunner}
                scene={effectiveScene}
                baseRequestKey={`${effectiveScene ?? ""}\0${refineRequestJson}`}
                options={refineOptions}
                disabledReason={
                  currentSceneDirty
                    ? "未保存の変更を保存してから作り直してください"
                    : null
                }
                placeholder="一言足して演技メモを作り直す（例：もう少し抑えめに／間や息遣いを具体的に）"
                refineError={activeResult.refineError ?? null}
              />
              <ActingNoteProposalReview
                items={resultItems}
                resetKey={`acting-${activeResult.run}`}
                taskId={info.task.id}
                model={activeResult.model}
                sessionId={sessionId}
                hasYamlComments={resultMeta?.has_yaml_comments === true}
                disabled={currentSceneDirty}
                onNotice={setLocalNotice}
                onAdopted={(report) => {
                  onProductionMutated?.({ file: report.file });
                  if (report.undo_token != null) {
                    setUndo({
                      label: `${report.file} へ ${report.applied.length} 件の演技メモを採用しました`,
                      undoToken: report.undo_token,
                      file: report.file,
                    });
                  }
                }}
              />
            </>
          )}
        </section>
      )}
    </div>
  );
}
