// キャラクター深掘りAI の作品単位共有ストア（T5-04、D097）：
// 設定DB（BibleScreen）と AI実行ワークベンチ（CharacterWorkbench）の間で
// 入力下書き・見直しチェック／モード・セッション基準全文・直近採用差分・ドライラン差分・
// FileChange ベース一括 Undo スタック・直列書き込みキューを 1 つに共有する。
// タスク種別切替によるアンマウントでも状態や進行中書き込みを失わず、作品切替（sessionKey）のみで初期化する。

import { useCallback, useEffect, useRef, useState } from "react";
import type { CharacterDevDraft } from "../bible/CharacterDevPanel.tsx";
import {
  buildDryRunDiffs,
  EMPTY_UNDO,
  type EntryUndoRecord,
  pruneEntryRecordMap,
  pushEntryUndo,
  removeEntryUndoById,
} from "../bible/characterDev.ts";
import { BODY_KEY } from "../bible/origin.ts";
import {
  adoptFieldProposals,
  restoreBibleFiles,
  snapshotEntry,
} from "../core/api.ts";
import type {
  AssistData,
  BibleData,
  FieldAdoptItem,
  FieldAdoptMode,
  FieldDiffItem,
  FileChange,
  IrDiagnostic,
  PriorFieldProvenance,
  PriorLineProvenance,
  SettingsWrittenExtra,
  Summary,
} from "../core/types.ts";

/** 影響指摘からの修正案採用 Undo 状態（タブ切替・絞り込みでアンマウントされても失わない。T5-05）。 */
export interface ImpactFindingUndoState {
  readonly run: number;
  readonly sceneSteps: readonly {
    readonly changes: readonly FileChange[];
    readonly priorLineProvenance: readonly PriorLineProvenance[];
  }[];
  readonly entryUndo: {
    readonly entryPath: string;
    readonly undoId: number;
    readonly adoptedKeys: readonly string[];
  } | null;
  readonly synopsisUndo: {
    readonly changes: readonly FileChange[];
    readonly priorFieldProvenance: readonly PriorFieldProvenance[];
  } | null;
}

export interface UseCharacterDevStoreOptions {
  readonly projectRoot: string | null;
  readonly openSeq: number;
  readonly sessionId?: number | null;
  readonly onResetDecisions: (decisionKeys: readonly string[]) => void;
  readonly onSettingsWritten: (
    written: {
      readonly assist: AssistData;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    } & SettingsWrittenExtra,
  ) => void;
  readonly onIdeasWritten: () => void;
}

