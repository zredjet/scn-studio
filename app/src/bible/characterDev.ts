// キャラクター深掘りAI（T4-39、D095）の純粋な判断・データ変換：
// 観点プリセットと作品ごとの型定義の積集合、型に応じた採用方法（置き換え・追記・リスト追加）、
// 厳密タスク照合、リクエスト JSON の組み立てと読み戻し、アイデアメモ化。

import type {
  AiTask,
  AiTaskInfo,
  EntryQuestion,
  FieldAdoptItem,
  FieldAdoptMode,
  FieldCandidate,
  FieldCandidateItem,
  FieldDef,
  FieldDiffItem,
  FileChange,
  IdeaCandidate,
  ImpactFinding,
  ImpactTargetKind,
  JsonValue,
  PriorFieldProvenance,
} from "../core/types.ts";
import { normalizeNewlines } from "./fields.ts";
import { BODY_KEY } from "./origin.ts";

/** キャラクター深掘りAIの観点プリセット。 */
export interface CharacterAspect {
  readonly id: string;
  readonly label: string;
  readonly description: string;
  readonly keys: readonly string[];
}

export const CHARACTER_ASPECTS: readonly CharacterAspect[] = [
  {
    id: "core",
    label: "核",
    description: "欲求・本当に必要なもの・葛藤・秘密",
    keys: ["want", "need", "conflict", "secret"],
  },
  {
    id: "person",
    label: "人となり",
    description: "性格・生い立ち・物語での変化・好悪・外見",
    keys: [
      "personality",
      "backstory",
      "arc",
      "likes",
      "dislikes",
      "skills",
      "appearance",
    ],
  },
  {
    id: "speech",
    label: "話し方",
    description: "一人称・二人称・口調メモ・口癖",
    keys: ["first_person", "second_person", "speech", "catchphrase"],
  },
  {
    id: "relations",
    label: "関係・立ち位置",
    description: "役割・関わりの深い人物・所属・住まい・本文メモ",
    keys: ["role", "related", "org", "home", BODY_KEY],
  },
];

/** 掛け合いから口調・口癖を抽出するときの既定の対象キー。 */
export const DIALOGUE_REFLECT_KEYS: readonly string[] = [
  "first_person",
  "second_person",
  "speech",
  "catchphrase",
  "personality",
  BODY_KEY,
];

/** 試し掛け合いの定番お題チップ。 */
export const DIALOGUE_TOPICS: readonly string[] = [
  "初対面の短い挨拶",
  "意見がぶつかる場面",
  "秘密を隠しながら雑談する",
  "ふと本音がこぼれる瞬間",
];

/** 相手キャラの候補1人（メタ情報復元でも使う）。 */
export interface PartnerRef {
  readonly path: string;
  readonly id: string;
  readonly name: string;
}

/**
 * キャラクター深掘りAI用の厳密なタスク照合（D093・T4-39）：
 * ID・output・level の3つが一致するときだけ返し、破損・欠損・別形式の上書き時は別タスクへ黙って
 * フォールバックせず null（fail-closed）にする。
 */
export function findExactCharacterTask(
  tasks: readonly AiTaskInfo[] | null,
  id: string,
  expectedOutput: AiTask["output"],
  expectedLevel: AiTask["level"],
): AiTaskInfo | null {
  if (tasks === null) return null;
  const found = tasks.find((t) => t.task.id === id);
  if (found === undefined) return null;
  if (
    found.task.output !== expectedOutput ||
    found.task.level !== expectedLevel
  )
    return null;
  return found;
}

/** 編集可能な型の項目（`id`・`name`・`status` を除く）。 */
export function editableTypeFields(
  fields: readonly FieldDef[],
): readonly FieldDef[] {
  return fields.filter(
    (f) => f.key !== "id" && f.key !== "name" && f.key !== "status",
  );
}

