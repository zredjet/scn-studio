import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { runPlaythrough } from "../core/api.ts";
import type { IrDiagnostic, Playthrough, Summary } from "../core/types.ts";

/** 検証の段階2（自動巡回・表記ゆれ。T3-2）の実行と結果の管理。 */
export function useStage2(
  currentSummary: Summary | null,
  allDiagnostics: readonly IrDiagnostic[],
) {
  const [stage2, setStage2] = useState<Playthrough | null>(null);
  const [stage2Running, setStage2Running] = useState(false);
  const [stage2Error, setStage2Error] = useState<string | null>(null);
  const [stage2Discarded, setStage2Discarded] = useState(false);
  /** 段階2を最後に実行した時刻（`HH:MM`、検証の画面。T4-19、U08）。 */
  const [stage2At, setStage2At] = useState<string | null>(null);
  /** 自動巡回を走らせたときの要約（本文が変わったら結果を捨てる）。 */
  const stage2Summary = useRef<Summary | null>(null);
  /** 今の本文（走らせている途中で変わったかを、結果を受け取ったときに見る）。 */
  const latestSummary = useRef(currentSummary);
  latestSummary.current = currentSummary;
  const stage2Ref = useRef(stage2);
  stage2Ref.current = stage2;

  useEffect(() => {
    if (currentSummary === stage2Summary.current) return;
    stage2Summary.current = null;
    if (stage2Ref.current !== null) {
      setStage2(null);
      setStage2Discarded(true);
    }
  }, [currentSummary]);

  const runStage2 = useCallback(() => {
    setStage2Running(true);
    setStage2Error(null);
    const at = currentSummary;
    runPlaythrough()
      .then((report) => {
        // 走らせている途中で本文が変わった（作品を開き直したときも）なら、結果は古いので捨てる。
        if (latestSummary.current !== at) {
          setStage2(null);
          setStage2Discarded(true);
          return;
        }
        stage2Summary.current = at;
        setStage2Discarded(false);
        setStage2(report);
        const now = new Date();
        setStage2At(
          `${String(now.getHours()).padStart(2, "0")}:${String(now.getMinutes()).padStart(2, "0")}`,
        );
      })
      .catch((e: unknown) => setStage2Error(String(e)))
      .finally(() => setStage2Running(false));
  }, [currentSummary]);

  const checkDiagnostics = useMemo(
    () => [...allDiagnostics, ...(stage2?.diagnostics ?? [])],
    [allDiagnostics, stage2],
  );

  // 変数の画面の取りうる値（T4-24、N9）。
  const variablesStage2 = useMemo(
    () => ({
      report: stage2,
      running: stage2Running,
      discarded: stage2Discarded,
      error: stage2Error,
    }),
    [stage2, stage2Running, stage2Discarded, stage2Error],
  );

  return {
    stage2,
    stage2Running,
    stage2Error,
    stage2Discarded,
    stage2At,
    runStage2,
    checkDiagnostics,
    variablesStage2,
  };
}
