// 改行コード正規化の純粋ヘルパ（CodeMirror / Lezer 非依存）。
// `workspaceSyncReducer.ts` や `test:dst` が未生成 Lezer パーサへ引きずられないよう独立させている。

/** 貼り付けやドロップで入る文字列の改行を、本文の改行（`\r\n` など）にそろえる。 */
export function matchLineBreaks(text: string, lineBreak: string): string {
  return text.replace(/\r\n?|\n/g, lineBreak);
}
