// アプリの骨格（docs/ui/README.md）：タイトルバー、左端のバー、画面（本文・フロー・検証）、ステータスバー。
// 作品フォルダを開く・作る・保存する。外部の変更（Claude Codeなどの書き換え）は、コアがファイルを監視して
// 取り込み、`workspace-changed` で知らせてくる（T1-6、D045）。
// 変換中は画面を変えない（D039）：解析の結果、外部の変更の知らせ、保存の結果で表示が変わるものは、
// 変換が終わってから反映する（whenIdle）。

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AiScreen } from "./ai/AiScreen.tsx";
import { findingsForScene } from "./ai/model.ts";
import { buildCommands } from "./app/commands.ts";
import {
  analysisFor,
  applyWorkspaceChanges,
  blurActive,
  type Conflict,
  measureIpc,
  NOTICE_MS,
  type ProjectView,
  SAVE_WAIT_MS,
  withoutConflict,
  withoutFiles,
} from "./app/helpers.ts";
import { useAiAdapters } from "./app/useAiAdapters.ts";
import { useAiConnections } from "./app/useAiConnections.ts";
import { useAiWorkflow } from "./app/useAiWorkflow.ts";
import { usePreviewController } from "./app/usePreviewController.ts";
import { useProjectSearch } from "./app/useProjectSearch.ts";
import { useRenameAndChapters } from "./app/useRenameAndChapters.ts";
import { useStage2 } from "./app/useStage2.ts";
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
  applyMerge,
  assetUrl,
  bookSettings,
  confirm,
  createProject,
  deleteAiKey,
  devSettings,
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
  guardClose,
  keepMine,
  mergeView,
  onWorkspaceChanged,
  onWorkspaceError,
  openProject,
  parseBuffer,
  pickNewProjectFolder,
  pickProjectFolder,
  prepareAiTask,
  readingChoices,
  recentProjects,
  reloadFile,
  revealProject,
  routeStats,
  saveFile,
  sceneInfo,
  scriptSheet,
  setAiCloudAllowed,
  setAiKey,
  setAiOverride,
  setAiVia,
  setUiZoom,
  setViewMode,
  viewModes,
} from "./core/api.ts";
import { PositionMap } from "./core/position.ts";
import type {
  AssistData,
  EditorSettings,
  GraphLevel,
  IrDiagnostic,
  MergeChoice,
  MergeView,
  OpenedProject,
  ProjectSettingsWritten,
  RecentProject,
  RouteStat,
  SceneInfo,
  SceneSummary,
  SettingsWrittenExtra,
  Summary,
  ViewMode,
  WorkspaceChanged,
} from "./core/types.ts";
import { ConflictBar } from "./editor/ConflictBar.tsx";
import {
  type Analysis,
  Editor,
  type Focus,
  type Replace,
} from "./editor/Editor.tsx";
import { LineBreakBar } from "./editor/LineBreakBar.tsx";
import { MergePanel } from "./editor/MergePanel.tsx";
import { ModeBar } from "./editor/ModeBar.tsx";
import { rememberBase } from "./editor/merge.ts";
import type { Definition } from "./editor/navigate.ts";
import { hasMixedLineBreaks, lineBreakOf } from "./editor/state.ts";
import { ExportScreen } from "./export/ExportScreen.tsx";
import { type FlowView, SceneGraph } from "./graph/SceneGraph.tsx";
import { PreferencesScreen } from "./preferences/PreferencesScreen.tsx";
import { PreviewScreen } from "./preview/PreviewScreen.tsx";
import { outlineRows, sceneDiagnostics } from "./scenes/list.ts";
import { SceneList } from "./scenes/SceneList.tsx";
import { CommandPalette } from "./shell/CommandPalette.tsx";
import { ContextPanel } from "./shell/ContextPanel.tsx";
import { KeepAlive } from "./shell/KeepAlive.tsx";
import { LeftBar, type Screen } from "./shell/LeftBar.tsx";
import {
  CONTEXT_SCREENS,
  closeDrawer,
  isNarrow,
  loadClosedPanels,
  type PanelState,
  panelMode,
  resized,
  saveClosedPanels,
  showPanel,
  togglePanel,
} from "./shell/layout.ts";
import {
  type Command,
  type FindTarget,
  IS_MAC,
  keyLabel,
  screenForKey,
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
  type DraftScreen,
  leaveProjectAsk,
  leaveSourceAsk,
  type UnsavedAsk,
  type UnsavedChoice,
} from "./shell/unsaved.ts";
import {
  loadViewPrefs,
  saveViewPrefs,
  type ViewPrefs,
} from "./shell/viewPrefs.ts";
import { Welcome } from "./shell/Welcome.tsx";
import { VariablesScreen } from "./variables/VariablesScreen.tsx";

