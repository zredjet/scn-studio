// 原因別レビュー＆設定改憲のクラスタリング純粋ロジック（Phase 7 Wave 3、T7-06、D106）。
// 行単位に散らばる AI 指摘と決定論的「変化の薄いシーン」を、キャラ・設定エントリ・ルール原因ごとに束ねる。

import type {
  BibleData,
  Entry,
  FieldDef,
  StaticSceneFinding,
} from "../core/types.ts";
import type { FindingRecord } from "./model.ts";

export type CauseCategory =
  | "tone"
  | "setting"
  | "wording"
  | "structure"
  | "plot"
  | "other";

export interface RelatedBibleClause {
  readonly entryPath: string;
  readonly entryId: string;
  readonly entryName: string;
  readonly typeId: string;
  readonly fieldKey: string;
  readonly fieldLabel: string;
  readonly currentValue: string;
  readonly rawFileText: string;
  /** 文字列テキスト項目または `#body` のときだけインライン編集を許可し、list/number/bool 等の型破壊を防ぐ。 */
  readonly editableInline: boolean;
}

export interface CauseGroup {
  readonly id: string;
  readonly category: CauseCategory;
  readonly title: string;
  readonly summary: string;
  readonly findings: readonly FindingRecord[];
  readonly staticScenes: readonly StaticSceneFinding[];
  readonly relatedClause: RelatedBibleClause | null;
  readonly sceneCount: number;
  readonly itemCount: number;
}

const ASCII_TOKEN_RE = /^[A-Za-z0-9_]+$/;
const ASCII_WORD_CHAR_RE = /[A-Za-z0-9_]/;
const CJK_IDEOGRAPH_RE = /[\u4e00-\u9fff]/;

function scalarString(val: unknown): string {
  if (typeof val === "string") return val.trim();
  if (typeof val === "number" || typeof val === "boolean") return String(val);
  if (Array.isArray(val)) {
    return val
      .map((v) => (typeof v === "string" ? v.trim() : ""))
      .filter((s) => s !== "")
      .join("・");
  }
  return "";
}

function entryDisplayName(entry: Entry): string {
  const name = scalarString(entry.fields.name);
  return name !== "" ? name : entry.id;
}

interface EntryNeedle {
  readonly entry: Entry;
  readonly text: string;
  readonly needle: string;
  readonly isAsciiId: boolean;
  readonly isChar: boolean;
}

function needleMatchesMessage(
  message: string,
  needle: string,
  isAsciiId: boolean,
): boolean {
  let start = 0;
  while (start < message.length) {
    const idx = message.indexOf(needle, start);
    if (idx < 0) return false;
    const prev = idx > 0 ? (message[idx - 1] ?? "") : "";
    const next = message[idx + needle.length] ?? "";
    if (isAsciiId) {
      if (!ASCII_WORD_CHAR_RE.test(prev) && !ASCII_WORD_CHAR_RE.test(next)) {
        return true;
      }
    } else if (needle.length === 1 && CJK_IDEOGRAPH_RE.test(needle)) {
      // 1 文字の漢字名（例：「灯」）は前後が漢字で熟語の一部になっている場合（例：「街灯」「灯台」）を誤一致させない。
      if (!CJK_IDEOGRAPH_RE.test(prev) && !CJK_IDEOGRAPH_RE.test(next)) {
        return true;
      }
    } else {
      return true;
    }
    start = idx + 1;
  }
  return false;
}

/**
 * 全エントリ横断で最長一致（同点時は曖昧回避のため null）を使って根拠エントリを特定する。
 */
