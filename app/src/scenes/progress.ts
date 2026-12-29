// 執筆進捗の算出（T5-11、D099）：企画書 `concept.md` の想定文字数（`volume.chars`）に対する
// 全体・ルート別・章別の文字数進捗とスタブ残数・AI 下書き数を求める。

import type { ChapterTitle, SceneSummary } from "../core/types.ts";
import { chapterName } from "./list.ts";

export interface RouteProgress {
  readonly route: string;
  readonly chars: number;
  readonly scenes: number;
  readonly stubs: number;
  readonly aiDrafts: number;
  readonly sharePercent: number;
}

export interface ChapterProgress {
  readonly file: string;
  readonly title: string;
  readonly chars: number;
  readonly scenes: number;
  readonly stubs: number;
}

export interface WritingProgress {
  readonly totalChars: number;
  readonly targetChars: number | null;
  /** 想定文字数に対する達成率（四捨五入整数 %。100% 超もそのまま返す）。未設定時は null。 */
  readonly percent: number | null;
  /** プログレスバーの描画幅（0〜100）。 */
  readonly barPercent: number;
  readonly totalScenes: number;
  readonly stubCount: number;
  readonly aiDraftCount: number;
  readonly writtenCount: number;
  readonly byRoute: readonly RouteProgress[];
  readonly byChapter: readonly ChapterProgress[];
}

export function computeWritingProgress(
  scenes: readonly SceneSummary[],
  chapters: readonly ChapterTitle[],
  targetChars: number | null | undefined,
): WritingProgress {
  const target =
    typeof targetChars === "number" &&
    Number.isFinite(targetChars) &&
    targetChars > 0
      ? Math.round(targetChars)
      : null;

  let totalChars = 0;
  let stubCount = 0;
  let aiDraftCount = 0;
  let writtenCount = 0;

  const routeMap = new Map<
    string,
    { chars: number; scenes: number; stubs: number; aiDrafts: number }
  >();
  const chapterMap = new Map<
    string,
    { chars: number; scenes: number; stubs: number }
  >();

  for (const s of scenes) {
    totalChars += s.chars;
    if (s.is_stub) stubCount += 1;
    else writtenCount += 1;
    if (s.meta.status === "ai-draft") aiDraftCount += 1;

    const routeKey =
      s.meta.route !== null && s.meta.route.trim() !== ""
        ? s.meta.route.trim()
        : "共通・未設定";
    const r = routeMap.get(routeKey) ?? {
      chars: 0,
      scenes: 0,
      stubs: 0,
      aiDrafts: 0,
    };
    r.chars += s.chars;
    r.scenes += 1;
    if (s.is_stub) r.stubs += 1;
    if (s.meta.status === "ai-draft") r.aiDrafts += 1;
    routeMap.set(routeKey, r);

    const c = chapterMap.get(s.file) ?? { chars: 0, scenes: 0, stubs: 0 };
    c.chars += s.chars;
    c.scenes += 1;
    if (s.is_stub) c.stubs += 1;
    chapterMap.set(s.file, c);
  }

  const percent =
    target !== null ? Math.round((totalChars / target) * 100) : null;
  const barPercent =
    target !== null
      ? Math.max(0, Math.min(100, (totalChars / target) * 100))
      : scenes.length > 0
        ? Math.round((writtenCount / scenes.length) * 100)
        : 0;

  const byRoute: RouteProgress[] = [...routeMap.entries()].map(
    ([route, info]) => ({
      route,
      chars: info.chars,
      scenes: info.scenes,
      stubs: info.stubs,
      aiDrafts: info.aiDrafts,
      sharePercent:
        totalChars > 0 ? Math.round((info.chars / totalChars) * 100) : 0,
    }),
  );

  const byChapter: ChapterProgress[] = [...chapterMap.entries()].map(
    ([file, info]) => ({
      file,
      title: chapterName(file, chapters),
      chars: info.chars,
      scenes: info.scenes,
      stubs: info.stubs,
    }),
  );

  return {
    totalChars,
    targetChars: target,
    percent,
    barPercent,
    totalScenes: scenes.length,
    stubCount,
    aiDraftCount,
    writtenCount,
    byRoute,
    byChapter,
  };
}