export interface CharacterDevStore {
  readonly draftsByEntry: Readonly<Record<string, CharacterDevDraft>>;
  readonly baselineByEntry: Readonly<Record<string, string>>;
  readonly undoByEntry: Readonly<Record<string, readonly EntryUndoRecord[]>>;
  readonly impactUndoByFinding: Readonly<
    Record<string, ImpactFindingUndoState>
  >;
  readonly setImpactFindingUndo: (
    findingKey: string,
    updater: (
      prev: ImpactFindingUndoState | undefined,
    ) => ImpactFindingUndoState | undefined,
  ) => void;
  readonly lastDiffByEntry: Readonly<
    Record<
      string,
      { readonly postText: string; readonly diffs: readonly FieldDiffItem[] }
    >
  >;
  readonly dryRunByEntry: Readonly<
    Record<
      string,
      { readonly diffs: readonly FieldDiffItem[]; readonly label: string }
    >
  >;
  readonly overhaulUnchecked: ReadonlySet<string>;
  readonly overhaulModes: Readonly<Record<string, FieldAdoptMode>>;
  readonly mutating: boolean;
  readonly patchDraft: (
    entryPath: string,
    fallback: CharacterDevDraft,
    patch: Partial<CharacterDevDraft>,
  ) => void;
  readonly toggleOverhaulUnchecked: (slotKey: string) => void;
  readonly setOverhaulMode: (slotKey: string, mode: FieldAdoptMode) => void;
  readonly syncFromBible: (bible: BibleData) => void;
  readonly clearTransientDiffs: (entryPath: string) => void;
  readonly setDryRun: (
    entryPath: string,
    fallback: CharacterDevDraft,
    dryRun?: {
      readonly diffs: readonly FieldDiffItem[];
      readonly label: string;
    },
  ) => void;
  readonly adoptBatch: (params: {
    readonly entryPath: string;
    readonly seen: string;
    readonly items: readonly FieldAdoptItem[];
    readonly taskId: string;
    readonly model: string;
    readonly undoLabel: string;
    readonly snapshotReason?: string | null;
    readonly overhaulSlotKeys?: readonly string[];
    readonly decisionKeys?: readonly string[];
    readonly beforeEnqueue?: () => Promise<void>;
    readonly onApplied?: (bible: BibleData) => void;
  }) => Promise<{
    readonly error: string | null;
    readonly changedCount: number;
    readonly undoId: number | null;
    readonly snapshotFile: string | null;
    readonly snapshotProblem: string | null;
  }>;
  readonly undoChanges: (params: {
    readonly entryPath: string;
    readonly expectedUndoId?: number;
    readonly beforeEnqueue?: () => Promise<void>;
    readonly onApplied?: (bible: BibleData) => void;
  }) => Promise<{
    readonly error: string | null;
    readonly provenanceProblem: string | null;
  }>;
  readonly snapshot: (params: {
    readonly entryPath: string;
    readonly reason: string | null;
    readonly beforeEnqueue?: () => Promise<void>;
  }) => Promise<{
    readonly file: string | null;
    readonly error: string | null;
    readonly problem: string | null;
  }>;
}