export function App() {
  const [project, setProject] = useState<ProjectView | null>(null);
  const [screen, setScreen] = useState<Screen>("text");
  /** 一度開いた画面（ほかの画面へ移っても隠して残す。作品を開き直したら空にする。T4-13、U5）。 */
  const [visited, setVisited] = useState<ReadonlySet<Screen>>(() => new Set());
  /**
   * 画面を見せた回数。外で直しても版の数に入らないファイル（`export/*.yaml`、`assets/` に置いたファイル）は、
   * 残した画面を見せるたびに読み直す（前は開くたびに作り直していたため。T4-13）。
   */
  const [shownCount, setShownCount] = useState(0);
  useEffect(() => {
    void screen;
    setShownCount((n) => n + 1);
    // プレビューは残さない（離れたら閉じて音を止める）。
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
  /** 本文の解析が失敗したときの文（解析がうまくいったら、この文の帯だけを消す。T4-14、U13）。 */
  const parseError = useRef<string | null>(null);
  // ステータスバーの知らせは、しばらくしたら消す（T4-14、U13）。
  useEffect(() => {
    if (notice === null) return;
    const timer = setTimeout(() => setNotice(null), NOTICE_MS);
    return () => clearTimeout(timer);
  }, [notice]);
  const [recent, setRecent] = useState<RecentProject[]>([]);
  /** 右の欄の開け閉め（画面ごとに覚える）と、狭い窓で重ねて開いているか（T4-17、U06）。 */
  const [panels, setPanels] = useState<PanelState>(() => ({
    closed: loadClosedPanels(),
    drawer: false,
  }));
  /** 窓が 1280 より狭いか。 */
  const [narrow, setNarrow] = useState(() =>
    typeof window === "undefined" ? false : isNarrow(window.innerWidth),
  );
  /** 画面ごとのステータスバーの左（各画面が出す。T4-17、U05）。 */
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
  /** 今のブランチ（タイトルバー。Git でなければ null）。 */
  const [branch, setBranch] = useState<string | null>(null);
  /** 保存している本文の数と、保存できなかったわけ（ステータスバーの保存の様子。U08）。 */
  const [saving, setSaving] = useState(0);
  const [saveFailed, setSaveFailed] = useState<{
    readonly file: string;
    readonly message: string;
  } | null>(null);
  /** 補完の材料と、入力補助の設定（D047）。 */
  const [assist, setAssist] = useState<AssistData | null>(null);
  const [editorSettings, setEditorSettings] = useState<EditorSettings>({
    normalize_ellipsis: false,
    indent_narration: false,
  });
  /** カーソルのあるシーンと、その情報（文脈パネル）。 */
  const [currentScene, setCurrentScene] = useState<string | null>(null);
  const [scene, setScene] = useState<SceneInfo | null>(null);
  /** 設定DBの画面への頼み（エントリを開く、作る。D049）。 */
  const [bibleRequest, setBibleRequest] = useState<BibleRequest | null>(null);
  /** 素材の画面で選ぶ素材（パレットから。番号は増え続ける。T4-20）。 */
  const [assetRequest, setAssetRequest] = useState<{
    readonly id: string;
    readonly seq: number;
  } | null>(null);
  /** 設定ファイルが外で変わった回数（設定DBと変数の画面が読み直す）。 */
  const [settingsVersion, setSettingsVersion] = useState(0);
  /** アイデアメモが外で変わった回数（企画の画面が読み直す。T2-6）。 */
  const [ideasVersion, setIdeasVersion] = useState(0);
  /** あらすじ（`plot/*.md`）が外で変わった回数（プロット表示が読み直す。T4-36）。 */
  const [plotVersion, setPlotVersion] = useState(0);
  /**
   * 開いているマージの画面（T2-7）。`mine` は開いたときに送った自分の本文、`sent` はコアに渡した元（null なら
   * コアが知っている元）、`base` はこのマージの元（置き換えを見送ったときに、次のマージの元にする）。
   */
  const [merge, setMerge] = useState<{
    readonly file: string;
    readonly mine: string;
    readonly sent: string | null;
    readonly base: string | null;
    readonly view: MergeView;
  } | null>(null);
  /** エディタのカーソルの最後の位置（エディタの位置）。「ここから再生」に使う。 */
  const lastCursor = useRef<{ file: string; offset: number } | null>(null);
  /** 保存していない、設定ファイルのソース表示の変更（画面ごと）。閉じる前の確認に使う。 */
  const [settingsDrafts, setSettingsDrafts] = useState<ReadonlySet<string>>(
    new Set(),
  );
  /** 保存していない変更の確認のダイアログ（3択。T4-20）。答えは `resolve` で返す。 */
  const [unsavedDialog, setUnsavedDialog] = useState<{
    readonly ask: UnsavedAsk;
    readonly resolve: (choice: UnsavedChoice) => void;
  } | null>(null);
  const [unsavedSaving, setUnsavedSaving] = useState(false);
  const [unsavedError, setUnsavedError] = useState<string | null>(null);
  /** エディタに今のファイルの保存を頼む（増え続ける番号。保存の確認の「保存する」。T4-20）。 */
  const [saveRequest, setSaveRequest] = useState(0);
  /** 保存の終わりを待っているファイル（保存できたか）。待ち始めた後に始まった保存だけが答える。 */
  const saveWaiters = useRef(new Map<string, (ok: boolean) => void>());
  const [quickOpen, setQuickOpen] = useState(false);
  /** コマンドパレット（Mod-Shift-P。T2-8）。 */
  const [palette, setPalette] = useState(false);
  /** 共通とルートごとの文字数（ステータスバー。T2-8）。 */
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
  // 画面の倍率（T4-30）。起動したときは main.tsx が先に合わせる。
  useEffect(() => {
    void setUiZoom(viewPrefs.zoom).catch((e: unknown) =>
      setError(`画面の倍率を変えられません：${String(e)}`),
    );
  }, [viewPrefs.zoom]);
  /** フローの画面の粒度と、`layout.json` が外で変わった回数（D048）。 */
  const [flowLevel, setFlowLevel] = useState<GraphLevel>("scene");
  /** フローの画面の表示（グラフかプロット表示か。T4-34）。 */
  const [flowView, setFlowView] = useState<FlowView>("graph");
  /** 本文の検索と置換の欄を開く頼み（見出しの帯の検索。T4-18）。 */
  const [openSearch, setOpenSearch] = useState(0);
  /** フローで選んでいるシーン（タイトルバーの再生。T4-17）。 */
  const [flowScene, setFlowScene] = useState<string | null>(null);
  const [layoutVersion, setLayoutVersion] = useState(0);
  /** ファイルごとの表示（覚えていないファイルは執筆表示。D046）。 */
  const [modes, setModes] = useState<ReadonlyMap<string, ViewMode>>(new Map());
  /** ディスクの中身が変わった回数（エディタに渡す savedText を作り直すため）。 */
  const [savedVersion, setSavedVersion] = useState(0);
  /** プロジェクトを開いた回数。開くたびにエディタを作り直す。 */
  const [openSeq, setOpenSeq] = useState(0);

  /** 本文の今の中身（ファイルごと。保存していない編集を含む）。コアの状態と同じものを持つ。 */
  const buffers = useRef(new Map<string, string>());
  /** ディスクの中身（ファイルごと）。 */
  const saved = useRef(new Map<string, string>());
  /**
   * マージの元（ファイルごと。T2-7、D058）。知らせの途中の競合（コアが読み込み直した後に、まだ送っていなかった
   * 編集を戻した）のときだけ持つ。コアはこの元を知らないので、マージのときに渡す。
   */
  const mergeBases = useRef(new Map<string, string>());
  /** 本文の置き換えを見送ったときに、マージの元にする中身（置き換えを頼んだときの、エディタの本文の元）。 */
  const skipBases = useRef(new Map<string, string>());
  /** 解析の依頼の通し番号。古い結果を捨てるのに使う。 */
  const request = useRef(0);
  /** 置き換えの通し番号。 */
  const replaceSeq = useRef(0);
  /** 変換中か。変換中に届いたもので表示が変わるものは、変換が終わってから反映する。 */
  const composing = useRef(false);
  /** 変換が終わってから行う、表示の更新。 */
  const afterComposition = useRef<(() => void)[]>([]);
  /** AI の実行・接続テスト・要約・自律で共有する通し番号（時刻から始める）。 */
  const aiRun = useRef(Date.now());

  // 知らせの受け取りや、閉じる前の確認の中では、最新の値を読む。
  const latest = useRef({
    project,
    currentFile,
    dirty,
    conflicts,
    modes,
    currentScene,
    assist,
    settingsDrafts,
    screen,
    narrow,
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
    narrow,
  };

  /**
   * エディタの本文を置き換える。`expected` はエディタの今の本文（違えば置き換えを見送り、選ばせる）、`base` は
   * 見送ったときにマージの元にする中身（今の本文の元。省けば `expected`）。
   */
  const replaceText = useCallback(
    (
      file: string,
      text: string,
      expected: string | null,
      base: string | null = expected,
    ) => {
      replaceSeq.current += 1;
      if (base === null) skipBases.current.delete(file);
      else skipBases.current.set(file, base);
      setReplace({ file, text, expected, seq: replaceSeq.current });
    },
    [],
  );

  /** 表示を変える。変換中なら、変換が終わるまで待つ（D039）。 */
  const whenIdle = useCallback((update: () => void) => {
    if (composing.current) afterComposition.current.push(update);
    else update();
  }, []);

  /** 今のシーンの情報を読み直す（文脈パネル）。 */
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

  /**
   * 解析の結果を画面に出す。変換中なら、変換が終わるまで待つ。検証の段階1（`checks`）と一緒に届いたとき
   * （保存、外部の変更など）は、今のシーンの情報も読み直す。
   */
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

  /** 外で消されたファイルを閉じる。 */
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

  /** ファイルの表示を変え、覚える。 */
  const selectMode = useCallback(
    (file: string, mode: ViewMode) => {
      setModes((map) => new Map(map).set(file, mode));
      void setViewMode(file, mode).catch((e: unknown) =>
        whenIdle(() => setError(`表示を覚えられません：${String(e)}`)),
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

  /** 保存していない変更の確認のダイアログを出し、答えを待つ（T4-20）。 */
  const askUnsaved = useCallback(
    (ask: UnsavedAsk) =>
      new Promise<UnsavedChoice>((resolve) => {
        setUnsavedError(null);
        setUnsavedSaving(false);
        setUnsavedDialog({ ask, resolve });
      }),
    [],
  );

  /**
   * 設定DBか変数の画面から移る前に、その画面のソース表示に保存していない変更があれば、捨ててよいかを聞く。
   */
  const leaveSettings = useCallback(
    (go: () => void) => {
      const { settingsDrafts: drafts } = latest.current;
      const here = latest.current.screen;
      const draft =
        (here === "bible" && drafts.has("bible")) ||
        (here === "variables" && drafts.has("variables")) ||
        (here === "concept" && drafts.has("concept"));
      if (!draft) {
        go();
        return;
      }
      void askUnsaved(
        leaveSourceAsk(
          here as DraftScreen,
          "ソース表示に保存していない変更があります。捨てて移りますか？",
        ),
      ).then((choice) => {
        if (choice !== "discard") return;
        // 画面は隠して残すので、その画面を外して作り直し、書きかけを本当に捨てる（T4-13）。
        setVisited((v) => {
          const next = new Set(v);
          next.delete(here);
          return next;
        });
        go();
      });
    },
    [askUnsaved],
  );

  const selectScreen = useCallback(
    (next: Screen) => {
      if (next === latest.current.screen) return;
      leaveSettings(() => {
        blurActive();
        setScreen(next);
      });
    },
    [leaveSettings],
  );

  /** 設定DBの画面への頼みの番号（増え続ける。画面は残るので、処理した番号を覚えている。T4-13）。 */
  const bibleSeq = useRef(0);
  /** 設定DBの画面を開いて頼む（D049）。 */
  const requestBible = useCallback((make: (seq: number) => BibleRequest) => {
    bibleSeq.current += 1;
    setBibleRequest(make(bibleSeq.current));
    setScreen("bible");
  }, []);

  const projectRoot = project?.root ?? null;
  const aiConn = useAiConnections({
    projectRoot,
    openSeq,
    savedVersion,
    settingsVersion,
    latest,
    aiRun,
  });

  /** 未登録の話者を、設定DBの画面の「作る」の欄で登録する（D047、D049）。 */
  const onRegister = useCallback(
    (name: string) =>
      requestBible((seq) => ({ kind: "new", typeId: null, name, seq })),
    [requestBible],
  );

  /** 環境設定で project.toml を書いた後（T4-25）：外で変わったときと同じに、作品名・台詞の括弧・エディタの設定・
   * 補完の材料・解析の結果を入れる（自分で書いた変更は、監視の知らせが来ないため）。 */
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

  /** 設定DBか変数を書いた後：補完の材料と、解析の結果を入れる。 */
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
      // AI が書いた項目の印と、直した AI の項目の出自を書けなかったとき（T4-3）。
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
    setScreen,
    setCurrentFile,
    setAnalysis,
    setFocus,
    setDirty,
    setConflicts,
    setSavedVersion,
    setSettingsVersion,
    setPlotVersion,
  });

  const aiAdapters = useAiAdapters({
    hasProject: project !== null,
    projectRoot: project?.root ?? null,
    openSeq,
    aiState: aiConn.aiState,
    aiTests: aiConn.aiTests,
    aiTasks: aiConn.aiTasks,
    aiTaskConnections: aiConn.aiTaskConnections,
    aiActiveConnection: aiConn.aiActiveConnection,
    aiRunState: aiWork.aiRunState,
    aiAutoRun: aiWork.aiAutoRun,
    summarizeRun: aiWork.summarizeRun,
    aiResults: aiWork.aiResults,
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

  const previewCtrl = usePreviewController({
    project,
    screen,
    currentFile,
    currentScene,
    flowScene,
    buffers,
    lastCursor,
    latest,
    leaveSettings,
    setScreen,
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
    narrow,
    buffers,
    setPanels,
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

  /** 影響スキャンのあらすじ指摘からプロット表示の該当あらすじへ移動するための指示（T4-41）。 */
  const [plotFocusSynopsis, setPlotFocusSynopsis] = useState<{
    readonly file: string | null;
    readonly route: string | null;
    readonly seq: number;
  } | null>(null);
  const plotFocusSeq = useRef(0);

  const load = useCallback(
    (opened: OpenedProject) => {
      setPlotFocusSynopsis(null);
      buffers.current = new Map(opened.files.map((f) => [f.path, f.text]));
      saved.current = new Map(opened.files.map((f) => [f.path, f.text]));
      const files = opened.files.map((f) => f.path);
      const first = files[0] ?? null;
      request.current += 1;
      afterComposition.current = [];
      setOpenSeq((n) => n + 1);
      setFocus(null);
      setReplace(null);
      setDirty(new Set());
      setSaveFailed(null);
      setConflicts(new Map());
      setMerge(null);
      mergeBases.current.clear();
      skipBases.current.clear();
      rename.setRenaming(null);
      setPalette(false);
      setStats([]);
      setProject({
        root: opened.root,
        title: opened.title,
        brackets: opened.brackets,
        summary: opened.summary,
        checks: opened.checks,
        files,
      });
      setCurrentFile(first);
      setAnalysis(
        first === null
          ? null
          : analysisFor(
              opened.summary,
              first,
              buffers.current.get(first) ?? "",
            ),
      );
      setScreen("text");
      setVisited(new Set());
      setError(null);
      setNotice(`${opened.title} を開きました`);
      setAssist(opened.assist);
      setEditorSettings(opened.editor);
      setCurrentScene(null);
      setScene(null);
      setBibleRequest(null);
      setAssetRequest(null);
      search.resetSearch();
      setSettingsDrafts(new Set());
      previewCtrl.resetPreview();
      setModes(new Map());
      void viewModes()
        .then((m) => setModes(new Map(Object.entries(m))))
        .catch(() => {});
      void recentProjects().then(setRecent);
    },
    [previewCtrl.resetPreview, rename.setRenaming, search.resetSearch],
  );

  /**
   * 作品を閉じる・切り替える・アプリを終える前に、保存していない変更があれば聞く（保存しない・キャンセル・
   * 保存する）。「保存する」は本文を保存し終えてから答える（`chooseUnsaved`）。続けてよければ true。
   */
  const confirmDiscard = useCallback(async () => {
    const { dirty: files, settingsDrafts: drafts } = latest.current;
    if (files.size === 0 && drafts.size === 0) return true;
    const choice = await askUnsaved(
      leaveProjectAsk(files, drafts as ReadonlySet<DraftScreen>),
    );
    return choice !== "cancel";
  }, [askUnsaved]);

  const open = useCallback(
    async (path: string) => {
      if (!(await confirmDiscard())) return;
      try {
        load(await openProject(path));
      } catch (e) {
        setError(String(e));
      }
    },
    [confirmDiscard, load],
  );

  const openPicker = useCallback(async () => {
    const path = await pickProjectFolder();
    if (path !== null) await open(path);
  }, [open]);

  const create = useCallback(async () => {
    if (!(await confirmDiscard())) return;
    const path = await pickNewProjectFolder();
    if (path === null) return;
    try {
      load(await createProject(path));
    } catch (e) {
      setError(String(e));
    }
  }, [confirmDiscard, load]);

  // 起動時：最近開いたものを読み、開発用の作品フォルダがあれば開く（IMEテストと、受け渡しの時間を測るため）。
  useEffect(() => {
    void recentProjects().then(setRecent);
    devSettings()
      .then(async (dev) => {
        if (dev.project === null) return;
        const opened = await openProject(dev.project);
        load(opened);
        if (dev.measure_ipc) await measureIpc(opened);
      })
      .catch((e: unknown) => setError(`コアに接続できません：${String(e)}`));
  }, [load]);

  // 閉じる前に、保存していない変更があれば聞く。
  useEffect(() => {
    const unlisten = guardClose(confirmDiscard);
    return () => {
      void unlisten.then((f) => f());
    };
  }, [confirmDiscard]);

  // 外部の変更の知らせ。
  useEffect(() => {
    // 変換中は取り込まず（表示を変えず）、変換が終わってから取り込む。取り込むときの「まだ送っていない
    // 編集があるか」は、そのときのエディタで決める。
    const onChanged = (event: WorkspaceChanged) => {
      const prevCurrent = latest.current.currentFile;
      const next = applyWorkspaceChanges(
        {
          files: latest.current.project?.files ?? [],
          currentFile: prevCurrent,
          dirty: latest.current.dirty,
          conflicts: latest.current.conflicts,
        },
        event,
        {
          buffers: buffers.current,
          saved: saved.current,
          mergeBases: mergeBases.current,
        },
      );
      for (const r of next.reparse) {
        void parseBuffer(r.file, r.text).catch(() => {});
      }
      for (const r of next.replacements) {
        replaceText(r.file, r.text, r.before);
      }
      if (next.settingsChanged) setSettingsVersion((n) => n + 1);
      if (next.ideasChanged) setIdeasVersion((n) => n + 1);
      if (next.plotChanged) setPlotVersion((n) => n + 1);
      if (next.proposalsChanged) aiWork.bumpProposalsVersion();
      if (next.layoutChanged) setLayoutVersion((n) => n + 1);
      // 変換中に複数イベントが積まれて同期的に連続実行されても直前の遷移が見えるよう、ref を先に更新する。
      latest.current.conflicts = next.conflicts;
      latest.current.dirty = next.dirty;
      latest.current.currentFile = next.currentFile;
      if (latest.current.project !== null) {
        latest.current.project = {
          ...latest.current.project,
          title: event.title,
          brackets: event.brackets,
          files: next.files,
        };
      }
      setConflicts(next.conflicts);
      // 開いているマージの画面のファイルが変わったら、見せたマージは古いので閉じる。
      setMerge((m) =>
        m !== null &&
        event.changes.some((c) => "file" in c && c.file === m.file)
          ? null
          : m,
      );
      if (next.closed.size > 0) setDirty(next.dirty);
      if (next.currentFile !== prevCurrent) setCurrentFile(next.currentFile);
      setSavedVersion((n) => n + 1);
      setProject((p) =>
        p === null
          ? null
          : {
              ...p,
              title: event.title,
              brackets: event.brackets,
              files: next.files,
            },
      );
      setAssist(event.assist);
      setEditorSettings(event.editor);
      showSummary(event.summary, event.checks);
      if (next.changed.length > 0)
        setNotice(`外部の変更を取り込みました：${next.changed.join("、")}`);
      if (next.unreadable.length > 0)
        setError(
          `${next.unreadable.join("、")} をUTF-8で読めないので、外部の変更を取り込んでいません`,
        );
    };
    const unlistenChanged = onWorkspaceChanged((event) =>
      whenIdle(() => onChanged(event)),
    );
    const unlistenError = onWorkspaceError((message) =>
      whenIdle(() => setError(message)),
    );
    return () => {
      void unlistenChanged.then((f) => f());
      void unlistenError.then((f) => f());
    };
  }, [aiWork.bumpProposalsVersion, replaceText, showSummary, whenIdle]);

  const onIdle = useCallback(
    async (file: string, text: string) => {
      // 閉じたファイルの、まだ送っていなかった編集は捨てる。
      if (!buffers.current.has(file)) return;
      buffers.current.set(file, text);
      // 外で消されたのに残っているファイル（選ぶまで、コアは閉じている）は、選んだときに送る。
      if (latest.current.conflicts.get(file)?.deleted === true) return;
      const seq = ++request.current;
      const sceneId = latest.current.currentScene;
      try {
        const result = await parseBuffer(file, text, sceneId);
        if (seq !== request.current) return;
        showSummary(result.summary);
        whenIdle(() => {
          if (seq !== request.current) return;
          if (result.scene !== null && result.scene.scene === sceneId) {
            setScene(result.scene);
          }
          // 消すのは解析の失敗の帯だけ（ほかの誤りは、人が閉じるか、次の誤りで替わるまで残す）。
          const failed = parseError.current;
          parseError.current = null;
          if (failed !== null) setError((e) => (e === failed ? null : e));
        });
      } catch (e) {
        if (seq !== request.current) return;
        whenIdle(() => {
          if (seq !== request.current) return;
          parseError.current = String(e);
          setError(String(e));
        });
      }
    },
    [showSummary, whenIdle],
  );

  const onComposingChange = useCallback((value: boolean) => {
    composing.current = value;
    if (value) return;
    const waiting = afterComposition.current;
    afterComposition.current = [];
    for (const update of waiting) update();
  }, []);

  const onDirty = useCallback((file: string, value: boolean) => {
    if (!buffers.current.has(file)) return;
    setDirty((set) => {
      if (set.has(file) === value) return set;
      const next = new Set(set);
      if (value) next.add(file);
      else next.delete(file);
      return next;
    });
  }, []);

  /** 「自分の変更を残す」。ディスクの中身（外の中身）を覚え直す。 */
  const keep = useCallback(
    async (
      file: string,
      text: string,
      base: string | null = mergeBases.current.get(file) ?? null,
    ) => {
      // 知らせの途中の競合で覚えた元は、人が直し始めた元としてコアにも渡す（出自の記録。T3-4）。
      const kept = await keepMine(file, text, base);
      if (kept.disk === null) saved.current.delete(file);
      else saved.current.set(file, kept.disk);
      setConflicts((map) => withoutConflict(map, file));
      setSavedVersion((n) => n + 1);
      showSummary(kept.summary, kept.checks);
    },
    [showSummary],
  );

  /** 保存する（エディタが1つずつ呼ぶ）。書いた本文（付いた行IDを含む）を返す。 */
  const onSave = useCallback(
    async (file: string, text: string): Promise<string | null> => {
      buffers.current.set(file, text);
      setSaving((n) => n + 1);
      // 保存の確認の「保存する」が待っているなら、この保存が答える（待つ前から走っていた ⌘S の保存は答えない。
      // その後にエディタが続けて保存する分が答える）。
      const waiter = saveWaiters.current.get(file);
      let ok = false;
      try {
        // 外部の変更とぶつかっていたら、保存は「自分の変更を残す」ことにする。
        if (latest.current.conflicts.has(file)) await keep(file, text);
        const result = await saveFile(
          file,
          text,
          saved.current.get(file) ?? null,
        );
        if (result.kind === "conflict") {
          // まだ取り込んでいない外部の変更があったので、書かなかった。選ばせる。
          setConflicts((map) =>
            new Map(map).set(file, { deleted: result.deleted }),
          );
          whenIdle(() =>
            setNotice(
              `${file} は外部で${result.deleted ? "削除" : "変更"}されていたので、保存していません`,
            ),
          );
          return null;
        }
        saved.current.set(file, result.text);
        mergeBases.current.delete(file);
        setSaveFailed((f) => (f?.file === file ? null : f));
        // 保存を待つ間に編集を送っていなければ、書いた本文が今の本文。送っていれば、エディタが行IDを入れて送り直す。
        if (buffers.current.get(file) === text)
          buffers.current.set(file, result.text);
        setSavedVersion((n) => n + 1);
        showSummary(result.summary, result.checks);
        whenIdle(() => {
          setNotice(
            result.assigned > 0
              ? `${file} を保存しました（行IDを ${result.assigned} 行に付けました）`
              : `${file} を保存しました`,
          );
          setError(
            result.provenance_problem === null
              ? null
              : `出自の記録（ai/provenance.jsonl）を書けませんでした：${result.provenance_problem}`,
          );
        });
        ok = true;
        return result.text;
      } catch (e) {
        setSaveFailed({
          file,
          message: `${file} を保存できません：${String(e)}`,
        });
        whenIdle(() => setError(String(e)));
        return null;
      } finally {
        setSaving((n) => n - 1);
        if (waiter !== undefined && saveWaiters.current.get(file) === waiter) {
          saveWaiters.current.delete(file);
          waiter(ok);
        }
      }
    },
    [keep, showSummary, whenIdle],
  );

  /**
   * 保存していない本文をすべて保存する（保存の確認の「保存する」。T4-20）。エディタで開いている章はエディタに
   * 保存を頼み（付いた行IDをエディタの本文に入れるため）、ほかの章はそのまま保存する。保存できなければわけを返す。
   */
  const saveAllStory = useCallback(async (): Promise<string | null> => {
    for (const file of [...latest.current.dirty].sort()) {
      const ok =
        file === latest.current.currentFile
          ? await new Promise<boolean>((resolve) => {
              saveWaiters.current.set(file, resolve);
              setSaveRequest((n) => n + 1);
              // エディタが保存を始めなければ（エディタが無いなど）、いつまでも待たない。
              setTimeout(() => {
                if (saveWaiters.current.get(file) !== resolve) return;
                saveWaiters.current.delete(file);
                resolve(false);
              }, SAVE_WAIT_MS);
            })
          : (await onSave(file, buffers.current.get(file) ?? "")) !== null;
      if (!ok)
        return `${file} を保存できませんでした。キャンセルして、本文の画面で確かめてください。`;
    }
    return null;
  }, [onSave]);

  /** 保存の確認で選んだ。「保存する」は保存し終えてから答える（保存できなければダイアログに残す）。 */
  const chooseUnsaved = useCallback(
    (choice: UnsavedChoice) => {
      const open = unsavedDialog;
      if (open === null) return;
      if (choice !== "save") {
        setUnsavedDialog(null);
        open.resolve(choice);
        return;
      }
      setUnsavedSaving(true);
      setUnsavedError(null);
      void saveAllStory().then((problem) => {
        setUnsavedSaving(false);
        if (problem !== null) {
          setUnsavedError(problem);
          return;
        }
        setUnsavedDialog(null);
        open.resolve("save");
      });
    },
    [unsavedDialog, saveAllStory],
  );

  /** 読み込み直しの知らせの後、置き換える前に編集していた。コアに自分の編集を戻し、選ばせる。 */
  const onReplaceSkipped = useCallback((file: string, text: string) => {
    const base = skipBases.current.get(file);
    rememberBase(mergeBases.current, file, base);
    buffers.current.set(file, text);
    void parseBuffer(file, text).catch(() => {});
    setConflicts((map) => new Map(map).set(file, { deleted: false }));
  }, []);

  /** マージの画面を開く。まだ送っていない編集を先にコアへ送り、それを自分の変更にする。 */
  const startMerge = useCallback(async (file: string) => {
    try {
      const mine = buffers.current.get(file) ?? "";
      await parseBuffer(file, mine);
      const sent = mergeBases.current.get(file) ?? null;
      const view = await mergeView(file, sent);
      setMerge({
        file,
        mine,
        sent,
        base: sent ?? saved.current.get(file) ?? null,
        view,
      });
    } catch (e) {
      setError(String(e));
    }
  }, []);

  /** マージを当てる：結果を保存していない変更として開き、ディスクの中身を外の中身にする。 */
  const finishMerge = useCallback(
    async (choices: readonly MergeChoice[]) => {
      if (merge === null) return;
      const { file, mine, sent, base, view } = merge;
      try {
        const result = await applyMerge(file, sent, choices, view.token);
        mergeBases.current.delete(file);
        buffers.current.set(file, result.text);
        if (result.disk === null) saved.current.delete(file);
        else saved.current.set(file, result.disk);
        // 画面を開いた後に打った編集があれば、置き換えずに、もう一度選ばせる（onReplaceSkipped）。そのときは
        // このマージの元から、もう一度マージできる。
        if (latest.current.currentFile === file)
          replaceText(file, result.text, mine, base);
        setConflicts((map) => withoutConflict(map, file));
        setSavedVersion((n) => n + 1);
        showSummary(result.summary, result.checks);
        setMerge(null);
        whenIdle(() =>
          setNotice(`${file} をマージしました。保存すると書きます`),
        );
      } catch (e) {
        // 開いた後に本文か外の中身が変わった（コアが断った）。閉じて、開き直させる。
        setMerge(null);
        setError(String(e));
      }
    },
    [merge, replaceText, showSummary, whenIdle],
  );

  const resolveConflict = useCallback(
    async (file: string, reload: boolean) => {
      setMerge((m) => (m?.file === file ? null : m));
      // 元は消す前に読んでおく（「自分の変更を残す」でコアに渡す。T3-4）。
      const base = mergeBases.current.get(file) ?? null;
      mergeBases.current.delete(file);
      try {
        if (reload) {
          const result = await reloadFile(file);
          if (result.text === null) {
            closeFile(file);
          } else {
            buffers.current.set(file, result.text);
            saved.current.set(file, result.text);
            if (latest.current.currentFile === file)
              replaceText(file, result.text, null);
            setConflicts((map) => withoutConflict(map, file));
          }
          setSavedVersion((n) => n + 1);
          showSummary(result.summary, result.checks);
        } else {
          await keep(file, buffers.current.get(file) ?? "", base);
        }
      } catch (e) {
        setError(String(e));
      }
    },
    [closeFile, keep, replaceText, showSummary],
  );

  /** カーソルが止まった：そのシーンを今のシーンにし、情報を読み直す。 */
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

  /** 企画の画面から設定DBのエントリを開く。 */
  const openEntry = useCallback(
    (path: string) =>
      leaveSettings(() =>
        requestBible((seq) => ({ kind: "entry", path, seq })),
      ),
    [leaveSettings, requestBible],
  );

  /**
   * コアが本文のファイルを書いた（アイデアメモの昇格で、章にスタブのシーンを足した。T2-6）。外部の変更を
   * 読み込み直したときと同じく、エディタの中身を差し替える。まだ送っていない編集があれば（ふつうは選べない）、
   * コアに自分の編集を戻し、読み込み直すか残すかを選ばせる。
   */
  const onStoryWritten = useCallback(
    (file: string, text: string) => {
      const before = saved.current.get(file);
      saved.current.set(file, text);
      if (latest.current.dirty.has(file)) {
        rememberBase(mergeBases.current, file, before);
        setConflicts((m) => new Map(m).set(file, { deleted: false }));
        const mine = buffers.current.get(file);
        if (mine !== undefined) void parseBuffer(file, mine).catch(() => {});
      } else {
        buffers.current.set(file, text);
        if (file === latest.current.currentFile && before !== undefined)
          replaceText(file, text, before);
      }
      setSavedVersion((n) => n + 1);
    },
    [replaceText],
  );

  /**
   * 本文の画面で、あるファイルのある位置へ移る。`stay` なら画面は移らず、本文の画面の開くファイルとカーソルだけを
   * 合わせる（フローの画面で選んだシーン。T4-34）。
   */
  const goTo = useCallback(
    (file: string, byteOffset: number | null, stay = false) => {
      const text = buffers.current.get(file);
      if (text === undefined || project === null) return;
      if (!stay) setScreen("text");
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
    (file: string, offset: number) => leaveSettings(() => goTo(file, offset)),
    [leaveSettings, goTo],
  );

  const selectScene = useCallback(
    (scene: SceneSummary) => goTo(scene.file, scene.span[0]),
    [goTo],
  );

  /**
   * フローの画面（グラフ・プロット表示）で選んだシーン：タイトルバーの再生に使い、本文の画面の開くファイルと
   * カーソルもそのシーンの見出しに合わせる（画面は移らない。カーソルがもうそのシーンにあれば動かさない。T4-34、R233）。
   */
  const goToRef = useRef(goTo);
  goToRef.current = goTo;
  // 同一性を変えない（フローの画面が、選んだときだけ呼ぶ。本文が変わるたびに作り直さない）。
  const selectFlowScene = useCallback((id: string | null) => {
    setFlowScene(id);
    const { project: p, screen: now, currentScene: here } = latest.current;
    if (id === null || p === null || now !== "flow" || id === here) return;
    const scene = p.summary.scenes.find((s) => s.id === id);
    if (scene !== undefined) goToRef.current(scene.file, scene.span[0], true);
  }, []);
  // 本文の画面でカーソルのシーンが変わったら、フローの画面でもそのシーンを選ぶ（T4-34、R233）。
  useEffect(() => {
    if (screen === "text" && currentScene !== null) setFlowScene(currentScene);
  }, [screen, currentScene]);

  /** 定義へ移る：シーンIDはそのシーンへ、話者名は設定DBの画面のそのキャラクターへ（D047、D049）。 */
  const onDefinition = useCallback(
    (definition: Definition) => {
      if (definition.kind === "scene") {
        const target = project?.summary.scenes.find(
          (s) => s.id === definition.id,
        );
        if (target === undefined)
          setNotice(`シーン ${definition.id} はありません`);
        else selectScene(target);
        return;
      }
      const name = definition.name;
      const character = latest.current.assist?.characters.find(
        (c) => c.id === name || c.name === name || c.aliases.includes(name),
      );
      if (character === undefined) {
        setNotice(`${name} は設定DBに登録されていません`);
        return;
      }
      requestBible((seq) => ({ kind: "character", id: character.id, seq }));
    },
    [project, selectScene, requestBible],
  );

  /** パレット（⌘K）で選んだものを開く（T4-20）。画面を移るものは、ソース表示の書きかけを聞いてから。 */
  const openFound = useCallback(
    (target: FindTarget) => {
      switch (target.kind) {
        case "command":
          target.command.run();
          return;
        case "scene":
          leaveSettings(() => selectScene(target.scene));
          return;
        case "entry":
          leaveSettings(() =>
            requestBible((seq) => ({ kind: "entry", path: target.path, seq })),
          );
          return;
        case "asset":
          leaveSettings(() => {
            setAssetRequest((r) => ({ id: target.id, seq: (r?.seq ?? 0) + 1 }));
            setScreen("assets");
          });
          return;
      }
    },
    [leaveSettings, selectScene, requestBible],
  );

  /** 本文の今の中身（検証の画面の行の番号と該当の行）。 */
  const textOfBuffer = useCallback(
    (file: string) => buffers.current.get(file),
    [],
  );

  /**
   * 検証の画面の行き先：本文ならその行へ、設定DBのエントリ・変数・素材・企画書とメモならその画面へ（検証の画面には
   * 書きかけが無いので、`leaveSettings` を通さない）。
   */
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

  // クイックオープン（Mod-P）、コマンドパレット（Mod-Shift-P と Mod-K）、集中モード（Mod-Shift-F）、右の欄の
  // 開け閉め（Alt-Mod-B）、作品を開く・新しく作る（Mod-O・Mod-N。作品を開く前も）。エディタの外にフォーカスが
  // あるときも効く。変換中は動かさない。
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (event.isComposing || event.keyCode === 229) return;
      if (!(event.metaKey || event.ctrlKey)) return;
      const key = event.key.toLowerCase();
      // 新しく足したキーは、macOS では ⌘ だけで受ける（Ctrl+K・Ctrl+O・Ctrl+N は入力欄の OS のキー）。
      const mod = IS_MAC ? event.metaKey : event.ctrlKey;
      if (
        mod &&
        !event.shiftKey &&
        !event.altKey &&
        (key === "o" || key === "n")
      ) {
        event.preventDefault();
        if (key === "o") void openPicker();
        else void create();
        return;
      }
      if (latest.current.project === null) return;
      // Option を押すと key が別の文字になるので、キーの場所で見る。
      if (mod && event.altKey && !event.shiftKey && event.code === "KeyB") {
        event.preventDefault();
        setPanels((p) =>
          togglePanel(p, latest.current.screen, latest.current.narrow),
        );
      } else if (mod && key === "k" && !event.shiftKey && !event.altKey) {
        event.preventDefault();
        setPalette(true);
      } else if (key === "p" && event.shiftKey) {
        event.preventDefault();
        setPalette(true);
      } else if (key === "p") {
        event.preventDefault();
        setQuickOpen(true);
      } else if (key === "f" && event.shiftKey) {
        event.preventDefault();
        updateViewPrefs((p) => ({ ...p, focus: !p.focus }));
      } else if (!event.shiftKey && !event.altKey) {
        // ⌘1〜⌘9（左端のバーの順）と ⌘,（環境設定）で画面を移る（T4-14、U10）。
        const target = screenForKey(event.key);
        if (target !== null) {
          event.preventDefault();
          selectScreen(target);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [updateViewPrefs, selectScreen, openPicker, create]);

  // 窓の幅：1280 を境に、右の欄を並べるか重ねるかを変える（T4-17、U06）。
  useEffect(() => {
    const onResize = () => {
      const next = isNarrow(window.innerWidth);
      const was = latest.current.narrow;
      if (next === was) return;
      latest.current.narrow = next;
      setNarrow(next);
      setPanels((p) => resized(p, latest.current.screen, was, next));
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  // 右の欄の開け閉めを覚える（広い窓で閉じた画面だけ）。
  const closedPanels = panels.closed;
  useEffect(() => saveClosedPanels(closedPanels), [closedPanels]);
  // 重ねた右の欄は、画面を移ったら閉じる。
  useEffect(() => {
    void screen;
    setPanels(closeDrawer);
  }, [screen]);
  // 重ねた右の欄は、Esc と外を押したときに閉じる（右の欄の開け閉めのボタンは自分で閉じる）。
  const drawerOpen = panels.drawer;
  useEffect(() => {
    if (!drawerOpen) return;
    const onDown = (event: MouseEvent) => {
      if (!(event.target instanceof Element)) return;
      if (event.target.closest(".ctx-column, .tb-panel-toggle") !== null)
        return;
      setPanels(closeDrawer);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (event.isComposing || event.keyCode === 229) return;
      setPanels(closeDrawer);
    };
    // フローの図などが押した知らせを止めるので、捕捉の段階で受ける。
    document.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [drawerOpen]);

  // 今のブランチ（タイトルバー）：作品を開いたときと、窓に戻ってきたときに読む。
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
  // savedVersion が変わるたびに、エディタへ渡すディスクの中身を読み直す。
  void savedVersion;
  const savedText =
    currentFile === null ? "" : (saved.current.get(currentFile) ?? "");
  const mode: ViewMode =
    currentFile === null ? "writing" : (modes.get(currentFile) ?? "writing");
  const titles = useMemo(
    () =>
      new Map(
        (project?.summary.scenes ?? []).map((scene) => [scene.id, scene.title]),
      ),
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
        selectScreen,
        updateViewPrefs,
        setQuickOpen,
        sendPreview: previewCtrl.sendPreview,
        playAtCursor: previewCtrl.playAtCursor,
        onRename: rename.onRename,
        toggleMode,
        onDeleteChapter: rename.onDeleteChapter,
      }),
    [
      viewPrefs,
      currentFile,
      selectScreen,
      updateViewPrefs,
      previewCtrl.sendPreview,
      previewCtrl.playAtCursor,
      rename.onRename,
      toggleMode,
      rename.onDeleteChapter,
    ],
  );

  /** 集中モードで左端のバーを隠すのは、本文の画面だけ（ほかの画面では移れなくなるため。T4-13、U16）。 */
  const focusing = viewPrefs.focus && screen === "text";
  const mixedLineBreak = useMemo(
    () => (hasMixedLineBreaks(savedText) ? lineBreakOf(savedText) : null),
    [savedText],
  );

  /** 右の欄の出し方（今の画面）。集中モードの本文には右の欄が無い。 */
  const focusText = screen === "text" && viewPrefs.focus;
  const panel = focusText ? "hidden" : panelMode(screen, narrow, panels);
  const panelAvailable =
    project !== null && CONTEXT_SCREENS.has(screen) && !focusText;
  /** ステータスバーの左（U05）。本文・検証・AI実行・環境設定は App が作り、ほかは画面が出す。 */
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

  return (
    <StatusContext.Provider value={publishStatus}>
      <AskUnsavedContext.Provider value={askUnsaved}>
        <div className={narrow ? "app is-narrow" : "app"} data-panel={panel}>
          <TitleBar
            title={project?.title ?? null}
            branch={branch}
            recent={recent}
            onOpen={() => void openPicker()}
            onCreate={() => void create()}
            onOpenRecent={(path) => void open(path)}
            onReveal={() => {
              revealProject().catch((e: unknown) => setError(String(e)));
            }}
            onProjectSettings={() => selectScreen("preferences")}
            onSearch={() => setPalette(true)}
            ai={aiAdapters.ai}
            onOpenAi={() => selectScreen("ai")}
            onPreferences={() => selectScreen("preferences")}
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
              shown: panel !== "hidden",
              available: panelAvailable,
              onToggle: () => setPanels((p) => togglePanel(p, screen, narrow)),
            }}
          />
          {error !== null && (
            <div className="error app-error" role="alert">
              <p>{error}</p>
              <button
                type="button"
                className="error-close"
                aria-label="誤りの知らせを閉じる"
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
                onClick={() => updateViewPrefs((p) => ({ ...p, focus: false }))}
              >
                集中モードを終える（{keyLabel("Mod-Shift-F", IS_MAC)}）
              </button>
            )}
            {project !== null && !focusing && (
              <LeftBar
                // プレビューは本文から開くので、本文を選んだ形にする（T4-13、U16）。
                screen={screen === "preview" ? "text" : screen}
                counts={counts}
                aiRunning={aiAdapters.aiActive > 0}
                onSelect={selectScreen}
              />
            )}
            <main className="workspace">
              {project === null ? (
                <Welcome
                  recent={recent}
                  onOpen={() => void openPicker()}
                  onCreate={() => void create()}
                  onOpenRecent={(path) => void open(path)}
                />
              ) : (
                <>
                  <section
                    className="screen text-screen"
                    hidden={screen !== "text"}
                    aria-label="本文"
                  >
                    {!viewPrefs.focus && (
                      <SceneList
                        files={project.files}
                        scenes={project.summary.scenes}
                        chapters={project.summary.chapters}
                        currentFile={currentFile}
                        currentScene={currentScene}
                        outline={
                          scene === null ||
                          scene.scene !== currentScene ||
                          currentFile === null
                            ? []
                            : outlineRows(
                                scene.outline,
                                buffers.current.get(currentFile) ?? "",
                              )
                        }
                        dirty={dirty}
                        onSelectScene={selectScene}
                        onSelectFile={(file) => goTo(file, null)}
                        onGoTo={(file, offset) => goTo(file, offset)}
                        onAddChapter={rename.onAddChapter}
                        onRenameChapter={rename.onRenameChapter}
                        onDeleteChapter={(file) =>
                          void rename.onDeleteChapter(file)
                        }
                      />
                    )}
                    <section
                      className={
                        viewPrefs.gothic
                          ? "editor-pane font-gothic"
                          : "editor-pane"
                      }
                      aria-label="エディタ"
                    >
                      {currentFile !== null && (
                        <ModeBar
                          file={currentFile}
                          scene={
                            currentSceneSummary === undefined ||
                            currentSceneSummary.file !== currentFile
                              ? null
                              : {
                                  id: currentSceneSummary.id,
                                  title: currentSceneSummary.title,
                                }
                          }
                          mode={mode}
                          onSelect={(m) => selectMode(currentFile, m)}
                          onSearch={() => setOpenSearch((n) => n + 1)}
                          view={{
                            focus: viewPrefs.focus,
                            typewriter: viewPrefs.typewriter,
                            gothic: viewPrefs.gothic,
                            onFocus: () =>
                              updateViewPrefs((p) => ({
                                ...p,
                                focus: !p.focus,
                              })),
                            onTypewriter: () =>
                              updateViewPrefs((p) => ({
                                ...p,
                                typewriter: !p.typewriter,
                              })),
                            onGothic: () =>
                              updateViewPrefs((p) => ({
                                ...p,
                                gothic: !p.gothic,
                              })),
                          }}
                        />
                      )}
                      {currentFile !== null && conflict !== undefined && (
                        <ConflictBar
                          file={currentFile}
                          deleted={conflict.deleted}
                          onReload={() =>
                            void resolveConflict(currentFile, true)
                          }
                          onKeep={() =>
                            void resolveConflict(currentFile, false)
                          }
                          onMerge={() => void startMerge(currentFile)}
                        />
                      )}
                      {merge !== null && merge.file === currentFile && (
                        <MergePanel
                          key={merge.view.token}
                          file={merge.file}
                          view={merge.view}
                          onApply={finishMerge}
                          onCancel={() => setMerge(null)}
                        />
                      )}
                      {currentFile !== null && mixedLineBreak !== null && (
                        <LineBreakBar lineBreak={mixedLineBreak} />
                      )}
                      {currentFile !== null ? (
                        <Editor
                          key={openSeq}
                          saveRequest={saveRequest}
                          file={currentFile}
                          text={buffers.current.get(currentFile) ?? ""}
                          savedText={savedText}
                          brackets={project.brackets}
                          viewMode={mode}
                          titles={titles}
                          analysis={analysis}
                          focus={focus}
                          replace={replace}
                          onIdle={onIdle}
                          onComposingChange={onComposingChange}
                          onDirty={onDirty}
                          onSave={onSave}
                          onReplaceSkipped={onReplaceSkipped}
                          onToggleView={toggleMode}
                          assist={assist}
                          editorSettings={editorSettings}
                          onCursor={onCursor}
                          onDefinition={onDefinition}
                          onQuickOpen={() => setQuickOpen(true)}
                          onPlayHere={previewCtrl.playHere}
                          onRename={(file, offset, text) =>
                            void rename.onRename(file, offset, text)
                          }
                          typewriter={viewPrefs.typewriter}
                          aiLines={aiConn.aiLineMap}
                          aiFindings={aiWork.findingMap}
                          previewLine={previewCtrl.previewMarker}
                          openSearch={openSearch}
                          find={search.editorFind}
                        />
                      ) : (
                        <p className="placeholder">
                          章がありません。左の「＋ 章」で足してください。
                        </p>
                      )}
                    </section>
                    {!viewPrefs.focus && (
                      <ContextPanel
                        found={search.found}
                        onOpenFound={(m) => goTo(m.file, m.start)}
                        onCloseFound={() => search.setFindAllSpec(null)}
                        scene={scene}
                        // シーンにいれば、そのシーンの問題だけ（無ければファイルの問題。U13）。
                        diagnostics={sceneDiagnostics(
                          allDiagnostics,
                          project.summary.scenes,
                          currentFile,
                          scene === null ? null : currentScene,
                        )}
                        files={project.files}
                        textOf={(file) => buffers.current.get(file)}
                        scenes={project.summary.scenes}
                        onSelectDiagnostic={(d) => goTo(d.file, d.span[0])}
                        onRegister={onRegister}
                        onOpenCharacter={(id) =>
                          requestBible((seq) => ({
                            kind: "character",
                            id,
                            seq,
                          }))
                        }
                        findings={findingsForScene(
                          aiWork.aiFindings,
                          currentScene,
                        )}
                        onGoToFinding={aiWork.goToFinding}
                        onDismissFinding={aiWork.dismissFinding}
                      />
                    )}
                  </section>
                  {(screen === "flow" || visited.has("flow")) && (
                    <section
                      className="screen flow-screen"
                      aria-label="フロー"
                      hidden={screen !== "flow"}
                    >
                      <KeepAlive active={screen === "flow"}>
                        <SceneGraph
                          summary={project.summary}
                          checks={project.checks}
                          level={flowLevel}
                          onLevel={setFlowLevel}
                          view={flowView}
                          onView={setFlowView}
                          selectedScene={flowScene}
                          layoutVersion={layoutVersion}
                          onSelectScene={selectFlowScene}
                          onOpenConcept={() => selectScreen("concept")}
                          onIdeasWritten={() => setIdeasVersion((v) => v + 1)}
                          ideasVersion={ideasVersion}
                          plotVersion={plotVersion}
                          shown={shownCount}
                          plotAi={aiAdapters.plotAi}
                          focusSynopsis={plotFocusSynopsis}
                          onOpen={selectScene}
                          chapters={project.files}
                          dirtyChapters={dirty}
                          onStoryWritten={(result) => {
                            onStoryWritten(result.file, result.text);
                            showSummary(result.summary, result.checks);
                          }}
                          ai={{
                            runner: aiAdapters.runnerOf(aiAdapters.branchTask),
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
                          onWritten={onSettingsWritten}
                          onStoryWritten={onStoryWritten}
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
                              aiWork.setIdeaHidden((h) => new Set(h).add(key)),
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
                                    selectScreen("ai");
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
                                        aiAdapters.conceptDraftResult.written ??
                                        "",
                                      ok: aiAdapters.conceptDraftResult.wroteOk,
                                      fields:
                                        aiAdapters.conceptDraftResult
                                          .fields[0] ?? null,
                                    }
                                  : aiAdapters.conceptDraftResult?.kind ===
                                      "failed"
                                    ? {
                                        run: aiAdapters.conceptDraftResult.run,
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
                          scenes={project.summary.scenes}
                          diagnostics={allDiagnostics}
                          settingsVersion={settingsVersion}
                          request={bibleRequest}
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
                            onDismiss: aiWork.hideResult,
                          }}
                          characterDev={aiAdapters.characterDevAi}
                          onOpenPlot={(target) => {
                            leaveSettings(() => {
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
                          onIdeasWritten={() => setIdeasVersion((v) => v + 1)}
                          aiFields={aiConn.aiFieldMap}
                          onWritten={onSettingsWritten}
                          onOpenLocation={openFromSettings}
                          onUnsaved={onBibleDraft}
                          onRequestHandled={onBibleRequestHandled}
                          onRenameEntry={(typeId, id, name) =>
                            rename.setRenaming({
                              target: { kind: "entry_id", type_id: typeId, id },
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
                          textOf={(file) => buffers.current.get(file)}
                          onOpenCharacter={(id) =>
                            requestBible((seq) => ({
                              kind: "character",
                              id,
                              seq,
                            }))
                          }
                          stage2={stage2Ctrl.variablesStage2}
                          onOpenCheck={() => selectScreen("check")}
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
                          unsaved={dirty.size}
                          load={scriptSheet}
                          write={exportScript}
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
                            setPanels((p) => showPanel(p, "export", narrow))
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
                          textVersion={savedVersion}
                          onAdopt={aiWork.adopt}
                          onGoToProposal={aiWork.goToProposal}
                          rejected={aiWork.rejectedProposals}
                          onToggleReject={aiWork.toggleReject}
                          fieldDecisions={aiWork.fieldDecisions}
                          onAdoptField={aiWork.adoptField}
                          onRejectField={aiWork.rejectField}
                          autoRun={aiWork.aiAutoRun}
                          autoResult={aiWork.aiAutoResult}
                          autoError={aiWork.aiAutoError}
                          onRunAuto={aiWork.runAuto}
                          onCancelAuto={aiWork.cancelAuto}
                          branches={aiWork.aiBranchState}
                          onBranchDiff={aiBranchDiff}
                          onBranchMerge={(name) =>
                            aiBranchMerge(name).finally(() =>
                              aiWork.bumpBranchesVersion(),
                            )
                          }
                          onBranchDelete={async (name) => {
                            const ok = await confirm(
                              `AI のブランチ ${name} を、取り込まずに捨てます。元に戻せません。`,
                              "AIのブランチを破棄",
                            );
                            if (!ok) return false;
                            try {
                              await aiBranchDelete(name);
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
                              aiWork.setDriftHidden((h) => new Set(h).add(key)),
                            onAdoptDrift: aiWork.adoptDrift,
                            summarizeRun: aiWork.summarizeRun,
                            summarizeResult: aiWork.summarizeResult,
                            summarizeError: aiWork.summarizeError,
                            onSummarize: aiWork.runSummarize,
                            onCancelSummarize: aiWork.cancelSummarize,
                          }}
                        />
                      </KeepAlive>
                    </section>
                  )}
                  {(screen === "preferences" || visited.has("preferences")) && (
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
                            setPanels((p) => showPanel(p, "check", narrow))
                          }
                          stage2={{
                            report: stage2Ctrl.stage2,
                            running: stage2Ctrl.stage2Running,
                            error: stage2Ctrl.stage2Error,
                            discarded: stage2Ctrl.stage2Discarded,
                            at: stage2Ctrl.stage2At,
                            onRun: stage2Ctrl.runStage2,
                          }}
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
          {unsavedDialog !== null && (
            <UnsavedDialog
              ask={unsavedDialog.ask}
              saving={unsavedSaving}
              error={unsavedError}
              onChoose={chooseUnsaved}
            />
          )}
          {quickOpen && project !== null && (
            <QuickOpen
              scenes={project.summary.scenes}
              onSelect={(s) => leaveSettings(() => selectScene(s))}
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
                  textOf={(file) => buffers.current.get(file)}
                />
              ) : undefined
            }
            // 行と列はシーンの後ろ（シーンが無ければ表示モードの後ろ）。
            extraAt={currentSceneSummary === undefined ? 1 : 2}
            notice={notice}
            save={
              project === null
                ? null
                : saveState(
                    saving,
                    // 失敗した章をまだ保存していないときだけ（読み込み直して捨てたら消す）。
                    saveFailed !== null && dirty.has(saveFailed.file)
                      ? saveFailed.message
                      : null,
                    // ソース表示（設定DB・変数・企画）の書きかけも、保存していない変更に数える。
                    dirty.size + settingsDrafts.size,
                  )
            }
            onSaveProblem={(message) => setError(message)}
            counts={counts}
            onProblems={project === null ? null : () => selectScreen("check")}
          />
        </div>
      </AskUnsavedContext.Provider>
    </StatusContext.Provider>
  );
}
