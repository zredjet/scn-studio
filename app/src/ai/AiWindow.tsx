// AI ワークスペース別ウィンドウ（T5-17、D101）：
// プレビュー別ウィンドウ（PreviewWindow.tsx）と同じマルチウィンドウ構成で、
// AI ワークベンチ（AiScreen）を独立したウィンドウとして開き、メインウィンドウと現在地・書き込み・画面遷移を双方向同期する。

import {
  type SetStateAction,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ProjectView, WorkspaceLatest } from "../app/helpers.ts";
import { composeFindingFixAi, useAiAdapters } from "../app/useAiAdapters.ts";
import { useAiConnections } from "../app/useAiConnections.ts";
import { useAiWorkflow } from "../app/useAiWorkflow.ts";
import { useCharacterDevStore } from "../app/useCharacterDevStore.ts";
import {
  classifyAiWindowWorkspaceEvent,
  evaluateAiWindowSnapshot,
} from "../app/workspaceSyncReducer.ts";
import { fieldOrigins } from "../bible/origin.ts";
import {
  aiBranchDelete,
  aiBranchDiff,
  aiBranchMerge,
  closeThisWindow,
  confirm,
  currentProjectSnapshot,
  notifyAiWindowMutation,
  notifyAiWindowNavigate,
  onAiContextSync,
  onAiProjectChanged,
  onWorkspaceChanged,
  prepareAiTask,
  readAiContext,
  readReviewSummary,
  setUiZoom,
} from "../core/api.ts";
import type {
  AiProposalView,
  AiWindowContext,
  AiWindowMutation,
  AssistData,
  BibleData,
  IrDiagnostic,
  OpenedProject,
  ReviewSummary,
  SettingsWrittenExtra,
  Summary,
} from "../core/types.ts";
import {
  loadViewPrefs,
  observeTheme,
  parseViewPrefs,
  type ThemeChoice,
  VIEW_PREFS_KEY,
} from "../shell/viewPrefs.ts";
import { AiScreen } from "./AiScreen.tsx";
import type { AiAdoptAdapter } from "./adoptTypes.ts";
import {
  describeSyncedContext,
  needsProjectSnapshotReload,
} from "./aiWindowSync.ts";
import type { FindingRecord } from "./model.ts";
import { useAiBatch } from "./useAiBatch.ts";
import { useAiCompare } from "./useAiCompare.ts";
import { useAiHistory } from "./useAiHistory.ts";
import { useAiTranslateBatch } from "./useAiTranslateBatch.ts";

const NOOP = () => {};

function toProjectView(snap: OpenedProject): ProjectView {
  return {
    sessionId: snap.session_id,
    diskRevision: snap.disk_revision,
    root: snap.root,
    title: snap.title,
    brackets: snap.brackets,
    summary: snap.summary,
    checks: snap.checks,
    files: snap.files.map((f) => f.path),
  };
}

