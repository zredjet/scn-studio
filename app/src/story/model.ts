// 解像度 3 段階・全編仮稿ワークスペースの純粋ロジック（Phase 7 Wave 3、T7-05、D106）。
// React・DOM に依存させず、app/test/story_workspace.test.ts でユニットテストする。

import type {
  ReviewSummary,
  SceneReviewStatus,
  SceneSummary,
  Summary,
  SummaryChangeImpact,
} from "../core/types.ts";

/** 物語ワークスペースの離散 3 段階解像度（連続ズームは使わず 3 段に固定）。 */
export type StoryResolution = "whole" | "chapter" | "scene";

export const RESOLUTION_LABEL: Record<StoryResolution, string> = {
  whole: "全編",
  chapter: "章",
  scene: "シーン",
};

/** 紙面密度（進捗バーに頼らず文字の詰まり具合で進捗を示すための段階）。 */
export type SceneDensity = "stub" | "light" | "medium" | "dense";

/** 分岐点に折りたたむ別ルート帯。 */
export interface FoldedBranch {
  readonly targetRoute: string;
  readonly targetSceneId: string;
  readonly targetTitle: string;
  readonly condition: string | null;
  readonly label: string | null;
  readonly routeSceneCount: number;
}

/** 全編ビュー（L1）の 1 シーン行。 */
export interface WholeSceneRow {
  readonly scene: SceneSummary;
  readonly routeLabel: string;
  readonly density: SceneDensity;
  readonly review: SceneReviewStatus | null;
  readonly foldedBranches: readonly FoldedBranch[];
  readonly outgoingCount: number;
}

/** 全編ビュー（L1）の 1 章グループ。 */
export interface WholeChapterGroup {
  readonly file: string;
  readonly title: string;
  readonly scenes: readonly WholeSceneRow[];
  readonly totalChars: number;
  readonly reviewedChars: number;
  readonly unreadAiLines: number;
  readonly stubCount: number;
}

/** 全編ビュー（L1）全体のモデル。 */
export interface WholeStoryOutline {
  readonly routes: readonly string[];
  readonly commonRoute: string;
  readonly activeRoute: string | null;
  readonly chapters: readonly WholeChapterGroup[];
  readonly totalScenes: number;
  readonly visibleScenes: number;
}

/** 章ビュー（L2）の左右余白に出す別ルート帯。 */
export interface MarginBranchRibbon {
  readonly direction: "incoming" | "outgoing";
  readonly sceneId: string;
  readonly sceneTitle: string;
  readonly peerRoute: string;
  readonly peerSceneId: string;
  readonly peerTitle: string;
  readonly label: string | null;
  readonly condition: string | null;
}

/** 章ビュー（L2）のモデル。 */
export interface ChapterLaneView {
  readonly file: string;
  readonly title: string;
  readonly activeRoute: string | null;
  readonly routes: readonly string[];
  readonly scenes: readonly WholeSceneRow[];
  readonly ribbons: readonly MarginBranchRibbon[];
  readonly stubIds: readonly string[];
}

const UNSET_ROUTE = "ルート未設定";

/** 文字数から紙面密度段階を返す。 */
export function sceneDensityOf(scene: SceneSummary): SceneDensity {
  if (scene.is_stub || scene.chars <= 0) return "stub";
  if (scene.chars < 300) return "light";
  if (scene.chars < 1200) return "medium";
  return "dense";
}

/** シーンのルート表示名（開始シーンのルートを共通先頭にする）。 */
export function resolveCommonRoute(summary: Summary): string {
  const start =
    summary.scenes.find((s) => s.id === summary.start_scene) ??
    summary.scenes[0];
  return start?.meta.route?.trim() || "共通";
}

/** 作品内のルート一覧（共通先頭、以降は初出順）。sceneRouteLabel と完全に同じ正規化を使う。 */
export function listStoryRoutes(summary: Summary): readonly string[] {
  const common = resolveCommonRoute(summary);
  const seen = new Set<string>([common]);
  const routes: string[] = [common];
  for (const sc of summary.scenes) {
    const r = sceneRouteLabel(sc, common);
    if (!seen.has(r)) {
      seen.add(r);
      routes.push(r);
    }
  }
  return routes;
}

function sceneRouteLabel(scene: SceneSummary, commonRoute: string): string {
  const raw = scene.meta.route?.trim();
  if (raw !== undefined && raw !== "") return raw;
  return commonRoute === "共通" ? "共通" : UNSET_ROUTE;
}

/**
 * 全編ビュー（L1）の縦アウトラインを構築する。
 * `activeRoute === null` のときは共通＋全ルートを表示し、個別ルート指定時は
 * 「共通ルート＋選択ルート」の 1 本を縦に表示して他ルートは分岐位置に折りたたむ。
 */
