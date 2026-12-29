// 実制作支援の純粋補助ロジック（行コメント・多言語翻訳・収録ボイス・台本絞り込み。T5-15、D101）。

import { PositionMap } from "../core/position.ts";
import type {
  AssistData,
  Bracket,
  LineComment,
  SceneSummary,
  ScriptRow,
} from "../core/types.ts";
import { trailingLineId } from "./provenance.ts";

/** カーソル行のメタ情報（行ID・話者・原文・行番号・バイト位置）。 */
export interface CursorLineInfo {
  readonly lineId: string | null;
  readonly lineText: string;
  readonly speakerId: string | null;
  readonly speakerName: string | null;
  readonly lineNumber: number;
  readonly byteOffset: number;
}

/** シーン内のコメント付き行一覧の 1 項目。 */
export interface SceneCommentItem {
  readonly lineId: string;
  readonly comment: LineComment;
  readonly lineNumber: number;
  readonly byteOffset: number;
  readonly snippet: string;
}

/** 台本プレビューのキャラクター絞り込み候補。 */
export interface ScriptCharacterOption {
  readonly id: string;
  readonly label: string;
  readonly count: number;
}

const TRAILING_ID_RE = / \^([0-9a-z]{4,12})[ \t]*$/;

/** 行末の ` ^lineId` を除いた表示用テキストを返す。 */
export function stripTrailingLineId(line: string): string {
  return line.replace(TRAILING_ID_RE, "");
}

const DEFAULT_BRACKETS: readonly Bracket[] = [
  { open: "「", close: "」" },
  { open: "（", close: "）" },
  { open: "『", close: "』" },
];

/** 行頭の半角空白・タブと行末の半角空白・タブだけを除く（全角空白 `　` は地の文の一部として残す）。 */
function trimAsciiSpaces(line: string): string {
  return line.replace(/^[ \t]+/, "").replace(/[ \t]+$/, "");
}

/** 話者表記（`灯`・`灯（？？？）`・`灯(???)`・`灯[表示名]`）から基底話者名を抽出する。地の文や不正な形なら null。 */
function parseSpeakerBase(raw: string): string | null {
  if (raw.length === 0) return null;
  const override =
    /^([^\s\u3000[（(。、！？…―「」『』]+)(?:（([^）\n]+)）|\(([^)\n]+)\)|\[([^\]\n]+)\])$/.exec(
      raw,
    );
  if (override !== null) {
    const base = override[1] ?? "";
    const label = (override[2] ?? override[3] ?? override[4] ?? "").trim();
    return base.length > 0 && label.length > 0 ? base : null;
  }
  if (/[\s\u3000。、！？…―「」『』[\]（()）]/.test(raw)) {
    return null;
  }
  return raw;
}

interface ParsedDialogueStart {
  readonly speakerId: string;
  readonly speakerName: string;
  readonly closedOnSameLine: boolean;
  readonly close: string;
}

function parseDialogueStart(
  lineWithoutId: string,
  brackets: readonly Bracket[],
  characters: AssistData["characters"],
): ParsedDialogueStart | null {
  const trimmed = trimAsciiSpaces(lineWithoutId);
  if (
    trimmed.length === 0 ||
    trimmed.startsWith("#") ||
    trimmed.startsWith("@") ||
    trimmed.startsWith("//") ||
    trimmed.startsWith("\\") ||
    trimmed.startsWith("- ") ||
    trimmed.startsWith("->") ||
    trimmed === "---"
  ) {
    return null;
  }
  const bracketList = brackets.length > 0 ? brackets : DEFAULT_BRACKETS;
  let earliestIdx = -1;
  let matchedBracket: Bracket | null = null;
  for (const br of bracketList) {
    if (br.open.length === 0) continue;
    const idx = trimmed.indexOf(br.open);
    if (idx > 0 && (earliestIdx === -1 || idx < earliestIdx)) {
      earliestIdx = idx;
      matchedBracket = br;
    }
  }
  if (earliestIdx <= 0 || matchedBracket === null) return null;
  const rawSpeaker = trimAsciiSpaces(trimmed.slice(0, earliestIdx));
  const base = parseSpeakerBase(rawSpeaker);
  if (base === null) return null;
  const matched = characters.find(
    (c) =>
      c.id === rawSpeaker ||
      c.name === rawSpeaker ||
      c.aliases.includes(rawSpeaker) ||
      c.id === base ||
      c.name === base ||
      c.aliases.includes(base),
  );
  const afterOpen = trimmed.slice(earliestIdx + matchedBracket.open.length);
  const closeIdx =
    matchedBracket.close.length > 0
      ? afterOpen.indexOf(matchedBracket.close)
      : -1;
  const closedOnSameLine =
    matchedBracket.close.length > 0 && afterOpen.endsWith(matchedBracket.close);
  // 閉じ括弧の後ろに地の文が続く行（例：彼は「こんにちは」と言った。）は台詞ではなく地の文。
  if (closeIdx !== -1 && !closedOnSameLine) {
    return null;
  }
  return {
    speakerId: matched !== undefined ? matched.id : base,
    speakerName: matched !== undefined ? matched.name : rawSpeaker,
    closedOnSameLine,
    close: matchedBracket.close,
  };
}