export function AiWindow() {
  const [theme, setTheme] = useState<ThemeChoice>(() => loadViewPrefs().theme);
  const [project, setProject] = useState<ProjectView | null>(null);
  const [assist, setAssist] = useState<AssistData | null>(null);
  const [synced, setSynced] = useState<AiWindowContext | null>(null);
  const [followMain, setFollowMain] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [openSeq, setOpenSeq] = useState(0);
  const [savedVersion, setSavedVersion] = useState(0);
  const [settingsVersion, setSettingsVersion] = useState(0);
  const [plotVersion, setPlotVersion] = useState(0);
  const [notesVersion, setNotesVersion] = useState(0);
  const lastRequestedSeqRef = useRef<number>(0);
  const applyExternalTaskRequestRef = useRef<
    (req: {
      readonly task: string;
      readonly scene?: string | null;
      readonly file?: string | null;
      readonly lang?: string | null;
      readonly seq: number;
    }) => void
  >(() => {});
  const [dirty, setDirty] = useState<ReadonlySet<string>>(() => new Set());
  const [adoptedSkeleton, setAdoptedSkeleton] = useState<{
    readonly run: number;
    readonly ids: ReadonlySet<string>;
  } | null>(null);
  const adoptedSkeletonRef = useRef(adoptedSkeleton);
  adoptedSkeletonRef.current = adoptedSkeleton;

  const buffers = useRef(new Map<string, string>());
  const saved = useRef(new Map<string, string>());
  const mergeBases = useRef(new Map<string, string>());
  const aiRun = useRef(Date.now() + 1_000_000);
  const syncedRef = useRef<AiWindowContext | null>(null);
  const projectRootRef = useRef<string | null>(null);
  const sessionIdRef = useRef<number | null>(null);
  /** `workspace-changed` 通知専用の単調リビジョン水線（スナップショットでは更新しない）。 */
  const wsEventDiskRevisionRef = useRef<number | null>(null);
  /** `currentProjectSnapshot` 専用の単調リビジョン水線（古いスナップショットによる逆行を防ぐ）。 */
  const snapshotDiskRevisionRef = useRef<number | null>(null);
  const mainOpenSeqRef = useRef<number | null>(null);
  const snapshotSeq = useRef(0);
  const bumpProposalsRef = useRef<() => void>(() => {});

  // メインウィンドウのテーマ・表示倍率切替（T5-08・T4-30）を別ウィンドウへ即座に同期する。
  useEffect(() => observeTheme(theme), [theme]);
  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key === null) {
        const next = loadViewPrefs();
        setTheme(next.theme);
        void setUiZoom(next.zoom).catch(() => {});
      } else if (event.key === VIEW_PREFS_KEY) {
        const next = parseViewPrefs(event.newValue);
        setTheme(next.theme);
        void setUiZoom(next.zoom).catch(() => {});
      }
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  const resetForProjectSwitch = useCallback(() => {
    mergeBases.current.clear();
    adoptedSkeletonRef.current = null;
    setAdoptedSkeleton(null);
    setOpenSeq((n) => n + 1);
  }, []);

  const applySnapshot = useCallback(
    (snap: OpenedProject | null) => {
      if (snap === null) {
        const hadProject =
          projectRootRef.current !== null || sessionIdRef.current !== null;
        buffers.current = new Map();
        saved.current = new Map();
        mergeBases.current.clear();
        projectRootRef.current = null;
        sessionIdRef.current = null;
        wsEventDiskRevisionRef.current = null;
        snapshotDiskRevisionRef.current = null;
        setDirty(new Set());
        setProject(null);
        setAssist(null);
        if (hadProject) {
          resetForProjectSwitch();
        }
        return;
      }
      const snapDecision = evaluateAiWindowSnapshot({
        currentSessionId: sessionIdRef.current,
        lastSnapshotDiskRevision: snapshotDiskRevisionRef.current,
        lastEventDiskRevision: wsEventDiskRevisionRef.current,
        snapshot: snap,
      });
      if (snapDecision.kind === "ignore_stale_snapshot") {
        return;
      }
      const switched =
        projectRootRef.current !== snap.root ||
        (snap.session_id !== undefined &&
          sessionIdRef.current !== null &&
          sessionIdRef.current !== snap.session_id);
      projectRootRef.current = snap.root;
      if (snap.session_id !== undefined) {
        sessionIdRef.current = snap.session_id;
      }
      if (switched) {
        wsEventDiskRevisionRef.current = null;
      }
      snapshotDiskRevisionRef.current = snapDecision.nextSnapshotDiskRevision;
      buffers.current = new Map(snap.files.map((f) => [f.path, f.text]));
      // saved は必ずディスク上の基準本文（disk）から組み立て、未保存バッファを保存済み扱いしない。
      saved.current = new Map(
        snap.files.map((f) => [f.path, f.disk ?? f.text]),
      );
      const dirtyFromSnap = new Set(
        snap.files.filter((f) => f.dirty === true).map((f) => f.path),
      );
      if (syncedRef.current !== null) {
        for (const p of syncedRef.current.dirtyChapters) dirtyFromSnap.add(p);
      }
      setDirty(dirtyFromSnap);
      if (switched) {
        resetForProjectSwitch();
      }
      setProject(toProjectView(snap));
      setAssist(snap.assist);
      setError(null);
      return snapDecision.needsFollowupReload;
    },
    [resetForProjectSwitch],
  );

  const reloadSnapshot = useCallback(() => {
    const seq = ++snapshotSeq.current;
    currentProjectSnapshot()
      .then((snap) => {
        if (seq === snapshotSeq.current) {
          const needsFollowup = applySnapshot(snap);
          if (needsFollowup === true) reloadSnapshot();
        }
      })
      .catch((e: unknown) => {
        if (seq === snapshotSeq.current) setError(String(e));
      });
  }, [applySnapshot]);

  // 初回ロードとメインウィンドウからの同期イベント購読（購読を先に張ってから初期取得する）。
  useEffect(() => {
    let live = true;
    const handleSync = (next: AiWindowContext) => {
      const prev = syncedRef.current;
      syncedRef.current = next;
      setSynced(next);
      setDirty(new Set(next.dirtyChapters));
      const sameProjectReopened =
        mainOpenSeqRef.current !== null &&
        mainOpenSeqRef.current !== next.openSeq;
      mainOpenSeqRef.current = next.openSeq;
      if (sameProjectReopened) {
        resetForProjectSwitch();
      }
      if (prev === null || prev.settingsVersion !== next.settingsVersion) {
        setSettingsVersion((n) => n + 1);
      }
      if (prev === null || prev.plotVersion !== next.plotVersion) {
        setPlotVersion((n) => n + 1);
      }
      if (prev === null || prev.savedVersion !== next.savedVersion) {
        setSavedVersion((n) => n + 1);
      }
      if (
        next.notesVersion !== undefined &&
        (prev === null || prev.notesVersion !== next.notesVersion)
      ) {
        setNotesVersion((n) => n + 1);
      }
      if (
        next.requestedSeq !== undefined &&
        next.requestedTask != null &&
        next.requestedSeq !== lastRequestedSeqRef.current
      ) {
        lastRequestedSeqRef.current = next.requestedSeq;
        applyExternalTaskRequestRef.current({
          task: next.requestedTask,
          scene: next.requestedScene ?? null,
          file: next.requestedFile ?? null,
          lang: next.requestedLang ?? null,
          seq: next.requestedSeq,
        });
      }
      if (needsProjectSnapshotReload(prev, next)) {
        reloadSnapshot();
      }
    };

    const unlistenSync = onAiContextSync((ctx) => {
      if (live) handleSync(ctx);
    });
    const unlistenProject = onAiProjectChanged((ev) => {
      if (!live) return;
      sessionIdRef.current = ev.session_id;
      wsEventDiskRevisionRef.current = null;
      snapshotDiskRevisionRef.current = null;
      projectRootRef.current = ev.root;
      resetForProjectSwitch();
      reloadSnapshot();
    });
    const unlistenWs = onWorkspaceChanged((wsEvent) => {
      if (!live) return;
      const decision = classifyAiWindowWorkspaceEvent(
        sessionIdRef.current,
        wsEventDiskRevisionRef.current,
        wsEvent,
      );
      if (decision.kind !== "apply") return;
      if (decision.nextEventDiskRevision !== null) {
        wsEventDiskRevisionRef.current = decision.nextEventDiskRevision;
      }
      if (decision.needsSnapshotReload) reloadSnapshot();
      if (decision.bumpSettings) setSettingsVersion((n) => n + 1);
      if (decision.bumpPlot) setPlotVersion((n) => n + 1);
      if (decision.bumpSaved) setSavedVersion((n) => n + 1);
      if (decision.bumpNotes) setNotesVersion((n) => n + 1);
      if (decision.bumpProposals) bumpProposalsRef.current();
    });

    const initialSeq = ++snapshotSeq.current;
    void Promise.all([currentProjectSnapshot(), readAiContext()])
      .then(([snap, ctx]) => {
        if (!live) return;
        if (initialSeq === snapshotSeq.current) {
          applySnapshot(snap);
        }
        // 先にライブ同期が届いていれば古い readAiContext で上書きしない。
        if (ctx !== null && syncedRef.current === null) {
          syncedRef.current = ctx;
          mainOpenSeqRef.current = ctx.openSeq;
          setSynced(ctx);
          setDirty((prev) => new Set([...prev, ...ctx.dirtyChapters]));
        }
      })
      .catch((e: unknown) => {
        if (live) setError(String(e));
      });

    return () => {
      live = false;
      void unlistenSync.then((f) => f());
      void unlistenProject.then((f) => f());
      void unlistenWs.then((f) => f());
    };
  }, [applySnapshot, reloadSnapshot, resetForProjectSwitch]);

  const currentScene = followMain ? (synced?.currentScene ?? null) : null;

  const latest = useRef<WorkspaceLatest>({
    project,
    currentFile: null,
    dirty,
    conflicts: new Map(),
    modes: new Map(),
    currentScene,
    assist,
    settingsDrafts: new Set(),
    screen: "ai",
    narrow: false,
  });
  latest.current = {
    project,
    currentFile: null,
    dirty,
    conflicts: new Map(),
    modes: new Map(),
    currentScene,
    assist,
    settingsDrafts: new Set(),
    screen: "ai",
    narrow: false,
  };

  const notifyMutation = useCallback((event: AiWindowMutation) => {
    void notifyAiWindowMutation(event).catch(() => {});
  }, []);

  const showSummary = useCallback(
    (summary: Summary, checks?: readonly IrDiagnostic[]) => {
      setProject((p) =>
        p === null ? null : { ...p, summary, checks: checks ?? p.checks },
      );
    },
    [],
  );

  const whenIdle = useCallback((update: () => void) => {
    update();
  }, []);

  const projectRoot = project?.root ?? null;
  const aiConn = useAiConnections({
    projectRoot,
    openSeq,
    savedVersion,
    settingsVersion,
    notesVersion,
    latest,
    aiRun,
  });

  const [reviewSummary, setReviewSummary] = useState<ReviewSummary | null>(
    null,
  );
  const [reviewError, setReviewError] = useState<string | null>(null);
  const dirtySettingsSet = useMemo(
    () => new Set(synced?.dirtySettings ?? []),
    [synced?.dirtySettings],
  );
  useEffect(() => {
    void openSeq;
    void projectRoot;
    setReviewSummary(null);
    setReviewError(null);
  }, [openSeq, projectRoot]);
  useEffect(() => {
    void openSeq;
    void savedVersion;
    void aiConn.provenanceVersion;
    if (projectRoot === null) {
      setReviewSummary(null);
      setReviewError(null);
      return;
    }
    let live = true;
    readReviewSummary({
      expectedSessionId: project?.sessionId ?? sessionIdRef.current ?? null,
    })
      .then((s) => {
        if (live) {
          setReviewSummary(s);
          setReviewError(null);
        }
      })
      .catch((e: unknown) => {
        if (live) {
          setReviewSummary(null);
          setReviewError(String(e));
        }
      });
    return () => {
      live = false;
    };
  }, [
    projectRoot,
    project?.sessionId,
    openSeq,
    savedVersion,
    aiConn.provenanceVersion,
  ]);

  const onSettingsWritten = useCallback(
    (
      result: {
        readonly assist: AssistData;
        readonly summary: Summary;
        readonly checks: readonly IrDiagnostic[];
      } & SettingsWrittenExtra,
    ) => {
      setAssist(result.assist);
      showSummary(result.summary, result.checks);
      setSettingsVersion((v) => v + 1);
      if (result.ai_fields !== undefined) {
        aiConn.setAiFieldMap(fieldOrigins(result.ai_fields));
      }
      if (
        result.provenance_problem !== undefined &&
        result.provenance_problem !== null
      ) {
        setError(
          `出自の記録（ai/provenance.jsonl）を書けませんでした：${result.provenance_problem}`,
        );
      }
      notifyMutation({ kind: "settings" });
    },
    [aiConn.setAiFieldMap, showSummary, notifyMutation],
  );

  // useAiWorkflow 経由の書き込みを検知してメインウィンドウへ通知するラッパ。
  // onSettingsWritten 経由の設定書き込みはすでに notifyMutation({ kind: "settings" }) を送るため重複通知しない。
  const setWorkflowSavedVersion = useCallback(
    (update: SetStateAction<number>) => {
      setSavedVersion(update);
      notifyMutation({ kind: "story" });
    },
    [notifyMutation],
  );
  const setAdaptersSettingsVersion = useCallback(
    (update: SetStateAction<number>) => {
      setSettingsVersion(update);
      notifyMutation({ kind: "settings" });
    },
    [notifyMutation],
  );
  const setWorkflowPlotVersion = useCallback(
    (update: SetStateAction<number>) => {
      setPlotVersion(update);
      notifyMutation({ kind: "plot" });
    },
    [notifyMutation],
  );
  const setAdaptersIdeasVersion = useCallback(
    (_update: SetStateAction<number>) => {
      notifyMutation({ kind: "ideas" });
    },
    [notifyMutation],
  );

  const aiWork = useAiWorkflow({
    projectRoot,
    screen: "ai",
    openSeq,
    savedVersion,
    buffers,
    saved,
    mergeBases,
    latest,
    aiRun,
    replaceText: NOOP,
    showSummary,
    whenIdle,
    onSettingsWritten,
    setProject,
    setScreen: NOOP,
    setCurrentFile: NOOP,
    setAnalysis: NOOP,
    setFocus: NOOP,
    setDirty,
    setConflicts: NOOP,
    setSavedVersion: setWorkflowSavedVersion,
    setSettingsVersion,
    setPlotVersion: setWorkflowPlotVersion,
    blockDirtyStoryWrites: true,
  });
  bumpProposalsRef.current = aiWork.bumpProposalsVersion;
  applyExternalTaskRequestRef.current = (req) => {
    aiWork.setAiScreenRequest(req);
  };

  const onProductionMutated = useCallback(
    (info: { readonly file: string; readonly lang?: string | null }) => {
      setNotesVersion((v) => v + 1);
      aiConn.bumpProvenance();
      notifyMutation({
        kind: "notes",
        session_id: project?.sessionId ?? sessionIdRef.current ?? undefined,
        file: info.file,
        lang: info.lang ?? null,
      });
    },
    [aiConn.bumpProvenance, notifyMutation, project?.sessionId],
  );

  const aiHistory = useAiHistory({
    projectRoot,
    sessionId: project?.sessionId ?? sessionIdRef.current,
    openSeq,
  });

  const aiCompare = useAiCompare({
    sessionId: project?.sessionId ?? sessionIdRef.current,
    openSeq,
    aiRun,
  });

  const aiBatch = useAiBatch({
    projectRoot,
    sessionId: project?.sessionId ?? sessionIdRef.current,
    openSeq,
    savedVersion,
    textVersion: savedVersion,
    settingsVersion,
    aiRun,
    onBatchDone: aiWork.bumpDrift,
  });

  const aiTranslateBatch = useAiTranslateBatch({
    projectRoot,
    sessionId: project?.sessionId ?? sessionIdRef.current,
    openSeq,
    savedVersion,
    notesVersion,
    settingsVersion,
    aiRun,
  });

  const aiAdapters = useAiAdapters({
    hasProject: project !== null,
    projectRoot,
    openSeq,
    aiState: aiConn.aiState,
    aiTests: aiConn.aiTests,
    aiTasks: aiConn.aiTasks,
    aiTaskConnections: aiConn.aiTaskConnections,
    aiRoles: aiConn.aiRoles,
    aiHasActiveRoles: aiConn.aiHasActiveRoles,
    aiActiveConnection: aiConn.aiActiveConnection,
    extraActiveRuns:
      aiCompare.runningCount +
      (aiBatch.running ? 1 : 0) +
      (aiTranslateBatch.running ? 1 : 0),
    aiRunState: aiWork.aiRunState,
    aiAutoRun: aiWork.aiAutoRun,
    summarizeRun: aiWork.summarizeRun,
    aiResults: aiWork.aiResults,
    findingFixResults: aiWork.findingFixResults,
    clearFindingFixResult: aiWork.clearFindingFixResult,
    aiFindings: aiWork.aiFindings,
    hiddenResults: aiWork.hiddenResults,
    ideaHidden: aiWork.ideaHidden,
    chooseTaskConnection: aiConn.chooseTaskConnection,
    runTask: aiWork.runTask,
    cancelTaskRun: aiWork.cancelTaskRun,
    hideResult: aiWork.hideResult,
    setIdeasVersion: setAdaptersIdeasVersion,
    setSettingsVersion: setAdaptersSettingsVersion,
    setAiFieldMap: aiConn.setAiFieldMap,
  });

  const onIdeasWritten = useCallback(() => {
    notifyMutation({ kind: "ideas" });
  }, [notifyMutation]);

  const onPlotWritten = useCallback(() => {
    setPlotVersion((v) => v + 1);
    notifyMutation({ kind: "plot" });
  }, [notifyMutation]);

  const characterDevStore = useCharacterDevStore({
    projectRoot,
    openSeq,
    sessionId: project?.sessionId ?? sessionIdRef.current,
    onResetDecisions: aiAdapters.characterDevAi.onResetDecisions,
    onSettingsWritten,
    onIdeasWritten,
  });

  const navigateMain = useCallback(
    (target: Parameters<typeof notifyAiWindowNavigate>[0]) => {
      void notifyAiWindowNavigate(target).catch(() => {});
    },
    [],
  );

  const goToFindingInMain = useCallback(
    (record: FindingRecord) => {
      if (record.finding.file === null || record.finding.span === null) return;
      navigateMain({
        kind: "location",
        file: record.finding.file,
        offset: record.finding.span[0],
        lineId: record.finding.line,
      });
    },
    [navigateMain],
  );

  const goToProposalInMain = useCallback(
    (view: AiProposalView) => {
      if (view.file === null) return;
      navigateMain({
        kind: "location",
        file: view.file,
        offset: view.span?.[0] ?? 0,
        lineId: view.proposal.line,
      });
    },
    [navigateMain],
  );

  const characterDevAi = useMemo(
    () => ({
      ...aiAdapters.characterDevAi,
      impactFix: {
        ...aiAdapters.impactFixRunnerAi,
        savedVersion,
        plotVersion,
        undoByEntry: characterDevStore.undoByEntry,
        impactUndoByFinding: characterDevStore.impactUndoByFinding,
        setImpactFindingUndo: characterDevStore.setImpactFindingUndo,
        onAdoptSceneProposals: aiWork.adoptWithChanges,
        onUndoStoryChanges: aiWork.restoreStoryChanges,
        onAdoptEntryBatch: characterDevStore.adoptBatch,
        onUndoEntry: (
          entryPath: string,
          expectedUndoId?: number,
          onApplied?: (bible: BibleData) => void,
        ) =>
          characterDevStore.undoChanges({
            entryPath,
            expectedUndoId,
            onApplied,
          }),
        onPlotWritten,
        rejectedProposals: aiWork.rejectedProposals,
        onToggleRejectProposal: aiWork.toggleReject,
        onGoToProposal: goToProposalInMain,
      },
    }),
    [
      aiAdapters.characterDevAi,
      aiAdapters.impactFixRunnerAi,
      savedVersion,
      plotVersion,
      aiWork.adoptWithChanges,
      aiWork.restoreStoryChanges,
      aiWork.rejectedProposals,
      aiWork.toggleReject,
      characterDevStore.undoByEntry,
      characterDevStore.impactUndoByFinding,
      characterDevStore.setImpactFindingUndo,
      characterDevStore.adoptBatch,
      characterDevStore.undoChanges,
      onPlotWritten,
      goToProposalInMain,
    ],
  );

  // Wave 1（T6-06、D103）：別ウィンドウでもメインウィンドウと同一の指摘修正ドロワーを提供する。
  const findingFixAi = useMemo(
    () =>
      composeFindingFixAi({
        runnerAi: aiAdapters.findingFixRunnerAi,
        savedVersion,
        settingsVersion,
        sessionId: project?.sessionId ?? sessionIdRef.current,
        getCurrentSessionId: () => sessionIdRef.current,
        scenes: project?.summary.scenes ?? [],
        rejectedProposals: aiWork.rejectedProposals,
        onToggleRejectProposal: aiWork.toggleReject,
        onGoToProposal: goToProposalInMain,
        fieldDecisions: aiWork.fieldDecisions,
        onRejectField: aiWork.rejectField,
        branchHidden: aiWork.branchHidden,
        onRejectBranch: (key) =>
          aiWork.setBranchHidden((h) => new Set(h).add(key)),
        onAdoptSceneProposals: aiWork.adoptWithChanges,
        onAdoptBranch: aiWork.adoptBranchWithUndo,
        onAdoptField: aiWork.adoptFieldWithUndo,
        onAppendEnding: aiWork.appendConceptEndingWithUndo,
        onCreateEntry: aiWork.createPendingEntryWithUndo,
        onPlotWritten,
        onSettingsWritten,
        setSettingsVersion,
        restoreStoryChanges: aiWork.restoreStoryChanges,
        undoBibleChanges: aiWork.undoBibleChanges,
        undoCreatedAiEntry: aiWork.undoCreatedAiEntry,
      }),
    [
      aiAdapters.findingFixRunnerAi,
      savedVersion,
      settingsVersion,
      project?.sessionId,
      project?.summary.scenes,
      aiWork.rejectedProposals,
      aiWork.toggleReject,
      goToProposalInMain,
      aiWork.fieldDecisions,
      aiWork.rejectField,
      aiWork.branchHidden,
      aiWork.setBranchHidden,
      aiWork.adoptWithChanges,
      aiWork.adoptBranchWithUndo,
      aiWork.adoptFieldWithUndo,
      aiWork.appendConceptEndingWithUndo,
      aiWork.createPendingEntryWithUndo,
      onPlotWritten,
      onSettingsWritten,
      aiWork.restoreStoryChanges,
      aiWork.undoBibleChanges,
      aiWork.undoCreatedAiEntry,
    ],
  );

  const wave2Adopt = useMemo<AiAdoptAdapter>(
    () => ({
      sessionId: project?.sessionId ?? sessionIdRef.current,
      scenes: project?.summary.scenes ?? [],
      chapters: project?.files ?? [],
      savedVersion,
      textVersion: savedVersion,
      notesVersion,
      findingFix: findingFixAi,
      onProductionMutated,
      onWriteDraft: aiWork.adoptDraftWithUndo,
      onAdoptSummary: aiWork.adoptSummaryWithUndo,
      onUndoSummary: aiWork.undoSummaryAdoption,
      onWriteSkeleton: aiWork.adoptSkeletonWithUndo,
      onAddIdeas: async (params) => {
        const res = await aiWork.addIdeasWithSession(params);
        if (res.ok) onIdeasWritten();
        return res;
      },
      onGoToFinding: (f) => {
        if (f.file === null || f.span === null) return;
        navigateMain({
          kind: "location",
          file: f.file,
          offset: f.span[0],
          lineId: f.line,
        });
      },
      onOpenScene: (sceneId) => navigateMain({ kind: "scene", sceneId }),
      onImportFindings: (records, replaceKeys) => {
        aiWork.importFindings(records, replaceKeys);
        const sid = project?.sessionId ?? sessionIdRef.current;
        if (sid !== null) {
          notifyMutation({
            kind: "findings",
            session_id: sid,
            records,
            replace_keys: replaceKeys,
          });
        }
      },
    }),
    [
      project?.sessionId,
      project?.summary.scenes,
      project?.files,
      savedVersion,
      notesVersion,
      findingFixAi,
      onProductionMutated,
      aiWork.adoptDraftWithUndo,
      aiWork.adoptSummaryWithUndo,
      aiWork.undoSummaryAdoption,
      aiWork.adoptSkeletonWithUndo,
      aiWork.addIdeasWithSession,
      aiWork.importFindings,
      onIdeasWritten,
      navigateMain,
      notifyMutation,
    ],
  );

  const markAdoptedSkeleton = useCallback(
    (run: number, addedIds: readonly string[]): ReadonlySet<string> => {
      const prev = adoptedSkeletonRef.current;
      const base =
        prev !== null && prev.run === run ? prev.ids : new Set<string>();
      const nextIds = new Set<string>([...base, ...addedIds]);
      const next = { run, ids: nextIds };
      adoptedSkeletonRef.current = next;
      setAdoptedSkeleton(next);
      return nextIds;
    },
    [],
  );

  const syncedLabel = describeSyncedContext(
    synced,
    project?.summary.scenes ?? [],
  );

  return (
    <div className="app ai-window-root">
      <header className="ai-window-bar">
        <strong className="ai-window-title">
          AI ワークスペース{project !== null ? ` — ${project.title}` : ""}
        </strong>
        <span className="tag">{syncedLabel}</span>
        <span className="grow" />
        <label className="check ai-window-follow">
          <input
            type="checkbox"
            checked={followMain}
            onChange={(e) => setFollowMain(e.target.checked)}
          />
          メイン画面のシーン選択に連動
        </label>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => void closeThisWindow()}
        >
          閉じる
        </button>
      </header>
      {error !== null && (
        <div className="error app-error" role="alert">
          <p>{error}</p>
          <button
            type="button"
            className="error-close"
            onClick={() => setError(null)}
          >
            閉じる
          </button>
        </div>
      )}
      <section className="screen ai-screen ai-window-body" aria-label="AI実行">
        {project === null ? (
          <p className="placeholder">
            メインウィンドウで作品フォルダを開くと、AI
            ワークスペースが使えます。
          </p>
        ) : (
          <AiScreen
            key={`${project.root}\u0000${openSeq}`}
            tasks={aiConn.aiTasks}
            tasksError={aiConn.aiTasksError}
            tasksSettingsProblem={aiConn.aiTasksSettingsProblem}
            connections={aiConn.aiTaskConnections}
            activeConnection={aiConn.aiActiveConnection}
            taskOverrideCount={aiConn.aiTaskOverrideCount}
            onActiveConnection={aiConn.chooseActiveConnection}
            onClearTaskConnections={aiConn.clearTaskConnections}
            onChooseConnection={aiConn.chooseTaskConnection}
            scenes={project.summary.scenes}
            currentScene={currentScene}
            followCurrentScene={followMain}
            reviewSummary={reviewSummary}
            reviewError={reviewError}
            dirtySettings={dirtySettingsSet}
            onJumpFirstUnread={() => {
              const targetId =
                reviewSummary?.gate.first_unread_scene ??
                reviewSummary?.scenes.find((s) => s.unread_ai_lines > 0)
                  ?.scene_id ??
                null;
              if (targetId !== null) {
                navigateMain({ kind: "scene", sceneId: targetId });
              }
            }}
            onBibleWritten={onSettingsWritten}
            running={aiWork.aiRunState}
            results={aiWork.aiResults}
            history={aiWork.aiHistory}
            findings={aiWork.aiFindings}
            onPrepare={prepareAiTask}
            onRun={aiWork.runTask}
            onCancel={aiWork.cancelTaskRun}
            onGoToFinding={goToFindingInMain}
            onDismissFinding={aiWork.dismissFinding}
            proposalFiles={aiWork.aiProposalFiles}
            textVersion={savedVersion}
            onAdopt={aiWork.adopt}
            onGoToProposal={goToProposalInMain}
            rejected={aiWork.rejectedProposals}
            onToggleReject={aiWork.toggleReject}
            fieldDecisions={aiWork.fieldDecisions}
            onAdoptField={aiWork.adoptField}
            onRejectField={aiWork.rejectField}
            onCreatePendingEntry={aiWork.adoptPendingEntry}
            autoRun={aiWork.aiAutoRun}
            autoResult={aiWork.aiAutoResult}
            autoError={aiWork.aiAutoError}
            onRunAuto={aiWork.runAuto}
            onCancelAuto={aiWork.cancelAuto}
            branches={aiWork.aiBranchState}
            onBranchDiff={aiBranchDiff}
            onBranchMerge={(name) =>
              aiBranchMerge(name, sessionIdRef.current).finally(() => {
                aiWork.bumpBranchesVersion();
                notifyMutation({ kind: "branches" });
                notifyMutation({ kind: "story" });
              })
            }
            onBranchDelete={async (name) => {
              const capturedSession = sessionIdRef.current;
              const ok = await confirm(
                `AI のブランチ ${name} を、取り込まずに破棄します。元に戻せません。`,
                "AIのブランチを破棄",
              );
              if (!ok) return false;
              if (sessionIdRef.current !== capturedSession) {
                setError(
                  "別の作品フォルダが開かれているためブランチの破棄を中止しました",
                );
                return false;
              }
              try {
                await aiBranchDelete(name, capturedSession);
                notifyMutation({ kind: "branches" });
              } finally {
                aiWork.bumpBranchesVersion();
              }
              return true;
            }}
            request={aiWork.aiScreenRequest}
            onRewriteSkeleton={(info, target) =>
              void aiWork.rewriteSkeleton(info, target)
            }
            plot={{
              chapters: project.files,
              branchHidden: aiWork.branchHidden,
              onAdoptBranch: aiWork.adoptBranch,
              onRejectBranch: (key) =>
                aiWork.setBranchHidden((h) => new Set(h).add(key)),
              drift: aiWork.drift,
              driftPending: aiWork.driftPending,
              driftError: aiWork.driftError,
              driftHidden: aiWork.driftHidden,
              onRejectDrift: (key) =>
                aiWork.setDriftHidden((h) => new Set(h).add(key)),
              onAdoptDrift: aiWork.adoptDrift,
              summarizeRun: aiWork.summarizeRun,
              summarizeResult: aiWork.summarizeResult,
              summarizeError: aiWork.summarizeError,
              onSummarize: aiWork.runSummarize,
              onCancelSummarize: aiWork.cancelSummarize,
            }}
            workbench={{
              summary: project.summary,
              sessionId: project.sessionId ?? sessionIdRef.current,
              openSeq,
              savedVersion,
              notesVersion,
              dirtyChapters: dirty,
              settingsVersion,
              plotVersion,
              boundTasks: aiAdapters.boundWorkbenchTasks,
              characterDev: characterDevAi,
              characterDevStore,
              plotAi: aiAdapters.plotAi,
              adoptedSkeleton,
              onMarkAdoptedSkeleton: markAdoptedSkeleton,
              brainstorm: aiAdapters.brainstormAiFor(false),
              onIdeasWritten,
              onPlotWritten,
              onProductionMutated,
              onStoryWritten: (result) => {
                buffers.current.set(result.file, result.text);
                saved.current.set(result.file, result.text);
                showSummary(result.summary, result.checks);
                setSavedVersion((n) => n + 1);
                notifyMutation({
                  kind: "story",
                  file: result.file,
                  text: result.text,
                });
              },
              onOpenScene: (sc) =>
                navigateMain({
                  kind: "scene",
                  sceneId: sc.id,
                }),
              onOpenLocation: (file, offset) =>
                navigateMain({
                  kind: "location",
                  file,
                  offset,
                }),
              onOpenEntry: (path) => navigateMain({ kind: "entry", path }),
              onOpenPlot: (target) =>
                navigateMain({
                  kind: "plot",
                  file: target?.file ?? null,
                  route: target?.route ?? null,
                }),
              onOpenConcept: () => navigateMain({ kind: "concept" }),
              onOpenFlow: () => navigateMain({ kind: "flow" }),
            }}
            findingFix={findingFixAi}
            draftReplaceBlockedReason={
              synced === null
                ? "メインウィンドウと同期していないため置き換えられません"
                : null
            }
            stubSnapshots={aiWork.stubSnapshots}
            onReplaceDraft={aiWork.replaceDraft}
            onUndoStoryChanges={aiWork.restoreStoryChanges}
            wave2={{
              roles: aiConn.aiRoles,
              hasActiveRoles: aiConn.aiHasActiveRoles,
              history: aiHistory,
              compare: aiCompare,
              batch: aiBatch,
              translateBatch: aiTranslateBatch,
              adopt: wave2Adopt,
            }}
          />
        )}
      </section>
    </div>
  );
}
