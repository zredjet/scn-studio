import {
  type Dispatch,
  type SetStateAction,
  useEffect,
  useRef,
  useState,
} from "react";
import { resultShown } from "../ai/fields.ts";
import {
  type AutoRun,
  type FindingRecord,
  findTask,
  ideaRequestRoute,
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
import { addAiIdeas, addTaskTemplate, prepareAiTask } from "../core/api.ts";
import type {
  AiConnectionChoice,
  AiConnections,
  AiTaskInfo,
  FieldAdoptMode,
  IdeaCandidate,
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
  readonly aiActiveConnection: string | null;
  readonly aiRunState: RunState | null;
  readonly aiAutoRun: AutoRun | null;
  readonly summarizeRun: SummarizeRun | null;
  readonly aiResults: ReadonlyMap<string, RunResult>;
  readonly aiFindings: readonly FindingRecord[];
  readonly hiddenResults: ReadonlySet<number>;
  readonly ideaHidden: ReadonlySet<string>;
  readonly chooseTaskConnection: (
    task: string,
    connection: string | null,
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
    aiActiveConnection,
    aiRunState,
    aiAutoRun,
    summarizeRun,
    aiResults,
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

  // 作品を開き直したら、キャラ深掘りAIのキャッシュ・決定・保存済み印・ネタ出し印をすべて初期化する。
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
    activeConnection: aiActiveConnection,
    onChooseConnection: chooseTaskConnection,
    onPrepare: (task, scene) => prepareAiTask(task, scene, request),
    onRun: (info, scene, digest) =>
      runTask(info, scene, digest, {
        route: request,
        file: null,
        newChapter: null,
      }),
    onCancel: cancelTaskRun,
  });

  /**
   * ネタ出し（T4-29）の、画面ごとの持ち方：企画の画面はルートを添えずに頼んだ結果（足したメモは未整理）、
   * プロット表示はルートを添えて頼んだ結果（列ごとに見分ける。足したメモは採用で、列のルートをタグに足す。T4-38）。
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
            problem: "結果が古くなりました。もう一度頼みます",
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
        // 足した分（前から順）に印を付ける。途中で失敗しても、足した分は一覧に出す。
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
        aiRunState !== null && aiRunState.task !== brainstormTask?.task.id,
    };
  };

  /**
   * プロットへの AI 支援（T4-37）：あらすじの下書き、箱からあらすじへ（頼みは対象のルートと方向性の JSON）、
   * あらすじから箱に割る（ルートの骨格。頼みはルートの名前。書かずに候補として見せる）。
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
    return {
      id: info?.task.id ?? null,
      runner: (request) => ({
        info,
        running: blockedByImpact ? null : aiRunState,
        connections: aiTaskConnections,
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene) => prepareAiTask(task, scene, request),
        onRun: (i, scene, digest) => {
          const started = runTask(i, scene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview,
          });
          if (started === null) return;
          impactFixActiveRef.current = null;
          setImpactFixRunning(null);
        },
        onCancel: cancelTaskRun,
      }),
      result: resultShown(result?.run, hiddenResults) ? result : undefined,
      running:
        info !== null && aiRunState?.task === info.task.id && !blockedByImpact,
      blockedReason: blockedByImpact
        ? "影響確認のあらすじ修正案を作成しています"
        : null,
    };
  };

  /** 箱の案とプロットの点検（T4-38）。 */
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
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene) =>
          prepareAiTask(task, scene ?? targetScene, request),
        onRun: (i, scene, digest) => {
          const started = runTask(i, scene ?? targetScene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview: false,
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

  const charTaskOf = (info: AiTaskInfo | null): CharacterDevTask => {
    const ownedByImpactFix =
      impactFixRunning !== null &&
      info !== null &&
      impactFixRunning.task === info.task.id;
    return {
      id: info?.task.id ?? null,
      runner: (request) => ({
        info,
        running:
          ownedByImpactFix ||
          (aiRunState !== null &&
            info !== null &&
            aiRunState.task === info.task.id &&
            charRunningTarget !== null &&
            charRunningTarget.task === info.task.id &&
            charRunningTarget.entry !== requestEntryPath(request))
            ? null
            : aiRunState,
        connections: aiTaskConnections,
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene) => prepareAiTask(task, scene, request),
        onRun: (i, scene, digest) => {
          const started = runTask(i, scene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview: false,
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
        aiRunState !== null &&
        info !== null &&
        aiRunState.task === info.task.id &&
        charRunningTarget !== null &&
        charRunningTarget.task === info.task.id &&
        charRunningTarget.entry !== entryPath,
      otherTaskRunning:
        ownedByImpactFix ||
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
    activeConnection: aiActiveConnection,
    onChooseConnection: chooseTaskConnection,
    onPrepare: (task, scene) => prepareAiTask(task, scene, target),
    onRun: (info, scene, digest) =>
      runTask(
        info,
        scene,
        digest,
        target === null
          ? undefined
          : { route: target, file: null, newChapter: null },
      ),
    onCancel: cancelTaskRun,
  });

  /** ほかの画面から1つのタスクを実行する（実行はAI実行の画面と同じ）。 */
  const runnerOf = (info: AiTaskInfo | null): TaskRunner => ({
    info,
    running: aiRunState,
    connections: aiTaskConnections,
    activeConnection: aiActiveConnection,
    onChooseConnection: chooseTaskConnection,
    onPrepare: prepareAiTask,
    onRun: runTask,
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
      aiRunState.scene === sceneId
        ? aiRunState
        : null,
    connections: aiTaskConnections,
    activeConnection: aiActiveConnection,
    onChooseConnection: chooseTaskConnection,
    onPrepare: prepareAiTask,
    onRun: (i, scene, digest) => {
      runTask(i, scene, digest);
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
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene) => prepareAiTask(task, scene, request),
        onRun: (info, scene, digest) => {
          const started = runTask(info, scene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview: false,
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
          aiRunState !== null &&
          continueSceneTask !== null &&
          aiRunState.task === continueSceneTask.task.id &&
          aiRunState.scene === sceneId
            ? aiRunState
            : null,
        connections: aiTaskConnections,
        activeConnection: aiActiveConnection,
        onChooseConnection: chooseTaskConnection,
        onPrepare: (task, scene) => prepareAiTask(task, scene, request),
        onRun: (info, scene, digest) => {
          runTask(info, scene, digest, {
            route: request,
            file: null,
            newChapter: null,
            preview: false,
          });
        },
        onCancel: cancelTaskRun,
      }),
      result: visibleResultOf(continueSceneTask),
      onDismiss: hideResult,
    },
    otherTaskRunning: (taskId, sceneId) => {
      if (aiRunState === null) return false;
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

  /** AI の実行中の数（AI実行・自律・要約の作り直し）。タイトルバーの AI の様子と、左端のバーの点。 */
  const aiActive =
    (aiRunState !== null ? 1 : 0) +
    (aiAutoRun !== null ? 1 : 0) +
    (summarizeRun !== null ? 1 : 0);
  const ai =
    !hasProject || aiState === null
      ? null
      : aiStatus(
          aiState.connections,
          aiTests,
          aiActive,
          aiState.active_connection,
          aiState.task_override_count,
        );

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
    editorAi,
    boundWorkbenchTasks,
    entriesRunner,
    runnerOf,
    ideaSuggestions,
    aiActive,
    ai,
  };
}
