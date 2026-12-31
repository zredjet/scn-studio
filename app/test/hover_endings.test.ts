// T5-09（ホバー辞書・企画書エンディング直接編集）のユニットテスト。

import assert from "node:assert/strict";
import { test } from "node:test";
import {
  canEditEndingsForm,
  endingsToJsonValue,
  moveEnding,
  removeEnding,
  validateEndingDraft,
  validateEndingsList,
} from "../src/concept/endings.ts";
import type { ConceptData } from "../src/core/types.ts";
import { adjustHoverOffsetForJump, hoverAt } from "../src/editor/hover.ts";

test("hoverAt：CRLF のテキストで PositionMap の UTF-16 ⇔ UTF-8 バイト変換が一致する", async () => {
  const text = "## 放課後 #s010\r\n灯「やあ」\r\n";
  // "灯" は2行目の先頭。PositionMap では \r\n を 1 文字と数えるため "## 放課後 #s010" (12) + 1 = 13。
  const utf16Pos = "## 放課後 #s010\n".length;
  let capturedOffset = -1;
  const result = await hoverAt(
    "story/chapter01.scn",
    text,
    utf16Pos,
    async (_f, _t, bytes) => {
      capturedOffset = bytes;
      return {
        kind: "character",
        badge: "キャラクター",
        title: "灯",
        subtitle: "akari",
        facts: ["一人称：あたし"],
        summary: "屋上で待っている",
        span: [bytes, bytes + new TextEncoder().encode("灯").length],
      };
    },
  );
  assert.equal(
    capturedOffset,
    new TextEncoder().encode("## 放課後 #s010\r\n").length,
  );
  assert.ok(result !== null);
  assert.equal(result.from, utf16Pos);
  assert.equal(result.to, utf16Pos + 1);
  assert.equal(result.info.title, "灯");
});

test("hoverAt：プロバイダ例外時は null を返してエディタを落とさない", async () => {
  const result = await hoverAt(
    "story/chapter01.scn",
    "灯「やあ」",
    0,
    async () => {
      throw new Error("boom");
    },
  );
  assert.equal(result, null);
});

test("endings：ID規約・重複・改行禁止・並べ替え・削除・JSON変換", () => {
  const base = [
    { id: "akari_end", name: "灯エンド", intent: "二人で歩き出す" },
    { id: "bad_end", name: "バッド", intent: "すれ違う" },
  ];
  assert.equal(
    validateEndingDraft({ id: "", name: "x", intent: "" }, base),
    "エンディング ID を入力してください",
  );
  assert.ok(
    validateEndingDraft(
      { id: "日本語", name: "x", intent: "" },
      base,
    )?.includes("半角英数字"),
  );
  assert.ok(
    validateEndingDraft(
      { id: "akari_end", name: "別", intent: "" },
      base,
    )?.includes("重複"),
  );
  assert.equal(
    validateEndingDraft(
      { id: "akari_end", name: "更新", intent: "ok" },
      base,
      0,
    ),
    null,
  );
  assert.ok(
    validateEndingDraft(
      { id: "true_end", name: "改\n行", intent: "" },
      base,
    )?.includes("改行"),
  );
  assert.ok(
    validateEndingDraft(
      { id: "true_end", name: "ok", intent: "a\nb" },
      base,
    )?.includes("改行"),
  );

  const moved = moveEnding(base, 0, 1);
  assert.deepEqual(
    moved.map((e) => e.id),
    ["bad_end", "akari_end"],
  );
  assert.deepEqual(
    removeEnding(moved, 0).map((e) => e.id),
    ["akari_end"],
  );
  const checked = validateEndingsList([
    { id: " true_end ", name: " 真エンド ", intent: " 希望 " },
  ]);
  assert.equal(checked.ok, true);
  if (checked.ok) {
    assert.deepEqual(endingsToJsonValue(checked.items), [
      { id: "true_end", name: "真エンド", intent: "希望" },
    ]);
  }
});

test("adjustHoverOffsetForJump：執筆表示ジャンプラベルの -> 上ホバーをシーンID先頭へ寄せる", () => {
  const doc = "## 導入 #s010\n-> s012\n- 屋上へ -> s013a\n";
  const jumpStart = doc.indexOf("-> s012");
  const idStart = doc.indexOf("s012");
  assert.equal(adjustHoverOffsetForJump(doc, jumpStart), idStart);
  assert.equal(adjustHoverOffsetForJump(doc, jumpStart + 2), idStart);

  const optJump = doc.indexOf("-> s013a");
  const optId = doc.indexOf("s013a");
  assert.equal(adjustHoverOffsetForJump(doc, optJump), optId);
});

test("canEditEndingsForm：壊れた endings・不正/重複 ID・非スカラー・改行・未知キーは fail-closed で拒否する", () => {
  const make = (
    endings: ConceptData["fields"][string] | undefined,
  ): ConceptData => ({
    text: "---\n---\n",
    problems: [],
    fields: endings === undefined ? {} : { endings },
    logline: "",
    theme: "",
    tone: "",
    volume_chars: null,
    volume_routes: null,
    main_characters: [],
    endings: [],
    endings_listed: endings !== undefined,
    unplanned: [],
    body: "",
  });
  assert.equal(canEditEndingsForm(make(undefined)), true);
  assert.equal(canEditEndingsForm(make([])), true);
  assert.equal(
    canEditEndingsForm(make([{ id: "e1", name: "E1", intent: "結末" }])),
    true,
  );
  assert.equal(canEditEndingsForm(make("not-an-array")), false);
  assert.equal(canEditEndingsForm(make([{ name: "idなし" }])), false);
  assert.equal(
    canEditEndingsForm(make([{ id: "e1", name: "E1", extra_custom: "keep" }])),
    false,
  );
  assert.equal(
    canEditEndingsForm(
      make([
        { id: "e1", name: "A" },
        { id: "e1", name: "B" },
      ]),
    ),
    false,
  );
  assert.equal(
    canEditEndingsForm(make([{ id: "日本語ID", name: "A" }])),
    false,
  );
  assert.equal(
    canEditEndingsForm(make([{ id: "e1", name: ["配列は不可"] }])),
    false,
  );
  assert.equal(
    canEditEndingsForm(make([{ id: "e1", name: "ok", intent: "複数\n行" }])),
    false,
  );
});
