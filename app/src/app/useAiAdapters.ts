import {
  type Dispatch,
  type SetStateAction,
  useEffect,
  useRef,
  useState,
} from "react";
import type { CompareRequest } from "../ai/compare.ts";
import type { FindingFixAi } from "../ai/FindingFixDrawer.tsx";
import { resultShown } from "../ai/fields.ts";
import type {
  FindingFixActionKind,
  PersistentUndoRecord,
} from "../ai/findingFix.ts";
import {
  type AutoRun,
  type FindingRecord,
  findTask,
  ideaRequestRoute,
  isNormalRun,
  isSkeleton,
  type RunResult,
  type RunState,
  resultKey,
  type SkeletonTarget,
  type SummarizeRun,
  type TaskRunner,
} from "../ai/model.ts";
import type { BoundWorkbenchTasks } from "../ai/workbench.ts";
import type {
  CharacterDevAi,
  CharacterDevTask,
} from "../bible/CharacterDevPanel.tsx";
import {
  applyCandidateDecisions,
  findExactCharacterTask,
  type ImpactFixKind,
  isImpactFixOverhaulRequest,
  isImpactFixPlotRequest,
  requestEntryPath,
} from "../bible/characterDev.ts";
import type { ImpactFixRunnerAi } from "../bible/ImpactFixDrawer.tsx";
import { type FieldOrigin, fieldOrigins } from "../bible/origin.ts";
import {
  brainstormKey,
  type IdeaBrainstormAi,
} from "../concept/IdeaBrainstorm.tsx";
import {
  addAiIdeas,
  addTaskTemplate,
  adoptFieldProposals,
  prepareAiTask,
} from "../core/api.ts";
import type {
  AiConnectionChoice,
  AiConnections,
  AiModelRole,
  AiRoleStatus,
  AiTaskInfo,
  AssistData,
  FieldAdoptItem,
  FieldAdoptMode,
  FileChange,
  IdeaCandidate,
  IrDiagnostic,
  PriorFieldProvenance,
  PriorLineProvenance,
  SettingsWrittenExtra,
  Summary,
} from "../core/types.ts";
import type { EditorAiAdapter } from "../editor/EditorAiPanel.tsx";
import { isRephraseSelectionRequest } from "../editor/editorAi.ts";
import type { PlotAi } from "../graph/PlotAiPanel.tsx";
import { aiStatus, type TestRecord } from "../preferences/connection.ts";

export interface UseAiAdaptersOptions {
  readonly hasProject: boolean;
  /** 作品切替時にキャラ深掘りAIキャッシュ等を安全に初期化するための識別子。 */
  readonly projectRoot: string | null;
  readonly openSeq: number;
  readonly aiState: AiConnections | null;
  readonly aiTests: ReadonlyMap<string, TestRecord>;
  readonly aiTasks: readonly AiTaskInfo[] | null;
  readonly aiTaskConnections: readonly AiConnectionChoice[];
  readonly aiRoles?: readonly AiRoleStatus[];
  readonly aiHasActiveRoles?: boolean;
  readonly aiActiveConnection: string | null;
  readonly extraActiveRuns?: number;
  readonly onLaunchCompare?: (request: CompareRequest) => void;
  readonly aiRunState: RunState | null;
  readonly aiAutoRun: AutoRun | null;
  readonly summarizeRun: SummarizeRun | null;
  readonly aiResults: ReadonlyMap<string, RunResult>;
  readonly findingFixResults?: ReadonlyMap<string, RunResult>;
  readonly clearFindingFixResult?: (key: string) => void;
  readonly aiFindings: readonly FindingRecord[];
  readonly hiddenResults: ReadonlySet<number>;
  readonly ideaHidden: ReadonlySet<string>;
  readonly chooseTaskConnection: (
    task: string,
    connection: string | null,
    role?: AiModelRole | null,
  ) => Promise<void>;
  readonly runTask: (
    info: AiTaskInfo,
    scene: string | null,
    digest: string | null,
    target?: SkeletonTarget,
  ) => number | null;
  readonly cancelTaskRun: () => void;
  readonly hideResult: (run: number) => void;
  readonly setIdeasVersion: Dispatch<SetStateAction<number>>;
  readonly setSettingsVersion: Dispatch<SetStateAction<number>>;
  readonly setAiFieldMap: Dispatch<
    SetStateAction<ReadonlyMap<string, FieldOrigin>>
  >;
}

