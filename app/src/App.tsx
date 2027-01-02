// アプリの骨格（docs/ui/README.md）：タイトルバー、左端のバー、画面（本文・フロー・検証等）、ステータスバー。
// 作品フォルダの開閉・監視・保存・マージは `app/useWorkspaceSession.ts`、右パネル制御は `app/usePanelLayout.ts`、
// キーボードショートカットは `app/useGlobalShortcuts.ts`、本文画面は `app/EditorWorkspace.tsx` へ分割している。

import {
  type CSSProperties,
  type SetStateAction,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { AiScreen } from "./ai/AiScreen.tsx";
import type { AiAdoptAdapter } from "./ai/adoptTypes.ts";
import { buildAiWindowContext } from "./ai/aiWindowSync.ts";
import type { CompareRequest } from "./ai/compare.ts";
import { findingsForScene } from "./ai/model.ts";
import { useAiBatch } from "./ai/useAiBatch.ts";
import { useAiCompare } from "./ai/useAiCompare.ts";
import { useAiHistory } from "./ai/useAiHistory.ts";
import { useAiTranslateBatch } from "./ai/useAiTranslateBatch.ts";
import { buildCommands } from "./app/commands.ts";
import { EditorWorkspace } from "./app/EditorWorkspace.tsx";
import {
  analysisFor,
  type Conflict,
  NOTICE_MS,
  type ProjectView,
  withoutConflict,
  withoutFiles,
} from "./app/helpers.ts";
import { composeFindingFixAi, useAiAdapters } from "./app/useAiAdapters.ts";
import { useAiConnections } from "./app/useAiConnections.ts";
import { useAiWorkflow } from "./app/useAiWorkflow.ts";
import { useCharacterDevStore } from "./app/useCharacterDevStore.ts";
import { useGlobalShortcuts } from "./app/useGlobalShortcuts.ts";
import { usePanelLayout } from "./app/usePanelLayout.ts";
import { usePreviewController } from "./app/usePreviewController.ts";
import { useProjectSearch } from "./app/useProjectSearch.ts";
import { useRenameAndChapters } from "./app/useRenameAndChapters.ts";
import { useStage2 } from "./app/useStage2.ts";
import {
  useWorkspaceSession,
  type WorkspaceLatest,
} from "./app/useWorkspaceSession.ts";
import {
  coalescePendingReplace,
  enqueueOrRunWhenIdle,
} from "./app/workspaceSyncReducer.ts";
import { AssetsScreen } from "./assets/AssetsScreen.tsx";
import { type BibleRequest, BibleScreen } from "./bible/BibleScreen.tsx";
import { fieldOrigins } from "./bible/origin.ts";
import { CheckScreen } from "./check/CheckScreen.tsx";
import { countBySeverity } from "./check/group.ts";
import { ConceptScreen } from "./concept/ConceptScreen.tsx";
import {
  aiBranchDelete,
  aiBranchDiff,
  aiBranches,
  aiBranchMerge,
  aiLines,
  assetUrl,
  bookSettings,
  confirm,
  currentProjectSnapshot,
  deleteAiKey,
  exportBook,
  exportOrders,
  exportPlugin,
  exportPlugins,
  exportProvenance,
  exportRenpy,
  exportScript,
  exportText,
  exportTyrano,
  exportUtage,
  listI18nLanguages,
  onAiWindowClosed,
  onAiWindowMutated,
  onAiWindowNavigate,
  openAiWindow,
  prepareAiTask,
  readComments,
  readingChoices,
  readReviewSummary,
  revealProject,
  routeStats,
  sceneInfo,
  scriptSheet,
  setAiCloudAllowed,
  setAiKey,
  setAiOverride,
  setAiVia,
  setUiZoom,
  setViewMode,
  syncAiContext,
} from "./core/api.ts";
import { PositionMap } from "./core/position.ts";
import type {
  AdoptStorySkeletonResult,
  AssistData,
  BibleData,
  CommentsData,
  EditorSettings,
  FileChange,
  GraphLevel,
  IrDiagnostic,
  PriorFieldProvenance,
  PriorLineProvenance,
  ProjectSettingsWritten,
  ReviewSummary,
  RouteStat,
  SceneInfo,
  SceneSummary,
  SettingsWrittenExtra,
  Summary,
  ViewMode,
} from "./core/types.ts";
import type { Analysis, Focus, Replace } from "./editor/Editor.tsx";
import type { Definition } from "./editor/navigate.ts";
import { hasMixedLineBreaks, lineBreakOf } from "./editor/state.ts";
import { ExportScreen } from "./export/ExportScreen.tsx";
import { type FlowView, SceneGraph } from "./graph/SceneGraph.tsx";
import { PreferencesScreen } from "./preferences/PreferencesScreen.tsx";
import { locateLine } from "./preview/locate.ts";
import { PreviewScreen } from "./preview/PreviewScreen.tsx";
import { CommandPalette } from "./shell/CommandPalette.tsx";
import { KeepAlive } from "./shell/KeepAlive.tsx";
import { LeftBar, type Screen } from "./shell/LeftBar.tsx";
import { PanelLayoutContext } from "./shell/PanelLayoutContext.tsx";
import {
  type Command,
  type FindTarget,
  IS_MAC,
  keyLabel,
} from "./shell/palette.ts";
import { QuickOpen } from "./shell/QuickOpen.tsx";
import { RenameDialog } from "./shell/RenameDialog.tsx";
import {
  CursorPosition,
  cursorStore,
  StatusBar,
  StatusContext,
} from "./shell/StatusBar.tsx";
import {
  fileChars,
  formatChars,
  routeStatText,
  sceneAt,
  statOfRoute,
} from "./shell/scene.ts";
import {
  aiRunStatus,
  checkStatus,
  preferencesStatus,
  SCREEN_LABEL,
  type StatusItems,
  saveState,
  textStatus,
} from "./shell/status.ts";
import { TitleBar } from "./shell/TitleBar.tsx";
import { AskUnsavedContext } from "./shell/UnsavedContext.ts";
import { UnsavedDialog } from "./shell/UnsavedDialog.tsx";
import {
  loadViewPrefs,
  observeTheme,
  saveViewPrefs,
  type ViewPrefs,
} from "./shell/viewPrefs.ts";
import { Welcome } from "./shell/Welcome.tsx";
import type { StoryResolution } from "./story/model.ts";
import { VariablesScreen } from "./variables/VariablesScreen.tsx";

export function App() {
  const [project, setProject] = useState<ProjectView | null>(null);
  const [screen, setScreen] = useState<Screen>("text");
  /** 一度開いた画面（ほかの画面へ移っても隠して残す。作品を開き直したら空にする。T4-13、U5）。 */
  const [visited, setVisited] = useState<ReadonlySet<Screen>>(() => new Set());
  const [shownCount, setShownCount] = useState(0);
  useEffect(() => {
    void screen;
    setShownCount((n) => n + 1);
    if (screen === "preview") return;
    setVisited((v) => (v.has(screen) ? v : new Set(v).add(screen)));
  }, [screen]);
  const loadBookSettings = useCallback(() => {
    void shownCount;
    return bookSettings();
  }, [shownCount]);
  const loadExportPlugins = useCallback(() => {
    void shownCount;
    return exportPlugins();
  }, [shownCount]);

  const [currentFile, setCurrentFile] = useState<string | null>(null);
  const [analysis, setAnalysis] = useState<Analysis | null>(null);
  const [focus, setFocus] = useState<Focus | null>(null);
  const [replace, setReplace] = useState<Replace | null>(null);
  const [dirty, setDirty] = useState<ReadonlySet<string>>(new Set());
  const [conflicts, setConflicts] = useState<ReadonlyMap<string, Conflict>>(
    new Map(),
  );
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const parseError = useRef<string | null>(null);
  useEffect(() => {
    if (notice === null) return;
    const timer = setTimeout(() => setNotice(null), NOTICE_MS);
    return () => clearTimeout(timer);
  }, [notice]);

  const [screenStatus, setScreenStatus] = useState<
    ReadonlyMap<Screen, StatusItems>
  >(new Map());
  const publishStatus = useCallback((s: Screen, items: StatusItems) => {
    setScreenStatus((map) =>
      JSON.stringify(map.get(s)) === JSON.stringify(items)
        ? map
        : new Map(map).set(s, items),
    );
  }, []);
  const [branch, setBranch] = useState<string | null>(null);
  const [assist, setAssist] = useState<AssistData | null>(null);
  const [editorSettings, setEditorSettings] = useState<EditorSettings>({
    normalize_ellipsis: false,
    indent_narration: false,
  });
  const [currentScene, setCurrentScene] = useState<string | null>(null);
  const [scene, setScene] = useState<SceneInfo | null>(null);
  const [bibleRequest, setBibleRequest] = useState<BibleRequest | null>(null);
  const [variableRequest, setVariableRequest] = useState<{
    readonly key: string;
    readonly seq: number;
  } | null>(null);
  const variableSeq = useRef(0);
  const [assetRequest, setAssetRequest] = useState<{
    readonly id: string;
    readonly seq: number;
  } | null>(null);
  const [settingsVersion, setSettingsVersion] = useState(0);
  const [ideasVersion, setIdeasVersion] = useState(0);
  const [plotVersion, setPlotVersion] = useState(0);
  const [notesVersion, setNotesVersion] = useState(0);
  const [commentsData, setCommentsData] = useState<CommentsData>({
    comments: {},
    problem: null,
  });
  const [aiWindowOpen, setAiWindowOpen] = useState(false);
  const mutationSnapshotSeq = useRef(0);
  const exportStopVoiceRef = useRef<(() => void) | null>(null);
  const editorStopVoiceRef = useRef<(() => void) | null>(null);
  // KeepAlive で隠れた出力画面・本文画面の収録ボイス再生を画面切替時に必ず止める（T5-15）。
  useEffect(() => {
    if (screen !== "export") exportStopVoiceRef.current?.();
    if (screen !== "text") editorStopVoiceRef.current?.();
  }, [screen]);
  /** プロット表示と AI 実行ワークベンチの間で共有する骨格候補の採用済み状態（T5-04）。 */
  const [adoptedSkeleton, setAdoptedSkeleton] = useState<{
    readonly run: number;
    readonly ids: ReadonlySet<string>;
  } | null>(null);
  const adoptedSkeletonRef = useRef(adoptedSkeleton);
  adoptedSkeletonRef.current = adoptedSkeleton;
  const lastCursor = useRef<{ file: string; offset: number } | null>(null);
  const [settingsDrafts, setSettingsDrafts] = useState<ReadonlySet<string>>(
    new Set(),
  );
  const [quickOpen, setQuickOpen] = useState(false);
  const [palette, setPalette] = useState(false);
  const [stats, setStats] = useState<readonly RouteStat[]>([]);
  const [viewPrefs, setViewPrefs] = useState<ViewPrefs>(loadViewPrefs);
  const updateViewPrefs = useCallback(
    (change: (prefs: ViewPrefs) => ViewPrefs) =>
      setViewPrefs((prefs) => {
        const next = change(prefs);
        saveViewPrefs(next);
        return next;
      }),
    [],
  );
  useEffect(() => {
    void setUiZoom(viewPrefs.zoom).catch((e: unknown) =>
      setError(`画面の倍率を変えられません：${String(e)}`),
    );
  }, [viewPrefs.zoom]);
  useEffect(() => observeTheme(viewPrefs.theme), [viewPrefs.theme]);

  const [flowLevel, setFlowLevel] = useState<GraphLevel>("scene");
  const [flowView, setFlowView] = useState<FlowView>("graph");
  const [bibleMode, setBibleMode] = useState<"list" | "relations">("list");
  const [storyResolution, setStoryResolution] =
    useState<StoryResolution>("scene");
  const [activeStoryRoute, setActiveStoryRoute] = useState<string | null>(null);
  const [reviewSummary, setReviewSummary] = useState<ReviewSummary | null>(
    null,
  );
  const [reviewError, setReviewError] = useState<string | null>(null);
  const [openCauseSeq, setOpenCauseSeq] = useState(0);
  const [openSearch, setOpenSearch] = useState(0);
  const [flowScene, setFlowScene] = useState<string | null>(null);
  const [layoutVersion, setLayoutVersion] = useState(0);
  const [modes, setModes] = useState<ReadonlyMap<string, ViewMode>>(new Map());
  const [savedVersion, setSavedVersion] = useState(0);
  const [openSeq, setOpenSeq] = useState(0);
  const openSeqRef = useRef(openSeq);
  openSeqRef.current = openSeq;

  const buffers = useRef(new Map<string, string>());
  const saved = useRef(new Map<string, string>());
  const mergeBases = useRef(new Map<string, string>());
  const skipBases = useRef(new Map<string, string>());
  const requestSeq = useRef(0);
  const replaceSeq = useRef(0);
  const composing = useRef(false);
  const afterComposition = useRef<(() => void)[]>([]);
  const aiRun = useRef(Date.now());

  const overlayOpenRef = useRef(false);
  const openAiWorkspaceWindowRef = useRef<() => void>(() => {});
  const onOpenAiWindow = useCallback(() => {
    openAiWorkspaceWindowRef.current();
  }, []);
  const canAiFocusView =
    !(screen === "flow" && flowView === "overview") &&
    !(screen === "bible" && bibleMode === "relations") &&
    !(screen === "text" && storyResolution !== "scene");
  const hasLeftListView =
    screen === "bible" && bibleMode === "relations" ? false : undefined;
  const panelLayout = usePanelLayout({
    screen,
    hasProject: project !== null,
    focusMode: viewPrefs.focus,
    overlayOpenRef,
    canAiFocusView,
    hasLeftListView,
    onOpenAiWindow,
    aiWindowOpen,
  });

  const latest = useRef<WorkspaceLatest>({
    project,
    currentFile,
    dirty,
    conflicts,
    modes,
    currentScene,
    assist,
    settingsDrafts,
    screen,
    narrow: panelLayout.narrow,
  });
  latest.current = {
    project,
    currentFile,
    dirty,
    conflicts,
    modes,
    currentScene,
    assist,
    settingsDrafts,
    screen,
    narrow: panelLayout.narrow,
  };
  const hasProjectRef = useRef(project !== null);
  hasProjectRef.current = project !== null;

  const committedReplaceSeq = useRef(0);
  const latestQueuedReplace = useRef<Replace | null>(null);
  useEffect(() => {
    if (replace === null) {
      committedReplaceSeq.current = replaceSeq.current;
      latestQueuedReplace.current = null;
      return;
    }
    committedReplaceSeq.current = replace.seq;
    if (latestQueuedReplace.current?.seq === replace.seq) {
      latestQueuedReplace.current = null;
    }
  }, [replace]);

  const replaceText = useCallback(
    (
      file: string,
      text: string,
      expected: string | null,
      base: string | null = expected,
    ) => {
      const queued = latestQueuedReplace.current;
      const unrendered =
        queued !== null && queued.seq > committedReplaceSeq.current
          ? queued
          : null;
      const merged = coalescePendingReplace(unrendered, {
        file,
        text,
        expected,
      });
      const coalesced =
        unrendered !== null &&
        merged.file === unrendered.file &&
        merged.expected === unrendered.expected &&
        merged.expected !== expected;
      if (!coalesced) {
        if (base === null) skipBases.current.delete(file);
        else skipBases.current.set(file, base);
      }
      replaceSeq.current += 1;
      const next: Replace = { ...merged, seq: replaceSeq.current };
      latestQueuedReplace.current = next;
      setReplace(next);
    },
    [],
  );

  const whenIdle = useCallback((update: () => void) => {
    enqueueOrRunWhenIdle(composing.current, afterComposition.current, update);
  }, []);

  const refreshScene = useCallback(
    (id: string | null) => {
      if (id === null) {
        whenIdle(() => setScene(null));
        return;
      }
      void sceneInfo(id)
        .then((info) => {
          if (latest.current.currentScene === id)
            whenIdle(() => setScene(info));
        })
        .catch(() => {});
    },
    [whenIdle],
  );

  const showSummary = useCallback(
    (summary: Summary, checks?: readonly IrDiagnostic[]) => {
      const file = latest.current.currentFile;
      const result =
        file === null
          ? null
          : analysisFor(summary, file, buffers.current.get(file) ?? "");
      whenIdle(() => {
        setProject((p) =>
          p === null ? null : { ...p, summary, checks: checks ?? p.checks },
        );
        setAnalysis(result);
      });
      if (checks !== undefined) refreshScene(latest.current.currentScene);
    },
    [whenIdle, refreshScene],
  );

  const closeFile = useCallback((file: string) => {
    buffers.current.delete(file);
    saved.current.delete(file);
    const rest = (latest.current.project?.files ?? []).filter(
      (f) => f !== file,
    );
    if (latest.current.project !== null) {
      latest.current.project = { ...latest.current.project, files: rest };
    }
    setProject((p) =>
      p === null ? null : { ...p, files: p.files.filter((f) => f !== file) },
    );
    setDirty((set) => withoutFiles(set, new Set([file])));
    setConflicts((map) => withoutConflict(map, file));
    if (latest.current.currentFile === file) {
      const next = rest[0] ?? null;
      latest.current.currentFile = next;
      setCurrentFile(next);
    }
  }, []);

  const selectMode = useCallback(
    (file: string, mode: ViewMode) => {
      setModes((map) => new Map(map).set(file, mode));
      void setViewMode(file, mode).catch((e: unknown) =>
        whenIdle(() => setError(`表示を保存できません：${String(e)}`)),
      );
    },
    [whenIdle],
  );

  const toggleMode = useCallback(
    (file: string) => {
      const now = latest.current.modes.get(file) ?? "writing";
      selectMode(file, now === "writing" ? "source" : "writing");
    },
    [selectMode],
  );

  const onProposalsChangedRef = useRef<() => void>(() => {});
  const onResetProjectViewsRef = useRef<() => void>(() => {});

  const session = useWorkspaceSession({
    latest,
    buffers,
    saved,
    mergeBases,
    skipBases,
    requestSeq,
    composing,
    afterComposition,
    parseError,
    replaceText,
    whenIdle,
    showSummary,
    closeFile,
    setProject,
    setScreen,
    setVisited,
    setCurrentFile,
    setAnalysis,
    setFocus,
    setReplace,
    setDirty,
    setConflicts,
    setError,
    setNotice,
    setAssist,
    setEditorSettings,
    setCurrentScene,
    setScene,
    setSettingsVersion,
    setIdeasVersion,
    setPlotVersion,
    setLayoutVersion,
    setNotesVersion,
    setSettingsDrafts,
    setModes,
    setSavedVersion,
    setOpenSeq,
    onProposalsChangedRef,
    onResetProjectViewsRef,
  });

  const bibleSeq = useRef(0);
  const requestBible = useCallback((make: (seq: number) => BibleRequest) => {
    bibleSeq.current += 1;
    setBibleRequest(make(bibleSeq.current));
    setScreen("bible");
  }, []);

  const projectRoot = project?.root ?? null;
  // 行コメント（notes/comments.yaml）を作品開始・外部更新時に読む（T5-15）。
  useEffect(() => {
    void openSeq;
    void notesVersion;
    if (projectRoot === null) {
      setCommentsData({ comments: {}, problem: null });
      return;
    }
    let live = true;
    readComments()
      .then((data) => {
        if (live) setCommentsData(data);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [projectRoot, openSeq, notesVersion]);

  const [aiWindowRequest, setAiWindowRequest] = useState<{
    readonly task: string;
    readonly scene: string | null;
    readonly file?: string | null;
    readonly lang: string | null;
    readonly seq: number;
  } | null>(null);
  const aiWindowContext = useMemo(
    () =>
      buildAiWindowContext({
        projectRoot,
        screen,
        currentScene,
        dirty,
        dirtySettings: settingsDrafts,
        openSeq,
        savedVersion,
        settingsVersion,
        ideasVersion,
        plotVersion,
        notesVersion,
        requestedTask: aiWindowRequest?.task ?? null,
        requestedScene: aiWindowRequest?.scene ?? null,
        requestedFile: aiWindowRequest?.file ?? null,
        requestedLang: aiWindowRequest?.lang ?? null,
        requestedSeq: aiWindowRequest?.seq,
      }),
    [
      projectRoot,
      screen,
      currentScene,
      dirty,
      settingsDrafts,
      openSeq,
      savedVersion,
      settingsVersion,
      ideasVersion,
      plotVersion,
      notesVersion,
      aiWindowRequest,
    ],
  );
  const aiWindowContextRef = useRef(aiWindowContext);
  aiWindowContextRef.current = aiWindowContext;

  openAiWorkspaceWindowRef.current = () => {
    if (projectRoot === null) return;
    openAiWindow(aiWindowContextRef.current)
      .then(() => setAiWindowOpen(true))
      .catch((e: unknown) => setError(String(e)));
  };

  // AI 別ウィンドウが開いている間は、メインウィンドウの現在地・更新世代を同期する（T5-17）。
  useEffect(() => {
    if (!aiWindowOpen) return;
    void syncAiContext(aiWindowContext).catch(() => {});
  }, [aiWindowOpen, aiWindowContext]);

  const aiConn = useAiConnections({
    projectRoot,
    openSeq,
    savedVersion,
    settingsVersion,
    notesVersion,
    latest,
    aiRun,
  });

  // 作品切替時に 3 段階ワークスペースの表示状態と既読サマリーを即座に初期化する（T7-05）。
  useEffect(() => {
    void openSeq;
    void projectRoot;
    setStoryResolution("scene");
    setActiveStoryRoute(null);
    setReviewSummary(null);
    setReviewError(null);
  }, [openSeq, projectRoot]);

  // 既読/未読AI の集計（ai/review.jsonl + 出自）を読み直す（保存・出自・編集解析の更新に追従し、IME 変換中は反映を遅延。T7-05・D106）。
  const reviewRefreshSeq = useRef(0);
  useEffect(() => {
    void openSeq;
    void savedVersion;
    void session.textVersion;
    void aiConn.provenanceVersion;
    if (projectRoot === null) {
      setReviewSummary(null);
      setReviewError(null);
      return;
    }
    const seq = ++reviewRefreshSeq.current;
    const expectedSession = project?.sessionId ?? null;
    let live = true;
    const timer = setTimeout(
      () => {
        readReviewSummary({ expectedSessionId: expectedSession })
          .then((s) => {
            if (!live || seq !== reviewRefreshSeq.current) return;
            whenIdle(() => {
              if (
                live &&
                seq === reviewRefreshSeq.current &&
                latest.current.project?.sessionId === expectedSession
              ) {
                setReviewSummary(s);
                setReviewError(null);
              }
            });
          })
          .catch((e: unknown) => {
            if (!live || seq !== reviewRefreshSeq.current) return;
            whenIdle(() => {
              if (
                live &&
                seq === reviewRefreshSeq.current &&
                latest.current.project?.sessionId === expectedSession
              ) {
                setReviewSummary(null);
                setReviewError(String(e));
              }
            });
          });
      },
      session.textVersion > 0 ? 120 : 0,
    );
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [
    projectRoot,
    project?.sessionId,
    openSeq,
    savedVersion,
    session.textVersion,
    aiConn.provenanceVersion,
    whenIdle,
  ]);

  const handleReviewUpdated = useCallback(
    (next: ReviewSummary, originSessionId: number | null) => {
      if (
        originSessionId !== null &&
        latest.current.project?.sessionId !== originSessionId
      ) {
        return;
      }
      reviewRefreshSeq.current += 1;
      whenIdle(() => {
        if (
          originSessionId === null ||
          latest.current.project?.sessionId === originSessionId
        ) {
          setReviewSummary(next);
          setReviewError(null);
        }
      });
    },
    [whenIdle],
  );

  // 本文エディタの特定行へジャンプする操作（指摘・提案・プレビュー復帰）では必ずシーン表示（L3）へ戻す。
  const setScreenEnsuringScene = useCallback(
    (action: SetStateAction<Screen>) => {
      if (action === "text") {
        setStoryResolution("scene");
      } else if (typeof action === "function") {
        if (action(latest.current.screen) === "text") {
          setStoryResolution("scene");
        }
      }
      setScreen(action);
    },
    [],
  );

  const onRegister = useCallback(
    (name: string) =>
      requestBible((seq) => ({ kind: "new", typeId: null, name, seq })),
    [requestBible],
  );

  const onProjectWritten = useCallback(
    (result: ProjectSettingsWritten) => {
      if (result.edit.kind !== "saved") return;
      setProject((p) =>
        p === null
          ? null
          : { ...p, title: result.title, brackets: result.brackets },
      );
      setAssist(result.assist);
      setEditorSettings(result.editor);
      showSummary(result.summary, result.checks);
    },
    [showSummary],
  );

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
      // 自己書き込みはファイル監視が抑止するため、KeepAlive 中の他画面へ設定更新を通知する。
      setSettingsVersion((v) => v + 1);
      if (result.ai_fields !== undefined)
        aiConn.setAiFieldMap(fieldOrigins(result.ai_fields));
      if (
        result.provenance_problem !== undefined &&
        result.provenance_problem !== null
      )
        setError(
          `出自の記録（ai/provenance.jsonl）を書けませんでした：${result.provenance_problem}`,
        );
    },
    [aiConn.setAiFieldMap, showSummary],
  );

  const aiWork = useAiWorkflow({
    projectRoot,
    screen,
    openSeq,
    savedVersion,
    buffers,
    saved,
    mergeBases,
    latest,
    aiRun,
    replaceText,
    showSummary,
    whenIdle,
    onSettingsWritten,
    setProject,
    setScreen: setScreenEnsuringScene,
    setCurrentFile,
    setAnalysis,
    setFocus,
    setDirty,
    setConflicts,
    setSavedVersion,
    setSettingsVersion,
    setPlotVersion,
  });
  onProposalsChangedRef.current = aiWork.bumpProposalsVersion;

  const aiHistory = useAiHistory({
    projectRoot,
    sessionId: project?.sessionId ?? null,
    openSeq,
  });

  const aiCompare = useAiCompare({
    sessionId: project?.sessionId ?? null,
    openSeq,
    aiRun,
  });

  const aiBatch = useAiBatch({
    projectRoot,
    sessionId: project?.sessionId ?? null,
    openSeq,
    savedVersion,
    textVersion: savedVersion + session.textVersion,
    settingsVersion,
    aiRun,
    onBatchDone: aiWork.bumpDrift,
  });

  const aiTranslateBatch = useAiTranslateBatch({
    projectRoot,
    sessionId: project?.sessionId ?? null,
    openSeq,
    savedVersion,
    notesVersion,
    settingsVersion,
    aiRun,
  });

  const [compareLaunchRequest, setCompareLaunchRequest] = useState<{
    readonly request: CompareRequest;
    readonly seq: number;
    readonly sessionId: number | null;
  } | null>(null);
  const compareLaunchSeq = useRef(0);
  const launchCompare = useCallback((req: CompareRequest) => {
    compareLaunchSeq.current += 1;
    setCompareLaunchRequest({
      request: req,
      seq: compareLaunchSeq.current,
      sessionId: latest.current.project?.sessionId ?? null,
    });
    setScreen("ai");
  }, []);

  const aiAdapters = useAiAdapters({
    hasProject: project !== null,
    projectRoot: project?.root ?? null,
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
    onLaunchCompare: launchCompare,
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
    setIdeasVersion,
    setSettingsVersion,
    setAiFieldMap: aiConn.setAiFieldMap,
  });

  const characterDevStore = useCharacterDevStore({
    projectRoot,
    openSeq,
    sessionId: project?.sessionId ?? null,
    onResetDecisions: aiAdapters.characterDevAi.onResetDecisions,
    onSettingsWritten,
    onIdeasWritten: useCallback(() => setIdeasVersion((v) => v + 1), []),
  });

  // T5-05：影響確認の指摘カードから修正案生成・採用・Undo を行う統合アダプタ。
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
        onPlotWritten: () => setPlotVersion((v) => v + 1),
        rejectedProposals: aiWork.rejectedProposals,
        onToggleRejectProposal: aiWork.toggleReject,
        onGoToProposal: aiWork.goToProposal,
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
      aiWork.goToProposal,
      characterDevStore.undoByEntry,
      characterDevStore.impactUndoByFinding,
      characterDevStore.setImpactFindingUndo,
      characterDevStore.adoptBatch,
      characterDevStore.undoChanges,
    ],
  );

  // Wave 1（T6-06、D103）：全画面の指摘カード＆検証診断共通の修正ドロワーアダプタ。
  const findingFixAi = useMemo(
    () =>
      composeFindingFixAi({
        runnerAi: aiAdapters.findingFixRunnerAi,
        savedVersion,
        settingsVersion,
        sessionId: project?.sessionId ?? null,
        getCurrentSessionId: () => latest.current.project?.sessionId ?? null,
        scenes: project?.summary.scenes ?? [],
        rejectedProposals: aiWork.rejectedProposals,
        onToggleRejectProposal: aiWork.toggleReject,
        onGoToProposal: aiWork.goToProposal,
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
        onPlotWritten: () => setPlotVersion((v) => v + 1),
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
      aiWork.goToProposal,
      aiWork.fieldDecisions,
      aiWork.rejectField,
      aiWork.branchHidden,
      aiWork.setBranchHidden,
      aiWork.adoptWithChanges,
      aiWork.adoptBranchWithUndo,
      aiWork.adoptFieldWithUndo,
      aiWork.appendConceptEndingWithUndo,
      aiWork.createPendingEntryWithUndo,
      onSettingsWritten,
      aiWork.restoreStoryChanges,
      aiWork.undoBibleChanges,
      aiWork.undoCreatedAiEntry,
    ],
  );

  useEffect(() => {
    void projectRoot;
    void openSeq;
    adoptedSkeletonRef.current = null;
    setAdoptedSkeleton(null);
    setCompareLaunchRequest(null);
  }, [projectRoot, openSeq]);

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

  const previewCtrl = usePreviewController({
    project,
    screen,
    currentFile,
    currentScene,
    flowScene,
    buffers,
    lastCursor,
    latest,
    leaveSettings: session.leaveSettings,
    setScreen: setScreenEnsuringScene,
    setCurrentFile,
    setAnalysis,
    setFocus,
    setError,
  });

  const search = useProjectSearch({
    project,
    currentFile,
    currentScene,
    analysis,
    modes,
    narrow: panelLayout.narrow,
    buffers,
    setPanels: panelLayout.setPanels,
  });

  const rename = useRenameAndChapters({
    buffers,
    saved,
    mergeBases,
    skipBases,
    latest,
    replaceText,
    showSummary,
    whenIdle,
    closeFile,
    selectMode,
    requestBible,
    onSettingsWritten,
    setProject,
    setCurrentFile,
    setDirty,
    setConflicts,
    setSavedVersion,
    setSettingsVersion,
    setIdeasVersion,
    setLayoutVersion,
    setError,
    setNotice,
  });

  const allDiagnostics = useMemo(
    () =>
      project === null
        ? []
        : [...project.summary.diagnostics, ...project.checks],
    [project],
  );
  const stage2Ctrl = useStage2(project?.summary ?? null, allDiagnostics);

  const [plotFocusSynopsis, setPlotFocusSynopsis] = useState<{
    readonly file: string | null;
    readonly route: string | null;
    readonly seq: number;
  } | null>(null);
  const plotFocusSeq = useRef(0);

  onResetProjectViewsRef.current = () => {
    setPlotFocusSynopsis(null);
    setBibleMode("list");
    rename.setRenaming(null);
    setPalette(false);
    setStats([]);
    setBibleRequest(null);
    setVariableRequest(null);
    setAssetRequest(null);
    setAiWindowRequest(null);
    search.resetSearch();
    previewCtrl.resetPreview();
  };

  const onCursor = useCallback(
    (file: string, offset: number) => {
      lastCursor.current = { file, offset };
      cursorStore.set({ file, offset });
      const p = latest.current.project;
      const text = buffers.current.get(file);
      if (p === null || text === undefined) return;
      const id = sceneAt(p.summary.scenes, file, text, offset);
      if (id === latest.current.currentScene) return;
      latest.current.currentScene = id;
      setCurrentScene(id);
      refreshScene(id);
    },
    [refreshScene],
  );

  const onSettingsDraft = useCallback((screenName: string, value: boolean) => {
    setSettingsDrafts((set) => {
      if (set.has(screenName) === value) return set;
      const next = new Set(set);
      if (value) next.add(screenName);
      else next.delete(screenName);
      return next;
    });
  }, []);

  const onBibleRequestHandled = useCallback(() => setBibleRequest(null), []);
  const onBibleDraft = useCallback(
    (value: boolean) => onSettingsDraft("bible", value),
    [onSettingsDraft],
  );
  const onVariablesDraft = useCallback(
    (value: boolean) => onSettingsDraft("variables", value),
    [onSettingsDraft],
  );
  const onConceptDraft = useCallback(
    (value: boolean) => onSettingsDraft("concept", value),
    [onSettingsDraft],
  );

  const openEntry = useCallback(
    (path: string) =>
      session.leaveSettings(() =>
        requestBible((seq) => ({ kind: "entry", path, seq })),
      ),
    [session.leaveSettings, requestBible],
  );

  const openRelations = useCallback(() => {
    const go = () => requestBible((seq) => ({ kind: "relations", seq }));
    // 設定DB画面の中に居るときは BibleScreen の useSourceGuard が確認するため二重確認を避ける。
    if (latest.current.screen === "bible") go();
    else session.leaveSettings(go);
  }, [session.leaveSettings, requestBible]);

  const openOverview = useCallback(
    () =>
      session.leaveSettings(() => {
        setFlowView("overview");
        setScreen("flow");
      }),
    [session.leaveSettings],
  );

  // AI 別ウィンドウの閉鎖・書き込み同期・画面遷移要求を受け取る（T5-17）。
  const aiNavHandlersRef = useRef<{
    onStoryWritten: typeof session.onStoryWritten;
    closeFile: typeof closeFile;
    showSummary: typeof showSummary;
    selectScene: (scene: SceneSummary) => void;
    goTo: (file: string, offset: number | null) => void;
    openEntry: (path: string) => void;
    selectScreen: (s: Screen) => void;
    leaveSettings: (fn: () => void) => void;
  }>({
    onStoryWritten: session.onStoryWritten,
    closeFile,
    showSummary,
    selectScene: () => {},
    goTo: () => {},
    openEntry,
    selectScreen: session.selectScreen,
    leaveSettings: session.leaveSettings,
  });

  useEffect(() => {
    const unlistenClosed = onAiWindowClosed(() => {
      setAiWindowOpen(false);
      setAiWindowRequest(null);
    });
    const unlistenMutated = onAiWindowMutated((event) => {
      if (event.kind === "ideas") {
        setIdeasVersion((v) => v + 1);
        aiConn.bumpProvenance();
        return;
      }
      if (event.kind === "plot") {
        setPlotVersion((v) => v + 1);
        return;
      }
      if (event.kind === "branches") {
        aiWork.bumpBranchesVersion();
        return;
      }
      if (event.kind === "findings") {
        if (event.session_id === latest.current.project?.sessionId) {
          aiWork.importFindings(event.records, event.replace_keys);
        }
        return;
      }
      if (event.kind === "notes") {
        if (
          event.session_id === undefined ||
          event.session_id === latest.current.project?.sessionId
        ) {
          setNotesVersion((v) => v + 1);
          aiConn.bumpProvenance();
        }
        return;
      }
      const seq = ++mutationSnapshotSeq.current;
      const expectedRoot = latest.current.project?.root ?? null;
      const expectedOpenSeq = openSeqRef.current;
      if (expectedRoot === null) return;
      if (event.kind === "settings") {
        setSettingsVersion((v) => v + 1);
        void currentProjectSnapshot()
          .then((snap) => {
            if (
              seq !== mutationSnapshotSeq.current ||
              latest.current.project?.root !== expectedRoot ||
              openSeqRef.current !== expectedOpenSeq ||
              snap === null ||
              snap.root !== expectedRoot
            ) {
              return;
            }
            setAssist(snap.assist);
            aiNavHandlersRef.current.showSummary(snap.summary, snap.checks);
          })
          .catch((e: unknown) => {
            if (
              seq === mutationSnapshotSeq.current &&
              openSeqRef.current === expectedOpenSeq
            ) {
              setError(`AI ウィンドウの変更反映に失敗しました：${String(e)}`);
            }
          });
        return;
      }
      // story 変更：スナップショットのディスク基準（disk）だけを比較し、未保存編集中の別章を誤って上書きしない。
      void currentProjectSnapshot()
        .then((snap) => {
          if (
            seq !== mutationSnapshotSeq.current ||
            latest.current.project?.root !== expectedRoot ||
            openSeqRef.current !== expectedOpenSeq ||
            snap === null ||
            snap.root !== expectedRoot
          ) {
            return;
          }
          const nextPaths = new Set(snap.files.map((f) => f.path));
          for (const existing of [...saved.current.keys()]) {
            if (!nextPaths.has(existing)) {
              if (latest.current.dirty.has(existing)) {
                setConflicts((m) =>
                  new Map(m).set(existing, { deleted: true }),
                );
              } else {
                aiNavHandlersRef.current.closeFile(existing);
              }
            }
          }
          for (const f of snap.files) {
            const diskText = f.disk;
            if (
              diskText !== undefined &&
              diskText !== null &&
              saved.current.get(f.path) !== diskText
            ) {
              aiNavHandlersRef.current.onStoryWritten(f.path, diskText);
            }
          }
          setProject((p) =>
            p === null
              ? null
              : {
                  ...p,
                  files: [
                    ...new Set([
                      ...snap.files.map((f) => f.path),
                      ...[...latest.current.dirty].filter((d) =>
                        saved.current.has(d),
                      ),
                    ]),
                  ].sort(),
                },
          );
          setAssist(snap.assist);
          aiNavHandlersRef.current.showSummary(snap.summary, snap.checks);
        })
        .catch((e: unknown) => {
          if (
            seq === mutationSnapshotSeq.current &&
            openSeqRef.current === expectedOpenSeq
          ) {
            setError(`AI ウィンドウの変更反映に失敗しました：${String(e)}`);
          }
        });
    });
    const unlistenNavigate = onAiWindowNavigate((target) => {
      const h = aiNavHandlersRef.current;
      switch (target.kind) {
        case "scene": {
          const sc = latest.current.project?.summary.scenes.find(
            (s) => s.id === target.sceneId,
          );
          if (sc !== undefined) h.leaveSettings(() => h.selectScene(sc));
          break;
        }
        case "location": {
          let resolvedOffset = target.offset;
          if (target.lineId != null && target.lineId !== "") {
            const liveText = buffers.current.get(target.file);
            if (liveText !== undefined) {
              const utf16 = locateLine(liveText, target.lineId, target.offset);
              if (utf16 !== null) {
                resolvedOffset = new PositionMap(liveText).utf16ToByte(utf16);
              }
            }
          }
          h.leaveSettings(() => h.goTo(target.file, resolvedOffset));
          break;
        }
        case "entry":
          if (target.path === "") h.selectScreen("bible");
          else h.openEntry(target.path);
          break;
        case "plot":
          h.leaveSettings(() => {
            setFlowView("plot");
            if (target.file !== null || target.route !== null) {
              plotFocusSeq.current += 1;
              setPlotFocusSynopsis({
                file: target.file,
                route: target.route,
                seq: plotFocusSeq.current,
              });
            }
            setScreen("flow");
          });
          break;
        case "concept":
          h.selectScreen("concept");
          break;
        case "flow":
          h.selectScreen("flow");
          break;
      }
    });
    return () => {
      void unlistenClosed.then((f) => f());
      void unlistenMutated.then((f) => f());
      void unlistenNavigate.then((f) => f());
    };
  }, [
    aiConn.bumpProvenance,
    aiWork.bumpBranchesVersion,
    aiWork.importFindings,
  ]);

  const goTo = useCallback(
    (file: string, byteOffset: number | null, stay = false) => {
      const text = buffers.current.get(file);
      if (text === undefined || project === null) return;
      if (!stay) {
        setScreen("text");
        if (byteOffset !== null) setStoryResolution("scene");
      }
      setCurrentFile(file);
      if (file !== currentFile)
        setAnalysis(analysisFor(project.summary, file, text));
      if (byteOffset !== null) {
        setFocus((f) => ({
          offset: new PositionMap(text).byteToUtf16(byteOffset),
          seq: (f?.seq ?? 0) + 1,
          quiet: stay,
        }));
      }
    },
    [project, currentFile],
  );

  const openFromSettings = useCallback(
    (file: string, offset: number) =>
      session.leaveSettings(() => goTo(file, offset)),
    [session.leaveSettings, goTo],
  );

  const selectScene = useCallback(
    (target: SceneSummary) => goTo(target.file, target.span[0]),
    [goTo],
  );

  aiNavHandlersRef.current = {
    onStoryWritten: session.onStoryWritten,
    closeFile,
    showSummary,
    selectScene,
    goTo,
    openEntry,
    selectScreen: session.selectScreen,
    leaveSettings: session.leaveSettings,
  };

  const goToRef = useRef(goTo);
  goToRef.current = goTo;
  const selectFlowScene = useCallback((id: string | null) => {
    setFlowScene(id);
    const { project: p, screen: now, currentScene: here } = latest.current;
    if (id === null || p === null || now !== "flow" || id === here) return;
    const target = p.summary.scenes.find((s) => s.id === id);
    if (target !== undefined)
      goToRef.current(target.file, target.span[0], true);
  }, []);
  useEffect(() => {
    if (screen === "text" && currentScene !== null) setFlowScene(currentScene);
  }, [screen, currentScene]);

  const onVariableRequestHandled = useCallback(
    () => setVariableRequest(null),
    [],
  );

  const onDefinition = useCallback(
    (definition: Definition) => {
      switch (definition.kind) {
        case "scene":
          if (
            definition.resolvedUtf16 !== undefined &&
            definition.file === currentFile
          ) {
            setScreen("text");
            setFocus((f) => ({
              offset: definition.resolvedUtf16 ?? 0,
              seq: (f?.seq ?? 0) + 1,
              quiet: false,
            }));
          } else {
            goTo(definition.file, definition.span[0]);
          }
          return;
        case "scene_ref": {
          const target = project?.summary.scenes.find(
            (s) => s.id === definition.id,
          );
          if (target === undefined)
            setNotice(`シーン ${definition.id} はありません`);
          else selectScene(target);
          return;
        }
        case "entry":
          requestBible((seq) => ({
            kind: "entry",
            path: definition.path,
            seq,
          }));
          return;
        case "variable":
          variableSeq.current += 1;
          setVariableRequest({
            key: definition.key,
            seq: variableSeq.current,
          });
          setScreen("variables");
          if (!definition.declared) {
            setNotice(`変数 ${definition.key} は variables.yaml に未宣言です`);
          }
          return;
        case "unresolved":
          setNotice(definition.message);
          return;
      }
    },
    [currentFile, goTo, project, selectScene, requestBible],
  );

  const openFound = useCallback(
    (target: FindTarget) => {
      switch (target.kind) {
        case "command":
          target.command.run();
          return;
        case "scene":
          session.leaveSettings(() => selectScene(target.scene));
          return;
        case "entry":
          session.leaveSettings(() =>
            requestBible((seq) => ({ kind: "entry", path: target.path, seq })),
          );
          return;
        case "asset":
          session.leaveSettings(() => {
            setAssetRequest((r) => ({ id: target.id, seq: (r?.seq ?? 0) + 1 }));
            setScreen("assets");
          });
          return;
      }
    },
    [session.leaveSettings, selectScene, requestBible],
  );

  const textOfBuffer = useCallback(
    (file: string) => buffers.current.get(file),
    [],
  );

  const onSelectDiagnostic = useCallback(
    (d: IrDiagnostic) => {
      if (d.file.startsWith("bible/entries/")) {
        requestBible((seq) => ({ kind: "entry", path: d.file, seq }));
      } else if (d.file === "variables.yaml") {
        setScreen("variables");
      } else if (d.file === "assets/catalog.yaml") {
        setScreen("assets");
      } else if (d.file === "concept.md" || d.file.startsWith("ideas/")) {
        setScreen("concept");
      } else {
        goTo(d.file, d.span[0]);
      }
    },
    [goTo, requestBible],
  );

  const openPalette = useCallback(() => setPalette(true), []);
  const openQuickOpen = useCallback(() => setQuickOpen(true), []);
  const selectStoryResolution = useCallback(
    (next: StoryResolution) => {
      session.leaveSettings(() => {
        setStoryResolution(next);
        setScreen("text");
      });
    },
    [session.leaveSettings],
  );
  const openCauseReview = useCallback(() => {
    session.leaveSettings(() => {
      setOpenCauseSeq((n) => n + 1);
      setScreen("ai");
    });
  }, [session.leaveSettings]);
  const jumpFirstUnread = useCallback(() => {
    const targetId =
      reviewSummary?.gate.first_unread_scene ??
      reviewSummary?.scenes.find((s) => s.unread_ai_lines > 0)?.scene_id ??
      null;
    if (targetId === null || project === null) return;
    const sc = project.summary.scenes.find((s) => s.id === targetId);
    if (sc === undefined) return;
    setStoryResolution("scene");
    session.leaveSettings(() => selectScene(sc));
  }, [project, reviewSummary, selectScene, session.leaveSettings]);
  const openAiTaskForStory = useCallback(
    (
      task: string,
      targetScene: string | null,
      targetFile: string | null = null,
    ) => {
      const nextSeq =
        (aiWork.aiScreenRequest?.seq ?? 0) + (aiWindowRequest?.seq ?? 0) + 1;
      if (aiWindowOpen) {
        const nextReq = {
          task,
          scene: targetScene,
          file: targetFile,
          lang: null,
          seq: nextSeq,
        };
        setAiWindowRequest(nextReq);
        openAiWindow(
          buildAiWindowContext({
            projectRoot,
            screen,
            currentScene,
            dirty,
            dirtySettings: settingsDrafts,
            openSeq,
            savedVersion,
            settingsVersion,
            ideasVersion,
            plotVersion,
            notesVersion,
            requestedTask: nextReq.task,
            requestedScene: nextReq.scene,
            requestedFile: nextReq.file,
            requestedLang: null,
            requestedSeq: nextReq.seq,
          }),
        ).catch((e: unknown) => setError(String(e)));
      } else {
        aiWork.setAiScreenRequest({
          task,
          scene: targetScene,
          file: targetFile,
          lang: null,
          seq: nextSeq,
        });
        session.selectScreen("ai");
      }
    },
    [
      aiWindowOpen,
      aiWindowRequest?.seq,
      aiWork.aiScreenRequest?.seq,
      aiWork.setAiScreenRequest,
      currentScene,
      dirty,
      settingsDrafts,
      ideasVersion,
      notesVersion,
      openSeq,
      plotVersion,
      projectRoot,
      savedVersion,
      screen,
      session.selectScreen,
      settingsVersion,
    ],
  );
  const handleSkeletonAdopted = useCallback(
    (res: AdoptStorySkeletonResult) => {
      session.onStoryWritten(res.file, res.text);
      setProject((p) => {
        if (p === null) return null;
        const files = p.files.includes(res.file)
          ? p.files
          : [...p.files, res.file].sort();
        return { ...p, files };
      });
      if (latest.current.currentFile === null) {
        setCurrentFile(res.file);
      }
      if (res.synopses_written.length > 0) {
        setPlotVersion((v) => v + 1);
      }
      showSummary(res.summary, res.checks);
      aiConn.bumpProvenance();
    },
    [aiConn.bumpProvenance, session.onStoryWritten, showSummary],
  );
  const handleUndoSkeletonChanges = useCallback(
    async (
      changes: readonly FileChange[],
      priorLineProvenance?: readonly PriorLineProvenance[],
      priorFieldProvenance?: readonly PriorFieldProvenance[],
    ): Promise<string | null> => {
      const problem = await aiWork.restoreStoryChanges(
        changes,
        priorLineProvenance,
        priorFieldProvenance,
      );
      if (problem !== null) return problem;
      for (const ch of changes) {
        if (ch.before === null && ch.path.startsWith("story/")) {
          closeFile(ch.path);
        }
      }
      aiConn.bumpProvenance();
      return null;
    },
    [aiConn.bumpProvenance, aiWork.restoreStoryChanges, closeFile],
  );

  useGlobalShortcuts({
    hasProjectRef,
    overlayOpenRef,
    openPicker: session.openPicker,
    create: session.create,
    togglePanel: panelLayout.toggleCurrentPanel,
    toggleAiFocus: panelLayout.toggleCurrentAiFocus,
    openPalette,
    openQuickOpen,
    updateViewPrefs,
    selectScreen: session.selectScreen,
    selectStoryResolution,
  });

  // 今のブランチ（タイトルバー）：作品を開いたときと、ウィンドウに戻ってきたときに読む。
  const branchRoot = project?.root ?? null;
  useEffect(() => {
    if (branchRoot === null) {
      setBranch(null);
      return;
    }
    let live = true;
    const read = () => {
      aiBranches()
        .then((b) => {
          if (live) setBranch(b.repo ? b.current : null);
        })
        .catch(() => {
          if (live) setBranch(null);
        });
    };
    read();
    window.addEventListener("focus", read);
    return () => {
      live = false;
      window.removeEventListener("focus", read);
    };
  }, [branchRoot]);

  // ルートごとの文字数（ステータスバー）。本文が変わってから少し待って取り直す。
  const statSummary = project?.summary;
  useEffect(() => {
    if (statSummary === undefined) return;
    let live = true;
    const timer = setTimeout(() => {
      routeStats()
        .then((s) => {
          if (live) setStats(s);
        })
        .catch(() => {});
    }, 1500);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [statSummary]);

  const counts = countBySeverity(allDiagnostics);
  const conflict =
    currentFile === null ? undefined : conflicts.get(currentFile);
  void savedVersion;
  const savedText =
    currentFile === null ? "" : (saved.current.get(currentFile) ?? "");
  const currentText =
    currentFile === null ? "" : (buffers.current.get(currentFile) ?? "");
  const mode: ViewMode =
    currentFile === null ? "writing" : (modes.get(currentFile) ?? "writing");
  const titles = useMemo(
    () => new Map((project?.summary.scenes ?? []).map((s) => [s.id, s.title])),
    [project?.summary.scenes],
  );
  const currentRoute =
    project?.summary.scenes.find((s) => s.id === currentScene)?.meta.route ??
    null;
  const routeStat = statOfRoute(stats, currentRoute);

  const commands = useMemo(
    (): Command[] =>
      buildCommands({
        viewPrefs,
        currentFile,
        buffers,
        lastCursor,
        selectScreen: session.selectScreen,
        updateViewPrefs,
        setQuickOpen,
        sendPreview: previewCtrl.sendPreview,
        playAtCursor: previewCtrl.playAtCursor,
        onRename: rename.onRename,
        toggleMode,
        onDeleteChapter: rename.onDeleteChapter,
        aiFocus: panelLayout.aiFocus,
        canAiFocus: panelLayout.canAiFocus,
        toggleAiFocus: panelLayout.toggleCurrentAiFocus,
        onOpenOverview: openOverview,
        onOpenRelations: openRelations,
        onOpenAiWindow,
        onSelectStoryResolution: selectStoryResolution,
        onOpenCauseReview: openCauseReview,
      }),
    [
      viewPrefs,
      currentFile,
      session.selectScreen,
      updateViewPrefs,
      previewCtrl.sendPreview,
      previewCtrl.playAtCursor,
      rename.onRename,
      toggleMode,
      rename.onDeleteChapter,
      panelLayout.aiFocus,
      panelLayout.canAiFocus,
      panelLayout.toggleCurrentAiFocus,
      openOverview,
      openRelations,
      onOpenAiWindow,
      selectStoryResolution,
      openCauseReview,
    ],
  );

  const focusing = viewPrefs.focus && screen === "text";
  const mixedLineBreak = useMemo(
    () => (hasMixedLineBreaks(savedText) ? lineBreakOf(savedText) : null),
    [savedText],
  );
  const currentSceneSummary =
    currentScene === null
      ? undefined
      : project?.summary.scenes.find((s) => s.id === currentScene);

  const statusItems: StatusItems =
    project === null
      ? []
      : screen === "text"
        ? textStatus({
            mode: currentFile === null ? null : mode,
            scene:
              currentSceneSummary === undefined
                ? null
                : {
                    id: currentSceneSummary.id,
                    title: currentSceneSummary.title,
                    chars: formatChars(currentSceneSummary.chars),
                  },
            file: currentFile,
            fileChars:
              currentFile === null
                ? null
                : formatChars(fileChars(project.summary.scenes, currentFile)),
            route: routeStat === null ? null : routeStatText(routeStat),
          })
        : screen === "check"
          ? checkStatus({
              stage2: stage2Ctrl.stage2Running
                ? "running"
                : stage2Ctrl.stage2 !== null
                  ? "done"
                  : stage2Ctrl.stage2Discarded
                    ? "stale"
                    : "none",
              counts,
            })
          : screen === "ai"
            ? aiRunStatus({
                running: aiAdapters.aiActive,
                pending: aiWork.aiBranchState?.branches.length ?? 0,
                history: aiWork.aiHistory.length,
              })
            : screen === "preferences"
              ? preferencesStatus()
              : (screenStatus.get(screen) ?? [
                  { text: SCREEN_LABEL[screen], strong: true },
                ]);

  overlayOpenRef.current =
    palette ||
    quickOpen ||
    rename.renaming !== null ||
    session.unsavedDialog !== null;

  return (
    <StatusContext.Provider value={publishStatus}>
      <AskUnsavedContext.Provider value={session.askUnsaved}>
        <PanelLayoutContext.Provider value={panelLayout.contextValue}>
          <div
            className={panelLayout.narrow ? "app is-narrow" : "app"}
            data-panel={panelLayout.panel}
            data-ai-focus={panelLayout.aiFocus ? "on" : undefined}
            data-resizing={panelLayout.resizing ? "on" : undefined}
            style={
              {
                "--ctx-width": `${panelLayout.contextWidth}px`,
              } as CSSProperties
            }
          >
            <TitleBar
              title={project?.title ?? null}
              branch={branch}
              recent={session.recent}
              onOpen={() => void session.openPicker()}
              onCreate={() => void session.create()}
              onOpenRecent={(path) => void session.open(path)}
              onReveal={() => {
                revealProject().catch((e: unknown) => setError(String(e)));
              }}
              onProjectSettings={() => session.selectScreen("preferences")}
              onSearch={() => setPalette(true)}
              ai={aiAdapters.ai}
              onOpenAi={() => session.selectScreen("ai")}
              onPreferences={() => session.selectScreen("preferences")}
              onActiveConnection={aiConn.chooseActiveConnection}
              onClearTaskConnections={aiConn.clearTaskConnections}
              play={
                previewCtrl.play === null
                  ? null
                  : {
                      ...previewCtrl.play,
                      fromStart: previewCtrl.playStart,
                      fromScene: previewCtrl.sceneToPlay,
                    }
              }
              panel={{
                shown: panelLayout.panel !== "hidden",
                available: panelLayout.panelAvailable,
                onToggle: panelLayout.toggleCurrentPanel,
              }}
            />
            {error !== null && (
              <div className="error app-error" role="alert">
                <p>{error}</p>
                <button
                  type="button"
                  className="error-close"
                  aria-label="誤りの通知を閉じる"
                  onClick={() => setError(null)}
                >
                  閉じる
                </button>
              </div>
            )}
            <div className="body">
              {project !== null && focusing && (
                <button
                  type="button"
                  className="btn btn-sm focus-exit"
                  onClick={() =>
                    updateViewPrefs((p) => ({ ...p, focus: false }))
                  }
                >
                  集中モードを終える（{keyLabel("Mod-Shift-F", IS_MAC)}）
                </button>
              )}
              {project !== null && !focusing && (
                <LeftBar
                  screen={screen === "preview" ? "text" : screen}
                  counts={counts}
                  aiRunning={aiAdapters.aiActive > 0}
                  onSelect={session.selectScreen}
                />
              )}
              <main className="workspace">
                {project === null ? (
                  <Welcome
                    recent={session.recent}
                    onOpen={() => void session.openPicker()}
                    onCreate={() => void session.create()}
                    onOpenRecent={(path) => void session.open(path)}
                  />
                ) : (
                  <>
                    <EditorWorkspace
                      visible={screen === "text"}
                      project={project}
                      openSeq={openSeq}
                      settingsVersion={settingsVersion}
                      savedVersion={savedVersion}
                      notesVersion={notesVersion}
                      commentsData={commentsData}
                      aiFieldMap={aiConn.aiFieldMap}
                      onCommentsUpdated={setCommentsData}
                      onNotesMutated={() => {
                        setNotesVersion((v) => v + 1);
                        aiConn.bumpProvenance();
                      }}
                      onOpenAiProduction={(req) => {
                        const nextSeq =
                          (aiWork.aiScreenRequest?.seq ?? 0) +
                          (aiWindowRequest?.seq ?? 0) +
                          1;
                        if (aiWindowOpen) {
                          const nextReq = {
                            task: req.task,
                            scene: req.scene,
                            lang: req.lang ?? null,
                            seq: nextSeq,
                          };
                          setAiWindowRequest(nextReq);
                          openAiWindow(
                            buildAiWindowContext({
                              projectRoot,
                              screen,
                              currentScene,
                              dirty,
                              openSeq,
                              savedVersion,
                              settingsVersion,
                              ideasVersion,
                              plotVersion,
                              notesVersion,
                              requestedTask: nextReq.task,
                              requestedScene: nextReq.scene,
                              requestedLang: nextReq.lang,
                              requestedSeq: nextReq.seq,
                            }),
                          ).catch((e: unknown) => setError(String(e)));
                        } else {
                          aiWork.setAiScreenRequest({
                            task: req.task,
                            scene: req.scene,
                            lang: req.lang ?? null,
                            seq: nextSeq,
                          });
                          session.selectScreen("ai");
                        }
                      }}
                      stopVoiceRef={editorStopVoiceRef}
                      currentFile={currentFile}
                      currentText={currentText}
                      savedText={savedText}
                      currentScene={currentScene}
                      currentSceneSummary={currentSceneSummary}
                      scene={scene}
                      mode={mode}
                      titles={titles}
                      analysis={analysis}
                      focus={focus}
                      replace={replace}
                      dirty={dirty}
                      conflict={conflict}
                      merge={session.merge}
                      mixedLineBreak={mixedLineBreak}
                      allDiagnostics={allDiagnostics}
                      assist={assist}
                      editorSettings={editorSettings}
                      viewPrefs={viewPrefs}
                      saveRequest={session.saveRequest}
                      openSearch={openSearch}
                      editorFind={search.editorFind}
                      found={search.found}
                      aiLineMap={aiConn.aiLineMap}
                      findingMap={aiWork.findingMap}
                      sceneFindings={findingsForScene(
                        aiWork.aiFindings,
                        currentScene,
                      )}
                      previewMarker={previewCtrl.previewMarker}
                      textOfBuffer={textOfBuffer}
                      onSelectScene={selectScene}
                      onGoTo={(file, offset) => goTo(file, offset)}
                      onAddChapter={rename.onAddChapter}
                      onRenameChapter={rename.onRenameChapter}
                      onDeleteChapter={rename.onDeleteChapter}
                      onSelectMode={selectMode}
                      onOpenSearch={() => setOpenSearch((n) => n + 1)}
                      onUpdateViewPrefs={updateViewPrefs}
                      onResolveConflict={session.resolveConflict}
                      onStartMerge={session.startMerge}
                      onFinishMerge={session.finishMerge}
                      onCancelMerge={() => session.setMerge(null)}
                      onIdle={session.onIdle}
                      onComposingChange={session.onComposingChange}
                      onDirty={session.onDirty}
                      onSave={session.onSave}
                      onReplaceSkipped={session.onReplaceSkipped}
                      onToggleView={toggleMode}
                      onCursor={onCursor}
                      onDefinition={onDefinition}
                      onQuickOpen={() => setQuickOpen(true)}
                      onPlayHere={previewCtrl.playHere}
                      onRename={rename.onRename}
                      onCloseFound={() => search.setFindAllSpec(null)}
                      onRegister={onRegister}
                      onOpenCharacter={(id) =>
                        requestBible((seq) => ({
                          kind: "character",
                          id,
                          seq,
                        }))
                      }
                      onGoToFinding={aiWork.goToFinding}
                      onDismissFinding={aiWork.dismissFinding}
                      editorAi={aiAdapters.editorAi}
                      findingFix={findingFixAi}
                      stubSnapshots={aiWork.stubSnapshots}
                      onReplaceDraft={aiWork.replaceDraft}
                      onUndoStoryChanges={aiWork.restoreStoryChanges}
                      storyResolution={storyResolution}
                      onStoryResolution={setStoryResolution}
                      activeStoryRoute={activeStoryRoute}
                      onActiveStoryRoute={setActiveStoryRoute}
                      reviewSummary={reviewSummary}
                      reviewError={reviewError}
                      onReviewUpdated={handleReviewUpdated}
                      onJumpFirstUnread={jumpFirstUnread}
                      aiConnections={aiConn.aiTaskConnections}
                      aiBusy={aiAdapters.aiActive > 0}
                      onStoryWritten={(result) => {
                        session.onStoryWritten(result.file, result.text);
                        showSummary(result.summary, result.checks);
                      }}
                      onSkeletonAdopted={handleSkeletonAdopted}
                      onUndoSkeletonChanges={handleUndoSkeletonChanges}
                      onDraftStub={(sceneId) => {
                        const taskId =
                          aiConn.aiTasks?.find(
                            (t) => t.task.id === "draft_stub",
                          )?.task.id ?? "draft_stub";
                        openAiTaskForStory(taskId, sceneId, null);
                      }}
                      onOpenChapterAuto={(chapterFile) => {
                        const autoId =
                          aiConn.aiTasks?.find((t) => t.task.level === "auto")
                            ?.task.id ?? "draft_chapter";
                        openAiTaskForStory(autoId, null, chapterFile);
                      }}
                      onOpenPreferences={() =>
                        session.selectScreen("preferences")
                      }
                    />
                    {(screen === "flow" || visited.has("flow")) && (
                      <section
                        className="screen flow-screen"
                        aria-label="フロー"
                        hidden={screen !== "flow"}
                      >
                        <KeepAlive active={screen === "flow"}>
                          <SceneGraph
                            projectRoot={project.root}
                            sessionId={project.sessionId}
                            summary={project.summary}
                            reviewSummary={reviewSummary}
                            checks={project.checks}
                            level={flowLevel}
                            onLevel={setFlowLevel}
                            view={flowView}
                            onView={setFlowView}
                            selectedScene={flowScene}
                            layoutVersion={layoutVersion}
                            onSelectScene={selectFlowScene}
                            onOpenConcept={() =>
                              session.selectScreen("concept")
                            }
                            onIdeasWritten={() => setIdeasVersion((v) => v + 1)}
                            onPlotWritten={() => setPlotVersion((v) => v + 1)}
                            adoptedSkeleton={adoptedSkeleton}
                            onMarkAdoptedSkeleton={markAdoptedSkeleton}
                            ideasVersion={ideasVersion}
                            plotVersion={plotVersion}
                            shown={shownCount}
                            plotAi={aiAdapters.plotAi}
                            findingFix={findingFixAi}
                            focusSynopsis={plotFocusSynopsis}
                            onOpen={selectScene}
                            onOpenAt={(file, span) => goTo(file, span[0])}
                            onOpenEntry={openEntry}
                            settingsVersion={settingsVersion}
                            chapters={project.files}
                            dirtyChapters={dirty}
                            onStoryWritten={(result) => {
                              session.onStoryWritten(result.file, result.text);
                              showSummary(result.summary, result.checks);
                            }}
                            ai={{
                              runner: aiAdapters.runnerOf(
                                aiAdapters.branchTask,
                              ),
                              result:
                                aiAdapters.branchTask === null
                                  ? undefined
                                  : aiWork.aiResults.get(
                                      aiAdapters.branchTask.task.id,
                                    ),
                              hidden: aiWork.branchHidden,
                              onAdopt: (proposal, key, model) =>
                                aiWork.adoptBranch(
                                  proposal,
                                  key,
                                  model,
                                  aiAdapters.branchTask?.task.id ??
                                    "branch_ideas",
                                ),
                              onReject: (key) =>
                                aiWork.setBranchHidden((h) =>
                                  new Set(h).add(key),
                                ),
                            }}
                          />
                        </KeepAlive>
                      </section>
                    )}
                    {(screen === "concept" || visited.has("concept")) && (
                      <section
                        className="screen concept-screen"
                        aria-label="企画"
                        hidden={screen !== "concept"}
                      >
                        <KeepAlive active={screen === "concept"}>
                          <ConceptScreen
                            scenes={project.summary.scenes}
                            chapters={project.files}
                            dirtyChapters={dirty}
                            settingsVersion={settingsVersion}
                            ideasVersion={ideasVersion}
                            aiFields={aiConn.aiFieldMap}
                            findingFix={findingFixAi}
                            onWritten={onSettingsWritten}
                            onStoryWritten={session.onStoryWritten}
                            onOpenLocation={openFromSettings}
                            onOpenEntry={openEntry}
                            onUnsaved={onConceptDraft}
                            ai={{
                              questions: aiAdapters.runnerOf(
                                aiAdapters.questionTask,
                              ),
                              sort: aiAdapters.runnerOf(aiAdapters.sortTask),
                              findings:
                                aiAdapters.questionTask === null
                                  ? []
                                  : aiWork.aiFindings.filter(
                                      (f) =>
                                        f.task ===
                                        aiAdapters.questionTask?.task.id,
                                    ),
                              onDismissFinding: aiWork.dismissFinding,
                              suggestions: aiAdapters.ideaSuggestions,
                              onHideSuggestion: (key) =>
                                aiWork.setIdeaHidden((h) =>
                                  new Set(h).add(key),
                                ),
                              onSkeleton:
                                aiAdapters.skeletonTask === null
                                  ? null
                                  : () => {
                                      const taskId =
                                        aiAdapters.skeletonTask?.task.id;
                                      if (taskId === undefined) return;
                                      aiWork.setAiScreenRequest((r) => ({
                                        task: taskId,
                                        seq: (r?.seq ?? 0) + 1,
                                      }));
                                      session.selectScreen("ai");
                                    },
                              draft: {
                                runner: aiAdapters.runnerOf(
                                  aiAdapters.conceptDraftTask,
                                ),
                                result:
                                  aiAdapters.conceptDraftResult?.kind === "ok"
                                    ? {
                                        run: aiAdapters.conceptDraftResult.run,
                                        text:
                                          aiAdapters.conceptDraftResult
                                            .written ?? "",
                                        ok: aiAdapters.conceptDraftResult
                                          .wroteOk,
                                        fields:
                                          aiAdapters.conceptDraftResult
                                            .fields[0] ?? null,
                                        notes: [
                                          ...aiAdapters.conceptDraftResult
                                            .notes,
                                          ...aiAdapters.conceptDraftResult
                                            .unread,
                                        ],
                                      }
                                    : aiAdapters.conceptDraftResult?.kind ===
                                        "failed"
                                      ? {
                                          run: aiAdapters.conceptDraftResult
                                            .run,
                                          text: aiAdapters.conceptDraftResult
                                            .message,
                                          ok: false,
                                          fields: null,
                                        }
                                      : null,
                                decisions: aiWork.fieldDecisions,
                                onAdopt: (run, proposal, written) =>
                                  aiAdapters.conceptDraftTask === null ||
                                  aiAdapters.conceptDraftResult?.kind !== "ok"
                                    ? Promise.resolve(null)
                                    : aiWork.adoptField(
                                        run,
                                        proposal,
                                        written,
                                        aiAdapters.conceptDraftTask.task.id,
                                        aiAdapters.conceptDraftResult.model,
                                      ),
                                onReject: aiWork.rejectField,
                                onDismiss: aiWork.hideResult,
                              },
                              brainstorm: aiAdapters.brainstormAiFor(false),
                            }}
                          />
                        </KeepAlive>
                      </section>
                    )}
                    {(screen === "bible" || visited.has("bible")) && (
                      <section
                        className="screen bible-screen"
                        aria-label="設定DB"
                        hidden={screen !== "bible"}
                      >
                        <KeepAlive active={screen === "bible"}>
                          <BibleScreen
                            key={`${project.root}\u0000${openSeq}`}
                            projectRoot={project.root}
                            visible={screen === "bible"}
                            summary={project.summary}
                            scenes={project.summary.scenes}
                            diagnostics={allDiagnostics}
                            settingsVersion={settingsVersion}
                            savedVersion={savedVersion}
                            layoutVersion={layoutVersion}
                            request={bibleRequest}
                            onModeChange={setBibleMode}
                            ai={{
                              runner: aiAdapters.entriesRunner,
                              result:
                                aiAdapters.entriesResult?.kind === "ok"
                                  ? {
                                      run: aiAdapters.entriesResult.run,
                                      text:
                                        aiAdapters.entriesResult.written ?? "",
                                      ok: aiAdapters.entriesResult.wroteOk,
                                      fields: aiAdapters.entriesResult.fields,
                                      notes: [
                                        ...aiAdapters.entriesResult.notes,
                                        ...aiAdapters.entriesResult.unread,
                                      ],
                                      pendingEntries:
                                        aiAdapters.entriesResult.pendingEntries,
                                    }
                                  : aiAdapters.entriesResult?.kind === "failed"
                                    ? {
                                        run: aiAdapters.entriesResult.run,
                                        text: aiAdapters.entriesResult.message,
                                        ok: false,
                                        fields: [],
                                        notes: [],
                                      }
                                    : null,
                              decisions: aiWork.fieldDecisions,
                              onAdopt: (run, proposal, written) =>
                                aiAdapters.entriesTask === null ||
                                aiAdapters.entriesResult?.kind !== "ok"
                                  ? Promise.resolve(null)
                                  : aiWork.adoptField(
                                      run,
                                      proposal,
                                      written,
                                      aiAdapters.entriesTask.task.id,
                                      aiAdapters.entriesResult.model,
                                    ),
                              onReject: aiWork.rejectField,
                              onCreatePendingEntry: (entry) =>
                                aiAdapters.entriesTask === null ||
                                aiAdapters.entriesResult?.kind !== "ok"
                                  ? Promise.resolve(null)
                                  : aiWork.adoptPendingEntry(
                                      entry,
                                      aiAdapters.entriesTask.task.id,
                                      aiAdapters.entriesResult.model,
                                      aiAdapters.entriesResult.request ?? null,
                                    ),
                              onDismiss: aiWork.hideResult,
                            }}
                            characterDev={characterDevAi}
                            characterDevStore={characterDevStore}
                            onOpenPlot={(target) => {
                              session.leaveSettings(() => {
                                setFlowView("plot");
                                if (target !== undefined) {
                                  plotFocusSeq.current += 1;
                                  setPlotFocusSynopsis({
                                    file: target.file,
                                    route: target.route,
                                    seq: plotFocusSeq.current,
                                  });
                                }
                                setScreen("flow");
                              });
                            }}
                            aiFields={aiConn.aiFieldMap}
                            onWritten={onSettingsWritten}
                            onOpenLocation={openFromSettings}
                            onUnsaved={onBibleDraft}
                            onRequestHandled={onBibleRequestHandled}
                            onRenameEntry={(typeId, id, name) =>
                              rename.setRenaming({
                                target: {
                                  kind: "entry_id",
                                  type_id: typeId,
                                  id,
                                },
                                current: id,
                                label: `エントリのID（${name}）`,
                              })
                            }
                          />
                        </KeepAlive>
                      </section>
                    )}
                    {(screen === "assets" || visited.has("assets")) && (
                      <section
                        className="screen assets-screen"
                        aria-label="素材"
                        hidden={screen !== "assets"}
                      >
                        <KeepAlive active={screen === "assets"}>
                          <AssetsScreen
                            visible={screen === "assets"}
                            uiZoom={viewPrefs.zoom}
                            root={project.root}
                            request={assetRequest}
                            summary={project.summary}
                            scenes={project.summary.scenes}
                            settingsVersion={settingsVersion}
                            shown={shownCount}
                            onWritten={onSettingsWritten}
                            onOpenLocation={openFromSettings}
                          />
                        </KeepAlive>
                      </section>
                    )}
                    {(screen === "variables" || visited.has("variables")) && (
                      <section
                        className="screen variables-screen"
                        aria-label="変数"
                        hidden={screen !== "variables"}
                      >
                        <KeepAlive active={screen === "variables"}>
                          <VariablesScreen
                            scenes={project.summary.scenes}
                            diagnostics={allDiagnostics}
                            characters={assist?.characters ?? []}
                            settingsVersion={settingsVersion}
                            onWritten={onSettingsWritten}
                            onOpenLocation={openFromSettings}
                            onUnsaved={onVariablesDraft}
                            textOf={textOfBuffer}
                            onOpenCharacter={(id) =>
                              requestBible((seq) => ({
                                kind: "character",
                                id,
                                seq,
                              }))
                            }
                            stage2={stage2Ctrl.variablesStage2}
                            onOpenCheck={() => session.selectScreen("check")}
                            request={variableRequest}
                            onRequestHandled={onVariableRequestHandled}
                          />
                        </KeepAlive>
                      </section>
                    )}
                    {screen === "preview" && (
                      <section
                        className="screen preview-screen"
                        aria-label="プレビュー"
                      >
                        <PreviewScreen
                          data={previewCtrl.preview}
                          error={previewCtrl.previewError}
                          assetUrl={assetUrl}
                          onShowInEditor={previewCtrl.showPreviewLine}
                          onLine={previewCtrl.onPreviewLine}
                          onClose={previewCtrl.closePreview}
                          request={previewCtrl.previewRequest}
                          onOpenWindow={previewCtrl.openWindow}
                        />
                      </section>
                    )}
                    {(screen === "export" || visited.has("export")) && (
                      <section
                        className="screen export-screen"
                        aria-label="出力"
                        hidden={screen !== "export"}
                      >
                        <KeepAlive active={screen === "export"}>
                          <ExportScreen
                            summary={project.summary}
                            notesVersion={notesVersion}
                            unsaved={dirty.size}
                            load={scriptSheet}
                            write={exportScript}
                            assetUrl={assetUrl}
                            stopVoiceRef={exportStopVoiceRef}
                            loadLanguages={listI18nLanguages}
                            writeRenpy={exportRenpy}
                            writeTyrano={exportTyrano}
                            writeUtage={exportUtage}
                            writeBook={exportBook}
                            loadBookSettings={loadBookSettings}
                            loadPlugins={loadExportPlugins}
                            runPlugin={exportPlugin}
                            ask={confirm}
                            loadChoices={readingChoices}
                            writeText={exportText}
                            loadProvenance={aiLines}
                            writeProvenance={exportProvenance}
                            writeOrders={exportOrders}
                            onShowPanel={() =>
                              panelLayout.showScreenPanel("export")
                            }
                          />
                        </KeepAlive>
                      </section>
                    )}
                    {(screen === "ai" || visited.has("ai")) && (
                      <section
                        className="screen ai-screen"
                        aria-label="AI実行"
                        hidden={screen !== "ai"}
                      >
                        <KeepAlive active={screen === "ai"}>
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
                            onOpenWindow={onOpenAiWindow}
                            detachedWindowOpen={aiWindowOpen}
                            onOpenPreferences={() =>
                              session.selectScreen("preferences")
                            }
                            reviewSummary={reviewSummary}
                            reviewError={reviewError}
                            dirtySettings={settingsDrafts}
                            onJumpFirstUnread={jumpFirstUnread}
                            openCauseSeq={openCauseSeq}
                            onBibleWritten={onSettingsWritten}
                            running={aiWork.aiRunState}
                            results={aiWork.aiResults}
                            history={aiWork.aiHistory}
                            findings={aiWork.aiFindings}
                            onPrepare={prepareAiTask}
                            onRun={aiWork.runTask}
                            onCancel={aiWork.cancelTaskRun}
                            onGoToFinding={aiWork.goToFinding}
                            onDismissFinding={aiWork.dismissFinding}
                            proposalFiles={aiWork.aiProposalFiles}
                            textVersion={savedVersion + session.textVersion}
                            onAdopt={aiWork.adopt}
                            onGoToProposal={aiWork.goToProposal}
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
                              aiBranchMerge(name, project.sessionId).finally(
                                () => aiWork.bumpBranchesVersion(),
                              )
                            }
                            onBranchDelete={async (name) => {
                              const expected = project.sessionId;
                              const ok = await confirm(
                                `AI のブランチ ${name} を、取り込まずに破棄します。元に戻せません。`,
                                "AIのブランチを破棄",
                              );
                              if (!ok) return false;
                              try {
                                await aiBranchDelete(name, expected);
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
                                aiWork.setBranchHidden((h) =>
                                  new Set(h).add(key),
                                ),
                              drift: aiWork.drift,
                              driftPending: aiWork.driftPending,
                              driftError: aiWork.driftError,
                              driftHidden: aiWork.driftHidden,
                              onRejectDrift: (key) =>
                                aiWork.setDriftHidden((h) =>
                                  new Set(h).add(key),
                                ),
                              onAdoptDrift: aiWork.adoptDrift,
                              summarizeRun: aiWork.summarizeRun,
                              summarizeResult: aiWork.summarizeResult,
                              summarizeError: aiWork.summarizeError,
                              onSummarize: aiWork.runSummarize,
                              onCancelSummarize: aiWork.cancelSummarize,
                            }}
                            workbench={{
                              summary: project.summary,
                              sessionId: project.sessionId,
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
                              onIdeasWritten: () =>
                                setIdeasVersion((v) => v + 1),
                              onPlotWritten: () => setPlotVersion((v) => v + 1),
                              onProductionMutated: () => {
                                setNotesVersion((v) => v + 1);
                                aiConn.bumpProvenance();
                              },
                              onStoryWritten: (result) => {
                                session.onStoryWritten(
                                  result.file,
                                  result.text,
                                );
                                showSummary(result.summary, result.checks);
                              },
                              onOpenScene: (sc) =>
                                session.leaveSettings(() => selectScene(sc)),
                              onOpenLocation: openFromSettings,
                              onOpenEntry: (path) => {
                                if (path === "") {
                                  session.selectScreen("bible");
                                } else {
                                  openEntry(path);
                                }
                              },
                              onOpenPlot: (target) => {
                                session.leaveSettings(() => {
                                  setFlowView("plot");
                                  if (target !== undefined) {
                                    plotFocusSeq.current += 1;
                                    setPlotFocusSynopsis({
                                      file: target.file,
                                      route: target.route,
                                      seq: plotFocusSeq.current,
                                    });
                                  }
                                  setScreen("flow");
                                });
                              },
                              onOpenConcept: () =>
                                session.selectScreen("concept"),
                              onOpenFlow: () => session.selectScreen("flow"),
                            }}
                            findingFix={findingFixAi}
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
                              externalCompareRequest: compareLaunchRequest,
                              adopt: {
                                sessionId: project.sessionId ?? null,
                                scenes: project.summary.scenes,
                                chapters: project.files,
                                savedVersion,
                                textVersion: savedVersion + session.textVersion,
                                notesVersion,
                                findingFix: findingFixAi,
                                onProductionMutated: () => {
                                  setNotesVersion((v) => v + 1);
                                  aiConn.bumpProvenance();
                                },
                                onWriteDraft: aiWork.adoptDraftWithUndo,
                                onAdoptSummary: aiWork.adoptSummaryWithUndo,
                                onUndoSummary: aiWork.undoSummaryAdoption,
                                onWriteSkeleton: aiWork.adoptSkeletonWithUndo,
                                onAddIdeas: async (params) => {
                                  const res =
                                    await aiWork.addIdeasWithSession(params);
                                  if (res.ok) {
                                    setIdeasVersion((v) => v + 1);
                                    aiConn.bumpProvenance();
                                  }
                                  return res;
                                },
                                onGoToFinding: (f) =>
                                  aiWork.goToFinding({
                                    id: `jump-${f.line ?? f.scene ?? "0"}`,
                                    run: 0,
                                    task: "",
                                    taskName: "",
                                    target: f.scene,
                                    source: "",
                                    finding: f,
                                  }),
                                onOpenScene: (sceneId) => {
                                  const sc = project.summary.scenes.find(
                                    (s) => s.id === sceneId,
                                  );
                                  if (sc !== undefined) {
                                    session.leaveSettings(() =>
                                      selectScene(sc),
                                    );
                                  }
                                },
                                onImportFindings: aiWork.importFindings,
                              } satisfies AiAdoptAdapter,
                            }}
                          />
                        </KeepAlive>
                      </section>
                    )}
                    {(screen === "preferences" ||
                      visited.has("preferences")) && (
                      <section
                        className="screen preferences-screen"
                        aria-label="環境設定"
                        hidden={screen !== "preferences"}
                      >
                        <KeepAlive active={screen === "preferences"}>
                          <PreferencesScreen
                            data={aiConn.aiState}
                            error={aiConn.aiError}
                            tests={aiConn.aiTests}
                            onOverride={async (
                              name,
                              provider,
                              baseUrl,
                              model,
                              contextTokens,
                              outputTokens,
                              structured,
                              effort,
                            ) => {
                              try {
                                await setAiOverride(
                                  name,
                                  provider,
                                  baseUrl,
                                  model,
                                  contextTokens,
                                  outputTokens,
                                  structured,
                                  effort,
                                );
                              } finally {
                                await aiConn.aiChanged([name]);
                              }
                            }}
                            onRoleProfile={aiConn.saveRoleProfile}
                            onActiveConnection={aiConn.chooseActiveConnection}
                            onClearTaskConnections={aiConn.clearTaskConnections}
                            onCloudConfirm={aiConn.changeCloudConfirm}
                            onAllow={async (endpoint, allowed) => {
                              try {
                                await setAiCloudAllowed(endpoint, allowed);
                              } finally {
                                await aiConn.aiChanged(
                                  aiConn.namesOfEndpoint(endpoint),
                                );
                              }
                            }}
                            onSaveKey={async (endpoint, key) => {
                              try {
                                await setAiKey(endpoint, key);
                              } finally {
                                await aiConn.aiChanged(
                                  aiConn.namesOfEndpoint(endpoint),
                                );
                              }
                            }}
                            onDeleteKey={async (endpoint) => {
                              try {
                                await deleteAiKey(endpoint);
                              } finally {
                                await aiConn.aiChanged(
                                  aiConn.namesOfEndpoint(endpoint),
                                );
                              }
                            }}
                            onVia={async (name, via, cli) => {
                              try {
                                await setAiVia(name, via, cli);
                              } finally {
                                await aiConn.aiChanged([name]);
                              }
                            }}
                            onTest={aiConn.runAiTest}
                            onCancel={aiConn.cancelTest}
                            view={viewPrefs}
                            onView={(next) =>
                              updateViewPrefs((p) => ({ ...p, ...next }))
                            }
                            scenes={project.summary.scenes}
                            settingsVersion={settingsVersion}
                            onProjectWritten={onProjectWritten}
                          />
                        </KeepAlive>
                      </section>
                    )}
                    {(screen === "check" || visited.has("check")) && (
                      <section
                        className="screen check-screen"
                        aria-label="検証"
                        hidden={screen !== "check"}
                      >
                        <KeepAlive active={screen === "check"}>
                          <CheckScreen
                            diagnostics={stage2Ctrl.checkDiagnostics}
                            files={project.files}
                            scenes={project.summary.scenes}
                            textOf={textOfBuffer}
                            onOpen={onSelectDiagnostic}
                            onRegister={onRegister}
                            onShowPanel={() =>
                              panelLayout.showScreenPanel("check")
                            }
                            stage2={{
                              report: stage2Ctrl.stage2,
                              running: stage2Ctrl.stage2Running,
                              error: stage2Ctrl.stage2Error,
                              discarded: stage2Ctrl.stage2Discarded,
                              at: stage2Ctrl.stage2At,
                              onRun: stage2Ctrl.runStage2,
                            }}
                            sessionKey={`${project.root}\u0000${openSeq}`}
                            findingFix={findingFixAi}
                            onApplyW406={aiWork.applyW406}
                          />
                        </KeepAlive>
                      </section>
                    )}
                  </>
                )}
              </main>
            </div>
            {palette && project !== null && (
              <CommandPalette
                commands={commands}
                screen={screen}
                scenes={project.summary.scenes}
                onOpen={openFound}
                onClose={() => setPalette(false)}
              />
            )}
            {rename.renaming !== null && project !== null && (
              <RenameDialog
                symbol={rename.renaming}
                onApply={rename.doRename}
                onClose={() => rename.setRenaming(null)}
              />
            )}
            {session.unsavedDialog !== null && (
              <UnsavedDialog
                ask={session.unsavedDialog.ask}
                saving={session.unsavedSaving}
                error={session.unsavedError}
                onChoose={session.chooseUnsaved}
              />
            )}
            {quickOpen && project !== null && (
              <QuickOpen
                scenes={project.summary.scenes}
                onSelect={(s) => session.leaveSettings(() => selectScene(s))}
                onClose={() => setQuickOpen(false)}
              />
            )}
            <StatusBar
              items={statusItems}
              extra={
                screen === "text" && currentFile !== null ? (
                  <CursorPosition
                    key="cursor"
                    file={currentFile}
                    textOf={textOfBuffer}
                  />
                ) : undefined
              }
              extraAt={currentSceneSummary === undefined ? 1 : 2}
              notice={notice}
              save={
                project === null
                  ? null
                  : saveState(
                      session.saving,
                      session.saveFailed !== null &&
                        dirty.has(session.saveFailed.file)
                        ? session.saveFailed.message
                        : null,
                      dirty.size + settingsDrafts.size,
                    )
              }
              onSaveProblem={(message) => setError(message)}
              counts={counts}
              onProblems={
                project === null ? null : () => session.selectScreen("check")
              }
            />
          </div>
        </PanelLayoutContext.Provider>
      </AskUnsavedContext.Provider>
    </StatusContext.Provider>
  );
}
