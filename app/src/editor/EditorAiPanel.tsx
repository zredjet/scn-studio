// 本文エディタ右パネルの 1 クリック AI 支援タブ（T5-07、D098）：
// - 口調チェック（tone_check）・設定矛盾チェック（setting_check）→ エディタ行マーク＆指摘カード即反映
// - 選択範囲（またはカーソル行）の言い換え（rephrase）→ インライン比較＆ ⌘Z 対応の直接反映
// - カーソル位置の続き 3 方向数行提案（continue_scene）→ 広幅時は 2 列カードで比較＆ ⌘Z 対応の直接挿入
// - スタブ下書き（draft_stub）→ スタブシーンのときに上部へ強調表示

import { useEffect, useMemo, useState } from "react";
import type { CompareRequest } from "../ai/compare.ts";
import {
  type FindingFixAi,
  FindingFixDrawer,
} from "../ai/FindingFixDrawer.tsx";
import { optionsForAiFinding } from "../ai/findingFix.ts";
import {
  type FindingRecord,
  type RunResult,
  SEVERITY_LABEL,
  type StubDraftSnapshot,
  type TaskRunner,
} from "../ai/model.ts";
import { QuickRun } from "../ai/QuickRun.tsx";
import { RefineBar } from "../ai/RefineBar.tsx";
import {
  continuationRefineOptions,
  draftLinesRefineOptions,
  proposalsRefineOptions,
} from "../ai/refineFormat.ts";
import type {
  FileChange,
  PriorLineProvenance,
  SceneSummary,
} from "../core/types.ts";
import type { EditorInlineEdit, EditorSelectionSnapshot } from "./Editor.tsx";
import {
  buildContinueSceneRequest,
  buildRephraseSelectionRequest,
  CONTINUE_DIRECTIONS,
  detectMixedLineIds,
  MAX_REPHRASE_SELECTION_CHARS,
  parseRephraseSelectionRequest,
  REPHRASE_DIRECTIONS,
  stripLineIdFromLine,
} from "./editorAi.ts";

/** エディタ右パネルの単発タスク用スロット（結果・閉じる付き）。 */
export interface EditorAiSlot {
  readonly runner: (sceneId: string | null) => TaskRunner;
  readonly result: RunResult | null;
  readonly onDismiss: (run: number) => void;
}

/** エディタ右パネル「AI 支援」タブ用のアダプタ（useAiAdapters から供給）。 */
export interface EditorAiAdapter {
  readonly toneCheck: EditorAiSlot;
  readonly settingCheck: EditorAiSlot;
  readonly draftStub: EditorAiSlot;
  readonly rephrase: {
    readonly runner: (request: string, sceneId: string | null) => TaskRunner;
    readonly result: RunResult | null;
    readonly onDismiss: (run: number) => void;
  };
  readonly continueScene: {
    readonly runner: (request: string, sceneId: string | null) => TaskRunner;
    readonly result: RunResult | null;
    readonly onDismiss: (run: number) => void;
  };
  readonly otherTaskRunning: (
    taskId: string | null,
    sceneId: string | null,
  ) => boolean;
  /** Wave 2：エディタコンテキストを凍結して複数モデル並列比較へ送る（T6-09）。 */
  readonly onCompare?: (request: CompareRequest) => void;
}

const EMPTY_APPLIED = new Set<string>();

interface Props {
  readonly currentFile: string | null;
  readonly currentScene: SceneSummary | null;
  readonly selection: EditorSelectionSnapshot | null;
  readonly findings: readonly FindingRecord[];
  readonly onGoToFinding: (record: FindingRecord) => void;
  readonly onDismissFinding: (id: string) => void;
  readonly ai: EditorAiAdapter;
  readonly onApplyInlineEdit: (
    edit: Omit<EditorInlineEdit, "seq" | "openSeq">,
  ) => void;
  readonly onRememberSelection?: (
    reqKey: string,
    snap: EditorSelectionSnapshot,
  ) => void;
  readonly getSelectionSnapshot?: (
    reqKey: string,
  ) => EditorSelectionSnapshot | null;
  readonly appliedKeys?: ReadonlySet<string>;
  readonly editFeedback?: {
    readonly ok: boolean;
    readonly message: string;
  } | null;
  readonly onSetEditFeedback?: (
    feedback: { readonly ok: boolean; readonly message: string } | null,
  ) => void;
  /** Wave 1：指摘カードからの 1 クリック修正ドロワー・スタブ下書きリファイン安全置換。 */
  readonly findingFix?: FindingFixAi;
  readonly composing?: boolean;
  readonly stubSnapshots?: ReadonlyMap<string, StubDraftSnapshot>;
  readonly onReplaceDraft?: (
    scene: string,
    body: readonly string[],
    task: string,
    model: string,
  ) => Promise<{
    readonly ok: boolean;
    readonly message: string;
    readonly changes: readonly FileChange[];
    readonly priorLineProvenance: readonly PriorLineProvenance[];
    readonly beforeSnapshot?: StubDraftSnapshot;
  }>;
  readonly onUndoStoryChanges?: (
    changes: readonly FileChange[],
    priorLineProvenance?: readonly PriorLineProvenance[],
    priorFieldProvenance?: undefined,
    undoOpts?: {
      readonly restoreStubSnapshot?: StubDraftSnapshot;
    },
  ) => Promise<string | null>;
}

