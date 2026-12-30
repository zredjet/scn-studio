// 一括 AI 多言語翻訳バッチの言語別コントローラ（T6-11、D105）。
// - `.cache/ai-translate-batch-<lang>.json` の読込・ライブ照合・事前計画凍結（plan_id）・実行・途中再開・キャンセル・消去・採用済マークを管理する。
// - 実行中は `i18n/<lang>.yaml` へ一切自動書込しない。

import {
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import {
  aiTranslateBatchClear,
  aiTranslateBatchLoad,
  aiTranslateBatchMark,
  aiTranslateBatchPlan,
  aiTranslateBatchRun,
  cancelAi,
  onAiBatchChanged,
  onAiTranslateBatchProgress,
} from "../core/api.ts";
import type {
  AiBatchActiveRun,
  LiveTranslationCheck,
  TranslateBatchCheckpoint,
  TranslateBatchPlan,
  TranslateBatchProgress,
  TranslateBatchScope,
  TranslateMode,
  TranslateProposalResolution,
} from "../core/types.ts";
import { isValidLangCode } from "./production.ts";

export interface PendingTranslateBatchPlan {
  readonly planId: string;
  readonly plan: TranslateBatchPlan;
}

export interface UseAiTranslateBatchOptions {
  readonly projectRoot: string | null;
  readonly sessionId: number | null;
  readonly openSeq: number;
  readonly savedVersion: number;
  readonly notesVersion: number;
  readonly settingsVersion: number;
  readonly aiRun: RefObject<number>;
}

export function useAiTranslateBatch(opts: UseAiTranslateBatchOptions) {
  const {
    projectRoot,
    sessionId,
    openSeq,
    savedVersion,
    notesVersion,
    settingsVersion,
    aiRun,
  } = opts;
  const projectRootRef = useRef(projectRoot);
  projectRootRef.current = projectRoot;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;
  const [targetLang, setTargetLangState] = useState<string>("en");
  const [runningLang, setRunningLang] = useState<string | null>(null);
  const langRef = useRef(targetLang);
  langRef.current = targetLang;

  const setTargetLang = useCallback((next: string) => {
    const clean = next.trim();
    if (clean === "" || runningRef.current) return;
    if (langRef.current !== clean) {
      // 言語切替時に旧言語のチェックポイントが一瞬でも誤操作されないよう即座にクリアする。
      setCheckpoint(null);
      setLiveChecks({});
      setHasUnadopted(false);
      setProblem(null);
      setError(null);
      setNotice(null);
    }
    langRef.current = clean;
    setTargetLangState((cur) => (cur === clean ? cur : clean));
  }, []);

  const [loading, setLoading] = useState(false);
  const [planning, setPlanning] = useState(false);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [checkpoint, setCheckpoint] = useState<TranslateBatchCheckpoint | null>(
    null,
  );
  const [liveChecks, setLiveChecks] = useState<
    Readonly<Record<string, LiveTranslationCheck>>
  >({});
  const [hasUnadopted, setHasUnadopted] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [gitignoreWarning, setGitignoreWarning] = useState<string | null>(null);
  const [activeElsewhere, setActiveElsewhere] =
    useState<AiBatchActiveRun | null>(null);
  const [batchLanguages, setBatchLanguages] = useState<readonly string[]>([]);
  const [pendingPlan, setPendingPlan] =
    useState<PendingTranslateBatchPlan | null>(null);
  const [progress, setProgress] = useState<TranslateBatchProgress | null>(null);

  const runningRef = useRef(false);
  const activeRunRef = useRef<number | null>(null);
  const loadSeqRef = useRef(0);
  const planGenRef = useRef(0);

  const loadState = useCallback(async (overrideLang?: string) => {
    if (runningRef.current) return;
    const target = (overrideLang ?? langRef.current).trim();
    const seq = ++loadSeqRef.current;
    if (
      projectRootRef.current === null ||
      sessionIdRef.current === null ||
      !isValidLangCode(target)
    ) {
      setLoading(false);
      setCheckpoint(null);
      setLiveChecks({});
      setHasUnadopted(false);
      setProblem(null);
      setGitignoreWarning(null);
      setActiveElsewhere(null);
      return;
    }
    setLoading(true);
    try {
      const res = await aiTranslateBatchLoad(target, sessionIdRef.current);
      if (seq !== loadSeqRef.current || runningRef.current) return;
      setCheckpoint(res.checkpoint);
      setLiveChecks(res.live_checks);
      setHasUnadopted(res.has_unadopted);
      setProblem(res.problem);
      setGitignoreWarning(res.gitignore_warning);
      setBatchLanguages(res.batch_languages);
      const otherActive =
        res.active_run != null && res.active_run.run !== activeRunRef.current
          ? res.active_run
          : null;
      setActiveElsewhere(otherActive);
    } catch (err: unknown) {
      if (seq === loadSeqRef.current && !runningRef.current) {
        setCheckpoint(null);
        setLiveChecks({});
        setHasUnadopted(false);
        setError(String(err));
      }
    } finally {
      if (seq === loadSeqRef.current) {
        setLoading(false);
      }
    }
  }, []);

  // 作品切替時に進行中バッチをキャンセルして全状態を初期化。
  useEffect(() => {
    void openSeq;
    planGenRef.current += 1;
    loadSeqRef.current += 1;
    runningRef.current = false;
    if (activeRunRef.current !== null) {
      void cancelAi(activeRunRef.current);
      activeRunRef.current = null;
    }
    setLoading(false);
    setPlanning(false);
    setRunning(false);
    setRunningLang(null);
    setError(null);
    setNotice(null);
    setPendingPlan(null);
    setProgress(null);
    setCheckpoint(null);
    setLiveChecks({});
    setHasUnadopted(false);
    setProblem(null);
    setGitignoreWarning(null);
    setActiveElsewhere(null);
    setBatchLanguages([]);
  }, [openSeq]);

  const invalidatePlan = useCallback(() => {
    planGenRef.current += 1;
    setPlanning(false);
    setPendingPlan(null);
  }, []);

  // 本文保存・翻訳更新・設定変更・言語変更で古い凍結プランおよび進行中計画要求を自動失効させる。
  useEffect(() => {
    void targetLang;
    void savedVersion;
    void notesVersion;
    void settingsVersion;
    void openSeq;
    planGenRef.current += 1;
    setPlanning(false);
    setPendingPlan(null);
  }, [targetLang, savedVersion, notesVersion, settingsVersion, openSeq]);

  // アンマウント時の安全キャンセル。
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

  // 言語・作品・保存・翻訳更新のたびにチェックポイントとライブ照合を再読込する。
  useEffect(() => {
    void projectRoot;
    void targetLang;
    void sessionId;
    void openSeq;
    void savedVersion;
    void notesVersion;
    void loadState(targetLang);
  }, [
    projectRoot,
    targetLang,
    sessionId,
    openSeq,
    savedVersion,
    notesVersion,
    loadState,
  ]);

  // 他ウィンドウ・他バッチの開始／終了通知を同期する。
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
        planGenRef.current += 1;
        setPlanning(false);
        setPendingPlan(null);
        void loadState();
      }
    });
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, [loadState]);

  // `ai-translate-batch-progress` を session_id + run で照合して反映する。
  useEffect(() => {
    let live = true;
    const unlisten = onAiTranslateBatchProgress((payload) => {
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
      setProgress(payload.progress);
    });
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, []);

  const executePlan = useCallback(
    async (
      planId: string,
      plan: TranslateBatchPlan,
      confirmedCloud: readonly string[],
      discardPending: boolean,
    ) => {
      if (runningRef.current) return;
      aiRun.current += 1;
      const run = aiRun.current;
      runningRef.current = true;
      loadSeqRef.current += 1;
      activeRunRef.current = run;
      langRef.current = plan.lang;
      setTargetLangState(plan.lang);
      setRunningLang(plan.lang);
      setPendingPlan(null);
      setError(null);
      setNotice(null);
      setRunning(true);
      setProgress({
        batch_id: plan.batch_id,
        lang: plan.lang,
        completed: plan.skipped_chunks,
        total: plan.total_chunks,
        done: 0,
        partial: 0,
        skipped: plan.skipped_chunks,
        failed: 0,
        current_scene: null,
        current_scene_title: null,
        current_chunk: null,
        current_chunk_total: null,
        usage_total: {
          input_tokens: 0,
          output_tokens: 0,
          cached_input_tokens: 0,
          cache_creation_input_tokens: 0,
          estimated: false,
        },
        status: "running",
        stopped_reason: null,
      });
      try {
        const res = await aiTranslateBatchRun({
          planId,
          run,
          confirmedCloud,
          discardPending,
          expectedSessionId: sessionIdRef.current,
        });
        if (activeRunRef.current !== run) return;
        setCheckpoint(res.checkpoint);
        setLiveChecks(res.live_checks);
        setHasUnadopted(res.has_unadopted);
        setProblem(null);
        setActiveElsewhere(null);
        if (res.stopped !== null) {
          setNotice(res.stopped);
        } else {
          setNotice(
            `一括翻訳（${plan.lang}）が完了しました。下の差分一覧から確認して採用できます`,
          );
        }
      } catch (err: unknown) {
        if (activeRunRef.current === run) {
          setError(String(err));
        }
      } finally {
        if (activeRunRef.current === run) {
          activeRunRef.current = null;
          runningRef.current = false;
          setRunning(false);
          setRunningLang(null);
          setProgress(null);
          void loadState(plan.lang);
        }
      }
    },
    [aiRun, loadState],
  );

  const planAndMaybeRun = useCallback(
    async (params: {
      readonly lang: string;
      readonly langLabel?: string | null;
      readonly scope: TranslateBatchScope;
      readonly mode: TranslateMode;
      readonly skipStubs: boolean;
      readonly instructions?: string | null;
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
        const res = await aiTranslateBatchPlan({
          lang: params.lang,
          langLabel: params.langLabel ?? null,
          scope: params.scope,
          mode: params.mode,
          skipStubs: params.skipStubs,
          instructions: params.instructions ?? null,
          resume: params.resume,
          expectedSessionId: sessionIdRef.current,
        });
        if (gen !== planGenRef.current) return;
        const plan = res.plan;
        const needsDiscardConfirm =
          !plan.resume && plan.has_existing_pending_proposals;
        const needsRegenConfirm =
          plan.instructions_changed === true ||
          (plan.regenerating_done_chunks ?? 0) > 0;
        if (
          params.previewOnly === true ||
          plan.confirm_before_send ||
          needsDiscardConfirm ||
          needsRegenConfirm ||
          plan.pending_chunks === 0
        ) {
          setPendingPlan({ planId: res.plan_id, plan });
          if (plan.pending_chunks === 0) {
            setNotice(
              "翻訳が必要な行（未訳・原文変更済み）はありません。新しく実行するチャンクはありません",
            );
          }
          return;
        }
        setPlanning(false);
        await executePlan(res.plan_id, plan, [], false);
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

  const confirmPendingPlan = useCallback(
    (discardPending = false) => {
      if (pendingPlan === null || pendingPlan.plan.pending_chunks === 0) return;
      const confirmedCloud = pendingPlan.plan.confirm_before_send
        ? [`translate_scene\t${pendingPlan.plan.execution_signature}`]
        : [];
      void executePlan(
        pendingPlan.planId,
        pendingPlan.plan,
        confirmedCloud,
        discardPending,
      );
    },
    [pendingPlan, executePlan],
  );

  const dismissPendingPlan = useCallback(() => {
    setPendingPlan(null);
  }, []);

  const cancel = useCallback(() => {
    if (activeRunRef.current !== null) {
      void cancelAi(activeRunRef.current);
      setNotice("取り消しを要求しました（現在のチャンク完了後に停止します）");
    }
  }, []);

  const clear = useCallback(
    async (options?: {
      readonly overrideLang?: string;
      readonly allowDiscardPending?: boolean;
      readonly expectedBatchId?: string | null;
      readonly expectedRevision?: number | null;
    }) => {
      if (runningRef.current) return;
      const target = (options?.overrideLang ?? langRef.current).trim();
      if (!isValidLangCode(target)) return;
      const capturedSession = sessionIdRef.current;
      const seq = ++loadSeqRef.current;
      planGenRef.current += 1;
      setPlanning(false);
      setError(null);
      setNotice(null);
      try {
        await aiTranslateBatchClear({
          lang: target,
          allowDiscardPending: options?.allowDiscardPending ?? false,
          expectedBatchId: options?.expectedBatchId ?? null,
          expectedRevision: options?.expectedRevision ?? null,
          expectedSessionId: capturedSession,
        });
        if (
          sessionIdRef.current !== capturedSession ||
          langRef.current !== target ||
          loadSeqRef.current !== seq
        ) {
          return;
        }
        setCheckpoint(null);
        setLiveChecks({});
        setHasUnadopted(false);
        setProblem(null);
        setPendingPlan(null);
        setNotice(`一括翻訳（${target}）のチェックポイントを消去しました`);
        void loadState(target);
      } catch (err: unknown) {
        if (
          sessionIdRef.current === capturedSession &&
          langRef.current === target &&
          loadSeqRef.current === seq
        ) {
          setError(String(err));
        }
      }
    },
    [loadState],
  );

  const markLines = useCallback(
    async (
      lineIds: readonly string[],
      resolution: TranslateProposalResolution,
      options?: {
        readonly overrideLang?: string;
        readonly expectedBatchId?: string | null;
        readonly expectedRevision?: number | null;
      },
    ) => {
      const target = (options?.overrideLang ?? langRef.current).trim();
      if (lineIds.length === 0 || !isValidLangCode(target)) return;
      const capturedSession = sessionIdRef.current;
      const capturedLoadSeq = loadSeqRef.current;
      try {
        const res = await aiTranslateBatchMark({
          lang: target,
          lineIds,
          resolution,
          expectedBatchId: options?.expectedBatchId ?? null,
          expectedRevision: options?.expectedRevision ?? null,
          expectedSessionId: capturedSession,
        });
        if (
          sessionIdRef.current !== capturedSession ||
          langRef.current !== target ||
          loadSeqRef.current !== capturedLoadSeq
        ) {
          return;
        }
        setCheckpoint(res.checkpoint);
        setHasUnadopted(res.has_unadopted);
      } catch (err: unknown) {
        if (
          sessionIdRef.current === capturedSession &&
          langRef.current === target
        ) {
          setError(String(err));
        }
      }
    },
    [],
  );

  return {
    targetLang,
    runningLang,
    setTargetLang,
    loading,
    planning,
    running,
    error,
    notice,
    checkpoint,
    liveChecks,
    hasUnadopted,
    problem,
    gitignoreWarning,
    activeElsewhere,
    batchLanguages,
    pendingPlan,
    progress,
    loadState,
    invalidatePlan,
    planAndMaybeRun,
    confirmPendingPlan,
    dismissPendingPlan,
    cancel,
    clear,
    markLines,
  };
}
