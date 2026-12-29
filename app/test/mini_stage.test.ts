// T5-10（エディタ連動ミニライブステージ）のライブ本文走査ユニットテスト。

import assert from "node:assert/strict";
import { test } from "node:test";
import type { EntryStage } from "../src/core/types.ts";
import {
  cleanInlineForMiniStage,
  computeMiniStage,
  type MiniStageBracket,
  type MiniStageCharacter,
} from "../src/editor/miniStage.ts";

const BRACKETS: readonly MiniStageBracket[] = [
  { open: "「", close: "」", style: "dialogue" },
  { open: "（", close: "）", style: "thought" },
];

const CHARS: readonly MiniStageCharacter[] = [
  {
    id: "akari",
    name: "灯",
    aliases: ["あかり"],
  },
  {
    id: "ren",
    name: "蓮",
    aliases: [],
  },
];

test("computeMiniStage：現在シーンの背景・立ち絵・位置移動・退場・BGM・台詞をカーソル行まで走査する", () => {
  const doc = [
    "## 放課後の屋上 #s010",
    "---",
    "route: 共通",
    "summary: 夕方の屋上",
    "---",
    "@背景 屋上/夕方",
    "@BGM 放課後",
    "@立ち絵 あかり 笑顔 左",
    "@立ち絵 蓮 真顔 右",
    "灯「やっと｜来《き》た{w}ね」 ^a1b2",
    "@立ち絵 灯 照れ",
    "@退場 蓮",
    "@BGM 停止",
    "灯（本当は待っていたんだ）",
  ].join("\r\n");

  // 10行目（灯「やっと来たね」）にカーソルがある時点。
  const atSay = doc.replace(/\r\n/g, "\n").indexOf("灯「やっと");
  const snap1 = computeMiniStage({
    text: doc,
    cursorUtf16: atSay,
    brackets: BRACKETS,
    characters: CHARS,
  });
  assert.equal(snap1.background, "屋上/夕方");
  assert.equal(snap1.bgm, "放課後");
  assert.deepEqual(snap1.sprites.left, {
    character: "akari",
    expression: "笑顔",
  });
  assert.deepEqual(snap1.sprites.right, {
    character: "ren",
    expression: "真顔",
  });
  assert.equal(snap1.message?.kind, "say");
  assert.equal(snap1.message?.speaker, "灯");
  assert.equal(snap1.message?.thought, false);
  assert.equal(snap1.message?.text, "「やっと来たね」");

  // 末尾行（心の声）では表情が左のまま「照れ」に変わり、蓮が退場し、BGM が停止する。
  const snap2 = computeMiniStage({
    text: doc,
    cursorUtf16: doc.length,
    brackets: BRACKETS,
    characters: CHARS,
  });
  assert.deepEqual(snap2.sprites.left, {
    character: "akari",
    expression: "照れ",
  });
  assert.equal(snap2.sprites.right, undefined);
  assert.equal(snap2.bgm, null);
  assert.equal(snap2.message?.thought, true);
  assert.equal(snap2.message?.text, "（本当は待っていたんだ）");
});

test("computeMiniStage：前シーンの entryStage を引き継ぎ、選択肢ブロックも表示する", () => {
  const entry: EntryStage = {
    background: "廊下/夕",
    sprites: { center: { character: "akari", expression: "笑顔" } },
    bgm: "夕暮れ",
    inherited: true,
  };
  const doc = [
    "## 分岐 #s020",
    "@選択 どう答える？",
    "- 黙ってうなずく if 勇気 >= 2 -> s021",
    "- 冗談でごまかす -> s022",
    "@end",
  ].join("\n");

  const atChoice = doc.indexOf("冗談でごまかす");
  const snap = computeMiniStage({
    text: doc,
    cursorUtf16: atChoice,
    brackets: BRACKETS,
    characters: CHARS,
    entryStage: entry,
  });
  assert.equal(snap.inherited, true);
  assert.equal(snap.background, "廊下/夕");
  assert.equal(snap.bgm, "夕暮れ");
  assert.deepEqual(snap.sprites.center, {
    character: "akari",
    expression: "笑顔",
  });
  assert.equal(snap.message?.kind, "choice");
  assert.equal(snap.message?.text, "どう答える？");
  assert.deepEqual(snap.message?.choices, ["黙ってうなずく", "冗談でごまかす"]);
});

