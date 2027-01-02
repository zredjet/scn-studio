// 補完（T1-8、D047、T5-02 / X11）：候補の生成規則は `scn-lang::complete` へ一本化し、ここは
// @codemirror/autocomplete への薄い非同期アダプタだけを担う。
//
// - 打つたびに自動では出さない（`activateOnTyping: false`）。変換を確定した後と、変換を使わずに打った後に、
//   typing.ts の afterCommit が窓を開く。変換中は開かず、変換が始まったら閉じる（.claude/rules/frontend.md）。
// - 現在行のカーソル前後文字列（before / after）と最新のシーン一覧だけを軽量 IPC（editor_complete）で渡す。
// - 非同期応答が返る間に章切替（setState）・文書編集・変換開始が起きた場合は結果を破棄する。

import {
  autocompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
} from "@codemirror/autocomplete";
import { type EditorState, type Extension, Facet } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { editorComplete } from "../core/api.ts";
import type { AssistData, Bracket, EditorCompletion } from "../core/types.ts";
import { isComposing } from "./state.ts";

/** コアの補完呼び出し関数（テスト時に差し替え可能）。 */
export type CompleteFn = (
  before: string,
  after: string,
  scenes: readonly (readonly [string, string])[],
) => Promise<readonly EditorCompletion[]>;

/** 補完に要るもの。エディタが入れ物（Compartment）で入れ替える。 */
export interface AssistEnv {
  readonly data: AssistData | null;
  /** 開いている章のパス（非同期補完中の章切替を検知する）。 */
  readonly file?: string;
  /** シーンIDと題名（全体）。 */
  readonly scenes: readonly { readonly id: string; readonly title: string }[];
  readonly brackets: readonly Bracket[];
  /** 補完プロバイダ（省くと Tauri IPC の `editorComplete`）。 */
  readonly complete?: CompleteFn;
}

export const assistEnv = Facet.define<AssistEnv, AssistEnv>({
  combine: (values) =>
    values[values.length - 1] ?? { data: null, scenes: [], brackets: [] },
});

/** 新しいスタブのシーン（今の章の終わりに足す。D047）。`endsWithNewline` は文書が改行で終わるか。 */
export function stubText(
  id: string,
  endsWithNewline: boolean,
  lineBreak: string,
): string {
  const lines = ["", `## （未定） #${id}`, "---", "status: draft", "---", ""];
  return (endsWithNewline ? "" : lineBreak) + lines.join(lineBreak);
}

/** 現在の文書に指定したシーンIDの見出しがすでに存在するか（200ms デバウンス前の二重スタブ生成を防ぐ）。 */
function docHasSceneId(docText: string, sceneId: string): boolean {
  const escaped = sceneId.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`^[ \\t]*##[ \\t]+.*#${escaped}(?:[ \\t]|$)`, "m").test(
    docText,
  );
}

/** コアの補完候補1件を CodeMirror の `Completion` に変換する。 */
function toOption(item: EditorCompletion): Completion {
  if (item.action.kind === "create_stub") {
    const sceneId = item.action.scene_id;
    return {
      label: item.label,
      detail: item.detail,
      apply: (view: EditorView, _c: Completion, from: number, to: number) => {
        const state = view.state;
        const env = state.facet(assistEnv);
        const alreadyExists =
          env.scenes.some((s) => s.id === sceneId) ||
          docHasSceneId(state.sliceDoc(), sceneId);
        if (alreadyExists) {
          view.dispatch({
            changes: { from, to, insert: sceneId },
            userEvent: "input.complete",
          });
          return;
        }
        const end = state.doc.length;
        const last = end === 0 ? "" : state.sliceDoc(end - 1);
        view.dispatch({
          changes: [
            { from, to, insert: sceneId },
            {
              from: end,
              insert: stubText(
                sceneId,
                end === 0 || last === "\n" || last === "\r",
                state.lineBreak,
              ),
            },
          ],
          userEvent: "input.complete",
        });
      },
    };
  }
  if (item.cursor_utf16 !== null) {
    const insert = item.insert;
    const cursor = item.cursor_utf16;
    return {
      label: item.label,
      detail: item.detail,
      apply: (view: EditorView, _c: Completion, from: number, to: number) => {
        view.dispatch({
          changes: { from, to, insert },
          selection: { anchor: from + cursor },
          userEvent: "input.complete",
        });
      },
    };
  }
  return {
    label: item.label,
    detail: item.detail,
    apply: item.insert,
  };
}

/** コアの応答一覧を CodeMirror の `CompletionResult` にまとめる（テストから直接使う）。 */
export function toCompletionResult(
  lineFrom: number,
  items: readonly EditorCompletion[],
): CompletionResult | null {
  if (items.length === 0) return null;
  const first = items[0];
  if (first === undefined) return null;
  return {
    from: lineFrom + first.replace_from_utf16,
    options: items.map(toOption),
    filter: false,
  };
}

/** 補完の候補を作る（CodeMirror の非同期補完ソース）。 */
export async function scnCompletions(
  context: CompletionContext,
): Promise<CompletionResult | null> {
  if (context.view !== undefined && isComposing(context.view)) return null;
  const state: EditorState = context.state;
  const env = state.facet(assistEnv);
  const startDoc = state.doc;
  const startFile = env.file;
  const line = startDoc.lineAt(context.pos);
  const before = line.text.slice(0, context.pos - line.from);
  const after = line.text.slice(context.pos - line.from);
  const scenes: readonly (readonly [string, string])[] = env.scenes.map(
    (s) => [s.id, s.title] as const,
  );
  const provider = env.complete ?? editorComplete;
  try {
    const items = await provider(before, after, scenes);
    if (context.aborted) return null;
    if (context.view !== undefined) {
      const liveState = context.view.state;
      if (isComposing(context.view)) return null;
      if (liveState.doc !== startDoc) return null;
      if (liveState.facet(assistEnv).file !== startFile) return null;
    }
    return toCompletionResult(line.from, items);
  } catch {
    return null;
  }
}

/** 補完の拡張。打つたびには出さない（typing.ts の afterCommit が開く）。 */
export function completion(): Extension {
  return autocompletion({
    override: [scnCompletions],
    activateOnTyping: false,
    // 命令を選んだら、続けて引数の候補を出す。
    activateOnCompletion: (c) => c.label.startsWith("@"),
    icons: false,
    closeOnBlur: true,
  });
}