export function useCharacterDevStore({
  projectRoot,
  openSeq,
  sessionId = null,
  onResetDecisions,
  onSettingsWritten,
  onIdeasWritten,
}: UseCharacterDevStoreOptions): CharacterDevStore {
  const sessionKey = `${projectRoot ?? ""}\u0000${openSeq}`;
  const sessionKeyRef = useRef(sessionKey);
  sessionKeyRef.current = sessionKey;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;

  const [draftsByEntry, setDraftsByEntry] = useState<
    Readonly<Record<string, CharacterDevDraft>>
  >({});
  const [baselineByEntry, setBaselineByEntry] = useState<
    Readonly<Record<string, string>>
  >({});
  const [undoByEntry, setUndoByEntry] = useState<
    Readonly<Record<string, readonly EntryUndoRecord[]>>
  >({});
  const [lastDiffByEntry, setLastDiffByEntry] = useState<
    Readonly<
      Record<
        string,
        { readonly postText: string; readonly diffs: readonly FieldDiffItem[] }
      >
    >
  >({});
  const [dryRunByEntry, setDryRunByEntry] = useState<
    Readonly<
      Record<
        string,
        { readonly diffs: readonly FieldDiffItem[]; readonly label: string }
      >
    >
  >({});
  const [overhaulUnchecked, setOverhaulUnchecked] = useState<
    ReadonlySet<string>
  >(() => new Set());
  const [overhaulModes, setOverhaulModes] = useState<
    Readonly<Record<string, FieldAdoptMode>>
  >({});
  const [impactUndoByFinding, setImpactUndoByFinding] = useState<
    Readonly<Record<string, ImpactFindingUndoState>>
  >({});
  const [mutating, setMutating] = useState(false);

  const undoRef = useRef(undoByEntry);
  undoRef.current = undoByEntry;
  const undoSeqRef = useRef(0);
  const queueRef = useRef<Promise<void>>(Promise.resolve());
  const latestBibleRef = useRef<BibleData | null>(null);
  const callbacksRef = useRef({
    onResetDecisions,
    onSettingsWritten,
    onIdeasWritten,
  });
  callbacksRef.current = {
    onResetDecisions,
    onSettingsWritten,
    onIdeasWritten,
  };

  // 作品切替時のみ全状態を初期化する（画面切替や AI タスク種別切替では維持する）。
  useEffect(() => {
    void projectRoot;
    void openSeq;
    latestBibleRef.current = null;
    undoRef.current = {};
    undoSeqRef.current = 0;
    setDraftsByEntry({});
    setBaselineByEntry({});
    setUndoByEntry({});
    setLastDiffByEntry({});
    setDryRunByEntry({});
    setOverhaulUnchecked(new Set());
    setOverhaulModes({});
    setImpactUndoByFinding({});
    setMutating(false);
  }, [projectRoot, openSeq]);

  const setImpactFindingUndo = useCallback(
    (
      findingKey: string,
      updater: (
        prev: ImpactFindingUndoState | undefined,
      ) => ImpactFindingUndoState | undefined,
    ) => {
      setImpactUndoByFinding((prev) => {
        const nextVal = updater(prev[findingKey]);
        if (nextVal === undefined) {
          if (!(findingKey in prev)) return prev;
          const copy = { ...prev };
          delete copy[findingKey];
          return copy;
        }
        return { ...prev, [findingKey]: nextVal };
      });
    },
    [],
  );

  const syncFromBible = useCallback((bible: BibleData) => {
    latestBibleRef.current = bible;
    const livePaths = new Set(bible.files.map((f) => f.path));
    setDraftsByEntry((prev) => pruneEntryRecordMap(prev, livePaths));
    setUndoByEntry((prev) => {
      const next = pruneEntryRecordMap(prev, livePaths);
      undoRef.current = next;
      return next;
    });
    setLastDiffByEntry((prev) => pruneEntryRecordMap(prev, livePaths));
    setDryRunByEntry((prev) => pruneEntryRecordMap(prev, livePaths));
    setBaselineByEntry((prev) => {
      const pruned = pruneEntryRecordMap(prev, livePaths);
      const merged: Record<string, string> = { ...pruned };
      let changed = pruned !== prev;
      for (const f of bible.files) {
        if (f.text !== null && !(f.path in merged)) {
          merged[f.path] = f.text;
          changed = true;
        }
      }
      return changed ? merged : prev;
    });
  }, []);

  const patchDraft = useCallback(
    (
      entryPath: string,
      fallback: CharacterDevDraft,
      patch: Partial<CharacterDevDraft>,
    ) => {
      setDraftsByEntry((prev) => ({
        ...prev,
        [entryPath]: { ...(prev[entryPath] ?? fallback), ...patch },
      }));
    },
    [],
  );

  const toggleOverhaulUnchecked = useCallback((slotKey: string) => {
    setOverhaulUnchecked((prev) => {
      const next = new Set(prev);
      if (next.has(slotKey)) next.delete(slotKey);
      else next.add(slotKey);
      return next;
    });
  }, []);

  const setOverhaulMode = useCallback(
    (slotKey: string, mode: FieldAdoptMode) => {
      setOverhaulModes((prev) => ({ ...prev, [slotKey]: mode }));
    },
    [],
  );

  const clearTransientDiffs = useCallback((entryPath: string) => {
    setLastDiffByEntry((prev) => {
      if (!(entryPath in prev)) return prev;
      const copy = { ...prev };
      delete copy[entryPath];
      return copy;
    });
    setDryRunByEntry((prev) => {
      if (!(entryPath in prev)) return prev;
      const copy = { ...prev };
      delete copy[entryPath];
      return copy;
    });
  }, []);

  const setDryRun = useCallback(
    (
      entryPath: string,
      fallback: CharacterDevDraft,
      dryRun?: {
        readonly diffs: readonly FieldDiffItem[];
        readonly label: string;
      },
    ) => {
      if (dryRun !== undefined) {
        setDryRunByEntry((prev) => ({ ...prev, [entryPath]: dryRun }));
        setDraftsByEntry((prev) => ({
          ...prev,
          [entryPath]: {
            ...(prev[entryPath] ?? fallback),
            impactSource: "dry_run",
          },
        }));
      } else {
        setDraftsByEntry((prev) => ({
          ...prev,
          [entryPath]: {
            ...(prev[entryPath] ?? fallback),
            impactSource: "recent",
          },
        }));
      }
    },
    [],
  );

  const adoptBatch: CharacterDevStore["adoptBatch"] = useCallback(
    ({
      entryPath,
      seen,
      items,
      taskId,
      model,
      undoLabel,
      snapshotReason = null,
      overhaulSlotKeys,
      decisionKeys,
      beforeEnqueue,
      onApplied,
    }) => {
      const capturedSession = sessionKeyRef.current;
      return new Promise((resolve) => {
        queueRef.current = queueRef.current.then(async () => {
          if (beforeEnqueue !== undefined) {
            await beforeEnqueue().catch(() => {});
          }
          if (sessionKeyRef.current !== capturedSession) {
            resolve({
              error: "作品が切り替わりました",
              changedCount: 0,
              undoId: null,
              snapshotFile: null,
              snapshotProblem: null,
            });
            return;
          }
          setMutating(true);
          let snapshotFile: string | null = null;
          let snapshotProblem: string | null = null;
          try {
            if (snapshotReason !== null) {
              const curEntry =
                latestBibleRef.current?.files.find((f) => f.path === entryPath)
                  ?.entry ?? null;
              const willChange =
                curEntry === null ||
                buildDryRunDiffs(items, (k) =>
                  k === BODY_KEY ? curEntry.body : curEntry.fields[k],
                ).length > 0;
              if (willChange) {
                try {
                  const snap = await snapshotEntry(entryPath, snapshotReason);
                  if (sessionKeyRef.current !== capturedSession) {
                    resolve({
                      error: "作品が切り替わりました",
                      changedCount: 0,
                      undoId: null,
                      snapshotFile: null,
                      snapshotProblem: null,
                    });
                    return;
                  }
                  snapshotFile = snap.file;
                  snapshotProblem = snap.provenance_problem;
                  callbacksRef.current.onIdeasWritten();
                } catch (e: unknown) {
                  resolve({
                    error: `退避メモを作れなかったため一括採用を中止しました：${String(e)}`,
                    changedCount: 0,
                    undoId: null,
                    snapshotFile: null,
                    snapshotProblem: null,
                  });
                  return;
                }
              }
            }

            if (sessionKeyRef.current !== capturedSession) {
              resolve({
                error: "作品が切り替わりました",
                changedCount: 0,
                undoId: null,
                snapshotFile,
                snapshotProblem,
              });
              return;
            }

            const written = await adoptFieldProposals(
              entryPath,
              items,
              seen,
              taskId,
              model,
              sessionIdRef.current,
            );
            if (sessionKeyRef.current !== capturedSession) {
              resolve({
                error: "作品が切り替わりました",
                changedCount: 0,
                undoId: null,
                snapshotFile,
                snapshotProblem,
              });
              return;
            }
            syncFromBible(written.bible);
            onApplied?.(written.bible);
            callbacksRef.current.onSettingsWritten(written);
            const edit = written.edit;
            if (edit.kind === "conflict") {
              resolve({
                error:
                  "直前の編集や外部の変更で対象項目が変わっていたため反映しませんでした。最新の内容を読み込みました",
                changedCount: 0,
                undoId: null,
                snapshotFile,
                snapshotProblem,
              });
              return;
            }
            if (edit.kind === "unsupported") {
              resolve({
                error: edit.message,
                changedCount: 0,
                undoId: null,
                snapshotFile,
                snapshotProblem,
              });
              return;
            }
            if (edit.kind === "saved") {
              const changes = edit.changes ?? [];
              const diffs = edit.diffs ?? [];
              const priorProvenance = edit.prior_provenance ?? [];
              let createdUndoId: number | null = null;
              if (changes.length > 0) {
                undoSeqRef.current += 1;
                createdUndoId = undoSeqRef.current;
                const record: EntryUndoRecord = {
                  id: createdUndoId,
                  entryPath,
                  label: undoLabel,
                  changes,
                  priorProvenance,
                  diffs,
                  snapshotFile,
                  postText: edit.text,
                  overhaulSlotKeys,
                  decisionKeys,
                };
                const nextUndo = pushEntryUndo(undoRef.current, record);
                undoRef.current = nextUndo;
                setUndoByEntry(nextUndo);
                if (diffs.length > 0) {
                  setLastDiffByEntry((prev) => ({
                    ...prev,
                    [entryPath]: { postText: edit.text, diffs },
                  }));
                } else {
                  setLastDiffByEntry((prev) => {
                    if (!(entryPath in prev)) return prev;
                    const copy = { ...prev };
                    delete copy[entryPath];
                    return copy;
                  });
                }
                setDryRunByEntry((prev) => {
                  if (!(entryPath in prev)) return prev;
                  const copy = { ...prev };
                  delete copy[entryPath];
                  return copy;
                });
                setDraftsByEntry((prev) => {
                  const curDraft = prev[entryPath];
                  if (
                    curDraft === undefined ||
                    curDraft.impactSource !== "dry_run"
                  ) {
                    return prev;
                  }
                  return {
                    ...prev,
                    [entryPath]: { ...curDraft, impactSource: "recent" },
                  };
                });
                if (
                  overhaulSlotKeys !== undefined &&
                  overhaulSlotKeys.length > 0
                ) {
                  setOverhaulUnchecked((prev) => {
                    const next = new Set(prev);
                    for (const k of overhaulSlotKeys) next.add(k);
                    return next;
                  });
                }
              }
              resolve({
                error: null,
                changedCount: diffs.length > 0 ? diffs.length : changes.length,
                undoId: createdUndoId,
                snapshotFile,
                snapshotProblem,
              });
              return;
            }
            resolve({
              error: null,
              changedCount: 0,
              undoId: null,
              snapshotFile,
              snapshotProblem,
            });
          } catch (e: unknown) {
            resolve({
              error: String(e),
              changedCount: 0,
              undoId: null,
              snapshotFile,
              snapshotProblem,
            });
          } finally {
            if (sessionKeyRef.current === capturedSession) {
              setMutating(false);
            }
          }
        });
      });
    },
    [syncFromBible],
  );

  const undoChanges: CharacterDevStore["undoChanges"] = useCallback(
    ({ entryPath, expectedUndoId, beforeEnqueue, onApplied }) => {
      const capturedSession = sessionKeyRef.current;
      return new Promise((resolve) => {
        queueRef.current = queueRef.current.then(async () => {
          if (beforeEnqueue !== undefined) {
            await beforeEnqueue().catch(() => {});
          }
          if (sessionKeyRef.current !== capturedSession) {
            resolve({
              error: "作品が切り替わりました",
              provenanceProblem: null,
            });
            return;
          }
          const top = (undoRef.current[entryPath] ?? EMPTY_UNDO).at(-1);
          if (top === undefined) {
            resolve({
              error: "取り消せる変更がありません",
              provenanceProblem: null,
            });
            return;
          }
          if (expectedUndoId !== undefined && top.id !== expectedUndoId) {
            resolve({
              error:
                "この変更の後に別の変更が加わったか、すでに取り消されています",
              provenanceProblem: null,
            });
            return;
          }
          setMutating(true);
          try {
            const restored = await restoreBibleFiles(
              top.changes,
              top.priorProvenance,
              sessionIdRef.current,
            );
            if (sessionKeyRef.current !== capturedSession) {
              resolve({
                error: "作品が切り替わりました",
                provenanceProblem: null,
              });
              return;
            }
            syncFromBible(restored.bible);
            onApplied?.(restored.bible);
            callbacksRef.current.onSettingsWritten(restored);

            const nextUndo = removeEntryUndoById(
              undoRef.current,
              entryPath,
              top.id,
            );
            undoRef.current = nextUndo;
            setUndoByEntry(nextUndo);

            const remaining = nextUndo[entryPath]?.at(-1);
            const restoredText =
              restored.bible.files.find((f) => f.path === entryPath)?.text ??
              null;
            setLastDiffByEntry((prev) => {
              if (
                remaining !== undefined &&
                remaining.diffs.length > 0 &&
                restoredText !== null &&
                remaining.postText === restoredText
              ) {
                return {
                  ...prev,
                  [entryPath]: {
                    postText: restoredText,
                    diffs: remaining.diffs,
                  },
                };
              }
              if (!(entryPath in prev)) return prev;
              const copy = { ...prev };
              delete copy[entryPath];
              return copy;
            });
            setDryRunByEntry((prev) => {
              if (!(entryPath in prev)) return prev;
              const copy = { ...prev };
              delete copy[entryPath];
              return copy;
            });
            setDraftsByEntry((prev) => {
              const curDraft = prev[entryPath];
              if (
                curDraft === undefined ||
                curDraft.impactSource !== "dry_run"
              ) {
                return prev;
              }
              return {
                ...prev,
                [entryPath]: { ...curDraft, impactSource: "recent" },
              };
            });
            if (
              top.overhaulSlotKeys !== undefined &&
              top.overhaulSlotKeys.length > 0
            ) {
              setOverhaulUnchecked((prev) => {
                const next = new Set(prev);
                for (const k of top.overhaulSlotKeys ?? []) next.delete(k);
                return next;
              });
            }
            if (top.decisionKeys !== undefined && top.decisionKeys.length > 0) {
              callbacksRef.current.onResetDecisions(top.decisionKeys);
            }
            resolve({
              error: null,
              provenanceProblem: restored.provenance_problem ?? null,
            });
          } catch (e: unknown) {
            resolve({
              error: `取り消せません（${top.label}）：${String(e)}`,
              provenanceProblem: null,
            });
          } finally {
            if (sessionKeyRef.current === capturedSession) {
              setMutating(false);
            }
          }
        });
      });
    },
    [syncFromBible],
  );

  const snapshot: CharacterDevStore["snapshot"] = useCallback(
    ({ entryPath, reason, beforeEnqueue }) => {
      const capturedSession = sessionKeyRef.current;
      return new Promise((resolve) => {
        queueRef.current = queueRef.current.then(async () => {
          if (beforeEnqueue !== undefined) {
            await beforeEnqueue().catch(() => {});
          }
          if (sessionKeyRef.current !== capturedSession) {
            resolve({
              file: null,
              error: "作品が切り替わりました",
              problem: null,
            });
            return;
          }
          setMutating(true);
          try {
            const res = await snapshotEntry(entryPath, reason);
            if (sessionKeyRef.current !== capturedSession) {
              resolve({
                file: null,
                error: "作品が切り替わりました",
                problem: null,
              });
              return;
            }
            callbacksRef.current.onIdeasWritten();
            resolve({
              file: res.file,
              error: null,
              problem: res.provenance_problem,
            });
          } catch (e: unknown) {
            resolve({ file: null, error: String(e), problem: null });
          } finally {
            if (sessionKeyRef.current === capturedSession) {
              setMutating(false);
            }
          }
        });
      });
    },
    [],
  );

  return {
    draftsByEntry,
    baselineByEntry,
    undoByEntry,
    impactUndoByFinding,
    setImpactFindingUndo,
    lastDiffByEntry,
    dryRunByEntry,
    overhaulUnchecked,
    overhaulModes,
    mutating,
    patchDraft,
    toggleOverhaulUnchecked,
    setOverhaulMode,
    syncFromBible,
    clearTransientDiffs,
    setDryRun,
    adoptBatch,
    undoChanges,
    snapshot,
  };
}
