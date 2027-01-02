import {
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { type FieldOrigin, fieldOrigins } from "../bible/origin.ts";
import {
  aiConnections,
  aiLines,
  aiTaskList,
  cancelAi,
  clearAiTaskConnections,
  onAiConnectionsChanged,
  setAiActiveConnection,
  setAiCloudConfirm,
  setAiRoleProfile,
  setAiTaskConnection,
  testAiConnection,
} from "../core/api.ts";
import type {
  AiConnectionChoice,
  AiConnections,
  AiEffortOverride,
  AiModelRole,
  AiRoleStatus,
  AiTaskInfo,
} from "../core/types.ts";
import {
  type TestRecord,
  type TestState,
  testTarget,
} from "../preferences/connection.ts";
import type { LatestRef } from "./helpers.ts";

export interface UseAiConnectionsOptions {
  readonly projectRoot: string | null;
  readonly openSeq: number;
  readonly savedVersion: number;
  readonly settingsVersion: number;
  readonly notesVersion?: number;
  readonly latest: LatestRef;
  readonly aiRun: RefObject<number>;
}

/** AI の接続先・タスク一覧・出自マップ・接続テスト（T3-4・T3-5・T3-7・D093）。 */
export function useAiConnections(opts: UseAiConnectionsOptions) {
  const {
    projectRoot,
    openSeq,
    savedVersion,
    settingsVersion,
    notesVersion = 0,
    latest,
    aiRun,
  } = opts;
  const openSeqRef = useRef(openSeq);
  openSeqRef.current = openSeq;

  /** AIが書いた行（行IDから、今の出自。T3-4）。作品を開いたとき、保存・読み込み直しのたびに取り直す。 */
  const [aiLineMap, setAiLineMap] = useState<ReadonlyMap<string, string>>(
    () => new Map(),
  );
  /** 企画書と設定DBの AI の項目（ファイルとキーから、今の出自。T4-3）。 */
  const [aiFieldMap, setAiFieldMap] = useState<
    ReadonlyMap<string, FieldOrigin>
  >(() => new Map());
  /** AIの接続先（環境設定とタイトルバー。T3-5）。 */
  const [aiState, setAiState] = useState<AiConnections | null>(null);
  const [aiError, setAiError] = useState<string | null>(null);
  /** AIの接続先・タスク一覧の最新取得を識別する連番（古い応答を捨てる。D093）。 */
  const aiRefreshSeq = useRef(0);
  /** 接続先ごとの「接続を試す」の様子と、試したときの接続先（設定が変わったら前の結果は見せない）。 */
  const [aiTests, setAiTests] = useState<ReadonlyMap<string, TestRecord>>(
    () => new Map(),
  );
  /** 走っている回の番号（取り消しに使う）。 */
  const aiRunning = useRef<number | null>(null);
  /** AI実行の画面のタスク（T3-7）。 */
  const [aiTasks, setAiTasks] = useState<readonly AiTaskInfo[] | null>(null);
  /** タスクに選べる接続先（T4-1）。 */
  const [aiTaskConnections, setAiTaskConnections] = useState<
    readonly AiConnectionChoice[]
  >([]);
  /** 役割別モデルプロファイルの状態（T6-07、D104）。 */
  const [aiRoles, setAiRoles] = useState<readonly AiRoleStatus[]>([]);
  /** 有効な役割プロファイルが 1 件以上設定されているか（T6-07）。 */
  const [aiHasActiveRoles, setAiHasActiveRoles] = useState(false);
  /** この端末で全タスク一括に選んでいる接続先（null ならタスク定義どおり。D093）。 */
  const [aiActiveConnection, setAiActiveConnectionState] = useState<
    string | null
  >(null);
  /** タスク個別の接続先上書き件数（`ai_tasks` と同じスナップショットから取得。D093）。 */
  const [aiTaskOverrideCount, setAiTaskOverrideCount] = useState(0);
  /** 端末の AI 設定（`ai.toml`）を読めなかったときの通知（D093）。 */
  const [aiTasksSettingsProblem, setAiTasksSettingsProblem] = useState<
    string | null
  >(null);
  const [aiTasksError, setAiTasksError] = useState<string | null>(null);

  const [provenanceVersion, setProvenanceVersion] = useState(0);
  const bumpProvenance = useCallback(
    () => setProvenanceVersion((n) => n + 1),
    [],
  );

  // AIが書いた行と項目を取り直す（作品を開いたとき、保存・読み込み直し・設定・実制作ファイルが変わったたびに）。
  useEffect(() => {
    void openSeq;
    void savedVersion;
    void settingsVersion;
    void notesVersion;
    void provenanceVersion;
    if (projectRoot === null) return;
    let live = true;
    aiLines()
      .then((result) => {
        if (!live) return;
        setAiLineMap(new Map(Object.entries(result.lines)));
        setAiFieldMap(fieldOrigins(result.fields));
      })
      .catch(() => {
        // 読めなければマークを消す（前の作品のマークを残さない）。
        if (!live) return;
        setAiLineMap(new Map());
        setAiFieldMap(new Map());
      });
    return () => {
      live = false;
    };
  }, [
    projectRoot,
    openSeq,
    savedVersion,
    settingsVersion,
    notesVersion,
    provenanceVersion,
  ]);

  /** AI の接続先とタスク一覧をまとめて取り直す（古い応答は連番で捨て、設定変更の完了と同期する。D093）。 */
  const refreshAi = useCallback(async () => {
    const seq = ++aiRefreshSeq.current;
    const rootAtStart = latest.current.project?.root ?? null;
    const openAtStart = openSeqRef.current;
    if (rootAtStart === null) {
      setAiState(null);
      setAiError(null);
      setAiTasks(null);
      setAiTaskConnections([]);
      setAiRoles([]);
      setAiHasActiveRoles(false);
      setAiActiveConnectionState(null);
      setAiTaskOverrideCount(0);
      setAiTasksSettingsProblem(null);
      setAiTasksError(null);
      return;
    }
    const [connsResult, tasksResult] = await Promise.allSettled([
      aiConnections(),
      aiTaskList(),
    ]);
    if (
      seq !== aiRefreshSeq.current ||
      latest.current.project?.root !== rootAtStart ||
      openSeqRef.current !== openAtStart
    ) {
      return;
    }
    if (connsResult.status === "fulfilled") {
      setAiState(connsResult.value);
      setAiError(null);
    } else {
      setAiState(null);
      setAiError(String(connsResult.reason));
    }
    if (tasksResult.status === "fulfilled") {
      setAiTasks(tasksResult.value.tasks);
      setAiTaskConnections(tasksResult.value.connections);
      setAiRoles(tasksResult.value.roles ?? []);
      setAiHasActiveRoles(tasksResult.value.has_active_roles === true);
      setAiActiveConnectionState(tasksResult.value.active_connection);
      setAiTaskOverrideCount(tasksResult.value.task_override_count);
      setAiTasksSettingsProblem(tasksResult.value.settings_problem);
      setAiTasksError(null);
    } else {
      setAiTasks(null);
      setAiTaskConnections([]);
      setAiRoles([]);
      setAiHasActiveRoles(false);
      setAiActiveConnectionState(null);
      setAiTaskOverrideCount(0);
      setAiTasksSettingsProblem(null);
      setAiTasksError(String(tasksResult.reason));
    }
  }, [latest]);

  // AIの接続先とタスクを取り直す（作品を開いたとき、設定ファイルが変わったとき。T3-5・T3-7・D093）。
  useEffect(() => {
    void projectRoot;
    void openSeq;
    void settingsVersion;
    void refreshAi();
  }, [projectRoot, openSeq, settingsVersion, refreshAi]);

  // 別ウィンドウ・環境設定で端末 AI 設定や API キーが変わったら即座に再読込する（T5-17）。
  useEffect(() => {
    let live = true;
    const unlisten = onAiConnectionsChanged(() => {
      if (live) void refreshAi();
    });
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, [refreshAi]);

  /**
   * 走っている回を取り消し、後で届く結果を捨てる（走っていた接続先は「取り消した」にする）。
   * `forget` は結果を忘れる接続先。`all` なら全部を忘れる。
   */
  const dropAiTests = useCallback(
    (forget: readonly string[], all = false) => {
      const running = aiRunning.current;
      aiRunning.current = null;
      aiRun.current += 1;
      if (running !== null) void cancelAi(running);
      setAiTests((m) => {
        if (all) return new Map();
        const next = new Map<string, TestRecord>();
        for (const [name, record] of m) {
          if (forget.includes(name)) continue;
          next.set(
            name,
            record.state.kind === "running"
              ? { ...record, state: { kind: "cancelled" } }
              : record,
          );
        }
        return next;
      });
    },
    [aiRun],
  );

  // 作品を開き直したら（同じフォルダでも）、試した結果を忘れる（走っている回も取り消す）。
  useEffect(() => {
    void projectRoot;
    void openSeq;
    dropAiTests([], true);
  }, [projectRoot, openSeq, dropAiTests]);

  const runAiTest = useCallback(
    (name: string, confirmedDestination: string | null) => {
      const connection = aiState?.connections.find((c) => c.name === name);
      if (connection === undefined) return;
      const target = testTarget(connection);
      // 前の設定で走っている回が残っていれば（project.toml が途中で変わったなど）、取り消す。
      if (aiRunning.current !== null) void cancelAi(aiRunning.current);
      aiRun.current += 1;
      const run = aiRun.current;
      aiRunning.current = run;
      const settle = (state: TestState) => {
        if (aiRunning.current !== run) return;
        aiRunning.current = null;
        setAiTests((m) => new Map(m).set(name, { target, state }));
      };
      setAiTests((m) =>
        new Map(m).set(name, { target, state: { kind: "running" } }),
      );
      testAiConnection(name, run, confirmedDestination)
        .then((result) => settle({ kind: "ok", result }))
        .catch((e: unknown) => settle({ kind: "failed", message: String(e) }));
    },
    [aiRun, aiState],
  );

  // 取り消し：画面ではすぐに取り消したことにし、後で届く結果は捨てる。
  const cancelTest = useCallback(() => dropAiTests([]), [dropAiTests]);

  /** 接続先の設定を変えた：その接続先の試した結果を忘れ（走っている回も取り消し）、最新一覧の取得完了まで待つ。 */
  const aiChanged = useCallback(
    async (names: readonly string[]) => {
      dropAiTests(names);
      await refreshAi();
    },
    [dropAiTests, refreshAi],
  );

  /** 同じ行き先の接続先すべて（キーと許可はエンドポイントごとなので、どれの結果も古くなる）。 */
  const namesOfEndpoint = (endpoint: string): string[] =>
    (aiState?.connections ?? [])
      .filter((c) => c.endpoint === endpoint)
      .map((c) => c.name);

  /** タスク個別の接続先または役割を変える（D093・T6-07：最新状態の反映まで待ってから戻る）。 */
  const chooseTaskConnection = useCallback(
    async (
      task: string,
      connection: string | null,
      role: AiModelRole | null = null,
    ) => {
      await setAiTaskConnection(task, connection, role);
      await refreshAi();
    },
    [refreshAi],
  );

  /** 役割別モデルプロファイルを設定・解除する（T6-07、D104）。 */
  const saveRoleProfile = useCallback(
    async (
      role: AiModelRole,
      connection: string | null,
      model: string | null,
      effort: AiEffortOverride = "inherit",
      contextTokens: number | null = null,
      outputTokens: number | null = null,
      confirmModel: boolean | null = null,
    ) => {
      await setAiRoleProfile(
        role,
        connection,
        model,
        effort,
        contextTokens,
        outputTokens,
        confirmModel,
      );
      await refreshAi();
    },
    [refreshAi],
  );

  /** すべてのタスクで一括に使う接続先を変える（D093：最新状態の反映まで待ってから戻る）。 */
  const chooseActiveConnection = useCallback(
    async (connection: string | null) => {
      await setAiActiveConnection(connection);
      await refreshAi();
    },
    [refreshAi],
  );

  /** タスク個別の接続先上書きをすべて解除する（D093）。 */
  const clearTaskConnections = useCallback(async () => {
    await clearAiTaskConnections();
    await refreshAi();
  }, [refreshAi]);

  /** クラウドへ送る前の確認を変える（D093）。 */
  const changeCloudConfirm = useCallback(
    async (confirmBeforeSend: boolean) => {
      await setAiCloudConfirm(confirmBeforeSend);
      await refreshAi();
    },
    [refreshAi],
  );

  return {
    aiLineMap,
    aiFieldMap,
    setAiFieldMap,
    aiState,
    aiError,
    aiTests,
    aiTasks,
    aiTaskConnections,
    aiRoles,
    aiHasActiveRoles,
    aiActiveConnection,
    aiTaskOverrideCount,
    aiTasksSettingsProblem,
    aiTasksError,
    provenanceVersion,
    refreshAi,
    bumpProvenance,
    runAiTest,
    cancelTest,
    aiChanged,
    namesOfEndpoint,
    chooseTaskConnection,
    saveRoleProfile,
    chooseActiveConnection,
    clearTaskConnections,
    changeCloudConfirm,
  };
}
