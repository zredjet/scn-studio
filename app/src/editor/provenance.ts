// AIが書いた行のマーク（T3-4、D065）：出自の記録（`ai/provenance.jsonl`）で今の出自が `ai`・`ai-edited` の行に、
// 行の左に緑青の線を付ける。行IDで引くので、行IDのある行（複数行の台詞は最後の行）だけ。見た目だけを変え、
// 本文は変えない。変換中は作り直さず、前のマークを変更に合わせてずらすだけにする。

import {
  type EditorState,
  type Extension,
  Facet,
  RangeSetBuilder,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  type EditorView,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";
import { isComposing } from "./flags.ts";

/** 行IDから、今の出自（`ai`・`ai-edited`）。 */
export const aiLines = Facet.define<
  ReadonlyMap<string, string>,
  ReadonlyMap<string, string>
>({
  combine: (values) => values[0] ?? new Map(),
});

/** 未読の AI 生成行IDの集合（T7-05・D106。null のときは既読/未読を分けず既定の AI 表示にする）。 */
export const unreadAiLines = Facet.define<
  ReadonlySet<string> | null,
  ReadonlySet<string> | null
>({
  combine: (values) => values[0] ?? null,
});

const LINE_ID = / \^([0-9a-z]{4,12})[ \t]*$/;

/** 行末の行ID（`^` を除く）。無ければ undefined。 */
export function trailingLineId(line: string): string | undefined {
  return LINE_ID.exec(line)?.[1];
}

/** 行の出自のマークの種類（マークを付けない行は null）。 */
export function lineOrigin(
  line: string,
  origins: ReadonlyMap<string, string>,
): "ai" | "ai-edited" | null {
  const id = trailingLineId(line);
  if (id === undefined) return null;
  const origin = origins.get(id);
  return origin === "ai" || origin === "ai-edited" ? origin : null;
}

/** 既読/未読情報を含めた行マークの種類（T7-05・D106）。 */
export type LineMarkKind =
  | "ai"
  | "ai-unread"
  | "ai-reviewed"
  | "ai-edited"
  | null;

export function lineMarkKind(
  line: string,
  origins: ReadonlyMap<string, string>,
  unread: ReadonlySet<string> | null,
): LineMarkKind {
  const id = trailingLineId(line);
  if (id === undefined) return null;
  const origin = origins.get(id);
  if (origin === "ai-edited") return "ai-edited";
  if (origin !== "ai") return null;
  if (unread === null) return "ai";
  return unread.has(id) ? "ai-unread" : "ai-reviewed";
}

const marks = {
  ai: Decoration.line({
    class: "cm-ai-line",
    attributes: { title: "AIが書いた行" },
  }),
  "ai-unread": Decoration.line({
    class: "cm-ai-line cm-ai-unread-line",
    attributes: { title: "未読のAI生成行（通読後に既読にできます）" },
  }),
  "ai-reviewed": Decoration.line({
    class: "cm-ai-line cm-ai-reviewed-line",
    attributes: { title: "AIが書いた行（既読確認済）" },
  }),
  "ai-edited": Decoration.line({
    class: "cm-ai-edited-line",
    attributes: { title: "AIが書いた行を人が直した" },
  }),
};

function build(view: EditorView): DecorationSet {
  const state: EditorState = view.state;
  const origins = state.facet(aiLines);
  const unread = state.facet(unreadAiLines);
  const builder = new RangeSetBuilder<Decoration>();
  if (origins.size === 0) return builder.finish();
  for (const { from, to } of view.visibleRanges) {
    let pos = from;
    while (pos <= to) {
      const line = state.doc.lineAt(pos);
      const kind = lineMarkKind(line.text, origins, unread);
      if (kind !== null) builder.add(line.from, line.from, marks[kind]);
      pos = line.to + 1;
    }
  }
  return builder.finish();
}

/** AIが書いた行のマークを付ける拡張。 */
export function aiLineMarks(): Extension {
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      /** 変換中に作り直しを見送った（変換が終わってから作り直す）。 */
      stale = false;
      constructor(view: EditorView) {
        this.decorations = build(view);
      }
      update(update: ViewUpdate) {
        const changed =
          update.docChanged ||
          update.viewportChanged ||
          update.startState.facet(aiLines) !== update.state.facet(aiLines) ||
          update.startState.facet(unreadAiLines) !==
            update.state.facet(unreadAiLines);
        if (isComposing(update.view)) {
          this.decorations = this.decorations.map(update.changes);
          if (changed) this.stale = true;
          return;
        }
        if (changed || this.stale) {
          this.stale = false;
          this.decorations = build(update.view);
        }
      }
    },
    { decorations: (v) => v.decorations },
  );
}