export function buildWholeStoryOutline(
  summary: Summary,
  review: ReviewSummary | null,
  activeRoute: string | null,
): WholeStoryOutline {
  const commonRoute = resolveCommonRoute(summary);
  const routes = listStoryRoutes(summary);
  const sceneById = new Map<string, SceneSummary>(
    summary.scenes.map((s) => [s.id, s]),
  );
  const reviewById = new Map<string, SceneReviewStatus>(
    (review?.scenes ?? []).map((s) => [s.scene_id, s]),
  );
  const chapterTitleMap = new Map<string, string>(
    summary.chapters.map((c) => [
      c.file,
      c.title ?? c.file.replace(/^story\//, ""),
    ]),
  );

  // ルートごとのシーン数を数える。
  const routeCounts = new Map<string, number>();
  for (const sc of summary.scenes) {
    const rl = sceneRouteLabel(sc, commonRoute);
    routeCounts.set(rl, (routeCounts.get(rl) ?? 0) + 1);
  }

  // 出元の辺を索引化。
  const edgesByFrom = new Map<
    string,
    {
      readonly to: string;
      readonly label: string | null;
      readonly cond_text: string | null;
    }[]
  >();
  for (const edge of summary.edges) {
    const list = edgesByFrom.get(edge.from) ?? [];
    list.push({ to: edge.to, label: edge.label, cond_text: edge.cond_text });
    edgesByFrom.set(edge.from, list);
  }

  const chapterOrder: string[] = [];
  const chapterSeen = new Set<string>();
  for (const ch of summary.chapters) {
    if (!chapterSeen.has(ch.file)) {
      chapterSeen.add(ch.file);
      chapterOrder.push(ch.file);
    }
  }
  for (const sc of summary.scenes) {
    if (!chapterSeen.has(sc.file)) {
      chapterSeen.add(sc.file);
      chapterOrder.push(sc.file);
    }
  }

  const matchesActive = (rl: string): boolean => {
    if (activeRoute === null) return true;
    return rl === activeRoute || rl === commonRoute;
  };

  const chapters: WholeChapterGroup[] = [];
  let visibleScenes = 0;

  for (const file of chapterOrder) {
    const fileScenes = summary.scenes.filter((s) => s.file === file);
    const rows: WholeSceneRow[] = [];
    let totalChars = 0;
    let reviewedChars = 0;
    let unreadAiLines = 0;
    let stubCount = 0;

    for (const sc of fileScenes) {
      const rl = sceneRouteLabel(sc, commonRoute);
      if (!matchesActive(rl)) continue;

      const outgoing = edgesByFrom.get(sc.id) ?? [];
      const folded: FoldedBranch[] = [];
      const foldedKeys = new Set<string>();
      for (const e of outgoing) {
        const dest = sceneById.get(e.to);
        if (dest === undefined) continue;
        const destRoute = sceneRouteLabel(dest, commonRoute);
        // 別のルートへ分岐する辺を折りたたみ帯として表示する（すでに表示中の共通↔選択でもルート境界なら示す）。
        if (destRoute !== rl && !matchesActive(destRoute)) {
          const key = `${destRoute}\u0000${dest.id}`;
          if (foldedKeys.has(key)) continue;
          foldedKeys.add(key);
          folded.push({
            targetRoute: destRoute,
            targetSceneId: dest.id,
            targetTitle: dest.title || dest.id,
            condition: e.cond_text,
            label: e.label,
            routeSceneCount: routeCounts.get(destRoute) ?? 1,
          });
        }
      }

      const rv = reviewById.get(sc.id) ?? null;
      totalChars += sc.chars;
      reviewedChars += rv ? rv.reviewed_chars : sc.chars;
      unreadAiLines += rv ? rv.unread_ai_lines : 0;
      if (sc.is_stub) stubCount += 1;

      rows.push({
        scene: sc,
        routeLabel: rl,
        density: sceneDensityOf(sc),
        review: rv,
        foldedBranches: folded,
        outgoingCount: outgoing.length,
      });
    }

    visibleScenes += rows.length;
    if (rows.length > 0 || activeRoute === null) {
      chapters.push({
        file,
        title: chapterTitleMap.get(file) ?? file.replace(/^story\//, ""),
        scenes: rows,
        totalChars,
        reviewedChars,
        unreadAiLines,
        stubCount,
      });
    }
  }

  return {
    routes,
    commonRoute,
    activeRoute,
    chapters,
    totalScenes: summary.scenes.length,
    visibleScenes,
  };
}

/**
 * 章ビュー（L2）のモデルを構築する。
 * 選択章内の対象ルートを中央縦列に並べ、別ルートとの出入りを左右余白の帯として抽出する。
 */
export function buildChapterLaneView(
  summary: Summary,
  review: ReviewSummary | null,
  chapterFile: string,
  activeRoute: string | null,
): ChapterLaneView {
  const outline = buildWholeStoryOutline(summary, review, activeRoute);
  const chapterExists =
    chapterFile !== "" &&
    (summary.chapters.some((c) => c.file === chapterFile) ||
      summary.scenes.some((s) => s.file === chapterFile));
  const chapterTitle =
    summary.chapters.find((c) => c.file === chapterFile)?.title ??
    chapterFile.replace(/^story\//, "");
  // 選択中の章が作品に存在するなら、ルート絞り込みで 0 件になっても別の章へ勝手に飛ばさない。
  const group =
    outline.chapters.find((c) => c.file === chapterFile) ??
    (chapterExists
      ? {
          file: chapterFile,
          title: chapterTitle,
          scenes: [],
          totalChars: 0,
          reviewedChars: 0,
          unreadAiLines: 0,
          stubCount: 0,
        }
      : (outline.chapters[0] ?? {
          file: chapterFile,
          title: chapterTitle,
          scenes: [],
          totalChars: 0,
          reviewedChars: 0,
          unreadAiLines: 0,
          stubCount: 0,
        }));

  const commonRoute = outline.commonRoute;
  const sceneById = new Map<string, SceneSummary>(
    summary.scenes.map((s) => [s.id, s]),
  );
  const inLane = new Set(group.scenes.map((r) => r.scene.id));
  const ribbons: MarginBranchRibbon[] = [];
  const seenRibbons = new Set<string>();

  for (const edge of summary.edges) {
    const fromSc = sceneById.get(edge.from);
    const toSc = sceneById.get(edge.to);
    if (fromSc === undefined || toSc === undefined) continue;
    const fromRoute = sceneRouteLabel(fromSc, commonRoute);
    const toRoute = sceneRouteLabel(toSc, commonRoute);

    if (
      inLane.has(edge.from) &&
      !inLane.has(edge.to) &&
      toRoute !== fromRoute
    ) {
      const k = `out:${edge.from}:${edge.to}`;
      if (!seenRibbons.has(k)) {
        seenRibbons.add(k);
        ribbons.push({
          direction: "outgoing",
          sceneId: fromSc.id,
          sceneTitle: fromSc.title || fromSc.id,
          peerRoute: toRoute,
          peerSceneId: toSc.id,
          peerTitle: toSc.title || toSc.id,
          label: edge.label,
          condition: edge.cond_text,
        });
      }
    } else if (
      !inLane.has(edge.from) &&
      inLane.has(edge.to) &&
      fromRoute !== toRoute
    ) {
      const k = `in:${edge.from}:${edge.to}`;
      if (!seenRibbons.has(k)) {
        seenRibbons.add(k);
        ribbons.push({
          direction: "incoming",
          sceneId: toSc.id,
          sceneTitle: toSc.title || toSc.id,
          peerRoute: fromRoute,
          peerSceneId: fromSc.id,
          peerTitle: fromSc.title || fromSc.id,
          label: edge.label,
          condition: edge.cond_text,
        });
      }
    }
  }

  return {
    file: group.file,
    title: group.title,
    activeRoute,
    routes: outline.routes,
    scenes: group.scenes,
    ribbons,
    stubIds: group.scenes.filter((r) => r.scene.is_stub).map((r) => r.scene.id),
  };
}

/** 要約変更時の書き直しコストを 1〜2 文の簡潔な表示テキストへ整形する。 */
export function formatSummaryImpact(impact: SummaryChangeImpact): {
  readonly headline: string;
  readonly caution: string | null;
  readonly upstreamNote: string | null;
} {
  if (impact.downstream_total === 0) {
    return {
      headline:
        impact.self_is_stub || impact.self_chars === 0
          ? "下流シーンなし（このシーンはスタブ）"
          : `下流シーンなし（このシーン本文 ${impact.self_chars.toLocaleString("ja-JP")}字）`,
      caution: null,
      upstreamNote:
        impact.upstream_unconfirmed_scenes.length > 0
          ? `上流に未確定シーンあり：${impact.upstream_unconfirmed_scenes.slice(0, 4).join("・")}`
          : null,
    };
  }
  const parts: string[] = [];
  if (impact.downstream_written_scenes > 0) {
    parts.push(
      `本文 ${impact.downstream_written_scenes}シーン（約 ${impact.downstream_written_chars.toLocaleString("ja-JP")}字）`,
    );
  }
  if (impact.downstream_stub_scenes > 0) {
    parts.push(`スタブ ${impact.downstream_stub_scenes}シーン`);
  }
  const headline = `書き直し波及見込み：下流 ${impact.downstream_total}シーン（${parts.join("／")}）`;
  const caution =
    impact.downstream_human_reviewed_scenes > 0
      ? `うち人確認済み本文を含むシーンが ${impact.downstream_human_reviewed_scenes}件あります（自動上書きはされません）。`
      : null;
  const upstreamNote =
    impact.upstream_unconfirmed_scenes.length > 0
      ? `上流に未確定（スタブ／AI未読）シーンあり：${impact.upstream_unconfirmed_scenes.slice(0, 4).join("・")}${impact.upstream_unconfirmed_scenes.length > 4 ? " ほか" : ""}`
      : null;
  return { headline, caution, upstreamNote };
}

/** 既読サマリーから上部の状態表示ラベルを作る。 */
export function unreadSummaryLabel(
  review: ReviewSummary | null,
): string | null {
  if (review === null || review.unread_ai_lines === 0) return null;
  return `未読AI ${review.unread_ai_scenes}シーン（${review.unread_ai_chars.toLocaleString("ja-JP")}字）`;
}
