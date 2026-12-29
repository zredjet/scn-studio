// エディタ連動ミニライブステージのライブ本文走査（T5-10、D099）。
// 現在シーンの見出し行からカーソル行までのライブ `.scn` 本文（未保存編集含む）を走査し、
// 背景・立ち絵・BGM・効果・メッセージ枠（話者名・本文・心の声・選択肢）を即座に組み立てる。
// シーン冒頭で省略された背景・立ち絵・BGM は `entryStage`（`inherited === true` のときのみ）から引き継ぐ。

import type {
  AssistData,
  Bracket,
  EntryStage,
  SpriteSlot,
} from "../core/types.ts";

export type MiniStageCharacter = AssistData["characters"][number];
export type MiniStageBracket = Bracket & { readonly style?: string };

export type MiniPosition = "left" | "center" | "right";

export interface MiniMessage {
  readonly kind: "say" | "narrate" | "choice";
  readonly speaker: string | null;
  readonly thought: boolean;
  readonly text: string;
  readonly choices?: readonly string[];
}

export interface MiniStageSnapshot {
  readonly background: string | null;
  readonly sprites: Readonly<Partial<Record<MiniPosition, SpriteSlot>>>;
  readonly bgm: string | null;
  readonly fx: string | null;
  readonly message: MiniMessage | null;
  readonly inherited: boolean;
}

const TRAILING_LINE_ID = /[\t ]+\^[a-z0-9]{4,12}[\t ]*$/;

function stripLineId(line: string): string {
  return line.replace(TRAILING_LINE_ID, "");
}

/** 行頭の半角空白・タブだけを除く（全角空白 `　` は地の文の一部として残す）。 */
function stripAsciiIndent(line: string): string {
  return line.replace(/^[ \t]+/, "");
}

/** 引用符つき引数（`"屋上 夕方"`）と空白区切り引数を安全にトークン化する。 */
function tokenizeArgs(raw: string): string[] {
  const out: string[] = [];
  let i = 0;
  const s = raw.trim();
  while (i < s.length) {
    while (
      i < s.length &&
      (s[i] === " " || s[i] === "\t" || s[i] === "\u3000")
    ) {
      i += 1;
    }
    if (i >= s.length) break;
    if (s[i] === '"' || s[i] === "'") {
      const quote = s[i];
      i += 1;
      let tok = "";
      while (i < s.length && s[i] !== quote) {
        if (s[i] === "\\" && i + 1 < s.length) {
          i += 1;
        }
        tok += s[i] ?? "";
        i += 1;
      }
      if (i < s.length && s[i] === quote) i += 1;
      out.push(tok);
    } else {
      let tok = "";
      while (
        i < s.length &&
        s[i] !== " " &&
        s[i] !== "\t" &&
        s[i] !== "\u3000"
      ) {
        tok += s[i] ?? "";
        i += 1;
      }
      out.push(tok);
    }
  }
  return out;
}

function parsePosition(token: string | undefined): MiniPosition | null {
  if (token === undefined) return null;
  switch (token) {
    case "左":
    case "left":
      return "left";
    case "中":
    case "中央":
    case "center":
      return "center";
    case "右":
    case "right":
      return "right";
    default:
      return null;
  }
}

/** キャラクター名・呼び名・ID を正規 ID へ解決する（未登録なら書かれた名前をそのまま使う）。 */
function resolveCharacterId(
  raw: string,
  characters: readonly MiniStageCharacter[],
): string {
  const matches = characters.filter(
    (c) => c.id === raw || c.name === raw || c.aliases.includes(raw),
  );
  return matches.length === 1 && matches[0] !== undefined ? matches[0].id : raw;
}

/**
 * `.scn` のインライン記法（ルビ・傍点 `《《…》》`・制御命令・エスケープ）をミニステージ表示用へ整える。
 * 仕様書どおり `*x*` は Markdown ではなく地の文字として残し、先頭の全角空白 `　` も保持する。
 */
