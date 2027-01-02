// アプリ全体のキーボードショートカット（変換中は発火しない）。

import { type RefObject, useEffect } from "react";
import type { Screen } from "../shell/LeftBar.tsx";
import { IS_MAC, screenForKey } from "../shell/palette.ts";
import type { ViewPrefs } from "../shell/viewPrefs.ts";
import type { StoryResolution } from "../story/model.ts";
import { hasVisibleOverlay } from "./usePanelLayout.ts";

export interface UseGlobalShortcutsOptions {
  readonly hasProjectRef: RefObject<boolean>;
  readonly overlayOpenRef: RefObject<boolean>;
  readonly openPicker: () => Promise<void>;
  readonly create: () => Promise<void>;
  readonly togglePanel: () => void;
  readonly toggleAiFocus: () => void;
  readonly openPalette: () => void;
  readonly openQuickOpen: () => void;
  readonly updateViewPrefs: (change: (prefs: ViewPrefs) => ViewPrefs) => void;
  readonly selectScreen: (next: Screen) => void;
  readonly selectStoryResolution?: (next: StoryResolution) => void;
}

export function useGlobalShortcuts({
  hasProjectRef,
  overlayOpenRef,
  openPicker,
  create,
  togglePanel,
  toggleAiFocus,
  openPalette,
  openQuickOpen,
  updateViewPrefs,
  selectScreen,
  selectStoryResolution,
}: UseGlobalShortcutsOptions) {
  // クイックオープン（Mod-P）、コマンドパレット（Mod-Shift-P と Mod-K）、集中モード（Mod-Shift-F）、右パネルの
  // 開け閉め（Alt-Mod-B）、AI フォーカス（Alt-Mod-A）、作品を開く・新しく作る（Mod-O・Mod-N。作品を開く前も）。
  // エディタの外にフォーカスがあるときも効く。変換中は動かさない。
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (event.isComposing || event.keyCode === 229) return;
      if (!(event.metaKey || event.ctrlKey)) return;
      const key = event.key.toLowerCase();
      // 新しく足したキーは、macOS では ⌘ だけで受ける（Ctrl+K・Ctrl+O・Ctrl+N は入力欄の OS のキー）。
      const mod = IS_MAC ? event.metaKey : event.ctrlKey;
      if (
        mod &&
        !event.shiftKey &&
        !event.altKey &&
        (key === "o" || key === "n")
      ) {
        event.preventDefault();
        if (key === "o") void openPicker();
        else void create();
        return;
      }
      if (!hasProjectRef.current) return;
      // Option を押すと key が別の文字になるので、キーの場所で見る。
      if (mod && event.altKey && !event.shiftKey && event.code === "KeyB") {
        event.preventDefault();
        togglePanel();
      } else if (
        mod &&
        event.altKey &&
        !event.shiftKey &&
        event.code === "KeyA"
      ) {
        if (hasVisibleOverlay(overlayOpenRef.current)) return;
        event.preventDefault();
        toggleAiFocus();
      } else if (
        mod &&
        event.altKey &&
        !event.shiftKey &&
        selectStoryResolution !== undefined &&
        (event.code === "Digit1" ||
          event.code === "Digit2" ||
          event.code === "Digit3")
      ) {
        if (hasVisibleOverlay(overlayOpenRef.current)) return;
        event.preventDefault();
        selectStoryResolution(
          event.code === "Digit1"
            ? "whole"
            : event.code === "Digit2"
              ? "chapter"
              : "scene",
        );
      } else if (mod && key === "k" && !event.shiftKey && !event.altKey) {
        event.preventDefault();
        openPalette();
      } else if (key === "p" && event.shiftKey) {
        event.preventDefault();
        openPalette();
      } else if (key === "p") {
        event.preventDefault();
        openQuickOpen();
      } else if (key === "f" && event.shiftKey) {
        event.preventDefault();
        updateViewPrefs((p) => ({ ...p, focus: !p.focus }));
      } else if (!event.shiftKey && !event.altKey) {
        // ⌘1〜⌘9（左端のバーの順）と ⌘,（環境設定）で画面を移る（T4-14、U10）。
        const target = screenForKey(event.key);
        if (target !== null) {
          event.preventDefault();
          selectScreen(target);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    hasProjectRef,
    overlayOpenRef,
    openPicker,
    create,
    togglePanel,
    toggleAiFocus,
    openPalette,
    openQuickOpen,
    updateViewPrefs,
    selectScreen,
    selectStoryResolution,
  ]);
}
