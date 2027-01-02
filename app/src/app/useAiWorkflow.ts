import {
  type Dispatch,
  type RefObject,
  type SetStateAction,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type {
  DraftAdoptOutcome,
  IdeasAdoptOutcome,
  SkeletonAdoptOutcome,
  SummaryAdoptOutcome,
} from "../ai/adoptTypes.ts";
import type { FieldDecision } from "../ai/FieldProposals.tsx";
import {
  entriesWrittenText,
  fieldProposalKey,
  fieldsWrittenText,
} from "../ai/fields.ts";
import {
  type AutoRun,
  applyAutoEvent,
  type FindingRecord,
  findingLines,
  findingOffset,
  type HistoryEntry,
  historyStatus,
  isSkeleton,
  mergeFindings,
  mergeManyFindings,
  type PreviewMode,
  type ProposalSet,
  plotRequestRoute,
  plotWrittenText,
  proposalsByFile,
  type RunOrigin,
  type RunResult,
  type RunState,
  type SkeletonTarget,
  type StubDraftSnapshot,
  type SummarizeRun,
  shouldDeferRepairedAutoWrite,
  tokensText,
  type WritePolicy,
} from "../ai/model.ts";
import {
  extractRefineTargetLineId,
  mergeRefinedActingNotes,
  mergeRefinedTranslations,
} from "../ai/production.ts";
import { extractSceneSlice } from "../ai/refineFormat.ts";
import {
  applyStreamProgress,
  initialStreamState,
  type StreamPreviewState,
} from "../ai/streaming.ts";
import {
  addAiIdeas,
  adoptBranchProposal,
  adoptFieldProposal,
  adoptProposals,
  aiBranches,
  appendConceptEnding,
  applyW406Quickfix,
  cancelAi,
  createAiEntryOnly,
  onAiAutoProgress,
  onAiDraftWritten,
  onAiRunProgress,
  onAiSummarizeProgress,
  previewConceptDraft,
  previewEntriesDraft,
  proposalFiles as readProposalFiles,
  replaceAiDraft,
  restoreBibleFiles,
  restoreFiles,
  restoreSceneSummaryCache,
  runAiAuto,
  runAiSummarize,
  runAiTask,
  setSceneSummary,
  summaryDrift,
  undoCreatedEntry,
  writeAiDraft,
  writeAiSkeleton,
  writeConceptDraft,
  writeEntriesDraft,
  writePlotDraft,
} from "../core/api.ts";
import type {
  AiBranches,
  AiProposalFile,
  AiProposalView,
  AiTaskInfo,
  AssistData,
  AutoResult,
  AutoStages,
  BranchProposal,
  CachedSummary,
  ConceptDraft,
  EntriesDraft,
  EntryDraft,
  FieldProposal,
  FieldsWritten,
  FileChange,
  IdeaCandidate,
  IrDiagnostic,
  PlotWriteResult,
  PriorFieldProvenance,
  PriorLineProvenance,
  SettingsWrittenExtra,
  SkeletonScene,
  SummarizeResult,
  Summary,
  SummaryDrift,
  W406QuickfixMode,
} from "../core/types.ts";
import type { Analysis, Focus } from "../editor/Editor.tsx";
import { locateLine } from "../preview/locate.ts";
import type { Screen } from "../shell/LeftBar.tsx";
import {
  analysisFor,
  type Conflict,
  type LatestRef,
  type ProjectView,
  type ReplaceTextFn,
  type ShowSummaryFn,
  type WhenIdleFn,
  type Written,
  withFile,
  withoutFiles,
} from "./helpers.ts";

export interface UseAiWorkflowOptions {
  readonly projectRoot: string | null;
  readonly screen: Screen;
  readonly openSeq: number;
  readonly savedVersion: number;
  readonly buffers: RefObject<Map<string, string>>;
  readonly saved: RefObject<Map<string, string>>;
  readonly mergeBases: RefObject<Map<string, string>>;
  readonly latest: LatestRef;
  readonly aiRun: RefObject<number>;
  readonly replaceText: ReplaceTextFn;
  readonly showSummary: ShowSummaryFn;
  readonly whenIdle: WhenIdleFn;
  readonly onSettingsWritten: (
    result: {
      readonly assist: AssistData;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    } & SettingsWrittenExtra,
  ) => void;
  readonly setProject: Dispatch<SetStateAction<ProjectView | null>>;
  readonly setScreen: Dispatch<SetStateAction<Screen>>;
  readonly setCurrentFile: Dispatch<SetStateAction<string | null>>;
  readonly setAnalysis: Dispatch<SetStateAction<Analysis | null>>;
  readonly setFocus: Dispatch<SetStateAction<Focus | null>>;
  readonly setDirty: Dispatch<SetStateAction<ReadonlySet<string>>>;
  readonly setConflicts: Dispatch<
    SetStateAction<ReadonlyMap<string, Conflict>>
  >;
  readonly setSavedVersion: Dispatch<SetStateAction<number>>;
  readonly setSettingsVersion: Dispatch<SetStateAction<number>>;
  readonly setPlotVersion: Dispatch<SetStateAction<number>>;
  /** AI 別ウィンドウ等で、メイン画面に未保存変更がある章への本文書き込みを全面禁止する（T5-17）。 */
  readonly blockDirtyStoryWrites?: boolean;
}

/** AI タスク実行・提案採用・下書き・プロット支援・要約・自律実行・AIブランチ（T3-7〜T3-10・T4-4〜T4-6）。 */
export function useAiWorkflow(opts: UseAiWorkflowOptions) {
  const {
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
    blockDirtyStoryWrites = false,
  } = opts;

  const sessionKey = `${projectRoot ?? ""}\u0000${openSeq}`;
  const sessionKeyRef = useRef(sessionKey);
  sessionKeyRef.current = sessionKey;

  /** 走っている AI タスクの実行と、その回の番号（結果を受け取る回）。 */
  const [aiRunState, setAiRunState] = useState<RunState | null>(null);
  const taskRun = useRef<number | null>(null);
  const streamStateRef = useRef<StreamPreviewState>(initialStreamState());
  /** 走っている実行のタスク・対象・発生元・リファイン有無（取り消し時の格納先分離・直前有効案保持。T6-05・T6-06）。 */
  const taskRunTarget = useRef<{
    task: string;
    scene: string | null;
    origin: RunOrigin;
    isRefine: boolean;
  } | null>(null);
  /** タスクごとの最後の結果、実行の履歴、AIの指摘（この画面を開いている間だけ持つ）。 */
  const [aiResults, setAiResults] = useState<ReadonlyMap<string, RunResult>>(
    () => new Map(),
  );
  const aiResultsRef = useRef(aiResults);
  aiResultsRef.current = aiResults;
  /** 指摘・検証診断からの 1 クリック修正結果（`findingKey`/`diagnosticKey` 単位で通常 `aiResults` と完全分離。T6-06、D103）。 */
  const [findingFixResults, setFindingFixResults] = useState<
    ReadonlyMap<string, RunResult>
  >(() => new Map());
  /** スタブ下書き初回書込時の不変スナップショット（`file\0scene` 単位。連鎖リファイン置換用。T6-05、D103）。 */
  const [stubSnapshots, setStubSnapshots] = useState<
    ReadonlyMap<string, StubDraftSnapshot>
  >(() => new Map());
  const stubSnapshotsRef = useRef(stubSnapshots);
  stubSnapshotsRef.current = stubSnapshots;
  const [aiHistory, setAiHistory] = useState<readonly HistoryEntry[]>([]);
  const [aiFindings, setAiFindings] = useState<readonly FindingRecord[]>([]);
  /** 外部のAIエージェントが置いた提案（`ai/proposals/*.md`。T3-8）と、外部で変わった回数。 */
  const [aiProposalFiles, setAiProposalFiles] = useState<
    readonly AiProposalFile[]
  >([]);
  const [proposalsVersion, setProposalsVersion] = useState(0);
  /** 自律の実行（T3-9）：走っている回、最後の結果、AI のブランチ。 */
  const [aiAutoRun, setAiAutoRun] = useState<AutoRun | null>(null);
  const [aiAutoResult, setAiAutoResult] = useState<
    (AutoResult & { readonly run: number }) | null
  >(null);
  const [aiAutoError, setAiAutoError] = useState<string | null>(null);
  const [aiBranchState, setAiBranchState] = useState<AiBranches | null>(null);
  const [branchesVersion, setBranchesVersion] = useState(0);
  /** 走っている自律の回の番号（取り消しに使う）。 */
  const autoRunning = useRef<number | null>(null);
  /** 却下した提案（まとまりの id ごと。画面を切り替えても残す）。 */
  const [rejectedProposals, setRejectedProposals] = useState<
    ReadonlyMap<string, ReadonlySet<number>>
  >(() => new Map());
  /**
   * プロットとフローへの支援（T3-10）：採用・却下した分岐案、適用した・閉じた分類案、却下した要約のずれ、要約の
   * ずれ、章の要約の作り直し、ほかの画面からAI実行の画面で開くタスク。
   */
  const [branchHidden, setBranchHidden] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [ideaHidden, setIdeaHidden] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [driftHidden, setDriftHidden] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [drift, setDrift] = useState<readonly SummaryDrift[] | null>(null);
  const [driftPending, setDriftPending] = useState<
    Readonly<Record<string, number>>
  >({});
  const [driftError, setDriftError] = useState<string | null>(null);
  const [driftVersion, setDriftVersion] = useState(0);
  const [summarizeRun, setSummarizeRun] = useState<SummarizeRun | null>(null);
  const [summarizeResult, setSummarizeResult] =
    useState<SummarizeResult | null>(null);
  const [summarizeError, setSummarizeError] = useState<string | null>(null);
  const summarizing = useRef<number | null>(null);
  const [aiScreenRequest, setAiScreenRequest] = useState<{
    readonly task: string;
    readonly scene?: string | null;
    readonly file?: string | null;
    readonly lang?: string | null;
    readonly seq: number;
  } | null>(null);
  /** 企画書・エントリの下書きの案の決め方（採用・却下。画面の中だけ。T4-4）。 */
  const [fieldDecisions, setFieldDecisions] = useState<
    ReadonlyMap<string, FieldDecision>
  >(() => new Map());
  /** 設定DBと企画の画面で閉じた下書きの結果の回（AI実行の画面の履歴には残す。T4-27）。 */
  const [hiddenResults, setHiddenResults] = useState<ReadonlySet<number>>(
    () => new Set(),
  );
  const hideResult = useCallback(
    (run: number) => setHiddenResults((s) => new Set(s).add(run)),
    [],
  );

  // 作品を開き直したら（同じフォルダでも）、AI の実行と指摘を忘れる（走っている回は取り消す）。
  useEffect(() => {
    void projectRoot;
    void openSeq;
    if (taskRun.current !== null) void cancelAi(taskRun.current);
    taskRun.current = null;
    taskRunTarget.current = null;
    streamStateRef.current = initialStreamState();
    setAiRunState(null);
    setAiResults(new Map());
    setFindingFixResults(new Map());
    setStubSnapshots(new Map());
    setAiHistory([]);
    setAiFindings([]);
    setRejectedProposals(new Map());
    if (summarizing.current !== null) void cancelAi(summarizing.current);
    summarizing.current = null;
    setSummarizeRun(null);
    setSummarizeResult(null);
    setSummarizeError(null);
    if (autoRunning.current !== null) void cancelAi(autoRunning.current);
    autoRunning.current = null;
    setAiAutoRun(null);
    setAiAutoResult(null);
    setAiAutoError(null);
    setAiScreenRequest(null);
    setBranchHidden(new Set());
    setIdeaHidden(new Set());
    setDriftHidden(new Set());
    setDrift(null);
    setFieldDecisions(new Map());
    setHiddenResults(new Set());
  }, [projectRoot, openSeq]);

  // ウィンドウ閉鎖・アンマウント時に走っている AI 実行を確実にキャンセルする（T5-17）。
  useEffect(() => {
    return () => {
      if (taskRun.current !== null) void cancelAi(taskRun.current);
      if (summarizing.current !== null) void cancelAi(summarizing.current);
      if (autoRunning.current !== null) void cancelAi(autoRunning.current);
    };
  }, []);

  // 実行の進み具合（ストリーミング途中テキスト・思考・自動修復遷移。seq 順序・attempt 切替・64 KiB 上限管理。T6-05）。
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let live = true;
    void onAiRunProgress((p) => {
      if (taskRun.current !== p.run) return;
      const next = applyStreamProgress(streamStateRef.current, p);
      if (next === streamStateRef.current) return;
      streamStateRef.current = next;
      setAiRunState((r) =>
        r !== null && r.run === p.run
          ? {
              ...r,
              attempt: next.attempt,
              phase: next.phase,
              chars: next.chars,
              thinking: next.thinking,
              previewText: next.previewText,
              previewTruncated: next.previewTruncated,
              lastSeq: next.lastSeq,
            }
          : r,
      );
    }).then((u) => {
      if (live) unlisten = u;
      else u();
    });
    return () => {
      live = false;
      unlisten?.();
    };
  }, []);

  /**
   * コアが書いた章の本文（提案の採用、生成の下書き、自律の書き込み）を、エディタと App の本文に入れる。`before` は
   * 書く前にフロントが知っていた本文（エディタがそれと違えば、置き換えを見送って選ばせる）。
   */
  const applyWrittenText = useCallback(
    (
      file: string,
      text: string,
      before: string,
      summary: Summary,
      checks: readonly IrDiagnostic[],
    ) => {
      saved.current.set(file, text);
      buffers.current.set(file, text);
      mergeBases.current.delete(file);
      setDirty((d) => withoutFiles(d, new Set([file])));
      if (file === latest.current.currentFile)
        replaceText(file, text, before, before);
      setSavedVersion((n) => n + 1);
      showSummary(summary, checks);
    },
    [
      buffers,
      latest,
      mergeBases,
      replaceText,
      saved,
      setDirty,
      setSavedVersion,
      showSummary,
    ],
  );

  /** 企画書の下書きを書く（T4-4）。空いている項目にだけ書き、値のある項目は案として返す。 */
  const writeConcept = useCallback(
    async (
      draft: ConceptDraft | null,
      task: string,
      model: string,
    ): Promise<Written> => {
      if (draft === null)
        return { text: "応答から企画書の下書きを読めませんでした", ok: false };
      try {
        const result = await writeConceptDraft(
          draft,
          task,
          model,
          latest.current.project?.sessionId ?? null,
        );
        onSettingsWritten(result);
        setSettingsVersion((n) => n + 1);
        return {
          text: fieldsWrittenText(result.edit),
          ok: result.edit.provenance_problem === null,
          fields: [result.edit],
        };
      } catch (e) {
        return { text: String(e), ok: false };
      }
    },
    [latest, onSettingsWritten, setSettingsVersion],
  );

  /** 企画書下書きを書き込まず、すべて案として返す（確認プレビューと自動修復救済の文言・成否を分離。T6-04・T6-05）。 */
  const previewConcept = useCallback(
    async (
      draft: ConceptDraft | null,
      task: string,
      model: string,
      mode: PreviewMode = "repaired",
    ): Promise<Written> => {
      if (draft === null)
        return { text: "応答から企画書の下書きを読めませんでした", ok: false };
      try {
        const result = await previewConceptDraft(
          draft,
          task,
          model,
          latest.current.project?.sessionId ?? null,
        );
        return {
          text:
            mode === "propose_only"
              ? "確認用の案として表示しています（下の採用ボタンで企画書へ反映できます）"
              : "応答の JSON を自動修復したため、自動書き込みを見送り、下の案として表示しています",
          ok: mode === "propose_only",
          fields: [result.written],
          notes: result.written.notes,
        };
      } catch (e) {
        return { text: String(e), ok: false };
      }
    },
    [latest],
  );

  /** 設定の下書きを書く（T4-5）。`only` があれば、そのエントリにだけ書く。 */
  const writeEntries = useCallback(
    async (
      draft: EntriesDraft | null,
      task: string,
      model: string,
      only: string | null,
    ): Promise<Written> => {
      if (draft === null)
        return { text: "応答から設定の下書きを読めませんでした", ok: false };
      try {
        const result = await writeEntriesDraft(
          draft,
          task,
          model,
          only,
          latest.current.project?.sessionId ?? null,
        );
        onSettingsWritten(result);
        setSettingsVersion((n) => n + 1);
        return {
          text: entriesWrittenText(result.edit),
          ok: result.edit.provenance_problem === null,
          fields: result.edit.files,
          created: result.edit.created,
          notes: result.edit.notes,
        };
      } catch (e) {
        return { text: String(e), ok: false };
      }
    },
    [latest, onSettingsWritten, setSettingsVersion],
  );

  /** 設定下書きを書き込まず、既存案＋新規作成候補として返す（確認プレビューと自動修復救済を分離。T6-04・T6-05）。 */
  const previewEntries = useCallback(
    async (
      draft: EntriesDraft | null,
      task: string,
      model: string,
      only: string | null,
      mode: PreviewMode = "repaired",
    ): Promise<Written> => {
      if (draft === null)
        return { text: "応答から設定の下書きを読めませんでした", ok: false };
      try {
        const result = await previewEntriesDraft(
          draft,
          task,
          model,
          only,
          latest.current.project?.sessionId ?? null,
        );
        return {
          text:
            mode === "propose_only"
              ? "確認用の案として表示しています（下のボタンで確認後に作成・採用できます）"
              : "応答の JSON を自動修復したため、自動書き込みを見送り、下の案として表示しています",
          ok: mode === "propose_only",
          fields: result.written.files,
          notes: result.written.notes,
          pendingEntries: result.pending_entries,
        };
      } catch (e) {
        return { text: String(e), ok: false };
      }
    },
    [latest],
  );

  /** 新規エントリ候補を既存衝突拒否の専用コマンド `createAiEntryOnly` で作成し、Undo 情報も返す（T6-05・T6-06、D103）。 */
  const createPendingEntryWithUndo = useCallback(
    async (
      entry: EntryDraft,
      task: string,
      model: string,
    ): Promise<{
      readonly error: string | null;
      readonly created?: {
        readonly path: string;
        readonly text: string;
        readonly priorProvenance: readonly PriorFieldProvenance[];
      };
    }> => {
      const capturedSession = sessionKeyRef.current;
      try {
        const result = await createAiEntryOnly(
          entry,
          task,
          model,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return { error: "作品が切り替わりました" };
        }
        onSettingsWritten(result);
        setSettingsVersion((n) => n + 1);
        return {
          error: result.provenance_problem ?? null,
          created: {
            path: result.edit.path,
            text: result.edit.text,
            priorProvenance: result.edit.prior_provenance,
          },
        };
      } catch (e) {
        return { error: String(e) };
      }
    },
    [latest, onSettingsWritten, setSettingsVersion],
  );

  /** `createPendingEntryWithUndo` で作成したエントリを 1 手で取り消す（T6-05・T6-06、D103）。 */
  const undoCreatedAiEntry = useCallback(
    async (
      path: string,
      expectedText: string,
      priorProvenance: readonly PriorFieldProvenance[],
    ): Promise<string | null> => {
      const capturedSession = sessionKeyRef.current;
      try {
        const result = await undoCreatedEntry(
          path,
          expectedText,
          priorProvenance,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return "作品が切り替わりました";
        }
        onSettingsWritten(result);
        setSettingsVersion((n) => n + 1);
        return null;
      } catch (e) {
        return String(e);
      }
    },
    [latest, onSettingsWritten, setSettingsVersion],
  );

  /** 新規エントリ候補を人の確認後に作成する（互換ラッパー：既存衝突は `createAiEntryOnly` が拒否。T6-04・T6-05）。 */
  const adoptPendingEntry = useCallback(
    async (
      entry: EntryDraft,
      task: string,
      model: string,
      _only: string | null = null,
    ): Promise<string | null> => {
      const res = await createPendingEntryWithUndo(entry, task, model);
      return res.error;
    },
    [createPendingEntryWithUndo],
  );

  /** 設定DB・企画書のファイル変更を `restoreBibleFiles` で 1 手取り消しする（T6-06、D103）。 */
  const undoBibleChanges = useCallback(
    async (
      changes: readonly FileChange[],
      priorProvenance: readonly PriorFieldProvenance[],
      resetField?: {
        readonly run: number | string;
        readonly proposal: FieldProposal;
        readonly beforeText: string;
      },
    ): Promise<string | null> => {
      if (changes.length === 0) return null;
      const capturedSession = sessionKeyRef.current;
      try {
        const result = await restoreBibleFiles(
          changes,
          priorProvenance,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return "作品が切り替わりました";
        }
        onSettingsWritten(result);
        setSettingsVersion((n) => n + 1);
        if (resetField !== undefined) {
          const decisionKey = fieldProposalKey(
            resetField.run,
            resetField.proposal,
          );
          setFieldDecisions((prev) => {
            if (!prev.has(decisionKey)) return prev;
            const next = new Map(prev);
            next.delete(decisionKey);
            return next;
          });
          const restoreSeen = (prev: ReadonlyMap<string, RunResult>) => {
            let changed = false;
            const next = new Map(prev);
            for (const [k, r] of prev) {
              if (
                r.kind === "ok" &&
                r.run === resetField.run &&
                r.fields.some((f) => f.file === resetField.proposal.file)
              ) {
                changed = true;
                next.set(k, {
                  ...r,
                  fields: r.fields.map((f) =>
                    f.file === resetField.proposal.file
                      ? { ...f, text: resetField.beforeText }
                      : f,
                  ),
                });
              }
            }
            return changed ? next : prev;
          };
          setAiResults(restoreSeen);
          setFindingFixResults(restoreSeen);
        }
        return null;
      } catch (e) {
        return String(e);
      }
    },
    [latest, onSettingsWritten, setSettingsVersion],
  );

  /** 企画書の `endings` 配列末尾へ 1 件だけ安全追記する（W702 用。Undo 情報付き。T6-06、D103）。 */
  const appendConceptEndingWithUndo = useCallback(
    async (
      endingId: string,
      name: string,
      intent: string,
      seen: string,
      task: string,
      model: string,
    ): Promise<{
      readonly error: string | null;
      readonly newText?: string;
      readonly changes?: readonly FileChange[];
      readonly priorProvenance?: readonly PriorFieldProvenance[];
    }> => {
      const capturedSession = sessionKeyRef.current;
      try {
        const result = await appendConceptEnding(
          endingId,
          name,
          intent,
          seen,
          task,
          model,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return { error: "作品が切り替わりました" };
        }
        switch (result.edit.kind) {
          case "saved":
            onSettingsWritten(result);
            setSettingsVersion((n) => n + 1);
            return {
              error: null,
              newText: result.edit.text,
              changes: result.edit.changes ?? [],
              priorProvenance: result.edit.prior_provenance ?? [],
            };
          case "conflict":
            return {
              error:
                "外部で企画書のエンディング一覧が変わっていたため追記しませんでした。最新の状態を確認してやり直してください",
            };
          case "unsupported":
            return { error: result.edit.message };
          default:
            return { error: null };
        }
      } catch (e) {
        return { error: String(e) };
      }
    },
    [latest, onSettingsWritten, setSettingsVersion],
  );

  /** 案を採用し、連続採用で `seen` が古くならないよう結果の `written.text` を更新して Undo 情報も返す（T4-4・T6-06）。 */
  const adoptFieldWithUndo = useCallback(
    async (
      run: number | string,
      proposal: FieldProposal,
      written: FieldsWritten,
      task: string,
      model: string,
    ): Promise<{
      readonly error: string | null;
      readonly newText?: string;
      readonly changes?: readonly FileChange[];
      readonly priorProvenance?: readonly PriorFieldProvenance[];
    }> => {
      const capturedSession = sessionKeyRef.current;
      try {
        const result = await adoptFieldProposal(
          proposal,
          written.text,
          task,
          model,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return { error: "作品が切り替わりました" };
        }
        switch (result.edit.kind) {
          case "saved": {
            const nextText = result.edit.text;
            const changes = result.edit.changes ?? [];
            onSettingsWritten(result);
            setSettingsVersion((n) => n + 1);
            setFieldDecisions((m) =>
              new Map(m).set(fieldProposalKey(run, proposal), "adopted"),
            );
            // 他の項目に外部編集が混入していない（before === written.text または新規作成）ときだけ `written.text` を進める。
            // 別項目に外部編集があった場合に `seen` を暗黙前進させると次項目の競合検知を素通りしてしまうため防ぐ。
            const beforeOnDisk = changes[0]?.before;
            const safeToAdvanceSeen =
              changes.length === 0 ||
              beforeOnDisk === written.text ||
              (beforeOnDisk === null && written.text === "");
            if (safeToAdvanceSeen) {
              const updateSeen = (prev: ReadonlyMap<string, RunResult>) => {
                let changed = false;
                const next = new Map(prev);
                for (const [k, r] of prev) {
                  if (
                    r.kind === "ok" &&
                    r.run === run &&
                    r.fields.some((f) => f.file === proposal.file)
                  ) {
                    changed = true;
                    next.set(k, {
                      ...r,
                      fields: r.fields.map((f) =>
                        f.file === proposal.file ? { ...f, text: nextText } : f,
                      ),
                    });
                  }
                }
                return changed ? next : prev;
              };
              setAiResults(updateSeen);
              setFindingFixResults(updateSeen);
            }
            return {
              error: null,
              newText: nextText,
              changes,
              priorProvenance: result.edit.prior_provenance ?? [],
            };
          }
          case "conflict":
            return {
              error:
                "外部でこの項目が変わっていたので、書きませんでした（今の内容を見てから、もう一度下書きを作ります）",
            };
          case "unsupported":
            return { error: result.edit.message };
          default:
            return { error: null };
        }
      } catch (e) {
        return { error: String(e) };
      }
    },
    [latest, onSettingsWritten, setSettingsVersion],
  );

  /** 案を採用する（人の操作。T4-4）。誤りの文を返す。 */
  const adoptField = useCallback(
    async (
      run: number | string,
      proposal: FieldProposal,
      written: FieldsWritten,
      task: string,
      model: string,
    ): Promise<string | null> =>
      (await adoptFieldWithUndo(run, proposal, written, task, model)).error,
    [adoptFieldWithUndo],
  );

  const rejectField = useCallback(
    (run: number | string, proposal: FieldProposal) => {
      setFieldDecisions((m) =>
        new Map(m).set(fieldProposalKey(run, proposal), "rejected"),
      );
    },
    [],
  );

  /** 生成の下書きをスタブのシーンに書き込む（T3-9）。結果の文と、書けたかを返す。 */
  const writeDraft = useCallback(
    async (
      scene: string,
      body: readonly string[],
      task: string,
      model: string,
    ): Promise<Written> => {
      const file = latest.current.project?.summary.scenes.find(
        (s) => s.id === scene,
      )?.file;
      if (file === undefined)
        return { text: `シーン ${scene} が見つかりません`, ok: false };
      if (body.length === 0)
        return { text: "下書きの本文がありませんでした", ok: false };
      if (latest.current.conflicts.has(file))
        return {
          text: `${file} は外部の変更と競合しています。選んでから実行します`,
          ok: false,
        };
      if (blockDirtyStoryWrites && latest.current.dirty.has(file))
        return {
          text: `${file} には未保存の編集があります。メインウィンドウで保存してから下書きを書き込んでください`,
          ok: false,
        };
      const text = buffers.current.get(file);
      if (text === undefined)
        return { text: `${file} が開かれていません`, ok: false };
      const capturedSession = sessionKeyRef.current;
      const result = await writeAiDraft(
        file,
        scene,
        body,
        task,
        model,
        text,
        saved.current.get(file) ?? null,
        latest.current.project?.sessionId ?? null,
      );
      if (sessionKeyRef.current !== capturedSession) {
        return { text: "作品が切り替わりました", ok: false };
      }
      switch (result.kind) {
        case "saved": {
          applyWrittenText(
            file,
            result.text,
            text,
            result.summary,
            result.checks,
          );
          const stubBeforeSceneText = extractSceneSlice(text, scene) ?? text;
          // 初回スタブ下書きの時点スナップショットを保持（連鎖リファイン置換用。T6-05、D103）。
          setStubSnapshots((prev) =>
            new Map(prev).set(`${file}\u0000${scene}`, {
              sessionId: latest.current.project?.sessionId ?? null,
              file,
              scene,
              stubBeforeText: text,
              stubBeforeSceneText,
              afterWriteText: result.text,
              generatedBody: body,
              writtenIds: result.ids,
            }),
          );
          return {
            text:
              result.provenance_problem === null
                ? `${scene} に下書きを書き込みました（${result.ids.length}行。status: ai-draft）`
                : `${scene} に下書きを書き込みましたが、出自を記録できませんでした：${result.provenance_problem}`,
            ok: true,
          };
        }
        case "conflict":
          setConflicts((map) =>
            new Map(map).set(file, { deleted: result.deleted }),
          );
          return {
            text: `${file} は外部で変更されていたので、書き込んでいません`,
            ok: false,
          };
        case "refused":
          return { text: result.reason, ok: false };
      }
    },
    [
      applyWrittenText,
      blockDirtyStoryWrites,
      buffers,
      latest,
      saved,
      setConflicts,
    ],
  );

  /**
   * AI が書いた結果（提案ノードの採用、ルートの骨格。T3-10）を、エディタと App の本文に入れる。新しい章なら一覧に
   * 足す。
   */
  const applyPlotWritten = useCallback(
    (result: PlotWriteResult) => {
      if (result.kind === "saved") {
        const file = result.file;
        if (!(latest.current.project?.files.includes(file) ?? true)) {
          buffers.current.set(file, "");
          saved.current.set(file, "");
          setProject((p) =>
            p === null ? null : { ...p, files: withFile(p.files, file) },
          );
        }
        const before = buffers.current.get(file) ?? "";
        applyWrittenText(
          file,
          result.text,
          before,
          result.summary,
          result.checks,
        );
      }
    },
    [applyWrittenText, buffers, latest, saved, setProject],
  );

  /**
   * ルートの骨格を書く先の問題（T3-10）。LLM を呼ぶ前にも確認する（書けないと分かっているのに送らない）。無ければ
   * null。
   */
  const skeletonProblem = useCallback(
    (target: SkeletonTarget | undefined): string | null => {
      if (target === undefined) return "書く章を選んでいません";
      if (target.route === null) return "対象のルートを入れていません";
      if (autoRunning.current !== null)
        return "自律で実行しています。終わってから書きます";
      const file = target.file;
      if (file === null) {
        const name = (target.newChapter ?? "").trim();
        if (name === "") return "書く章を選んでいません";
        const path = `story/${name.endsWith(".scn") ? name : `${name}.scn`}`;
        if (latest.current.project?.files.includes(path) === true)
          return `同じ名前の章（${path}）があります`;
        return null;
      }
      if (latest.current.dirty.has(file))
        return `${file} に保存していない変更があります。保存してから実行します`;
      if (latest.current.conflicts.has(file))
        return `${file} は外部の変更と競合しています。選んでから実行します`;
      return null;
    },
    [latest],
  );

  /** ルートの骨格を書く（T3-10）。結果の文と、書けたかを返す。 */
  const writeSkeleton = useCallback(
    async (
      scenes: readonly SkeletonScene[],
      model: string,
      task: string,
      target: SkeletonTarget | undefined,
    ): Promise<Written> => {
      if (scenes.length === 0)
        return { text: "足すスタブのシーンを読めませんでした", ok: false };
      const problem = skeletonProblem(target);
      if (problem !== null || target === undefined)
        return { text: problem ?? "書く章を選んでいません", ok: false };
      const file = target.file;
      try {
        const result = await writeAiSkeleton(
          file,
          target.newChapter,
          scenes,
          target.route,
          task,
          model,
          false,
          latest.current.project?.sessionId ?? null,
        );
        applyPlotWritten(result);
        if (result.kind === "conflict" && file !== null)
          setConflicts((map) =>
            new Map(map).set(file, { deleted: result.deleted }),
          );
        const ids = scenes.map((s) => s.id).join("、");
        return {
          text: plotWrittenText(
            result,
            `${scenes.length}シーン（${ids}）を足しました`,
          ),
          ok: result.kind === "saved",
        };
      } catch (e) {
        return { text: String(e), ok: false };
      }
    },
    [applyPlotWritten, latest, setConflicts, skeletonProblem],
  );

  const runTask = useCallback(
    (
      info: AiTaskInfo,
      scene: string | null,
      digest: string | null,
      target?: SkeletonTarget,
    ): number | null => {
      if (taskRun.current !== null) return null;
      const runSession = sessionKeyRef.current;
      aiRun.current += 1;
      const run = aiRun.current;
      const task = info.task;
      const origin: RunOrigin = target?.origin ?? { kind: "normal" };
      const isRefine = target?.refine != null;
      const isFixHint = target?.fixHint != null;
      // 中央管理の WritePolicy：リファイン・指摘修正・診断修正は出力種別や修復有無を問わず強制的に自動書き込みゼロ（D103）。
      const writePolicy: WritePolicy =
        isRefine ||
        isFixHint ||
        origin.kind !== "normal" ||
        target?.writePolicy === "propose"
          ? "propose"
          : "auto";
      // ルートの骨格は、書く先を送る前に確認する（書けないのに送らない）。プロット表示の候補（書かずに見せる）や
      // propose モードでは書く章を後で選ぶので確認しない（T4-37・T6-05）。
      const blocked =
        isSkeleton(task) && target?.preview !== true && writePolicy === "auto"
          ? skeletonProblem(target)
          : null;
      if (blocked !== null) {
        const failedResult: RunResult = {
          kind: "failed",
          run,
          scene,
          message: blocked,
          request: target?.route ?? null,
          sessionKey: runSession,
        };
        if (origin.kind === "normal") {
          setAiResults((m) => new Map(m).set(task.id, failedResult));
        } else {
          const originKey =
            origin.kind === "finding_fix"
              ? origin.findingKey
              : origin.diagnosticKey;
          setFindingFixResults((m) => new Map(m).set(originKey, failedResult));
        }
        return null;
      }
      taskRun.current = run;
      taskRunTarget.current = { task: task.id, scene, origin, isRefine };
      streamStateRef.current = initialStreamState();
      const at = new Date().toLocaleTimeString("ja-JP", {
        hour: "2-digit",
        minute: "2-digit",
      });
      setAiRunState({
        run,
        task: task.id,
        scene,
        output: task.output,
        origin,
        attempt: 1,
        phase: "text",
        chars: 0,
        thinking: false,
        previewText: "",
        previewTruncated: false,
        lastSeq: 0,
      });
      setAiHistory((h) => [
        {
          run,
          taskName: isRefine ? `${task.name}（リファイン）` : task.name,
          at,
          status: "実行中",
        },
        ...h,
      ]);
      const finish = (result: RunResult, findings: number) => {
        if (sessionKeyRef.current !== runSession) return;
        const mergeResult = (
          prevMap: ReadonlyMap<string, RunResult>,
          key: string,
        ) => {
          const prev = prevMap.get(key);
          // リファイン失敗時は直前の有効案を消さず、エラー文だけ添えて保持する（再試行しやすくする。T6-05）。
          if (isRefine && result.kind === "failed" && prev?.kind === "ok") {
            return new Map(prevMap).set(key, {
              ...prev,
              refineError: result.message,
            });
          }
          // 単一行リファイン（翻訳・演技メモ）は元チャンクの他行・次チャンク情報を維持したまま該当行だけ差し替える（T6-11・T6-12）。
          if (isRefine && result.kind === "ok" && prev?.kind === "ok") {
            const refineLineId = extractRefineTargetLineId(
              target?.refine?.target_label,
            );
            if (refineLineId !== null) {
              if (
                task.output === "translations" &&
                prev.translations !== undefined &&
                prev.translations.length > 0
              ) {
                const incoming = result.translations ?? [];
                if (incoming.length === 0) {
                  return new Map(prevMap).set(key, {
                    ...prev,
                    refineError:
                      result.unread[0] ??
                      result.nothingToDoReason ??
                      `^${refineLineId} の翻訳リファイン結果を取得できませんでした`,
                  });
                }
                const merged = mergeRefinedTranslations(
                  prev.translations,
                  incoming,
                );
                const incomingIds = new Set(incoming.map((it) => it.line));
                const nextMissing = (prev.missingLineIds ?? []).filter(
                  (id) => !incomingIds.has(id),
                );
                return new Map(prevMap).set(key, {
                  ...result,
                  translations: merged,
                  missingLineIds: nextMissing,
                  productionMeta: prev.productionMeta,
                  request: prev.request,
                  refineError: null,
                });
              }
              if (
                task.output === "acting_notes" &&
                prev.actingNotes !== undefined &&
                prev.actingNotes.length > 0
              ) {
                const incoming = result.actingNotes ?? [];
                if (incoming.length === 0) {
                  return new Map(prevMap).set(key, {
                    ...prev,
                    refineError:
                      result.unread[0] ??
                      result.nothingToDoReason ??
                      `^${refineLineId} の演技メモリファイン結果を取得できませんでした`,
                  });
                }
                const merged = mergeRefinedActingNotes(
                  prev.actingNotes,
                  incoming,
                );
                return new Map(prevMap).set(key, {
                  ...result,
                  actingNotes: merged,
                  productionMeta: prev.productionMeta,
                  request: prev.request,
                  refineError: null,
                });
              }
            }
          }
          return new Map(prevMap).set(key, result);
        };
        if (origin.kind === "normal") {
          setAiResults((m) => mergeResult(m, task.id));
        } else {
          const originKey =
            origin.kind === "finding_fix"
              ? origin.findingKey
              : origin.diagnosticKey;
          setFindingFixResults((m) => mergeResult(m, originKey));
        }
        setAiHistory((h) =>
          h.map((e) =>
            e.run === run
              ? { ...e, status: historyStatus(result, findings, task.output) }
              : e,
          ),
        );
      };
      runAiTask(
        task.id,
        scene,
        run,
        digest,
        target?.route ?? null,
        target?.refine ?? null,
        target?.fixHint ?? null,
        { expectedSessionId: latest.current.project?.sessionId ?? null },
      )
        .then(async (outcome) => {
          if (taskRun.current !== run || sessionKeyRef.current !== runSession)
            return;
          const deferRepairedAutoWrite = shouldDeferRepairedAutoWrite(
            task.output,
            outcome.repaired,
          );
          const proposeConceptOrEntries =
            writePolicy === "propose" || deferRepairedAutoWrite;
          const previewMode: PreviewMode | undefined = proposeConceptOrEntries
            ? outcome.repaired === true
              ? "repaired"
              : "propose_only"
            : undefined;
          const written =
            task.output === "concept"
              ? proposeConceptOrEntries
                ? await previewConcept(
                    outcome.concept,
                    task.id,
                    outcome.model,
                    previewMode ?? "propose_only",
                  )
                : await writeConcept(outcome.concept, task.id, outcome.model)
              : task.output === "entries"
                ? proposeConceptOrEntries
                  ? await previewEntries(
                      outcome.entries,
                      task.id,
                      outcome.model,
                      target?.route ?? null,
                      previewMode ?? "propose_only",
                    )
                  : await writeEntries(
                      outcome.entries,
                      task.id,
                      outcome.model,
                      target?.route ?? null,
                    )
                : isSkeleton(task) &&
                    target?.preview !== true &&
                    writePolicy === "auto"
                  ? await writeSkeleton(
                      outcome.skeleton,
                      outcome.model,
                      task.id,
                      target,
                    )
                  : task.output === "draft" &&
                      task.level === "generate" &&
                      scene !== null
                    ? writePolicy === "auto"
                      ? await writeDraft(
                          scene,
                          outcome.draft,
                          task.id,
                          outcome.model,
                        )
                      : outcome.draft.length > 0
                        ? {
                            text: "リファイン案を作成しました（確認して「この下書きで置き換える」またはコピーで反映できます）",
                            ok: true,
                          }
                        : {
                            text: "下書きの本文を読めませんでした",
                            ok: false,
                          }
                    : null;
          // あらすじ（T4-37・T6-05）：propose モード（リファイン／指摘修正／plot_sync）は自動書込しない。
          let plotProblem: string | null = null;
          const plotDraft =
            task.output === "plot" && outcome.plot !== null
              ? await writePlotDraft(
                  plotRequestRoute(target?.route ?? null),
                  outcome.plot,
                  task.level === "propose" || writePolicy === "propose",
                  task.id,
                  outcome.model,
                  latest.current.project?.sessionId ?? null,
                )
                  .then((r) => {
                    if (r.draft.kind === "written")
                      setPlotVersion((n) => n + 1);
                    return r.draft;
                  })
                  .catch((e: unknown) => {
                    plotProblem = `あらすじを書けませんでした：${String(e)}`;
                    return null;
                  })
              : null;
          if (taskRun.current !== run || sessionKeyRef.current !== runSession)
            return;
          taskRun.current = null;
          taskRunTarget.current = null;
          setAiRunState(null);
          const source = `${outcome.connection} · ${outcome.model}`;
          const records: FindingRecord[] = outcome.findings.map(
            (finding, i) => ({
              id: `${run}-${i}`,
              run,
              task: task.id,
              taskName: task.name,
              target: scene,
              source,
              finding,
            }),
          );
          // 読めなかった点検（findings 0 件かつ unread あり）は前回の有効な指摘を消さない（fail-closed。T6-04）。
          const unreadableFindings =
            task.output === "findings" &&
            records.length === 0 &&
            outcome.unread.length > 0;
          // 通常実行の指摘のみメインの `aiFindings` へ反映する（修正ドロワー実行では上書きしない）。
          if (origin.kind === "normal" && !unreadableFindings) {
            whenIdle(() =>
              setAiFindings((old) =>
                mergeFindings(old, records, task.id, scene),
              ),
            );
          }
          finish(
            {
              kind: "ok",
              run,
              scene,
              summary: outcome.summary,
              summaryProblem: outcome.summary_problem,
              proposals: outcome.proposals,
              model: outcome.model,
              written: written?.text ?? null,
              wroteOk: written?.ok ?? false,
              draftLines: task.output === "draft" ? outcome.draft : undefined,
              plotBody: task.output === "plot" ? outcome.plot : undefined,
              previewMode,
              refined: isRefine,
              refineError: null,
              branches: outcome.branches,
              skeleton: outcome.skeleton,
              ideas: outcome.ideas,
              ideaCandidates: outcome.idea_candidates,
              plotDraft,
              plotCandidates: outcome.plot_candidates,
              fieldCandidates: outcome.field_candidates,
              entryQuestions: outcome.entry_questions,
              dialogue: outcome.dialogue,
              impactFindings: outcome.impact_findings,
              continuationCandidates: outcome.continuation_candidates,
              translations: outcome.translations,
              missingLineIds: outcome.missing_line_ids,
              actingNotes: outcome.acting_notes,
              nothingToDo: outcome.nothing_to_do === true,
              nothingToDoReason: outcome.nothing_to_do_reason ?? null,
              productionMeta: outcome.production_meta ?? null,
              request: target?.route ?? null,
              preview: target?.preview === true,
              sessionKey: runSession,
              fields: written?.fields ?? [],
              created: written?.created ?? [],
              pendingEntries: written?.pendingEntries,
              repaired: outcome.repaired === true,
              notes: [
                ...(written?.notes ?? []),
                ...(plotProblem === null ? [] : [plotProblem]),
                ...(outcome.history_problem != null
                  ? [outcome.history_problem]
                  : []),
              ],
              unread: outcome.unread,
              tokens: `${tokensText(outcome.completion.usage)}${outcome.repaired === true ? " · JSON自動修復（1回リトライ）" : ""}`,
            },
            records.length,
          );
        })
        .catch((e: unknown) => {
          if (taskRun.current !== run || sessionKeyRef.current !== runSession)
            return;
          taskRun.current = null;
          taskRunTarget.current = null;
          setAiRunState(null);
          finish(
            {
              kind: "failed",
              run,
              scene,
              message: String(e),
              request: target?.route ?? null,
              sessionKey: runSession,
            },
            0,
          );
        });
      return run;
    },
    [
      aiRun,
      latest,
      previewConcept,
      previewEntries,
      setPlotVersion,
      skeletonProblem,
      whenIdle,
      writeConcept,
      writeDraft,
      writeEntries,
      writeSkeleton,
    ],
  );

  /** 骨格を書き直している（二度押しで同じ骨格を2回書かない）。 */
  const rewriting = useRef(false);
  /** ルートの骨格を、LLM を呼ばずに書き直す（前の回の結果の骨格。T3-10）。 */
  const rewriteSkeleton = useCallback(
    async (info: AiTaskInfo, target: SkeletonTarget) => {
      const result = aiResultsRef.current.get(info.task.id);
      if (result?.kind !== "ok" || rewriting.current) return;
      rewriting.current = true;
      const written = await writeSkeleton(
        result.skeleton,
        result.model,
        info.task.id,
        target,
      ).finally(() => {
        rewriting.current = false;
      });
      setAiResults((m) => {
        const now = m.get(info.task.id);
        return now?.kind === "ok" && now.run === result.run
          ? new Map(m).set(info.task.id, {
              ...now,
              written: written.text,
              wroteOk: written.ok,
            })
          : m;
      });
    },
    [writeSkeleton],
  );

  /** 提案ノードを採用し、1 手 Undo 用の変更と行出自も返す（T3-10・T6-06、D103）。 */
  const adoptBranchWithUndo = useCallback(
    async (
      proposal: BranchProposal,
      key: string,
      model: string,
      task: string,
    ): Promise<{
      readonly ok: boolean;
      readonly message: string;
      readonly changes: readonly FileChange[];
      readonly priorLineProvenance: readonly PriorLineProvenance[];
    }> => {
      const file = latest.current.project?.summary.scenes.find(
        (s) => s.id === proposal.from,
      )?.file;
      if (file !== undefined && latest.current.dirty.has(file)) {
        return {
          ok: false,
          message: `${file} に保存していない変更があります。保存してから採用します`,
          changes: [],
          priorLineProvenance: [],
        };
      }
      if (file !== undefined && latest.current.conflicts.has(file)) {
        return {
          ok: false,
          message: `${file} は外部の変更と競合しています。選んでから採用します`,
          changes: [],
          priorLineProvenance: [],
        };
      }
      const capturedSession = sessionKeyRef.current;
      try {
        const result = await adoptBranchProposal(
          proposal,
          task,
          model,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return {
            ok: false,
            message: "作品が切り替わりました",
            changes: [],
            priorLineProvenance: [],
          };
        }
        applyPlotWritten(result);
        if (result.kind === "saved")
          setBranchHidden((h) => new Set(h).add(key));
        if (result.kind === "conflict" && file !== undefined)
          setConflicts((map) =>
            new Map(map).set(file, { deleted: result.deleted }),
          );
        return {
          ok: result.kind === "saved",
          message: plotWrittenText(
            result,
            `「${proposal.label}」を ${proposal.from} に足しました`,
          ),
          changes: result.kind === "saved" ? (result.changes ?? []) : [],
          priorLineProvenance:
            result.kind === "saved" ? (result.prior_line_provenance ?? []) : [],
        };
      } catch (e) {
        return {
          ok: false,
          message: String(e),
          changes: [],
          priorLineProvenance: [],
        };
      }
    },
    [applyPlotWritten, latest, setConflicts],
  );

  /** 提案ノードを採用する（人の操作。T3-10）。結果の文を返す。 */
  const adoptBranch = useCallback(
    async (
      proposal: BranchProposal,
      key: string,
      model: string,
      task: string,
    ): Promise<string> =>
      (await adoptBranchWithUndo(proposal, key, model, task)).message,
    [adoptBranchWithUndo],
  );

  // 要約のずれ（T3-10）：AI実行の画面を開いているとき、本文や要約が変わったときに取り直す。
  useEffect(() => {
    void savedVersion;
    void driftVersion;
    if (projectRoot === null || screen !== "ai") return;
    let live = true;
    summaryDrift()
      .then((d) => {
        if (!live) return;
        setDrift(d.drift);
        setDriftPending(d.pending);
        setDriftError(null);
      })
      .catch((e: unknown) => {
        if (live) setDriftError(String(e));
      });
    return () => {
      live = false;
    };
  }, [projectRoot, screen, savedVersion, driftVersion]);

  /** 要約のずれを summary に書く（T3-10）。誤りの文を返す。 */
  const adoptDrift = useCallback(
    async (d: SummaryDrift): Promise<string | null> => {
      const text = buffers.current.get(d.file);
      if (text === undefined) return `${d.file} が開かれていません`;
      if (latest.current.conflicts.has(d.file))
        return `${d.file} は外部の変更と競合しています。選んでから書きます`;
      if (blockDirtyStoryWrites && latest.current.dirty.has(d.file))
        return `${d.file} には未保存の編集があります。メインウィンドウで保存してから要約を更新してください`;
      try {
        const result = await setSceneSummary(
          d.file,
          d.scene,
          d.proposed,
          text,
          saved.current.get(d.file) ?? null,
          { expectedSessionId: latest.current.project?.sessionId ?? null },
        );
        switch (result.kind) {
          case "saved":
            applyWrittenText(
              d.file,
              result.text,
              text,
              result.summary,
              result.checks,
            );
            setDriftVersion((n) => n + 1);
            return result.cache_problem === null
              ? null
              : `summary は書きましたが、要約のキャッシュを書けませんでした：${result.cache_problem}`;
          case "conflict":
            setConflicts((map) =>
              new Map(map).set(d.file, { deleted: result.deleted }),
            );
            return `${d.file} は外部で変更されていたので、書いていません`;
          case "refused":
            return result.reason;
        }
      } catch (e) {
        return String(e);
      }
    },
    [
      applyWrittenText,
      blockDirtyStoryWrites,
      buffers,
      latest,
      saved,
      setConflicts,
    ],
  );

  /** スタブ下書きリファイン案を初回スタブ基準で安全置換する（`replace_ai_draft`、1 手 Undo 付き。T6-05、D103）。 */
  const replaceDraft = useCallback(
    async (
      scene: string,
      body: readonly string[],
      task: string,
      model: string,
    ): Promise<{
      readonly ok: boolean;
      readonly message: string;
      readonly changes: readonly FileChange[];
      readonly priorLineProvenance: readonly PriorLineProvenance[];
      readonly beforeSnapshot?: StubDraftSnapshot;
    }> => {
      const file = latest.current.project?.summary.scenes.find(
        (s) => s.id === scene,
      )?.file;
      if (file === undefined) {
        return {
          ok: false,
          message: `シーン ${scene} が見つかりません`,
          changes: [],
          priorLineProvenance: [],
        };
      }
      const snapKey = `${file}\u0000${scene}`;
      const snap = stubSnapshotsRef.current.get(snapKey);
      const currentSessionId = latest.current.project?.sessionId ?? null;
      if (snap === undefined || snap.sessionId !== currentSessionId) {
        return {
          ok: false,
          message:
            "元のスタブ情報が見つからないか作品セッションが変わったため安全に置き換えられません（コピーして反映してください）",
          changes: [],
          priorLineProvenance: [],
        };
      }
      if (latest.current.conflicts.has(file)) {
        return {
          ok: false,
          message: `${file} は外部の変更と競合しています。解決してから置き換えてください`,
          changes: [],
          priorLineProvenance: [],
        };
      }
      if (latest.current.dirty.has(file)) {
        return {
          ok: false,
          message: `${file} に未保存の編集があるため置き換えません（保存またはコピーして反映してください）`,
          changes: [],
          priorLineProvenance: [],
        };
      }
      const capturedSession = sessionKeyRef.current;
      try {
        const result = await replaceAiDraft(
          file,
          scene,
          snap.stubBeforeText,
          snap.afterWriteText,
          snap.writtenIds,
          body,
          task,
          model,
          currentSessionId,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return {
            ok: false,
            message: "作品が切り替わりました",
            changes: [],
            priorLineProvenance: [],
          };
        }
        switch (result.kind) {
          case "saved": {
            applyWrittenText(
              file,
              result.text,
              snap.afterWriteText,
              result.summary,
              result.checks,
            );
            // `stubBeforeText`・`stubBeforeSceneText` は維持したまま `afterWriteText` / `writtenIds` のみ更新して v1→v2→v3 連鎖を可能にする。
            setStubSnapshots((prev) =>
              new Map(prev).set(snapKey, {
                ...snap,
                afterWriteText: result.text,
                generatedBody: body,
                writtenIds: result.ids,
              }),
            );
            return {
              ok: true,
              message: `${scene} の下書きを置き換えました（${result.ids.length}行）`,
              changes: result.changes,
              priorLineProvenance: result.prior_provenance,
              beforeSnapshot: snap,
            };
          }
          case "conflict":
            setConflicts((map) =>
              new Map(map).set(file, { deleted: result.deleted }),
            );
            return {
              ok: false,
              message: `${file} が外部で変更されていたため置き換えませんでした`,
              changes: [],
              priorLineProvenance: [],
            };
          case "refused":
            return {
              ok: false,
              message: result.reason,
              changes: [],
              priorLineProvenance: [],
            };
        }
      } catch (e) {
        return {
          ok: false,
          message: String(e),
          changes: [],
          priorLineProvenance: [],
        };
      }
    },
    [applyWrittenText, latest, setConflicts],
  );

  /** W406（全角記号誤入力）を LLM を呼ばずに確定的に 1 クリック修正する（T6-06、D103）。 */
  const applyW406 = useCallback(
    async (
      file: string,
      span: readonly [number, number],
      mode: W406QuickfixMode,
    ): Promise<{
      readonly ok: boolean;
      readonly message: string;
      readonly changes: readonly FileChange[];
    }> => {
      if (latest.current.dirty.has(file)) {
        return {
          ok: false,
          message: `${file} に未保存の変更があります。保存（⌘S）してから適用してください`,
          changes: [],
        };
      }
      if (latest.current.conflicts.has(file)) {
        return {
          ok: false,
          message: `${file} は外部の変更と競合しています。選んでから適用してください`,
          changes: [],
        };
      }
      const expectedText = buffers.current.get(file);
      if (expectedText === undefined) {
        return {
          ok: false,
          message: `${file} が開かれていません`,
          changes: [],
        };
      }
      const capturedSession = sessionKeyRef.current;
      try {
        const res = await applyW406Quickfix(
          file,
          span,
          mode,
          expectedText,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return {
            ok: false,
            message: "作品が切り替わりました",
            changes: [],
          };
        }
        applyWrittenText(file, res.text, expectedText, res.summary, res.checks);
        return {
          ok: true,
          message:
            mode === "halfwidth"
              ? `${file} の全角記号を半角へ直しました`
              : `${file} の記号を \\ でエスケープしました`,
          changes: res.changes,
        };
      } catch (e) {
        return { ok: false, message: String(e), changes: [] };
      }
    },
    [applyWrittenText, buffers, latest],
  );

  /** 章のシーンの要約をまとめて作り直す（T3-10）。 */
  const runSummarize = useCallback(
    (task: string, file: string, confirmed: readonly string[]) => {
      if (summarizing.current !== null) return;
      aiRun.current += 1;
      const run = aiRun.current;
      summarizing.current = run;
      setSummarizeError(null);
      setSummarizeResult(null);
      setSummarizeRun({ run, file, scene: null, done: 0, total: 0 });
      runAiSummarize(
        task,
        file,
        run,
        confirmed,
        latest.current.project?.sessionId ?? null,
      )
        .then((result) => {
          if (summarizing.current !== run) return;
          setSummarizeResult(result);
        })
        .catch((e: unknown) => {
          if (summarizing.current === run) setSummarizeError(String(e));
        })
        .finally(() => {
          if (summarizing.current !== run) return;
          summarizing.current = null;
          setSummarizeRun(null);
          setDriftVersion((n) => n + 1);
        });
    },
    [aiRun, latest],
  );

  const cancelSummarize = useCallback(() => {
    const run = summarizing.current;
    if (run !== null) void cancelAi(run);
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let live = true;
    void onAiSummarizeProgress((p) => {
      setSummarizeRun((r) =>
        r !== null && r.run === p.run
          ? { ...r, scene: p.scene, done: p.done, total: p.total }
          : r,
      );
    }).then((u) => {
      if (live) unlisten = u;
      else u();
    });
    return () => {
      live = false;
      unlisten?.();
    };
  }, []);

  // 自律の進み具合と、自律が章に書き込んだ本文（T3-9）。
  useEffect(() => {
    const offs: (() => void)[] = [];
    let live = true;
    const keep = (u: () => void) => {
      if (live) offs.push(u);
      else u();
    };
    void onAiAutoProgress((p) => {
      setAiAutoRun((r) =>
        r !== null && r.run === p.run ? applyAutoEvent(r, p.event) : r,
      );
    }).then(keep);
    void onAiDraftWritten((w) => {
      // 作品を開き直した後に届いた古い自律実行の書き込みは無視する。
      if (
        autoRunning.current === null ||
        (w.run !== undefined && w.run !== autoRunning.current)
      ) {
        return;
      }
      // コアが書く前の本文（エディタがまだ送っていない編集があれば、置き換えずに選ばせる）。
      const before = w.before ?? buffers.current.get(w.file) ?? w.text;
      whenIdle(() =>
        applyWrittenText(w.file, w.text, before, w.summary, w.checks),
      );
    }).then(keep);
    return () => {
      live = false;
      for (const off of offs) off();
    };
  }, [applyWrittenText, buffers, whenIdle]);

  /** 自律で章のスタブを下書きにする。 */
  const runAuto = useCallback(
    (
      info: AiTaskInfo,
      file: string,
      branch: boolean,
      confirmed: readonly string[],
      stages: AutoStages,
    ) => {
      if (latest.current.dirty.size > 0) {
        setAiAutoError(
          "保存していない変更があります。保存してから自律で実行します",
        );
        return;
      }
      aiRun.current += 1;
      const run = aiRun.current;
      autoRunning.current = run;
      const task = info.task;
      setAiAutoError(null);
      setAiAutoResult(null);
      setAiAutoRun({
        run,
        task: task.id,
        file,
        planned: [],
        current: null,
        done: [],
        tokens: 0,
        cachedTokens: 0,
        budget: task.budget_tokens,
        stage: null,
        stagesDone: [],
      });
      const at = new Date().toLocaleTimeString("ja-JP", {
        hour: "2-digit",
        minute: "2-digit",
      });
      setAiHistory((h) => [
        { run, taskName: task.name, at, status: "自律で実行中" },
        ...h,
      ]);
      const settle = (status: string) =>
        setAiHistory((h) =>
          h.map((e) => (e.run === run ? { ...e, status } : e)),
        );
      runAiAuto(
        task.id,
        file,
        run,
        branch,
        confirmed,
        stages,
        latest.current.project?.sessionId ?? null,
      )
        .then((result) => {
          if (autoRunning.current !== run) return;
          autoRunning.current = null;
          setAiAutoResult({ ...result, run });
          // 企画と設定の段階で書いたら、設定を読み直す（T4-6）。
          if (result.settings !== null) {
            onSettingsWritten(result.settings);
            setSettingsVersion((n) => n + 1);
          }
          setAiAutoRun(null);
          setBranchesVersion((n) => n + 1);
          const written = result.outcome.scenes.filter(
            (s) => s.status === "written",
          ).length;
          settle(
            result.outcome.stopped === null
              ? `${written}シーンを下書き`
              : `${written}シーンを下書き（途中で止めた）`,
          );
        })
        .catch((e: unknown) => {
          if (autoRunning.current !== run) return;
          autoRunning.current = null;
          setAiAutoError(String(e));
          setAiAutoRun(null);
          settle("失敗");
        });
    },
    [aiRun, latest, onSettingsWritten, setSettingsVersion],
  );

  const cancelAuto = useCallback(() => {
    // 次の段階の合間で止まる（結果は届いたときに見せる）。
    if (autoRunning.current !== null) void cancelAi(autoRunning.current);
  }, []);

  // AI のブランチ（AI の画面を開いたとき、自律の後、取り込み・破棄の後）。
  useEffect(() => {
    void branchesVersion;
    if (projectRoot === null || screen !== "ai") return;
    let live = true;
    aiBranches()
      .then((b) => {
        if (live) setAiBranchState(b);
      })
      .catch(() => {
        if (live) setAiBranchState(null);
      });
    return () => {
      live = false;
    };
  }, [projectRoot, branchesVersion, screen]);

  const cancelTaskRun = useCallback(() => {
    const run = taskRun.current;
    const target = taskRunTarget.current;
    if (run === null || target === null) return;
    taskRun.current = null;
    taskRunTarget.current = null;
    void cancelAi(run);
    setAiRunState(null);
    const cancelled: RunResult = {
      kind: "cancelled",
      run,
      scene: target.scene,
    };
    const applyCancel = (
      prevMap: ReadonlyMap<string, RunResult>,
      key: string,
    ) => {
      const prev = prevMap.get(key);
      if (target.isRefine && prev?.kind === "ok") {
        return new Map(prevMap).set(key, {
          ...prev,
          refineError: "作り直しを取り消しました",
        });
      }
      return new Map(prevMap).set(key, cancelled);
    };
    if (target.origin.kind === "normal") {
      setAiResults((m) => applyCancel(m, target.task));
    } else {
      const originKey =
        target.origin.kind === "finding_fix"
          ? target.origin.findingKey
          : target.origin.diagnosticKey;
      setFindingFixResults((m) => applyCancel(m, originKey));
    }
    setAiHistory((h) =>
      h.map((e) => (e.run === run ? { ...e, status: "取り消し" } : e)),
    );
  }, []);

  /** 指摘の行へ移る（行IDで今の本文の中を探す。無ければ実行したときの位置）。 */
  const goToFinding = useCallback(
    (r: FindingRecord) => {
      const file = r.finding.file;
      if (file === null) return;
      const text = buffers.current.get(file);
      if (text === undefined) return;
      const offset = findingOffset(text, r.finding);
      setScreen("text");
      setCurrentFile(file);
      const p = latest.current.project;
      if (p !== null && file !== latest.current.currentFile)
        setAnalysis(analysisFor(p.summary, file, text));
      if (offset !== null)
        setFocus((f) => ({ offset, seq: (f?.seq ?? 0) + 1 }));
    },
    [buffers, latest, setAnalysis, setCurrentFile, setFocus, setScreen],
  );

  // 提案ファイルの一覧（作品を開いたとき、外部で変わったとき）。
  useEffect(() => {
    void proposalsVersion;
    void openSeq;
    if (projectRoot === null) {
      setAiProposalFiles([]);
      return;
    }
    let live = true;
    readProposalFiles()
      .then((files) => {
        if (live) setAiProposalFiles(files);
      })
      .catch(() => {
        if (live) setAiProposalFiles([]);
      });
    return () => {
      live = false;
    };
  }, [projectRoot, proposalsVersion, openSeq]);

  /**
   * 提案を採用する（人の操作。T3-8・T5-05）：章ごとに、今の本文に採用できる行だけを適用して保存し（コア）、エディタの本文を
   * 置き換える。外部の変更と競合している章には採用しない。
   * `opts.blockDirty` が真のとき（影響確認からの直接採用）は未保存編集がある章への暗黙保存を拒否し、対象ファイル／シーンも厳密に絞る。
   */
  const adoptWithChanges = useCallback(
    async (
      set: ProposalSet,
      views: readonly AiProposalView[],
      adoptOpts?: {
        readonly blockDirty?: boolean;
        readonly expectedFile?: string | null;
        readonly expectedScene?: string | null;
      },
    ): Promise<{
      readonly message: string;
      readonly changes: readonly FileChange[];
      readonly priorLineProvenance: readonly PriorLineProvenance[];
    }> => {
      const capturedSession = sessionKeyRef.current;
      const parts: string[] = [];
      const changes: FileChange[] = [];
      const priorLineProvenance: PriorLineProvenance[] = [];
      const filteredViews = views.filter((v) => {
        if (
          adoptOpts?.expectedFile != null &&
          v.file !== adoptOpts.expectedFile
        ) {
          parts.push(
            `^${v.proposal.line} は対象ファイル外の提案のため採用しませんでした`,
          );
          return false;
        }
        if (
          adoptOpts?.expectedScene != null &&
          v.scene !== adoptOpts.expectedScene
        ) {
          parts.push(
            `^${v.proposal.line} は対象シーン外の提案のため採用しませんでした`,
          );
          return false;
        }
        return true;
      });
      for (const [file, proposals] of proposalsByFile(filteredViews)) {
        if (sessionKeyRef.current !== capturedSession) {
          parts.push("作品が切り替わったため採用を中止しました");
          break;
        }
        if (latest.current.conflicts.has(file)) {
          parts.push(
            `${file} は外部の変更と競合しています。選んでから採用します`,
          );
          continue;
        }
        if (
          (adoptOpts?.blockDirty === true || blockDirtyStoryWrites) &&
          latest.current.dirty.has(file)
        ) {
          parts.push(
            `${file} には保存していない編集があります。先に本文を保存（⌘S）してから修正案を採用してください`,
          );
          continue;
        }
        const text = buffers.current.get(file);
        if (text === undefined) continue;
        const result = await adoptProposals(
          file,
          text,
          saved.current.get(file) ?? null,
          proposals,
          set.task,
          set.model,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          parts.push("作品が切り替わりました");
          break;
        }
        if (result.kind === "saved") {
          changes.push({ path: file, before: text, after: result.text });
          if (result.prior_provenance !== undefined) {
            priorLineProvenance.push(...result.prior_provenance);
          }
          saved.current.set(file, result.text);
          buffers.current.set(file, result.text);
          mergeBases.current.delete(file);
          setDirty((d) => withoutFiles(d, new Set([file])));
          if (file === latest.current.currentFile)
            replaceText(file, result.text, text, text);
          setSavedVersion((n) => n + 1);
          showSummary(result.summary, result.checks);
          parts.push(
            `${file}：${result.applied.length}行を採用して保存しました`,
          );
          if (result.provenance_problem !== null)
            parts.push(
              `出自の記録（ai/provenance.jsonl）を書けませんでした：${result.provenance_problem}`,
            );
        } else if (result.kind === "conflict") {
          setConflicts((map) =>
            new Map(map).set(file, { deleted: result.deleted }),
          );
          parts.push(
            `${file} は外部で${result.deleted ? "削除" : "変更"}されていたので、採用していません`,
          );
        }
        for (const s of result.skipped)
          parts.push(`^${s.line} は採用しませんでした：${s.reason}`);
      }
      return { message: parts.join("\n"), changes, priorLineProvenance };
    },
    [
      blockDirtyStoryWrites,
      buffers,
      latest,
      mergeBases,
      replaceText,
      saved,
      setConflicts,
      setDirty,
      setSavedVersion,
      showSummary,
    ],
  );

  const adopt = useCallback(
    async (
      set: ProposalSet,
      views: readonly AiProposalView[],
    ): Promise<string> => (await adoptWithChanges(set, views)).message,
    [adoptWithChanges],
  );

  /** 影響指摘・診断修正・下書き置換の採用を `restoreFiles` で元に戻す（出自復元・未保存保護・スナップショット／分岐状態復元付き。T5-05・T6-06）。 */
  const restoreStoryChanges = useCallback(
    async (
      changes: readonly FileChange[],
      priorLineProvenance?: readonly PriorLineProvenance[],
      priorFieldProvenance?: readonly PriorFieldProvenance[],
      undoOpts?: {
        readonly restoreStubSnapshot?: StubDraftSnapshot;
        readonly resetBranchKey?: string;
      },
    ): Promise<string | null> => {
      if (changes.length === 0) return null;
      const dirtyTarget = changes.find((c) => latest.current.dirty.has(c.path));
      if (dirtyTarget !== undefined) {
        return blockDirtyStoryWrites
          ? `${dirtyTarget.path} には未保存の編集があります。メインウィンドウで保存してから元に戻してください`
          : `${dirtyTarget.path} に未保存の編集があるため元に戻せません。保存（⌘S）または編集を戻してからやり直してください`;
      }
      const capturedSession = sessionKeyRef.current;
      try {
        const res = await restoreFiles(
          changes,
          priorLineProvenance,
          priorFieldProvenance,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return "作品が切り替わりました";
        }
        for (const w of res.written) {
          const prev = buffers.current.get(w.file) ?? w.text;
          saved.current.set(w.file, w.text);
          buffers.current.set(w.file, w.text);
          mergeBases.current.delete(w.file);
          setDirty((d) => withoutFiles(d, new Set([w.file])));
          if (w.file === latest.current.currentFile) {
            replaceText(w.file, w.text, prev, prev);
          }
        }
        if (undoOpts?.restoreStubSnapshot !== undefined) {
          const snap = undoOpts.restoreStubSnapshot;
          setStubSnapshots((prev) =>
            new Map(prev).set(`${snap.file}\u0000${snap.scene}`, snap),
          );
        }
        if (undoOpts?.resetBranchKey !== undefined) {
          const key = undoOpts.resetBranchKey;
          setBranchHidden((prev) => {
            if (!prev.has(key)) return prev;
            const next = new Set(prev);
            next.delete(key);
            return next;
          });
        }
        if (changes.some((c) => c.path.startsWith("plot/"))) {
          setPlotVersion((n) => n + 1);
        }
        setSavedVersion((n) => n + 1);
        showSummary(res.summary, res.checks);
        return null;
      } catch (e: unknown) {
        return String(e);
      }
    },
    [
      blockDirtyStoryWrites,
      buffers,
      latest,
      mergeBases,
      replaceText,
      saved,
      setDirty,
      setPlotVersion,
      setSavedVersion,
      showSummary,
    ],
  );

  const toggleReject = useCallback((setId: string, index: number) => {
    setRejectedProposals((map) => {
      const next = new Set(map.get(setId) ?? []);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return new Map(map).set(setId, next);
    });
  }, []);

  /** 提案の行へ移る（行IDで今の本文の中を探す）。 */
  const goToProposal = useCallback(
    (view: AiProposalView) => {
      const file = view.file;
      if (file === null) return;
      const text = buffers.current.get(file);
      if (text === undefined) return;
      const offset = locateLine(text, view.proposal.line, view.span?.[0] ?? -1);
      setScreen("text");
      setCurrentFile(file);
      const p = latest.current.project;
      if (p !== null && file !== latest.current.currentFile)
        setAnalysis(analysisFor(p.summary, file, text));
      if (offset !== null)
        setFocus((f) => ({ offset, seq: (f?.seq ?? 0) + 1 }));
    },
    [buffers, latest, setAnalysis, setCurrentFile, setFocus, setScreen],
  );

  const dismissFinding = useCallback((id: string) => {
    setAiFindings((list) => list.filter((r) => r.id !== id));
  }, []);

  /** バッチ点検・並列比較・実行履歴からの指摘をエディタ表示へ取り込む（対象シーンの古い指摘も置換する。T6-08〜T6-10）。 */
  const importFindings = useCallback(
    (
      records: readonly FindingRecord[],
      replaceKeys?: readonly {
        readonly task: string;
        readonly target: string | null;
      }[],
    ) => {
      setAiFindings((old) =>
        mergeManyFindings(old, records, replaceKeys ?? []),
      );
    },
    [],
  );

  /** 履歴・比較からのスタブ下書き採用（1 手 Undo 用変更・出自スナップショット付き。T6-08・T6-09）。 */
  const adoptDraftWithUndo = useCallback(
    async (params: {
      readonly file: string;
      readonly scene: string;
      readonly body: readonly string[];
      readonly task: string;
      readonly model: string;
    }): Promise<DraftAdoptOutcome> => {
      const { file, scene, body, task, model } = params;
      if (latest.current.conflicts.has(file)) {
        return {
          ok: false,
          message: `${file} は外部の変更と競合しています。解消してから採用します`,
        };
      }
      if (latest.current.dirty.has(file)) {
        return {
          ok: false,
          message: `${file} には保存していない編集があります。先に保存（⌘S）してから採用してください`,
        };
      }
      const text = buffers.current.get(file);
      if (text === undefined) {
        return { ok: false, message: `${file} を読み込めません` };
      }
      const capturedSession = sessionKeyRef.current;
      try {
        const res = await writeAiDraft(
          file,
          scene,
          body,
          task,
          model,
          text,
          saved.current.get(file) ?? null,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return { ok: false, message: "作品が切り替わりました" };
        }
        if (res.kind === "saved") {
          saved.current.set(file, res.text);
          buffers.current.set(file, res.text);
          mergeBases.current.delete(file);
          setDirty((d) => withoutFiles(d, new Set([file])));
          if (file === latest.current.currentFile) {
            replaceText(file, res.text, text, text);
          }
          setSavedVersion((n) => n + 1);
          showSummary(res.summary, res.checks);
          const changes = res.changes ?? [
            { path: file, before: text, after: res.text },
          ];
          return {
            ok: true,
            message: `${scene} へ ${res.ids.length} 行の下書きを書き込みました`,
            changes,
            priorLineProvenance: res.prior_provenance ?? [],
          };
        }
        if (res.kind === "conflict") {
          setConflicts((m) => new Map(m).set(file, { deleted: res.deleted }));
          return {
            ok: false,
            message: `${file} が外部で${res.deleted ? "削除" : "変更"}されていたため書き込めませんでした`,
          };
        }
        return { ok: false, message: res.reason };
      } catch (e: unknown) {
        return { ok: false, message: String(e) };
      }
    },
    [
      buffers,
      latest,
      mergeBases,
      replaceText,
      saved,
      setConflicts,
      setDirty,
      setSavedVersion,
      showSummary,
    ],
  );

  /** 履歴・比較からのシーン要約採用（`.scn`＋`.cache/summaries.json` を一致更新し Undo 情報も返す。T6-08・T6-09）。 */
  const adoptSummaryWithUndo = useCallback(
    async (params: {
      readonly file: string;
      readonly scene: string;
      readonly summary: string;
    }): Promise<SummaryAdoptOutcome> => {
      const { file, scene, summary } = params;
      if (latest.current.conflicts.has(file)) {
        return {
          ok: false,
          scene,
          message: `${file} は外部の変更と競合しています。解消してから採用します`,
        };
      }
      if (latest.current.dirty.has(file)) {
        return {
          ok: false,
          scene,
          message: `${file} には保存していない編集があります。先に保存（⌘S）してから採用してください`,
        };
      }
      const text = buffers.current.get(file);
      if (text === undefined) {
        return { ok: false, scene, message: `${file} を読み込めません` };
      }
      const capturedSession = sessionKeyRef.current;
      try {
        const res = await setSceneSummary(
          file,
          scene,
          summary,
          text,
          saved.current.get(file) ?? null,
          {
            cacheAdoptedSummary: true,
            expectedSessionId: latest.current.project?.sessionId ?? null,
          },
        );
        if (sessionKeyRef.current !== capturedSession) {
          return { ok: false, scene, message: "作品が切り替わりました" };
        }
        if (res.kind === "saved") {
          saved.current.set(file, res.text);
          buffers.current.set(file, res.text);
          mergeBases.current.delete(file);
          setDirty((d) => withoutFiles(d, new Set([file])));
          if (file === latest.current.currentFile) {
            replaceText(file, res.text, text, text);
          }
          setSavedVersion((n) => n + 1);
          setDriftVersion((n) => n + 1);
          showSummary(res.summary, res.checks);
          const changes = res.changes ?? [
            { path: file, before: text, after: res.text },
          ];
          return {
            ok: true,
            scene,
            message:
              res.cache_problem === null
                ? `${scene} の summary を採用して保存しました`
                : `${scene} の summary を保存しました（キャッシュ更新エラー：${res.cache_problem}）`,
            changes,
            priorSummaryCache: res.prior_summary_cache ?? null,
            writtenSummaryCache: res.written_summary_cache ?? null,
          };
        }
        if (res.kind === "conflict") {
          setConflicts((m) => new Map(m).set(file, { deleted: res.deleted }));
          return {
            ok: false,
            scene,
            message: `${file} が外部で${res.deleted ? "削除" : "変更"}されていたため保存できませんでした`,
          };
        }
        return { ok: false, scene, message: res.reason };
      } catch (e: unknown) {
        return { ok: false, scene, message: String(e) };
      }
    },
    [
      buffers,
      latest,
      mergeBases,
      replaceText,
      saved,
      setConflicts,
      setDirty,
      setSavedVersion,
      showSummary,
    ],
  );

  /** シーン要約採用の 1 手 Undo（`.scn` 復元＋`.cache/summaries.json` の該当シーン復元。部分失敗時はキャッシュ復元のみ再試行可。T6-09）。 */
  const undoSummaryAdoption = useCallback(
    async (params: {
      readonly scene: string;
      readonly changes: readonly FileChange[];
      readonly priorSummaryCache: CachedSummary | null;
      readonly writtenSummaryCache?: CachedSummary | null;
      readonly skipStoryRestore?: boolean;
    }): Promise<{
      readonly error: string | null;
      readonly storyRestored: boolean;
    }> => {
      if (params.skipStoryRestore !== true) {
        const err = await restoreStoryChanges(params.changes);
        if (err !== null) return { error: err, storyRestored: false };
      }
      try {
        await restoreSceneSummaryCache(
          params.scene,
          params.priorSummaryCache,
          params.writtenSummaryCache ?? null,
          latest.current.project?.sessionId ?? null,
        );
        setDriftVersion((n) => n + 1);
        return { error: null, storyRestored: true };
      } catch (e: unknown) {
        return {
          error: `本文は元に戻しましたが、要約キャッシュの復元に失敗しました（もう一度押すとキャッシュ復元だけ再試行します）：${String(e)}`,
          storyRestored: true,
        };
      }
    },
    [latest, restoreStoryChanges],
  );

  /** 履歴・比較からのルート骨格採用（既存章への追記時は Undo 情報を返す。新規章作成時は `project.files` へ追加。T6-08・T6-09）。 */
  const adoptSkeletonWithUndo = useCallback(
    async (params: {
      readonly file: string | null;
      readonly newChapter: string | null;
      readonly scenes: readonly SkeletonScene[];
      readonly route: string | null;
      readonly task: string;
      readonly model: string;
    }): Promise<SkeletonAdoptOutcome> => {
      const { file, newChapter, scenes: skScenes, route, task, model } = params;
      if (
        newChapter === null &&
        file !== null &&
        latest.current.dirty.has(file)
      ) {
        return {
          ok: false,
          message: `${file} には保存していない編集があります。先に保存（⌘S）してから採用してください`,
        };
      }
      if (
        newChapter === null &&
        file !== null &&
        latest.current.conflicts.has(file)
      ) {
        return {
          ok: false,
          message: `${file} は外部の変更と競合しています。解消してから採用してください`,
        };
      }
      const capturedSession = sessionKeyRef.current;
      try {
        const res = await writeAiSkeleton(
          file,
          newChapter,
          skScenes,
          route,
          task,
          model,
          false,
          latest.current.project?.sessionId ?? null,
        );
        if (sessionKeyRef.current !== capturedSession) {
          return { ok: false, message: "作品が切り替わりました" };
        }
        if (res.kind === "saved") {
          applyPlotWritten(res);
          return {
            ok: true,
            message: plotWrittenText(res, "ルートの骨格を書きました"),
            changes: res.changes ?? [],
            priorLineProvenance: res.prior_line_provenance ?? [],
          };
        }
        if (res.kind === "conflict" && file !== null) {
          setConflicts((m) => new Map(m).set(file, { deleted: res.deleted }));
        }
        return {
          ok: false,
          message: plotWrittenText(res, "ルートの骨格を書きました"),
        };
      } catch (e: unknown) {
        return { ok: false, message: String(e) };
      }
    },
    [applyPlotWritten, latest, setConflicts],
  );

  /** 履歴・比較からのアイデア候補追加（session_id 検証付き。T6-08・T6-09）。 */
  const addIdeasWithSession = useCallback(
    async (params: {
      readonly candidates: readonly IdeaCandidate[];
      readonly task: string;
      readonly model: string;
    }): Promise<IdeasAdoptOutcome> => {
      try {
        const res = await addAiIdeas(
          params.candidates,
          params.task,
          params.model,
          false,
          latest.current.project?.sessionId ?? null,
        );
        return {
          ok: true,
          message:
            res.provenance_problem === null
              ? `${res.added.length} 件をアイデアメモへ追加しました`
              : `${res.added.length} 件を追加しました（出自記録エラー：${res.provenance_problem}）`,
        };
      } catch (e: unknown) {
        return { ok: false, message: String(e) };
      }
    },
    [latest],
  );

  const findingMap = useMemo(() => findingLines(aiFindings), [aiFindings]);

  const bumpProposalsVersion = useCallback(
    () => setProposalsVersion((n) => n + 1),
    [],
  );
  const bumpBranchesVersion = useCallback(
    () => setBranchesVersion((n) => n + 1),
    [],
  );
  const bumpDrift = useCallback(() => setDriftVersion((n) => n + 1), []);

  const clearFindingFixResult = useCallback((key: string) => {
    setFindingFixResults((prev) => {
      if (!prev.has(key)) return prev;
      const next = new Map(prev);
      next.delete(key);
      return next;
    });
  }, []);

  return {
    aiRunState,
    aiResults,
    findingFixResults,
    clearFindingFixResult,
    stubSnapshots,
    aiHistory,
    aiFindings,
    findingMap,
    aiProposalFiles,
    bumpProposalsVersion,
    aiAutoRun,
    aiAutoResult,
    aiAutoError,
    aiBranchState,
    bumpBranchesVersion,
    rejectedProposals,
    branchHidden,
    setBranchHidden,
    ideaHidden,
    setIdeaHidden,
    driftHidden,
    setDriftHidden,
    drift,
    driftPending,
    driftError,
    bumpDrift,
    summarizeRun,
    summarizeResult,
    summarizeError,
    aiScreenRequest,
    setAiScreenRequest,
    fieldDecisions,
    hiddenResults,
    hideResult,
    adoptField,
    adoptFieldWithUndo,
    rejectField,
    adoptPendingEntry,
    createPendingEntryWithUndo,
    undoCreatedAiEntry,
    appendConceptEndingWithUndo,
    undoBibleChanges,
    replaceDraft,
    applyW406,
    runTask,
    rewriteSkeleton,
    adoptBranch,
    adoptBranchWithUndo,
    adoptDrift,
    runSummarize,
    cancelSummarize,
    runAuto,
    cancelAuto,
    cancelTaskRun,
    goToFinding,
    adopt,
    adoptWithChanges,
    restoreStoryChanges,
    toggleReject,
    goToProposal,
    dismissFinding,
    importFindings,
    adoptDraftWithUndo,
    adoptSummaryWithUndo,
    undoSummaryAdoption,
    adoptSkeletonWithUndo,
    addIdeasWithSession,
  };
}
