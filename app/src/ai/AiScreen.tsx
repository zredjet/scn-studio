// AI実行の画面（左端のバーの「AI」。docs/ui/mockups/07-ai.html、T3-7、D068）：段階ごとのタスクの一覧と実行の履歴、
// 選んだタスクの実行（送信内容の確認、取り消し、進み具合）と結果（指摘、シーンの要約、提案、生成の下書き）、実行の
// 設定。実行と指摘は App が持つ（画面を切り替えても続く）。自律は T3-9。プロットとフローへの支援（T3-10）：ルートの
// 骨格（対象のルートと書く章）、分岐案（提案ノード）、同期（要約のずれ）、メモの分類案。

import { useEffect, useRef, useState } from "react";
import type { CharacterDevStore } from "../app/useCharacterDevStore.ts";
import type { CharacterDevAi } from "../bible/CharacterDevPanel.tsx";
import {
  IdeaBrainstorm,
  type IdeaBrainstormAi,
} from "../concept/IdeaBrainstorm.tsx";
import type {
  AiBranches,
  AiConnectionChoice,
  AiModelRole,
  AiPrepared,
  AiProposalFile,
  AiProposalView,
  AiRoleStatus,
  AiScreenRequest,
  AiTaskInfo,
  AutoResult,
  AutoStages,
  BibleWritten,
  EntryDraft,
  FieldProposal,
  FieldsWritten,
  FileChange,
  FindingFixHint,
  IrDiagnostic,
  PriorLineProvenance,
  RefineRequest,
  ReviewSummary,
  SceneSummary,
  Summary,
} from "../core/types.ts";
import { isRephraseSelectionRequest } from "../editor/editorAi.ts";
import type { PlotAi as PlotPanelAi } from "../graph/PlotAiPanel.tsx";
import { AiMark } from "../shell/AiMark.tsx";
import { Icon } from "../shell/icons.tsx";
import { ActingNotesWorkbench } from "./ActingNotesWorkbench.tsx";
import { AutoPanel } from "./AutoPanel.tsx";
import type { AiAdoptAdapter } from "./adoptTypes.ts";
import { BatchInspectPanel } from "./BatchInspectPanel.tsx";
import { BranchProposals } from "./BranchProposals.tsx";
import { CauseReviewPanel } from "./CauseReviewPanel.tsx";
import { CharacterWorkbench } from "./CharacterWorkbench.tsx";
import { ComparePanel } from "./ComparePanel.tsx";
import { type CompareRequest, isStandaloneCompareTask } from "./compare.ts";
import {
  type FieldDecision,
  FieldProposals,
  PendingEntriesPanel,
} from "./FieldProposals.tsx";
import { type FindingFixAi, FindingFixDrawer } from "./FindingFixDrawer.tsx";
import { optionsForAiFinding } from "./findingFix.ts";
import { HistoryView } from "./HistoryView.tsx";
import { formatHistoryTime } from "./history.ts";
import {
  AUTO_REPAIR_CONFIRM_NOTE,
  type AutoRun,
  blocker,
  connectionBlocker,
  connectionOptions,
  effortNote,
  estimateText,
  type FindingRecord,
  fileProposalSet,
  formatTaskTargetValue,
  globalConnectionOptions,
  groupTasks,
  type HistoryEntry,
  isNormalRun,
  isSkeleton,
  LEVEL_LABEL,
  needsCloudConfirm,
  needsScene,
  type PlotAi,
  type ProposalSet,
  parseTaskTargetValue,
  placeText,
  preparedFor,
  progressText,
  ROLE_LABEL,
  type RunResult,
  type RunState,
  routeNames,
  SEVERITY_LABEL,
  type SkeletonTarget,
  STRUCTURED_NOTE,
  type StubDraftSnapshot,
  supportsJsonRepair,
  type TaskRunner,
  taskBlocker,
  trimmedText,
} from "./model.ts";
import { PlotWorkbench } from "./PlotWorkbench.tsx";
import { ProposalPanel } from "./ProposalPanel.tsx";
import { RefineBar } from "./RefineBar.tsx";
import {
  draftLinesRefineOptions,
  proposalsRefineOptions,
} from "./refineFormat.ts";
import { StreamingPreview } from "./StreamingPreview.tsx";
import { SyncPanel } from "./SyncPanel.tsx";
import { TranslationWorkbench } from "./TranslationWorkbench.tsx";
import type { useAiBatch } from "./useAiBatch.ts";
import type { useAiCompare } from "./useAiCompare.ts";
import type { useAiHistory } from "./useAiHistory.ts";
import type { useAiTranslateBatch } from "./useAiTranslateBatch.ts";
import {
  type BoundWorkbenchTasks,
  standaloneTaskGuide,
  standardNavTarget,
  workbenchKind,
} from "./workbench.ts";

/** 書く章の選択肢で、新しい章を作るもの。 */
const NEW_CHAPTER = "\u0000new";

/** 却下が無いとき。 */
const NO_REJECTED: ReadonlySet<number> = new Set();

/** Phase 6 Wave 2（役割プロファイル・永続履歴・並列比較・一括バッチ点検）のプロップ束（T6-07〜T6-10）。 */
export interface AiScreenWave2Props {
  readonly roles: readonly AiRoleStatus[];
  readonly hasActiveRoles: boolean;
  readonly history: ReturnType<typeof useAiHistory>;
  readonly compare: ReturnType<typeof useAiCompare>;
  readonly batch: ReturnType<typeof useAiBatch>;
  readonly translateBatch: ReturnType<typeof useAiTranslateBatch>;
  readonly adopt: AiAdoptAdapter;
  readonly externalCompareRequest?: {
    readonly request: CompareRequest;
    readonly seq: number;
    readonly sessionId?: number | null;
  } | null;
}

type AiViewMode = "cause" | "task" | "compare" | "batch" | "history";