/** 台詞行から話者表記と括弧を切り出す。話者名をキャラクター一覧から ID へ解決する。 */
export function detectDialogueSpeaker(
  lineWithoutId: string,
  brackets: readonly Bracket[],
  characters: AssistData["characters"],
): { readonly speakerId: string; readonly speakerName: string } | null {
  const parsed = parseDialogueStart(lineWithoutId, brackets, characters);
  if (parsed === null) return null;
  return { speakerId: parsed.speakerId, speakerName: parsed.speakerName };
}

/** 本文とカーソル UTF-16 オフセット（CodeMirror 座標：`\r\n` を 1 単位として数える）から現在行の情報を求める。 */
export function parseCursorLineInfo(
  text: string,
  cursorUtf16: number,
  brackets: readonly Bracket[],
  characters: AssistData["characters"],
): CursorLineInfo | null {
  if (text.length === 0) return null;
  const norm = text.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const safePos = Math.max(0, Math.min(cursorUtf16, norm.length));
  const lineStart = safePos === 0 ? 0 : norm.lastIndexOf("\n", safePos - 1) + 1;
  const nextNl = norm.indexOf("\n", safePos);
  const lineEnd = nextNl === -1 ? norm.length : nextNl;
  const rawLine = norm.slice(lineStart, lineEnd);
  const lineId = trailingLineId(rawLine) ?? null;
  const lineText = stripTrailingLineId(rawLine).trim();

  let lineNumber = 1;
  for (let i = 0; i < lineStart; i++) {
    if (norm.charCodeAt(i) === 10) lineNumber += 1;
  }

  // シーン先頭からカーソル行まで走査し、メタ情報・@raw 内を除外しつつ複数行台詞の話者も解決する。
  const lines = norm.split("\n");
  const cursorIdx = lineNumber - 1;
  let sceneStart = 0;
  for (let i = cursorIdx; i >= 0; i -= 1) {
    if (/^[ \t]*##[ \t]/.test(lines[i] ?? "")) {
      sceneStart = i + 1;
      break;
    }
  }
  let inMeta = false;
  let metaSeen = false;
  let inRaw = false;
  let openSpeaker: {
    readonly speakerId: string;
    readonly speakerName: string;
    readonly close: string;
  } | null = null;
  let resolvedSpeaker: {
    readonly speakerId: string;
    readonly speakerName: string;
  } | null = null;

  for (let i = sceneStart; i <= cursorIdx; i += 1) {
    const noId = stripTrailingLineId(lines[i] ?? "");
    const trimmed = trimAsciiSpaces(noId);
    if (openSpeaker !== null) {
      if (i === cursorIdx) {
        resolvedSpeaker = {
          speakerId: openSpeaker.speakerId,
          speakerName: openSpeaker.speakerName,
        };
      }
      if (openSpeaker.close.length > 0 && trimmed.endsWith(openSpeaker.close)) {
        openSpeaker = null;
      }
      continue;
    }
    if (trimmed.length === 0) continue;
    if (trimmed === "---") {
      if (!inMeta && !metaSeen) {
        inMeta = true;
        metaSeen = true;
        continue;
      }
      if (inMeta) {
        inMeta = false;
        continue;
      }
    }
    if (inMeta) continue;
    metaSeen = true;
    if (trimmed.startsWith("//")) continue;
    if (inRaw) {
      if (trimmed === "@end") inRaw = false;
      continue;
    }
    if (trimmed.startsWith("@raw")) {
      inRaw = true;
      continue;
    }
    const started = parseDialogueStart(noId, brackets, characters);
    if (started !== null) {
      if (i === cursorIdx) {
        resolvedSpeaker = {
          speakerId: started.speakerId,
          speakerName: started.speakerName,
        };
      }
      if (!started.closedOnSameLine) {
        openSpeaker = {
          speakerId: started.speakerId,
          speakerName: started.speakerName,
          close: started.close,
        };
      }
    }
  }

  const posMap = new PositionMap(text);
  const byteOffset = posMap.utf16ToByte(lineStart);
  return {
    lineId,
    lineText,
    speakerId: resolvedSpeaker?.speakerId ?? null,
    speakerName: resolvedSpeaker?.speakerName ?? null,
    lineNumber,
    byteOffset,
  };
}

