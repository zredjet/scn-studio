// 複数モデル並列比較の専用コントローラ（useAiWorkflow から完全独立。T6-09、D104）。
// - 2〜3 スロットを単一凍結スナップショット（ai_compare_prepare）から副作用ゼロで並列実行する。
// - 各スロットに独立した run 番号と StreamPreviewState を割り当て、ai-run-progress をスロット別に配送する。
// - openSeq 変化（作品切替）・アンマウント時に全進行スロットを確実にキャンセルする。

import {
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { shouldAcceptCompareSlotOutcome } from "../app/workspaceSyncReducer.ts";
import {
  aiComparePrepare,
  aiCompareRunSlot,
  cancelAi,
  onAiRunProgress,
} from "../core/api.ts";
import type {
  AiComparePrepared,
  AiConnectionChoice,
  AiRunOutcome,
  AiTask,
} from "../core/types.ts";
import {
  type CompareAdoptionState,
  type CompareRequest,
  type CompareSlotConfig,
  type CompareSlotState,
  compareNeedsCloudConfirm,
  toRunTargetOverride,
} from "./compare.ts";
import {
  applyStreamProgress,
  initialStreamState,
  type StreamPreviewState,
} from "./streaming.ts";

export interface UseAiCompareOptions {
  readonly sessionId: number | null;
  readonly openSeq: number;
  readonly aiRun: RefObject<number>;
}

export interface PendingCompareConfirm {
  readonly request: CompareRequest;
  readonly configs: readonly CompareSlotConfig[];
  readonly prepared: AiComparePrepared;
  readonly output?: AiTask["output"];
}

export function useAiCompare(opts: UseAiCompareOptions) {
  const { sessionId, openSeq, aiRun } = opts;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;

  const [preparing, setPreparing] = useState(false);
  const [prepareError, setPrepareError] = useState<string | null>(null);
  const [pendingConfirm, setPendingConfirm] =
    useState<PendingCompareConfirm | null>(null);
  const [activeRequest, setActiveRequest] = useState<CompareRequest | null>(
    null,
  );
  const [activeOutput, setActiveOutput] = useState<
    AiTask["output"] | undefined
  >(undefined);
  const [activeGroupId, setActiveGroupId] = useState<string | null>(null);
  const [historyWarning, setHistoryWarning] = useState<string | null>(null);
  const [slots, setSlots] = useState<readonly CompareSlotState[]>([]);
  const [adoption, setAdoption] = useState<CompareAdoptionState>({
    status: "idle",
  });

  // 準備世代と実行世代を分離し、executePrepared が startCompare の finally(setPreparing(false)) を絶対に飛ばさない。
  const prepareGenRef = useRef(0);
  const runGenRef = useRef(0);
  /** 実行中の run 番号 → slotIndex。 */
  const activeRunsRef = useRef<Map<number, number>>(new Map());
  /** 実行中の run 番号ごとのストリーム途中表示状態。 */
  const streamsRef = useRef<Map<number, StreamPreviewState>>(new Map());
  /** ユーザーが明示キャンセルした run 番号。 */
  const cancelledRunsRef = useRef<Set<number>>(new Set());

  const cancelAllActive = useCallback(() => {
    const runs = [...activeRunsRef.current.keys()];
    activeRunsRef.current.clear();
    streamsRef.current.clear();
    for (const r of runs) {
      cancelledRunsRef.current.add(r);
      void cancelAi(r);
    }
    if (runs.length > 0) {
      setSlots((prev) =>
        prev.map((s) =>
          s.status === "running"
            ? { ...s, status: "cancelled", stream: null }
            : s,
        ),
      );
    }
  }, []);

  // 作品切替（openSeq 変化）時は全スロットをキャンセルし、過去比較結果をすべて破棄する。
  useEffect(() => {
    void openSeq;
    prepareGenRef.current += 1;
    runGenRef.current += 1;
    const runs = [...activeRunsRef.current.keys()];
    activeRunsRef.current.clear();
    streamsRef.current.clear();
    cancelledRunsRef.current.clear();
    for (const r of runs) {
      void cancelAi(r);
    }
    setPreparing(false);
    setPrepareError(null);
    setPendingConfirm(null);
    setActiveRequest(null);
    setActiveOutput(undefined);
    setActiveGroupId(null);
    setHistoryWarning(null);
    setSlots([]);
    setAdoption({ status: "idle" });
  }, [openSeq]);

  // アンマウント時の安全キャンセルと保留世代の無効化。
  useEffect(() => {
    return () => {
      prepareGenRef.current += 1;
      runGenRef.current += 1;
      for (const r of activeRunsRef.current.keys()) {
        void cancelAi(r);
      }
      activeRunsRef.current.clear();
      streamsRef.current.clear();
    };
  }, []);

  // `ai-run-progress` を run 番号で照合し、比較スロットのみへ配送する。
  useEffect(() => {
    let live = true;
    const unlisten = onAiRunProgress((p) => {
      if (!live) return;
      const slotIndex = activeRunsRef.current.get(p.run);
      if (slotIndex === undefined) return;
      const prevStream = streamsRef.current.get(p.run) ?? initialStreamState();
      const nextStream = applyStreamProgress(prevStream, p);
      streamsRef.current.set(p.run, nextStream);
      setSlots((curr) =>
        curr.map((s) =>
          s.slotIndex === slotIndex && s.run === p.run && s.status === "running"
            ? {
                ...s,
                stream: {
                  run: p.run,
                  task: s.stream?.task ?? "",
                  scene: s.stream?.scene ?? null,
                  output: s.stream?.output,
                  attempt: nextStream.attempt,
                  phase: nextStream.phase,
                  chars: nextStream.chars,
                  thinking: nextStream.thinking,
                  previewText: nextStream.previewText,
                  previewTruncated: nextStream.previewTruncated,
                  lastSeq: nextStream.lastSeq,
                },
              }
            : s,
        ),
      );
    });
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, []);

  const executePrepared = useCallback(
    (
      request: CompareRequest,
      configs: readonly CompareSlotConfig[],
      prepared: AiComparePrepared,
      output?: AiTask["output"],
    ) => {
      if (
        prepared.compare_id === null ||
        prepared.all_ready === false ||
        prepared.slots.some((s) => !s.ready || s.digest === null)
      ) {
        setPrepareError(
          "一部のスロットの準備が完了していないため比較を開始できません。設定を確認してください",
        );
        return;
      }
      cancelAllActive();
      const gen = ++runGenRef.current;
      const compareId = prepared.compare_id;
      const groupId = compareId;
      const sessionAtStart = sessionIdRef.current;

      setPendingConfirm(null);
      setPrepareError(null);
      setHistoryWarning(null);
      setActiveRequest(request);
      setActiveOutput(output);
      setActiveGroupId(groupId);
      setAdoption({ status: "idle" });

      const initialSlots: CompareSlotState[] = prepared.slots.map((ps) => {
        const cfg = configs[ps.slot_index] ?? {
          id: `slot-${ps.slot_index}`,
          kind: "connection" as const,
          connection: ps.connection?.name ?? "local",
          model: "",
          effort: "inherit" as const,
        };
        aiRun.current += 1;
        const run = aiRun.current;
        activeRunsRef.current.set(run, ps.slot_index);
        streamsRef.current.set(run, initialStreamState());
        return {
          slotIndex: ps.slot_index,
          config: cfg,
          run,
          status: "running",
          prepared: ps,
          stream: {
            run,
            task: request.taskId,
            scene: request.scene,
            output,
            attempt: 1,
            phase: "text",
            chars: 0,
            thinking: false,
            previewText: "",
            previewTruncated: false,
            lastSeq: 0,
          },
          outcome: null,
          error: null,
        };
      });
      setSlots(initialSlots);

      const tasks = initialSlots.map((slot) => {
        if (
          slot.status !== "running" ||
          slot.run === null ||
          slot.prepared?.digest == null
        ) {
          return Promise.resolve();
        }
        const run = slot.run;
        const slotIndex = slot.slotIndex;
        const digest = slot.prepared.digest;
        return aiCompareRunSlot({
          compareId,
          slotIndex,
          run,
          digest,
          groupId,
          expectedSessionId: sessionAtStart,
        })
          .then((outcome: AiRunOutcome) => {
            activeRunsRef.current.delete(run);
            streamsRef.current.delete(run);
            const wasCancelled = cancelledRunsRef.current.delete(run);
            if (
              !shouldAcceptCompareSlotOutcome({
                gen,
                currentGen: runGenRef.current,
                originSessionId: sessionAtStart,
                currentSessionId: sessionIdRef.current,
                cancelled: wasCancelled,
              })
            ) {
              return;
            }
            if (
              outcome.history_problem !== undefined &&
              outcome.history_problem !== null
            ) {
              setHistoryWarning(
                `実行履歴の保存に失敗しました：${outcome.history_problem}`,
              );
            }
            setSlots((curr) =>
              curr.map((s) =>
                s.slotIndex === slotIndex && s.run === run
                  ? {
                      ...s,
                      status: "done",
                      stream: null,
                      outcome,
                      error: null,
                    }
                  : s,
              ),
            );
          })
          .catch((err: unknown) => {
            activeRunsRef.current.delete(run);
            streamsRef.current.delete(run);
            if (
              !shouldAcceptCompareSlotOutcome({
                gen,
                currentGen: runGenRef.current,
                originSessionId: sessionAtStart,
                currentSessionId: sessionIdRef.current,
                cancelled: false,
              })
            ) {
              cancelledRunsRef.current.delete(run);
              return;
            }
            const wasCancelled = cancelledRunsRef.current.delete(run);
            const msg = String(err);
            const cancelled = wasCancelled || msg.includes("取り消しました");
            setSlots((curr) =>
              curr.map((s) =>
                s.slotIndex === slotIndex && s.run === run
                  ? {
                      ...s,
                      status: cancelled ? "cancelled" : "failed",
                      stream: null,
                      outcome: null,
                      error: cancelled ? null : msg,
                    }
                  : s,
              ),
            );
          });
      });

      void Promise.allSettled(tasks);
    },
    [aiRun, cancelAllActive],
  );

  const startCompare = useCallback(
    async (
      request: CompareRequest,
      configs: readonly CompareSlotConfig[],
      output?: AiTask["output"],
      forceConfirm = false,
      connections: readonly AiConnectionChoice[] = [],
    ) => {
      cancelAllActive();
      const prepGen = ++prepareGenRef.current;
      setPreparing(true);
      setPrepareError(null);
      setPendingConfirm(null);
      setHistoryWarning(null);
      try {
        const prepared = await aiComparePrepare({
          task: request.taskId,
          scene: request.scene,
          route: request.route ?? null,
          refine: request.refine ?? null,
          fixHint: request.fixHint ?? null,
          targets: configs.map((c) => toRunTargetOverride(c, connections)),
          expectedSessionId: sessionIdRef.current,
        });
        if (prepGen !== prepareGenRef.current) return;
        if (prepared.nothing_to_do === true) {
          setSlots([]);
          setActiveRequest(request);
          setActiveOutput(output);
          setActiveGroupId(null);
          setAdoption({ status: "idle" });
          setPrepareError(
            prepared.nothing_to_do_reason ??
              "対象となる行がないため並列比較をスキップしました",
          );
          return;
        }
        const allReady =
          prepared.compare_id !== null &&
          prepared.all_ready !== false &&
          prepared.slots.every((s) => s.ready && s.digest !== null);
        if (!allReady) {
          setSlots(
            prepared.slots.map((ps) => ({
              slotIndex: ps.slot_index,
              config: configs[ps.slot_index] ?? {
                id: `slot-${ps.slot_index}`,
                kind: "connection" as const,
                connection: "local",
                model: "",
                effort: "inherit" as const,
              },
              run: null,
              status: ps.ready ? "idle" : "failed",
              prepared: ps,
              stream: null,
              outcome: null,
              error: ps.ready ? null : (ps.error ?? "実行できません"),
            })),
          );
          setActiveRequest(request);
          setActiveOutput(output);
          setActiveGroupId(null);
          setAdoption({ status: "idle" });
          setPrepareError(
            "準備に失敗したスロットがあるため並列比較を開始しませんでした。各スロットのエラーを確認してください",
          );
          return;
        }
        if (forceConfirm || compareNeedsCloudConfirm(prepared.slots)) {
          setPendingConfirm({ request, configs, prepared, output });
          return;
        }
        executePrepared(request, configs, prepared, output);
      } catch (err: unknown) {
        if (prepGen === prepareGenRef.current) {
          setPrepareError(String(err));
        }
      } finally {
        if (prepGen === prepareGenRef.current) {
          setPreparing(false);
        }
      }
    },
    [cancelAllActive, executePrepared],
  );

  const confirmAndRun = useCallback(() => {
    if (pendingConfirm === null) return;
    executePrepared(
      pendingConfirm.request,
      pendingConfirm.configs,
      pendingConfirm.prepared,
      pendingConfirm.output,
    );
  }, [pendingConfirm, executePrepared]);

  const dismissConfirm = useCallback(() => {
    setPendingConfirm(null);
  }, []);

  const cancelSlot = useCallback((slotIndex: number) => {
    let targetRun: number | null = null;
    for (const [r, idx] of activeRunsRef.current.entries()) {
      if (idx === slotIndex) {
        targetRun = r;
        break;
      }
    }
    if (targetRun === null) return;
    activeRunsRef.current.delete(targetRun);
    streamsRef.current.delete(targetRun);
    cancelledRunsRef.current.add(targetRun);
    void cancelAi(targetRun);
    setSlots((curr) =>
      curr.map((s) =>
        s.slotIndex === slotIndex && s.status === "running"
          ? { ...s, status: "cancelled", stream: null }
          : s,
      ),
    );
  }, []);

  const runningCount = slots.filter((s) => s.status === "running").length;

  return {
    preparing,
    prepareError,
    historyWarning,
    pendingConfirm,
    activeRequest,
    activeOutput,
    activeGroupId,
    slots,
    runningCount,
    adoption,
    setAdoption,
    startCompare,
    confirmAndRun,
    dismissConfirm,
    cancelSlot,
    cancelAll: cancelAllActive,
  };
}
