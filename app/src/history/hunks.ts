// Git 履歴／退避スナップショットの差分比較・部分復元ヘルパー（T5-11、D099）。

import type { JsonValue, LineHunk } from "../core/types.ts";

const LINE_ID_RE = /[ \t]\^([0-9A-Za-z]+)[ \t]*$/;

function countLineIds(lines: readonly string[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const line of lines) {
    const m = LINE_ID_RE.exec(line);
    const id = m?.[1];
    if (id !== undefined) {
      counts.set(id, (counts.get(id) ?? 0) + 1);
    }
  }
  return counts;
}

/**
 * 本文の現在テキストに対して、選択された履歴ハンク（過去側 `old_lines` で現在側 `new_lines` を置換）
 * を下から順に適用し、CodeMirror `Text.of(lines)` 用の非空行配列を返す。
 * ハンク不一致・新規の行ID重複が起きる場合は fail-closed でエラーを返す。
 */
export function applySelectedStoryHunks(
  currentText: string,
  hunks: readonly LineHunk[],
  selectedIds: ReadonlySet<number>,
):
  | { readonly ok: true; readonly lines: readonly string[] }
  | { readonly ok: false; readonly message: string } {
  const chosen = hunks
    .filter((h) => selectedIds.has(h.id))
    .sort((a, b) => b.new_start - a.new_start);
  if (chosen.length === 0) {
    return { ok: false, message: "復元する箇所が選ばれていません" };
  }
  const normalized = currentText.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const lines = normalized === "" ? [] : normalized.split("\n");

  for (const hunk of chosen) {
    if (
      hunk.new_start < 0 ||
      hunk.new_count < 0 ||
      hunk.new_start + hunk.new_count > lines.length
    ) {
      return {
        ok: false,
        message:
          "本文が変わったため、選んだ箇所を安全に反映できません。履歴を開き直してください",
      };
    }
    const actual = lines.slice(hunk.new_start, hunk.new_start + hunk.new_count);
    if (
      actual.length !== hunk.new_lines.length ||
      actual.some((line, idx) => line !== hunk.new_lines[idx])
    ) {
      return {
        ok: false,
        message:
          "本文が変わったため、選んだ箇所を安全に反映できません。履歴を開き直してください",
      };
    }
  }

  const beforeIds = countLineIds(lines);
  const next = [...lines];
  for (const hunk of chosen) {
    next.splice(hunk.new_start, hunk.new_count, ...hunk.old_lines);
  }
  const afterIds = countLineIds(next);
  const duplicated: string[] = [];
  for (const [id, afterCount] of afterIds) {
    const beforeCount = beforeIds.get(id) ?? 0;
    if (afterCount > 1 && afterCount > beforeCount) {
      duplicated.push(`^${id}`);
    }
  }
  if (duplicated.length > 0) {
    return {
      ok: false,
      message: `選んだ箇所だけを戻すと行ID（${duplicated.slice(0, 3).join("、")}）が重複するため反映できません。移動元のハンクもあわせて選んでください`,
    };
  }
  return { ok: true, lines: next.length === 0 ? [""] : next };
}

/** 履歴差分ビューで設定DB項目値を読みやすく文字列化する（未設定キーと明示的 null を区別）。 */
export function formatHistoryValue(value: JsonValue, present = true): string {
  if (!present) return "（未設定）";
  if (value === null || value === undefined) return "null（空）";
  if (typeof value === "string") {
    return value === "" ? "（空）" : value;
  }
  if (typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  if (Array.isArray(value)) {
    if (value.length === 0) return "（空リスト）";
    return value
      .map((item) =>
        typeof item === "string" ||
        typeof item === "number" ||
        typeof item === "boolean"
          ? String(item)
          : JSON.stringify(item),
      )
      .join(" / ");
  }
  return JSON.stringify(value, null, 2);
}