interface Props {
  readonly tasks: readonly AiTaskInfo[] | null;
  readonly tasksError: string | null;
  /** 端末の AI 設定（`ai.toml`）を読めなかったときの通知（D093）。 */
  readonly tasksSettingsProblem?: string | null;
  /** タスクに選べる接続先（T4-1）。 */
  readonly connections: readonly AiConnectionChoice[];
  /** この端末で全タスク一括に選んでいる接続先（null ならタスク定義どおり。D093）。 */
  readonly activeConnection: string | null;
  /** タスク個別の接続先上書きの件数（D093）。 */
  readonly taskOverrideCount: number;
  /** この端末で全タスク一括の接続先を選ぶ（D093）。 */
  readonly onActiveConnection: (connection: string | null) => Promise<void>;
  /** タスク個別の接続先上書きをすべて解除する（D093）。 */
  readonly onClearTaskConnections: () => Promise<void>;
  /** この端末で、タスクに使う接続先または役割を選ぶ（どちらも null なら一括・役割・定義のまま。T4-1・T6-07）。 */
  readonly onChooseConnection: (
    task: string,
    connection: string | null,
    role?: AiModelRole | null,
  ) => Promise<void>;
  readonly scenes: readonly SceneSummary[];
  /** エディタの今のシーン（対象のシーンの初めの値）。 */
  readonly currentScene: string | null;
  /** 別ウィンドウ連動中など、`currentScene` の変化へシーン選択を自動追従させるか（T5-17）。 */
  readonly followCurrentScene?: boolean;
  /** AI ワークスペースを別ウィンドウで開く（メインウィンドウのみ渡す。T5-17）。 */
  readonly onOpenWindow?: (() => void) | null;
  /** AI 別ウィンドウがすでに開いているか（T5-17）。 */
  readonly detachedWindowOpen?: boolean;
  /** 環境設定（AI の接続）を開く導線（T7-01：未設定時セットアップバナー用）。 */
  readonly onOpenPreferences?: () => void;
  /** 既読/未読AIゲート情報（T7-05・D106）。 */
  readonly reviewSummary?: ReviewSummary | null;
  readonly reviewError?: string | null;
  readonly onJumpFirstUnread?: () => void;
  /** 原因別レビューへ直接切り替える要求シーケンス（⌘K 等。T7-06）。 */
  readonly openCauseSeq?: number;
  /** 原因別レビューから設定DB条項を直接更新したときの通知（T7-06）。 */
  readonly onBibleWritten?: (written: BibleWritten) => void;
  /** 設定画面で未保存編集中のエントリパス集合（インライン改憲の競合防止）。 */
  readonly dirtySettings?: ReadonlySet<string>;
  readonly running: RunState | null;
  /** タスクごとの最後の結果。 */
  readonly results: ReadonlyMap<string, RunResult>;
  readonly history: readonly HistoryEntry[];
  readonly findings: readonly FindingRecord[];
  readonly onPrepare: (
    task: string,
    scene: string | null,
    route?: string | null,
    refine?: RefineRequest | null,
    fixHint?: FindingFixHint | null,
  ) => Promise<AiPrepared>;
  /**
   * 実行する。`digest` は確認した送信内容の要約値（クラウドの接続先で要る）。`target` はルートの骨格を書く先
   * （T3-10）。
   */
  readonly onRun: (
    info: AiTaskInfo,
    scene: string | null,
    digest: string | null,
    target?: SkeletonTarget,
  ) => void;
  readonly onCancel: () => void;
  readonly onGoToFinding: (record: FindingRecord) => void;
  readonly onDismissFinding: (id: string) => void;
  /** 外部のAIエージェントが置いた提案（`ai/proposals/*.md`。T3-8）。 */
  readonly proposalFiles: readonly AiProposalFile[];
  /** 本文が変わった回数（提案を再照合する）。 */
  readonly textVersion: number;
  /** 提案を採用する。結果の文を返す。 */
  readonly onAdopt: (
    set: ProposalSet,
    views: readonly AiProposalView[],
  ) => Promise<string>;
  readonly onGoToProposal: (view: AiProposalView) => void;
  /** 却下した提案（まとまりの id ごと）。 */
  readonly rejected: ReadonlyMap<string, ReadonlySet<number>>;
  readonly onToggleReject: (setId: string, index: number) => void;
  /** 企画書・エントリの下書きの案（T4-4）：決め方、採用、却下。 */
  readonly fieldDecisions: ReadonlyMap<string, FieldDecision>;
  readonly onAdoptField: (
    run: number | string,
    proposal: FieldProposal,
    written: FieldsWritten,
    task: string,
    model: string,
  ) => Promise<string | null>;
  readonly onRejectField: (
    run: number | string,
    proposal: FieldProposal,
  ) => void;
  readonly onCreatePendingEntry?: (
    entry: EntryDraft,
    task: string,
    model: string,
    only?: string | null,
  ) => Promise<string | null>;
  /** 自律（T3-9）：走っている回、最後の結果、誤り、実行と取り消し。 */
  readonly autoRun: AutoRun | null;
  readonly autoResult: (AutoResult & { readonly run: number }) | null;
  readonly autoError: string | null;
  readonly onRunAuto: (
    info: AiTaskInfo,
    file: string,
    branch: boolean,
    confirmedCloud: readonly string[],
    stages: AutoStages,
  ) => void;
  readonly onCancelAuto: () => void;
  /** AI のブランチ（Git）と、差分・取り込み・破棄。 */
  readonly branches: AiBranches | null;
  readonly onBranchDiff: (
    name: string,
  ) => Promise<{ base: string; stat: string; patch: string }>;
  readonly onBranchMerge: (name: string) => Promise<void>;
  /** 捨てる（人が確認しなければ false）。 */
  readonly onBranchDelete: (name: string) => Promise<boolean>;
  /** ほかの画面から開くタスク（`seq` が変わったら選ぶ。T3-10・T6-11・T6-12）。 */
  readonly request: AiScreenRequest | null;
  /** ルートの骨格を、LLM を呼ばずに書き直す（前の回の骨格。T3-10）。 */
  readonly onRewriteSkeleton: (
    info: AiTaskInfo,
    target: SkeletonTarget,
  ) => void;
  /** プロットとフローへの支援（T3-10）。 */
  readonly plot: PlotAi;
  /** 2 カラム統合ワークベンチ用のデータとハンドラ（T5-04・D097）。 */
  readonly workbench: {
    readonly summary: Summary;
    readonly sessionId?: number | null;
    readonly openSeq?: number;
    readonly savedVersion?: number;
    readonly notesVersion?: number;
    readonly dirtyChapters: ReadonlySet<string>;
    readonly settingsVersion: number;
    readonly plotVersion: number;
    readonly boundTasks: BoundWorkbenchTasks;
    readonly characterDev: CharacterDevAi;
    readonly characterDevStore: CharacterDevStore;
    readonly plotAi: PlotPanelAi;
    readonly adoptedSkeleton: {
      readonly run: number;
      readonly ids: ReadonlySet<string>;
    } | null;
    readonly onMarkAdoptedSkeleton: (
      run: number,
      addedIds: readonly string[],
    ) => ReadonlySet<string>;
    readonly brainstorm: IdeaBrainstormAi;
    readonly onIdeasWritten: () => void;
    readonly onPlotWritten: () => void;
    readonly onProductionMutated?: (info: {
      readonly file: string;
      readonly lang?: string | null;
    }) => void;
    readonly onStoryWritten: (result: {
      readonly file: string;
      readonly text: string;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    }) => void;
    readonly onOpenScene: (scene: SceneSummary) => void;
    readonly onOpenLocation: (file: string, offset: number) => void;
    readonly onOpenEntry: (path: string) => void;
    readonly onOpenPlot: (target?: {
      readonly file: string | null;
      readonly route: string | null;
    }) => void;
    readonly onOpenConcept: () => void;
    readonly onOpenFlow: () => void;
  };
  /** Wave 1：指摘カード 1 クリック修正ドロワー・スタブ下書きリファイン安全置換（T6-05・T6-06、D103）。 */
  readonly findingFix?: FindingFixAi;
  readonly draftReplaceBlockedReason?: string | null;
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
  /** Wave 2：役割プロファイル・永続履歴・複数モデル並列比較・一括バッチ点検（T6-07〜T6-10）。 */
  readonly wave2?: AiScreenWave2Props;
}

