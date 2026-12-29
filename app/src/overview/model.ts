// 俯瞰ダッシュボード（T5-13、D100）の純粋計算モデル：出番マトリクスのルート絞り込み・
// 伏線タイムラインの絞り込み・SVG 変数推移グラフ（周回リセット・同シーン複数変化・未設定ギャップ対応）の座標計算。

import type {
  AppearanceCell,
  AppearanceCharacter,
  AppearanceMatrix,
  ForeshadowItem,
  ForeshadowStatus,
  OverviewChapter,
  OverviewVariable,
  TrackVarChange,
  VariableTrack,
  VarValue,
} from "../core/types.ts";

/** 章の表示名（見出しが無ければファイル名）。 */
export function chapterDisplayName(chapter: OverviewChapter): string {
  if (chapter.title !== null && chapter.title.trim() !== "") {
    return chapter.title.trim();
  }
  const parts = chapter.file.split("/");
  const base = parts.at(-1) ?? chapter.file;
  return base.replace(/\.scn$/i, "");
}

/** 変数変化 1 件の一意キー（選択状態の再照合に使う）。 */
export function changeKeyOf(ch: TrackVarChange, occurrence = 0): string {
  return `${ch.scene_step}:${ch.scene_id}:${ch.var}:${ch.span[0]}:${ch.span[1]}:${occurrence}`;
}

export interface FilteredAppearanceRow {
  readonly character: AppearanceCharacter;
  readonly totalLines: number;
  readonly totalShows: number;
  readonly sceneCount: number;
  readonly byChapter: ReadonlyMap<string, AppearanceCell>;
}

export interface FilteredAppearanceMatrix {
  readonly rows: readonly FilteredAppearanceRow[];
  readonly chapterTotals: ReadonlyMap<string, number>;
  readonly totalLines: number;
  readonly maxCellLines: number;
}

/**
 * 出番マトリクスをルートと「出番 0 を隠す」設定で再集計する。
 * `routeFilter === null` は全ルート、`routeFilter === ""` はルート未設定のシーンのみ。
 */
export function filterAppearances(
  matrix: AppearanceMatrix,
  chapters: readonly OverviewChapter[],
  routeFilter: string | null,
  hideZero: boolean,
): FilteredAppearanceMatrix {
  const chapterTotals = new Map<string, number>(
    chapters.map((c) => [c.file, 0]),
  );
  let totalLines = 0;
  let maxCellLines = 0;
  const rows: FilteredAppearanceRow[] = [];

  for (const ch of matrix.characters) {
    const byChapter = new Map<string, AppearanceCell>();
    let rowLines = 0;
    let rowShows = 0;
    const seenScenes = new Set<string>();

    for (const cell of ch.cells) {
      const hits =
        routeFilter === null
          ? cell.scenes
          : cell.scenes.filter((s) => (s.route ?? "") === routeFilter);
      if (hits.length === 0) continue;
      let cellLines = 0;
      let cellShows = 0;
      for (const h of hits) {
        cellLines += h.lines;
        cellShows += h.shows;
        seenScenes.add(h.scene_id);
      }
      rowLines += cellLines;
      rowShows += cellShows;
      if (cellLines > maxCellLines) maxCellLines = cellLines;
      chapterTotals.set(
        cell.chapter,
        (chapterTotals.get(cell.chapter) ?? 0) + cellLines,
      );
      byChapter.set(cell.chapter, {
        chapter: cell.chapter,
        lines: cellLines,
        shows: cellShows,
        scenes: hits,
      });
    }

    totalLines += rowLines;
    if (hideZero && rowLines === 0 && rowShows === 0) continue;
    rows.push({
      character: ch,
      totalLines: rowLines,
      totalShows: rowShows,
      sceneCount: seenScenes.size,
      byChapter,
    });
  }

  return { rows, chapterTotals, totalLines, maxCellLines };
}

