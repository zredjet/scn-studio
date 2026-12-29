// 表示の好み（集中モード、タイプライタースクロール、ゴシック体。T2-8。画面の倍率。T4-30。テーマ。T5-08、D099）。
// この端末の WebView の localStorage に覚える（読めなくても表示は動く）。メインウィンドウとプレビューの別ウィンドウは、
// 開いたときに読み、storage イベントでテーマ変更を同期する。

export type ThemeChoice = "light" | "sepia" | "dark" | "system";
export type ResolvedTheme = "light" | "sepia" | "dark";

export interface ViewPrefs {
  readonly focus: boolean;
  readonly typewriter: boolean;
  readonly gothic: boolean;
  /** 画面の倍率（百分率。`ZOOM_CHOICES` のどれか）。 */
  readonly zoom: number;
  /** 画面のテーマ（ライト／セピア／ダーク／OS に合わせる。T5-08、D099）。 */
  readonly theme: ThemeChoice;
}

/** 選べる画面の倍率（百分率）。 */
export const ZOOM_CHOICES: readonly number[] = [70, 80, 90, 100, 110, 120, 130];

export const DEFAULT_ZOOM = 100;

export const THEME_CHOICES: readonly ThemeChoice[] = [
  "light",
  "sepia",
  "dark",
  "system",
];

export const DEFAULT_THEME: ThemeChoice = "light";

export const THEME_LABEL: Readonly<Record<ThemeChoice, string>> = {
  light: "ライト（既定）",
  sepia: "セピア（紙色）",
  dark: "ダーク",
  system: "OS に合わせる",
};

export const VIEW_PREFS_KEY = "scn-studio.view";

/** 覚えた倍率を読む（数でなければ既定。範囲の外は端に、間の値はいちばん近い選択肢に）。 */
export function zoomOf(raw: unknown): number {
  if (typeof raw !== "number" || !Number.isFinite(raw)) return DEFAULT_ZOOM;
  let best = DEFAULT_ZOOM;
  for (const z of ZOOM_CHOICES) {
    if (Math.abs(z - raw) < Math.abs(best - raw)) best = z;
  }
  return best;
}

/** 覚えたテーマを読む（知らない値なら既定のライト）。 */
export function themeOf(raw: unknown): ThemeChoice {
  return typeof raw === "string" &&
    (THEME_CHOICES as readonly string[]).includes(raw)
    ? (raw as ThemeChoice)
    : DEFAULT_THEME;
}

/** `system` を OS の外観（`prefersDark`）に応じて実テーマへ解決する。 */
export function resolveTheme(
  theme: ThemeChoice,
  prefersDark: boolean,
): ResolvedTheme {
  if (theme === "system") return prefersDark ? "dark" : "light";
  return theme;
}

/** 現在のドキュメントへテーマ属性（`data-theme`）を適用する。 */
export function applyTheme(theme: ThemeChoice): ResolvedTheme {
  const prefersDark =
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-color-scheme: dark)").matches;
  const resolved = resolveTheme(theme, prefersDark);
  if (typeof document !== "undefined") {
    if (resolved === "light") {
      delete document.documentElement.dataset.theme;
    } else {
      document.documentElement.dataset.theme = resolved;
    }
  }
  return resolved;
}

/** テーマを適用し、`system` 選択時は OS の外観切替へ自動追従する購読を返す。 */
export function observeTheme(theme: ThemeChoice): () => void {
  applyTheme(theme);
  if (
    theme !== "system" ||
    typeof window === "undefined" ||
    typeof window.matchMedia !== "function"
  ) {
    return () => {};
  }
  const mq = window.matchMedia("(prefers-color-scheme: dark)");
  const onChange = () => {
    applyTheme("system");
  };
  mq.addEventListener("change", onChange);
  return () => mq.removeEventListener("change", onChange);
}

/** 覚えた文字（JSON）を読む。壊れていれば既定。 */
export function parseViewPrefs(raw: string | null): ViewPrefs {
  const none: ViewPrefs = {
    focus: false,
    typewriter: false,
    gothic: false,
    zoom: DEFAULT_ZOOM,
    theme: DEFAULT_THEME,
  };
  if (raw === null) return none;
  try {
    const v: unknown = JSON.parse(raw);
    if (typeof v !== "object" || v === null) return none;
    const p = v as Partial<Record<keyof ViewPrefs, unknown>>;
    return {
      focus: p.focus === true,
      typewriter: p.typewriter === true,
      gothic: p.gothic === true,
      zoom: zoomOf(p.zoom),
      theme: themeOf(p.theme),
    };
  } catch {
    return none;
  }
}

export function loadViewPrefs(): ViewPrefs {
  try {
    return parseViewPrefs(localStorage.getItem(VIEW_PREFS_KEY));
  } catch {
    return parseViewPrefs(null);
  }
}

export function saveViewPrefs(prefs: ViewPrefs): void {
  try {
    localStorage.setItem(VIEW_PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // 覚えられなくても、今の表示には使える。
  }
}