export function AiScreen({
  tasks,
  tasksError,
  tasksSettingsProblem = null,
  connections,
  activeConnection,
  taskOverrideCount,
  onActiveConnection,
  onClearTaskConnections,
  onChooseConnection,
  scenes,
  currentScene,
  followCurrentScene = false,
  onOpenWindow = null,
  detachedWindowOpen = false,
  onOpenPreferences,
  reviewSummary = null,
  reviewError = null,
  onJumpFirstUnread,
  openCauseSeq = 0,
  onBibleWritten,
  dirtySettings,
  running,
  results,
  history,
  findings,
  onPrepare,
  onRun,
  onCancel,
  onGoToFinding,
  onDismissFinding,
  proposalFiles,
  textVersion,
  onAdopt,
  onGoToProposal,
  rejected,
  onToggleReject,
  fieldDecisions,
  onAdoptField,
  onRejectField,
  onCreatePendingEntry,
  autoRun,
  autoResult,
  autoError,
  onRunAuto,
  onCancelAuto,
  branches,
  onBranchDiff,
  onBranchMerge,
  onBranchDelete,
  request,
  onRewriteSkeleton,
  plot,
  workbench,
  findingFix,
  draftReplaceBlockedReason = null,
  stubSnapshots,
  onReplaceDraft,
  onUndoStoryChanges,
  wave2,
}: Props) {
  const [mode, setMode] = useState<AiViewMode>("task");
  const [selectedHistoryId, setSelectedHistoryId] = useState<string | null>(
    null,
  );
  const [contextCompareReq, setContextCompareReq] =
    useState<CompareRequest | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  /** 開いている提案ファイル（選んでいればタスクの代わりに出す）。 */
  const [selectedFile, setSelectedFile] = useState<string | null>(null);
  const [taskQuery, setTaskQuery] = useState("");
  const [scene, setScene] = useState<string | null>(currentScene);
  const [requestedFile, setRequestedFile] = useState<string | null>(null);
  const [requestedFileSeq, setRequestedFileSeq] = useState<number>(0);
  const [requestedLang, setRequestedLang] = useState<string | null>(null);
  const [requestedLangSeq, setRequestedLangSeq] = useState<number>(0);
  const [metaOpen, setMetaOpen] = useState(false);
  const [prepared, setPrepared] = useState<AiPrepared | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [prepareError, setPrepareError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  /** タスクの接続先を書いている間（T4-1）と、書けなかった理由。 */
  const [choosing, setChoosing] = useState(false);
  const [chooseError, setChooseError] = useState<string | null>(null);
  /** ルートの骨格（T3-10）：対象のルート、書く章（`NEW_CHAPTER` なら新しい章）、新しい章の名前。 */
  const [route, setRoute] = useState("");
  const [chapter, setChapter] = useState(plot.chapters[0] ?? "");
  const [newChapter, setNewChapter] = useState("");
  const [draftReplaceBusy, setDraftReplaceBusy] = useState(false);
  const [draftFeedback, setDraftFeedback] = useState<{
    readonly ok: boolean;
    readonly message: string;
  } | null>(null);
  const [draftUndo, setDraftUndo] = useState<{
    readonly sceneId: string | null;
    readonly run: number;
    readonly changes: readonly FileChange[];
    readonly priorLineProvenance: readonly PriorLineProvenance[];
    readonly beforeSnapshot?: StubDraftSnapshot;
  } | null>(null);
  /** 今のタスクと対象（見る内容の応答が、依頼した後に変わっていたら捨てる）。 */
  const current = useRef("");
  const prepareSeq = useRef(0);
  const info = tasks?.find((t) => t.task.id === selected) ?? tasks?.[0] ?? null;
  const currentDestination = info?.connection?.destination ?? null;
  const currentExecSig = info?.connection?.execution_signature ?? null;
  const currentMustConfirm = info !== null && needsCloudConfirm(info);
  // ほかの画面から依頼されたタスク（および対象シーン・章・言語）を選ぶ。
  useEffect(() => {
    if (request === null) return;
    setMode("task");
    setSelected(request.task);
    setSelectedFile(null);
    if (request.scene !== undefined && request.scene !== null) {
      setScene(request.scene);
    }
    if (request.file !== undefined && request.file !== null) {
      setRequestedFile(request.file);
      setRequestedFileSeq(request.seq);
    }
    if (request.lang !== undefined && request.lang !== null) {
      setRequestedLang(request.lang);
      setRequestedLangSeq(request.seq);
    }
  }, [request]);
  // コマンドパレット等から原因別レビューの起動要求を受けたら切り替える（初回マウント時も含め 0 から比較。T7-06）。
  const lastCauseSeqRef = useRef(0);
  useEffect(() => {
    if (openCauseSeq === 0 || openCauseSeq === lastCauseSeqRef.current) return;
    lastCauseSeqRef.current = openCauseSeq;
    setMode("cause");
    setSelectedFile(null);
  }, [openCauseSeq]);
  // エディタ等からコンテキスト比較の起動要求を受けたら比較モードへ切り替える（T6-09）。
  const externalCompareReq = wave2?.externalCompareRequest;
  const adoptSessionId = wave2?.adopt.sessionId ?? null;
  const dismissCompareConfirm = wave2?.compare.dismissConfirm;
  useEffect(() => {
    if (externalCompareReq == null) return;
    if (
      externalCompareReq.sessionId != null &&
      adoptSessionId !== null &&
      externalCompareReq.sessionId !== adoptSessionId
    ) {
      return;
    }
    dismissCompareConfirm?.();
    setMode("compare");
    setSelectedFile(null);
    setContextCompareReq(externalCompareReq.request);
  }, [externalCompareReq, adoptSessionId, dismissCompareConfirm]);
  // 別ウィンドウの連動 ON 時は、メイン画面のシーン選択変化へ自動追従する（T5-17）。
  useEffect(() => {
    if (!followCurrentScene || currentScene === null) return;
    setScene(currentScene);
  }, [followCurrentScene, currentScene]);
  // タスク・対象（シーン、骨格のルート）・接続先・実行条件（思考量等）・確認設定が変わったら、見た内容は古い。
  useEffect(() => {
    void info?.task.id;
    void scene;
    void route;
    void currentDestination;
    void currentExecSig;
    void currentMustConfirm;
    prepareSeq.current += 1;
    setPrepared(null);
    setPrepareError(null);
    setConfirming(false);
    setPreparing(false);
    setDraftFeedback(null);
    setDraftUndo(null);
  }, [
    info?.task.id,
    scene,
    route,
    currentDestination,
    currentExecSig,
    currentMustConfirm,
  ]);

  if (tasks === null) {
    return (
      <div className="ai-screen-body">
        <p className="context-empty">{tasksError ?? "読み込んでいます…"}</p>
      </div>
    );
  }
  if (tasks.length === 0 || info === null) {
    return (
      <div className="ai-screen-body">
        <p className="context-empty">
          AIタスクの定義（ai/*.yaml）がありません。scn new
          で作った作品フォルダには、組み込みのタスクがあります。
        </p>
      </div>
    );
  }
  const task = info.task;
  const openFile =
    selectedFile === null
      ? null
      : (proposalFiles.find((f) => f.path === selectedFile) ?? null);
  const sceneNeeded = needsScene(task);
  const target = sceneNeeded ? scene : null;
  const skeleton = isSkeleton(task);
  const skeletonTarget: SkeletonTarget | undefined = skeleton
    ? {
        route: route.trim() === "" ? null : route.trim(),
        file: chapter === NEW_CHAPTER || chapter === "" ? null : chapter,
        newChapter: chapter === NEW_CHAPTER ? newChapter.trim() : null,
      }
    : undefined;
  const skeletonMissing =
    skeletonTarget !== undefined &&
    (skeletonTarget.route === null ||
      (skeletonTarget.file === null &&
        (skeletonTarget.newChapter ?? "") === ""));
  current.current = `${task.id}\n${target ?? ""}\n${skeletonTarget?.route ?? ""}\n${currentDestination ?? ""}\n${currentExecSig ?? ""}`;
  const shown = preparedFor(
    prepared,
    task.id,
    target,
    currentDestination,
    currentExecSig,
  )
    ? prepared
    : null;
  const blocked = blocker(info);
  /** タスクの定義の理由（バナーで示す）と、接続先の理由（鍵のマークと説明だけ。U03）。 */
  const taskBlocked = taskBlocker(info);
  const connectionBlocked = connectionBlocker(info);
  const isRunning = running !== null;
  const thisRunning = isNormalRun(running) && running?.task === task.id;
  const rawResult = results.get(task.id);
  // エディタ右パネルの選択範囲言い換え（line:"selection" 等）は AI 画面のシーン全体 ProposalPanel へ混ぜない。
  const result =
    task.output === "diff" &&
    rawResult !== undefined &&
    rawResult.kind !== "cancelled" &&
    isRephraseSelectionRequest(rawResult.request)
      ? undefined
      : rawResult;
  const cloud = info.connection?.cloud === true;
  const mustConfirm = currentMustConfirm;
  const prepare = () => {
    const key = current.current;
    const seq = ++prepareSeq.current;
    setPreparing(true);
    setPrepareError(null);
    onPrepare(task.id, target, skeletonTarget?.route ?? null)
      .then((p) => {
        if (seq === prepareSeq.current && current.current === key)
          setPrepared(p);
      })
      .catch((e: unknown) => {
        if (seq === prepareSeq.current && current.current === key)
          setPrepareError(String(e));
      })
      .finally(() => {
        if (seq === prepareSeq.current) setPreparing(false);
      });
  };
  const runNow = () => {
    setConfirming(false);
    // クラウドでは、見せた内容の要約値を添える（コアが組み立て直して、同じときだけ送る）。
    onRun(info, target, shown?.digest ?? null, skeletonTarget);
  };
  const resultFindings =
    result === undefined
      ? []
      : findings.filter((f) => f.run === result.run && f.task === task.id);
  const kind = workbenchKind(task, workbench.boundTasks);
  const navTarget = standardNavTarget(task);
  const standaloneGuide = standaloneTaskGuide(task);
  const selectedSceneSummary =
    scene === null ? undefined : scenes.find((s) => s.id === scene);
  const standardTaskRunner: TaskRunner = {
    info,
    running: thisRunning ? running : null,
    connections,
    roles: wave2?.roles ?? [],
    activeConnection,
    onChooseConnection,
    onPrepare: (taskId, sc, extra) =>
      onPrepare(
        taskId,
        sc,
        skeletonTarget?.route ?? null,
        extra?.refine ?? null,
        extra?.fixHint ?? null,
      ),
    onRun: (i, sc, digest, extra) =>
      onRun(i, sc, digest, {
        route: skeletonTarget?.route ?? null,
        file: skeletonTarget?.file ?? null,
        newChapter: skeletonTarget?.newChapter ?? null,
        preview: false,
        refine: extra?.refine ?? null,
        fixHint: extra?.fixHint ?? null,
        writePolicy:
          extra?.writePolicy ??
          (extra?.refine != null || extra?.fixHint != null
            ? "propose"
            : undefined),
        origin: extra?.origin,
      }),
    onCancel,
  };

  const noReadyConnection = !connections.some((c) => c.ready);
  const allCloudDisallowed =
    !noReadyConnection &&
    tasks.length > 0 &&
    tasks.every((t) => t.connection?.cloud === true && !t.connection.allowed);
  const hideRepeatedLocks = noReadyConnection || allCloudDisallowed;
  const normalizedTaskQuery = taskQuery.trim().toLowerCase();
  const visibleGroups = groupTasks(tasks)
    .map((group) => ({
      ...group,
      tasks:
        normalizedTaskQuery === ""
          ? group.tasks
          : group.tasks.filter(
              (t) =>
                t.task.name.toLowerCase().includes(normalizedTaskQuery) ||
                t.task.id.toLowerCase().includes(normalizedTaskQuery),
            ),
    }))
    .filter((group) => group.tasks.length > 0);
  const setupBanner = noReadyConnection ? (
    <div className="ai-setup-banner" role="status">
      <div className="ai-setup-banner-text">
        <strong className="t-small">AI の接続先がまだ設定されていません</strong>
        <span className="t-caption t-2">
          ローカル LLM・クラウド API・ログイン済み CLI（Claude Code / Codex /
          AGY）のいずれかを設定すると、全タスクが有効になります。
        </span>
      </div>
      {onOpenPreferences !== undefined && (
        <button
          type="button"
          className="btn btn-primary btn-sm"
          onClick={onOpenPreferences}
        >
          AI の接続を設定する
        </button>
      )}
    </div>
  ) : allCloudDisallowed ? (
    <div className="ai-setup-banner" role="status">
      <div className="ai-setup-banner-text">
        <strong className="t-small">
          クラウド AI への送信がオフになっています
        </strong>
        <span className="t-caption t-2">
          環境設定でクラウド送信を許可するか、ローカル接続先へ切り替えるとタスクを実行できます。
        </span>
      </div>
      {onOpenPreferences !== undefined && (
        <button
          type="button"
          className="btn btn-primary btn-sm"
          onClick={onOpenPreferences}
        >
          環境設定を開く
        </button>
      )}
    </div>
  ) : null;

  return (
    <div className="ai-screen-body">
      <aside className="ai-task-list list-column" aria-label="AIタスク">
        <div className="panel-head">
          <h2 className="h-label">AIワークスペース</h2>
        </div>
        <nav className="ai-mode-nav" aria-label="AI 機能切替">
          <button
            type="button"
            className={mode === "cause" ? "lrow is-selected" : "lrow"}
            aria-current={mode === "cause" ? "page" : undefined}
            onClick={() => setMode("cause")}
          >
            <span className="name">原因別レビュー</span>
            {findings.length > 0 && (
              <span className="meta">{findings.length}件</span>
            )}
          </button>
          <button
            type="button"
            className={mode === "task" ? "lrow is-selected" : "lrow"}
            aria-current={mode === "task" ? "page" : undefined}
            onClick={() => setMode("task")}
          >
            <span className="name">タスク実行</span>
          </button>
          {wave2 !== undefined && (
            <>
              <button
                type="button"
                className={mode === "compare" ? "lrow is-selected" : "lrow"}
                aria-current={mode === "compare" ? "page" : undefined}
                onClick={() => setMode("compare")}
              >
                <span className="name">モデル比較</span>
                {wave2.compare.runningCount > 0 && (
                  <span className="meta">
                    実行中 {wave2.compare.runningCount}
                  </span>
                )}
              </button>
              <button
                type="button"
                className={mode === "batch" ? "lrow is-selected" : "lrow"}
                aria-current={mode === "batch" ? "page" : undefined}
                onClick={() => setMode("batch")}
              >
                <span className="name">一括点検</span>
                {wave2.batch.running && <span className="meta">実行中</span>}
              </button>
              <button
                type="button"
                className={mode === "history" ? "lrow is-selected" : "lrow"}
                aria-current={mode === "history" ? "page" : undefined}
                onClick={() => setMode("history")}
              >
                <span className="name">実行履歴</span>
                {(wave2.history.list?.entries.length ?? 0) > 0 && (
                  <span className="meta">
                    {wave2.history.list?.entries.length}件
                  </span>
                )}
              </button>
            </>
          )}
        </nav>
        <div className="ai-global-sidebar">
          <label className="ai-global-sidebar-field">
            <span className="menu-label">すべてのタスクの接続先</span>
            <select
              className="select"
              value={activeConnection ?? ""}
              disabled={
                choosing || preparing || running !== null || autoRun !== null
              }
              onChange={(e) => {
                const value = e.target.value;
                setChoosing(true);
                setChooseError(null);
                setPrepared(null);
                setConfirming(false);
                onActiveConnection(value === "" ? null : value)
                  .catch((err: unknown) => setChooseError(String(err)))
                  .finally(() => setChoosing(false));
              }}
            >
              {globalConnectionOptions(
                connections,
                activeConnection,
                wave2?.hasActiveRoles === true,
              ).map((o) => (
                <option key={o.value} value={o.value}>
                  {o.label}
                </option>
              ))}
            </select>
          </label>
          {taskOverrideCount > 0 && (
            <button
              type="button"
              className="btn btn-link btn-sm"
              disabled={
                choosing || preparing || running !== null || autoRun !== null
              }
              onClick={() => {
                setChoosing(true);
                setChooseError(null);
                setPrepared(null);
                setConfirming(false);
                onClearTaskConnections()
                  .catch((err: unknown) => setChooseError(String(err)))
                  .finally(() => setChoosing(false));
              }}
            >
              個別上書き {taskOverrideCount}件を解除
            </button>
          )}
        </div>
        <div className="ai-task-filter">
          <label className="search is-sm" aria-label="AIタスクを絞り込む">
            <Icon name="search" size={13} />
            <input
              type="search"
              value={taskQuery}
              placeholder="タスクを絞り込む…"
              onChange={(e) => setTaskQuery(e.target.value)}
            />
          </label>
        </div>
        {visibleGroups.length === 0 && normalizedTaskQuery !== "" && (
          <p className="empty">一致するタスクがありません。</p>
        )}
        {visibleGroups.map((group) => (
          <div
            key={group.level}
            className={
              hideRepeatedLocks
                ? "ai-task-group ai-task-group-muted"
                : "ai-task-group"
            }
          >
            <span className="menu-label">{group.label}</span>
            {group.tasks.map((t) => {
              const isSelected =
                mode === "task" &&
                selectedFile === null &&
                t.task.id === task.id;
              // まだ使えない接続先（クラウドを許可していない、キーが無い）は鍵のマークで示す。
              // ただし全タスク未設定・一括クラウドオフ時は上部の単一バナーで示し、31行に鍵を並べない（T7-01）。
              const locked = connectionBlocker(t);
              const showRowLock = locked !== null && !hideRepeatedLocks;
              return (
                <button
                  key={t.task.id}
                  type="button"
                  className={[
                    "lrow",
                    isSelected ? "is-selected" : null,
                    showRowLock ? "is-locked" : null,
                  ]
                    .filter((c) => c !== null)
                    .join(" ")}
                  aria-pressed={isSelected}
                  title={locked ?? undefined}
                  onClick={() => {
                    setMode("task");
                    setSelected(t.task.id);
                    setSelectedFile(null);
                  }}
                >
                  <span className="name">{t.task.name}</span>
                  <span className="meta">
                    {t.task.id === "translate_scene" &&
                    wave2?.translateBatch.running ? (
                      "実行中"
                    ) : hideRepeatedLocks ? null : (
                      <>
                        {showRowLock && (
                          <Icon name="lock" size={11} stroke={2} />
                        )}
                        {placeText(t)}
                      </>
                    )}
                  </span>
                </button>
              );
            })}
          </div>
        ))}
        {proposalFiles.length > 0 && (
          <>
            <div className="panel-head ai-list-sep">
              <h2 className="h-label">提案ファイル（ai/proposals）</h2>
            </div>
            <div className="ai-task-group">
              {proposalFiles.map((f) => (
                <button
                  key={f.path}
                  type="button"
                  className={
                    mode === "task" && selectedFile === f.path
                      ? "lrow is-selected"
                      : "lrow"
                  }
                  aria-pressed={mode === "task" && selectedFile === f.path}
                  onClick={() => {
                    setMode("task");
                    setSelectedFile(f.path);
                  }}
                >
                  <span className="name">
                    {f.path.replace(/^ai\/proposals\//, "")}
                  </span>
                  <span className="meta">{f.proposals.length}件</span>
                </button>
              ))}
            </div>
          </>
        )}
        <div className="panel-head ai-list-sep">
          <h2 className="h-label">最近の実行履歴</h2>
        </div>
        {wave2 !== undefined &&
        (wave2.history.list?.entries.length ?? 0) > 0 ? (
          <ul className="ai-history">
            {wave2.history.list?.entries.slice(0, 8).map((h) => (
              <li key={h.id}>
                <button
                  type="button"
                  className="ai-history-side-btn"
                  onClick={() => {
                    setSelectedHistoryId(h.id);
                    setMode("history");
                  }}
                >
                  <span className="name">{h.task_name}</span>
                  <span className="t-caption t-3">
                    {formatHistoryTime(h.at)} · {h.status}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        ) : history.length === 0 ? (
          <p className="empty">まだ実行していません。</p>
        ) : (
          <ul className="ai-history">
            {history.map((h) => (
              <li key={h.run}>
                <span className="name">{h.taskName}</span>
                <span className="t-caption t-3">
                  {h.at} · {h.status}
                </span>
              </li>
            ))}
          </ul>
        )}
      </aside>
      {mode === "cause" ? (
        <main className="ai-run-main" aria-label="原因別レビュー">
          <header className="work-head ai-run-head">
            <div className="ai-run-title">
              <span className="ai-run-title-row">
                <span className="tag tag-ai">原因別</span>
                <h1 className="h1">原因別レビュー＆設定改憲</h1>
              </span>
              <span className="t-small t-2">
                行ごとの指摘と変化の薄いシーンを原因別に束ね、本文修正・設定DB更新・原文維持をまとめて判断します
              </span>
            </div>
            <span className="grow" />
            {onOpenWindow !== null && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={onOpenWindow}
              >
                {detachedWindowOpen
                  ? "別ウィンドウを前面へ"
                  : "別ウィンドウで開く"}
              </button>
            )}
          </header>
          {setupBanner}
          <div className="ai-run-scroll">
            <CauseReviewPanel
              sessionId={workbench.sessionId ?? null}
              settingsVersion={workbench.settingsVersion}
              savedVersion={workbench.savedVersion ?? 0}
              dirtySettings={dirtySettings}
              scenes={scenes}
              findings={findings}
              findingFix={findingFix}
              onGoToFinding={onGoToFinding}
              onDismissFinding={onDismissFinding}
              onOpenScene={workbench.onOpenScene}
              onOpenEntry={workbench.onOpenEntry}
              onBibleWritten={onBibleWritten}
            />
          </div>
        </main>
      ) : wave2 !== undefined && mode === "compare" ? (
        <main className="ai-run-main" aria-label="複数モデル並列比較">
          <header className="work-head ai-run-head">
            <div className="ai-run-title">
              <span className="ai-run-title-row">
                <span className="tag tag-ai">比較</span>
                <h1 className="h1">複数モデル並列比較</h1>
              </span>
              <span className="t-small t-2">
                同一条件で 2〜3 モデルを並列実行し、結果を並べて比較・採用します
              </span>
            </div>
            <span className="grow" />
            {onOpenWindow !== null && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={onOpenWindow}
              >
                {detachedWindowOpen
                  ? "別ウィンドウを前面へ"
                  : "別ウィンドウで開く"}
              </button>
            )}
          </header>
          {setupBanner}
          <div className="ai-run-scroll">
            <ComparePanel
              tasks={tasks}
              connections={connections}
              roles={wave2.roles}
              scenes={scenes}
              currentScene={scene}
              contextRequest={contextCompareReq}
              onClearContextRequest={() => setContextCompareReq(null)}
              preparing={wave2.compare.preparing}
              prepareError={wave2.compare.prepareError}
              pendingConfirm={wave2.compare.pendingConfirm}
              activeRequest={wave2.compare.activeRequest}
              activeOutput={wave2.compare.activeOutput}
              activeGroupId={wave2.compare.activeGroupId}
              historyWarning={wave2.compare.historyWarning}
              slots={wave2.compare.slots}
              runningCount={wave2.compare.runningCount}
              adoption={wave2.compare.adoption}
              onAdoptionChange={wave2.compare.setAdoption}
              onStartCompare={(req, cfgs, out, forceConfirm, conns) =>
                void wave2.compare.startCompare(
                  req,
                  cfgs,
                  out,
                  forceConfirm,
                  conns ?? connections,
                )
              }
              onConfirmRun={wave2.compare.confirmAndRun}
              onDismissConfirm={wave2.compare.dismissConfirm}
              onCancelSlot={wave2.compare.cancelSlot}
              onCancelAll={wave2.compare.cancelAll}
              adopt={wave2.adopt}
            />
          </div>
        </main>
      ) : wave2 !== undefined && mode === "batch" ? (
        <main className="ai-run-main" aria-label="一括バッチ AI 点検">
          <header className="work-head ai-run-head">
            <div className="ai-run-title">
              <span className="ai-run-title-row">
                <span className="tag tag-ai">一括点検</span>
                <h1 className="h1">一括バッチ AI 点検</h1>
              </span>
              <span className="t-small t-2">
                章・ルート・作品全体へ固定プレフィックス＋キャッシュ活用で一括点検し、集約指摘から
                1 クリック修正へ進めます
              </span>
            </div>
            <span className="grow" />
            {onOpenWindow !== null && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={onOpenWindow}
              >
                {detachedWindowOpen
                  ? "別ウィンドウを前面へ"
                  : "別ウィンドウで開く"}
              </button>
            )}
          </header>
          {setupBanner}
          <div className="ai-run-scroll">
            <BatchInspectPanel
              tasks={tasks}
              chapters={plot.chapters}
              scenes={scenes}
              loading={wave2.batch.loading}
              planning={wave2.batch.planning}
              running={wave2.batch.running}
              error={wave2.batch.error}
              notice={wave2.batch.notice}
              checkpoint={wave2.batch.checkpoint}
              findings={wave2.batch.findings}
              problem={wave2.batch.problem}
              gitignoreWarning={wave2.batch.gitignoreWarning}
              activeElsewhere={wave2.batch.activeElsewhere}
              pendingPlan={wave2.batch.pendingPlan}
              progress={wave2.batch.progress}
              onPlanAndRun={(params) =>
                void wave2.batch.planAndMaybeRun(params)
              }
              onConfirmPlan={wave2.batch.confirmPendingPlan}
              onDismissPlan={wave2.batch.dismissPendingPlan}
              onCancel={wave2.batch.cancel}
              onClear={() => void wave2.batch.clear()}
              onReload={() => void wave2.batch.loadState()}
              adopt={wave2.adopt}
            />
          </div>
        </main>
      ) : wave2 !== undefined && mode === "history" ? (
        <main className="ai-run-main" aria-label="AI 実行履歴">
          <header className="work-head ai-run-head">
            <div className="ai-run-title">
              <span className="ai-run-title-row">
                <span className="tag tag-ai">履歴</span>
                <h1 className="h1">AI 実行履歴</h1>
              </span>
              <span className="t-small t-2">
                作品フォルダの .cache/ai-history.json
                に保存された過去の提案・トークン・キャッシュ効率を再確認・再採用できます
              </span>
            </div>
            <span className="grow" />
            {onOpenWindow !== null && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={onOpenWindow}
              >
                {detachedWindowOpen
                  ? "別ウィンドウを前面へ"
                  : "別ウィンドウで開く"}
              </button>
            )}
          </header>
          <div className="ai-run-scroll">
            <HistoryView
              list={wave2.history.list}
              loading={wave2.history.loading}
              error={wave2.history.error}
              selectedId={selectedHistoryId}
              onSelectId={setSelectedHistoryId}
              onReload={wave2.history.reload}
              adopt={wave2.adopt}
            />
          </div>
        </main>
      ) : openFile !== null ? (
        <main className="ai-run-main" aria-label="提案ファイル">
          <header className="work-head ai-run-head">
            <div className="ai-run-title">
              <span className="ai-run-title-row">
                <span className="tag tag-ai">提案</span>
                <h1 className="h1">{openFile.path}</h1>
              </span>
              <span className="t-small t-2">
                {openFile.task ?? "タスクの記載なし"} ·{" "}
                {openFile.model ?? "モデルの記載なし"}
                {openFile.at !== null ? ` · ${openFile.at}` : ""}
              </span>
            </div>
          </header>
          <div className="ai-run-scroll">
            <p className="t-small t-3 ai-scope-note">
              外部のAIエージェントが置いた、人の書いた行への変更案です。採用した行だけを置き換え（行IDは変えません）、出自を
              {fileProposalSet(openFile).task}{" "}
              として記録します。却下はこの画面の中だけで、ファイルは書き換えません。
            </p>
            {openFile.problems.map((p) => (
              <p key={p} className="notice notice-warn">
                {p}
              </p>
            ))}
            <ProposalPanel
              set={fileProposalSet(openFile)}
              version={textVersion}
              onAdopt={onAdopt}
              onGoTo={onGoToProposal}
              rejected={
                rejected.get(fileProposalSet(openFile).id) ?? NO_REJECTED
              }
              onToggleReject={onToggleReject}
            />
          </div>
        </main>
      ) : (
        <main className="ai-run-main" aria-label="実行">
          <header className="work-head ai-run-head">
            <div className="ai-run-title">
              <span className="ai-run-title-row">
                <span className="tag tag-ai">{LEVEL_LABEL[task.level]}</span>
                <h1 className="h1">{task.name}</h1>
              </span>
              <span className="t-small t-2">
                {info.connection === null
                  ? "接続先未設定"
                  : `${info.connection.name} · ${info.connection.model}（${cloud ? "クラウド" : "ローカル"}${info.source === "role" && info.effective_role ? `・役割：${ROLE_LABEL[info.effective_role]}` : info.source === "fallback" ? "・自動切替" : info.source === "global" ? "・一括" : info.source === "machine" ? (info.role_override != null ? `・個別（役割：${ROLE_LABEL[info.role_override]}）` : "・個別") : ""}）`}
              </span>
            </div>
            <span className="grow" />
            {wave2 !== undefined && isStandaloneCompareTask(task) && (
              <button
                type="button"
                className="btn btn-sm"
                title="このタスクを 2〜3 モデルで並列実行して比較します"
                onClick={() => {
                  wave2.compare.dismissConfirm();
                  setContextCompareReq({
                    taskId: task.id,
                    taskName: task.name,
                    scene: sceneNeeded ? scene : null,
                    route: skeleton
                      ? route.trim() === ""
                        ? null
                        : route.trim()
                      : null,
                    label: task.name,
                  });
                  setMode("compare");
                }}
              >
                モデル比較
              </button>
            )}
            <label className="ai-connection-choice">
              <span>このタスクの接続先</span>
              <select
                className="select"
                value={formatTaskTargetValue(info)}
                disabled={
                  choosing || preparing || running !== null || autoRun !== null
                }
                onChange={(e) => {
                  const next = parseTaskTargetValue(e.target.value);
                  setChoosing(true);
                  setChooseError(null);
                  // 送信内容の確認は、接続先ごと（選び直したら見直す）。
                  setPrepared(null);
                  setConfirming(false);
                  onChooseConnection(task.id, next.connection, next.role)
                    .catch((err: unknown) => setChooseError(String(err)))
                    .finally(() => setChoosing(false));
                }}
              >
                {connectionOptions(
                  info,
                  connections,
                  activeConnection,
                  wave2?.roles ?? [],
                ).map((o) => (
                  <option key={o.value} value={o.value}>
                    {o.label}
                  </option>
                ))}
              </select>
            </label>
            <button
              type="button"
              className="btn btn-sm"
              aria-expanded={metaOpen}
              aria-controls="ai-task-meta-panel"
              onClick={() => setMetaOpen((v) => !v)}
            >
              {metaOpen ? "設定・文脈を閉じる" : "設定・文脈"}
            </button>
            {onOpenWindow !== null && (
              <button
                type="button"
                className="btn btn-sm"
                title="AI ワークスペースを独立ウィンドウで開く（デュアルディスプレイ等で並行作業できます）"
                onClick={onOpenWindow}
              >
                {detachedWindowOpen
                  ? "別ウィンドウを前面へ"
                  : "別ウィンドウで開く"}
              </button>
            )}
          </header>
          {metaOpen && (
            <section
              id="ai-task-meta-panel"
              className="ai-task-meta-panel"
              aria-label="実行の設定と文脈"
            >
              <dl className="kv ai-task-meta-kv">
                <div className="kv-row">
                  <dt>関わり方</dt>
                  <dd>{LEVEL_LABEL[task.level]}</dd>
                </div>
                <div className="kv-row">
                  <dt>モデル</dt>
                  <dd>
                    {info.connection === null
                      ? "なし"
                      : `${info.connection.name} · ${info.connection.model}`}
                  </dd>
                </div>
                <div className="kv-row">
                  <dt>コンテキスト長</dt>
                  <dd>
                    {info.connection === null
                      ? "—"
                      : `${info.connection.context_tokens.toLocaleString("ja-JP")} トークン`}
                  </dd>
                </div>
                {task.budget_tokens !== null && (
                  <div className="kv-row">
                    <dt>上限</dt>
                    <dd>
                      {task.budget_tokens.toLocaleString("ja-JP")} トークン
                    </dd>
                  </div>
                )}
                {task.max_iterations !== null && (
                  <div className="kv-row">
                    <dt>反復</dt>
                    <dd>最大 {task.max_iterations}回</dd>
                  </div>
                )}
                <div className="kv-row">
                  <dt>文脈の項目</dt>
                  <dd>{task.context.map((c) => c.kind).join("、")}</dd>
                </div>
                <div className="kv-row">
                  <dt>定義</dt>
                  <dd className="mono">{task.path}</dd>
                </div>
              </dl>
              {task.scope !== null && (
                <p className="t-small t-2 ai-side-note">
                  書く範囲：スタブと空きのみ。人が書いた行は変更しません。変更が必要な場合は提案として出します。
                </p>
              )}
            </section>
          )}
          {setupBanner}
          <div className="ai-run-scroll">
            {tasksSettingsProblem !== null && (
              <p className="notice notice-warn">
                {tasksSettingsProblem}
                。直すか消すまで、AIの実行と端末設定の保存はできません。
              </p>
            )}
            {chooseError !== null && (
              <p className="notice notice-warn">{chooseError}</p>
            )}
            {taskBlocked !== null && (
              <p className="notice notice-warn">{taskBlocked}</p>
            )}
            {kind === "character" ? (
              <CharacterWorkbench
                task={task}
                scenes={scenes}
                settingsVersion={workbench.settingsVersion}
                characterDev={workbench.characterDev}
                store={workbench.characterDevStore}
                onOpenLocation={workbench.onOpenLocation}
                onOpenEntry={workbench.onOpenEntry}
                onOpenPlot={workbench.onOpenPlot}
              />
            ) : kind === "plot" ? (
              <PlotWorkbench
                summary={workbench.summary}
                sessionId={workbench.sessionId}
                chapters={plot.chapters}
                dirtyChapters={workbench.dirtyChapters}
                plotVersion={workbench.plotVersion}
                settingsVersion={workbench.settingsVersion}
                plotAi={workbench.plotAi}
                adoptedSkeleton={workbench.adoptedSkeleton}
                onMarkAdoptedSkeleton={workbench.onMarkAdoptedSkeleton}
                onPlotWritten={workbench.onPlotWritten}
                onIdeasWritten={workbench.onIdeasWritten}
                onStoryWritten={workbench.onStoryWritten}
                onOpenScene={workbench.onOpenScene}
                onOpenPlot={workbench.onOpenPlot}
                findingFix={findingFix}
              />
            ) : kind === "brainstorm" ? (
              <div className="ai-workbench">
                <div className="ai-workbench-target">
                  <span className="t-small t-2">
                    作品全体に向けたアイデア候補を出し、選んだ候補をアイデアメモ（未整理）として追加します。
                  </span>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={workbench.onOpenConcept}
                  >
                    企画で開く
                  </button>
                </div>
                <div className="ai-workbench-panel">
                  <IdeaBrainstorm ai={workbench.brainstorm} />
                </div>
              </div>
            ) : kind === "translation" ? (
              <TranslationWorkbench
                info={info}
                scenes={scenes}
                chapters={plot.chapters}
                selectedScene={scene}
                onSelectScene={setScene}
                requestedLang={requestedLang}
                requestedLangSeq={requestedLangSeq}
                dirtyChapters={workbench.dirtyChapters}
                sessionId={workbench.sessionId ?? null}
                openSeq={workbench.openSeq ?? 0}
                savedVersion={workbench.savedVersion ?? 0}
                notesVersion={workbench.notesVersion ?? 0}
                batch={wave2?.translateBatch ?? null}
                connections={connections}
                roles={wave2?.roles ?? []}
                activeConnection={activeConnection}
                onChooseConnection={onChooseConnection}
                running={running}
                result={results.get(task.id)}
                onPrepare={onPrepare}
                onRun={onRun}
                onCancel={onCancel}
                onOpenScene={workbench.onOpenScene}
                onProductionMutated={workbench.onProductionMutated}
                onLaunchCompare={
                  wave2 !== undefined
                    ? (req) => {
                        wave2.compare.dismissConfirm();
                        setContextCompareReq(req);
                        setMode("compare");
                      }
                    : undefined
                }
              />
            ) : kind === "acting_notes" ? (
              <ActingNotesWorkbench
                info={info}
                scenes={scenes}
                selectedScene={scene}
                onSelectScene={setScene}
                dirtyChapters={workbench.dirtyChapters}
                sessionId={workbench.sessionId ?? null}
                connections={connections}
                roles={wave2?.roles ?? []}
                activeConnection={activeConnection}
                onChooseConnection={onChooseConnection}
                running={running}
                result={results.get(task.id)}
                onPrepare={onPrepare}
                onRun={onRun}
                onCancel={onCancel}
                onOpenScene={workbench.onOpenScene}
                onProductionMutated={workbench.onProductionMutated}
                onLaunchCompare={
                  wave2 !== undefined
                    ? (req) => {
                        wave2.compare.dismissConfirm();
                        setContextCompareReq(req);
                        setMode("compare");
                      }
                    : undefined
                }
              />
            ) : task.level === "auto" ? (
              <AutoPanel
                key={task.id}
                info={info}
                checks={tasks.filter((t) => task.checks.includes(t.task.id))}
                scenes={scenes}
                run={autoRun}
                result={autoResult}
                error={autoError}
                busy={isRunning || autoRun !== null || choosing}
                blocked={blocked}
                branches={branches}
                onRun={onRunAuto}
                onCancel={onCancelAuto}
                onDiff={onBranchDiff}
                onMerge={onBranchMerge}
                onDelete={onBranchDelete}
                stageTasks={{
                  concept:
                    tasks.find(
                      (t) =>
                        t.task.id === "draft_concept" &&
                        t.task.output === "concept",
                    ) ?? null,
                  entries:
                    tasks.find(
                      (t) =>
                        t.task.id === "draft_entries" &&
                        t.task.output === "entries",
                    ) ?? null,
                }}
                fieldDecisions={fieldDecisions}
                onAdoptField={onAdoptField}
                onRejectField={onRejectField}
                onCreatePendingEntry={onCreatePendingEntry}
                unreadGate={reviewSummary?.gate ?? null}
                reviewError={reviewError}
                onJumpFirstUnread={onJumpFirstUnread}
                requestedFile={requestedFile}
                requestedFileSeq={requestedFileSeq}
              />
            ) : (
              <>
                {(sceneNeeded || navTarget !== null) && (
                  <div className="ai-workbench-target">
                    {sceneNeeded && (
                      <label className="ai-scene-select">
                        <span>対象のシーン</span>
                        <select
                          className="select"
                          value={scene ?? ""}
                          onChange={(e) =>
                            setScene(
                              e.target.value === "" ? null : e.target.value,
                            )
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
                    )}
                    {navTarget === "scene" && (
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={selectedSceneSummary === undefined}
                        onClick={() => {
                          if (selectedSceneSummary !== undefined) {
                            workbench.onOpenScene(selectedSceneSummary);
                          }
                        }}
                      >
                        本文で開く
                      </button>
                    )}
                    {navTarget === "concept" && (
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={workbench.onOpenConcept}
                      >
                        企画で開く
                      </button>
                    )}
                    {navTarget === "bible" && (
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() => workbench.onOpenEntry("")}
                      >
                        設定DBで開く
                      </button>
                    )}
                    {navTarget === "flow" && (
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={workbench.onOpenFlow}
                      >
                        フローで開く
                      </button>
                    )}
                  </div>
                )}
                {skeleton && (
                  <div className="ai-skeleton-target">
                    <label className="ai-scene-select">
                      <span>対象のルート</span>
                      <input
                        type="text"
                        value={route}
                        list="ai-route-names"
                        placeholder="例：紬"
                        onChange={(e) => setRoute(e.target.value)}
                      />
                      <datalist id="ai-route-names">
                        {routeNames(scenes).map((r) => (
                          <option key={r} value={r} />
                        ))}
                      </datalist>
                    </label>
                    <label className="ai-scene-select">
                      <span>書く章</span>
                      <select
                        value={chapter}
                        onChange={(e) => setChapter(e.target.value)}
                      >
                        {plot.chapters.map((c) => (
                          <option key={c} value={c}>
                            {c}
                          </option>
                        ))}
                        <option value={NEW_CHAPTER}>新しい章を作る…</option>
                      </select>
                    </label>
                    {chapter === NEW_CHAPTER && (
                      <label className="ai-scene-select">
                        <span>新しい章の名前</span>
                        <input
                          type="text"
                          value={newChapter}
                          placeholder="例：route_tsumugi.scn"
                          onChange={(e) => setNewChapter(e.target.value)}
                        />
                      </label>
                    )}
                    <p className="context-faint ai-scope-note">
                      足すのはスタブのシーン（見出し、summary・route、選択肢とジャンプ）だけで、今あるシーンは変えません。足したシーンは
                      status: ai-draft
                      になります。入口の辺は、フロー図で引きます。
                    </p>
                  </div>
                )}
                {standaloneGuide !== null && (
                  <p className="notice">{standaloneGuide}</p>
                )}
                <div className="ai-run-actions">
                  {thisRunning ? (
                    <>
                      <span className="ai-test-state" role="status">
                        実行中 · {progressText(running)}
                      </span>
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={onCancel}
                      >
                        取り消す
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="btn"
                      disabled={
                        blocked !== null ||
                        standaloneGuide !== null ||
                        choosing ||
                        isRunning ||
                        confirming ||
                        (sceneNeeded && scene === null) ||
                        skeletonMissing ||
                        task.context.some(
                          (c) =>
                            c.kind === "target_entry" ||
                            c.kind === "impact_scope",
                        ) ||
                        task.output === "plot" ||
                        task.output === "plot_candidates" ||
                        task.output === "field_candidates" ||
                        task.output === "entry_questions" ||
                        task.output === "dialogue" ||
                        task.output === "impact_findings" ||
                        shown?.assembled.problem != null
                      }
                      title={standaloneGuide ?? blocked ?? undefined}
                      onClick={() => {
                        if (mustConfirm) {
                          setConfirming(true);
                          if (shown === null) prepare();
                        } else runNow();
                      }}
                    >
                      <AiMark locked={connectionBlocked !== null} />
                      実行
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={
                      standaloneGuide !== null ||
                      choosing ||
                      preparing ||
                      (sceneNeeded && scene === null) ||
                      task.context.some(
                        (c) =>
                          c.kind === "target_entry" ||
                          c.kind === "impact_scope",
                      ) ||
                      task.output === "field_candidates" ||
                      task.output === "entry_questions" ||
                      task.output === "dialogue" ||
                      task.output === "impact_findings"
                    }
                    onClick={prepare}
                  >
                    送信内容を見る
                  </button>
                  {isRunning && !thisRunning && (
                    <span className="context-faint">
                      ほかのタスクを実行しています
                    </span>
                  )}
                </div>
                <StreamingPreview
                  running={thisRunning ? running : null}
                  output={task.output}
                />
                {prepareError !== null && (
                  <p className="notice notice-warn">{prepareError}</p>
                )}
                {shown !== null && (
                  <section className="ai-prepared" aria-label="送信内容">
                    <p className="export-info">
                      {estimateText(shown.assembled)}
                    </p>
                    {shown.assembled.problem !== null && (
                      <p className="notice notice-warn">
                        {shown.assembled.problem}
                      </p>
                    )}
                    {trimmedText(shown.assembled).map((t) => (
                      <p key={t} className="context-faint ai-prepared-note">
                        {t}
                      </p>
                    ))}
                    {shown.assembled.notes.map((n) => (
                      <p key={n} className="context-faint ai-prepared-note">
                        {n}
                      </p>
                    ))}
                    {shown.connection.structured && (
                      <p className="context-faint ai-prepared-note">
                        {STRUCTURED_NOTE}
                      </p>
                    )}
                    {effortNote(shown.connection.effort) !== null && (
                      <p className="context-faint ai-prepared-note">
                        {effortNote(shown.connection.effort)}
                      </p>
                    )}
                    {confirming && shown.assembled.problem === null && (
                      <div className="ai-confirm">
                        <p>
                          クラウド（{shown.connection.name} ·{" "}
                          {shown.connection.model}
                          ）へ次の内容を送ります。
                        </p>
                        {supportsJsonRepair(task.output) && (
                          <p className="context-faint ai-prepared-note">
                            {AUTO_REPAIR_CONFIRM_NOTE}
                          </p>
                        )}
                        <div className="ai-actions">
                          <button
                            type="button"
                            className="btn btn-primary"
                            onClick={runNow}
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
                      </div>
                    )}
                    <details open={confirming}>
                      <summary>指示（system）と依頼（user）</summary>
                      <pre className="ai-preview">{shown.assembled.system}</pre>
                      <pre className="ai-preview">{shown.assembled.user}</pre>
                    </details>
                  </section>
                )}
                {confirming && shown === null && preparing && (
                  <p className="context-faint">送信内容を組み立てています…</p>
                )}
                {result !== undefined && !thisRunning && (
                  <section className="ai-result" aria-label="結果">
                    <h2 className="h2 ai-section-head">
                      結果{result.scene !== null ? `（${result.scene}）` : ""}
                    </h2>
                    {result.kind === "failed" && (
                      <p className="notice notice-warn">{result.message}</p>
                    )}
                    {result.kind === "cancelled" && (
                      <p className="context-faint">取り消しました。</p>
                    )}
                    {result.kind === "ok" && (
                      <>
                        <p className="context-faint">{result.tokens}</p>
                        {result.written !== null && (
                          <p
                            className={
                              result.wroteOk ? "notice" : "notice notice-warn"
                            }
                          >
                            {result.written}
                          </p>
                        )}
                        {result.notes.map((n) => (
                          <p key={n} className="context-faint ai-prepared-note">
                            {n}
                          </p>
                        ))}
                        {result.fields.map((written) => (
                          <FieldProposals
                            key={written.file}
                            written={written}
                            run={result.run}
                            decisions={fieldDecisions}
                            onAdopt={(p) =>
                              onAdoptField(
                                result.run,
                                p,
                                written,
                                task.id,
                                result.model,
                              )
                            }
                            onReject={(p) => onRejectField(result.run, p)}
                          />
                        ))}
                        {result.pendingEntries !== undefined &&
                          result.pendingEntries.length > 0 && (
                            <PendingEntriesPanel
                              entries={result.pendingEntries}
                              onCreate={
                                onCreatePendingEntry === undefined
                                  ? undefined
                                  : (entry) =>
                                      onCreatePendingEntry(
                                        entry,
                                        task.id,
                                        result.model,
                                        result.request ?? null,
                                      )
                              }
                            />
                          )}
                        {skeleton &&
                          !result.wroteOk &&
                          result.skeleton.length > 0 &&
                          skeletonTarget !== undefined && (
                            <div className="ai-actions">
                              <span className="context-faint">
                                骨格 {result.skeleton.length}シーン（
                                {result.skeleton.map((s) => s.id).join("、")}）
                              </span>
                              <button
                                type="button"
                                className="btn btn-sm"
                                disabled={skeletonMissing || isRunning}
                                onClick={() =>
                                  onRewriteSkeleton(info, skeletonTarget)
                                }
                              >
                                書く章を直して書き直す（LLM を呼ばずに）
                              </button>
                            </div>
                          )}
                        {task.output === "summary" &&
                          (result.summary === null ? (
                            <p className="notice notice-warn">
                              要約を読めませんでした。
                            </p>
                          ) : (
                            <div className="export-info">
                              <p className="ai-summary">{result.summary}</p>
                              <p className="context-faint">
                                {result.summaryProblem === null
                                  ? "要約のキャッシュ（.cache/summaries.json）に入れました。要約を使うタスクの文脈に入ります。"
                                  : result.summaryProblem}
                              </p>
                            </div>
                          ))}
                        {task.output === "diff" && (
                          <>
                            <ProposalPanel
                              set={{
                                id: `run-${result.run}`,
                                label: task.name,
                                task: task.id,
                                model: result.model,
                                proposals: result.proposals,
                              }}
                              version={textVersion}
                              onAdopt={onAdopt}
                              onGoTo={onGoToProposal}
                              rejected={
                                rejected.get(`run-${result.run}`) ?? NO_REJECTED
                              }
                              onToggleReject={onToggleReject}
                            />
                            {result.proposals.length > 0 && (
                              <RefineBar
                                runner={standardTaskRunner}
                                scene={result.scene}
                                baseRequestKey={`${task.id}:${result.scene ?? ""}`}
                                options={proposalsRefineOptions(
                                  result.proposals,
                                )}
                                refineError={result.refineError ?? null}
                                disabledReason={
                                  isRunning
                                    ? "ほかのタスクを実行しています"
                                    : null
                                }
                              />
                            )}
                          </>
                        )}
                        {task.output === "draft" &&
                          (() => {
                            const draftLines = result.draftLines ?? [];
                            const draftOptions =
                              draftLinesRefineOptions(draftLines);
                            const draftText = draftLines.join("\n");
                            const resultScene =
                              result.scene !== null
                                ? scenes.find((s) => s.id === result.scene)
                                : undefined;
                            const snap =
                              resultScene !== undefined
                                ? stubSnapshots?.get(
                                    `${resultScene.file}\u0000${resultScene.id}`,
                                  )
                                : undefined;
                            if (draftOptions.length === 0) return null;
                            return (
                              <>
                                {draftFeedback !== null && (
                                  <p
                                    className={
                                      draftFeedback.ok
                                        ? "notice"
                                        : "notice notice-warn"
                                    }
                                  >
                                    {draftFeedback.message}
                                  </p>
                                )}
                                {result.refined === true && (
                                  <div className="ai-draft-preview">
                                    <pre className="char-dev-dialogue-text">
                                      {draftText}
                                    </pre>
                                    <div className="ai-actions">
                                      {snap !== undefined &&
                                        onReplaceDraft !== undefined &&
                                        result.scene !== null && (
                                          <button
                                            type="button"
                                            className="btn btn-sm btn-primary"
                                            disabled={
                                              draftReplaceBusy ||
                                              draftReplaceBlockedReason !== null
                                            }
                                            title={
                                              draftReplaceBlockedReason ??
                                              undefined
                                            }
                                            onClick={async () => {
                                              if (
                                                result.scene === null ||
                                                draftReplaceBlockedReason !==
                                                  null
                                              )
                                                return;
                                              setDraftReplaceBusy(true);
                                              const res = await onReplaceDraft(
                                                result.scene,
                                                draftLines,
                                                task.id,
                                                result.model,
                                              );
                                              setDraftReplaceBusy(false);
                                              setDraftFeedback({
                                                ok: res.ok,
                                                message: res.message,
                                              });
                                              if (
                                                res.ok &&
                                                res.changes.length > 0
                                              ) {
                                                setDraftUndo({
                                                  sceneId: result.scene,
                                                  run: result.run,
                                                  changes: res.changes,
                                                  priorLineProvenance:
                                                    res.priorLineProvenance,
                                                  beforeSnapshot:
                                                    res.beforeSnapshot,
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
                                              setDraftFeedback({
                                                ok: true,
                                                message:
                                                  "リファイン案をコピーしました",
                                              }),
                                            );
                                        }}
                                      >
                                        コピー
                                      </button>
                                      {draftUndo !== null &&
                                        draftUndo.sceneId === result.scene &&
                                        draftUndo.run === result.run &&
                                        onUndoStoryChanges !== undefined && (
                                          <button
                                            type="button"
                                            className="btn btn-sm"
                                            disabled={
                                              draftReplaceBusy ||
                                              draftReplaceBlockedReason !== null
                                            }
                                            onClick={async () => {
                                              setDraftReplaceBusy(true);
                                              const err =
                                                await onUndoStoryChanges(
                                                  draftUndo.changes,
                                                  draftUndo.priorLineProvenance,
                                                  undefined,
                                                  draftUndo.beforeSnapshot !==
                                                    undefined
                                                    ? {
                                                        restoreStubSnapshot:
                                                          draftUndo.beforeSnapshot,
                                                      }
                                                    : undefined,
                                                );
                                              setDraftReplaceBusy(false);
                                              if (err === null) {
                                                setDraftUndo(null);
                                                setDraftFeedback({
                                                  ok: true,
                                                  message:
                                                    "下書きの置き換えを元に戻しました",
                                                });
                                              } else {
                                                setDraftFeedback({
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
                                <RefineBar
                                  runner={standardTaskRunner}
                                  scene={result.scene}
                                  baseRequestKey={`${task.id}:${result.scene ?? ""}`}
                                  options={draftOptions}
                                  stubBaseSceneText={
                                    snap?.stubBeforeSceneText ?? null
                                  }
                                  refineError={result.refineError ?? null}
                                  disabledReason={
                                    isRunning
                                      ? "ほかのタスクを実行しています"
                                      : null
                                  }
                                  placeholder="一言足して下書きを作り直す（例：もう少し緊張感を高める）"
                                />
                              </>
                            );
                          })()}
                        {task.output === "proposals" && (
                          <BranchProposals
                            result={result}
                            scenes={scenes}
                            hidden={plot.branchHidden}
                            onAdopt={(proposal, key, model) =>
                              plot.onAdoptBranch(proposal, key, model, task.id)
                            }
                            onReject={plot.onRejectBranch}
                          />
                        )}
                        {task.output === "ideas" && (
                          <div className="export-info">
                            <p>
                              分類案 {result.ideas.length}
                              件。企画の画面の「AIの問い返し」で、メモに適用します。
                            </p>
                            <ul className="ai-idea-list">
                              {result.ideas.map((s) => (
                                <li key={s.file}>
                                  <code>{s.file}</code>
                                  {s.status !== null && ` → ${s.status}`}
                                  {s.tags.length > 0 &&
                                    `（タグ：${s.tags.join("・")}）`}
                                  {s.reason !== null && `：${s.reason}`}
                                </li>
                              ))}
                            </ul>
                          </div>
                        )}
                        {task.output === "idea_candidates" && (
                          <div className="export-info">
                            <p>
                              候補 {result.ideaCandidates.length}
                              件。企画の画面の「ネタ出し」で選んで、メモにします（方向性もそこで書きます）。
                            </p>
                            <ul className="ai-idea-list">
                              {result.ideaCandidates.map((c, i) => (
                                // biome-ignore lint/suspicious/noArrayIndexKey: 候補は回の中で順番が変わらない
                                <li key={i}>
                                  {c.title !== "" && (
                                    <strong>{c.title}：</strong>
                                  )}
                                  {c.body}
                                </li>
                              ))}
                            </ul>
                          </div>
                        )}
                        {task.output === "field_candidates" && (
                          <div className="export-info">
                            <p>
                              設定の案 {(result.fieldCandidates ?? []).length}
                              件。設定DBのキャラクター画面の「キャラ深掘りAI」から項目ごとに採用できます。
                            </p>
                            <ul className="ai-idea-list">
                              {(result.fieldCandidates ?? []).map((c, i) => (
                                // biome-ignore lint/suspicious/noArrayIndexKey: 案は回の中で順番が変わらない
                                <li key={i}>
                                  <strong>{c.label}</strong>（
                                  {c.fields.map((f) => f.key).join("・")}）
                                </li>
                              ))}
                            </ul>
                          </div>
                        )}
                        {task.output === "entry_questions" && (
                          <div className="export-info">
                            <p>
                              質問 {(result.entryQuestions ?? []).length}
                              問。設定DBのキャラクター画面の「キャラ深掘りAI」で回答して更新案を作れます。
                            </p>
                            <ul className="ai-idea-list">
                              {(result.entryQuestions ?? []).map((q, i) => (
                                // biome-ignore lint/suspicious/noArrayIndexKey: 質問は回の中で順番が変わらない
                                <li key={i}>{q.question}</li>
                              ))}
                            </ul>
                          </div>
                        )}
                        {task.output === "dialogue" && (
                          <div className="export-info">
                            {result.dialogue !== null &&
                            result.dialogue !== undefined ? (
                              <>
                                <p>
                                  試し掛け合い。設定DBのキャラクター画面の「キャラ深掘りAI」から口調・口癖への抽出やメモ保存ができます。
                                </p>
                                <pre className="char-dev-dialogue-text">
                                  {result.dialogue}
                                </pre>
                              </>
                            ) : (
                              <p className="notice notice-warn">
                                掛け合いの本文を読み取れませんでした。
                              </p>
                            )}
                          </div>
                        )}
                        {task.output === "impact_findings" && (
                          <div className="export-info">
                            <p>
                              影響範囲スキャンの指摘{" "}
                              {(result.impactFindings ?? []).length}
                              件。設定DBの「深掘りAI →
                              影響確認」から修正案生成・該当箇所への移動・メモ保存ができます。
                            </p>
                            {(result.impactFindings ?? []).length > 0 && (
                              <ul className="ai-idea-list">
                                {(result.impactFindings ?? []).map((f, i) => (
                                  // biome-ignore lint/suspicious/noArrayIndexKey: 指摘は回の中で順番が変わらない
                                  <li key={i}>
                                    <strong>{f.target_label}</strong>：
                                    {f.message}
                                  </li>
                                ))}
                              </ul>
                            )}
                          </div>
                        )}
                        {task.output === "continuation_candidates" && (
                          <div className="export-info">
                            <p>
                              続きの候補{" "}
                              {(result.continuationCandidates ?? []).length}
                              方向。本文画面の右パネル「AI
                              支援」からカーソル位置へそのまま挿入できます。
                            </p>
                            {(result.continuationCandidates ?? []).length >
                              0 && (
                              <div className="char-dev-cards-grid">
                                {(result.continuationCandidates ?? []).map(
                                  (c, i) => (
                                    <article
                                      // biome-ignore lint/suspicious/noArrayIndexKey: 案は回の中で順番が変わらない
                                      key={i}
                                      className="char-dev-candidate"
                                    >
                                      <strong>{c.label}</strong>
                                      {c.reason !== null && (
                                        <p className="t-caption t-2">
                                          {c.reason}
                                        </p>
                                      )}
                                      <pre className="char-dev-dialogue-text">
                                        {c.text}
                                      </pre>
                                    </article>
                                  ),
                                )}
                              </div>
                            )}
                          </div>
                        )}
                        {task.output === "findings" &&
                          resultFindings.length === 0 && (
                            <p
                              className={
                                result.unread.length > 0
                                  ? "notice notice-warn"
                                  : "context-empty"
                              }
                            >
                              {result.unread.length > 0
                                ? "応答から指摘を読めませんでした（下の読めなかった応答を確認してください）。"
                                : "指摘はありません（閉じた指摘は出しません）。"}
                            </p>
                          )}
                        {resultFindings.map((r) => (
                          <div key={r.id} className="ai-finding-card">
                            <span>
                              <span
                                className={`ai-severity ${r.finding.severity}`}
                              >
                                {SEVERITY_LABEL[r.finding.severity]}
                              </span>
                              {r.finding.line !== null && (
                                <span className="context-mono">
                                  {" "}
                                  ^{r.finding.line}{" "}
                                </span>
                              )}
                              {r.finding.line === null &&
                                r.finding.scene !== null && (
                                  <span className="context-mono">
                                    {" "}
                                    {r.finding.scene}{" "}
                                  </span>
                                )}
                              {r.finding.message}
                              {r.finding.unresolved && (
                                <span className="context-faint">
                                  （本文に無い行ID・シーンです）
                                </span>
                              )}
                            </span>
                            <div className="ai-finding-actions">
                              <button
                                type="button"
                                className="btn btn-sm"
                                disabled={
                                  r.finding.file === null ||
                                  r.finding.span === null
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
                                const sceneIdForFinding =
                                  r.finding.scene ?? result.scene;
                                const findingSceneSummary =
                                  sceneIdForFinding === null
                                    ? null
                                    : (scenes.find(
                                        (s) => s.id === sceneIdForFinding,
                                      ) ?? null);
                                const fixPlan = optionsForAiFinding({
                                  task: r.task,
                                  finding: r.finding,
                                  sceneSummary: findingSceneSummary,
                                });
                                return (
                                  <FindingFixDrawer
                                    findingKey={`ai:${r.id}`}
                                    originKind="finding_fix"
                                    options={fixPlan.options}
                                    blockedReason={fixPlan.blockedReason}
                                    fixAi={findingFix}
                                  />
                                );
                              })()}
                          </div>
                        ))}
                        {result.unread.length > 0 && (
                          <details>
                            <summary>
                              応答のうち読めなかった行（{result.unread.length}
                              行）
                            </summary>
                            <pre className="ai-preview">
                              {result.unread.join("\n")}
                            </pre>
                          </details>
                        )}
                      </>
                    )}
                  </section>
                )}
                {task.output === "summary" && (
                  <SyncPanel
                    key={task.id}
                    info={info}
                    chapters={plot.chapters}
                    drift={plot.drift}
                    pending={plot.driftPending}
                    driftError={plot.driftError}
                    hidden={plot.driftHidden}
                    running={plot.summarizeRun}
                    busy={isRunning || choosing}
                    result={plot.summarizeResult}
                    error={plot.summarizeError}
                    onSummarize={(file, confirmed) =>
                      plot.onSummarize(task.id, file, confirmed)
                    }
                    onCancel={plot.onCancelSummarize}
                    onAdopt={plot.onAdoptDrift}
                    onReject={plot.onRejectDrift}
                  />
                )}
              </>
            )}
          </div>
        </main>
      )}
    </div>
  );
}