/** マトリクスのヒート濃淡（0〜4）。台詞ゼロで立ち絵のみなら 1。 */
export function heatLevel(
  lines: number,
  shows: number,
  maxLines: number,
): 0 | 1 | 2 | 3 | 4 {
  if (lines === 0 && shows === 0) return 0;
  if (lines === 0) return 1;
  if (maxLines <= 1) return 4;
  const ratio = lines / maxLines;
  if (ratio >= 0.75) return 4;
  if (ratio >= 0.45) return 3;
  if (ratio >= 0.18) return 2;
  return 1;
}

// ---- 伏線タイムライン ----

export type ForeshadowFilter = "all" | "attention" | "unpaid" | "resolved";

export const FORESHADOW_STATUS_LABEL: Readonly<
  Record<ForeshadowStatus, string>
> = {
  resolved: "回収済",
  unpaid: "未回収",
  no_setup: "仕込みなし",
  out_of_order: "順序逆転",
  broken_ref: "参照切れ",
  empty: "未配置",
};

/** 確認・対応が必要な伏線か。 */
export function needsForeshadowAttention(item: ForeshadowItem): boolean {
  return item.status !== "resolved" || item.bypassable;
}

export function filterForeshadows(
  items: readonly ForeshadowItem[],
  statusFilter: ForeshadowFilter,
  characterId: string | null,
): readonly ForeshadowItem[] {
  return items.filter((item) => {
    if (
      characterId !== null &&
      !item.related.some((r) => r.id === characterId)
    ) {
      return false;
    }
    switch (statusFilter) {
      case "all":
        return true;
      case "attention":
        return needsForeshadowAttention(item);
      case "unpaid":
        return item.status === "unpaid" || item.status === "empty";
      case "resolved":
        return item.status === "resolved" && !item.bypassable;
      default:
        return true;
    }
  });
}

/** シーン通し番号を 0〜100% の横位置へ変換する（端が切れないよう 4%〜96% に収める）。 */
export function timelinePercent(order: number, totalScenes: number): number {
  if (totalScenes <= 1) return 50;
  const clamped = Math.max(0, Math.min(totalScenes - 1, order));
  return 4 + (clamped / (totalScenes - 1)) * 92;
}

// ---- 変数推移 SVG グラフ ----

export interface ChartPoint {
  /** X 軸ステップ（0 = 開始初期値、1..N = 通過シーン index + 1。同シーン複数変化は小刻みオフセット）。 */
  readonly xStep: number;
  readonly value: number;
  readonly change: TrackVarChange | null;
  readonly changeKey: string | null;
  /** 周回リセットによる遷移か。 */
  readonly isReset: boolean;
}

export interface ChartSeries {
  readonly key: string;
  readonly colorSlot: number;
  /** 破線パターン（7件目以降の系列区別用）。 */
  readonly dashed: boolean;
  readonly points: readonly ChartPoint[];
  readonly initial: number | null;
  readonly finalValue: number | null;
  readonly range: readonly [number, number] | null;
}

export interface NumericChartData {
  readonly series: readonly ChartSeries[];
  readonly maxStep: number;
  readonly yMin: number;
  readonly yMax: number;
  readonly ticks: readonly number[];
}

/** 値の表示文字列。 */
export function formatVarValue(value: VarValue | null | undefined): string {
  if (value === null || value === undefined) return "（未設定）";
  if (typeof value === "boolean") return value ? "true" : "false";
  return String(value);
}

/** 数値変数（`int`）の一覧を抽出し、変化のある変数を優先して既定選択キー（最大6件）を返す。 */
export function defaultSelectedNumericVars(
  variables: readonly OverviewVariable[],
  track: VariableTrack | null,
): readonly string[] {
  const ints = variables.filter((v) => v.type === "int").map((v) => v.key);
  if (ints.length === 0) return [];
  if (track === null) return ints.slice(0, 6);
  const changed = new Set(track.changes.map((c) => c.var));
  const active = ints.filter((k) => changed.has(k));
  const chosen = active.length > 0 ? active : ints;
  return chosen.slice(0, 6);
}