/** 観点の候補キーを、この作品の実際の型定義に存在するキー（および本文）へ絞り込む。 */
export function resolveAspectKeys(
  aspectKeys: readonly string[],
  fields: readonly FieldDef[],
): string[] {
  const valid = new Set(editableTypeFields(fields).map((f) => f.key));
  return aspectKeys.filter((k) => k === BODY_KEY || valid.has(k));
}

/** この作品の型定義で使える観点プリセット（存在する項目が1つ以上あるもの）。 */
export function availableAspects(
  fields: readonly FieldDef[],
): (CharacterAspect & { readonly matchedKeys: readonly string[] })[] {
  return CHARACTER_ASPECTS.map((a) => ({
    ...a,
    matchedKeys: resolveAspectKeys(a.keys, fields),
  })).filter((a) => a.matchedKeys.length > 0);
}

/** 項目の値が空か（フロントマター未設定・null・空文字・空配列）。 */
export function isEmptyFieldValue(value: JsonValue | undefined): boolean {
  if (value === undefined || value === null) return true;
  if (typeof value === "string") return value.trim() === "";
  if (Array.isArray(value)) return value.length === 0;
  return false;
}

function normalizeValueForCompare(value: JsonValue): JsonValue {
  if (typeof value === "string") return normalizeNewlines(value).trim();
  if (Array.isArray(value)) return value.map(normalizeValueForCompare);
  return value;
}

/** 今の値と案の値が意味的に同じか（改行 CRLF/LF の差は無視する）。 */
export function valuesEqual(
  current: JsonValue | undefined,
  proposed: JsonValue,
): boolean {
  if (current === undefined) return false;
  return (
    JSON.stringify(normalizeValueForCompare(current)) ===
    JSON.stringify(normalizeValueForCompare(proposed))
  );
}

/** 案のリストの要素がすべて今のリストにすでに含まれているか（`add_unique` の無変更判定）。 */
export function isListSubset(
  current: JsonValue | undefined,
  proposed: JsonValue,
): boolean {
  if (!Array.isArray(current) || !Array.isArray(proposed)) return false;
  const curSet = new Set(
    current.map((v) => JSON.stringify(normalizeValueForCompare(v))),
  );
  return proposed.every((v) =>
    curSet.has(JSON.stringify(normalizeValueForCompare(v))),
  );
}

/** 現在の型定義に対して、その案のキーと値の基本型が整合するか（型編集後の古い案を防ぐ）。 */
export function isFieldCompatibleWithType(
  key: string,
  value: JsonValue,
  fieldMap: ReadonlyMap<string, FieldDef>,
): boolean {
  if (key === BODY_KEY) return typeof value === "string";
  const def = fieldMap.get(key);
  if (def === undefined) return false;
  switch (def.kind.kind) {
    case "list":
      return Array.isArray(value);
    case "multiselect":
      return (
        Array.isArray(value) &&
        (def.options.length === 0 ||
          value.every((v) => typeof v === "string" && def.options.includes(v)))
      );
    case "number":
      return typeof value === "number";
    case "bool":
      return typeof value === "boolean";
    case "select":
      return (
        typeof value === "string" &&
        (def.options.length === 0 || def.options.includes(value))
      );
    default:
      return typeof value === "string";
  }
}

/**
 * 項目の型と今の値に応じて選べる採用方法（T4-39、D095）：
 * - 空欄なら「採用（replace）」のみ
 * - 複数行（longtext / 本文）なら「置き換え」と「末尾に追記」
 * - リスト（list / multiselect）なら、新規要素があれば「追加（重複除去）」と「置き換え」、
 *   すでに全要素を含み順序や要素数だけ違えば「置き換え」のみ
 * - 単値なら「置き換え」のみ
 */
