// 実制作支援（行コメント・多言語翻訳・収録ボイス・台本絞り込み・外部 notes 監視）の単体テスト（T5-15）。

import assert from "node:assert/strict";
import { test } from "node:test";
import { applyWorkspaceChanges } from "../src/app/helpers.ts";
import type {
  AssistData,
  Bracket,
  LineComment,
  SceneSummary,
  ScriptRow,
} from "../src/core/types.ts";
import {
  collectSceneComments,
  commentSummaryText,
  detectDialogueSpeaker,
  filterScriptPreviewRows,
  isBaselineBlockedByFilter,
  parseCursorLineInfo,
  previewVoiceKey,
  stripTrailingLineId,
  translationPercent,
  uniqueScriptCharacters,
} from "../src/editor/production.ts";

const BRACKETS: readonly Bracket[] = [
  { open: "「", close: "」" },
  { open: "（", close: "）" },
];

const CHARS: AssistData["characters"] = [
  { id: "akari", name: "灯", aliases: ["あかり"] },
  { id: "ren", name: "蓮", aliases: [] },
];

test("カーソル行の行ID・話者・原文・バイト位置を正しく解析する", () => {
  const text = "## 放課後 #s010\n灯「また明日ね」 ^k3f9\n夕日が差す。 ^m8p2\n";
  const line2Offset = text.indexOf("灯「また明日ね」");
  const info = parseCursorLineInfo(text, line2Offset + 2, BRACKETS, CHARS);
  assert.ok(info !== null);
  assert.equal(info.lineId, "k3f9");
  assert.equal(info.speakerId, "akari");
  assert.equal(info.speakerName, "灯");
  assert.equal(info.lineText, "灯「また明日ね」");
  assert.equal(info.lineNumber, 2);
  assert.equal(
    info.byteOffset,
    new TextEncoder().encode("## 放課後 #s010\n").length,
  );

  const line3Offset = text.indexOf("夕日が差す");
  const narr = parseCursorLineInfo(text, line3Offset, BRACKETS, CHARS);
  assert.ok(narr !== null);
  assert.equal(narr.lineId, "m8p2");
  assert.equal(narr.speakerId, null);
  assert.equal(narr.lineNumber, 3);
});

test("別名や表示名指定の話者もキャラクターIDへ解決する", () => {
  assert.deepEqual(
    detectDialogueSpeaker("あかり「おはよう」", BRACKETS, CHARS),
    {
      speakerId: "akari",
      speakerName: "灯",
    },
  );
  assert.deepEqual(
    detectDialogueSpeaker("灯[？？？]「誰？」", BRACKETS, CHARS),
    {
      speakerId: "akari",
      speakerName: "灯",
    },
  );
  assert.equal(detectDialogueSpeaker("@背景 教室", BRACKETS, CHARS), null);
  assert.equal(
    stripTrailingLineId("灯「こんにちは」 ^abcd"),
    "灯「こんにちは」",
  );
});

test("シーン範囲内の行コメントだけを出現順で抽出し要約する", () => {
  const s1 = "## scene1 #s010\n灯「台詞1」 ^aaaa\n";
  const s2 = "## scene2 #s020\n蓮「台詞2」 ^bbbb\n";
  const text = s1 + s2;
  const enc = new TextEncoder();
  const s1Bytes = enc.encode(s1).length;
  const totalBytes = enc.encode(text).length;
  const scene2: SceneSummary = {
    id: "s020",
    title: "scene2",
    file: "story/ch01.scn",
    span: [s1Bytes, totalBytes],
    meta: { summary: null, status: null, route: null, tags: [], extra: {} },
    is_stub: false,
    chars: 5,
    choices: 0,
  };
  const comments: Record<string, LineComment> = {
    aaaa: { text: "明るめに", kind: "演出" },
    bbbb: { text: "息を呑む間を入れる", kind: "収録" },
  };
  const list = collectSceneComments(text, scene2, comments);
  assert.equal(list.length, 1);
  assert.equal(list[0]?.lineId, "bbbb");
  assert.equal(list[0]?.lineNumber, 4);
  assert.equal(
    commentSummaryText({ text: "息を呑む間を入れる", kind: "収録" }),
    "[収録] 息を呑む間を入れる",
  );
  assert.equal(commentSummaryText({ text: "単体メモ" }), "単体メモ");
});

