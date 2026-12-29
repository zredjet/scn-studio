// 俯瞰ダッシュボード（T5-13、D100）のモデル・ステータス回帰テスト。

import assert from "node:assert/strict";
import { test } from "node:test";
import type {
  AppearanceMatrix,
  ForeshadowItem,
  OverviewChapter,
  OverviewVariable,
  VariableTrack,
} from "../src/core/types.ts";
import {
  buildNumericChart,
  buildStepPath,
  changeKeyOf,
  chapterDisplayName,
  defaultSelectedNumericVars,
  filterAppearances,
  filterForeshadows,
  formatVarValue,
  heatLevel,
  seriesStyleFor,
  timelinePercent,
} from "../src/overview/model.ts";
import { flowStatus } from "../src/shell/status.ts";

const CH1: OverviewChapter = {
  file: "story/ch01.scn",
  title: "第1章",
  scene_count: 2,
  dialogue_lines: 5,
};
const CH2: OverviewChapter = {
  file: "story/ch02.scn",
  title: null,
  scene_count: 1,
  dialogue_lines: 2,
};
const CHAPTERS: readonly OverviewChapter[] = [CH1, CH2];

const MATRIX: AppearanceMatrix = {
  total_lines: 7,
  max_cell_lines: 4,
  characters: [
    {
      id: "akari",
      name: "灯",
      registered: true,
      entry_path: "bible/entries/character/akari.md",
      total_lines: 5,
      total_shows: 2,
      scene_count: 2,
      first_scene: "s010",
      cells: [
        {
          chapter: "story/ch01.scn",
          lines: 4,
          shows: 1,
          scenes: [
            {
              scene_id: "s010",
              title: "導入",
              route: "共通",
              lines: 2,
              shows: 1,
            },
            {
              scene_id: "s011",
              title: "放課後",
              route: "灯",
              lines: 2,
              shows: 0,
            },
            {
              scene_id: "s012",
              title: "幕間",
              route: null,
              lines: 1,
              shows: 0,
            },
          ],
        },
        {
          chapter: "story/ch02.scn",
          lines: 1,
          shows: 1,
          scenes: [
            {
              scene_id: "s020",
              title: "決着",
              route: "灯",
              lines: 1,
              shows: 1,
            },
          ],
        },
      ],
    },
    {
      id: "silent",
      name: "影人",
      registered: true,
      entry_path: "bible/entries/character/silent.md",
      total_lines: 0,
      total_shows: 0,
      scene_count: 0,
      first_scene: null,
      cells: [],
    },
  ],
};

test("chapterDisplayName は見出しが無いときファイル名の拡張子なしを返す", () => {
  assert.equal(chapterDisplayName(CH1), "第1章");
  assert.equal(chapterDisplayName(CH2), "ch02");
});

test("filterAppearances はルート絞り込み（未設定含む）と出番0非表示をシーン単位で正確に再集計する", () => {
  const all = filterAppearances(MATRIX, CHAPTERS, null, false);
  assert.equal(all.rows.length, 2);
  assert.equal(all.totalLines, 6);
  assert.equal(all.maxCellLines, 5);

  const akariRoute = filterAppearances(MATRIX, CHAPTERS, "灯", true);
  assert.equal(akariRoute.rows.length, 1);
  assert.equal(akariRoute.rows[0]?.character.id, "akari");
  assert.equal(akariRoute.rows[0]?.totalLines, 3);
  assert.equal(akariRoute.rows[0]?.sceneCount, 2);
  assert.equal(akariRoute.chapterTotals.get("story/ch01.scn"), 2);
  assert.equal(akariRoute.chapterTotals.get("story/ch02.scn"), 1);
  assert.equal(akariRoute.maxCellLines, 2);

  // 空文字 "" は「ルート未設定」シーンのみ抽出する。
  const unrouted = filterAppearances(MATRIX, CHAPTERS, "", true);
  assert.equal(unrouted.rows.length, 1);
  assert.equal(unrouted.rows[0]?.totalLines, 1);
  assert.equal(unrouted.rows[0]?.sceneCount, 1);
});

test("heatLevel は台詞0かつ立ち絵ありを1、台詞なし立ち絵なしや max=0 を安全に処理する", () => {
  assert.equal(heatLevel(0, 0, 10), 0);
  assert.equal(heatLevel(0, 0, 0), 0);
  assert.equal(heatLevel(0, 2, 10), 1);
  assert.equal(heatLevel(0, 2, 0), 1);
  assert.equal(heatLevel(1, 0, 10), 1);
  assert.equal(heatLevel(3, 0, 10), 2);
  assert.equal(heatLevel(5, 0, 10), 3);
  assert.equal(heatLevel(8, 0, 10), 4);
});

test("filterForeshadows はバイパス可能な回収済伏線を要確認に含め、回収済フィルタからは除く", () => {
  const items: ForeshadowItem[] = [
    {
      id: "clean",
      path: "bible/entries/foreshadow/clean.md",
      name: "完遂伏線",
      hint: "",
      truth: "",
      related: [{ id: "akari", name: "灯", entry_path: null }],
      setups: [],
      payoffs: [],
      status: "resolved",
      span_scenes: 2,
      bypassable: false,
      bypass_example: null,
    },
    {
      id: "bypass",
      path: "bible/entries/foreshadow/bypass.md",
      name: "抜け道あり伏線",
      hint: "",
      truth: "",
      related: [],
      setups: [],
      payoffs: [],
      status: "resolved",
      span_scenes: 1,
      bypassable: true,
      bypass_example: ["そのまま進む"],
    },
    {
      id: "unpaid",
      path: "bible/entries/foreshadow/unpaid.md",
      name: "未回収伏線",
      hint: "",
      truth: "",
      related: [{ id: "akari", name: "灯", entry_path: null }],
      setups: [],
      payoffs: [],
      status: "unpaid",
      span_scenes: null,
      bypassable: false,
      bypass_example: null,
    },
  ];

  assert.deepEqual(
    filterForeshadows(items, "attention", null).map((i) => i.id),
    ["bypass", "unpaid"],
  );
  assert.deepEqual(
    filterForeshadows(items, "resolved", null).map((i) => i.id),
    ["clean"],
  );
  assert.deepEqual(
    filterForeshadows(items, "all", "akari").map((i) => i.id),
    ["clean", "unpaid"],
  );
  assert.equal(timelinePercent(0, 1), 50);
  assert.equal(timelinePercent(0, 3), 4);
  assert.equal(timelinePercent(2, 3), 96);
});