export function cleanInlineForMiniStage(raw: string): string {
  return raw
    .replace(/\{\{/g, "\uE000")
    .replace(/\}\}/g, "\uE001")
    .replace(/\{[^}]*\}/g, "")
    .replace(/[|｜]《/g, "\uE002")
    .replace(/《《([^》\n]+)》》/g, "$1")
    .replace(/[|｜]([^《\n]+)《[^》\n]+》/g, "$1")
    .replace(/([一-龯々ヶ]+)《[^》\n]+》/g, "$1")
    .replace(/\uE000/g, "{")
    .replace(/\uE001/g, "}")
    .replace(/\uE002/g, "《")
    .replace(/^[ \t]+|[ \t]+$/g, "");
}

/** CodeMirror の UTF-16 オフセット（`\r\n` も 1 改行として数える）から 0 始まりの行番号を求める。 */
export function lineIndexAtUtf16(text: string, utf16Offset: number): number {
  const normalized = text.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  const clamped = Math.max(0, Math.min(utf16Offset, normalized.length));
  let line = 0;
  for (let i = 0; i < clamped; i += 1) {
    if (normalized[i] === "\n") line += 1;
  }
  return line;
}

interface StageState {
  background: string | null;
  sprites: Partial<Record<MiniPosition, SpriteSlot>>;
  bgm: string | null;
}

function cloneStage(stage: StageState): StageState {
  const sprites: Partial<Record<MiniPosition, SpriteSlot>> = {};
  if (stage.sprites.left !== undefined)
    sprites.left = { ...stage.sprites.left };
  if (stage.sprites.center !== undefined) {
    sprites.center = { ...stage.sprites.center };
  }
  if (stage.sprites.right !== undefined) {
    sprites.right = { ...stage.sprites.right };
  }
  return {
    background: stage.background,
    sprites,
    bgm: stage.bgm,
  };
}

type BlockFrame =
  | { readonly kind: "if"; readonly base: StageState }
  | {
      readonly kind: "choice";
      readonly base: StageState;
      readonly prompt: string | null;
      items: string[];
    };

/** 話者表記（`灯` や表示名上書き `灯（？？？）` / `灯(???)`）を検証し、表示名を返す。不正なら null。 */
function parseSpeakerDisplay(raw: string): string | null {
  if (raw === "") return null;
  const override = /^([^\s\u3000（(]+)(?:（([^）\n]+)）|\(([^)\n]+)\))$/.exec(
    raw,
  );
  if (override !== null) {
    const label = override[2] ?? override[3] ?? "";
    return label.trim() === "" ? null : label.trim();
  }
  if (/[\s\u3000]/.test(raw)) return null;
  return raw;
}

/**
 * ライブ本文（未保存編集含む）とカーソル位置からミニライブステージの状態を算出する。
 */
