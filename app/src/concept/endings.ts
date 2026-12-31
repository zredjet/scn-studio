// 企画書（concept.md）のエンディング一覧のフォーム直接編集ヘルパー（T5-09、D099）。
// コアの `set_field`（`- { id: …, name: …, intent: … }`）へ安全に渡せるよう、ID 規約・重複・
// 改行禁止・既存フロントマターの健全性を検証する。

import type { ConceptData, JsonValue } from "../core/types.ts";

export interface EndingDraft {
  readonly id: string;
  readonly name: string;
  readonly intent: string;
}

/** エンディング ID の規則（英数字とアンダースコア。`project-files.md`・`fielddraft.rs` と共通）。 */
export const ENDING_ID_RE = /^[A-Za-z0-9_]+$/;

/**
 * 既存の `concept.fields.endings` がフォーム直接編集で安全に書き換えられる形か確認する。
 * 配列以外、不正/重複 ID、未知キー、オブジェクト/配列や改行を含む `name`/`intent` がある場合は
 * fail-closed としてソース表示での修正を促す。
 */
export function canEditEndingsForm(concept: ConceptData): boolean {
  const raw = concept.fields.endings;
  if (raw === undefined || raw === null) return true;
  if (!Array.isArray(raw)) return false;
  const seenIds = new Set<string>();
  for (const item of raw) {
    if (item === null || typeof item !== "object" || Array.isArray(item)) {
      return false;
    }
    const obj = item as Readonly<Record<string, JsonValue>>;
    const id = obj.id;
    if (typeof id !== "string" && typeof id !== "number") return false;
    const idText = String(id).trim();
    if (idText === "" || !ENDING_ID_RE.test(idText) || seenIds.has(idText)) {
      return false;
    }
    seenIds.add(idText);
    // id / name / intent 以外の未知キーがある場合はフォーム上書きで消さないようソース編集を促す。
    for (const key of Object.keys(obj)) {
      if (key !== "id" && key !== "name" && key !== "intent") return false;
    }
    for (const fieldKey of ["name", "intent"] as const) {
      const val = obj[fieldKey];
      if (val === undefined || val === null) continue;
      if (
        typeof val !== "string" &&
        typeof val !== "number" &&
        typeof val !== "boolean"
      ) {
        return false;
      }
      if (/[\r\n]/.test(String(val))) return false;
    }
  }
  return true;
}

/** `ConceptData.endings` から編集用ドラフト配列を取り出す。 */
export function draftsFromEndings(
  endings: ConceptData["endings"],
): EndingDraft[] {
  return endings.map((e) => ({ id: e.id, name: e.name, intent: e.intent }));
}

/** 1 行分のエンディングドラフトを正規化・検証する。問題があれば日本語の案内文、正しければ null。 */
export function validateEndingDraft(
  draft: EndingDraft,
  existing: readonly EndingDraft[],
  editingIndex = -1,
): string | null {
  const id = draft.id.trim();
  if (id === "") return "エンディング ID を入力してください";
  if (!ENDING_ID_RE.test(id)) {
    return "エンディング ID は半角英数字と _ だけで書いてください";
  }
  if (existing.some((item, i) => i !== editingIndex && item.id.trim() === id)) {
    return `エンディング ID「${id}」が重複しています`;
  }
  if (/[\r\n]/.test(draft.name)) {
    return "名前に改行は入れられません";
  }
  if (/[\r\n]/.test(draft.intent)) {
    return "到達イメージに改行は入れられません";
  }
  return null;
}

/** ドラフト配列全体の整合を検証し、保存用の正規化済み配列またはエラーを返す。 */
export function validateEndingsList(
  items: readonly EndingDraft[],
):
  | { readonly ok: true; readonly items: readonly EndingDraft[] }
  | { readonly ok: false; readonly message: string } {
  const seen = new Set<string>();
  const normalized: EndingDraft[] = [];
  for (const item of items) {
    const id = item.id.trim();
    if (id === "") {
      return { ok: false, message: "エンディング ID が空の行があります" };
    }
    if (!ENDING_ID_RE.test(id)) {
      return {
        ok: false,
        message: `エンディング ID「${id}」は半角英数字と _ だけで書いてください`,
      };
    }
    if (seen.has(id)) {
      return { ok: false, message: `エンディング ID「${id}」が重複しています` };
    }
    if (/[\r\n]/.test(item.name) || /[\r\n]/.test(item.intent)) {
      return {
        ok: false,
        message: `エンディング「${id}」の名前・到達イメージに改行は入れられません`,
      };
    }
    seen.add(id);
    normalized.push({
      id,
      name: item.name.trim(),
      intent: item.intent.trim(),
    });
  }
  return { ok: true, items: normalized };
}

/** コアの `set_entry_field(CONCEPT_FILE, "endings", ...)` へ渡す JSON 値へ変換する。 */
export function endingsToJsonValue(items: readonly EndingDraft[]): JsonValue {
  return items.map((e) => ({
    id: e.id.trim(),
    name: e.name.trim(),
    intent: e.intent.trim(),
  }));
}

/** 指定位置のエンディングを上下に 1 つ動かす（範囲外なら元の配列）。 */
export function moveEnding(
  items: readonly EndingDraft[],
  index: number,
  delta: -1 | 1,
): EndingDraft[] {
  const target = index + delta;
  if (
    index < 0 ||
    index >= items.length ||
    target < 0 ||
    target >= items.length
  ) {
    return [...items];
  }
  const next = [...items];
  const moved = next[index];
  const other = next[target];
  if (moved === undefined || other === undefined) return [...items];
  next[index] = other;
  next[target] = moved;
  return next;
}

/** 指定位置のエンディングを削除する。 */
export function removeEnding(
  items: readonly EndingDraft[],
  index: number,
): EndingDraft[] {
  if (index < 0 || index >= items.length) return [...items];
  return items.filter((_, i) => i !== index);
}
