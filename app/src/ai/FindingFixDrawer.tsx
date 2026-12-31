// 全 AI 指摘カード＆検証診断共通の 1 クリック修正案生成ドロワー（Phase 6 Wave 1、T6-06、D103）。
// - 本文差分（finding_fix_scene）→ 厳格な Rust adoptProposals（blockDirty: true・expectedFile・expectedScene）＋ 1 手 Undo
// - あらすじ（plot_sync + fix_hint）→ 前後比較・adoptPlotDraft ＋ 1 手 Undo
// - 分岐案（branch_ideas + fix_hint）→ BranchProposals・adoptBranchWithUndo ＋ 1 手 Undo（W504 接続元選択対応）
// - 企画書（draft_concept + fix_hint + propose_only）→ FieldProposals ＋ 1 手 Undo
// - W702 エンディング追記 → 既存配列を壊さない専用 appendConceptEnding ＋ 1 手 Undo
// - 設定DB修正（character_overhaul + fix_hint）→ 項目比較・adoptEntryBatch ＋ 1 手 Undo
// - 欠落エントリ作成（draft_entries + fix_hint + propose_only）→ PendingEntriesPanel・createAiEntryOnly ＋ 1 手 Undo
// - すべての生成結果カードから RefineBar で軽量 1 往復リファイン可能。

import { useEffect, useMemo, useRef, useState } from "react";
import {
  adoptModeLabel,
  editableTypeFields,
  isEmptyFieldValue,
} from "../bible/characterDev.ts";
import { entryName, formFields } from "../bible/fields.ts";
import { BODY_KEY } from "../bible/origin.ts";
import { adoptPlotDraft, readBible, readConcept } from "../core/api.ts";
import type {
  AiProposalView,
  BibleData,
  BranchProposal,
  EntryDraft,
  FieldAdoptItem,
  FieldCandidate,
  FieldDef,
  FieldProposal,
  FieldsWritten,
  FileChange,
  FindingFixHint,
  JsonValue,
  PriorFieldProvenance,
  PriorLineProvenance,
  SceneSummary,
} from "../core/types.ts";
import { BranchProposals } from "./BranchProposals.tsx";
import {
  type FieldDecision,
  FieldProposals,
  PendingEntriesPanel,
} from "./FieldProposals.tsx";
import { fieldLabel, proposalValueText } from "./fields.ts";
import {
  buildFindingFixRequest,
  extractProposedEnding,
  type FindingFixActionKind,
  type FindingFixOption,
  type PersistentUndoRecord,
  resolveEntryOverhaulCandidate,
  validateBranchProposalForFix,
} from "./findingFix.ts";
import type { ProposalSet, RunOrigin, RunResult, TaskRunner } from "./model.ts";
import { ProposalPanel } from "./ProposalPanel.tsx";
import { QuickRun } from "./QuickRun.tsx";
import { RefineBar } from "./RefineBar.tsx";
import {
  fieldCandidatesRefineOptions,
  plotRefineOptions,
  proposalsRefineOptions,
} from "./refineFormat.ts";

const NO_REJECTED = new Set<number>();