export function adoptModesForField(
  key: string,
  field: FieldDef | undefined,
  current: JsonValue | undefined,
  proposed?: JsonValue,
): readonly FieldAdoptMode[] {
  if (isEmptyFieldValue(current)) return ["replace"];
  if (key === BODY_KEY || field?.kind.kind === "longtext") {
    // コアは現在値が文字列のときだけ追記を許可するため、非文字列スカラー（数値等）には追記を出さない。
    return typeof current === "string" ? ["replace", "append"] : ["replace"];
  }
  if (field?.kind.kind === "list" || field?.kind.kind === "multiselect") {
    // コアは現在値が対応表オブジェクトのときリスト追加を拒否する。
    if (
      typeof current === "object" &&
      current !== null &&
      !Array.isArray(current)
    ) {
      return ["replace"];
    }
    if (proposed !== undefined && isListSubset(current, proposed)) {
      return valuesEqual(current, proposed) ? [] : ["replace"];
    }
    return ["add_unique", "replace"];
  }
  return ["replace"];
}

export function defaultBatchAdoptMode(
  key: string,
  field: FieldDef | undefined,
  current: JsonValue | undefined,
): FieldAdoptMode {
  if (isEmptyFieldValue(current)) return "replace";
  if (field?.kind.kind === "list" || field?.kind.kind === "multiselect") {
    if (
      typeof current === "object" &&
      current !== null &&
      !Array.isArray(current)
    ) {
      return "replace";
    }
    return "add_unique";
  }
  if (key === BODY_KEY || field?.kind.kind === "longtext") {
    return typeof current === "string" ? "append" : "replace";
  }
  return "replace";
}

/** 採用ボタンのラベル。 */
export function adoptModeLabel(mode: FieldAdoptMode, empty: boolean): string {
  if (empty) return "採用";
  switch (mode) {
    case "replace":
      return "置き換え";
    case "append":
      return "末尾に追記";
    case "add_unique":
      return "追加";
  }
}

/** 候補内の1項目の決定（採用・却下）を画面内で見分けるキー。 */
export function candidateFieldKey(
  run: number,
  candidateIndex: number,
  fieldKey: string,
): string {
  return `${run}\u0000${candidateIndex}\u0000${fieldKey}`;
}

/**
 * 同じ実行回の中で別候補の同項目を `replace` で採用したとき、先に採用済みだった他候補の印を外す。
 */
export function applyCandidateDecisions(
  prev: ReadonlyMap<string, "adopted" | "rejected">,
  run: number,
  candidateIndex: number,
  adoptedKeys: readonly {
    readonly key: string;
    readonly mode: FieldAdoptMode;
  }[],
  decision: "adopted" | "rejected",
): Map<string, "adopted" | "rejected"> {
  const next = new Map(prev);
  if (decision === "adopted") {
    const replaced = new Set(
      adoptedKeys.filter((k) => k.mode === "replace").map((k) => k.key),
    );
    if (replaced.size > 0) {
      const prefix = `${run}\u0000`;
      for (const [k, v] of next) {
        if (v !== "adopted" || !k.startsWith(prefix)) continue;
        const parts = k.split("\u0000");
        if (
          parts.length === 3 &&
          parts[1] !== String(candidateIndex) &&
          replaced.has(parts[2] ?? "")
        ) {
          next.delete(k);
        }
      }
    }
  }
  for (const item of adoptedKeys) {
    next.set(candidateFieldKey(run, candidateIndex, item.key), decision);
  }
  return next;
}

function parseRequestObject(
  request: string | null | undefined,
): Record<string, unknown> | null {
  if (request === null || request === undefined || request.trim() === "")
    return null;
  try {
    const parsed: unknown = JSON.parse(request);
    if (parsed !== null && typeof parsed === "object" && !Array.isArray(parsed))
      return parsed as Record<string, unknown>;
  } catch {
    return null;
  }
  return null;
}

/** 実行結果の `request` JSON から対象エントリのパスを取り出す（別キャラへの結果漏れを防ぐ）。 */
export function requestEntryPath(
  request: string | null | undefined,
): string | null {
  const obj = parseRequestObject(request);
  if (obj !== null && typeof obj.entry === "string") return obj.entry;
  if (request?.startsWith("bible/")) {
    return request;
  }
  return null;
}