test("buildNumericChart は初期値未設定・同シーン複数代入・周回リセットを正しく描画データへ反映する", () => {
  const vars: OverviewVariable[] = [
    {
      key: "akari.好感度",
      type: "int",
      declared: true,
      scope: "save",
      initial: 0,
      range: [0, 10],
      desc: null,
    },
    {
      key: "temp.謎スコア",
      type: "int",
      declared: false,
      scope: null,
      initial: null,
      range: null,
      desc: null,
    },
    {
      key: "flag.鍵",
      type: "bool",
      declared: true,
      scope: "save",
      initial: false,
      range: null,
      desc: null,
    },
  ];
  const track: VariableTrack = {
    id: "ending:good",
    kind: "ending",
    label: "グッドエンド",
    reached: true,
    choices: ["鍵を探す"],
    scenes: [
      {
        step: 0,
        scene_id: "s010",
        title: "導入",
        file: "story/ch01.scn",
        route: "共通",
      },
      {
        step: 1,
        scene_id: "s020",
        title: "屋上",
        file: "story/ch02.scn",
        route: "灯",
      },
    ],
    changes: [
      {
        scene_step: 0,
        scene_id: "s010",
        file: "story/ch01.scn",
        span: [10, 20],
        var: "akari.好感度",
        before: 0,
        after: 3,
      },
      {
        scene_step: 0,
        scene_id: "s010",
        file: "story/ch01.scn",
        span: [22, 35],
        var: "akari.好感度",
        before: 3,
        after: 6,
      },
      {
        scene_step: 1,
        scene_id: "s020",
        file: "story/ch02.scn",
        span: [40, 52],
        var: "temp.謎スコア",
        before: null,
        after: 4,
      },
    ],
    replay_resets: [
      {
        scene_step: 1,
        values: { "akari.好感度": 0 },
      },
    ],
    final_values: { "akari.好感度": 0, "temp.謎スコア": 4, "flag.鍵": true },
    truncated: false,
  };

  assert.deepEqual(defaultSelectedNumericVars(vars, track), [
    "akari.好感度",
    "temp.謎スコア",
  ]);
  const chart = buildNumericChart(track, vars, [
    "akari.好感度",
    "temp.謎スコア",
  ]);
  assert.equal(chart.series.length, 2);
  assert.equal(chart.yMin, 0);
  assert.equal(chart.yMax, 10);

  // 同シーン内の2回代入は異なる xStep に展開され、さらに step 1 の周回リセットで finalValue = 0 に整合する。
  const aff = chart.series[0];
  assert.ok(aff !== undefined);
  assert.equal(aff.finalValue, 0);
  const changePts = aff.points.filter((p) => p.change !== null);
  assert.equal(changePts.length, 2);
  assert.ok((changePts[0]?.xStep ?? 0) < (changePts[1]?.xStep ?? 0));
  assert.equal(aff.points.at(-1)?.value, 0);

  // 未宣言（initial: null）変数は step=0 の仮値 0 を捏造せず、初回代入の点から描画を開始する。
  const undeclared = chart.series[1];
  assert.ok(undeclared !== undefined);
  assert.equal(undeclared.points[0]?.xStep, 2);
  assert.equal(undeclared.points[0]?.value, 4);

  const path = buildStepPath(
    aff.points,
    (s) => s * 100,
    (v) => 100 - v * 10,
  );
  assert.ok(path.startsWith("M 0.0 100.0"));
  assert.ok(path.includes("L 200.0 100.0"));
  assert.equal(
    buildStepPath(
      [],
      (s) => s,
      (v) => v,
    ),
    "",
  );

  // 同一シーン複数変更でも changeKeyOf は衝突しない。
  const ch0 = track.changes[0];
  const ch1 = track.changes[1];
  assert.ok(ch0 !== undefined && ch1 !== undefined);
  assert.notEqual(changeKeyOf(ch0, 0), changeKeyOf(ch1, 1));
  assert.equal(formatVarValue(null), "（未設定）");
  assert.equal(formatVarValue(true), "true");
});

test("seriesStyleFor は 7 変数目以降に破線フラグを立て、flowStatus は overview を明示する", () => {
  const keys = Array.from({ length: 8 }, (_, i) => `v${i}`);
  assert.deepEqual(seriesStyleFor("v0", keys), { colorSlot: 1, dashed: false });
  assert.deepEqual(seriesStyleFor("v5", keys), { colorSlot: 6, dashed: false });
  assert.deepEqual(seriesStyleFor("v6", keys), { colorSlot: 1, dashed: true });
  assert.deepEqual(seriesStyleFor("v7", keys), { colorSlot: 2, dashed: true });

  const status = flowStatus({
    level: "overview",
    scenes: 12,
    stubs: 2,
    aiDrafts: 1,
    selected: null,
  });
  assert.equal(status[1]?.text, "俯瞰ダッシュボード");
});