function matchBibleEntry(
  message: string,
  bible: BibleData | null,
  preferCharacter: boolean,
): { readonly entry: Entry; readonly text: string } | null {
  if (bible === null) return null;
  const charType = bible.character_type;
  const candidates: EntryNeedle[] = [];

  for (const file of bible.files) {
    if (file.entry === null || file.text === null) continue;
    const entry = file.entry;
    const fileText = file.text;
    const isChar = entry.type_id === charType;
    const seen = new Set<string>();
    const pushNeedle = (raw: string, isAsciiId: boolean) => {
      const n = raw.trim();
      if (n === "" || seen.has(n)) return;
      if (isAsciiId && n.length < 2) return;
      seen.add(n);
      candidates.push({ entry, text: fileText, needle: n, isAsciiId, isChar });
    };
    const name = scalarString(entry.fields.name);
    if (name !== "") pushNeedle(name, ASCII_TOKEN_RE.test(name));
    if (entry.id.length >= 2)
      pushNeedle(entry.id, ASCII_TOKEN_RE.test(entry.id));
    const aliases = entry.fields.aliases;
    if (Array.isArray(aliases)) {
      for (const a of aliases) {
        if (typeof a === "string" && a.trim() !== "") {
          pushNeedle(a.trim(), ASCII_TOKEN_RE.test(a.trim()));
        }
      }
    }
  }

  candidates.sort((a, b) => {
    if (preferCharacter && a.isChar !== b.isChar) {
      return a.isChar ? -1 : 1;
    }
    return b.needle.length - a.needle.length;
  });

  let bestScore: readonly [number, number] | null = null;
  let bestEntry: { readonly entry: Entry; readonly text: string } | null = null;
  let tied = false;

  for (const cand of candidates) {
    if (!needleMatchesMessage(message, cand.needle, cand.isAsciiId)) continue;
    const priority = preferCharacter && cand.isChar ? 1 : 0;
    const score = [priority, cand.needle.length] as const;
    if (bestScore === null) {
      bestScore = score;
      bestEntry = { entry: cand.entry, text: cand.text };
    } else if (score[0] === bestScore[0] && score[1] === bestScore[1]) {
      if (bestEntry?.entry.path !== cand.entry.path) {
        tied = true;
      }
    } else {
      // ソート済みなのでこれ以降は必ず低スコア。
      break;
    }
  }

  return tied ? null : bestEntry;
}

function isInlineEditableField(
  fieldDef: FieldDef | undefined,
  rawValue: unknown,
): boolean {
  if (fieldDef !== undefined) {
    return fieldDef.kind.kind === "text" || fieldDef.kind.kind === "longtext";
  }
  return (
    rawValue === undefined || rawValue === null || typeof rawValue === "string"
  );
}

function pickClause(
  matched: { readonly entry: Entry; readonly text: string },
  category: CauseCategory,
  message: string,
  bible: BibleData | null,
): RelatedBibleClause {
  const { entry, text } = matched;
  const typeDef = bible?.types.find((t) => t.id === entry.type_id);
  const fieldDefOf = (key: string) =>
    typeDef?.fields.find((f) => f.key === key);
  const labelOf = (key: string, fallback: string) =>
    fieldDefOf(key)?.label ?? fallback;

  if (category === "tone") {
    // 口調指摘はテキスト項目（口調メモ・一人称）を優先する（list<text> の catchphrase を文字列破壊しない）。
    for (const key of ["speech", "first_person"]) {
      const def = fieldDefOf(key);
      const rawVal = entry.fields[key];
      if (!isInlineEditableField(def, rawVal)) continue;
      const val = scalarString(rawVal);
      if (val !== "" || def !== undefined) {
        return {
          entryPath: entry.path,
          entryId: entry.id,
          entryName: entryDisplayName(entry),
          typeId: entry.type_id,
          fieldKey: key,
          fieldLabel: labelOf(key, key),
          currentValue: val,
          rawFileText: text,
          editableInline: true,
        };
      }
    }
  } else if (category === "setting") {
    // 設定指摘は、指摘文が言及している項目（ラベルまたはキー）が編集可能なテキスト項目なら優先する。
    const mentioned = typeDef?.fields.find(
      (f) =>
        f.key !== "name" &&
        (message.includes(f.label) ||
          (f.key.length >= 3 && message.includes(f.key))),
    );
    if (mentioned !== undefined) {
      const rawVal = entry.fields[mentioned.key];
      const editable = isInlineEditableField(mentioned, rawVal);
      return {
        entryPath: entry.path,
        entryId: entry.id,
        entryName: entryDisplayName(entry),
        typeId: entry.type_id,
        fieldKey: mentioned.key,
        fieldLabel: mentioned.label,
        currentValue: scalarString(rawVal),
        rawFileText: text,
        editableInline: editable,
      };
    }
    // 組み込み character.yaml のキー（want / conflict / speech）に一致する本文以外が設定されている場合は参照のみか本文へフォールバック。
    if (entry.body.trim() !== "") {
      return {
        entryPath: entry.path,
        entryId: entry.id,
        entryName: entryDisplayName(entry),
        typeId: entry.type_id,
        fieldKey: "#body",
        fieldLabel: "設定本文",
        currentValue: entry.body.trim(),
        rawFileText: text,
        editableInline: true,
      };
    }
    for (const key of ["want", "conflict", "speech"]) {
      const def = fieldDefOf(key);
      const rawVal = entry.fields[key];
      const val = scalarString(rawVal);
      if (val !== "" && isInlineEditableField(def, rawVal)) {
        return {
          entryPath: entry.path,
          entryId: entry.id,
          entryName: entryDisplayName(entry),
          typeId: entry.type_id,
          fieldKey: key,
          fieldLabel: labelOf(key, key),
          currentValue: val,
          rawFileText: text,
          editableInline: true,
        };
      }
    }
  }

  return {
    entryPath: entry.path,
    entryId: entry.id,
    entryName: entryDisplayName(entry),
    typeId: entry.type_id,
    fieldKey: "#body",
    fieldLabel: "設定本文",
    currentValue: entry.body.trim(),
    rawFileText: text,
    editableInline: true,
  };
}