test("cleanInlineForMiniStage：ルビ・傍点・制御・エスケープを整え、*文字* と先頭全角空白を残す", () => {
  assert.equal(
    cleanInlineForMiniStage(
      "　｜放課後《ほうかご》の《《約束》》と*星*{se チャイム}{{波括弧}}|《記号",
    ),
    "　放課後の約束と*星*{波括弧}《記号",
  );
});

test("computeMiniStage：@if/@else とネスト選択肢の分岐分離・表示名上書き・複数行台詞・\\エスケープ・inherited:false 遮断", () => {
  // 1. @if / @else 間で前分岐の背景が漏れないこと。
  const branchDoc = [
    "  ## インデント見出し #s100",
    "@背景 教室",
    "@if フラグ",
    "  @背景 屋上",
    "  灯「屋上」",
    "@else",
    "  灯（？？？）「ここが教室」",
    "@end",
  ].join("\n");
  const atElse = branchDoc.indexOf("灯（？？？）");
  const snapElse = computeMiniStage({
    text: branchDoc,
    cursorUtf16: atElse,
    brackets: BRACKETS,
    characters: CHARS,
    entryStage: {
      background: "漏れてはいけない背景",
      sprites: {},
      bgm: "漏れてはいけないBGM",
      inherited: false,
    },
  });
  assert.equal(snapElse.inherited, false);
  assert.equal(snapElse.background, "教室");
  assert.equal(snapElse.bgm, null);
  assert.equal(snapElse.message?.kind, "say");
  assert.equal(snapElse.message?.speaker, "？？？");
  assert.equal(snapElse.message?.text, "「ここが教室」");

  // 2. @選択 内にネストした @if があっても @end で @選択 が誤終了せず、兄弟選択肢が列挙されること。
  const nestedChoice = [
    "## 選択テスト #s101",
    "@背景 玄関",
    "@選択 どちらへ？",
    "- 右へ",
    "  @if 条件",
    "    @背景 廊下",
    "  @end",
    "- 左へ",
    "@end",
  ].join("\n");
  const atSecondOpt = nestedChoice.indexOf("- 左へ");
  const snapChoice = computeMiniStage({
    text: nestedChoice,
    cursorUtf16: atSecondOpt,
    brackets: BRACKETS,
    characters: CHARS,
  });
  assert.equal(snapChoice.background, "玄関");
  assert.equal(snapChoice.message?.kind, "choice");
  assert.deepEqual(snapChoice.message?.choices, ["右へ", "左へ"]);

  // 3. 複数行台詞・話者なし心の声・\ エスケープ・全角空白地の文。
  const syntaxDoc = [
    "## 記法テスト #s102",
    "\\@背景 地の文のまま",
    "（心の声だけ）",
    "灯「一行目",
    "二行目」",
  ].join("\n");
  const atEscape = syntaxDoc.indexOf("\\@背景");
  const snapEsc = computeMiniStage({
    text: syntaxDoc,
    cursorUtf16: atEscape,
    brackets: BRACKETS,
    characters: CHARS,
  });
  assert.equal(snapEsc.background, null);
  assert.equal(snapEsc.message?.kind, "narrate");
  assert.equal(snapEsc.message?.text, "@背景 地の文のまま");

  const atThought = syntaxDoc.indexOf("（心の声だけ）");
  const snapThought = computeMiniStage({
    text: syntaxDoc,
    cursorUtf16: atThought,
    brackets: BRACKETS,
    characters: CHARS,
  });
  assert.equal(snapThought.message?.kind, "say");
  assert.equal(snapThought.message?.speaker, null);
  assert.equal(snapThought.message?.thought, true);
  assert.equal(snapThought.message?.text, "（心の声だけ）");

  const snapMulti = computeMiniStage({
    text: syntaxDoc,
    cursorUtf16: syntaxDoc.length,
    brackets: BRACKETS,
    characters: CHARS,
  });
  assert.equal(snapMulti.message?.kind, "say");
  assert.equal(snapMulti.message?.speaker, "灯");
  assert.equal(snapMulti.message?.text, "「一行目\n二行目」");
});
