// 骨格の幅のルール（docs/ui/decisions-v1.md の U01・U06、T4-17）：狭いウィンドウの境と、右パネルを出すかどうか。
// 右パネルの開け閉めは画面ごとに覚える（D086）。狭いウィンドウ（1280 より狭い）では閉じて始め、開くと作業領域の上に重ねる。
// 重ねた欄は覚えず、Esc・外を押す・もう一度ボタン・画面の移動で閉じる。

import type { Screen } from "./LeftBar.tsx";

/** これより狭いウィンドウでは、右パネルを閉じて始め、一覧を 220 にする（U06）。 */
export const NARROW_WIDTH = 1280;

export function isNarrow(width: number): boolean {
  return width < NARROW_WIDTH;
}

/** 右パネルのある画面（環境設定と 2 カラムワークベンチの AI 実行は右パネルを持たない。U19・D097）。 */
export const CONTEXT_SCREENS: ReadonlySet<Screen> = new Set<Screen>([
  "check",
  "export",
  "text",
  "flow",
  "bible",
  "assets",
  "variables",
  "concept",
  "preview",
]);

/** AI フォーカス（左一覧を隠して対象 40% : AI パネル 60%）を使える画面（T5-03、D097）。 */
export const AI_FOCUS_SCREENS: ReadonlySet<Screen> = new Set<Screen>([
  "concept",
  "flow",
  "bible",
  "text",
]);

/** 左の一覧列（.list-column）を持つ画面。幅上限とプリセットの計算に使う。 */
export const LIST_SCREENS: ReadonlySet<Screen> = new Set<Screen>([
  "text",
  "bible",
  "variables",
  "ai",
  "preferences",
]);

/** 右パネルの標準幅・最小幅・最大比率・中央の最小確保幅（T5-03）。 */
export const DEFAULT_CONTEXT_WIDTH = 300;
export const MIN_CONTEXT_WIDTH = 300;
export const MAX_CONTEXT_RATIO = 0.65;
export const MIN_CENTER_WIDTH = 340;
/** 企画画面（通常時）はアイデアメモ＋企画書の 2 列があるため中央最小幅を広めに保つ。 */
export const MIN_CONCEPT_CENTER_WIDTH = 520;
export const RAIL_WIDTH = 64;
export const LIST_WIDTH_WIDE = 248;
export const LIST_WIDTH_NARROW = 220;
export const RESIZE_STEP_PX = 24;

/** 右パネルの幅プリセット（標準 / 半々 / ワイド）。 */
export type PanelPreset = "standard" | "half" | "wide";

export type PanelWidths = Readonly<Partial<Record<Screen, number>>>;

export interface PanelState {
  /** 広いウィンドウで、右パネルを閉じている画面（覚える）。 */
  readonly closed: ReadonlySet<Screen>;
  /** 狭いウィンドウで、右パネルを重ねて開いているか（覚えない）。 */
  readonly drawer: boolean;
  /** AI フォーカスモード（対象 40% : AI パネル 60%、左一覧を隠す。覚えない。D097）。 */
  readonly aiFocus?: boolean;
}

/** 右パネルの出し方：並べる・重ねる・出さない。 */
export type PanelMode = "docked" | "drawer" | "hidden";

export function isAiFocusActive(screen: Screen, state: PanelState): boolean {
  return state.aiFocus === true && AI_FOCUS_SCREENS.has(screen);
}

export function panelMode(
  screen: Screen,
  narrow: boolean,
  state: PanelState,
): PanelMode {
  if (!CONTEXT_SCREENS.has(screen)) return "hidden";
  if (isAiFocusActive(screen, state)) return "docked";
  if (narrow) return state.drawer ? "drawer" : "hidden";
  return state.closed.has(screen) ? "hidden" : "docked";
}

/** 右パネルの開け閉め（タイトルバーのボタンと ⌥⌘B）。右パネルの無い画面では何もしない。 */
export function togglePanel(
  state: PanelState,
  screen: Screen,
  narrow: boolean,
): PanelState {
  if (!CONTEXT_SCREENS.has(screen)) return state;
  // AI フォーカス中に右パネルを閉じる操作をしたら、AI フォーカスも同時に解除して閉じる。
  if (isAiFocusActive(screen, state)) {
    if (narrow) return { ...state, drawer: false, aiFocus: false };
    const closed = new Set(state.closed);
    closed.add(screen);
    return { closed, drawer: false, aiFocus: false };
  }
  if (narrow) return { ...state, drawer: !state.drawer };
  const closed = new Set(state.closed);
  if (closed.has(screen)) closed.delete(screen);
  else closed.add(screen);
  return { ...state, closed };
}