/** `request` JSON から `kind`（`candidates` / `answers` / `dialogue_reflect`）を取り出す。 */
export function requestKind(request: string | null | undefined): string | null {
  const obj = parseRequestObject(request);
  return obj !== null && typeof obj.kind === "string" ? obj.kind : null;
}

/** 試し掛け合いの完了結果の `request` から、生成時の相手名とお題を復元する。 */
export function parseDialogueRequestMeta(
  request: string | null | undefined,
  partners: readonly PartnerRef[],
): { readonly partnerLabel: string | null; readonly topic: string } {
  const obj = parseRequestObject(request);
  if (obj === null) return { partnerLabel: null, topic: "" };
  const topic = typeof obj.topic === "string" ? obj.topic.trim() : "";
  if (typeof obj.partner_entry === "string" && obj.partner_entry !== "") {
    const found = partners.find((p) => p.path === obj.partner_entry);
    const fallback =
      obj.partner_entry.split("/").pop()?.replace(/\.md$/, "") ??
      obj.partner_entry;
    return { partnerLabel: found?.name ?? fallback, topic };
  }
  if (typeof obj.partner_name === "string" && obj.partner_name.trim() !== "") {
    return { partnerLabel: obj.partner_name.trim(), topic };
  }
  return { partnerLabel: null, topic };
}

/** 掛け合い抽出結果の `request` から、抽出元の掛け合い本文を取り出す。 */
export function parseDialogueReflectSource(
  request: string | null | undefined,
): string | null {
  const obj = parseRequestObject(request);
  return obj !== null && typeof obj.dialogue === "string" ? obj.dialogue : null;
}

/** 観点・項目別の複数案出しリクエスト JSON。 */
export function buildCandidatesRequest(params: {
  readonly entry: string;
  readonly aspect: string | null;
  readonly keys: readonly string[];
  readonly direction: string;
  readonly count: number;
}): string {
  return JSON.stringify({
    kind: "candidates",
    entry: params.entry,
    aspect: params.aspect,
    keys: params.keys,
    direction: params.direction.trim() === "" ? null : params.direction.trim(),
    count: params.count,
  });
}

/** 問い返しリクエスト JSON。 */
export function buildQuestionsRequest(params: {
  readonly entry: string;
  readonly focus: string;
  readonly count?: number;
}): string {
  return JSON.stringify({
    entry: params.entry,
    focus: params.focus.trim() === "" ? null : params.focus.trim(),
    count: params.count ?? 4,
  });
}

/** 問い返しへの回答から更新案を作るリクエスト JSON。 */
export function buildAnswersRequest(params: {
  readonly entry: string;
  readonly answers: readonly {
    readonly question: string;
    readonly answer: string;
    readonly keys: readonly string[];
  }[];
  readonly memo: string;
  readonly count?: number;
}): string {
  return JSON.stringify({
    kind: "answers",
    entry: params.entry,
    answers: params.answers.filter((a) => a.answer.trim() !== ""),
    memo: params.memo.trim() === "" ? null : params.memo.trim(),
    count: params.count ?? 1,
  });
}

/** 試し掛け合いリクエスト JSON。 */
export function buildDialogueRequest(params: {
  readonly entry: string;
  readonly partnerEntry: string | null;
  readonly partnerName: string | null;
  readonly topic: string;
  readonly lines?: number;
}): string {
  return JSON.stringify({
    entry: params.entry,
    partner_entry: params.partnerEntry,
    partner_name:
      params.partnerName !== null && params.partnerName.trim() !== ""
        ? params.partnerName.trim()
        : null,
    topic: params.topic.trim() === "" ? null : params.topic.trim(),
    lines: params.lines ?? 8,
  });
}

