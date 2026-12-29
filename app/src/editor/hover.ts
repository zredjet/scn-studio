// エディタ内ホバー辞書（T5-09、D099）：`scn-core::navigate::hover_info_in_source`（`editor_hover` IPC）を
// CodeMirror の `hoverTooltip` で表示する。日本語入力（IME）の変換中は一切発火・表示しない。

import type { Extension } from "@codemirror/state";
import {
  closeHoverTooltips,
  type EditorView,
  hoverTooltip,
  type Tooltip,
} from "@codemirror/view";
import { editorHover } from "../core/api.ts";
import { PositionMap } from "../core/position.ts";
import type { HoverInfo } from "../core/types.ts";
import { isComposing } from "./state.ts";

export type HoverProvider = (
  file: string,
  text: string,
  offsetBytes: number,
) => Promise<HoverInfo | null>;

export interface ResolvedHover {
  readonly info: HoverInfo;
  readonly from: number;
  readonly to: number;
}

/**
 * 執筆表示で `-> s012` が 1 つの置換ウィジェットに畳まれている場合、ホバー位置が `->` や直後の空白に
 * 落ちることがある。行内の `-> <scene_id>` 上であればシーンIDの先頭へ寄せてホバー辞書を引けるようにする。
 */
export function adjustHoverOffsetForJump(
  text: string,
  offsetUtf16: number,
): number {
  const clamped = Math.max(0, Math.min(offsetUtf16, text.length));
  const prevNl = text.lastIndexOf("\n", Math.max(0, clamped - 1));
  const lineStart = prevNl < 0 ? 0 : prevNl + 1;
  const nextNl = text.indexOf("\n", lineStart);
  const lineEnd = nextNl < 0 ? text.length : nextNl;
  const line = text.slice(lineStart, lineEnd).replace(/\r$/, "");
  const rel = clamped - lineStart;
  const re = /->[ \t\u3000]+([A-Za-z0-9_]+)/g;
  for (const m of line.matchAll(re)) {
    const start = m.index ?? -1;
    const id = m[1];
    if (start < 0 || id === undefined) continue;
    const end = start + m[0].length;
    if (rel >= start && rel <= end) {
      return lineStart + end - id.length;
    }
  }
  return clamped;
}

/** CodeMirror の UTF-16 位置を `PositionMap` で UTF-8 バイト位置へ変換してホバー辞書を問い合わせる。 */
export async function hoverAt(
  file: string,
  text: string,
  offsetUtf16: number,
  provider: HoverProvider = editorHover,
): Promise<ResolvedHover | null> {
  const adjusted = adjustHoverOffsetForJump(text, offsetUtf16);
  const map = new PositionMap(text);
  const offsetBytes = map.utf16ToByte(adjusted);
  try {
    const info = await provider(file, text, offsetBytes);
    if (info === null) return null;
    const from = map.byteToUtf16(Math.min(info.span[0], map.byteLength));
    const to = Math.max(
      from,
      map.byteToUtf16(Math.min(info.span[1], map.byteLength)),
    );
    return { info, from, to };
  } catch {
    return null;
  }
}

export interface HoverEnv {
  readonly getFile: () => string | null;
  readonly isVisible: () => boolean;
  readonly onOpenDefinition: (view: EditorView, pos: number) => void;
  readonly provider?: HoverProvider;
}

/** ホバー辞書ツールチップの DOM を構築する。 */
function buildHoverDom(info: HoverInfo, onOpen: () => void): HTMLElement {
  const root = document.createElement("div");
  root.className = "cm-scn-hover";

  const head = document.createElement("div");
  head.className = "cm-scn-hover-head";

  const badge = document.createElement("span");
  badge.className = `cm-scn-hover-badge is-${info.kind}`;
  badge.textContent = info.badge;
  head.appendChild(badge);

  const title = document.createElement("strong");
  title.className = "cm-scn-hover-title";
  title.textContent = info.title;
  head.appendChild(title);

  if (info.subtitle !== null && info.subtitle !== "") {
    const sub = document.createElement("span");
    sub.className = "cm-scn-hover-sub mono";
    sub.textContent = info.subtitle;
    head.appendChild(sub);
  }
  root.appendChild(head);

  if (info.facts.length > 0) {
    const facts = document.createElement("ul");
    facts.className = "cm-scn-hover-facts";
    for (const fact of info.facts) {
      const li = document.createElement("li");
      li.textContent = fact;
      facts.appendChild(li);
    }
    root.appendChild(facts);
  }

  if (info.summary !== null && info.summary !== "") {
    const summary = document.createElement("p");
    summary.className = "cm-scn-hover-summary";
    summary.textContent = info.summary;
    root.appendChild(summary);
  }

  const foot = document.createElement("div");
  foot.className = "cm-scn-hover-foot";
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "cm-scn-hover-link";
  btn.textContent = "定義を開く (F12)";
  btn.addEventListener("mousedown", (event) => {
    // ツールチップ上のクリックでエディタの選択を崩さない。
    event.preventDefault();
  });
  btn.addEventListener("click", (event) => {
    event.preventDefault();
    onOpen();
  });
  foot.appendChild(btn);
  root.appendChild(foot);

  return root;
}

/** エディタ内ホバー辞書拡張（IME 変換中・非表示中・章切替や編集直後の古い応答をすべて抑止）。 */
export function hoverDictionary(env: HoverEnv): Extension {
  const provider = env.provider ?? editorHover;
  return hoverTooltip(
    async (view: EditorView, pos: number): Promise<Tooltip | null> => {
      if (!env.isVisible() || isComposing(view)) return null;
      const file = env.getFile();
      if (file === null) return null;
      const textNow = view.state.sliceDoc();
      const resolved = await hoverAt(file, textNow, pos, provider);
      if (resolved === null) return null;
      if (
        !env.isVisible() ||
        isComposing(view) ||
        env.getFile() !== file ||
        view.state.sliceDoc() !== textNow
      ) {
        return null;
      }
      return {
        pos: resolved.from,
        end: resolved.to,
        above: true,
        create() {
          const dom = buildHoverDom(resolved.info, () => {
            view.dispatch({ effects: closeHoverTooltips });
            env.onOpenDefinition(view, resolved.from);
          });
          return { dom };
        },
      };
    },
    { hoverTime: 350, hideOnChange: true },
  );
}
