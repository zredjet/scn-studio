// 行コメント（`notes/comments.yaml`）の付いた行のマーク（T5-15、D101）。
// 行末の行IDで照合し、行に控えめなマークとツールチップを付ける。日本語入力の変換中は作り直さず、
// 既存の飾りを変更に合わせてずらすだけにする。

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
import type { LineComment } from "../core/types.ts";
import { isComposing } from "./flags.ts";
import { commentSummaryText } from "./production.ts";
import { trailingLineId } from "./provenance.ts";

/** 行ID（`^` なし）→ 行コメント。 */
export const lineComments = Facet.define<
  ReadonlyMap<string, LineComment>,
  ReadonlyMap<string, LineComment>
>({
  combine: (values) => values[0] ?? new Map(),
});

function build(view: EditorView): DecorationSet {
  const state: EditorState = view.state;
  const map = state.facet(lineComments);
  const builder = new RangeSetBuilder<Decoration>();
  if (map.size === 0) return builder.finish();
  for (const { from, to } of view.visibleRanges) {
    let pos = from;
    while (pos <= to) {
      const line = state.doc.lineAt(pos);
      const id = trailingLineId(line.text);
      if (id !== undefined) {
        const comment = map.get(id);
        if (comment !== undefined) {
          builder.add(
            line.from,
            line.from,
            Decoration.line({
              class: "cm-comment-line",
              attributes: { title: `メモ：${commentSummaryText(comment)}` },
            }),
          );
        }
      }
      pos = line.to + 1;
    }
  }
  return builder.finish();
}

/** 行コメントのある行へマークを付ける拡張。 */
export function lineCommentMarks(): Extension {
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      stale = false;
      constructor(view: EditorView) {
        this.decorations = build(view);
      }
      update(update: ViewUpdate) {
        const changed =
          update.docChanged ||
          update.viewportChanged ||
          update.startState.facet(lineComments) !==
            update.state.facet(lineComments);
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