/** 試し掛け合いから口調・口癖の更新案を抽出するリクエスト JSON。 */
export function buildDialogueReflectRequest(params: {
  readonly entry: string;
  readonly dialogue: string;
  readonly keys: readonly string[];
  readonly direction?: string;
}): string {
  const dir = params.direction?.trim() ?? "";
  return JSON.stringify({
    kind: "dialogue_reflect",
    entry: params.entry,
    dialogue: params.dialogue,
    keys: params.keys,
    direction: dir === "" ? null : dir,
  });
}

/** 候補内の未決定・型適合・かつ実質変更のある項目を抽出する（まとめて採用用）。 */
export function pendingCandidateFields(
  run: number,
  candidateIndex: number,
  candidate: FieldCandidate,
  currentValueOf: (key: string) => JsonValue | undefined,
  decisions: ReadonlyMap<string, "adopted" | "rejected">,
  fieldMap?: ReadonlyMap<string, FieldDef>,
): readonly FieldCandidateItem[] {
  return candidate.fields.filter((f) => {
    const k = candidateFieldKey(run, candidateIndex, f.key);
    if (decisions.has(k)) return false;
    if (
      fieldMap !== undefined &&
      !isFieldCompatibleWithType(f.key, f.value, fieldMap)
    ) {
      return false;
    }
    const current = currentValueOf(f.key);
    if (valuesEqual(current, f.value)) return false;
    const mode = defaultBatchAdoptMode(f.key, fieldMap?.get(f.key), current);
    if (mode === "add_unique" && isListSubset(current, f.value)) return false;
    return true;
  });
}

/** 問い返し質問をアイデアメモ候補へ変換する。 */
export function questionToIdea(
  characterName: string,
  q: EntryQuestion,
): IdeaCandidate {
  const lines = [q.question];
  if (q.intent !== null && q.intent.trim() !== "") {
    lines.push("", `意図：${q.intent.trim()}`);
  }
  return {
    title: `${characterName}への問い`,
    body: lines.join("\n"),
    tags: ["キャラ深掘り", characterName],
  };
}

/** 試し掛け合いをアイデアメモ候補へ変換する。 */
export function dialogueToIdea(
  characterName: string,
  partnerLabel: string | null,
  topic: string,
  dialogue: string,
): IdeaCandidate {
  const headParts = [characterName];
  if (partnerLabel !== null && partnerLabel.trim() !== "") {
    headParts.push(`× ${partnerLabel.trim()}`);
  }
  const title = `${headParts.join(" ")}の試し掛け合い`;
  const body =
    topic.trim() !== ""
      ? `お題：${topic.trim()}\n\n${dialogue.trim()}`
      : dialogue.trim();
  return {
    title,
    body,
    tags: ["キャラ掛け合い", characterName],
  };
}

// ---- 第2段（T4-40）：大幅見直し・一括採用・一括 Undo ----

/** 大幅見直し（`character_overhaul`）のリクエスト JSON（T4-40、D096）。 */
export function buildOverhaulRequest(params: {
  readonly entry: string;
  readonly direction: string;
  readonly keepKeys: readonly string[];
  readonly keys?: readonly string[];
  readonly count?: number;
}): string {
  return JSON.stringify({
    kind: "overhaul",
    entry: params.entry,
    direction: params.direction.trim(),
    keep_keys: params.keepKeys,
    keys: params.keys ?? [],
    count: params.count ?? 1,
  });
}