export function EditorAiPanel({
  currentFile,
  currentScene,
  selection,
  findings,
  onGoToFinding,
  onDismissFinding,
  ai,
  onApplyInlineEdit,
  onRememberSelection,
  getSelectionSnapshot,
  appliedKeys = EMPTY_APPLIED,
  editFeedback = null,
  onSetEditFeedback,
  findingFix,
  composing = false,
  stubSnapshots,
  onReplaceDraft,
  onUndoStoryChanges,
}: Props) {
  const [rephraseDir, setRephraseDir] = useState("");
  const [continueDir, setContinueDir] = useState("");
  const [draftReplaceBusy, setDraftReplaceBusy] = useState(false);
  const [draftUndo, setDraftUndo] = useState<{
    readonly file: string | null;
    readonly sceneId: string | null;
    readonly run: number;
    readonly changes: readonly FileChange[];
    readonly priorLineProvenance: readonly PriorLineProvenance[];
    readonly beforeSnapshot?: StubDraftSnapshot;
  } | null>(null);

  const liveSel =
    selection !== null && selection.file === currentFile ? selection : null;
  const sceneId = currentScene?.id ?? null;

  useEffect(() => {
    void currentFile;
    void sceneId;
    setDraftUndo(null);
  }, [currentFile, sceneId]);
  const noSceneReason =
    sceneId === null ? "シーンの中にカーソルを置いてから実行します" : null;

  // 1. 言い換えリクエスト（選択範囲、または未選択時はカーソル行）。
  const selectedText = liveSel?.selectedText ?? "";
  const selectionTooLong = selectedText.length > MAX_REPHRASE_SELECTION_CHARS;
  const selectionMixedIds =
    selectedText.trim() !== "" && detectMixedLineIds(selectedText);
  const rephraseReq = useMemo(
    () =>
      selectedText.trim() === "" || selectionTooLong || selectionMixedIds
        ? ""
        : buildRephraseSelectionRequest({
            selection: selectedText,
            direction: rephraseDir,
          }),
    [selectedText, rephraseDir, selectionTooLong, selectionMixedIds],
  );
  const rephraseRunner = useMemo(() => {
    const base = ai.rephrase.runner(rephraseReq, sceneId);
    return {
      ...base,
      onRun: (
        info: Parameters<TaskRunner["onRun"]>[0],
        scene: string | null,
        digest: string | null,
        extra?: Parameters<TaskRunner["onRun"]>[3],
      ) => {
        if (liveSel !== null && rephraseReq !== "") {
          onRememberSelection?.(rephraseReq, liveSel);
        }
        base.onRun(info, scene, digest, extra);
      },
    };
  }, [ai.rephrase, rephraseReq, sceneId, liveSel, onRememberSelection]);

  // 2. 続き 3 方向提案リクエスト。
  const continueReq = useMemo(
    () =>
      liveSel === null
        ? ""
        : buildContinueSceneRequest({
            beforeCursor: liveSel.beforeCursor,
            afterCursor: liveSel.afterCursor,
            direction: continueDir,
            count: 3,
          }),
    [liveSel, continueDir],
  );
  const continueRunner = useMemo(
    () => ai.continueScene.runner(continueReq, sceneId),
    [ai.continueScene, continueReq, sceneId],
  );

  const toneRunner = ai.toneCheck.runner(sceneId);
  const settingRunner = ai.settingCheck.runner(sceneId);
  const draftStubRunner = ai.draftStub.runner(sceneId);

  const toneRes = ai.toneCheck.result;
  const toneFailed =
    toneRes?.kind === "failed" && toneRes.scene === sceneId ? toneRes : null;
  const toneOk =
    toneRes?.kind === "ok" && toneRes.scene === sceneId ? toneRes : null;

  const settingRes = ai.settingCheck.result;
  const settingFailed =
    settingRes?.kind === "failed" && settingRes.scene === sceneId
      ? settingRes
      : null;
  const settingOk =
    settingRes?.kind === "ok" && settingRes.scene === sceneId
      ? settingRes
      : null;

  const rephraseRes = ai.rephrase.result;
  const rephraseOk =
    rephraseRes?.kind === "ok" && rephraseRes.scene === sceneId
      ? rephraseRes
      : null;
  const rephraseFailed =
    rephraseRes?.kind === "failed" && rephraseRes.scene === sceneId
      ? rephraseRes
      : null;

  const continueRes = ai.continueScene.result;
  const continueOk =
    continueRes?.kind === "ok" && continueRes.scene === sceneId
      ? continueRes
      : null;
  const continueFailed =
    continueRes?.kind === "failed" && continueRes.scene === sceneId
      ? continueRes
      : null;

  const stubRes = ai.draftStub.result;
  const stubOk =
    stubRes?.kind === "ok" && stubRes.scene === sceneId ? stubRes : null;
  const stubFailed =
    stubRes?.kind === "failed" && stubRes.scene === sceneId ? stubRes : null;

  const lastCursorLinePreview = useMemo(() => {
    if (liveSel === null) return "";
    const lines = liveSel.beforeCursor
      .split("\n")
      .map((l) => stripLineIdFromLine(l).trim())
      .filter((l) => l !== "");
    return lines[lines.length - 1] ?? "";
  }, [liveSel]);

  const applyRephraseProposal = (
    run: number,
    index: number,
    line: string,
    before: string | null,
    after: string,
    reqKey: string | null | undefined,
  ) => {
    if (currentFile === null) return;
    const parsedReq = parseRephraseSelectionRequest(reqKey);
    const appliedKey = `rep:${run}:${index}`;
    if (line === "selection") {
      // タブ切替後も EditorWorkspace 側に保持されたスナップショットのみを使い、現在カーソルへは絶対にフォールバックしない。
      const snap =
        reqKey !== undefined && reqKey !== null
          ? (getSelectionSnapshot?.(reqKey) ?? null)
          : null;
      if (
        snap === null ||
        snap.file !== currentFile ||
        parsedReq === null ||
        snap.selectedText !== parsedReq.selection
      ) {
        onSetEditFeedback?.({
          ok: false,
          message:
            "元の選択範囲が見つからないため反映できませんでした。もう一度言い換え案を作ってください。",
        });
        return;
      }
      onApplyInlineEdit({
        file: currentFile,
        mode: "replace_range",
        from: snap.rangeFrom,
        to: snap.rangeTo,
        expected: parsedReq.selection,
        insert: after,
        appliedKey,
      });
    } else {
      if (
        parsedReq !== null &&
        parsedReq.lineIds.length > 0 &&
        !parsedReq.lineIds.includes(line)
      ) {
        onSetEditFeedback?.({
          ok: false,
          message: `選択範囲外の行（^${line}）のため反映しませんでした。`,
        });
        return;
      }
      onApplyInlineEdit({
        file: currentFile,
        mode: "replace_line_id",
        from: 0,
        to: 0,
        expected: null,
        lineId: line,
        expectedBefore: before,
        insert: after,
        appliedKey,
      });
    }
  };

  const insertContinuation = (run: number, index: number, text: string) => {
    if (currentFile === null) return;
    if (liveSel === null || liveSel.file !== currentFile) {
      onSetEditFeedback?.({
        ok: false,
        message: "挿入先のカーソル位置が見つかりませんでした。",
      });
      return;
    }
    onApplyInlineEdit({
      file: currentFile,
      mode: "insert_continuation",
      from: liveSel.lineEnd,
      to: liveSel.lineEnd,
      expected: null,
      insert: text,
      appliedKey: `cont:${run}:${index}`,
    });
  };

  const rephraseDisabled =
    noSceneReason ??
    (selectedText.trim() === ""
      ? "言い換え対象の行か範囲を選択します"
      : selectionTooLong
        ? `選択範囲が長すぎます（上限 ${MAX_REPHRASE_SELECTION_CHARS}文字）。範囲を分けて言い換えてください`
        : selectionMixedIds
          ? "行IDのある行と未保存の行が混ざっています。保存（⌘S）してから実行するか、範囲を分けて選択してください"
          : ai.otherTaskRunning(rephraseRunner.info?.task.id ?? null, sceneId)
            ? "ほかのタスクを実行しています"
            : null);

  return (
    <div className="editor-ai-panel">
      <div className="editor-ai-scene-bar">
        {currentScene !== null ? (
          <>
            <strong className="t-small">
              {currentScene.title || currentScene.id}
            </strong>
            <span className="t-caption t-3 mono">{currentScene.id}</span>
            {currentScene.is_stub && (
              <span className="tag tag-warn">スタブ</span>
            )}
          </>
        ) : (
          <span className="t-small t-2">
            シーン見出し（## …）の中にカーソルを置くと 1 クリック AI
            支援を使えます。
          </span>
        )}
      </div>

      {editFeedback !== null && (
        <div className="ai-result-head">
          <p className={editFeedback.ok ? "notice" : "notice notice-warn"}>
            {editFeedback.message}
          </p>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => onSetEditFeedback?.(null)}
          >
            閉じる
          </button>
        </div>
      )}

      {/* 1. スタブ下書き（スタブシーン時または実行結果があるとき表示：書き込み直後の完了通知を消さない） */}
      {(currentScene?.is_stub || stubOk !== null || stubFailed !== null) && (
        <section
          className="section editor-ai-section"
          aria-label="スタブ下書き"
        >
          <h3 className="h-label">スタブの下書き</h3>
          {currentScene?.is_stub && (
            <>
              <p className="t-small t-2">
                このシーンはスタブです。要約と前後の流れ・登場キャラから本文を下書きできます（AI下書きマークつき）。
              </p>
              <QuickRun
                runner={draftStubRunner}
                scene={sceneId}
                label="スタブを下書きする"
                disabledReason={
                  noSceneReason ??
                  (ai.otherTaskRunning(
                    draftStubRunner.info?.task.id ?? null,
                    sceneId,
                  )
                    ? "ほかのタスクを実行しています"
                    : null)
                }
              />
            </>
          )}
          {stubFailed !== null && (
            <div className="ai-result-head">
              <p className="notice notice-warn">{stubFailed.message}</p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.draftStub.onDismiss(stubFailed.run)}
              >
                閉じる
              </button>
            </div>
          )}
          {stubOk !== null &&
            (() => {
              const snap =
                currentFile !== null && sceneId !== null
                  ? stubSnapshots?.get(`${currentFile}\u0000${sceneId}`)
                  : undefined;
              const draftLines = stubOk.draftLines ?? snap?.generatedBody ?? [];
              const draftOptions = draftLinesRefineOptions(draftLines);
              const draftText = draftLines.join("\n");
              return (
                <div className="editor-ai-results">
                  <div className="ai-result-head">
                    <p
                      className={
                        stubOk.wroteOk ? "notice" : "notice notice-warn"
                      }
                    >
                      {stubOk.written ?? "下書きを完了しました"} ·{" "}
                      {stubOk.tokens}
                    </p>
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => ai.draftStub.onDismiss(stubOk.run)}
                    >
                      閉じる
                    </button>
                  </div>
                  {stubOk.refined === true && draftLines.length > 0 && (
                    <div className="ai-draft-preview">
                      <pre className="char-dev-dialogue-text">{draftText}</pre>
                      <div className="ai-actions">
                        {snap !== undefined && onReplaceDraft !== undefined && (
                          <button
                            type="button"
                            className="btn btn-sm btn-primary"
                            disabled={
                              draftReplaceBusy || sceneId === null || composing
                            }
                            title={
                              composing
                                ? "日本語変換を確定してから置き換えてください"
                                : undefined
                            }
                            onClick={async () => {
                              if (sceneId === null || composing) return;
                              setDraftReplaceBusy(true);
                              const res = await onReplaceDraft(
                                sceneId,
                                draftLines,
                                draftStubRunner.info?.task.id ?? "draft_stub",
                                stubOk.model,
                              );
                              setDraftReplaceBusy(false);
                              onSetEditFeedback?.({
                                ok: res.ok,
                                message: res.message,
                              });
                              if (res.ok && res.changes.length > 0) {
                                setDraftUndo({
                                  file: currentFile,
                                  sceneId,
                                  run: stubOk.run,
                                  changes: res.changes,
                                  priorLineProvenance: res.priorLineProvenance,
                                  beforeSnapshot: res.beforeSnapshot,
                                });
                              }
                            }}
                          >
                            この下書きで置き換える
                          </button>
                        )}
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => {
                            void navigator.clipboard
                              ?.writeText(draftText)
                              .then(() =>
                                onSetEditFeedback?.({
                                  ok: true,
                                  message: "リファイン案をコピーしました",
                                }),
                              );
                          }}
                        >
                          コピー
                        </button>
                        {draftUndo !== null &&
                          draftUndo.file === currentFile &&
                          draftUndo.sceneId === sceneId &&
                          draftUndo.run === stubOk.run &&
                          onUndoStoryChanges !== undefined && (
                            <button
                              type="button"
                              className="btn btn-sm"
                              disabled={draftReplaceBusy || composing}
                              onClick={async () => {
                                setDraftReplaceBusy(true);
                                const err = await onUndoStoryChanges(
                                  draftUndo.changes,
                                  draftUndo.priorLineProvenance,
                                  undefined,
                                  draftUndo.beforeSnapshot !== undefined
                                    ? {
                                        restoreStubSnapshot:
                                          draftUndo.beforeSnapshot,
                                      }
                                    : undefined,
                                );
                                setDraftReplaceBusy(false);
                                if (err === null) {
                                  setDraftUndo(null);
                                  onSetEditFeedback?.({
                                    ok: true,
                                    message: "下書きの置き換えを元に戻しました",
                                  });
                                } else {
                                  onSetEditFeedback?.({
                                    ok: false,
                                    message: err,
                                  });
                                }
                              }}
                            >
                              置き換えを元に戻す
                            </button>
                          )}
                      </div>
                    </div>
                  )}
                  {draftOptions.length > 0 && (
                    <RefineBar
                      runner={draftStubRunner}
                      scene={sceneId}
                      baseRequestKey={`draft_stub:${sceneId ?? ""}`}
                      options={draftOptions}
                      stubBaseSceneText={snap?.stubBeforeSceneText ?? null}
                      refineError={stubOk.refineError ?? null}
                      disabledReason={
                        noSceneReason ??
                        (ai.otherTaskRunning(
                          draftStubRunner.info?.task.id ?? null,
                          sceneId,
                        )
                          ? "ほかのタスクを実行しています"
                          : null)
                      }
                      placeholder="一言足して下書きを作り直す（例：もう少し緊張感を高める）"
                      showStreaming={!currentScene?.is_stub}
                    />
                  )}
                </div>
              );
            })()}
        </section>
      )}

      {/* 2. 1 クリック点検（口調チェック・設定矛盾チェック） */}
      <section className="section editor-ai-section" aria-label="1クリック点検">
        <h3 className="h-label">今のシーンを点検</h3>
        <div className="editor-ai-check-grid">
          <QuickRun
            runner={toneRunner}
            scene={sceneId}
            label="口調チェック"
            disabledReason={
              noSceneReason ??
              (ai.otherTaskRunning(toneRunner.info?.task.id ?? null, sceneId)
                ? "ほかのタスクを実行しています"
                : null)
            }
          />
          <QuickRun
            runner={settingRunner}
            scene={sceneId}
            label="設定矛盾チェック"
            disabledReason={
              noSceneReason ??
              (ai.otherTaskRunning(settingRunner.info?.task.id ?? null, sceneId)
                ? "ほかのタスクを実行しています"
                : null)
            }
          />
        </div>
        {toneFailed !== null && (
          <div className="ai-result-head">
            <p className="notice notice-warn">
              口調チェック：{toneFailed.message}
            </p>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => ai.toneCheck.onDismiss(toneFailed.run)}
            >
              閉じる
            </button>
          </div>
        )}
        {settingFailed !== null && (
          <div className="ai-result-head">
            <p className="notice notice-warn">
              設定矛盾チェック：{settingFailed.message}
            </p>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => ai.settingCheck.onDismiss(settingFailed.run)}
            >
              閉じる
            </button>
          </div>
        )}
        {toneOk !== null &&
          (toneOk.unread.length > 0 ||
            !findings.some((f) => f.run === toneOk.run)) && (
            <div className="ai-result-head">
              <p className="t-caption t-2">
                口調チェック完了（
                {toneOk.unread.length > 0
                  ? `未読 ${toneOk.unread.length}件`
                  : "指摘なし"}
                ）· {toneOk.tokens}
              </p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.toneCheck.onDismiss(toneOk.run)}
              >
                閉じる
              </button>
            </div>
          )}
        {settingOk !== null &&
          (settingOk.unread.length > 0 ||
            !findings.some((f) => f.run === settingOk.run)) && (
            <div className="ai-result-head">
              <p className="t-caption t-2">
                設定矛盾チェック完了（
                {settingOk.unread.length > 0
                  ? `未読 ${settingOk.unread.length}件`
                  : "指摘なし"}
                ）· {settingOk.tokens}
              </p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.settingCheck.onDismiss(settingOk.run)}
              >
                閉じる
              </button>
            </div>
          )}
        {findings.length > 0 && (
          <div className="editor-ai-findings">
            <span className="t-caption t-2">
              このシーンの AI 指摘 {findings.length}件
            </span>
            {findings.map((r) => (
              <div key={r.id} className="ai-finding-card">
                <span className="ai-finding-source">
                  {r.taskName} · {r.source}
                </span>
                <span>
                  <span className={`ai-severity ${r.finding.severity}`}>
                    {SEVERITY_LABEL[r.finding.severity]}
                  </span>
                  {r.finding.line !== null && (
                    <span className="context-mono"> ^{r.finding.line} </span>
                  )}
                  {r.finding.message}
                </span>
                <div className="ai-finding-actions">
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={
                      r.finding.file === null || r.finding.span === null
                    }
                    onClick={() => onGoToFinding(r)}
                  >
                    行へ移動
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => onDismissFinding(r.id)}
                  >
                    閉じる
                  </button>
                </div>
                {findingFix !== undefined &&
                  (() => {
                    const fixPlan = optionsForAiFinding({
                      task: r.task,
                      finding: r.finding,
                      sceneSummary: currentScene,
                    });
                    return (
                      <FindingFixDrawer
                        findingKey={`editor:${r.id}`}
                        originKind="finding_fix"
                        options={fixPlan.options}
                        blockedReason={fixPlan.blockedReason}
                        fixAi={findingFix}
                      />
                    );
                  })()}
              </div>
            ))}
          </div>
        )}
      </section>

      {/* 3. 選択範囲の言い換え（インライン採用・⌘Z Undo 対応） */}
      <section
        className="section editor-ai-section"
        aria-label="選択範囲の言い換え"
      >
        <h3 className="h-label">
          {liveSel?.hasSelection
            ? "選択範囲の言い換え"
            : "カーソル行の言い換え"}
        </h3>
        {selectedText.trim() !== "" ? (
          <pre className="editor-ai-selection-preview">
            {selectedText
              .split("\n")
              .map(stripLineIdFromLine)
              .join("\n")
              .slice(0, 240)}
            {selectedText.length > 240 ? "…" : ""}
          </pre>
        ) : (
          <p className="t-caption t-3">
            言い換えたい行にカーソルを置くか、複数行を選択します。
          </p>
        )}
        <fieldset className="char-dev-chips" aria-label="言い換えの方向性例">
          {REPHRASE_DIRECTIONS.map((d) => (
            <button
              key={d}
              type="button"
              className="char-dev-chip"
              aria-pressed={rephraseDir === d}
              onClick={() => setRephraseDir(rephraseDir === d ? "" : d)}
            >
              {d}
            </button>
          ))}
        </fieldset>
        <label className="char-dev-field">
          <span>方向性（任意）</span>
          <input
            type="text"
            value={rephraseDir}
            placeholder="例：もっとぶっきらぼうに、短く切る"
            onChange={(e) => setRephraseDir(e.target.value)}
          />
        </label>
        <div className="ai-actions">
          <QuickRun
            runner={rephraseRunner}
            scene={sceneId}
            label="言い換え案を出す"
            disabledReason={rephraseDisabled}
            requestKey={rephraseReq}
          />
          {ai.onCompare !== undefined && rephraseRunner.info !== null && (
            <button
              type="button"
              className="btn btn-sm"
              disabled={rephraseDisabled !== null}
              onClick={() =>
                ai.onCompare?.({
                  taskId: rephraseRunner.info?.task.id ?? "rephrase",
                  taskName: rephraseRunner.info?.task.name ?? "言い換え",
                  scene: sceneId,
                  route: rephraseReq,
                  label: "選択範囲の言い換え",
                })
              }
            >
              モデル比較
            </button>
          )}
        </div>
        {rephraseFailed !== null && (
          <div className="ai-result-head">
            <p className="notice notice-warn">{rephraseFailed.message}</p>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => ai.rephrase.onDismiss(rephraseFailed.run)}
            >
              閉じる
            </button>
          </div>
        )}
        {rephraseOk !== null && (
          <div className="editor-ai-results">
            <div className="ai-result-head">
              <span className="t-caption t-2">
                言い換え案 {rephraseOk.proposals.length}件 · {rephraseOk.tokens}
              </span>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.rephrase.onDismiss(rephraseOk.run)}
              >
                閉じる
              </button>
            </div>
            {rephraseOk.unread.map((u, i) => (
              <p
                // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
                key={`${rephraseOk.run}-ru-${i}`}
                className="context-faint ai-prepared-note"
              >
                {u}
              </p>
            ))}
            {rephraseOk.proposals.length === 0 ? (
              <p className="t-caption t-2">
                言い換え案がありませんでした。方向性を添えてもう一度お試しください。
              </p>
            ) : (
              rephraseOk.proposals.map((p, idx) => {
                const k = `rep:${rephraseOk.run}:${idx}`;
                const applied = appliedKeys.has(k);
                return (
                  <article key={k} className="ai-proposal ready">
                    <div className="ai-proposal-head">
                      <span className="context-mono">
                        {p.line === "selection" ? "選択範囲" : `^${p.line}`}
                      </span>
                      {applied && (
                        <span className="tag impact-fix-adopted">反映済み</span>
                      )}
                    </div>
                    {p.before !== null && (
                      <p className="ai-proposal-line before">
                        <span className="ai-proposal-label">今</span>
                        <span>{p.before}</span>
                      </p>
                    )}
                    <p className="ai-proposal-line after">
                      <span className="ai-proposal-label">案</span>
                      <span>{p.after}</span>
                    </p>
                    {p.reason !== null && (
                      <p className="ai-proposal-reason">理由：{p.reason}</p>
                    )}
                    <div className="ai-actions">
                      <button
                        type="button"
                        className="btn btn-primary btn-sm"
                        onClick={() =>
                          applyRephraseProposal(
                            rephraseOk.run,
                            idx,
                            p.line,
                            p.before,
                            p.after,
                            rephraseOk.request,
                          )
                        }
                      >
                        本文へ反映（⌘Z可）
                      </button>
                    </div>
                  </article>
                );
              })
            )}
            {rephraseOk.proposals.length > 0 &&
              (() => {
                // 親実行の不変 `request` キーをそのまま引き継ぎ、リファイン子孫でも `EditorSelectionSnapshot` を維持する（D103）。
                const parentReqKey = rephraseOk.request ?? rephraseReq;
                const parentRunner = ai.rephrase.runner(parentReqKey, sceneId);
                return (
                  <RefineBar
                    runner={parentRunner}
                    scene={sceneId}
                    baseRequestKey={parentReqKey}
                    options={proposalsRefineOptions(rephraseOk.proposals)}
                    refineError={rephraseOk.refineError ?? null}
                    disabledReason={
                      parentReqKey === ""
                        ? "元の言い換え依頼が取得できません"
                        : ai.otherTaskRunning(
                              parentRunner.info?.task.id ?? null,
                              sceneId,
                            )
                          ? "ほかのタスクを実行しています"
                          : null
                    }
                    placeholder="一言足して言い換えを作り直す（例：もう少し柔らかく）"
                  />
                );
              })()}
          </div>
        )}
      </section>

      {/* 4. カーソル位置の続き 3 方向数行提案 */}
      <section
        className="section editor-ai-section"
        aria-label="続きを3方向で提案"
      >
        <h3 className="h-label">カーソル位置の続き提案（3方向）</h3>
        {liveSel !== null && (
          <p className="t-caption t-2 editor-ai-cursor-note">
            {liveSel.lineNumber}行目の直後へ挿入
            {lastCursorLinePreview !== ""
              ? `（直前：「${lastCursorLinePreview.slice(0, 32)}${lastCursorLinePreview.length > 32 ? "…" : ""}」）`
              : ""}
          </p>
        )}
        <fieldset className="char-dev-chips" aria-label="続きの方向性例">
          {CONTINUE_DIRECTIONS.map((d) => (
            <button
              key={d}
              type="button"
              className="char-dev-chip"
              aria-pressed={continueDir === d}
              onClick={() => setContinueDir(continueDir === d ? "" : d)}
            >
              {d}
            </button>
          ))}
        </fieldset>
        <label className="char-dev-field">
          <span>狙い・条件（任意）</span>
          <input
            type="text"
            value={continueDir}
            placeholder="例：紬が会話に割り込んでくる、少し気まずい空気"
            onChange={(e) => setContinueDir(e.target.value)}
          />
        </label>
        <div className="ai-actions">
          <QuickRun
            runner={continueRunner}
            scene={sceneId}
            label="続きを 3 方向で提案"
            disabledReason={
              noSceneReason ??
              (liveSel === null
                ? "エディタ内の挿入したい行へカーソルを置きます"
                : ai.otherTaskRunning(
                      continueRunner.info?.task.id ?? null,
                      sceneId,
                    )
                  ? "ほかのタスクを実行しています"
                  : null)
            }
            requestKey={continueReq}
          />
          {ai.onCompare !== undefined && continueRunner.info !== null && (
            <button
              type="button"
              className="btn btn-sm"
              disabled={noSceneReason !== null || liveSel === null}
              onClick={() =>
                ai.onCompare?.({
                  taskId: continueRunner.info?.task.id ?? "continue_scene",
                  taskName: continueRunner.info?.task.name ?? "続き提案",
                  scene: sceneId,
                  route: continueReq,
                  label: "続きの複数方向提案",
                })
              }
            >
              モデル比較
            </button>
          )}
        </div>
        {continueFailed !== null && (
          <div className="ai-result-head">
            <p className="notice notice-warn">{continueFailed.message}</p>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => ai.continueScene.onDismiss(continueFailed.run)}
            >
              閉じる
            </button>
          </div>
        )}
        {continueOk !== null && (
          <div className="editor-ai-results">
            <div className="ai-result-head">
              <span className="t-caption t-2">
                続きの案 {(continueOk.continuationCandidates ?? []).length}方向
                · {continueOk.tokens}
              </span>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.continueScene.onDismiss(continueOk.run)}
              >
                閉じる
              </button>
            </div>
            {continueOk.unread.map((u, i) => (
              <p
                // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
                key={`${continueOk.run}-cu-${i}`}
                className="context-faint ai-prepared-note"
              >
                {u}
              </p>
            ))}
            {(continueOk.continuationCandidates ?? []).length === 0 ? (
              <p className="t-caption t-2">
                続きの候補を読み取れませんでした。もう一度お試しください。
              </p>
            ) : (
              <div className="char-dev-cards-grid">
                {(continueOk.continuationCandidates ?? []).map((c, idx) => {
                  const k = `cont:${continueOk.run}:${idx}`;
                  const inserted = appliedKeys.has(k);
                  return (
                    <article key={k} className="char-dev-candidate">
                      <div className="char-dev-candidate-head">
                        <strong>
                          案{idx + 1}：{c.label}
                        </strong>
                        {inserted && (
                          <span className="tag impact-fix-adopted">
                            挿入済み
                          </span>
                        )}
                      </div>
                      {c.reason !== null && (
                        <p className="t-caption t-2">{c.reason}</p>
                      )}
                      <pre className="char-dev-dialogue-text">{c.text}</pre>
                      <div className="ai-actions">
                        <button
                          type="button"
                          className="btn btn-primary btn-sm"
                          onClick={() =>
                            insertContinuation(continueOk.run, idx, c.text)
                          }
                        >
                          カーソル位置に挿入（⌘Z可）
                        </button>
                      </div>
                    </article>
                  );
                })}
              </div>
            )}
            {(continueOk.continuationCandidates ?? []).length > 0 &&
              (() => {
                const parentReqKey = continueOk.request ?? continueReq;
                const parentRunner = ai.continueScene.runner(
                  parentReqKey,
                  sceneId,
                );
                return (
                  <RefineBar
                    runner={parentRunner}
                    scene={sceneId}
                    baseRequestKey={parentReqKey}
                    options={continuationRefineOptions(
                      continueOk.continuationCandidates ?? [],
                    )}
                    refineError={continueOk.refineError ?? null}
                    disabledReason={
                      parentReqKey === ""
                        ? "元の続き提案の依頼が取得できません"
                        : ai.otherTaskRunning(
                              parentRunner.info?.task.id ?? null,
                              sceneId,
                            )
                          ? "ほかのタスクを実行しています"
                          : null
                    }
                    placeholder="一言足して続き案を作り直す（例：もう少し間を持たせる）"
                  />
                );
              })()}
          </div>
        )}
      </section>
    </div>
  );
}