/** 現在のシーン（無ければファイル全体）にあるコメント付き行を出現順で集める。 */
export function collectSceneComments(
  text: string,
  scene: SceneSummary | null,
  comments: Readonly<Record<string, LineComment>>,
): SceneCommentItem[] {
  const keys = Object.keys(comments);
  if (keys.length === 0 || text.length === 0) return [];
  const norm = text.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const posMap = new PositionMap(text);
  const rangeStart =
    scene === null
      ? 0
      : posMap.byteToUtf16(Math.min(scene.span[0], posMap.byteLength));
  const rangeEnd =
    scene === null
      ? norm.length
      : posMap.byteToUtf16(Math.min(scene.span[1], posMap.byteLength));

  const out: SceneCommentItem[] = [];
  let offset = 0;
  let lineNumber = 1;
  while (offset <= norm.length) {
    const nextNl = norm.indexOf("\n", offset);
    const end = nextNl === -1 ? norm.length : nextNl;
    if (offset >= rangeStart && offset < rangeEnd) {
      const rawLine = norm.slice(offset, end);
      const id = trailingLineId(rawLine);
      if (id !== undefined) {
        const comment = comments[id];
        if (comment !== undefined) {
          const clean = stripTrailingLineId(rawLine).trim();
          const snippet = clean.length > 36 ? `${clean.slice(0, 36)}…` : clean;
          out.push({
            lineId: id,
            comment,
            lineNumber,
            byteOffset: posMap.utf16ToByte(offset),
            snippet,
          });
        }
      }
    }
    if (nextNl === -1) break;
    offset = nextNl + 1;
    lineNumber += 1;
  }
  return out;
}

/** コメント 1 件の短い要約表示（ツールチップや一覧用）。 */
export function commentSummaryText(comment: LineComment): string {
  const kind = comment.kind?.trim() ?? "";
  return kind.length > 0 ? `[${kind}] ${comment.text}` : comment.text;
}

/** 翻訳進捗のパーセンテージ（整数 0〜100）。 */
export function translationPercent(translated: number, total: number): number {
  if (total <= 0) return 0;
  return Math.min(100, Math.round((translated / total) * 100));
}

/** 台本データからキャラクター絞り込み候補を登場順で抽出する。 */
export function uniqueScriptCharacters(
  rows: readonly ScriptRow[],
): ScriptCharacterOption[] {
  const order: string[] = [];
  const map = new Map<string, { label: string; count: number }>();
  for (const row of rows) {
    const baseLabel = row.character.split("（", 1)[0] ?? row.character;
    const id =
      row.speaker_id !== undefined && row.speaker_id !== ""
        ? row.speaker_id
        : baseLabel;
    const existing = map.get(id);
    if (existing === undefined) {
      order.push(id);
      map.set(id, { label: baseLabel, count: 1 });
    } else {
      existing.count += 1;
    }
  }
  return order.map((id) => {
    const info = map.get(id);
    return {
      id,
      label: info?.label ?? id,
      count: info?.count ?? 0,
    };
  });
}

/** 出力画面の台本プレビュー表へキャラ絞り込み・再収録候補フィルタを適用する。 */
export function filterScriptPreviewRows(
  rows: readonly ScriptRow[],
  selectedCharacters: ReadonlySet<string>,
  retakesOnly: boolean,
): ScriptRow[] {
  return rows.filter((row) => {
    if (selectedCharacters.size > 0) {
      const baseLabel = row.character.split("（", 1)[0] ?? row.character;
      const key =
        row.speaker_id !== undefined && row.speaker_id !== ""
          ? row.speaker_id
          : baseLabel;
      if (
        !selectedCharacters.has(key) &&
        !selectedCharacters.has(baseLabel) &&
        !selectedCharacters.has(row.character)
      ) {
        return false;
      }
    }
    if (retakesOnly && (row.retake === null || row.retake === undefined)) {
      return false;
    }
    return true;
  });
}

/** 絞り込み（キャラ・再収録候補のみ・AI下書き除外）が有効なときは収録基準（baseline）の更新を禁止する。 */
export function isBaselineBlockedByFilter(
  selectedCharacters: ReadonlySet<string>,
  retakesOnly: boolean,
  aiDrafts = true,
): boolean {
  return selectedCharacters.size > 0 || retakesOnly || !aiDrafts;
}

/** ADV プレビューのボイス検索キー（`<speaker>_<lineId>`）を作る。 */
export function previewVoiceKey(
  speaker: string,
  lineId: string | null,
): string | null {
  if (lineId === null || lineId === "" || speaker === "") return null;
  return `${speaker}_${lineId}`;
}
