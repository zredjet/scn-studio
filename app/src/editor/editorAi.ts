// 本文エディタ右パネルの 1 クリック AI 支援（T5-07、D098）の純粋なデータ変換・インラインパッチ計算。
// React / DOM に依存させずユニットテストで検証する。

/** 選択範囲言い換えの上限文字数（コアの MAX_SELECTION_CHARS と一致）。 */
export const MAX_REPHRASE_SELECTION_CHARS = 4_000;

/** 言い換えの定番方向性チップ。 */
export const REPHRASE_DIRECTIONS: readonly string[] = [
  "簡潔に整える",
  "感情を強める",
  "口語的に柔らかく",
  "余韻を残す",
];

/** 続き提案の定番方向性チップ。 */
export const CONTINUE_DIRECTIONS: readonly string[] = [
  "感情を深める",
  "展開を動かす",
  "会話のテンポを上げる",
  "静かな余韻を置く",
];

const LINE_ID_SUFFIX = /[\t ]+\^([a-z0-9]{4,12})[\t ]*$/;
const ANY_LINE_ID_SUFFIX = /[\t ]+\^[A-Za-z0-9]{3,24}[\t ]*$/;

/** テキスト内の各行の末尾にある行ID（`^` を除く）を出現順・重複除去で抽出する。 */
export function extractLineIds(text: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of text
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    .split("\n")) {
    const m = LINE_ID_SUFFIX.exec(raw);
    const id = m?.[1];
    if (id !== undefined && !seen.has(id)) {
      seen.add(id);
      out.push(id);
    }
  }
  return out;
}

/** 1 行から末尾の行ID（` ^xxxx`）を取り除いて表示用に整える。 */
export function stripLineIdFromLine(line: string): string {
  const m = LINE_ID_SUFFIX.exec(line);
  return m === null ? line : line.slice(0, m.index);
}

/** 1 行から LLM が誤って付けた末尾の行ID（大文字・タブ・不正長含む）を取り除く。 */
export function stripAnyTrailingLineId(line: string): string {
  const m = ANY_LINE_ID_SUFFIX.exec(line);
  return m === null ? line : line.slice(0, m.index);
}

/** シーン見出しやメタ情報区切りなど、本文へそのまま差し込むと構造を壊す行を含むか。 */
export function hasStructuralScnLine(text: string): boolean {
  for (const line of text
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    .split("\n")) {
    const start = line.trimStart();
    if (
      start.startsWith("## ") ||
      start.startsWith("# ") ||
      line.trim() === "---"
    ) {
      return true;
    }
  }
  return false;
}

/**
 * 複数行の選択範囲に「行IDありの本文行」と「行IDなしの未保存本文行」が混在しているか判定する。
 * 空行や `@` 命令・`->` ジャンプ・見出し・`---` は行IDが付かない行として除外する。
 */
export function detectMixedLineIds(text: string): boolean {
  let withId = 0;
  let withoutId = 0;
  for (const raw of text
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    .split("\n")) {
    const trimmed = raw.trim();
    if (
      trimmed === "" ||
      trimmed.startsWith("@") ||
      trimmed.startsWith("->") ||
      trimmed.startsWith("#") ||
      trimmed === "---"
    ) {
      continue;
    }
    if (LINE_ID_SUFFIX.test(raw)) withId += 1;
    else withoutId += 1;
  }
  return withId > 0 && withoutId > 0;
}

/** 選択範囲の言い換え（`rephrase`）用リクエスト JSON を組み立てる。 */
export function buildRephraseSelectionRequest(params: {
  readonly selection: string;
  readonly direction?: string;
}): string {
  const dir = params.direction?.trim() ?? "";
  return JSON.stringify({
    kind: "rephrase_selection",
    selection: params.selection,
    line_ids: extractLineIds(params.selection),
    direction: dir === "" ? null : dir,
  });
}