/** 数値変数の安定した色スロット（1〜6）と破線フラグを全体定義順から決める。 */
export function seriesStyleFor(
  key: string,
  allNumericKeys: readonly string[],
): { readonly colorSlot: number; readonly dashed: boolean } {
  const idx = allNumericKeys.indexOf(key);
  const safe = idx >= 0 ? idx : 0;
  return {
    colorSlot: (safe % 6) + 1,
    dashed: safe >= 6,
  };
}

/**
 * 選択された数値変数のステップ推移系列と Y 軸範囲を計算する。
 * - 未宣言変数（`initial === null`）は最初の代入まで 0 を捏造せずギャップとして扱う。
 * - 周回境界（`replay_resets`）での非永続変数リセットを反映し、終端値を `final_values` と一致させる。
 * - 同一シーン内の複数変化は小刻みなサブステップに展開して個別にクリック可能にする。
 */
export function buildNumericChart(
  track: VariableTrack,
  variables: readonly OverviewVariable[],
  selectedKeys: readonly string[],
): NumericChartData {
  const varMeta = new Map(variables.map((v) => [v.key, v]));
  const allNumericKeys = variables
    .filter((v) => v.type === "int")
    .map((v) => v.key);
  const maxStep = Math.max(1, track.scenes.length);
  const series: ChartSeries[] = [];
  let yMin = Number.POSITIVE_INFINITY;
  let yMax = Number.NEGATIVE_INFINITY;

  // 各変化の安定キー（同一 span がループで複数回走っても区別する）。
  const changeKeys = new Map<TrackVarChange, string>();
  const seenKeyCounts = new Map<string, number>();
  for (const ch of track.changes) {
    const base = `${ch.scene_step}:${ch.scene_id}:${ch.var}:${ch.span[0]}:${ch.span[1]}`;
    const count = seenKeyCounts.get(base) ?? 0;
    seenKeyCounts.set(base, count + 1);
    changeKeys.set(ch, changeKeyOf(ch, count));
  }

  for (const key of selectedKeys) {
    const meta = varMeta.get(key);
    const initialRaw = meta?.initial;
    const initial = typeof initialRaw === "number" ? initialRaw : null;
    const { colorSlot, dashed } = seriesStyleFor(key, allNumericKeys);

    // ステップごとのイベント（周回リセット＋同シーン内の変化列）を時系列に並べる。
    const changesByStep = new Map<number, TrackVarChange[]>();
    for (const ch of track.changes) {
      if (ch.var !== key || typeof ch.after !== "number") continue;
      const list = changesByStep.get(ch.scene_step);
      if (list === undefined) changesByStep.set(ch.scene_step, [ch]);
      else list.push(ch);
    }
    const resetByStep = new Map<number, number | null>();
    for (const rr of track.replay_resets ?? []) {
      const val = rr.values[key];
      resetByStep.set(rr.scene_step, typeof val === "number" ? val : null);
    }

    const points: ChartPoint[] = [];
    let current: number | null = initial;
    if (initial !== null) {
      points.push({
        xStep: 0,
        value: initial,
        change: null,
        changeKey: null,
        isReset: false,
      });
    }

    const activeSteps = new Set<number>([
      ...changesByStep.keys(),
      ...resetByStep.keys(),
    ]);
    const sortedSteps = [...activeSteps].sort((a, b) => a - b);

    for (const sceneStep of sortedSteps) {
      // 周回開始（sceneStep のシーンに入る直前）のリセットを先に反映する。
      if (resetByStep.has(sceneStep)) {
        const resetVal = resetByStep.get(sceneStep) ?? null;
        if (resetVal !== null && resetVal !== current) {
          points.push({
            xStep: Math.min(maxStep, sceneStep + 0.05),
            value: resetVal,
            change: null,
            changeKey: null,
            isReset: true,
          });
        }
        current = resetVal;
      }

      const list = changesByStep.get(sceneStep) ?? [];
      if (list.length === 1) {
        const ch = list[0];
        if (ch !== undefined && typeof ch.after === "number") {
          const xStep = Math.min(maxStep, sceneStep + 1);
          points.push({
            xStep,
            value: ch.after,
            change: ch,
            changeKey: changeKeys.get(ch) ?? null,
            isReset: false,
          });
          current = ch.after;
        }
      } else if (list.length > 1) {
        // 同一シーン内の複数変化を (sceneStep + 0.25 .. sceneStep + 1.0) に均等展開する。
        list.forEach((ch, idx) => {
          if (typeof ch.after !== "number") return;
          const frac = 0.25 + ((idx + 1) / list.length) * 0.75;
          const xStep = Math.min(maxStep, sceneStep + frac);
          points.push({
            xStep,
            value: ch.after,
            change: ch,
            changeKey: changeKeys.get(ch) ?? null,
            isReset: false,
          });
          current = ch.after;
        });
      }
    }

    // `final_values` との整合（打ち切りや最終周回リセット後も終端値を正確に保つ）。
    const rawFinal = track.final_values[key];
    const finalValue = typeof rawFinal === "number" ? rawFinal : current;
    const lastPoint = points.at(-1);
    if (
      finalValue !== null &&
      (lastPoint === undefined ||
        lastPoint.xStep < maxStep ||
        lastPoint.value !== finalValue)
    ) {
      points.push({
        xStep: maxStep,
        value: finalValue,
        change: null,
        changeKey: null,
        isReset: false,
      });
    }

    for (const pt of points) {
      if (pt.value < yMin) yMin = pt.value;
      if (pt.value > yMax) yMax = pt.value;
    }
    if (meta?.range != null && points.length > 0) {
      const [lo, hi] = meta.range;
      if (hi - lo <= 100) {
        yMin = Math.min(yMin, lo);
        yMax = Math.max(yMax, hi);
      }
    }

    series.push({
      key,
      colorSlot,
      dashed,
      points,
      initial,
      finalValue,
      range: meta?.range ?? null,
    });
  }

  if (!Number.isFinite(yMin) || !Number.isFinite(yMax)) {
    yMin = 0;
    yMax = 5;
  } else if (yMin === yMax) {
    yMin -= 1;
    yMax += 1;
  }

  const ticks = computeAxisTicks(yMin, yMax, 5);
  return { series, maxStep, yMin, yMax, ticks };
}

