// 右パネルの幅リサイズハンドル・幅プリセット・AI フォーカス操作の共通コンテキスト（T5-03、D097）。

import {
  createContext,
  type KeyboardEvent,
  type PointerEvent,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import { isComposingKey } from "../bible/fields.ts";
import { Icon } from "./icons.tsx";
import { type PanelPreset, RESIZE_STEP_PX } from "./layout.ts";
import { IS_MAC, keyLabel } from "./palette.ts";
import { useOutsideClose, useOverlay } from "./useOverlay.ts";

export interface PanelLayoutContextValue {
  readonly width: number;
  readonly minWidth: number;
  readonly maxWidth: number;
  readonly preset: PanelPreset | null;
  readonly aiFocus: boolean;
  readonly canAiFocus: boolean;
  readonly isDrawer: boolean;
  readonly resizing: boolean;
  readonly onResizeStart: () => void;
  readonly onResizeMove: (nextWidth: number) => void;
  readonly onResizeEnd: (finalWidth: number) => void;
  readonly onResizeCancel: () => void;
  readonly onPreset: (preset: PanelPreset) => void;
  readonly onResetWidth: () => void;
  readonly onToggleAiFocus: () => void;
  readonly onOpenAiWindow?: () => void;
  readonly aiWindowOpen?: boolean;
}

export const PanelLayoutContext = createContext<PanelLayoutContextValue | null>(
  null,
);

/**
 * 右パネル左端のドラッグリサイズハンドル（flex 兄弟として `.ctx-column` の直前に置く）。
 * ポインタドラッグに加えて矢印キー・Home・End・Enter・ダブルクリックにも対応する。
 * ドラッグ中にハンドルが消えた・フォーカス喪失した・ポインタ捕捉が切れた場合も確実に解除する。
 */
export function PanelResizeHandle() {
  const ctx = useContext(PanelLayoutContext);
  const dragRef = useRef<{
    readonly pointerId: number;
    readonly startX: number;
    readonly startWidth: number;
    lastWidth: number;
  } | null>(null);
  const cancelRef = useRef<(() => void) | null>(null);
  cancelRef.current = ctx?.onResizeCancel ?? null;

  // アンマウント・ウィンドウフォーカス喪失時にドラッグ中状態を確実に解除する。
  useEffect(() => {
    const onBlur = () => {
      if (dragRef.current === null) return;
      dragRef.current = null;
      cancelRef.current?.();
    };
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("blur", onBlur);
      if (dragRef.current !== null) {
        dragRef.current = null;
        cancelRef.current?.();
      }
    };
  }, []);

  if (ctx === null || ctx.isDrawer) return null;

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    dragRef.current = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startWidth: ctx.width,
      lastWidth: ctx.width,
    };
    ctx.onResizeStart();
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (drag === null || drag.pointerId !== event.pointerId) return;
    // 左へ動かすほど右パネルが広がる。
    const next = Math.max(
      ctx.minWidth,
      Math.min(
        ctx.maxWidth,
        Math.round(drag.startWidth + (drag.startX - event.clientX)),
      ),
    );
    drag.lastWidth = next;
    ctx.onResizeMove(next);
  };

  const finishDrag = (event: PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (drag === null || drag.pointerId !== event.pointerId) return;
    dragRef.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    ctx.onResizeEnd(drag.lastWidth);
  };

  const cancelDrag = (event: PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (drag === null || drag.pointerId !== event.pointerId) return;
    dragRef.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    ctx.onResizeCancel();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (isComposingKey(event)) return;
    if (event.key === "ArrowLeft") {
      event.preventDefault();
      ctx.onResizeEnd(Math.min(ctx.maxWidth, ctx.width + RESIZE_STEP_PX));
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      ctx.onResizeEnd(Math.max(ctx.minWidth, ctx.width - RESIZE_STEP_PX));
    } else if (event.key === "Home") {
      event.preventDefault();
      ctx.onResizeEnd(ctx.minWidth);
    } else if (event.key === "End") {
      event.preventDefault();
      ctx.onResizeEnd(ctx.maxWidth);
    } else if (event.key === "Enter") {
      event.preventDefault();
      ctx.onResetWidth();
    }
  };

  return (
    // biome-ignore lint/a11y/useSemanticElements: WAI-ARIA Window Splitter パターンではフォーカス可能な separator に div を使う
    <div
      className={
        ctx.resizing ? "panel-resize-handle is-resizing" : "panel-resize-handle"
      }
      role="separator"
      aria-orientation="vertical"
      aria-label="右パネルの幅を変更（ドラッグ、左右矢印キー、ダブルクリックで標準に戻す）"
      aria-valuemin={ctx.minWidth}
      aria-valuemax={ctx.maxWidth}
      aria-valuenow={ctx.width}
      tabIndex={0}
      title="ドラッグで幅を変更（ダブルクリックで標準幅）"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={finishDrag}
      onPointerCancel={cancelDrag}
      onLostPointerCapture={cancelDrag}
      onDoubleClick={ctx.onResetWidth}
      onKeyDown={onKeyDown}
    />
  );
}