/** `rephrase_selection` のリクエスト JSON から元の選択本文と対象行ID一覧を読み戻す。 */
export function parseRephraseSelectionRequest(
  request: string | null | undefined,
): {
  readonly selection: string;
  readonly lineIds: readonly string[];
} | null {
  if (request === undefined || request === null || request.trim() === "")
    return null;
  try {
    const parsed: unknown = JSON.parse(request);
    if (typeof parsed !== "object" || parsed === null) return null;
    const obj = parsed as {
      readonly kind?: unknown;
      readonly selection?: unknown;
      readonly line_ids?: unknown;
    };
    if (
      obj.kind !== "rephrase_selection" ||
      typeof obj.selection !== "string"
    ) {
      return null;
    }
    const lineIds = Array.isArray(obj.line_ids)
      ? obj.line_ids.filter((v): v is string => typeof v === "string")
      : [];
    return { selection: obj.selection, lineIds };
  } catch {
    return null;
  }
}

/** カーソル位置の続き 3 方向提案（`continue_scene`）用リクエスト JSON を組み立てる。 */
export function buildContinueSceneRequest(params: {
  readonly beforeCursor: string;
  readonly afterCursor?: string;
  readonly direction?: string;
  readonly count?: number;
}): string {
  const dir = params.direction?.trim() ?? "";
  const after = params.afterCursor ?? "";
  return JSON.stringify({
    before_cursor: params.beforeCursor,
    after_cursor: after.trim() === "" ? null : after,
    direction: dir === "" ? null : dir,
    count: params.count ?? 3,
  });
}

/** `rephrase` の実行結果がエディタ選択範囲の言い換え由来か判定する。 */
export function isRephraseSelectionRequest(
  request: string | null | undefined,
): boolean {
  return parseRephraseSelectionRequest(request) !== null;
}

/**
 * 行の構文種別を判定する（Rust `scn_workspace::proposal::line_kind` と 1 対 1 一致。T6-06、D103）。
 * 台詞と地の文は設定DBが無いと分けられないため同じ `"text"` として扱い、括弧で終わる地の文の誤拒否と
 * コメント・見出し・選択肢・区切り線へのすり替え防止を両立する。
 */
export function inlineLineKind(
  body: string,
): "comment" | "heading" | "jump" | "directive" | "option" | "meta" | "text" {
  const t = body.replace(/^[ \t]+/, "");
  if (t.startsWith("//")) return "comment";
  if (t.startsWith("#")) return "heading";
  if (t.startsWith("->")) return "jump";
  if (t.startsWith("@")) return "directive";
  if (t.startsWith("- ") || t === "-") return "option";
  if (t === "---") return "meta";
  return "text";
}

/**
 * 行IDを持つ 1 行をライブエディタ（CodeMirror `doc` は常に LF 区切り文字数で計算）上で置換する範囲と置換文を計算する。
 * - 行頭の字下げ（半角スペース・タブ）と末尾の ` ^lineId` は必ず維持する。
 * - 空でない `expectedBefore` の一致と、行種別（台詞／地の文／選択肢など）が変わらないことを必須とする（T6-06、D103）。
 * - 戻り値の `cursorPos` は ` ^lineId` の直前を指し、執筆表示で隠し行IDの後ろへカーソルが閉じ込められるのを防ぐ。
 * - 行IDが見つからない・重複・構造破壊行・案が空または改行を含む場合は `null` を返す。
 */
export function applyLineIdInlinePatch(
  docText: string,
  lineId: string,
  after: string,
  expectedBefore?: string | null,
): {
  readonly from: number;
  readonly to: number;
  readonly insert: string;
  readonly cursorPos: number;
} | null {
  const cleanId = lineId.trim().replace(/^\^/, "");
  if (
    cleanId === "" ||
    expectedBefore == null ||
    expectedBefore.trim() === "" ||
    after.includes("\n") ||
    after.includes("\r") ||
    hasStructuralScnLine(after)
  ) {
    return null;
  }
  const cleanAfter = stripAnyTrailingLineId(after).trimEnd();
  if (cleanAfter.trim() === "") return null;

  const lines = docText.split("\n");
  let offset = 0;
  let match: {
    from: number;
    to: number;
    indent: string;
    body: string;
    suffix: string;
  } | null = null;

  for (const line of lines) {
    const m = LINE_ID_SUFFIX.exec(line);
    if (m?.[1] === cleanId) {
      if (match !== null) {
        // 重複した行IDがあるときは誤置換を防ぐため拒否する。
        return null;
      }
      const indentMatch = /^[ \t]*/.exec(line);
      const indent = indentMatch?.[0] ?? "";
      const suffix = line.slice(m.index);
      const body = line.slice(indent.length, m.index).trimEnd();
      match = {
        from: offset,
        to: offset + line.length,
        indent,
        body,
        suffix,
      };
    }
    offset += line.length + 1;
  }

  if (match === null) return null;
  const normExpected = stripAnyTrailingLineId(expectedBefore)
    .replace(/^[ \t]+/, "")
    .trimEnd();
  if (match.body !== normExpected) {
    return null;
  }
  const replacedBody = cleanAfter.replace(/^[ \t]+/, "");
  if (inlineLineKind(match.body) !== inlineLineKind(replacedBody)) {
    return null;
  }
  const head = `${match.indent}${replacedBody}`;
  return {
    from: match.from,
    to: match.to,
    insert: `${head}${match.suffix}`,
    cursorPos: match.from + head.length,
  };
}

