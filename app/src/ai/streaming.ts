// AI ストリーミング途中表示の状態機械（Phase 6 Wave 1、T6-05、D103）。
// React や DOM に依存させず、seq 順序・欠番耐性・attempt 切替リセット・UTF-16 サロゲート安全な 64 KiB 上限を単体テストで検証する。

import type { AiRunProgress, AiStreamPhase, AiTask } from "../core/types.ts";

/** ライブ表示バッファの最大 UTF-8 バイト数（64 KiB）。 */
export const MAX_STREAM_PREVIEW_BYTES = 64 * 1024;
/** 互換エイリアス（UTF-8 バイト上限 64 KiB）。 */
export const MAX_STREAM_PREVIEW_UNITS = MAX_STREAM_PREVIEW_BYTES;

/** ストリーミング途中表示の状態。 */
export interface StreamPreviewState {
  readonly attempt: number;
  readonly phase: AiStreamPhase;
  readonly chars: number;
  readonly thinking: boolean;
  readonly previewText: string;
  readonly previewTruncated: boolean;
  readonly lastSeq: number;
}

export function initialStreamState(): StreamPreviewState {
  return {
    attempt: 1,
    phase: "text",
    chars: 0,
    thinking: false,
    previewText: "",
    previewTruncated: false,
    lastSeq: 0,
  };
}

/**
 * 文字列末尾を厳密な UTF-8 バイト上限 `maxBytes` 以内に収まるよう、UTF-16 サロゲートペアを割らずに切り出す。
 */
export function capStreamPreview(
  text: string,
  maxBytes: number = MAX_STREAM_PREVIEW_BYTES,
): { readonly text: string; readonly truncated: boolean } {
  if (maxBytes <= 0) {
    return { text: "", truncated: text.length > 0 };
  }
  // ASCII のみでも 1 文字 = 1 バイトなので、UTF-16 長 × 3 <= maxBytes かつサロゲート無しの高速判定でなく、
  // 末尾から厳密に UTF-8 バイト長を合算して 64 KiB 境界を決める（最大でも O(N) で日本語 3B・絵文字 4B を正確に扱う）。
  let bytes = 0;
  let start = text.length;
  for (let i = text.length - 1; i >= 0; i -= 1) {
    const code = text.charCodeAt(i);
    let charBytes: number;
    let step = 1;
    if (code >= 0xdc00 && code <= 0xdfff && i > 0) {
      const hi = text.charCodeAt(i - 1);
      if (hi >= 0xd800 && hi <= 0xdbff) {
        charBytes = 4;
        step = 2;
      } else {
        charBytes = 3;
      }
    } else if (code < 0x80) {
      charBytes = 1;
    } else if (code < 0x800) {
      charBytes = 2;
    } else {
      charBytes = 3;
    }
    if (bytes + charBytes > maxBytes) {
      return { text: text.slice(start), truncated: true };
    }
    bytes += charBytes;
    start = i - (step - 1);
    if (step === 2) {
      i -= 1;
    }
  }
  return { text, truncated: false };
}

/**
 * `ai-run-progress` イベント 1 件を状態へ適用する。
 * - `attempt < state.attempt` または同一試行で `seq <= state.lastSeq` の古い・重複イベントは破棄する。
 * - `attempt > state.attempt`（例：1 → 2 自動修復遷移）では `previewText` を暗黙リセットする。
 * - `phase !== "text"`（`thinking` / `repairing`）では `delta` をプレビューへ混ぜない。
 */
export function applyStreamProgress(
  state: StreamPreviewState,
  event: AiRunProgress,
): StreamPreviewState {
  const attempt = event.attempt ?? 1;
  const seq = event.seq ?? state.lastSeq + 1;
  const phase: AiStreamPhase =
    event.phase ?? (event.thinking ? "thinking" : "text");
  const delta = event.delta ?? "";
  const reset = event.reset === true;

  if (attempt < state.attempt) {
    return state;
  }
  if (attempt === state.attempt && seq <= state.lastSeq) {
    return state;
  }

  // 試行が切り替わった（初回 → JSON 自動修復リトライなど）：バッファを必ず初期化する。
  if (attempt > state.attempt) {
    const initial =
      phase === "text" && delta !== ""
        ? capStreamPreview(delta)
        : { text: "", truncated: false };
    return {
      attempt,
      phase,
      chars: event.chars,
      thinking: phase === "thinking",
      previewText: initial.text,
      previewTruncated: initial.truncated,
      lastSeq: seq,
    };
  }

  // 同一試行での全文置換（Codex 途中書き直し・単独 </think> 破棄・修復開始リセット）。
  if (reset) {
    const replaced =
      phase === "text" && delta !== ""
        ? capStreamPreview(delta)
        : { text: "", truncated: false };
    return {
      attempt,
      phase,
      chars: event.chars,
      thinking: phase === "thinking",
      previewText: replaced.text,
      previewTruncated: replaced.truncated,
      lastSeq: seq,
    };
  }

  // 通常増分：非思考テキストフェーズのときだけ末尾追記する。
  if (phase === "text" && delta !== "") {
    const combined = state.previewText + delta;
    const capped = capStreamPreview(combined);
    return {
      attempt,
      phase,
      chars: event.chars,
      thinking: false,
      previewText: capped.text,
      previewTruncated: state.previewTruncated || capped.truncated,
      lastSeq: seq,
    };
  }

  return {
    attempt,
    phase,
    chars: event.chars,
    thinking: phase === "thinking",
    previewText: state.previewText,
    previewTruncated: state.previewTruncated,
    lastSeq: seq,
  };
}

/** 自由文タスクか JSON 出力タスクか（ストリーミングプレビュー枠の高さを決める）。 */
export function isJsonOutputTask(
  output: AiTask["output"] | undefined,
): boolean {
  if (output === undefined) return false;
  return (
    output !== "summary" &&
    output !== "draft" &&
    output !== "plot" &&
    output !== "dialogue"
  );
}