test("台本のキャラ絞り込み・再収録候補フィルタ・基準更新ガードが正しく動く", () => {
  const rows: ScriptRow[] = [
    {
      line_id: "aaaa",
      scene: "s010",
      character: "灯",
      speaker_id: "akari",
      text: "台詞1",
      narration: "",
      voice: "akari_aaaa",
      voice_file: "/proj/assets/voice/akari_aaaa.wav",
      note: "再収録候補",
      retake: "changed",
    },
    {
      line_id: "bbbb",
      scene: "s010",
      character: "蓮",
      speaker_id: "ren",
      text: "台詞2",
      narration: "",
      voice: "ren_bbbb",
      voice_file: null,
      note: "",
      retake: null,
    },
    {
      line_id: "cccc",
      scene: "s020",
      character: "灯（？？？として）",
      speaker_id: "akari",
      text: "台詞3",
      narration: "",
      voice: "akari_cccc",
      voice_file: null,
      note: "追加",
      retake: "added",
    },
  ];

  const chars = uniqueScriptCharacters(rows);
  assert.deepEqual(chars, [
    { id: "akari", label: "灯", count: 2 },
    { id: "ren", label: "蓮", count: 1 },
  ]);

  const onlyAkari = filterScriptPreviewRows(rows, new Set(["akari"]), false);
  assert.deepEqual(
    onlyAkari.map((r) => r.line_id),
    ["aaaa", "cccc"],
  );

  const onlyRetakes = filterScriptPreviewRows(rows, new Set(), true);
  assert.deepEqual(
    onlyRetakes.map((r) => r.line_id),
    ["aaaa", "cccc"],
  );

  const renRetakes = filterScriptPreviewRows(rows, new Set(["ren"]), true);
  assert.equal(renRetakes.length, 0);

  assert.equal(isBaselineBlockedByFilter(new Set(), false), false);
  assert.equal(isBaselineBlockedByFilter(new Set(["akari"]), false), true);
  assert.equal(isBaselineBlockedByFilter(new Set(), true), true);
  assert.equal(isBaselineBlockedByFilter(new Set(), false, false), true);
  assert.equal(translationPercent(3, 4), 75);
  assert.equal(translationPercent(0, 0), 0);
  assert.equal(previewVoiceKey("akari", "k3f9"), "akari_k3f9");
  assert.equal(previewVoiceKey("akari", null), null);
});

test("workspace-changed の notes イベントで notesChanged が立つ", () => {
  const res = applyWorkspaceChanges(
    {
      files: ["story/ch01.scn"],
      currentFile: "story/ch01.scn",
      dirty: new Set(),
      conflicts: new Map(),
    },
    { changes: [{ kind: "notes" }] },
    { buffers: new Map(), saved: new Map(), mergeBases: new Map() },
  );
  assert.equal(res.notesChanged, true);
  assert.deepEqual(res.changed, ["メモ・翻訳"]);
});

