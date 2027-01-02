// 原因別レビュー＆設定改憲クラスタリングのテストおよび /tri-review 回帰テスト（Phase 7 Wave 3、T7-06、D106）。

import assert from "node:assert/strict";
import { test } from "node:test";
import { buildCauseGroups } from "../src/ai/causeReview.ts";
import type { FindingRecord } from "../src/ai/model.ts";
import type { BibleData, StaticSceneFinding } from "../src/core/types.ts";

function makeBible(): BibleData {
  return {
    character_type: "character",
    types: [
      {
        id: "character",
        name: "キャラクター",
        builtin: "character",
        fields: [
          {
            key: "name",
            label: "名前",
            type: "text",
            kind: { kind: "text" },
            options: [],
          },
          {
            key: "speech",
            label: "口調メモ",
            type: "longtext",
            kind: { kind: "longtext" },
            options: [],
          },
          {
            key: "catchphrase",
            label: "口癖",
            type: "list<text>",
            kind: { kind: "list", item: { kind: "text" } },
            options: [],
          },
          {
            key: "want",
            label: "欲求",
            type: "longtext",
            kind: { kind: "longtext" },
            options: [],
          },
          {
            key: "age",
            label: "年齢",
            type: "number",
            kind: { kind: "number" },
            options: [],
          },
        ],
      },
    ],
    files: [
      {
        path: "bible/entries/character/akari.md",
        text: "---\nname: 灯\nspeech: 語尾が柔らかく敬語を使わない\nwant: 日常を守りたい\nage: 17\n---\n\n幼馴染。",
        entry: {
          type_id: "character",
          id: "akari",
          path: "bible/entries/character/akari.md",
          fields: {
            name: "灯",
            speech: "語尾が柔らかく敬語を使わない",
            want: "日常を守りたい",
            age: 17,
          },
          key_spans: {},
          body: "幼馴染。",
        },
      },
      {
        path: "bible/entries/character/akariri.md",
        text: "---\nname: 灯里\ncatchphrase:\n  - なるほど\n  - たしかに\n---\n\n先輩。",
        entry: {
          type_id: "character",
          id: "ai",
          path: "bible/entries/character/akariri.md",
          fields: {
            name: "灯里",
            catchphrase: ["なるほど", "たしかに"],
          },
          key_spans: {},
          body: "先輩。",
        },
      },
    ],
    expressions: {},
    placeholders: {},
  };
}

function makeFinding(
  id: string,
  task: string,
  scene: string,
  message: string,
): FindingRecord {
  return {
    id,
    run: 1,
    task,
    taskName: task,
    target: scene,
    source: "local",
    finding: {
      severity: "warning",
      scene,
      line: "a1b2",
      file: "story/ch01.scn",
      span: [0, 10],
      unresolved: false,
      message,
    },
  };
}

test("口調指摘をキャラクター原因ごとに束ね、根拠の設定DB条項を紐づける", () => {
  const findings = [
    makeFinding(
      "1",
      "tone_check",
      "s01",
      "灯の台詞が敬語になっており口調メモと合いません",
    ),
    makeFinding("2", "tone_check", "s02", "灯が丁寧語を使っています"),
    makeFinding(
      "3",
      "wording_check",
      "s02",
      "「ありがとう」と「有難う」の表記ゆれがあります",
    ),
  ];
  const statics: StaticSceneFinding[] = [
    {
      scene_id: "s03",
      title: "静かな廊下",
      file: "story/ch01.scn",
      route: "共通",
      chars: 420,
      span: [0, 10],
      message: "選択肢・変数変化・条件分岐・伏線がいずれも無いシーンです。",
    },
  ];

  const groups = buildCauseGroups(findings, statics, makeBible());
  assert.equal(groups.length, 3);

  // 件数順：灯の口調（2件）が先頭に来る。
  const toneGroup = groups[0];
  assert.ok(toneGroup);
  assert.equal(toneGroup.category, "tone");
  assert.equal(toneGroup.itemCount, 2);
  assert.equal(toneGroup.sceneCount, 2);
  assert.match(toneGroup.title, /灯/);
  assert.notEqual(toneGroup.relatedClause, null);
  assert.equal(
    toneGroup.relatedClause?.entryPath,
    "bible/entries/character/akari.md",
  );
  assert.equal(toneGroup.relatedClause?.fieldKey, "speech");
  assert.equal(toneGroup.relatedClause?.fieldLabel, "口調メモ");
  assert.equal(toneGroup.relatedClause?.editableInline, true);
  assert.equal(
    toneGroup.relatedClause?.currentValue,
    "語尾が柔らかく敬語を使わない",
  );

  // 変化の薄いシーンは構造グループへ集約される。
  const structureGroup = groups.find((g) => g.category === "structure");
  assert.notEqual(structureGroup, undefined);
  assert.equal(structureGroup?.staticScenes.length, 1);
  assert.equal(structureGroup?.staticScenes[0]?.scene_id, "s03");
});

test("tri-review 回帰：最長一致で灯里と灯を混同せず、熟語・部分ASCII一致・構造化フィールド破壊を防ぐ", () => {
  const bible = makeBible();

  // 1. 「灯」が配列先頭でも「灯里」の最長一致が勝つ。また list<text> の catchphrase は文字列上書きしない。
  const gAkariri = buildCauseGroups(
    [makeFinding("a", "tone_check", "s01", "灯里の口調が硬すぎます")],
    [],
    bible,
  );
  assert.equal(gAkariri.length, 1);
  assert.equal(
    gAkariri[0]?.relatedClause?.entryPath,
    "bible/entries/character/akariri.md",
  );
  // speech は定義にあるが未設定で text 型なので editableInline: true。list<text> の catchphrase には落ちない。
  assert.notEqual(gAkariri[0]?.relatedClause?.fieldKey, "catchphrase");

  // 2. 1文字漢字名「灯」は「街灯」の熟語に誤一致しない。ASCII ID "ai" は "detail" に誤一致しない。
  const gNoFalseMatch = buildCauseGroups(
    [
      makeFinding(
        "b",
        "setting_check",
        "s01",
        "街灯の描写と detail の時系列が矛盾しています",
      ),
    ],
    [],
    bible,
  );
  assert.equal(gNoFalseMatch.length, 1);
  assert.equal(gNoFalseMatch[0]?.relatedClause, null);

  // 3. 設定指摘が数値項目「年齢」に言及した場合、editableInline: false になり文字列で型破壊しない。
  const gNumberField = buildCauseGroups(
    [
      makeFinding(
        "c",
        "setting_check",
        "s01",
        "灯の年齢が 18 歳と書かれていますが設定と合いません",
      ),
    ],
    [],
    bible,
  );
  assert.equal(gNumberField[0]?.relatedClause?.fieldKey, "age");
  assert.equal(gNumberField[0]?.relatedClause?.editableInline, false);

  // 4. 設定指摘がテキスト項目「欲求」（want）に言及した場合、正しく want を選ぶ。
  const gWantField = buildCauseGroups(
    [
      makeFinding(
        "d",
        "setting_check",
        "s01",
        "灯の欲求と行動が矛盾しています",
      ),
    ],
    [],
    bible,
  );
  assert.equal(gWantField[0]?.relatedClause?.fieldKey, "want");
  assert.equal(gWantField[0]?.relatedClause?.editableInline, true);
});
