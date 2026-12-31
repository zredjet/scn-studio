// ウィンドウ幅の監視と右パネルの開閉・ドロワー・幅リサイズ・AI フォーカス管理（T4-17・U06・T5-03・D097）。

import {
  type RefObject,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { Screen } from "../shell/LeftBar.tsx";
import {
  AI_FOCUS_SCREENS,
  activePreset,
  aiFocusDefaultWidth,
  CONTEXT_SCREENS,
  clampContextWidth,
  closeDrawer,
  DEFAULT_CONTEXT_WIDTH,
  exitAiFocus,
  isAiFocusActive,
  isNarrow,
  loadClosedPanels,
  loadPanelWidths,
  MIN_CONTEXT_WIDTH,
  maxContextWidth,
  type PanelMode,
  type PanelPreset,
  type PanelState,
  type PanelWidths,
  panelMode,
  presetWidth,
  resized,
  saveClosedPanels,
  savePanelWidths,
  showPanel,
  toggleAiFocus,
  togglePanel,
} from "../shell/layout.ts";
import type { PanelLayoutContextValue } from "../shell/PanelLayoutContext.tsx";

const OVERLAY_SELECTOR =
  '[role="dialog"], [role="alertdialog"], [role="menu"], [role="search"], .cm-tooltip-autocomplete';

/**
 * 現在表示中のオーバーレイ（モーダル・メニュー・検索バー・補完ウィンドウ）が開いているか。
 * KeepAlive で隠れている非アクティブ画面内の要素（`[hidden]` 配下）は除外する。
 */
export function hasVisibleOverlay(overlayOpen: boolean): boolean {
  if (overlayOpen) return true;
  if (typeof document === "undefined") return false;
  for (const el of document.querySelectorAll(OVERLAY_SELECTOR)) {
    if (el.closest("[hidden]") === null) return true;
  }
  return false;
}

export interface UsePanelLayoutOptions {
  readonly screen: Screen;
  readonly hasProject: boolean;
  readonly focusMode: boolean;
  /** モーダルやパレット等が開いている間は、Esc や ⌥⌘A で背面レイアウトを変えない。 */
  readonly overlayOpenRef: RefObject<boolean>;
  /** 現在のサブビューが AI パネルを持つか（俯瞰・相関図では false。T5-13/T5-14）。 */
  readonly canAiFocusView?: boolean;
  /** 現在のサブビューが左一覧を持つかの上書き（相関図では false。T5-14）。 */
  readonly hasLeftListView?: boolean;
  /** AI ワークスペースを別ウィンドウで開く（T5-17）。 */
  readonly onOpenAiWindow?: () => void;
  readonly aiWindowOpen?: boolean;
}

export function usePanelLayout({
  screen,
  hasProject,
  focusMode,
  overlayOpenRef,
  canAiFocusView = true,
  hasLeftListView,
  onOpenAiWindow,
  aiWindowOpen = false,
}: UsePanelLayoutOptions) {
  /** 右パネルの開け閉め（画面ごとに覚える）・狭いウィンドウのドロワー・AI フォーカス。 */
  const [panels, setPanels] = useState<PanelState>(() => ({
    closed: loadClosedPanels(),
    drawer: false,
    aiFocus: false,
  }));
  /** 画面ごとに覚える右パネル幅（通常モード用）。 */
  const [widths, setWidths] = useState<PanelWidths>(() => loadPanelWidths());
  /** AI フォーカス中の一時的なカスタム幅（通常幅を上書きしない）。 */
  const [aiFocusWidth, setAiFocusWidth] = useState<number | null>(null);
  /** ドラッグ中の仮幅（終了時に保存する）。 */
  const [dragWidth, setDragWidth] = useState<number | null>(null);
  const [resizing, setResizing] = useState(false);
  /** ドラッグ開始時の AI フォーカス状態（ドラッグ中にモードが変わったら破棄する）。 */
  const dragModeRef = useRef<boolean | null>(null);

  /** ウィンドウ幅と狭いウィンドウ判定（1280px 境）。 */
  const [windowWidth, setWindowWidth] = useState(() =>
    typeof window === "undefined" ? 1440 : window.innerWidth,
  );
  const narrow = isNarrow(windowWidth);

  const focusText = screen === "text" && focusMode;
  const aiFocus =
    !focusText && canAiFocusView && isAiFocusActive(screen, panels);
  const canAiFocus =
    hasProject && !focusText && canAiFocusView && AI_FOCUS_SCREENS.has(screen);

  const latestRef = useRef({
    screen,
    narrow,
    windowWidth,
    aiFocus,
    canAiFocus,
    hasLeftListView,
  });
  latestRef.current = {
    screen,
    narrow,
    windowWidth,
    aiFocus,
    canAiFocus,
    hasLeftListView,
  };

  const cancelResize = useCallback(() => {
    dragModeRef.current = null;
    setDragWidth(null);
    setResizing(false);
  }, []);

  // ウィンドウ幅の変化を追従し、1280px 境をまたいだときの開閉規則も反映する。
  useEffect(() => {
    const onResize = () => {
      const nextWidth = window.innerWidth;
      const nextNarrow = isNarrow(nextWidth);
      const wasNarrow = latestRef.current.narrow;
      setWindowWidth(nextWidth);
      if (nextNarrow !== wasNarrow) {
        latestRef.current.narrow = nextNarrow;
        cancelResize();
        setPanels((p) =>
          resized(p, latestRef.current.screen, wasNarrow, nextNarrow),
        );
      }
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [cancelResize]);

  // 右パネルの開け閉めを覚える（広いウィンドウで閉じた画面だけ）。
  const closedPanels = panels.closed;
  useEffect(() => saveClosedPanels(closedPanels), [closedPanels]);

  // 画面ごとの右パネル幅を覚える。
  useEffect(() => savePanelWidths(widths), [widths]);

  // 画面を移ったらドロワー・AI フォーカス・一時幅・ドラッグ状態をリセットする。
  useEffect(() => {
    void screen;
    setPanels((p) => exitAiFocus(closeDrawer(p)));
    setAiFocusWidth(null);
    cancelResize();
  }, [screen, cancelResize]);

  // 集中モード（本文）や AI パネルの無いサブビュー（俯瞰・相関図）に入ったら AI フォーカスを解除する。
  useEffect(() => {
    if (!focusText && canAiFocusView) return;
    setPanels((p) => exitAiFocus(p));
    setAiFocusWidth(null);
    cancelResize();
  }, [focusText, canAiFocusView, cancelResize]);

  // 重ねた右パネルは、Esc と外を押したときに閉じる（右パネルの開け閉めのボタンは自分で閉じる）。
  const drawerOpen = panels.drawer && !aiFocus;
  useEffect(() => {
    if (!drawerOpen) return;
    const onDown = (event: MouseEvent) => {
      if (!(event.target instanceof Element)) return;
      if (event.target.closest(".ctx-column, .tb-panel-toggle") !== null)
        return;
      setPanels(closeDrawer);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (event.isComposing || event.keyCode === 229) return;
      if (hasVisibleOverlay(overlayOpenRef.current)) return;
      setPanels(closeDrawer);
    };
    // フローの図などが押した通知を止めるので、捕捉の段階で受ける。
    document.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [drawerOpen, overlayOpenRef]);

  // AI フォーカスは Esc で終了する（変換中・他モーダル／メニュー／検索バー／補完ウィンドウを優先）。
  useEffect(() => {
    if (!aiFocus) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (event.isComposing || event.keyCode === 229) return;
      if (hasVisibleOverlay(overlayOpenRef.current)) return;
      event.preventDefault();
      cancelResize();
      setPanels(exitAiFocus);
      setAiFocusWidth(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [aiFocus, overlayOpenRef, cancelResize]);

  const panel: PanelMode = focusText
    ? "hidden"
    : panelMode(screen, narrow, panels);
  const panelAvailable =
    hasProject && CONTEXT_SCREENS.has(screen) && !focusText;

  const maxWidth = maxContextWidth(
    windowWidth,
    screen,
    aiFocus,
    hasLeftListView,
  );
  const rawWidth =
    dragWidth ??
    (aiFocus
      ? (aiFocusWidth ?? aiFocusDefaultWidth(windowWidth, screen))
      : (widths[screen] ?? DEFAULT_CONTEXT_WIDTH));
  const contextWidth = clampContextWidth(
    rawWidth,
    windowWidth,
    screen,
    aiFocus,
    hasLeftListView,
  );
  const preset = activePreset(
    contextWidth,
    windowWidth,
    screen,
    aiFocus,
    hasLeftListView,
  );

  const commitWidth = useCallback((nextWidth: number) => {
    const {
      screen: cur,
      windowWidth: ww,
      aiFocus: focus,
      hasLeftListView: hasList,
    } = latestRef.current;
    const startedMode = dragModeRef.current;
    dragModeRef.current = null;
    setDragWidth(null);
    setResizing(false);
    // ドラッグ中に AI フォーカス状態が切り替わっていたら通常幅へ誤保存せず破棄する。
    if (startedMode !== null && startedMode !== focus) return;
    const clamped = clampContextWidth(nextWidth, ww, cur, focus, hasList);
    if (focus) {
      setAiFocusWidth(clamped);
    } else {
      setWidths((prev) =>
        prev[cur] === clamped ? prev : { ...prev, [cur]: clamped },
      );
    }
  }, []);

  const onResizeStart = useCallback(() => {
    dragModeRef.current = latestRef.current.aiFocus;
    setResizing(true);
  }, []);

  const onResizeMove = useCallback((nextWidth: number) => {
    const {
      screen: cur,
      windowWidth: ww,
      aiFocus: focus,
      hasLeftListView: hasList,
    } = latestRef.current;
    if (dragModeRef.current !== null && dragModeRef.current !== focus) return;
    setDragWidth(clampContextWidth(nextWidth, ww, cur, focus, hasList));
  }, []);

  const onPreset = useCallback(
    (p: PanelPreset) => {
      const {
        screen: cur,
        windowWidth: ww,
        aiFocus: focus,
        hasLeftListView: hasList,
      } = latestRef.current;
      dragModeRef.current = null;
      commitWidth(presetWidth(p, ww, cur, focus, hasList));
    },
    [commitWidth],
  );

  const onResetWidth = useCallback(() => {
    const { screen: cur, windowWidth: ww, aiFocus: focus } = latestRef.current;
    cancelResize();
    if (focus) {
      setAiFocusWidth(null);
    } else {
      commitWidth(presetWidth("standard", ww, cur, false));
    }
  }, [cancelResize, commitWidth]);

  const toggleCurrentPanel = useCallback(() => {
    cancelResize();
    setPanels((p) =>
      togglePanel(p, latestRef.current.screen, latestRef.current.narrow),
    );
    setAiFocusWidth(null);
  }, [cancelResize]);

  const toggleCurrentAiFocus = useCallback(() => {
    if (!latestRef.current.canAiFocus) return;
    cancelResize();
    setPanels((p) => toggleAiFocus(p, latestRef.current.screen));
    setAiFocusWidth(null);
  }, [cancelResize]);

  const showScreenPanel = useCallback((target: Screen) => {
    setPanels((p) => showPanel(p, target, latestRef.current.narrow));
  }, []);

  const contextValue = useMemo<PanelLayoutContextValue>(
    () => ({
      width: contextWidth,
      minWidth: MIN_CONTEXT_WIDTH,
      maxWidth,
      preset,
      aiFocus,
      canAiFocus,
      isDrawer: panel === "drawer",
      resizing,
      onResizeStart,
      onResizeMove,
      onResizeEnd: commitWidth,
      onResizeCancel: cancelResize,
      onPreset,
      onResetWidth,
      onToggleAiFocus: toggleCurrentAiFocus,
      onOpenAiWindow,
      aiWindowOpen,
    }),
    [
      contextWidth,
      maxWidth,
      preset,
      aiFocus,
      canAiFocus,
      panel,
      resizing,
      onResizeStart,
      onResizeMove,
      commitWidth,
      cancelResize,
      onPreset,
      onResetWidth,
      toggleCurrentAiFocus,
      onOpenAiWindow,
      aiWindowOpen,
    ],
  );

  return {
    panels,
    setPanels,
    narrow,
    panel,
    panelAvailable,
    aiFocus,
    canAiFocus,
    contextWidth,
    resizing,
    contextValue,
    toggleCurrentPanel,
    toggleCurrentAiFocus,
    showScreenPanel,
  };
}