export function computeMiniStage(params: {
  readonly text: string;
  readonly cursorUtf16: number;
  readonly brackets: readonly MiniStageBracket[];
  readonly characters: readonly MiniStageCharacter[];
  readonly entryStage?: EntryStage | null;
}): MiniStageSnapshot {
  const { text, cursorUtf16, brackets, characters, entryStage = null } = params;
  const lines = text.replace(/\r\n/g, "\n").replace(/\r/g, "\n").split("\n");
  const cursorLine = Math.max(
    0,
    Math.min(
      lineIndexAtUtf16(text, cursorUtf16),
      Math.max(0, lines.length - 1),
    ),
  );

  // カーソル行以前の直近のシーン見出し（半角インデント付き `## ` を含む）を探す。
  let sceneStart = 0;
  for (let i = cursorLine; i >= 0; i -= 1) {
    if (/^[ \t]*##[ \t]/.test(lines[i] ?? "")) {
      sceneStart = i + 1;
      break;
    }
  }

  const inherited = entryStage?.inherited === true;
  let stage: StageState = {
    background: inherited ? (entryStage?.background ?? null) : null,
    sprites: {},
    bgm: inherited ? (entryStage?.bgm ?? null) : null,
  };
  if (inherited && entryStage?.sprites.left !== undefined) {
    stage.sprites.left = { ...entryStage.sprites.left };
  }
  if (inherited && entryStage?.sprites.center !== undefined) {
    stage.sprites.center = { ...entryStage.sprites.center };
  }
  if (inherited && entryStage?.sprites.right !== undefined) {
    stage.sprites.right = { ...entryStage.sprites.right };
  }

  let fx: string | null = null;
  let message: MiniMessage | null = null;

  let inMeta = false;
  let metaSeen = false;
  let inRaw = false;
  const blockStack: BlockFrame[] = [];
  let openDialogue: {
    readonly speaker: string | null;
    readonly open: string;
    readonly close: string;
    readonly thought: boolean;
    readonly lines: string[];
  } | null = null;

  const commitOpenDialogue = (closed: boolean) => {
    if (openDialogue === null) return;
    const body = openDialogue.lines.join("\n");
    message = {
      kind: "say",
      speaker: openDialogue.speaker,
      thought: openDialogue.thought,
      text: closed
        ? `${openDialogue.open}${body}${openDialogue.close}`
        : `${openDialogue.open}${body}`,
    };
    if (closed) openDialogue = null;
  };

  for (let i = sceneStart; i <= cursorLine; i += 1) {
    const rawLine = lines[i] ?? "";
    const noId = stripLineId(rawLine);
    const asciiTrimmed = stripAsciiIndent(noId).replace(/[ \t]+$/, "");

    // 複数行台詞の途中なら閉じ括弧まで取り込む。
    if (openDialogue !== null) {
      if (asciiTrimmed.endsWith(openDialogue.close)) {
        const tail = asciiTrimmed.slice(
          0,
          asciiTrimmed.length - openDialogue.close.length,
        );
        openDialogue.lines.push(cleanInlineForMiniStage(tail));
        commitOpenDialogue(true);
      } else {
        openDialogue.lines.push(cleanInlineForMiniStage(asciiTrimmed));
        if (i === cursorLine) commitOpenDialogue(false);
      }
      continue;
    }

    if (asciiTrimmed === "") {
      continue;
    }

    // 見出し直後の `---` メタ情報ブロックを読み飛ばす。
    if (asciiTrimmed === "---") {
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

    if (asciiTrimmed.startsWith("//")) continue;

    if (inRaw) {
      if (asciiTrimmed === "@end") inRaw = false;
      continue;
    }
    if (asciiTrimmed.startsWith("@raw")) {
      inRaw = true;
      continue;
    }

    // 行頭の `\` エスケープは記号行を地の文として強制表示する。
    if (asciiTrimmed.startsWith("\\")) {
      fx = null;
      const escaped = cleanInlineForMiniStage(asciiTrimmed.slice(1));
      if (escaped !== "") {
        message = {
          kind: "narrate",
          speaker: null,
          thought: false,
          text: escaped,
        };
      }
      continue;
    }

    if (asciiTrimmed.startsWith("@")) {
      const rest = asciiTrimmed.slice(1);
      const spaceIdx = rest.search(/[\s\u3000]/);
      const name = spaceIdx < 0 ? rest : rest.slice(0, spaceIdx);
      const argStr = spaceIdx < 0 ? "" : rest.slice(spaceIdx + 1);
      const args = tokenizeArgs(argStr);

      if (name === "背景" || name === "bg") {
        if (args[0] !== undefined && args[0] !== "") {
          stage.background = args[0];
        }
        fx = null;
        continue;
      }
      if (name === "立ち絵" || name === "show") {
        const charRaw = args[0];
        const expr = args[1];
        if (charRaw !== undefined && expr !== undefined) {
          const character = resolveCharacterId(charRaw, characters);
          const was = (Object.keys(stage.sprites) as MiniPosition[]).find(
            (p) => stage.sprites[p]?.character === character,
          );
          const explicitPos = parsePosition(args[2]);
          const pos: MiniPosition = explicitPos ?? was ?? "center";
          if (was !== undefined && was !== pos) {
            delete stage.sprites[was];
          }
          stage.sprites[pos] = { character, expression: expr };
        }
        continue;
      }
      if (name === "退場" || name === "hide") {
        const charRaw = args[0];
        if (charRaw !== undefined) {
          const character = resolveCharacterId(charRaw, characters);
          const was = (Object.keys(stage.sprites) as MiniPosition[]).find(
            (p) => stage.sprites[p]?.character === character,
          );
          if (was !== undefined) delete stage.sprites[was];
        }
        continue;
      }
      if (name === "BGM" || name === "bgm") {
        const first = args[0];
        if (first === "停止" || first === "stop") {
          stage.bgm = null;
        } else if (first !== undefined && first !== "") {
          stage.bgm = first;
        }
        continue;
      }
      if (name === "効果" || name === "fx") {
        fx = i === cursorLine ? (args[0] ?? null) : null;
        continue;
      }
      if (name === "if") {
        blockStack.push({ kind: "if", base: cloneStage(stage) });
        continue;
      }
      if (name === "elif" || name === "else") {
        const top = blockStack.at(-1);
        if (top !== undefined && top.kind === "if") {
          stage = cloneStage(top.base);
        }
        continue;
      }
      if (name === "選択" || name === "choice") {
        const prompt =
          argStr.trim() === "" ? null : cleanInlineForMiniStage(argStr);
        blockStack.push({
          kind: "choice",
          base: cloneStage(stage),
          prompt,
          items: [],
        });
        message = {
          kind: "choice",
          speaker: null,
          thought: false,
          text: prompt ?? "",
          choices: [],
        };
        continue;
      }
      if (name === "end") {
        const popped = blockStack.pop();
        if (popped !== undefined) {
          stage = cloneStage(popped.base);
        }
        continue;
      }
      continue;
    }

    // ジャンプ行・章見出しは舞台を変えない。
    if (asciiTrimmed.startsWith("->") || asciiTrimmed.startsWith("# ")) {
      continue;
    }

    // 選択肢ブロック（最内ブロックが choice）の `- 選択肢文`：兄弟選択肢の開始時は直前の分岐前舞台へ戻す。
    const topBlock = blockStack.at(-1);
    if (topBlock?.kind === "choice" && asciiTrimmed.startsWith("- ")) {
      stage = cloneStage(topBlock.base);
      const optionBody = asciiTrimmed
        .slice(2)
        .replace(/\s+if\s+.+$/, "")
        .replace(/\s*->\s*\S+\s*$/, "")
        .trim();
      const cleaned = cleanInlineForMiniStage(optionBody);
      if (cleaned !== "") {
        topBlock.items = [...topBlock.items, cleaned];
      }
      message = {
        kind: "choice",
        speaker: null,
        thought: false,
        text: topBlock.prompt ?? "",
        choices: topBlock.items,
      };
      continue;
    }

    // 台詞（`<話者><開き括弧>…<閉じ括弧>`・複数行台詞・話者なし心の声括弧）または地の文。
    fx = null;
    let matchedDialogue = false;
    for (const br of brackets) {
      const openIdx = asciiTrimmed.indexOf(br.open);
      if (openIdx < 0) continue;
      const thought = br.style === "thought";
      let speaker: string | null = null;
      if (openIdx === 0) {
        if (!thought) continue;
      } else {
        const parsed = parseSpeakerDisplay(
          asciiTrimmed.slice(0, openIdx).trim(),
        );
        if (parsed === null) continue;
        speaker = parsed;
      }
      const afterOpen = asciiTrimmed.slice(openIdx + br.open.length);
      if (afterOpen.endsWith(br.close)) {
        const inner = afterOpen.slice(0, afterOpen.length - br.close.length);
        const cleaned = cleanInlineForMiniStage(inner);
        message = {
          kind: "say",
          speaker,
          thought,
          text: `${br.open}${cleaned}${br.close}`,
        };
      } else {
        openDialogue = {
          speaker,
          open: br.open,
          close: br.close,
          thought,
          lines: [cleanInlineForMiniStage(afterOpen)],
        };
        if (i === cursorLine) commitOpenDialogue(false);
      }
      matchedDialogue = true;
      break;
    }
    if (!matchedDialogue) {
      const cleaned = cleanInlineForMiniStage(asciiTrimmed);
      if (cleaned !== "") {
        message = {
          kind: "narrate",
          speaker: null,
          thought: false,
          text: cleaned,
        };
      }
    }
  }

  return {
    background: stage.background,
    sprites: stage.sprites,
    bgm: stage.bgm,
    fx,
    message,
    inherited,
  };
}
