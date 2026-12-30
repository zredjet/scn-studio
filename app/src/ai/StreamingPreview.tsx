// AI ストリーミング途中表示コンポーネント（Phase 6 Wave 1、T6-05、D103）。
// 実行中の思考・JSON 修復・生成テキストをリアルタイム表示し、ユーザーの上スクロールで自動追従を一時停止する。

import { useEffect, useRef } from "react";
import type { AiTask } from "../core/types.ts";
import { progressText, type RunState } from "./model.ts";
import { isJsonOutputTask } from "./streaming.ts";

interface Props {
  readonly running: RunState | null;
  readonly output?: AiTask["output"];
}

export function StreamingPreview({ running, output }: Props) {
  const preRef = useRef<HTMLPreElement | null>(null);
  const pinnedRef = useRef(true);
  const previewText = running?.previewText ?? "";
  const phase =
    running?.phase ?? (running?.thinking === true ? "thinking" : "text");
  const effectiveOutput = running?.output ?? output;
  const compact = isJsonOutputTask(effectiveOutput);
  const showBody = phase === "text" && previewText !== "";

  // 新しい実行が始まったら自動追従をオンに戻す。
  const runId = running?.run ?? null;
  useEffect(() => {
    void runId;
    pinnedRef.current = true;
  }, [runId]);

  useEffect(() => {
    const el = preRef.current;
    if (el === null || !pinnedRef.current || !showBody || previewText === "") {
      return;
    }
    el.scrollTop = el.scrollHeight;
  }, [previewText, showBody]);

  if (running === null) return null;

  const statusClass =
    phase === "repairing"
      ? "ai-stream-head is-repairing"
      : phase === "thinking"
        ? "ai-stream-head is-thinking"
        : "ai-stream-head";

  return (
    <div className="ai-stream-preview">
      <div className={statusClass} aria-live="polite">
        <span className="ai-stream-dot" aria-hidden="true" />
        <span className="t-caption">{progressText(running)}</span>
      </div>
      {showBody && (
        <pre
          ref={preRef}
          className={compact ? "ai-stream-body is-compact" : "ai-stream-body"}
          onScroll={(e) => {
            const el = e.currentTarget;
            pinnedRef.current =
              el.scrollHeight - el.scrollTop - el.clientHeight <= 24;
          }}
        >
          {previewText}
        </pre>
      )}
      {showBody && running.previewTruncated === true && (
        <p className="t-caption t-3 ai-stream-note">
          途中表示は直近 64KB までです（完了時に確定結果へ切り替わります）
        </p>
      )}
    </div>
  );
}