/** AI フォーカスの切り替え（⌥⌘A またはパネル上のボタン。対象画面以外は無視）。 */
export function toggleAiFocus(state: PanelState, screen: Screen): PanelState {
  if (!AI_FOCUS_SCREENS.has(screen)) return state;
  if (state.aiFocus === true) return { ...state, aiFocus: false };
  return { ...state, drawer: false, aiFocus: true };
}

/** AI フォーカスを終える（Esc・画面切替・集中モード開始）。 */
export function exitAiFocus(state: PanelState): PanelState {
  return state.aiFocus === true ? { ...state, aiFocus: false } : state;
}

/** 右パネルを出す（出力の画面でカードを選んだとき。設定と書き出すボタンが右パネルにあるため。T4-19）。 */
export function showPanel(
  state: PanelState,
  screen: Screen,
  narrow: boolean,
): PanelState {
  if (!CONTEXT_SCREENS.has(screen)) return state;
  if (isAiFocusActive(screen, state)) return state;
  if (narrow) return state.drawer ? state : { ...state, drawer: true };
  if (!state.closed.has(screen)) return state;
  const closed = new Set(state.closed);
  closed.delete(screen);
  return { ...state, closed };
}

/** 重ねた欄を閉じる（Esc・外を押す・画面の移動）。 */
export function closeDrawer(state: PanelState): PanelState {
  return state.drawer ? { ...state, drawer: false } : state;
}

/**
 * ウィンドウの幅が変わった。狭くなったら重ねた欄は閉じて始め、1280 以上に広げたら今の画面の右パネルを必ず出す
 * （decisions-v1.md の「決めた」の2）。AI フォーカス中はそのまま 2 ペインを維持する。
 */
export function resized(
  state: PanelState,
  screen: Screen,
  wasNarrow: boolean,
  narrow: boolean,
): PanelState {
  if (wasNarrow === narrow) return state;
  if (isAiFocusActive(screen, state)) return state;
  if (narrow) return closeDrawer(state);
  if (!state.closed.has(screen)) return state;
  const closed = new Set(state.closed);
  closed.delete(screen);
  return { ...state, closed, drawer: false };
}

/** 作業領域（中央＋右パネル）に使える幅をウィンドウ幅から見積もる。 */
export function workspaceWidthFor(
  windowWidth: number,
  screen: Screen,
  aiFocus: boolean,
  hasListOverride?: boolean,
): number {
  const narrow = isNarrow(windowWidth);
  const hasList = hasListOverride ?? LIST_SCREENS.has(screen);
  const list =
    aiFocus || !hasList ? 0 : narrow ? LIST_WIDTH_NARROW : LIST_WIDTH_WIDE;
  return Math.max(0, windowWidth - RAIL_WIDTH - list);
}

/** 右パネルの最大幅（ウィンドウ幅の 65% と、中央の最小幅を残した値のうち小さい方）。 */
export function maxContextWidth(
  windowWidth: number,
  screen: Screen,
  aiFocus: boolean,
  hasListOverride?: boolean,
): number {
  const usable = workspaceWidthFor(
    windowWidth,
    screen,
    aiFocus,
    hasListOverride,
  );
  const byRatio = Math.floor(windowWidth * MAX_CONTEXT_RATIO);
  const minCenter = aiFocus
    ? Math.min(MIN_CENTER_WIDTH, Math.floor(usable * 0.35))
    : screen === "concept"
      ? MIN_CONCEPT_CENTER_WIDTH
      : MIN_CENTER_WIDTH;
  const byCenter = usable - minCenter;
  return Math.max(MIN_CONTEXT_WIDTH, Math.min(byRatio, byCenter));
}

/** 右パネルの幅を有効な範囲（300px〜上限）へ丸めて収める。 */
export function clampContextWidth(
  width: number,
  windowWidth: number,
  screen: Screen,
  aiFocus: boolean,
  hasListOverride?: boolean,
): number {
  const max = maxContextWidth(windowWidth, screen, aiFocus, hasListOverride);
  const rounded = Number.isFinite(width)
    ? Math.round(width)
    : DEFAULT_CONTEXT_WIDTH;
  return Math.max(MIN_CONTEXT_WIDTH, Math.min(max, rounded));
}

