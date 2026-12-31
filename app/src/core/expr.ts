// 式を読みやすく見せる（見た目だけ。`>=` を `≥` など）。執筆表示のラベルとフロー図の辺のラベルで使う。

export function prettyExpr(text: string): string {
  return text
    .replace(/>=/g, "≥")
    .replace(/<=/g, "≤")
    .replace(/!=/g, "≠")
    .replace(/\s+/g, " ")
    .trim();
}