/** 全画面の指摘カード・検証画面へ供給する共通修正アダプタ（useAiAdapters から供給）。 */
export interface FindingFixAi {
  readonly runner: (params: {
    readonly originKey: string;
    readonly origin: RunOrigin;
    readonly actionKind: FindingFixActionKind;
    readonly route: string | null;
    readonly scene: string | null;
    readonly fixHint: FindingFixHint | null;
  }) => TaskRunner;
  readonly resultFor: (originKey: string) => RunResult | null;
  readonly isRunningFor: (originKey: string) => boolean;
  readonly otherRunning: (originKey: string) => boolean;
  readonly onDismiss: (originKey: string, run: number) => void;
  readonly savedVersion: number;
  readonly settingsVersion: number;
  readonly sessionId: number | null;
  readonly scenes: readonly SceneSummary[];
  readonly rejectedProposals: ReadonlyMap<string, ReadonlySet<number>>;
  readonly onToggleRejectProposal: (setId: string, index: number) => void;
  readonly onGoToProposal: (view: AiProposalView) => void;
  readonly fieldDecisions: ReadonlyMap<string, FieldDecision>;
  readonly onRejectField: (
    run: number | string,
    proposal: FieldProposal,
  ) => void;
  readonly branchHidden: ReadonlySet<string>;
  readonly onRejectBranch: (key: string) => void;
  readonly onAdoptSceneProposals: (
    set: ProposalSet,
    views: readonly AiProposalView[],
    opts?: {
      readonly blockDirty?: boolean;
      readonly expectedFile?: string | null;
      readonly expectedScene?: string | null;
    },
  ) => Promise<{
    readonly message: string;
    readonly changes: readonly FileChange[];
    readonly priorLineProvenance: readonly PriorLineProvenance[];
  }>;
  readonly onAdoptBranch: (
    proposal: BranchProposal,
    key: string,
    model: string,
    task: string,
  ) => Promise<{
    readonly ok: boolean;
    readonly message: string;
    readonly changes: readonly FileChange[];
    readonly priorLineProvenance: readonly PriorLineProvenance[];
  }>;
  readonly onAdoptField: (
    run: number | string,
    proposal: FieldProposal,
    written: FieldsWritten,
    task: string,
    model: string,
  ) => Promise<{
    readonly error: string | null;
    readonly newText?: string;
    readonly changes?: readonly FileChange[];
    readonly priorProvenance?: readonly PriorFieldProvenance[];
  }>;
  readonly onAppendEnding: (
    endingId: string,
    name: string,
    intent: string,
    seen: string,
    task: string,
    model: string,
  ) => Promise<{
    readonly error: string | null;
    readonly newText?: string;
    readonly changes?: readonly FileChange[];
    readonly priorProvenance?: readonly PriorFieldProvenance[];
  }>;
  readonly onCreateEntry: (
    entry: EntryDraft,
    task: string,
    model: string,
  ) => Promise<{
    readonly error: string | null;
    readonly created?: {
      readonly path: string;
      readonly text: string;
      readonly priorProvenance: readonly PriorFieldProvenance[];
    };
  }>;
  readonly onAdoptEntryBatch: (params: {
    readonly entryPath: string;
    readonly seen: string;
    readonly items: readonly FieldAdoptItem[];
    readonly taskId: string;
    readonly model: string;
  }) => Promise<{
    readonly error: string | null;
    readonly changes: readonly FileChange[];
    readonly priorProvenance: readonly PriorFieldProvenance[];
  }>;
  readonly onPlotWritten: () => void;
  readonly onUndoRecord: (
    record: PersistentUndoRecord,
  ) => Promise<string | null>;
}

interface Props {
  readonly findingKey: string;
  readonly originKind: "finding_fix" | "diagnostic_fix";
  readonly options: readonly FindingFixOption[];
  readonly blockedReason?: string | null;
  readonly fixAi: FindingFixAi;
  /** 初期展開状態（検証画面右パネル等では true）。 */
  readonly defaultOpen?: boolean;
  /** 採用成功時に親画面（例：CheckScreen の永続 Undo バナー）へ Undo 記録を通知する。 */
  readonly onUndoRegistered?: (record: PersistentUndoRecord) => void;
}

let nextUndoSeq = 1;