/** 各画面（企画・設定DB・フロー・プロット表示・タイトルバー）へ渡す AI 操作の橋渡し（T3-10・T4-4・T4-5・T4-29・T4-37・T4-38）。 */
export function useAiAdapters(opts: UseAiAdaptersOptions) {
  const {
    hasProject,
    projectRoot,
    openSeq,
    aiState,
    aiTests,
    aiTasks,
    aiTaskConnections,
    aiRoles = [],
    aiHasActiveRoles = false,
    aiActiveConnection,
    extraActiveRuns = 0,
    onLaunchCompare,
    aiRunState,
    aiAutoRun,
    summarizeRun,
    aiResults,
    findingFixResults,
    clearFindingFixResult,
    aiFindings,
    hiddenResults,
    ideaHidden,
    chooseTaskConnection,
    runTask,
    cancelTaskRun,
    hideResult,
    setIdeasVersion,
    setSettingsVersion,
    setAiFieldMap,
  } = opts;

  /** ネタ出しでメモにした候補（回と順番。T4-29）。 */
  const [brainstormAdded, setBrainstormAdded] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  /** キャラ深掘りAIの採用・却下の決定（タブやエントリを切り替えても保持する。T4-39）。 */
  const [charDecisions, setCharDecisions] = useState<
    ReadonlyMap<string, "adopted" | "rejected">
  >(() => new Map());
  /** キャラ深掘りAIでアイデアメモへ保存済みのキー（重複作成を防ぐ。T4-39）。 */
  const [charSavedKeys, setCharSavedKeys] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  /**
   * キャラ深掘りAIの「最後に成功した結果」（`taskId\0entryPath` ごと。別キャラで実行したり再実行を
   * 失敗・取り消ししても前の質問や回答欄・案を失わない。T4-39）。
   */
  const [charOkResults, setCharOkResults] = useState<
    ReadonlyMap<string, Extract<RunResult, { readonly kind: "ok" }>>
  >(() => new Map());
  /** キャラ深掘りAIの直近の失敗（`taskId\0entryPath` ごと）。 */
  const [charFailResults, setCharFailResults] = useState<
    ReadonlyMap<string, Extract<RunResult, { readonly kind: "failed" }>>
  >(() => new Map());
  /** キャラ深掘りAIの実行中タスクの対象エントリ（別キャラ画面への実行中表示漏れを防ぐ）。 */
  const [charRunningTarget, setCharRunningTarget] = useState<{
    readonly task: string;
    readonly entry: string | null;
  } | null>(null);
  /** T5-05 影響指摘からの修正案キャッシュ（`findingKey` ごとに保持し通常タブと分離する）。 */
  const [impactFixOk, setImpactFixOk] = useState<
    ReadonlyMap<string, Extract<RunResult, { readonly kind: "ok" }>>
  >(() => new Map());
  const [impactFixFail, setImpactFixFail] = useState<
    ReadonlyMap<string, Extract<RunResult, { readonly kind: "failed" }>>
  >(() => new Map());
  const [impactFixRunning, setImpactFixRunning] = useState<{
    readonly findingKey: string;
    readonly task: string;
    readonly request: string;
  } | null>(null);
  const impactFixActiveRef = useRef<{
    readonly findingKey: string;
    readonly task: string;
    readonly request: string;
    readonly runId: number;
  } | null>(null);
  /** T5-07 エディタ右パネル「言い換え」の専用結果キャッシュ（AI画面の rephrase と衝突させない）。 */
  const [editorRephraseRes, setEditorRephraseRes] = useState<RunResult | null>(
    null,
  );
  const [editorRephraseRunning, setEditorRephraseRunning] = useState<{
    readonly run: number;
    readonly scene: string | null;
  } | null>(null);
  /** 現在の作品セッション識別子（作品切替後に遅延解決した旧セッションのキャッシュ汚染を防ぐ）。 */
  const sessionKey = `${projectRoot ?? ""}\u0000${openSeq}`;
  const sessionKeyRef = useRef(sessionKey);
  sessionKeyRef.current = sessionKey;
  /** 最後に処理したセッション（作品切替直後の古い aiResults による再キャッシュを防ぐ）。 */
  const lastResetSession = useRef(sessionKey);

  // 作品を開き直したら、キャラ深掘りAIのキャッシュ・決定・保存済みマーク・ネタ出しマークをすべて初期化する。
  useEffect(() => {
    void projectRoot;
    void openSeq;
    lastResetSession.current = `${projectRoot ?? ""}\u0000${openSeq}`;
    setBrainstormAdded(new Set());
    setCharDecisions(new Map());
    setCharSavedKeys(new Set());
    setCharOkResults(new Map());
    setCharFailResults(new Map());
    setCharRunningTarget(null);
    setImpactFixOk(new Map());
    setImpactFixFail(new Map());
    setImpactFixRunning(null);
    impactFixActiveRef.current = null;
    setEditorRephraseRes(null);
    setEditorRephraseRunning(null);
  }, [projectRoot, openSeq]);

  // プロットとフローへの支援（T3-10）に使うタスク。組み込みの名前のタスク、無ければ出力の形が合うもの。
  const branchTask = findTask(
    aiTasks,
    "branch_ideas",
    (t) => t.level === "propose" && t.output === "proposals",
  );
  const questionTask = findTask(aiTasks, "concept_questions", () => false);
  const sortTask = findTask(aiTasks, "idea_sort", (t) => t.output === "ideas");
  const skeletonTask = findTask(aiTasks, "route_skeleton", isSkeleton);
  const conceptDraftTask = findTask(
    aiTasks,
    "draft_concept",
    (t) => t.output === "concept",
  );
  const conceptDraftAll =
    conceptDraftTask === null
      ? undefined
      : aiResults.get(conceptDraftTask.task.id);
  const conceptDraftResult = resultShown(conceptDraftAll?.run, hiddenResults)
    ? conceptDraftAll
    : undefined;
  const entriesTask = findTask(
    aiTasks,
    "draft_entries",
    (t) => t.output === "entries",
  );

  /** ネタ出し（T4-29）：方向性と数（`route` の JSON）で実行し、選んだ候補をメモにする。 */
  const brainstormTask = findTask(
    aiTasks,
    "idea_brainstorm",
    (t) => t.output === "idea_candidates",
  );
  const brainstormAll =
    brainstormTask === null ? undefined : aiResults.get(brainstormTask.task.id);
  const brainstormResult = resultShown(brainstormAll?.run, hiddenResults)
    ? brainstormAll
    : undefined;

  const brainstormRunner = (request: string): TaskRunner => ({
    info: brainstormTask,
    running: aiRunState,
    connections: aiTaskConnections,
    roles: aiRoles,
    activeConnection: aiActiveConnection,
    onChooseConnection: chooseTaskConnection,
    onPrepare: (task, scene, extra) =>
      prepareAiTask(
        task,
        scene,
        request,
        extra?.refine ?? null,
        extra?.fixHint ?? null,
      ),
    onRun: (info, scene, digest, extra) =>
      runTask(info, scene, digest, {
        route: request,
        file: null,
        newChapter: null,
        refine: extra?.refine ?? null,
        fixHint: extra?.fixHint ?? null,
        writePolicy: extra?.writePolicy,
        origin: extra?.origin,
      }),
    onCancel: cancelTaskRun,
  });

  /**
   * ネタ出し（T4-29）の、画面ごとの持ち方：企画の画面はルートを添えずに依頼した結果（足したメモは未整理）、
   * プロット表示はルートを添えて依頼した結果（列ごとに見分ける。足したメモは採用で、列のルートをタグに足す。T4-38）。
   */
  const brainstormAiFor = (plot: boolean): IdeaBrainstormAi => {
    const request =
      brainstormResult === undefined || brainstormResult.kind === "cancelled"
        ? null
        : (brainstormResult.request ?? null);
    const mine =
      brainstormResult !== undefined &&
      (ideaRequestRoute(request) !== undefined) === plot;
    return {
      available: brainstormTask !== null,
      runner: brainstormRunner,
      result: !mine
        ? null
        : brainstormResult?.kind === "ok"
          ? {
              run: brainstormResult.run,
              ok: true,
              candidates: brainstormResult.ideaCandidates,
              request,
              refineError: brainstormResult.refineError ?? null,
            }
          : brainstormResult?.kind === "failed"
            ? {
                run: brainstormResult.run,
                ok: false,
                message: brainstormResult.message,
                request,
              }
            : null,
      added: brainstormAdded,
      onAdd: async (run, indexes) => {
        if (
          brainstormTask === null ||
          brainstormResult?.kind !== "ok" ||
          brainstormResult.run !== run
        )
          return {
            count: 0,
            problem: "結果が古くなりました。もう一度依頼します",
          };
        const route = plot ? ideaRequestRoute(request) : undefined;
        const candidates = indexes.flatMap((i) => {
          const c = brainstormResult.ideaCandidates[i];
          if (c === undefined) return [];
          // 列のルートをタグに足す（もうあれば足さない）。
          return [
            typeof route === "string" && !c.tags.includes(route)
              ? { ...c, tags: [...c.tags, route] }
              : c,
          ];
        });
        const r = await addAiIdeas(
          candidates,
          brainstormTask.task.id,
          brainstormResult.model,
          plot,
        );
        // 追加した項目（前から順）にマークを付ける。途中で失敗しても、追加した項目は一覧に出す。
        const done = indexes
          .slice(0, r.added.length)
          .map((i) => brainstormKey(run, i));
        setBrainstormAdded((s) => new Set([...s, ...done]));
        setIdeasVersion((n) => n + 1);
        setAiFieldMap(fieldOrigins(r.ai_fields));
        return {
          count: r.added.length,
          problem: r.provenance_problem,
        };
      },
      onDismiss: hideResult,
      onAddTask: async () => {
        await addTaskTemplate("idea_brainstorm");
        setSettingsVersion((n) => n + 1);
        return null;
      },
      otherRunning:
        aiRunState !== null &&
        (!isNormalRun(aiRunState) ||
          aiRunState.task !== brainstormTask?.task.id),
    };
  };

  /**
   * プロットへの AI 支援（T4-37）：あらすじの下書き、カードからあらすじへ（依頼は対象のルートと方向性の JSON）、
   * あらすじをカードに分割する（ルートの骨格。依頼はルートの名前。書かずに候補として見せる）。
   */
  const plotDraftTask = findTask(
    aiTasks,
    "draft_plot",
    (t) => t.output === "plot" && t.level === "generate",
  );
  const plotSyncTask = findTask(
    aiTasks,
    "plot_sync",
    (t) => t.output === "plot" && t.level === "propose",
  );
  const plotTaskOf = (
    info: AiTaskInfo | null,
    preview: boolean,
  ): PlotAi["draft"] => {
    const rawResult = info === null ? undefined : aiResults.get(info.task.id);
    // 影響確認のあらすじ修正案（impact_fix: true）で実行した plot_sync 結果はプロット画面へ混ぜない（T5-05）。
    const result =
      rawResult !== undefined &&
      rawResult.kind !== "cancelled" &&
      isImpactFixPlotRequest(rawResult.request)
        ? undefined
        : rawResult;
    const blockedByImpact =
      impactFixRunning !== null &&
      info !== null &&
      impactFixRunning.task === info.task.id;
    const blockedByDrawer = aiRunState !== null && !isNormalRun(aiRunState);
    return {
      id: info?.task.id ?? null,
      runner: (request) => ({
        info,
        running: blockedByImpact ? null : aiRunState,
        connections: aiTaskConnections,
        roles: aiRoles,
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene, extra) =>
          prepareAiTask(
            task,
            scene,
            request,
            extra?.refine ?? null,
            extra?.fixHint ?? null,
          ),
        onRun: (i, scene, digest, extra) => {
          const started = runTask(i, scene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview,
            refine: extra?.refine ?? null,
            fixHint: extra?.fixHint ?? null,
            writePolicy: extra?.writePolicy,
            origin: extra?.origin,
          });
          if (started === null) return;
          impactFixActiveRef.current = null;
          setImpactFixRunning(null);
        },
        onCancel: cancelTaskRun,
      }),
      result: resultShown(result?.run, hiddenResults) ? result : undefined,
      running:
        info !== null &&
        isNormalRun(aiRunState) &&
        aiRunState?.task === info.task.id &&
        !blockedByImpact,
      blockedReason: blockedByImpact
        ? "影響確認のあらすじ修正案を作成しています"
        : blockedByDrawer
          ? "指摘・診断の修正案を作成しています"
          : null,
    };
  };

  /** カード案とプロットの点検（T4-38）。 */
  const plotAlternativesTask = findTask(
    aiTasks,
    "plot_alternatives",
    (t) => t.output === "plot_candidates",
  );
  const plotReviewTask = findTask(
    aiTasks,
    "plot_review",
    (t) =>
      t.output === "findings" && t.context.some((c) => c.kind === "plot_order"),
  );
  const plotReview = plotTaskOf(plotReviewTask, false);

  /** 前に作った作品に無い、プロットのタスクの定義（ひな形から足せる。T4-37・T4-38）。 */
  const missingPlotTasks = (
    [
      ["draft_plot", plotDraftTask],
      ["plot_sync", plotSyncTask],
      ["plot_alternatives", plotAlternativesTask],
      ["plot_review", plotReviewTask],
    ] as const
  )
    .filter(([, info]) => info === null)
    .map(([id]) => id);

  const plotAi: PlotAi = {
    draft: plotTaskOf(plotDraftTask, false),
    sync: plotTaskOf(plotSyncTask, false),
    skeleton: plotTaskOf(skeletonTask, true),
    alternatives: plotTaskOf(plotAlternativesTask, false),
    review: {
      ...plotReview,
      findings:
        plotReview.result?.kind === "ok" && plotReviewTask !== null
          ? aiFindings
              .filter(
                (r) =>
                  r.task === plotReviewTask.task.id &&
                  r.run === plotReview.result?.run,
              )
              .map((r) => r.finding)
          : [],
    },
    brainstorm: brainstormAiFor(true),
    onHide: hideResult,
    onAddTasks:
      aiTasks !== null && missingPlotTasks.length > 0
        ? async () => {
            try {
              for (const id of missingPlotTasks) await addTaskTemplate(id);
              setSettingsVersion((n) => n + 1);
              return null;
            } catch (e) {
              return String(e);
            }
          }
        : null,
  };

  const entriesAll =
    entriesTask === null ? undefined : aiResults.get(entriesTask.task.id);
  const entriesResult = resultShown(entriesAll?.run, hiddenResults)
    ? entriesAll
    : undefined;

  /** キャラクター深掘りAI（T4-39、D095）：ID・output・level の厳密一致（破損時の別タスク誤遷移を防ぐ）。 */
  const charCandidatesTask = findExactCharacterTask(
    aiTasks,
    "character_candidates",
    "field_candidates",
    "propose",
  );
  const charQuestionsTask = findExactCharacterTask(
    aiTasks,
    "character_questions",
    "entry_questions",
    "review",
  );
  const charFromAnswersTask = findExactCharacterTask(
    aiTasks,
    "character_from_answers",
    "field_candidates",
    "propose",
  );
  const charDialogueTask = findExactCharacterTask(
    aiTasks,
    "character_dialogue",
    "dialogue",
    "propose",
  );
  const charDialogueReflectTask = findExactCharacterTask(
    aiTasks,
    "character_dialogue_reflect",
    "field_candidates",
    "propose",
  );
  const charOverhaulTask = findExactCharacterTask(
    aiTasks,
    "character_overhaul",
    "field_candidates",
    "propose",
  );
  const charImpactScanTask = findExactCharacterTask(
    aiTasks,
    "character_impact_scan",
    "impact_findings",
    "review",
  );
  const impactFixSceneTask = findExactCharacterTask(
    aiTasks,
    "impact_fix_scene",
    "diff",
    "propose",
  );
  const findingFixSceneTask = findExactCharacterTask(
    aiTasks,
    "finding_fix_scene",
    "diff",
    "propose",
  );

  useEffect(() => {
    if (aiResults.size === 0) return;
    if (lastResetSession.current !== sessionKey) return;
    const activeFix = impactFixActiveRef.current;
    if (activeFix !== null) {
      const fixRes = aiResults.get(activeFix.task);
      if (
        fixRes !== undefined &&
        (fixRes.sessionKey === undefined || fixRes.sessionKey === sessionKey) &&
        fixRes.run === activeFix.runId
      ) {
        if (fixRes.kind === "ok") {
          setImpactFixOk((prev) => {
            if (prev.get(activeFix.findingKey)?.run === fixRes.run) return prev;
            const next = new Map(prev);
            next.set(activeFix.findingKey, fixRes);
            return next;
          });
          setImpactFixFail((prev) => {
            if (!prev.has(activeFix.findingKey)) return prev;
            const next = new Map(prev);
            next.delete(activeFix.findingKey);
            return next;
          });
        } else if (fixRes.kind === "failed") {
          setImpactFixFail((prev) => {
            if (prev.get(activeFix.findingKey)?.run === fixRes.run) return prev;
            const next = new Map(prev);
            next.set(activeFix.findingKey, fixRes);
            return next;
          });
        }
        impactFixActiveRef.current = null;
      }
    }
    const rephraseRes = aiResults.get("rephrase");
    if (
      rephraseRes !== undefined &&
      rephraseRes.kind !== "cancelled" &&
      (rephraseRes.sessionKey === undefined ||
        rephraseRes.sessionKey === sessionKey) &&
      isRephraseSelectionRequest(rephraseRes.request)
    ) {
      setEditorRephraseRes((prev) =>
        prev?.run === rephraseRes.run ? prev : rephraseRes,
      );
    }
    const ids = [
      "character_candidates",
      "character_questions",
      "character_from_answers",
      "character_dialogue",
      "character_dialogue_reflect",
      "character_overhaul",
      "character_impact_scan",
    ];
    for (const id of ids) {
      const res = aiResults.get(id);
      if (
        res === undefined ||
        res.kind === "cancelled" ||
        (res.sessionKey !== undefined && res.sessionKey !== sessionKey)
      ) {
        continue;
      }
      // 影響確認の他エントリ修正案として実行した character_overhaul は通常の見直しタブへ混ぜない。
      if (
        id === "character_overhaul" &&
        isImpactFixOverhaulRequest(res.request)
      ) {
        continue;
      }
      const entry = requestEntryPath(res.request);
      if (entry === null) continue;
      const cacheKey = `${id}\u0000${entry}`;
      if (res.kind === "ok") {
        setCharOkResults((prev) => {
          if (prev.get(cacheKey)?.run === res.run) return prev;
          const next = new Map(prev);
          next.set(cacheKey, res);
          return next;
        });
        setCharFailResults((prev) => {
          if (!prev.has(cacheKey)) return prev;
          const next = new Map(prev);
          next.delete(cacheKey);
          return next;
        });
      } else {
        setCharFailResults((prev) => {
          if (prev.get(cacheKey)?.run === res.run) return prev;
          const next = new Map(prev);
          next.set(cacheKey, res);
          return next;
        });
      }
    }
  }, [aiResults, sessionKey]);

  useEffect(() => {
    if (aiRunState === null) {
      if (charRunningTarget !== null) setCharRunningTarget(null);
      if (impactFixRunning !== null) setImpactFixRunning(null);
      if (editorRephraseRunning !== null) setEditorRephraseRunning(null);
      // キャンセル等で実行が終わった場合、完了済みの結果が既にあれば上の effect で回収済み、無ければ参照を掃除する。
      if (
        impactFixActiveRef.current !== null &&
        aiResults.get(impactFixActiveRef.current.task)?.run !==
          impactFixActiveRef.current.runId
      ) {
        impactFixActiveRef.current = null;
      }
    }
  }, [
    aiRunState,
    aiResults,
    charRunningTarget,
    impactFixRunning,
    editorRephraseRunning,
  ]);

  const impactFixTaskForKind = (kind: ImpactFixKind): AiTaskInfo | null => {
    if (kind === "scene") return impactFixSceneTask;
    if (kind === "entry") return charOverhaulTask;
    return plotSyncTask;
  };

  const impactFixRunnerAi: ImpactFixRunnerAi = {
    runner: (findingKey, kind, request, targetScene) => {
      const info = impactFixTaskForKind(kind);
      return {
        info,
        running:
          aiRunState !== null &&
          info !== null &&
          aiRunState.task === info.task.id &&
          impactFixRunning !== null &&
          impactFixRunning.findingKey === findingKey
            ? aiRunState
            : null,
        connections: aiTaskConnections,
        roles: aiRoles,
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene, extra) =>
          prepareAiTask(
            task,
            scene ?? targetScene,
            request,
            extra?.refine ?? null,
            extra?.fixHint ?? null,
          ),
        onRun: (i, scene, digest, extra) => {
          const started = runTask(i, scene ?? targetScene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview: false,
            refine: extra?.refine ?? null,
            fixHint: extra?.fixHint ?? null,
            writePolicy: extra?.writePolicy,
            origin: extra?.origin,
          });
          if (started === null) return;
          impactFixActiveRef.current = {
            findingKey,
            task: i.task.id,
            request,
            runId: started,
          };
          setImpactFixRunning({ findingKey, task: i.task.id, request });
        },
        onCancel: cancelTaskRun,
      };
    },
    resultFor: (findingKey) => {
      const okRaw = impactFixOk.get(findingKey);
      const failRaw = impactFixFail.get(findingKey);
      return {
        ok:
          okRaw !== undefined && resultShown(okRaw.run, hiddenResults)
            ? okRaw
            : null,
        failed:
          failRaw !== undefined && resultShown(failRaw.run, hiddenResults)
            ? failRaw
            : null,
      };
    },
    runningForOther: (findingKey) =>
      aiRunState !== null &&
      impactFixRunning !== null &&
      impactFixRunning.findingKey !== findingKey,
    otherTaskRunning: (kind) => {
      if (aiRunState === null) return false;
      const info = impactFixTaskForKind(kind);
      if (info === null) return true;
      if (impactFixRunning !== null) return false;
      return true;
    },
    onDismiss: (findingKey, run) => {
      hideResult(run);
      setImpactFixOk((prev) => {
        if (prev.get(findingKey)?.run !== run) return prev;
        const next = new Map(prev);
        next.delete(findingKey);
        return next;
      });
      setImpactFixFail((prev) => {
        if (prev.get(findingKey)?.run !== run) return prev;
        const next = new Map(prev);
        next.delete(findingKey);
        return next;
      });
    },
  };

  // Wave 1（T6-06、D103）：全指摘カード・検証診断共通の修正ランナー（RunOrigin で通常結果と完全分離）。
  const findingFixTaskFor = (kind: FindingFixActionKind): AiTaskInfo | null => {
    switch (kind) {
      case "scene_diff":
        return findingFixSceneTask;
      case "plot":
        return plotSyncTask;
      case "branch":
        return branchTask;
      case "concept":
      case "append_ending":
        return conceptDraftTask;
      case "entry":
        return charOverhaulTask;
      case "create_entry":
        return entriesTask;
    }
  };

  const isRunForOriginKey = (
    state: RunState | null,
    originKey: string,
  ): boolean => {
    if (state === null || state.origin === undefined) return false;
    if (state.origin.kind === "finding_fix") {
      return state.origin.findingKey === originKey;
    }
    if (state.origin.kind === "diagnostic_fix") {
      return state.origin.diagnosticKey === originKey;
    }
    return false;
  };

  const findingFixRunnerAi: Pick<
    FindingFixAi,
    "runner" | "resultFor" | "isRunningFor" | "otherRunning" | "onDismiss"
  > = {
    runner: ({ originKey, origin, actionKind, route, scene, fixHint }) => {
      const info = findingFixTaskFor(actionKind);
      return {
        info,
        running:
          isRunForOriginKey(aiRunState, originKey) &&
          info !== null &&
          aiRunState?.task === info.task.id
            ? aiRunState
            : null,
        connections: aiTaskConnections,
        roles: aiRoles,
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, sc, extra) =>
          prepareAiTask(
            task,
            sc ?? scene,
            route,
            extra?.refine ?? null,
            extra?.fixHint ?? fixHint,
          ),
        onRun: (i, sc, digest, extra) => {
          runTask(i, sc ?? scene, digest, {
            route,
            file: null,
            newChapter: null,
            preview: false,
            refine: extra?.refine ?? null,
            fixHint: extra?.fixHint ?? fixHint,
            writePolicy: "propose",
            origin: extra?.origin ?? origin,
          });
        },
        onCancel: cancelTaskRun,
      };
    },
    resultFor: (originKey) => {
      const raw = findingFixResults?.get(originKey);
      if (raw === undefined) return null;
      return resultShown(raw.run, hiddenResults) ? raw : null;
    },
    isRunningFor: (originKey) => isRunForOriginKey(aiRunState, originKey),
    otherRunning: (originKey) =>
      aiRunState !== null && !isRunForOriginKey(aiRunState, originKey),
    onDismiss: (originKey, run) => {
      hideResult(run);
      clearFindingFixResult?.(originKey);
    },
  };

  const charTaskOf = (info: AiTaskInfo | null): CharacterDevTask => {
    const ownedByImpactFix =
      impactFixRunning !== null &&
      info !== null &&
      impactFixRunning.task === info.task.id;
    const ownedByDrawer = aiRunState !== null && !isNormalRun(aiRunState);
    return {
      id: info?.task.id ?? null,
      runner: (request) => ({
        info,
        running:
          ownedByImpactFix ||
          ownedByDrawer ||
          (aiRunState !== null &&
            info !== null &&
            aiRunState.task === info.task.id &&
            charRunningTarget !== null &&
            charRunningTarget.task === info.task.id &&
            charRunningTarget.entry !== requestEntryPath(request))
            ? null
            : aiRunState,
        connections: aiTaskConnections,
        roles: aiRoles,
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene, extra) =>
          prepareAiTask(
            task,
            scene,
            request,
            extra?.refine ?? null,
            extra?.fixHint ?? null,
          ),
        onRun: (i, scene, digest, extra) => {
          const started = runTask(i, scene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview: false,
            refine: extra?.refine ?? null,
            fixHint: extra?.fixHint ?? null,
            writePolicy: extra?.writePolicy,
            origin: extra?.origin,
          });
          if (started === null) return;
          impactFixActiveRef.current = null;
          setImpactFixRunning(null);
          setCharRunningTarget({
            task: i.task.id,
            entry: requestEntryPath(request),
          });
        },
        onCancel: cancelTaskRun,
      }),
      resultFor: (entryPath: string) => {
        if (info === null) return { ok: null, failed: null };
        const cacheKey = `${info.task.id}\u0000${entryPath}`;
        const okRaw = charOkResults.get(cacheKey);
        const failRaw = charFailResults.get(cacheKey);
        return {
          ok:
            okRaw !== undefined && resultShown(okRaw.run, hiddenResults)
              ? okRaw
              : null,
          failed:
            failRaw !== undefined && resultShown(failRaw.run, hiddenResults)
              ? failRaw
              : null,
        };
      },
      runningForOtherEntry: (entryPath: string) =>
        !ownedByImpactFix &&
        !ownedByDrawer &&
        aiRunState !== null &&
        info !== null &&
        aiRunState.task === info.task.id &&
        charRunningTarget !== null &&
        charRunningTarget.task === info.task.id &&
        charRunningTarget.entry !== entryPath,
      otherTaskRunning:
        ownedByImpactFix ||
        ownedByDrawer ||
        (aiRunState !== null &&
          (info === null || aiRunState.task !== info.task.id)),
    };
  };

  const characterDevAi: CharacterDevAi = {
    candidates: charTaskOf(charCandidatesTask),
    questions: charTaskOf(charQuestionsTask),
    fromAnswers: charTaskOf(charFromAnswersTask),
    dialogue: charTaskOf(charDialogueTask),
    dialogueReflect: charTaskOf(charDialogueReflectTask),
    overhaul: charTaskOf(charOverhaulTask),
    impactScan: charTaskOf(charImpactScanTask),
    decisions: charDecisions,
    savedKeys: charSavedKeys,
    onMarkDecision: (
      run: number,
      candidateIndex: number,
      items: readonly { readonly key: string; readonly mode: FieldAdoptMode }[],
      decision: "adopted" | "rejected",
    ) =>
      setCharDecisions((prev) =>
        applyCandidateDecisions(prev, run, candidateIndex, items, decision),
      ),
    onResetDecision: (decisionKey: string) =>
      setCharDecisions((prev) => {
        if (!prev.has(decisionKey)) return prev;
        const next = new Map(prev);
        next.delete(decisionKey);
        return next;
      }),
    onResetDecisions: (decisionKeys: readonly string[]) =>
      setCharDecisions((prev) => {
        if (decisionKeys.length === 0) return prev;
        let changed = false;
        const next = new Map(prev);
        for (const key of decisionKeys) {
          if (next.delete(key)) changed = true;
        }
        return changed ? next : prev;
      }),
    onDismiss: hideResult,
    onSaveIdea: async (
      memoKey: string,
      candidate: IdeaCandidate,
      task: string,
      model: string,
    ) => {
      const startedSession = sessionKeyRef.current;
      try {
        const r = await addAiIdeas([candidate], task, model, false);
        if (sessionKeyRef.current !== startedSession) {
          return { saved: false, problem: "作品が切り替わりました" };
        }
        const saved = r.added.length > 0;
        if (saved) {
          setCharSavedKeys((prev) => new Set([...prev, memoKey]));
          setIdeasVersion((n) => n + 1);
          setAiFieldMap(fieldOrigins(r.ai_fields));
        }
        return { saved, problem: r.provenance_problem };
      } catch (e) {
        return { saved: false, problem: String(e) };
      }
    },
  };

  /** 設定の下書き（T4-5）：対象のエントリ（null ならまとめて）で実行する。 */
  const entriesRunner = (target: string | null): TaskRunner => ({
    info: entriesTask,
    running: aiRunState,
    connections: aiTaskConnections,
    roles: aiRoles,
    activeConnection: aiActiveConnection,
    onChooseConnection: chooseTaskConnection,
    onPrepare: (task, scene, extra) =>
      prepareAiTask(
        task,
        scene,
        target,
        extra?.refine ?? null,
        extra?.fixHint ?? null,
      ),
    onRun: (info, scene, digest, extra) =>
      runTask(
        info,
        scene,
        digest,
        target === null && extra === undefined
          ? undefined
          : {
              route: target,
              file: null,
              newChapter: null,
              refine: extra?.refine ?? null,
              fixHint: extra?.fixHint ?? null,
              writePolicy: extra?.writePolicy,
              origin: extra?.origin,
            },
      ),
    onCancel: cancelTaskRun,
  });

  /** ほかの画面から1つのタスクを実行する（実行はAI実行の画面と同じ）。 */
  const runnerOf = (info: AiTaskInfo | null): TaskRunner => ({
    info,
    running: aiRunState,
    connections: aiTaskConnections,
    roles: aiRoles,
    activeConnection: aiActiveConnection,
    onChooseConnection: chooseTaskConnection,
    onPrepare: (task, scene, extra) =>
      prepareAiTask(
        task,
        scene,
        null,
        extra?.refine ?? null,
        extra?.fixHint ?? null,
      ),
    onRun: (i, scene, digest, extra) =>
      runTask(
        i,
        scene,
        digest,
        extra === undefined
          ? undefined
          : {
              route: null,
              file: null,
              newChapter: null,
              refine: extra.refine ?? null,
              fixHint: extra.fixHint ?? null,
              writePolicy: extra.writePolicy,
              origin: extra.origin,
            },
      ),
    onCancel: cancelTaskRun,
  });

  // T5-07：本文エディタ右パネルの 1 クリック AI 支援用アダプタ（欠損時に別タスクへ誤フォールバックしないよう厳密一致）。
  const toneCheckTask = findExactCharacterTask(
    aiTasks,
    "tone_check",
    "findings",
    "review",
  );
  const settingCheckTask = findExactCharacterTask(
    aiTasks,
    "setting_check",
    "findings",
    "review",
  );
  const draftStubTask = findExactCharacterTask(
    aiTasks,
    "draft_stub",
    "draft",
    "generate",
  );
  const rephraseTask = findExactCharacterTask(
    aiTasks,
    "rephrase",
    "diff",
    "propose",
  );
  const continueSceneTask = findExactCharacterTask(
    aiTasks,
    "continue_scene",
    "continuation_candidates",
    "propose",
  );

  const visibleResultOf = (task: AiTaskInfo | null): RunResult | null => {
    if (task === null) return null;
    const raw = aiResults.get(task.task.id);
    if (
      raw === undefined ||
      (raw.sessionKey !== undefined && raw.sessionKey !== sessionKey)
    ) {
      return null;
    }
    return resultShown(raw.run, hiddenResults) ? raw : null;
  };
  const sceneRunnerOf = (
    info: AiTaskInfo | null,
    sceneId: string | null,
  ): TaskRunner => ({
    info,
    running:
      aiRunState !== null &&
      info !== null &&
      aiRunState.task === info.task.id &&
      aiRunState.scene === sceneId &&
      (aiRunState.origin?.kind ?? "normal") === "normal"
        ? aiRunState
        : null,
    connections: aiTaskConnections,
    roles: aiRoles,
    activeConnection: aiActiveConnection,
    onChooseConnection: chooseTaskConnection,
    onPrepare: (task, scene, extra) =>
      prepareAiTask(
        task,
        scene,
        null,
        extra?.refine ?? null,
        extra?.fixHint ?? null,
      ),
    onRun: (i, scene, digest, extra) => {
      runTask(
        i,
        scene,
        digest,
        extra === undefined
          ? undefined
          : {
              route: null,
              file: null,
              newChapter: null,
              refine: extra.refine ?? null,
              fixHint: extra.fixHint ?? null,
              writePolicy: extra.writePolicy,
              origin: extra.origin,
            },
      );
    },
    onCancel: cancelTaskRun,
  });

  const editorAi: EditorAiAdapter = {
    toneCheck: {
      runner: (sceneId) => sceneRunnerOf(toneCheckTask, sceneId),
      result: visibleResultOf(toneCheckTask),
      onDismiss: hideResult,
    },
    settingCheck: {
      runner: (sceneId) => sceneRunnerOf(settingCheckTask, sceneId),
      result: visibleResultOf(settingCheckTask),
      onDismiss: hideResult,
    },
    draftStub: {
      runner: (sceneId) => sceneRunnerOf(draftStubTask, sceneId),
      result: visibleResultOf(draftStubTask),
      onDismiss: hideResult,
    },
    rephrase: {
      runner: (request, sceneId) => ({
        info: rephraseTask,
        running:
          aiRunState !== null &&
          rephraseTask !== null &&
          aiRunState.task === rephraseTask.task.id &&
          editorRephraseRunning !== null &&
          editorRephraseRunning.run === aiRunState.run &&
          editorRephraseRunning.scene === sceneId
            ? aiRunState
            : null,
        connections: aiTaskConnections,
        roles: aiRoles,
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene, extra) =>
          prepareAiTask(
            task,
            scene,
            request,
            extra?.refine ?? null,
            extra?.fixHint ?? null,
          ),
        onRun: (info, scene, digest, extra) => {
          const started = runTask(info, scene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview: false,
            refine: extra?.refine ?? null,
            fixHint: extra?.fixHint ?? null,
            writePolicy: extra?.writePolicy,
            origin: extra?.origin,
          });
          if (started === null) return;
          setEditorRephraseRunning({ run: started, scene });
        },
        onCancel: cancelTaskRun,
      }),
      result:
        editorRephraseRes !== null &&
        resultShown(editorRephraseRes.run, hiddenResults)
          ? editorRephraseRes
          : null,
      onDismiss: (run) => {
        hideResult(run);
        setEditorRephraseRes((prev) => (prev?.run === run ? null : prev));
      },
    },
    continueScene: {
      runner: (request, sceneId) => ({
        info: continueSceneTask,
        running:
          isNormalRun(aiRunState) &&
          continueSceneTask !== null &&
          aiRunState?.task === continueSceneTask.task.id &&
          aiRunState.scene === sceneId
            ? aiRunState
            : null,
        connections: aiTaskConnections,
        roles: aiRoles,
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene, extra) =>
          prepareAiTask(
            task,
            scene,
            request,
            extra?.refine ?? null,
            extra?.fixHint ?? null,
          ),
        onRun: (info, scene, digest, extra) => {
          runTask(info, scene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview: false,
            refine: extra?.refine ?? null,
            fixHint: extra?.fixHint ?? null,
            writePolicy: extra?.writePolicy,
            origin: extra?.origin,
          });
        },
        onCancel: cancelTaskRun,
      }),
      result: visibleResultOf(continueSceneTask),
      onDismiss: hideResult,
    },
    otherTaskRunning: (taskId, sceneId) => {
      if (aiRunState === null) return false;
      if ((aiRunState.origin?.kind ?? "normal") !== "normal") return true;
      if (taskId === null || aiRunState.task !== taskId) return true;
      if (taskId === "rephrase") {
        return (
          editorRephraseRunning === null ||
          editorRephraseRunning.run !== aiRunState.run ||
          editorRephraseRunning.scene !== sceneId
        );
      }
      return aiRunState.scene !== sceneId;
    },
    onCompare: onLaunchCompare,
  };

  const sortResult =
    sortTask === null ? undefined : aiResults.get(sortTask.task.id);
  const ideaSuggestions =
    sortResult?.kind === "ok"
      ? sortResult.ideas
          .map((suggestion, i) => ({
            key: resultKey(sortResult.run, i),
            suggestion,
          }))
          .filter(({ key }) => !ideaHidden.has(key))
      : [];

  /** AI の実行中の数（AI実行・並列比較・一括点検・自律・要約の作り直し）。タイトルバーの AI の様子と、左端のバーの点。 */
  const aiActive =
    (aiRunState !== null ? 1 : 0) +
    (aiAutoRun !== null ? 1 : 0) +
    (summarizeRun !== null ? 1 : 0) +
    extraActiveRuns;
  const ai =
    !hasProject || aiState === null
      ? null
      : aiStatus(
          aiState.connections,
          aiTests,
          aiActive,
          aiState.active_connection,
          aiState.task_override_count,
          aiHasActiveRoles || aiState.has_active_roles === true,
        );

  const translateTask = findTask(aiTasks, "translate_scene", () => false);
  const actingNotesTask = findTask(aiTasks, "acting_notes", () => false);
  const boundWorkbenchTasks: BoundWorkbenchTasks = {
    character: new Set(
      [
        charCandidatesTask?.task.id,
        charQuestionsTask?.task.id,
        charFromAnswersTask?.task.id,
        charDialogueTask?.task.id,
        charDialogueReflectTask?.task.id,
        charOverhaulTask?.task.id,
        charImpactScanTask?.task.id,
        impactFixSceneTask?.task.id,
      ].filter((id): id is string => id !== undefined),
    ),
    plot: new Set(
      [
        plotDraftTask?.task.id,
        plotSyncTask?.task.id,
        plotAlternativesTask?.task.id,
        plotReviewTask?.task.id,
      ].filter((id): id is string => id !== undefined),
    ),
    brainstorm: brainstormTask?.task.id ?? null,
    translation:
      translateTask?.task.output === "translations"
        ? translateTask.task.id
        : null,
    actingNotes:
      actingNotesTask?.task.output === "acting_notes"
        ? actingNotesTask.task.id
        : null,
  };

  return {
    branchTask,
    questionTask,
    sortTask,
    skeletonTask,
    conceptDraftTask,
    conceptDraftResult,
    entriesTask,
    entriesResult,
    brainstormAiFor,
    plotAi,
    characterDevAi,
    impactFixRunnerAi,
    findingFixRunnerAi,
    editorAi,
    boundWorkbenchTasks,
    entriesRunner,
    runnerOf,
    ideaSuggestions,
    aiActive,
    ai,
  };
}