function categoryOfTask(taskId: string): CauseCategory {
  if (taskId === "tone_check") return "tone";
  if (taskId === "setting_check") return "setting";
  if (taskId === "wording_check") return "wording";
  if (taskId === "thin_branches") return "structure";
  if (taskId === "plot_review") return "plot";
  return "other";
}

/**
 * AI 指摘群と決定論的「変化の薄いシーン」を原因単位のグループへまとめる。
 */
export function buildCauseGroups(
  findings: readonly FindingRecord[],
  staticScenes: readonly StaticSceneFinding[],
  bible: BibleData | null,
): readonly CauseGroup[] {
  const buckets = new Map<
    string,
    {
      category: CauseCategory;
      title: string;
      summary: string;
      findings: FindingRecord[];
      staticScenes: StaticSceneFinding[];
      relatedClause: RelatedBibleClause | null;
    }
  >();

  for (const record of findings) {
    const category = categoryOfTask(record.task);
    const matched = matchBibleEntry(
      record.finding.message,
      bible,
      category === "tone",
    );

    let key: string;
    let title: string;
    let summary: string;
    let clause: RelatedBibleClause | null = null;

    if (matched !== null && (category === "tone" || category === "setting")) {
      const name = entryDisplayName(matched.entry);
      key = `${category}:entry:${matched.entry.path}`;
      title =
        category === "tone"
          ? `${name} の口調・語尾の揺れ`
          : `${name} に関する設定との食い違い`;
      summary =
        category === "tone"
          ? "口調メモに沿うよう本文を直すか、意図的な変化として設定DBの口調メモを更新します。"
          : "設定DBの記述に合わせて本文を直すか、新しい展開に合わせて設定DBを更新します。";
      clause = pickClause(matched, category, record.finding.message, bible);
    } else if (category === "wording") {
      key = "wording:all";
      title = "表記ゆれ・一人称・用語の統一";
      summary = "用語・表記のルールに合わせて該当行を揃えます。";
    } else if (category === "structure") {
      key = "structure:change";
      title = "展開・分岐の変化不足";
      summary = "選択肢や展開の変化が薄い箇所を強化します。";
    } else if (category === "plot") {
      key = "plot:all";
      title = "プロット構成・伏線の整合";
      summary = "ルート配分・伏線の順序・あらすじとの整合を見直します。";
    } else {
      key = `task:${record.task}`;
      title = record.taskName || record.task;
      summary = "同じタスクからの指摘をまとめて確認します。";
    }

    const bucket = buckets.get(key) ?? {
      category,
      title,
      summary,
      findings: [],
      staticScenes: [],
      relatedClause: clause,
    };
    if (bucket.relatedClause === null && clause !== null) {
      bucket.relatedClause = clause;
    }
    bucket.findings.push(record);
    buckets.set(key, bucket);
  }

  if (staticScenes.length > 0) {
    const key = "structure:change";
    const bucket = buckets.get(key) ?? {
      category: "structure" as CauseCategory,
      title: "展開・分岐の変化不足",
      summary:
        "選択肢・変数変化・条件分岐・伏線のいずれも無いシーンです。関係や情報の変化があるか確認します。",
      findings: [],
      staticScenes: [],
      relatedClause: null,
    };
    bucket.staticScenes.push(...staticScenes);
    buckets.set(key, bucket);
  }

  const groups: CauseGroup[] = [];
  for (const [id, b] of buckets) {
    const sceneSet = new Set<string>();
    for (const f of b.findings) {
      if (f.finding.scene !== null) sceneSet.add(f.finding.scene);
      else if (f.target !== null) sceneSet.add(f.target);
    }
    for (const s of b.staticScenes) {
      sceneSet.add(s.scene_id);
    }
    groups.push({
      id,
      category: b.category,
      title: b.title,
      summary: b.summary,
      findings: b.findings,
      staticScenes: b.staticScenes,
      relatedClause: b.relatedClause,
      sceneCount: sceneSet.size,
      itemCount: b.findings.length + b.staticScenes.length,
    });
  }

  return groups.sort(
    (a, b) => b.itemCount - a.itemCount || a.title.localeCompare(b.title, "ja"),
  );
}