/** AI フォーカス突入時の既定幅（作業領域の 60% ＝ 対象 40% : AI パネル 60%）。 */
export function aiFocusDefaultWidth(
  windowWidth: number,
  screen: Screen,
): number {
  const usable = workspaceWidthFor(windowWidth, screen, true);
  return clampContextWidth(Math.round(usable * 0.6), windowWidth, screen, true);
}

/** 幅プリセット（標準 / 半々 / ワイド）の目標幅。 */
export function presetWidth(
  preset: PanelPreset,
  windowWidth: number,
  screen: Screen,
  aiFocus: boolean,
  hasListOverride?: boolean,
): number {
  const usable = workspaceWidthFor(
    windowWidth,
    screen,
    aiFocus,
    hasListOverride,
  );
  const raw =
    preset === "standard"
      ? DEFAULT_CONTEXT_WIDTH
      : preset === "half"
        ? Math.round(usable * 0.5)
        : Math.round(usable * 0.62);
  return clampContextWidth(raw, windowWidth, screen, aiFocus, hasListOverride);
}

/** 今の幅がいずれかのプリセットに近ければその名前を返す（ボタンの強調表示用）。 */
export function activePreset(
  width: number,
  windowWidth: number,
  screen: Screen,
  aiFocus: boolean,
  hasListOverride?: boolean,
): PanelPreset | null {
  const order: readonly PanelPreset[] = ["standard", "half", "wide"];
  let best: { readonly preset: PanelPreset; readonly diff: number } | null =
    null;
  for (const p of order) {
    const target = presetWidth(
      p,
      windowWidth,
      screen,
      aiFocus,
      hasListOverride,
    );
    const diff = Math.abs(width - target);
    const tol = p === "standard" ? 12 : 16;
    if (diff <= tol && (best === null || diff < best.diff)) {
      best = { preset: p, diff };
    }
  }
  return best?.preset ?? null;
}

const PANELS_KEY = "scn-studio.panels";
const PANEL_WIDTHS_KEY = "scn-studio.panel-widths";

/** 覚えた「閉じている画面」を読む（読めなければ、どれも開いている）。 */
export function parseClosedPanels(raw: string | null): Set<Screen> {
  if (raw === null) return new Set();
  try {
    const value: unknown = JSON.parse(raw);
    if (!Array.isArray(value)) return new Set();
    return new Set(
      value.filter(
        (s): s is Screen =>
          typeof s === "string" && CONTEXT_SCREENS.has(s as Screen),
      ),
    );
  } catch {
    return new Set();
  }
}

export function loadClosedPanels(): Set<Screen> {
  try {
    return parseClosedPanels(localStorage.getItem(PANELS_KEY));
  } catch {
    return new Set();
  }
}

export function saveClosedPanels(closed: ReadonlySet<Screen>): void {
  try {
    localStorage.setItem(PANELS_KEY, JSON.stringify([...closed].sort()));
  } catch {
    // 覚えられなくても、今の開け閉めは効く。
  }
}

/** 画面ごとに覚えた右パネル幅を読む（壊れていれば空）。 */
export function parsePanelWidths(raw: string | null): PanelWidths {
  if (raw === null) return {};
  try {
    const value: unknown = JSON.parse(raw);
    if (typeof value !== "object" || value === null || Array.isArray(value)) {
      return {};
    }
    const out: Partial<Record<Screen, number>> = {};
    for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
      if (!CONTEXT_SCREENS.has(k as Screen)) continue;
      if (typeof v !== "number" || !Number.isFinite(v)) continue;
      const n = Math.round(v);
      if (n >= MIN_CONTEXT_WIDTH && n <= 3200) {
        out[k as Screen] = n;
      }
    }
    return out;
  } catch {
    return {};
  }
}

export function loadPanelWidths(): PanelWidths {
  try {
    return parsePanelWidths(localStorage.getItem(PANEL_WIDTHS_KEY));
  } catch {
    return {};
  }
}

export function savePanelWidths(widths: PanelWidths): void {
  try {
    const entries = Object.entries(widths)
      .filter(([, v]) => typeof v === "number" && Number.isFinite(v))
      .sort(([a], [b]) => a.localeCompare(b));
    localStorage.setItem(
      PANEL_WIDTHS_KEY,
      JSON.stringify(Object.fromEntries(entries)),
    );
  } catch {
    // 覚えられなくても、今の幅変更は効く。
  }
}