/**
 * メインウィンドウ（App.tsx）と AI 別ウィンドウ（AiWindow.tsx）で共通の `FindingFixAi` を組み立てるヘルパー（T6-06、D103）。
 * 設定DB一括採用・出自復元付き Undo・新規エントリ作成 Undo をすべての画面で同一挙動にする。
 */
export function composeFindingFixAi(params: {
  readonly runnerAi: Pick<
    FindingFixAi,
    "runner" | "resultFor" | "isRunningFor" | "otherRunning" | "onDismiss"
  >;
  readonly savedVersion: number;
  readonly settingsVersion: number;
  readonly sessionId: number | null;
  readonly getCurrentSessionId?: () => number | null;
  readonly scenes: FindingFixAi["scenes"];
  readonly rejectedProposals: FindingFixAi["rejectedProposals"];
  readonly onToggleRejectProposal: FindingFixAi["onToggleRejectProposal"];
  readonly onGoToProposal: FindingFixAi["onGoToProposal"];
  readonly fieldDecisions: FindingFixAi["fieldDecisions"];
  readonly onRejectField: FindingFixAi["onRejectField"];
  readonly branchHidden: FindingFixAi["branchHidden"];
  readonly onRejectBranch: FindingFixAi["onRejectBranch"];
  readonly onAdoptSceneProposals: FindingFixAi["onAdoptSceneProposals"];
  readonly onAdoptBranch: FindingFixAi["onAdoptBranch"];
  readonly onAdoptField: FindingFixAi["onAdoptField"];
  readonly onAppendEnding: FindingFixAi["onAppendEnding"];
  readonly onCreateEntry: FindingFixAi["onCreateEntry"];
  readonly onPlotWritten: () => void;
  readonly onSettingsWritten: (
    result: {
      readonly assist: AssistData;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    } & SettingsWrittenExtra,
  ) => void;
  readonly setSettingsVersion: Dispatch<SetStateAction<number>>;
  readonly restoreStoryChanges: (
    changes: readonly FileChange[],
    priorLineProvenance?: readonly PriorLineProvenance[],
    priorFieldProvenance?: readonly PriorFieldProvenance[],
    undoOpts?: {
      readonly resetBranchKey?: string;
    },
  ) => Promise<string | null>;
  readonly undoBibleChanges: (
    changes: readonly FileChange[],
    priorProvenance: readonly PriorFieldProvenance[],
    resetField?: {
      readonly run: number | string;
      readonly proposal: Parameters<FindingFixAi["onRejectField"]>[1];
      readonly beforeText: string;
    },
  ) => Promise<string | null>;
  readonly undoCreatedAiEntry: (
    path: string,
    expectedText: string,
    priorProvenance: readonly PriorFieldProvenance[],
  ) => Promise<string | null>;
}): FindingFixAi {
  return {
    ...params.runnerAi,
    savedVersion: params.savedVersion,
    settingsVersion: params.settingsVersion,
    sessionId: params.sessionId,
    scenes: params.scenes,
    rejectedProposals: params.rejectedProposals,
    onToggleRejectProposal: params.onToggleRejectProposal,
    onGoToProposal: params.onGoToProposal,
    fieldDecisions: params.fieldDecisions,
    onRejectField: params.onRejectField,
    branchHidden: params.branchHidden,
    onRejectBranch: params.onRejectBranch,
    onAdoptSceneProposals: params.onAdoptSceneProposals,
    onAdoptBranch: params.onAdoptBranch,
    onAdoptField: params.onAdoptField,
    onAppendEnding: params.onAppendEnding,
    onCreateEntry: params.onCreateEntry,
    onPlotWritten: params.onPlotWritten,
    onAdoptEntryBatch: async ({
      entryPath,
      seen,
      items,
      taskId,
      model,
    }: {
      readonly entryPath: string;
      readonly seen: string;
      readonly items: readonly FieldAdoptItem[];
      readonly taskId: string;
      readonly model: string;
    }) => {
      const capturedSessionId =
        params.getCurrentSessionId?.() ?? params.sessionId;
      try {
        const res = await adoptFieldProposals(
          entryPath,
          items,
          seen,
          taskId,
          model,
          capturedSessionId,
        );
        if (
          params.getCurrentSessionId !== undefined &&
          params.getCurrentSessionId() !== capturedSessionId
        ) {
          return {
            error: "作品が切り替わりました",
            changes: [],
            priorProvenance: [],
          };
        }
        if (res.edit.kind === "saved") {
          params.onSettingsWritten(res);
          params.setSettingsVersion((n) => n + 1);
          return {
            error: null,
            changes: res.edit.changes ?? [],
            priorProvenance: res.edit.prior_provenance ?? [],
          };
        }
        if (res.edit.kind === "conflict") {
          return {
            error:
              "外部で同じ項目が変更されていたため採用しませんでした。最新の状態を確認してやり直してください",
            changes: [],
            priorProvenance: [],
          };
        }
        return {
          error:
            res.edit.kind === "unsupported"
              ? res.edit.message
              : "採用できませんでした",
          changes: [],
          priorProvenance: [],
        };
      } catch (e) {
        return { error: String(e), changes: [], priorProvenance: [] };
      }
    },
    onUndoRecord: async (record: PersistentUndoRecord) => {
      switch (record.kind) {
        case "story":
          return params.restoreStoryChanges(
            record.changes,
            record.priorLineProvenance,
            record.priorFieldProvenance,
            record.resetBranchKey !== undefined
              ? { resetBranchKey: record.resetBranchKey }
              : undefined,
          );
        case "bible":
          return params.undoBibleChanges(
            record.changes,
            record.priorFieldProvenance,
            record.resetField,
          );
        case "created_entry":
          return params.undoCreatedAiEntry(
            record.path,
            record.expectedText,
            record.priorFieldProvenance,
          );
      }
    },
  };
}