const PRESETS: readonly (readonly [PanelPreset, string, string])[] = [
  ["standard", "標準", "右パネルを標準幅（300px）にする"],
  ["half", "半々", "中央と右パネルをほぼ半々にする"],
  ["wide", "ワイド", "右パネルを広くして複数案や比較を見やすくする"],
];

const PRESET_LABEL: Record<PanelPreset, string> = {
  standard: "標準",
  half: "半々",
  wide: "ワイド",
};

/**
 * 右パネル上部のコンパクト操作バー（T7-01・D106）。
 * 幅プリセット・別ウィンドウを「幅・配置 ▾」メニューへ収納し、標準 300px 幅でも 1 行に収める。
 */
export function PanelWidthBar() {
  const ctx = useContext(PanelLayoutContext);
  const [menuOpen, setMenuOpen] = useState(false);
  const anchorRef = useRef<HTMLButtonElement>(null);
  const close = () => setMenuOpen(false);
  const isDrawer = ctx?.isDrawer ?? false;
  const canAiFocus = ctx?.canAiFocus ?? false;
  const hasLayoutMenu =
    ctx !== null &&
    (!isDrawer || (canAiFocus && ctx.onOpenAiWindow !== undefined));

  // 幅狭化やレイアウトメニュー非表示遷移時に開いたままのポップオーバーを閉じる。
  useEffect(() => {
    void isDrawer;
    void hasLayoutMenu;
    setMenuOpen(false);
  }, [isDrawer, hasLayoutMenu]);

  if (ctx === null) return null;
  if (ctx.isDrawer && !ctx.canAiFocus) return null;

  const currentLabel =
    ctx.preset !== null ? PRESET_LABEL[ctx.preset] : "幅を調整";
  const shortcut = keyLabel("Alt-Mod-A", IS_MAC);

  return (
    <div className="panel-width-bar">
      {hasLayoutMenu && (
        <div className="panel-width-menu-anchor">
          <button
            ref={anchorRef}
            type="button"
            className="panel-width-btn panel-width-trigger"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            title="右パネルの幅と配置を切り替える"
            onClick={() => setMenuOpen((o) => !o)}
          >
            <Icon name="panel" size={13} stroke={1.7} />
            <span>{ctx.isDrawer ? "配置" : `幅：${currentLabel}`}</span>
            <Icon name="chevron" size={11} stroke={2} />
          </button>
          {menuOpen && (
            <PanelLayoutMenu ctx={ctx} anchor={anchorRef} onClose={close} />
          )}
        </div>
      )}
      {ctx.canAiFocus && (
        <button
          type="button"
          className={
            ctx.aiFocus
              ? "panel-width-btn panel-ai-focus-btn is-active"
              : "panel-width-btn panel-ai-focus-btn"
          }
          aria-pressed={ctx.aiFocus}
          title={
            ctx.aiFocus
              ? `AI フォーカスを終了（Esc / ${shortcut}）`
              : `左一覧を隠して「対象 40% : AI 60%」にする（${shortcut}）`
          }
          onClick={ctx.onToggleAiFocus}
        >
          {ctx.aiFocus ? "AI フォーカス中" : "AI フォーカス"}
        </button>
      )}
    </div>
  );
}

function PanelLayoutMenu({
  ctx,
  anchor,
  onClose,
}: {
  readonly ctx: PanelLayoutContextValue;
  readonly anchor: React.RefObject<HTMLButtonElement | null>;
  readonly onClose: () => void;
}) {
  const { ref, onKeyDown } = useOverlay<HTMLDivElement>(onClose);
  useOutsideClose(ref, anchor, onClose);
  const pick = (fn: () => void) => () => {
    onClose();
    fn();
  };
  return (
    <div
      ref={ref}
      className="popover panel-width-popover"
      role="menu"
      aria-label="右パネルの幅と配置"
      tabIndex={-1}
      onKeyDown={onKeyDown}
    >
      <div className="menu">
        {!ctx.isDrawer && (
          <>
            <div className="menu-label">パネル幅</div>
            {PRESETS.map(([id, label, tip]) => (
              <button
                key={id}
                type="button"
                role="menuitemradio"
                aria-checked={ctx.preset === id}
                className={
                  ctx.preset === id ? "menu-item is-active" : "menu-item"
                }
                title={tip}
                onClick={pick(() => ctx.onPreset(id))}
              >
                <span>{label}</span>
                {ctx.preset === id && (
                  <span className="panel-width-check" aria-hidden="true">
                    ✓
                  </span>
                )}
              </button>
            ))}
            <button
              type="button"
              role="menuitem"
              className="menu-item"
              onClick={pick(ctx.onResetWidth)}
            >
              標準幅（300px）に戻す
            </button>
          </>
        )}
        {ctx.canAiFocus && ctx.onOpenAiWindow !== undefined && (
          <>
            {!ctx.isDrawer && <div className="menu-sep" />}
            <button
              type="button"
              role="menuitem"
              className="menu-item"
              onClick={pick(ctx.onOpenAiWindow)}
            >
              {ctx.aiWindowOpen === true
                ? "AI 別ウィンドウを前面へ"
                : "AI ワークスペースを別ウィンドウで開く"}
            </button>
          </>
        )}
      </div>
    </div>
  );
}
