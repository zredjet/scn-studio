// 定義へ移る（T1-8、D047、T5-02 / X11）：F12 と Mod-クリック。
// 定義先の解決は `scn-core::navigate`（`editor_definition` IPC）へ一本化し、シーン・キャラクター
// （話者・`@立ち絵`・`@退場`・変数の名前空間）・設定DBエントリ・変数宣言のすべてを共通規則で解決する。
// CodeMirror の位置（CRLF を 1 と数える）と UTF-8 バイト位置の変換は `PositionMap` に一本化する。

import { editorDefinition } from "../core/api.ts";
import { PositionMap } from "../core/position.ts";
import type { DefinitionTarget } from "../core/types.ts";

/** アプリ側が受け取る定義ジャンプ先（執筆表示のシーンラベルクリック・同一ファイルのライブ UTF-16 位置を含む）。 */
export type Definition =
  | (DefinitionTarget & {
      /** 送信した未保存バッファ自身へのシーン移動で、200ms デバウンス前の最新位置をそのまま使うための UTF-16 位置。 */
      readonly resolvedUtf16?: number;
    })
  | { readonly kind: "scene_ref"; readonly id: string };

export type DefinitionProvider = (
  file: string,
  text: string,
  offsetBytes: number,
) => Promise<DefinitionTarget | null>;

/** その位置（CodeMirror の文字位置）の定義先をコアへ問い合わせる。無ければ null。 */
export async function definitionAt(
  file: string,
  text: string,
  offsetUtf16: number,
  provider: DefinitionProvider = editorDefinition,
): Promise<Definition | null> {
  const map = new PositionMap(text);
  const offsetBytes = map.utf16ToByte(offsetUtf16);
  try {
    const found = await provider(file, text, offsetBytes);
    if (found === null) return null;
    if (found.kind === "scene" && found.file === file) {
      return {
        ...found,
        resolvedUtf16: map.byteToUtf16(Math.min(found.span[0], map.byteLength)),
      };
    }
    return found;
  } catch {
    return null;
  }
}