/** 採用モードを現在値へ当てたときの「変更後」の予測値（採用前ドライラン差分用。T4-40・T4-41）。 */
export function simulateAdoptValue(
  key: string,
  mode: FieldAdoptMode,
  current: JsonValue | undefined,
  proposed: JsonValue,
): JsonValue {
  if (mode === "replace") return proposed;
  if (mode === "append") {
    if (typeof proposed !== "string") return proposed;
    const propNorm = normalizeNewlines(proposed).replace(
      /^[\r\n]+|[\r\n]+$/g,
      "",
    );
    if (typeof current !== "string" || current.trim() === "") return propNorm;
    const curNorm = normalizeNewlines(current).replace(/\n+$/g, "");
    if (propNorm === "") return curNorm;
    const sep = key === BODY_KEY ? "\n\n" : "\n";
    return `${curNorm}${sep}${propNorm}`;
  }
  if (mode === "add_unique") {
    if (!Array.isArray(proposed)) return proposed;
    const merged: JsonValue[] = Array.isArray(current)
      ? [...current]
      : current !== undefined &&
          current !== null &&
          (typeof current !== "string" || current.trim() !== "")
        ? [current]
        : [];
    const seen = new Set(merged.map((v) => JSON.stringify(v)));
    for (const v of proposed) {
      const k = JSON.stringify(v);
      if (!seen.has(k)) {
        seen.add(k);
        merged.push(v);
      }
    }
    return merged;
  }
  return proposed;
}

/** 参照の安定性を保つための空配列定数（useEffect の不要な再発火を防ぐ）。 */
export const EMPTY_DIFFS: readonly FieldDiffItem[] = [];
export const EMPTY_UNDO: readonly EntryUndoRecord[] = [];

/** チェックした採用項目群から「変更前 → 変更後」のドライラン差分を組み立てる（T4-41）。 */
export function buildDryRunDiffs(
  items: readonly FieldAdoptItem[],
  currentValueOf: (key: string) => JsonValue | undefined,
): FieldDiffItem[] {
  const out: FieldDiffItem[] = [];
  for (const item of items) {
    const cur = currentValueOf(item.key);
    // コアで拒否される非文字列への追記・オブジェクトへのリスト追加はドライランに含めない。
    if (
      item.mode === "append" &&
      !isEmptyFieldValue(cur) &&
      typeof cur !== "string"
    ) {
      continue;
    }
    if (
      item.mode === "add_unique" &&
      typeof cur === "object" &&
      cur !== null &&
      !Array.isArray(cur)
    ) {
      continue;
    }
    const next = simulateAdoptValue(item.key, item.mode, cur, item.value);
    const before = isEmptyFieldValue(cur) ? null : (cur ?? null);
    const after = isEmptyFieldValue(next) ? null : next;
    if (valuesEqual(before, after)) continue;
    out.push({ key: item.key, before, after });
  }
  return out;
}

/** 設定DBエントリの一括 Undo 1段分（セッション内メモリ保持。T4-40、D096）。 */
export interface EntryUndoRecord {
  readonly id: number;
  readonly entryPath: string;
  readonly label: string;
  readonly changes: readonly FileChange[];
  readonly priorProvenance: readonly PriorFieldProvenance[];
  readonly diffs: readonly FieldDiffItem[];
  readonly snapshotFile: string | null;
  /** 採用直後のファイル全文（直後の手編集で差分が古くなったか判定する）。 */
  readonly postText?: string | null;
  /** 見直しタブで採用時にチェック解除したスロットキー（Undo 時にチェックを戻す）。 */
  readonly overhaulSlotKeys?: readonly string[];
  /** 第1段の案出し等で「採用済み」にした決定キー（Undo 時に印を戻す）。 */
  readonly decisionKeys?: readonly string[];
}

const MAX_UNDO_PER_ENTRY = 15;

export function pushEntryUndo(
  map: Readonly<Record<string, readonly EntryUndoRecord[]>>,
  record: EntryUndoRecord,
): Record<string, readonly EntryUndoRecord[]> {
  const existing = map[record.entryPath] ?? [];
  const next = [...existing, record].slice(-MAX_UNDO_PER_ENTRY);
  return { ...map, [record.entryPath]: next };
}

export function popEntryUndo(
  map: Readonly<Record<string, readonly EntryUndoRecord[]>>,
  entryPath: string,
): {
  readonly popped: EntryUndoRecord | null;
  readonly next: Record<string, readonly EntryUndoRecord[]>;
} {
  const existing = map[entryPath] ?? [];
  if (existing.length === 0) return { popped: null, next: { ...map } };
  const popped = existing[existing.length - 1] ?? null;
  const rest = existing.slice(0, -1);
  if (rest.length === 0) {
    const copy = { ...map };
    delete copy[entryPath];
    return { popped, next: copy };
  }
  return { popped, next: { ...map, [entryPath]: rest } };
}