test("CRLF 本文でもカーソル行解析とシーンコメント収集の行番号・バイト位置がずれない", () => {
  const s1 = "## scene1 #s010\r\n灯「一行目」 ^aaaa\r\n";
  const s2 = "## scene2 #s020\r\n蓮「二行目」 ^bbbb\r\n";
  const text = s1 + s2;
  const norm = text.replace(/\r\n/g, "\n");
  const enc = new TextEncoder();

  // CodeMirror 座標（\r\n = 1 単位）で 4 行目「蓮「二行目」 ^bbbb」を指す。
  const cmOffset = norm.indexOf("蓮「二行目」");
  const info = parseCursorLineInfo(text, cmOffset + 1, BRACKETS, CHARS);
  assert.ok(info !== null);
  assert.equal(info.lineId, "bbbb");
  assert.equal(info.speakerId, "ren");
  assert.equal(info.lineNumber, 4);
  assert.equal(
    info.byteOffset,
    enc.encode("## scene1 #s010\r\n灯「一行目」 ^aaaa\r\n## scene2 #s020\r\n")
      .length,
  );

  // シーン2の範囲のコメントも CRLF で正確に検出される。
  const scene2: SceneSummary = {
    id: "s020",
    title: "scene2",
    file: "story/ch01.scn",
    span: [enc.encode(s1).length, enc.encode(text).length],
    meta: { summary: null, status: null, route: null, tags: [], extra: {} },
    is_stub: false,
    chars: 3,
    choices: 0,
  };
  const list = collectSceneComments(text, scene2, {
    aaaa: { text: "s1のメモ" },
    bbbb: { text: "s2のメモ", kind: "収録" },
  });
  assert.equal(list.length, 1);
  assert.equal(list[0]?.lineId, "bbbb");
  assert.equal(list[0]?.lineNumber, 4);
  assert.equal(list[0]?.byteOffset, info.byteOffset);
});

test("先頭空行のカーソル0・複数行台詞の閉じ行・地の文やコメントの非誤認を正しく処理する", () => {
  // 先頭空行（cursorUtf16 = 0）で 2 行目にずれない。
  const leadingBlank = "\n灯「台詞」 ^a001\n";
  const atZero = parseCursorLineInfo(leadingBlank, 0, BRACKETS, CHARS);
  assert.ok(atZero !== null);
  assert.equal(atZero.lineNumber, 1);
  assert.equal(atZero.lineId, null);
  assert.equal(atZero.lineText, "");

  // 複数行台詞の閉じ行（^m001 が付く行）でも話者IDが解決される。
  const multiline =
    "## 屋上 #s010\n---\nsummary: 灯「要約内の括弧」\n---\n灯「一行目\n二行目」 ^m001\n@raw\n灯「raw内」 ^r001\n@end\n";
  const closePos = multiline.indexOf("二行目」");
  const multiInfo = parseCursorLineInfo(multiline, closePos, BRACKETS, CHARS);
  assert.ok(multiInfo !== null);
  assert.equal(multiInfo.lineId, "m001");
  assert.equal(multiInfo.speakerId, "akari");
  assert.equal(multiInfo.speakerName, "灯");

  // メタ情報・@raw 内の括弧行は話者として誤認しない。
  const metaPos = multiline.indexOf("summary:");
  assert.equal(
    parseCursorLineInfo(multiline, metaPos, BRACKETS, CHARS)?.speakerId,
    null,
  );
  const rawPos = multiline.indexOf("灯「raw内」");
  assert.equal(
    parseCursorLineInfo(multiline, rawPos, BRACKETS, CHARS)?.speakerId,
    null,
  );

  // 地の文内引用・コメント・エスケープ・選択肢・ジャンプは話者として誤認しない。
  assert.equal(
    detectDialogueSpeaker("彼は「こんにちは」と言った。", BRACKETS, CHARS),
    null,
  );
  assert.equal(
    detectDialogueSpeaker("　灯「全角インデント地の文」", BRACKETS, CHARS),
    null,
  );
  assert.equal(
    detectDialogueSpeaker("// 灯「コメント」", BRACKETS, CHARS),
    null,
  );
  assert.equal(
    detectDialogueSpeaker("\\灯「エスケープ地の文」", BRACKETS, CHARS),
    null,
  );
  assert.equal(detectDialogueSpeaker("- 灯「選択肢」", BRACKETS, CHARS), null);
  assert.equal(detectDialogueSpeaker("-> s020", BRACKETS, CHARS), null);
});