export function FindingFixDrawer({
  findingKey,
  originKind,
  options,
  blockedReason = null,
  fixAi,
  defaultOpen = false,
  onUndoRegistered,
}: Props) {
  const [open, setOpen] = useState(defaultOpen);
  const [selectedId, setSelectedId] = useState(options[0]?.id ?? "");
  const [selectedEntryPath, setSelectedEntryPath] = useState("");
  const [selectedFromScene, setSelectedFromScene] = useState("");
  const [bible, setBible] = useState<BibleData | null>(null);
  const [conceptSeen, setConceptSeen] = useState<string | null>(null);
  const [endingName, setEndingName] = useState("");
  const [endingIntent, setEndingIntent] = useState("");
  const initializedEndingRunRef = useRef<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<{
    readonly ok: boolean;
    readonly text: string;
  } | null>(null);
  const [localUndo, setLocalUndo] = useState<PersistentUndoRecord | null>(null);

  const activeOption =
    options.find((o) => o.id === selectedId) ?? options[0] ?? null;
  const activeTargetEntryPath = activeOption?.targetEntryPath ?? null;

  // W504 等で候補シーン一覧があるときは先頭を初期選択する。
  useEffect(() => {
    if (
      activeOption?.kind === "branch" &&
      activeOption.scene === null &&
      activeOption.candidateFromScenes.length > 0 &&
      !activeOption.candidateFromScenes.some((s) => s.id === selectedFromScene)
    ) {
      setSelectedFromScene(activeOption.candidateFromScenes[0]?.id ?? "");
    }
  }, [activeOption, selectedFromScene]);

  // 設定DB修正（entry）が開かれたときだけ最新の BibleData を読む（未指定時は自動選択せずユーザーに明示選択させる）。
  const needsBible = open && activeOption?.kind === "entry";
  useEffect(() => {
    void fixAi.settingsVersion;
    void activeTargetEntryPath;
    if (!needsBible) return;
    let live = true;
    readBible()
      .then((b) => {
        if (!live) return;
        setBible(b);
      })
      .catch(() => {
        if (live) setBible(null);
      });
    return () => {
      live = false;
    };
  }, [needsBible, fixAi.settingsVersion, activeTargetEntryPath]);

  // W702 エンディング追記時は最新の concept.md 内容を取得して `seen` に使う。
  const needsConcept = open && activeOption?.kind === "append_ending";
  useEffect(() => {
    void fixAi.settingsVersion;
    if (!needsConcept) return;
    let live = true;
    readConcept()
      .then((c) => {
        if (live) setConceptSeen(c.text ?? "");
      })
      .catch(() => {
        if (live) setConceptSeen(null);
      });
    return () => {
      live = false;
    };
  }, [needsConcept, fixAi.settingsVersion]);

  const effectiveEntryPath =
    activeOption === null
      ? null
      : (activeOption.targetEntryPath ??
        (selectedEntryPath === "" ? null : selectedEntryPath));
  const effectiveFromScene =
    activeOption === null
      ? null
      : activeOption.kind === "branch"
        ? (activeOption.scene ??
          (selectedFromScene === "" ? null : selectedFromScene))
        : activeOption.scene;

  // 選択対象（エントリ・接続元シーン・ルート）もキーに含め、対象切替後に古い案を誤採用する事故を防ぐ。
  const originKey =
    activeOption === null
      ? findingKey
      : `${findingKey}\u0000${activeOption.id}\u0000${effectiveEntryPath ?? ""}\u0000${effectiveFromScene ?? ""}\u0000${activeOption.route ?? ""}`;
  const origin: RunOrigin =
    originKind === "diagnostic_fix"
      ? { kind: "diagnostic_fix", diagnosticKey: originKey }
      : { kind: "finding_fix", findingKey: originKey };

  const result = fixAi.resultFor(originKey);
  const okResult = result?.kind === "ok" ? result : null;
  const failedResult = result?.kind === "failed" ? result : null;

  // W702 の AI 生成結果が届いたら実行ごとに 1 回だけ追記フォームを初期化する（編集中の手入力を潰さない）。
  const proposedEnding = useMemo(() => {
    if (
      activeOption?.kind !== "append_ending" ||
      activeOption.endingId === null ||
      okResult === null
    ) {
      return null;
    }
    return extractProposedEnding(okResult.fields, activeOption.endingId);
  }, [activeOption, okResult]);

  useEffect(() => {
    if (okResult === null) {
      initializedEndingRunRef.current = null;
      return;
    }
    if (
      proposedEnding !== null &&
      initializedEndingRunRef.current !== okResult.run
    ) {
      initializedEndingRunRef.current = okResult.run;
      setEndingName(proposedEnding.name);
      setEndingIntent(proposedEnding.intent);
    }
  }, [okResult, proposedEnding]);

  const entryFile =
    effectiveEntryPath === null || bible === null
      ? null
      : (bible.files.find((f) => f.path === effectiveEntryPath) ?? null);
  const entryType =
    entryFile?.entry == null || bible === null
      ? null
      : (bible.types.find((t) => t.id === entryFile.entry?.type_id) ?? null);
  const entryFieldMap = useMemo<ReadonlyMap<string, FieldDef>>(
    () => new Map((entryType?.fields ?? []).map((d) => [d.key, d] as const)),
    [entryType],
  );

  if (options.length === 0) {
    if (blockedReason === null) return null;
    return (
      <p className="t-caption t-3 ai-finding-fix-blocked">{blockedReason}</p>
    );
  }
  if (activeOption === null) return null;

  const built = buildFindingFixRequest(activeOption, {
    selectedEntryPath: selectedEntryPath === "" ? null : selectedEntryPath,
    selectedFromScene: selectedFromScene === "" ? null : selectedFromScene,
  });

  const runner = fixAi.runner({
    originKey,
    origin,
    actionKind: activeOption.kind,
    route: built.route,
    scene: built.scene,
    fixHint: built.fixHint,
  });

  const missingTargetReason =
    activeOption.kind === "entry" &&
    activeOption.targetEntryPath === null &&
    selectedEntryPath === ""
      ? "修正対象の設定DBエントリを選んでください"
      : activeOption.kind === "branch" &&
          activeOption.scene === null &&
          selectedFromScene === ""
        ? "接続元にする到達可能シーンを選んでください"
        : null;

  const disabledReason =
    missingTargetReason ??
    (fixAi.otherRunning(originKey) ? "ほかの AI タスクを実行しています" : null);

  const registerUndo = (rec: PersistentUndoRecord) => {
    if (onUndoRegistered !== undefined) {
      onUndoRegistered(rec);
    } else {
      setLocalUndo(rec);
    }
  };

  const runUndo = async () => {
    if (localUndo === null || busy) return;
    setBusy(true);
    setFeedback(null);
    const err = await fixAi.onUndoRecord(localUndo);
    setBusy(false);
    if (err === null) {
      setFeedback({ ok: true, text: `元に戻しました（${localUndo.label}）` });
      setLocalUndo(null);
    } else {
      setFeedback({ ok: false, text: err });
    }
  };

  const targetSceneFile =
    activeOption.scene === null
      ? null
      : (fixAi.scenes.find((s) => s.id === activeOption.scene)?.file ?? null);

  return (
    <div className="ai-finding-fix">
      {!defaultOpen && (
        <div className="ai-finding-fix-triggers">
          {options.map((opt) => {
            const active = open && opt.id === activeOption.id;
            return (
              <button
                key={opt.id}
                type="button"
                className={
                  opt.primary ? "btn btn-sm btn-primary" : "btn btn-sm"
                }
                aria-expanded={active}
                onClick={() => {
                  if (active) {
                    setOpen(false);
                  } else {
                    setSelectedId(opt.id);
                    setOpen(true);
                    setFeedback(null);
                  }
                }}
              >
                {opt.label}
              </button>
            );
          })}
        </div>
      )}

      {open && (
        <div className="ai-finding-fix-drawer">
          {defaultOpen && options.length > 1 && (
            <div className="ai-finding-fix-tabs" role="tablist">
              {options.map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  role="tab"
                  className={
                    opt.id === activeOption.id
                      ? "btn btn-sm btn-primary"
                      : "btn btn-sm"
                  }
                  aria-selected={opt.id === activeOption.id}
                  onClick={() => {
                    setSelectedId(opt.id);
                    setFeedback(null);
                  }}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          )}

          {/* setting_check の設定DB修正では対象エントリを選択する */}
          {activeOption.kind === "entry" &&
            activeOption.targetEntryPath === null && (
              <label className="field ai-finding-fix-picker">
                <span className="lbl">修正する設定DBエントリ</span>
                <select
                  className="select"
                  value={selectedEntryPath}
                  onChange={(e) => setSelectedEntryPath(e.target.value)}
                >
                  <option value="">選んでください</option>
                  {(bible?.files ?? []).map((f) => (
                    <option key={f.path} value={f.path}>
                      {f.entry !== null ? entryName(f.entry) : f.path}（{f.path}
                      ）
                    </option>
                  ))}
                </select>
              </label>
            )}

          {/* W504（到達不能シーン）では到達可能かつ insert_choice 適合な接続元シーンを選ぶ */}
          {activeOption.kind === "branch" && activeOption.scene === null && (
            <label className="field ai-finding-fix-picker">
              <span className="lbl">
                接続元シーン（ここから「{activeOption.targetSceneId}」へつなぐ）
              </span>
              <select
                className="select"
                value={selectedFromScene}
                onChange={(e) => setSelectedFromScene(e.target.value)}
              >
                {activeOption.candidateFromScenes.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.id} {s.title}（{s.file}）
                  </option>
                ))}
              </select>
            </label>
          )}

          <QuickRun
            runner={runner}
            scene={built.scene}
            label={okResult !== null ? "修正案を作り直す" : activeOption.label}
            disabledReason={disabledReason}
            requestKey={`${originKey}:${built.route ?? ""}:${built.scene ?? ""}`}
            origin={origin}
          />

          {(feedback !== null ||
            (onUndoRegistered === undefined && localUndo !== null)) && (
            <div className="ai-result-head">
              {feedback !== null ? (
                <p className={feedback.ok ? "notice" : "notice notice-warn"}>
                  {feedback.text}
                </p>
              ) : (
                <span className="t-caption t-2">
                  直前の変更を元に戻せます：{localUndo?.label}
                </span>
              )}
              {onUndoRegistered === undefined && localUndo !== null && (
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={busy}
                  onClick={() => void runUndo()}
                >
                  元に戻す
                </button>
              )}
            </div>
          )}

          {failedResult !== null && (
            <div className="ai-result-head">
              <p className="notice notice-warn">{failedResult.message}</p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => fixAi.onDismiss(originKey, failedResult.run)}
              >
                閉じる
              </button>
            </div>
          )}

          {okResult !== null && !fixAi.isRunningFor(originKey) && (
            <div className="ai-finding-fix-result">
              <div className="ai-result-head">
                <span className="t-caption t-3">{okResult.tokens}</span>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => fixAi.onDismiss(originKey, okResult.run)}
                >
                  結果を閉じる
                </button>
              </div>

              {/* 1. 本文行差分（finding_fix_scene） */}
              {activeOption.kind === "scene_diff" && (
                <>
                  <ProposalPanel
                    set={{
                      id: `fix-${originKey}-${okResult.run}`,
                      label: activeOption.label,
                      task: runner.info?.task.id ?? "finding_fix_scene",
                      model: okResult.model,
                      proposals: okResult.proposals,
                    }}
                    version={fixAi.savedVersion}
                    onAdopt={async (set, views) => {
                      const adopted = await fixAi.onAdoptSceneProposals(
                        set,
                        views,
                        {
                          blockDirty: true,
                          expectedFile: targetSceneFile,
                          expectedScene: activeOption.scene,
                        },
                      );
                      if (adopted.changes.length > 0) {
                        registerUndo({
                          id: nextUndoSeq++,
                          kind: "story",
                          label: `${activeOption.scene ?? "本文"} の修正採用`,
                          changes: adopted.changes,
                          priorLineProvenance: adopted.priorLineProvenance,
                        });
                        setFeedback({ ok: true, text: adopted.message });
                      } else {
                        setFeedback({ ok: false, text: adopted.message });
                      }
                      return adopted.message;
                    }}
                    onGoTo={fixAi.onGoToProposal}
                    rejected={
                      fixAi.rejectedProposals.get(
                        `fix-${originKey}-${okResult.run}`,
                      ) ?? NO_REJECTED
                    }
                    onToggleReject={fixAi.onToggleRejectProposal}
                  />
                  {okResult.proposals.length > 0 && (
                    <RefineBar
                      runner={runner}
                      scene={built.scene}
                      baseRequestKey={`${originKey}:${built.route ?? ""}`}
                      options={proposalsRefineOptions(okResult.proposals)}
                      fixHint={built.fixHint}
                      origin={origin}
                      disabledReason={disabledReason}
                      refineError={okResult.refineError ?? null}
                    />
                  )}
                </>
              )}

              {/* 2. あらすじ改訂案（plot_sync） */}
              {activeOption.kind === "plot" &&
                (okResult.plotDraft?.kind === "proposed" ? (
                  <div className="plot-ai-result">
                    <span className="lbl">今</span>
                    <pre className="code-box plot-ai-text">
                      {okResult.plotDraft.current === ""
                        ? "（あらすじはまだありません）"
                        : okResult.plotDraft.current}
                    </pre>
                    <span className="lbl">改訂案</span>
                    <pre className="code-box plot-ai-text card-proposal">
                      {okResult.plotDraft.proposed}
                    </pre>
                    <div className="ai-actions">
                      <button
                        type="button"
                        className="btn btn-sm btn-primary"
                        disabled={busy}
                        onClick={async () => {
                          const draft = okResult.plotDraft;
                          if (draft?.kind !== "proposed") return;
                          setBusy(true);
                          setFeedback(null);
                          try {
                            const res = await adoptPlotDraft(
                              draft.route,
                              draft.file,
                              draft.seen,
                              draft.proposed,
                              runner.info?.task.id ?? "plot_sync",
                              okResult.model,
                              fixAi.sessionId,
                            );
                            if (res.kind === "saved") {
                              fixAi.onPlotWritten();
                              registerUndo({
                                id: nextUndoSeq++,
                                kind: "story",
                                label: `あらすじ（${res.file}）の改訂採用`,
                                changes: [
                                  {
                                    path: res.file,
                                    before: res.before,
                                    after: res.text,
                                  },
                                ],
                                priorFieldProvenance:
                                  res.prior_provenance != null
                                    ? [res.prior_provenance]
                                    : [],
                              });
                              setFeedback({
                                ok: true,
                                text: `${res.file} へ改訂案を採用しました`,
                              });
                            } else {
                              setFeedback({
                                ok: false,
                                text: "外部であらすじが変わっていたため採用しませんでした",
                              });
                            }
                          } catch (e) {
                            setFeedback({ ok: false, text: String(e) });
                          } finally {
                            setBusy(false);
                          }
                        }}
                      >
                        あらすじに採用
                      </button>
                    </div>
                    <RefineBar
                      runner={runner}
                      scene={built.scene}
                      baseRequestKey={`${originKey}:${built.route ?? ""}`}
                      options={plotRefineOptions(
                        okResult.plotBody ?? okResult.plotDraft.proposed,
                      )}
                      fixHint={built.fixHint}
                      origin={origin}
                      disabledReason={disabledReason}
                      refineError={okResult.refineError ?? null}
                    />
                  </div>
                ) : (
                  <p className="notice notice-warn">
                    {okResult.notes[0] ??
                      "あらすじ改訂案を読めませんでした。もう一度試してください。"}
                  </p>
                ))}

              {/* 3. 分岐案（branch_ideas） */}
              {activeOption.kind === "branch" && (
                <BranchProposals
                  result={okResult}
                  scenes={fixAi.scenes}
                  hidden={fixAi.branchHidden}
                  onAdopt={async (proposal, key, model) => {
                    const invalid = validateBranchProposalForFix(
                      proposal,
                      activeOption,
                      effectiveFromScene,
                    );
                    if (invalid !== null) {
                      setFeedback({ ok: false, text: invalid });
                      return invalid;
                    }
                    const adopted = await fixAi.onAdoptBranch(
                      proposal,
                      key,
                      model,
                      runner.info?.task.id ?? "branch_ideas",
                    );
                    if (adopted.ok && adopted.changes.length > 0) {
                      registerUndo({
                        id: nextUndoSeq++,
                        kind: "story",
                        label: `分岐案「${proposal.label}」の採用`,
                        changes: adopted.changes,
                        priorLineProvenance: adopted.priorLineProvenance,
                        resetBranchKey: key,
                      });
                    }
                    setFeedback({ ok: adopted.ok, text: adopted.message });
                    return adopted.message;
                  }}
                  onReject={fixAi.onRejectBranch}
                />
              )}

              {/* 4. 企画書追記案（concept_questions → draft_concept propose_only） */}
              {activeOption.kind === "concept" &&
                (okResult.fields.length > 0 ? (
                  okResult.fields.map((fw) => (
                    <FieldProposals
                      key={fw.file}
                      written={fw}
                      run={okResult.run}
                      decisions={fixAi.fieldDecisions}
                      onAdopt={async (p) => {
                        const res = await fixAi.onAdoptField(
                          okResult.run,
                          p,
                          fw,
                          runner.info?.task.id ?? "draft_concept",
                          okResult.model,
                        );
                        if (
                          res.error === null &&
                          res.changes !== undefined &&
                          res.changes.length > 0
                        ) {
                          registerUndo({
                            id: nextUndoSeq++,
                            kind: "bible",
                            label: `企画書（${p.key}）の追記採用`,
                            changes: res.changes,
                            priorFieldProvenance: res.priorProvenance ?? [],
                            resetField: {
                              run: okResult.run,
                              proposal: p,
                              beforeText: fw.text,
                            },
                          });
                          setFeedback({
                            ok: true,
                            text: `企画書の項目「${p.key}」へ採用しました`,
                          });
                        }
                        return res.error;
                      }}
                      onReject={(p) => fixAi.onRejectField(okResult.run, p)}
                    />
                  ))
                ) : (
                  <p className="notice notice-warn">
                    {okResult.written ??
                      "企画書の追記案を読めませんでした。もう一度試してください。"}
                  </p>
                ))}

              {/* 5. W702 単一エンディング安全追記（append_concept_ending） */}
              {activeOption.kind === "append_ending" &&
                activeOption.endingId !== null && (
                  <div className="ai-ending-append-card">
                    <p className="t-caption t-2">
                      既存のエンディング定義を壊さず、
                      <span className="mono">{activeOption.endingId}</span>{" "}
                      だけを企画書の <code>endings</code> 末尾へ追記します。
                    </p>
                    <label className="field">
                      <span className="lbl">エンディング名</span>
                      <input
                        type="text"
                        className="input"
                        value={endingName}
                        placeholder={activeOption.endingId}
                        onChange={(e) => setEndingName(e.target.value)}
                      />
                    </label>
                    <label className="field">
                      <span className="lbl">このエンディングの狙い</span>
                      <textarea
                        className="textarea"
                        rows={2}
                        value={endingIntent}
                        onChange={(e) => setEndingIntent(e.target.value)}
                      />
                    </label>
                    <div className="ai-actions">
                      <button
                        type="button"
                        className="btn btn-sm btn-primary"
                        disabled={
                          busy ||
                          (endingName.trim() === "" &&
                            activeOption.endingId.trim() === "")
                        }
                        onClick={async () => {
                          setBusy(true);
                          setFeedback(null);
                          const res = await fixAi.onAppendEnding(
                            activeOption.endingId ?? "",
                            endingName.trim() || (activeOption.endingId ?? ""),
                            endingIntent.trim(),
                            conceptSeen ?? proposedEnding?.seen ?? "",
                            runner.info?.task.id ?? "draft_concept",
                            okResult.model,
                          );
                          setBusy(false);
                          if (res.error === null) {
                            if (res.newText !== undefined) {
                              setConceptSeen(res.newText);
                            }
                            if (
                              res.changes !== undefined &&
                              res.changes.length > 0
                            ) {
                              registerUndo({
                                id: nextUndoSeq++,
                                kind: "bible",
                                label: `エンディング ${activeOption.endingId} の企画書追記`,
                                changes: res.changes,
                                priorFieldProvenance: res.priorProvenance ?? [],
                              });
                            }
                            setFeedback({
                              ok: true,
                              text: `企画書の endings へ ${activeOption.endingId} を追記しました`,
                            });
                          } else {
                            setFeedback({ ok: false, text: res.error });
                          }
                        }}
                      >
                        企画書へ追記する
                      </button>
                    </div>
                  </div>
                )}

              {/* 6. 欠落エントリ新規作成案（draft_entries propose_only → create_ai_entry_only） */}
              {activeOption.kind === "create_entry" &&
                (okResult.pendingEntries !== undefined &&
                okResult.pendingEntries.length > 0 ? (
                  <PendingEntriesPanel
                    entries={okResult.pendingEntries}
                    onCreate={async (entry) => {
                      const res = await fixAi.onCreateEntry(
                        entry,
                        runner.info?.task.id ?? "draft_entries",
                        okResult.model,
                      );
                      if (res.error === null && res.created !== undefined) {
                        registerUndo({
                          id: nextUndoSeq++,
                          kind: "created_entry",
                          label: `新規エントリ ${res.created.path} の作成`,
                          path: res.created.path,
                          expectedText: res.created.text,
                          priorFieldProvenance: res.created.priorProvenance,
                        });
                        setFeedback({
                          ok: true,
                          text: `${res.created.path} を作成しました`,
                        });
                      }
                      return res.error;
                    }}
                  />
                ) : (
                  <p className="context-faint">
                    作成候補が見つかりませんでした。
                  </p>
                ))}

              {/* 7. 設定DBエントリ修正案（character_overhaul） */}
              {activeOption.kind === "entry" &&
                okResult.fieldCandidates !== undefined &&
                effectiveEntryPath !== null && (
                  <EntryOverhaulFixCards
                    candidates={okResult.fieldCandidates}
                    entryPath={effectiveEntryPath}
                    entryText={entryFile?.text ?? null}
                    entryValues={
                      entryFile?.entry != null
                        ? {
                            ...entryFile.entry.fields,
                            [BODY_KEY]: entryFile.entry.body,
                          }
                        : {}
                    }
                    entryTypeFields={
                      entryType !== null && entryFile?.entry != null
                        ? editableTypeFields(
                            formFields(entryType, entryFile.entry).fields,
                          )
                        : []
                    }
                    fieldMap={entryFieldMap}
                    busy={busy}
                    onAdoptCandidate={async (items) => {
                      if (
                        okResult.request != null &&
                        built.route != null &&
                        okResult.request !== built.route
                      ) {
                        setFeedback({
                          ok: false,
                          text: "対象エントリが切り替わったため採用しませんでした。もう一度修正案を作ってください",
                        });
                        return;
                      }
                      if (
                        entryFile === null ||
                        entryFile.text === null ||
                        entryFile.entry === null
                      ) {
                        setFeedback({
                          ok: false,
                          text: "対象エントリを読み込めませんでした",
                        });
                        return;
                      }
                      if (items.length === 0) {
                        setFeedback({
                          ok: false,
                          text: "型定義に適合する採用可能項目がありませんでした",
                        });
                        return;
                      }
                      setBusy(true);
                      setFeedback(null);
                      const res = await fixAi.onAdoptEntryBatch({
                        entryPath: effectiveEntryPath,
                        seen: entryFile.text,
                        items,
                        taskId: runner.info?.task.id ?? "character_overhaul",
                        model: okResult.model,
                      });
                      setBusy(false);
                      if (res.error === null) {
                        if (res.changes.length > 0) {
                          registerUndo({
                            id: nextUndoSeq++,
                            kind: "bible",
                            label: `${effectiveEntryPath} の項目採用`,
                            changes: res.changes,
                            priorFieldProvenance: res.priorProvenance,
                          });
                        }
                        setFeedback({
                          ok: true,
                          text: `${effectiveEntryPath} へ ${items.length}項目を採用しました`,
                        });
                      } else {
                        setFeedback({ ok: false, text: res.error });
                      }
                    }}
                  />
                )}
              {activeOption.kind === "entry" &&
                okResult.fieldCandidates !== undefined &&
                okResult.fieldCandidates.length > 0 && (
                  <RefineBar
                    runner={runner}
                    scene={null}
                    baseRequestKey={`${originKey}:${built.route ?? ""}`}
                    options={fieldCandidatesRefineOptions(
                      okResult.fieldCandidates,
                    )}
                    fixHint={built.fixHint}
                    origin={origin}
                    disabledReason={disabledReason}
                    refineError={okResult.refineError ?? null}
                  />
                )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function EntryOverhaulFixCards({
  candidates,
  entryPath,
  entryText,
  entryValues,
  entryTypeFields,
  fieldMap,
  busy,
  onAdoptCandidate,
}: {
  readonly candidates: readonly FieldCandidate[];
  readonly entryPath: string;
  readonly entryText: string | null;
  readonly entryValues: Readonly<Record<string, JsonValue>>;
  readonly entryTypeFields: readonly {
    readonly key: string;
    readonly label: string;
  }[];
  readonly fieldMap: ReadonlyMap<string, FieldDef>;
  readonly busy: boolean;
  readonly onAdoptCandidate: (
    items: readonly FieldAdoptItem[],
  ) => Promise<void>;
}) {
  const labels = useMemo(() => {
    const map: Record<string, string> = {};
    for (const f of entryTypeFields) map[f.key] = f.label;
    return map;
  }, [entryTypeFields]);

  if (candidates.length === 0) {
    return <p className="context-faint">設定DBの修正案を読めませんでした。</p>;
  }
  return (
    <div className="ai-field-proposals">
      {candidates.map((cand, idx) => {
        const resolved = resolveEntryOverhaulCandidate(
          cand,
          fieldMap,
          entryValues,
        );
        return (
          <article
            // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の設定DB修正候補は順序固定
            key={`${cand.label}-${idx}`}
            className="ai-field-proposal"
          >
            <header>
              <span className="tag tag-ai">
                {cand.label || `案 ${idx + 1}`}
              </span>
              <span className="context-faint">{entryPath}</span>
            </header>
            {cand.reason !== null && cand.reason.trim() !== "" && (
              <p className="t-caption t-2">{cand.reason}</p>
            )}
            <dl>
              {resolved.items.map((item) => (
                <div key={item.key}>
                  <dt>
                    {fieldLabel(item.key, labels)}（
                    {adoptModeLabel(
                      item.mode,
                      isEmptyFieldValue(entryValues[item.key]),
                    )}
                    ）
                  </dt>
                  <dd className="ai-field-current">
                    今：{proposalValueText(entryValues[item.key] ?? null)}
                  </dd>
                  <dd className="ai-field-proposed">
                    案：{proposalValueText(item.value)}
                  </dd>
                </div>
              ))}
            </dl>
            {resolved.skippedKeys.length > 0 && (
              <p className="t-caption t-3">
                型定義に合わないため除外：{resolved.skippedKeys.join("、")}
              </p>
            )}
            <div className="ai-actions">
              <button
                type="button"
                className="btn btn-sm btn-primary"
                disabled={
                  busy || entryText === null || resolved.items.length === 0
                }
                onClick={() => void onAdoptCandidate(resolved.items)}
              >
                この案を採用
              </button>
            </div>
          </article>
        );
      })}
    </div>
  );
}