/** 指定 ID の Undo 記録だけを取り除く（キュー実行中の連打・別操作で意図しない段を消さない）。 */
export function removeEntryUndoById(
  map: Readonly<Record<string, readonly EntryUndoRecord[]>>,
  entryPath: string,
  id: number,
): Record<string, readonly EntryUndoRecord[]> {
  const existing = map[entryPath];
  if (existing === undefined) return { ...map };
  const rest = existing.filter((r) => r.id !== id);
  if (rest.length === existing.length) return { ...map };
  if (rest.length === 0) {
    const copy = { ...map };
    delete copy[entryPath];
    return copy;
  }
  return { ...map, [entryPath]: rest };
}

/** 削除・改名されたエントリパスを状態マップから取り除く（再作成時の古い状態引き継ぎを防ぐ）。 */
export function pruneEntryRecordMap<T>(
  map: Readonly<Record<string, T>>,
  validPaths: ReadonlySet<string>,
): Record<string, T> {
  let changed = false;
  const next: Record<string, T> = {};
  for (const [k, v] of Object.entries(map)) {
    if (validPaths.has(k)) next[k] = v;
    else changed = true;
  }
  return changed ? next : (map as Record<string, T>);
}

/** 影響確認タブの比較ソース解決（参照安定・エントリ不一致ガード付き）。 */
export function resolveImpactDiffs(params: {
  readonly entryPath: string;
  readonly source: "recent" | "dry_run" | "manual";
  readonly dryRunDiffs: readonly FieldDiffItem[] | null;
  readonly lastAdoptDiffs: readonly FieldDiffItem[];
  readonly scopeEntryPath: string | null;
  readonly scopeDiffs: readonly FieldDiffItem[] | null;
}): {
  readonly effectiveSource: "recent" | "dry_run" | "manual";
  readonly explicitDiffs: readonly FieldDiffItem[];
  readonly activeDiffs: readonly FieldDiffItem[];
  readonly waitingScope: boolean;
} {
  const effectiveSource =
    params.source === "dry_run" && params.dryRunDiffs === null
      ? "recent"
      : params.source;
  const explicitDiffs =
    effectiveSource === "dry_run"
      ? (params.dryRunDiffs ?? EMPTY_DIFFS)
      : effectiveSource === "recent"
        ? params.lastAdoptDiffs
        : EMPTY_DIFFS;
  const scopeMatches =
    params.scopeEntryPath !== null &&
    params.scopeEntryPath === params.entryPath;
  const waitingScope =
    effectiveSource === "recent" && explicitDiffs.length === 0 && !scopeMatches;
  const activeDiffs =
    effectiveSource === "manual"
      ? EMPTY_DIFFS
      : explicitDiffs.length > 0
        ? explicitDiffs
        : scopeMatches
          ? (params.scopeDiffs ?? EMPTY_DIFFS)
          : EMPTY_DIFFS;
  return { effectiveSource, explicitDiffs, activeDiffs, waitingScope };
}

/** 影響スキャン指摘の安定したメモ保存キー（絞り込み切替や同行2件でも衝突しない）。 */
export function impactFindingMemoKey(run: number, origIndex: number): string {
  return `imp:${run}:${origIndex}`;
}

// ---- 第3段（T4-41）：影響範囲スキャン ----

