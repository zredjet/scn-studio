// 物語ワークスペース上部の離散 3 段階解像度切替バー（全編 / 章 / シーン。T7-05、D106）。

import type { ReviewSummary } from "../core/types.ts";
import { IS_MAC, keyLabel } from "../shell/palette.ts";
import {
  RESOLUTION_LABEL,
  type StoryResolution,
  unreadSummaryLabel,
} from "./model.ts";

const ORDER: readonly StoryResolution[] = ["whole", "chapter", "scene"];
const KEYS: Record<StoryResolution, string> = {
  whole: "Alt-Mod-1",
  chapter: "Alt-Mod-2",
  scene: "Alt-Mod-3",
};

interface Props {
  readonly resolution: StoryResolution;
  readonly onChange: (next: StoryResolution) => void;
  readonly reviewSummary?: ReviewSummary | null;
  readonly onJumpFirstUnread?: () => void;
}

export function StoryResolutionBar({
  resolution,
  onChange,
  reviewSummary = null,
  onJumpFirstUnread,
}: Props) {
  const unreadLabel = unreadSummaryLabel(reviewSummary);
  return (
    <div className="story-res-bar">
      <fieldset className="seg story-res-seg" aria-label="表示解像度">
        {ORDER.map((level) => (
          <button
            key={level}
            type="button"
            className="story-res-btn"
            aria-pressed={resolution === level}
            title={`${RESOLUTION_LABEL[level]}表示（${keyLabel(KEYS[level], IS_MAC)}）`}
            onClick={() => onChange(level)}
          >
            {RESOLUTION_LABEL[level]}
          </button>
        ))}
      </fieldset>
      {unreadLabel !== null && (
        <button
          type="button"
          className={
            reviewSummary?.gate.blocked === true
              ? "tag tag-warn story-unread-pill"
              : "tag tag-unread-ai story-unread-pill"
          }
          title={
            reviewSummary?.gate.message ??
            "未読の AI 生成シーンへ移動して通読・既読確認します"
          }
          onClick={onJumpFirstUnread}
        >
          {unreadLabel}
        </button>
      )}
    </div>
  );
}