/**
 * 行IDを持たない選択範囲（`line === "selection"`）の置換パッチを計算する（LF・CRLF 両対応のため `lines` 配列で返す）。
 * - `expected` が現在の `docText.slice(from, to)` と完全一致すること。
 * - 対象範囲に行IDが含まれていれば安全のため拒否する（行ID行は `applyLineIdInlinePatch` を使う）。
 * - 案から誤混入の末尾行IDを除き、見出しやメタ情報区切りがあれば拒否する。
 * - 先頭の字下げ（全角空白含む）が元の選択範囲にあり案で落ちた場合は補う。
 */
export function buildReplaceRangePatch(
  docText: string,
  from: number,
  to: number,
  expected: string | null,
  after: string,
): {
  readonly from: number;
  readonly to: number;
  readonly lines: readonly string[];
} | null {
  if (
    expected === null ||
    from < 0 ||
    to < from ||
    to > docText.length ||
    docText.slice(from, to) !== expected
  ) {
    return null;
  }
  if (extractLineIds(expected).length > 0) {
    return null;
  }
  const normalized = after
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    .replace(/^\n+|\n+$/g, "");
  if (normalized.trim() === "" || hasStructuralScnLine(normalized)) {
    return null;
  }
  const cleanedLines = normalized.split("\n").map(stripAnyTrailingLineId);
  if (cleanedLines.every((l) => l.trim() === "")) {
    return null;
  }
  const expectedIndent = /^[ \t\u3000]+/.exec(expected)?.[0] ?? "";
  const first = cleanedLines[0] ?? "";
  if (expectedIndent !== "" && !/^[ \t\u3000]/.test(first)) {
    cleanedLines[0] = `${expectedIndent}${first}`;
  }
  return { from, to, lines: cleanedLines };
}

/**
 * ライブカーソル位置 `cursorHead` の行末へ続き候補テキストを差し込むパッチを計算する。
 * - 必ず `cursorHead` が属する行の末尾へ丸めてから挿入し、行や行IDの途中を割らない。
 * - CRLF ファイルでも安全に挿入できるよう `lines` 配列を返す（呼び出し元で `Text.of(lines)` を使う）。
 * - 候補が空または構造破壊行（`## ` / `# ` / `---`）を含む場合は `null` を返す。
 */
export function buildContinuationInsert(
  docText: string,
  cursorHead: number,
  candidateText: string,
): {
  readonly from: number;
  readonly to: number;
  readonly lines: readonly string[];
} | null {
  const normalized = candidateText
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    .replace(/^\n+|\n+$/g, "");
  if (normalized.trim() === "" || hasStructuralScnLine(normalized)) {
    return null;
  }
  const cleanedLines = normalized.split("\n").map(stripAnyTrailingLineId);
  if (cleanedLines.every((l) => l.trim() === "")) {
    return null;
  }
  const clamped = Math.max(0, Math.min(cursorHead, docText.length));
  const nextNl = docText.indexOf("\n", clamped);
  const lineEnd = nextNl === -1 ? docText.length : nextNl;
  const lineStart = docText.lastIndexOf("\n", Math.max(0, lineEnd - 1)) + 1;
  const currentLine = docText.slice(lineStart, lineEnd);
  const lines =
    currentLine.trim() === "" ? cleanedLines : ["", ...cleanedLines];
  return {
    from: lineEnd,
    to: lineEnd,
    lines,
  };
}
