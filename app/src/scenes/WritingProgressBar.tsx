// 執筆進捗バー（T5-11、D099）：想定文字数に対する全体進捗・スタブ残数・ルート別／章別内訳。

import { useMemo, useState } from "react";
import type {
  ChapterTitle,
  ReviewSummary,
  SceneSummary,
} from "../core/types.ts";
import { formatChars } from "../shell/scene.ts";
import { computeWritingProgress } from "./progress.ts";

interface Props {
  readonly scenes: readonly SceneSummary[];
  readonly chapters: readonly ChapterTitle[];
  readonly targetChars?: number | null;
  /** 既読/未読AIの分離進捗（T7-05・D106）。 */
  readonly reviewSummary?: ReviewSummary | null;
  /** コンパクト 1 行表示（プロットヘッダ用）。 */
  readonly compact?: boolean;
}

export function WritingProgressBar({
  scenes,
  chapters,
  targetChars = null,
  reviewSummary = null,
  compact = false,
}: Props) {
  const [expanded, setExpanded] = useState(false);
  const progress = useMemo(
    () => computeWritingProgress(scenes, chapters, targetChars),
    [scenes, chapters, targetChars],
  );

  // 未読AI文字を既読済み文字と分離表示する（D106：未読のAI生成文字を執筆進捗に混ぜて水増ししない）。
  // 想定文字数ありでは目標文字数を分母にし、未設定時は既存 barPercent（執筆済シーン率）を既読／未読比で分割して
  // 最後の 1 行を既読にした瞬間にバー幅が急変しないようにする。
  const hasUnread = reviewSummary !== null && reviewSummary.unread_ai_chars > 0;
  const unreadChars = hasUnread ? reviewSummary.unread_ai_chars : 0;
  const reviewedChars = hasUnread
    ? Math.max(0, progress.totalChars - unreadChars)
    : progress.totalChars;
  let reviewedBarPercent = progress.barPercent;
  let unreadBarPercent = 0;
  if (hasUnread) {
    if (progress.targetChars !== null && progress.targetChars > 0) {
      reviewedBarPercent = Math.min(
        100,
        (reviewedChars / progress.targetChars) * 100,
      );
      unreadBarPercent = Math.min(
        100 - reviewedBarPercent,
        (unreadChars / progress.targetChars) * 100,
      );
    } else if (reviewSummary.total_chars > 0) {
      const reviewedRatio =
        reviewSummary.reviewed_chars / reviewSummary.total_chars;
      const unreadRatio =
        reviewSummary.unread_ai_chars / reviewSummary.total_chars;
      reviewedBarPercent = progress.barPercent * reviewedRatio;
      unreadBarPercent = progress.barPercent * unreadRatio;
    }
  }

  const summaryLabel =
    progress.targetChars !== null
      ? hasUnread
        ? `既読 ${formatChars(reviewedChars)} / ${formatChars(progress.targetChars)}（${Math.round((reviewedChars / progress.targetChars) * 100)}%）`
        : `${formatChars(progress.totalChars)} / ${formatChars(progress.targetChars)}（${progress.percent}%）`
      : hasUnread
        ? `既読 ${formatChars(reviewedChars)}`
        : `${formatChars(progress.totalChars)}`;

  if (compact) {
    return (
      <div
        className="progress-compact"
        title="執筆進捗（既読済文字数・想定文字数・スタブ残数）"
      >
        <span className="progress-compact-text">{summaryLabel}</span>
        <span
          className="progress-track is-compact"
          role="progressbar"
          aria-label="執筆進捗"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(reviewedBarPercent)}
        >
          <span
            className="progress-fill"
            style={{ width: `${reviewedBarPercent}%` }}
          />
          {unreadBarPercent > 0 && (
            <span
              className="progress-fill-unread"
              style={{ width: `${unreadBarPercent}%` }}
            />
          )}
        </span>
        <span className="t-caption t-3">
          スタブ残 {progress.stubCount}
          {hasUnread
            ? ` · 未読AI ${formatChars(unreadChars)}`
            : progress.aiDraftCount > 0
              ? ` · AI下書き ${progress.aiDraftCount}`
              : ""}
        </span>
      </div>
    );
  }

  return (
    <div className="writing-progress">
      <button
        type="button"
        className="writing-progress-toggle"
        aria-expanded={expanded}
        onClick={() => setExpanded((v) => !v)}
      >
        <div className="writing-progress-row">
          <span className="writing-progress-title">
            <span aria-hidden="true">{expanded ? "▾" : "▸"}</span> 執筆進捗
          </span>
          <span className="writing-progress-stat mono">{summaryLabel}</span>
        </div>
        <div
          className="progress-track"
          role="progressbar"
          aria-label="全体の執筆進捗（既読済）"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(reviewedBarPercent)}
        >
          <span
            className="progress-fill"
            style={{ width: `${reviewedBarPercent}%` }}
          />
          {unreadBarPercent > 0 && (
            <span
              className="progress-fill-unread"
              style={{ width: `${unreadBarPercent}%` }}
            />
          )}
        </div>
        <div className="writing-progress-sub">
          <span>
            執筆済 {progress.writtenCount}/{progress.totalScenes}
          </span>
          <span>スタブ残 {progress.stubCount}</span>
          {hasUnread ? (
            <span className="writing-progress-unread">
              未読AI {formatChars(unreadChars)}
            </span>
          ) : (
            progress.aiDraftCount > 0 && (
              <span>AI下書き {progress.aiDraftCount}</span>
            )
          )}
        </div>
      </button>

      {expanded && (
        <div className="writing-progress-detail">
          {progress.targetChars === null && (
            <p className="writing-progress-hint">
              企画書の「想定文字数」を入れると目標に対する進捗率が出ます。
            </p>
          )}
          {progress.byRoute.length > 0 && (
            <div className="writing-progress-group">
              <span className="h-label">ルート別</span>
              <ul>
                {progress.byRoute.map((r) => (
                  <li key={r.route}>
                    <span className="writing-progress-name">{r.route}</span>
                    <span className="mono t-caption">
                      {formatChars(r.chars)}
                      {r.stubs > 0 ? ` · 残${r.stubs}` : ""}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {progress.byChapter.length > 0 && (
            <div className="writing-progress-group">
              <span className="h-label">章別</span>
              <ul>
                {progress.byChapter.map((c) => (
                  <li key={c.file}>
                    <span className="writing-progress-name">{c.title}</span>
                    <span className="mono t-caption">
                      {formatChars(c.chars)}
                      {c.stubs > 0 ? ` · 残${c.stubs}` : ""}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