/** 影響範囲スキャン（`character_impact_scan`）のリクエスト JSON（T4-41、D096）。 */
export function buildImpactScanRequest(params: {
  readonly entry: string;
  readonly diffs: readonly FieldDiffItem[];
  readonly beforeText?: string | null;
  readonly changeSummary?: string;
  readonly focus?: string;
}): string {
  const summary = params.changeSummary?.trim() ?? "";
  const focus = params.focus?.trim() ?? "";
  return JSON.stringify({
    entry: params.entry,
    diffs: params.diffs,
    before_text:
      params.diffs.length === 0 &&
      params.beforeText !== undefined &&
      params.beforeText !== null &&
      params.beforeText.trim() !== ""
        ? params.beforeText
        : null,
    change_summary: summary === "" ? null : summary,
    focus: focus === "" ? null : focus,
  });
}

export function impactKindLabel(kind: ImpactTargetKind): string {
  switch (kind) {
    case "scene":
      return "シーン";
    case "synopsis":
      return "あらすじ";
    case "character":
      return "キャラ";
    case "relationship":
      return "関係";
    case "foreshadow":
      return "伏線";
    case "entry":
      return "設定";
  }
}

export function impactSeverityLabel(
  severity: ImpactFinding["severity"],
): string {
  switch (severity) {
    case "error":
      return "矛盾";
    case "warning":
      return "要確認";
    case "info":
      return "補足";
  }
}

export type ImpactFilter = "all" | "error" | "scene" | "synopsis" | "bible";

export function filterImpactFindings(
  findings: readonly ImpactFinding[],
  filter: ImpactFilter,
): ImpactFinding[] {
  if (filter === "all") return [...findings];
  if (filter === "error") return findings.filter((f) => f.severity === "error");
  if (filter === "scene") {
    return findings.filter((f) => f.target_kind === "scene");
  }
  if (filter === "synopsis") {
    return findings.filter((f) => f.target_kind === "synopsis");
  }
  return findings.filter(
    (f) =>
      f.target_kind === "character" ||
      f.target_kind === "relationship" ||
      f.target_kind === "foreshadow" ||
      f.target_kind === "entry",
  );
}

function findingLocationLabel(f: ImpactFinding): string | null {
  if (f.file === null) {
    return f.line !== null ? `^${f.line}（未解決）` : null;
  }
  if (f.line !== null) {
    return f.unresolved
      ? `${f.file}（行ID ^${f.line} は未解決・シーン先頭）`
      : `${f.file}（^${f.line}）`;
  }
  return f.unresolved ? `${f.file}（未解決）` : f.file;
}

/** 影響範囲スキャンの指摘1件をアイデアメモ候補へ変換する。 */
export function impactFindingToIdea(
  characterName: string,
  f: ImpactFinding,
): IdeaCandidate {
  const head = `[${impactKindLabel(f.target_kind)} / ${impactSeverityLabel(f.severity)}] ${f.target_label}`;
  const lines = [head];
  const loc = findingLocationLabel(f);
  if (loc !== null) {
    lines.push(`場所：${loc}`);
  }
  lines.push("", f.message);
  if (f.suggestion !== null && f.suggestion.trim() !== "") {
    lines.push("", `直し方のヒント：${f.suggestion.trim()}`);
  }
  return {
    title: `${characterName}変更の影響：${f.target_label}`,
    body: lines.join("\n"),
    tags: ["影響スキャン", characterName],
  };
}

/** 影響範囲スキャンの指摘一覧を1枚のアイデアメモ候補へまとめる。 */
export function impactFindingsBundleToIdea(
  characterName: string,
  findings: readonly ImpactFinding[],
): IdeaCandidate {
  const lines = findings.map((f, i) => {
    const locText = findingLocationLabel(f);
    const loc = locText !== null ? `（${locText}）` : "";
    const fix =
      f.suggestion !== null && f.suggestion.trim() !== ""
        ? `\n   ヒント：${f.suggestion.trim()}`
        : "";
    return `${i + 1}. [${impactKindLabel(f.target_kind)} / ${impactSeverityLabel(f.severity)}] ${f.target_label}${loc}：${f.message}${fix}`;
  });
  return {
    title: `${characterName}の設定変更・影響範囲メモ（${findings.length}件）`,
    body: lines.join("\n"),
    tags: ["影響スキャン", characterName],
  };
}