function computeAxisTicks(min: number, max: number, count: number): number[] {
  const span = max - min;
  if (span <= 0) return [min];
  const rawStep = span / Math.max(1, count - 1);
  const step = rawStep <= 1 ? 1 : Math.ceil(rawStep);
  const out: number[] = [];
  for (let v = Math.floor(min); v <= Math.ceil(max); v += step) {
    out.push(v);
    if (out.length >= 12) break;
  }
  if (out.at(-1) !== Math.ceil(max)) {
    out.push(Math.ceil(max));
  }
  return out;
}

/** ステップ折れ線（横に進んで変化点で縦に動く）の SVG path `d` 文字列を作る。 */
export function buildStepPath(
  points: readonly ChartPoint[],
  xOf: (step: number) => number,
  yOf: (value: number) => number,
): string {
  if (points.length === 0) return "";
  const first = points[0];
  if (first === undefined) return "";
  const cmds: string[] = [
    `M ${xOf(first.xStep).toFixed(1)} ${yOf(first.value).toFixed(1)}`,
  ];
  for (let i = 1; i < points.length; i += 1) {
    const prev = points[i - 1];
    const curr = points[i];
    if (prev === undefined || curr === undefined) continue;
    const x = xOf(curr.xStep);
    const prevY = yOf(prev.value);
    const y = yOf(curr.value);
    if (curr.xStep !== prev.xStep) {
      cmds.push(`L ${x.toFixed(1)} ${prevY.toFixed(1)}`);
    }
    if (y !== prevY) {
      cmds.push(`L ${x.toFixed(1)} ${y.toFixed(1)}`);
    }
  }
  return cmds.join(" ");
}
