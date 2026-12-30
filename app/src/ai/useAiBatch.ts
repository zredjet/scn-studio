// 章・ルート・作品全体の一括バッチ AI 点検コントローラ（T6-10、D104）。
// - `.cache/ai-batch-state.json` の読込・位置再解決・事前計画凍結（plan_id）・実行・途中再開・キャンセル・クリアを管理する。
// - 進捗イベントは `session_id` + `run` + 単調増加 `seq` で厳密検証する。

import {
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import {
  aiBatchClear,
  aiBatchLoad,
  aiBatchPlan,
  aiBatchRun,
  cancelAi,
  onAiBatchChanged,
  onAiBatchProgress,
} from "../core/api.ts";
import type {
  AiBatchActiveRun,
  AiBatchCheckpoint,
  AiBatchOptions,
  AiBatchPlan,
  AiBatchProgressEvent,
  AiBatchScope,
  AiResolvedBatchFinding,
} from "../core/types.ts";

export interface UseAiBatchOptions {
  readonly projectRoot: string | null;
  readonly sessionId: number | null;
  readonly openSeq: number;
  readonly savedVersion: number;
  readonly textVersion: number;
  readonly settingsVersion?: number;
  readonly aiRun: RefObject<number>;
  readonly onBatchDone?: () => void;
}

export function useAiBatch(opts: UseAiBatchOptions) {
  const {
    projectRoot,
    sessionId,
    openSeq,
    savedVersion,
    textVersion,
    settingsVersion = 0,
    aiRun,
    onBatchDone,
  } = opts;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;

  const [loading, setLoading] = useState(false);
  const [planning, setPlanning] = useState(false);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [checkpoint, setCheckpoint] = useState<AiBatchCheckpoint | null>(null);
  const [findings, setFindings] = useState<readonly AiResolvedBatchFinding[]>(
    [],
  );
  const [problem, setProblem] = useState<string | null>(null);
  const [gitignoreWarning, setGitignoreWarning] = useState<string | null>(null);
  const [activeElsewhere, setActiveElsewhere] =
    useState<AiBatchActiveRun | null>(null);
  const [pendingPlan, setPendingPlan] = useState<AiBatchPlan | null>(null);
  const [progress, setProgress] = useState<AiBatchProgressEvent | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const runningRef = useRef(false);
  const activeRunRef = useRef<number | null>(null);
  const lastSeqRef = useRef(0);
  const loadSeqRef = useRef(0);
  const planGenRef = useRef(0);

  const loadState = useCallback(async () => {
    if (runningRef.current) return;
    const seq = ++loadSeqRef.current;
    if (projectRoot === null || sessionIdRef.current === null) {
      setLoading(false);
      setCheckpoint(null);
      setFindings([]);
      setProblem(null);
      setGitignoreWarning(null);
      setActiveElsewhere(null);
      return;
    }
    setLoading(true);
    try {
      const res = await aiBatchLoad(sessionIdRef.current);
      if (seq !== loadSeqRef.current || runningRef.current) return;
      setCheckpoint(res.checkpoint);
      setFindings(res.findings);
      setProblem(res.problem);
      setGitignoreWarning(res.gitignore_warning);
      const otherActive =
        res.active_run != null && res.active_run.run !== activeRunRef.current
          ? res.active_run
          : null;
      setActiveElsewhere(otherActive);
    } catch (err: unknown) {
      if (seq === loadSeqRef.current && !runningRef.current) {
        setError(String(err));
      }
    } finally {
      if (seq === loadSeqRef.current) {
        setLoading(false);
      }
    }
  }, [projectRoot]);

  // 作品切替時に進行中バッチをキャンセルし全状態をリセットする。
  useEffect(() => {
    void openSeq;
    planGenRef.current += 1;
    loadSeqRef.current += 1;
    runningRef.current = false;
    if (activeRunRef.current !== null) {
      void cancelAi(activeRunRef.current);
      activeRunRef.current = null;
    }
    lastSeqRef.current = 0;
    setLoading(false);
    setPlanning(false);
    setRunning(false);
    setError(null);
    setNotice(null);
    setPendingPlan(null);
    setProgress(null);
    setCheckpoint(null);
    setFindings([]);
    setProblem(null);
    setGitignoreWarning(null);
    setActiveElsewhere(null);
  }, [openSeq]);

  // 本文保存・設定変更・作品切替で古い凍結プランを自動失効させる。
  useEffect(() => {
    void savedVersion;
    void settingsVersion;
    void openSeq;
    setPendingPlan(null);
  }, [savedVersion, settingsVersion, openSeq]);

  // アンマウント時の安全キャンセルと保留世代無効化。
  useEffect(() => {
    return () => {
      planGenRef.current += 1;
      loadSeqRef.current += 1;
      runningRef.current = false;
      if (activeRunRef.current !== null) {
        void cancelAi(activeRunRef.current);
        activeRunRef.current = null;
      }
    };
  }, []);

  // 作品オープン・本文保存／編集後にチェックポイントと位置再解決済み指摘を読み直す。
  useEffect(() => {
    void projectRoot;
    void sessionId;
    void openSeq;
    void savedVersion;
    void textVersion;
    void loadState();
  }, [projectRoot, sessionId, openSeq, savedVersion, textVersion, loadState]);

  // 他ウィンドウでのバッチ開始・終了・消去通知を即座に同期する。
  useEffect(() => {
    let live = true;
    const unlisten = onAiBatchChanged((payload) => {
      if (!live) return;
      if (
        sessionIdRef.current !== null &&
        payload.session_id !== sessionIdRef.current
      ) {
        return;
      }
      if (!runningRef.current) {
        void loadState();
      }
    });
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, [loadState]);

  // `ai-batch-progress` を session_id + run + 単調増加 seq で厳密検証して反映する。
  useEffect(() => {
    let live = true;
    const unlisten = onAiBatchProgress((payload) => {
      if (!live) return;
      if (
        sessionIdRef.current !== null &&
        payload.session_id !== sessionIdRef.current
      ) {
        return;
      }
      if (
        activeRunRef.current === null ||
        payload.run !== activeRunRef.current
      ) {
        return;
      }
      if (payload.seq <= lastSeqRef.current) {
        return;
      }
      lastSeqRef.current = payload.seq;
      setProgress(payload.event);
    });
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, []);

  const executePlan = useCallback(
    async (plan: AiBatchPlan, confirmedCloud: readonly string[]) => {
      if (runningRef.current) return;
      aiRun.current += 1;
      const run = aiRun.current;
      runningRef.current = true;
      loadSeqRef.current += 1;
      activeRunRef.current = run;
      lastSeqRef.current = 0;
      setPendingPlan(null);
      setError(null);
      setNotice(null);
      setRunning(true);
      setProgress({
        batch_id: plan.batch_id ?? plan.resuming_batch_id ?? "",
        completed: plan.reused_jobs + plan.skipped_fresh_jobs,
        total: plan.total_jobs,
        active_task_id: null,
        active_scene_id: null,
        totals: {
          input_tokens: 0,
          output_tokens: 0,
          cached_input_tokens: 0,
          cache_creation_input_tokens: 0,
          estimated: false,
        },
        latest: null,
      });
      try {
        const res = await aiBatchRun({
          planId: plan.plan_id,
          run,
          confirmedCloud,
          expectedSessionId: sessionIdRef.current,
        });
        if (activeRunRef.current !== run) return;
        setCheckpoint(res.checkpoint);
        setFindings(res.findings);
        setProblem(null);
        setActiveElsewhere(null);
        if (res.stopped !== null) {
          setNotice(res.stopped);
        } else {
          setNotice("一括点検が完了しました");
        }
        if (res.history_problem !== null) {
          setError(`実行履歴の保存に失敗しました：${res.history_problem}`);
        }
        onBatchDone?.();
      } catch (err: unknown) {
        if (activeRunRef.current === run) {
          setError(String(err));
        }
      } finally {
        if (activeRunRef.current === run) {
          activeRunRef.current = null;
          runningRef.current = false;
          setRunning(false);
          setProgress(null);
          void loadState();
        }
      }
    },
    [aiRun, loadState, onBatchDone],
  );

  const planAndMaybeRun = useCallback(
    async (params: {
      readonly scope: AiBatchScope;
      readonly taskIds: readonly string[];
      readonly options: AiBatchOptions;
      readonly resume: boolean;
      readonly previewOnly?: boolean;
    }) => {
      if (runningRef.current) return;
      const gen = ++planGenRef.current;
      setPlanning(true);
      setError(null);
      setNotice(null);
      setPendingPlan(null);
      try {
        const plan = await aiBatchPlan({
          scope: params.scope,
          taskIds: params.taskIds,
          options: params.options,
          resume: params.resume,
          expectedSessionId: sessionIdRef.current,
        });
        if (gen !== planGenRef.current) return;
        if (
          params.previewOnly === true ||
          plan.cloud_confirm_tokens.length > 0 ||
          plan.run_jobs === 0
        ) {
          setPendingPlan(plan);
          if (plan.run_jobs === 0) {
            setNotice(
              "すべて完了済み・最新のため、新しく実行するジョブはありません",
            );
          }
          return;
        }
        setPlanning(false);
        await executePlan(plan, []);
      } catch (err: unknown) {
        if (gen === planGenRef.current) {
          setError(String(err));
        }
      } finally {
        if (gen === planGenRef.current) {
          setPlanning(false);
        }
      }
    },
    [executePlan],
  );

  const confirmPendingPlan = useCallback(() => {
    if (pendingPlan === null || pendingPlan.run_jobs === 0) return;
    void executePlan(pendingPlan, pendingPlan.cloud_confirm_tokens);
  }, [pendingPlan, executePlan]);

  const dismissPendingPlan = useCallback(() => {
    setPendingPlan(null);
  }, []);

  const cancel = useCallback(() => {
    if (activeRunRef.current !== null) {
      void cancelAi(activeRunRef.current);
      setNotice("取り消しを要求しました（現在のジョブ完了後に停止します）");
    }
  }, []);

  const clear = useCallback(async () => {
    if (runningRef.current) return;
    loadSeqRef.current += 1;
    setError(null);
    setNotice(null);
    try {
      await aiBatchClear(sessionIdRef.current);
      setCheckpoint(null);
      setFindings([]);
      setProblem(null);
      setPendingPlan(null);
      setActiveElsewhere(null);
      setNotice("バッチ点検のチェックポイントを消去しました");
    } catch (err: unknown) {
      setError(String(err));
    }
  }, []);

  return {
    loading,
    planning,
    running,
    error,
    notice,
    checkpoint,
    findings,
    problem,
    gitignoreWarning,
    activeElsewhere,
    pendingPlan,
    progress,
    loadState,
    planAndMaybeRun,
    confirmPendingPlan,
    dismissPendingPlan,
    cancel,
    clear,
  };
}
