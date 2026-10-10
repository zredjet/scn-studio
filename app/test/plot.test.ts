// プロット表示の組み立て（graph/plot.ts、T4-34、D092）のテスト。列（ルート）の順と名前、章の帯とセルの中の順、
// 溝の書く位置、カードの出口・選択肢・入口・エンディング、ルートの絞り込み、カードの値の確かめ。

import assert from "node:assert/strict";
import { test } from "node:test";
import type { IrEdge, SceneSummary, Summary } from "../src/core/types.ts";
import {
  buildPlot,
  cardValueProblem,
  type Plot,
  type PlotCell,
  slotText,
} from "../src/graph/plot.ts";

function scene(
  id: string,
  file: string,
  route: string | null,
  extra: Partial<SceneSummary> = {},
): SceneSummary {
  return {
    id,
    title: `題${id}`,
    file,
    span: [0, 0],
    meta: { summary: null, status: null, route, tags: [], extra: {} },
    is_stub: false,
    chars: 100,
    choices: 0,
    ...extra,
  };
}

function edge(from: string, to: string, via: IrEdge["via"] = "direct"): IrEdge {
  return {
    from,
    to,
    kind: "jump",
    via,
    label: null,
    cond_text: null,
    span: [0, 0],
  };
}

function summaryOf(
  scenes: SceneSummary[],
  edges: IrEdge[] = [],
  start: string | null = null,
  files: string[] = ["story/ch01.scn", "story/ch02.scn"],
): Summary {
  return {
    start_scene: start,
    scenes,
    chapters: files.map((file) => ({
      file,
      title: file === "story/ch01.scn" ? "第1章" : null,
    })),
    edges,
    diagnostics: [],
  };
}

function cell(plot: Plot, file: string, column: string): PlotCell {
  const band = plot.bands.find((b) => b.file === file);
  assert.ok(band, file);
  const found = band.cells.find((c) => c.column === column);
  assert.ok(found, column);
  return found;
}

const A = "story/ch01.scn";
const B = "story/ch02.scn";

test("列：開始シーンのルートを共通として先頭に置き、ほかは現れた順（T4-34、D092）", () => {
  const plot = buildPlot(
    summaryOf(
      [
        scene("s1", A, "灯"),
        scene("s2", A, "共通"),
        scene("s3", B, "紬"),
        scene("s4", B, "灯"),
      ],
      [],
      "s2",
    ),
    {},
  );
  assert.deepEqual(
    plot.columns.map((c) => [c.key, c.label, c.common]),
    [
      ["共通", "共通", true],
      ["灯", "灯", false],
      ["紬", "紬", false],
    ],
  );
});

test("列：route の無いシーンは1列。開始シーンにルートが無ければ「共通」、あればルート未設定", () => {
  const scenes = [scene("s1", A, null), scene("s2", A, "灯")];
  const noRoute = buildPlot(summaryOf(scenes, [], "s1"), {});
  assert.deepEqual(
    noRoute.columns.map((c) => [c.route, c.label, c.common]),
    [
      [null, "共通", true],
      ["灯", "灯", false],
    ],
  );
  const routed = buildPlot(summaryOf(scenes, [], "s2"), {});
  assert.deepEqual(
    routed.columns.map((c) => [c.route, c.label, c.common]),
    [
      ["灯", "灯", true],
      [null, "ルート未設定", false],
    ],
  );
  // 開始シーンが無い作品（start_scene が無いシーンを指す）は、最初のシーンを開始とみなす。
  const fallback = buildPlot(summaryOf(scenes, [], "nothing"), {});
  assert.equal(fallback.columns[0]?.label, "共通");
});

test("帯：章の順（シーンの無い章も）で、セルの中はファイルの中の順に詰める", () => {
  const plot = buildPlot(
    summaryOf(
      [
        scene("s1", A, "灯"),
        scene("s2", A, "紬"),
        scene("s3", A, "灯"),
        scene("s4", B, "紬"),
      ],
      [],
      "s1",
      ["story/ch01.scn", "story/ch02.scn", "story/ch03.scn"],
    ),
    {},
  );
  assert.deepEqual(
    plot.bands.map((b) => [b.file, b.title]),
    [
      [A, "第1章"],
      [B, "ch02.scn"],
      ["story/ch03.scn", "ch03.scn"],
    ],
  );
  assert.deepEqual(
    cell(plot, A, "灯").cards.map((c) => c.id),
    ["s1", "s3"],
  );
  assert.deepEqual(
    cell(plot, A, "紬").cards.map((c) => c.id),
    ["s2"],
  );
  assert.deepEqual(cell(plot, B, "灯").cards, []);
  assert.deepEqual(cell(plot, "story/ch03.scn", "紬").cards, []);
});

test("溝：先頭のカードの直前、カードの直後、空のセルは章の末尾。ルートは列の値", () => {
  const plot = buildPlot(
    summaryOf(
      [scene("s1", A, "灯"), scene("s2", A, null), scene("s3", A, "灯")],
      [],
      "s1",
    ),
    {},
  );
  const akari = cell(plot, A, "灯");
  assert.deepEqual(
    akari.slots.map((s) => [s.file, s.route, s.place]),
    [
      [A, "灯", { kind: "before", scene: "s1" }],
      [A, "灯", { kind: "after", scene: "s1" }],
      [A, "灯", { kind: "after", scene: "s3" }],
    ],
  );
  const none = cell(plot, A, "");
  assert.deepEqual(
    none.slots.map((s) => [s.route, s.place]),
    [
      [null, { kind: "before", scene: "s2" }],
      [null, { kind: "after", scene: "s2" }],
    ],
  );
  const empty = cell(plot, B, "灯");
  assert.deepEqual(
    empty.slots.map((s) => [s.file, s.route, s.place]),
    [[B, "灯", { kind: "end" }]],
  );
  assert.equal(slotText(akari.slots[0]), "s1 の前");
  assert.equal(slotText(akari.slots[1]), "s1 の後ろ");
  assert.equal(slotText(empty.slots[0]), "ch02.scn の末尾");
});

test("カード：題名・要約・印・字数・出口（行き先ごとに1つ、無いシーンも）・選択肢・入口・エンディング", () => {
  const plot = buildPlot(
    summaryOf(
      [
        scene("s1", A, null, {
          meta: {
            summary: "出会う",
            status: "writing",
            route: null,
            tags: [],
            extra: {},
          },
          chars: 1234,
          choices: 3,
        }),
        scene("s2", A, null, { is_stub: true, chars: 0 }),
        scene("s3", A, null, {
          meta: {
            summary: null,
            status: "ai-draft",
            route: null,
            tags: [],
            extra: {},
          },
        }),
      ],
      [
        edge("s1", "s2", "choice"),
        edge("s1", "s3", "choice"),
        edge("s1", "s3", "if"),
        edge("s1", "s9"),
        edge("s2", "s3"),
      ],
      "s1",
    ),
    { endings: new Map([["s3", ["good"]]]) },
  );
  const [s1, s2, s3] = cell(plot, A, "").cards;
  assert.ok(s1 && s2 && s3);
  assert.equal(s1.summary, "出会う");
  assert.equal(s1.mark, "writing");
  assert.equal(s1.chars, 1234);
  assert.equal(s1.start, true);
  assert.deepEqual(
    s1.exits.map((e) => [e.to, e.exists]),
    [
      ["s2", true],
      ["s3", true],
      ["s9", false],
    ],
  );
  // 選択肢の数はコアが数えたもの（ジャンプの無い選択肢も。辺の数ではない）。
  assert.equal(s1.choices, 3);
  assert.equal(s1.entries, 0);
  assert.equal(s2.mark, "stub");
  assert.equal(s2.entries, 1);
  assert.equal(s3.mark, "ai");
  assert.equal(s3.entries, 2);
  assert.deepEqual(s3.endings, ["good"]);
  assert.equal(s3.start, false);
});

test("ルートの絞り込み：その列だけを残す（帯は残す）", () => {
  const plot = buildPlot(
    summaryOf([scene("s1", A, "灯"), scene("s2", B, "紬")], [], "s1"),
    { route: "紬" },
  );
  assert.deepEqual(
    plot.columns.map((c) => c.key),
    ["紬"],
  );
  assert.equal(plot.bands.length, 2);
  assert.deepEqual(
    plot.bands.map((b) => b.cells.map((c) => c.column)),
    [["紬"], ["紬"]],
  );
});

test("重なったシーンID（E108）は、どちらのカードも出し、キーを分ける", () => {
  const plot = buildPlot(
    summaryOf([scene("s1", A, null), scene("s1", A, null)], [], "s1"),
    {},
  );
  const cards = cell(plot, A, "").cards;
  assert.deepEqual(
    cards.map((c) => c.key),
    ["s1", "s1#1"],
  );
});

test("カードの値：題名は空と改行を断る。要約は空（消す）を許し、リストと区切りと改行を断る", () => {
  assert.equal(cardValueProblem("title", "屋上"), null);
  assert.notEqual(cardValueProblem("title", "  "), null);
  assert.notEqual(cardValueProblem("title", "一\n二"), null);
  assert.equal(cardValueProblem("summary", ""), null);
  assert.equal(cardValueProblem("summary", "灯が打ち明ける"), null);
  assert.notEqual(cardValueProblem("summary", "[灯, 紬]"), null);
  assert.notEqual(cardValueProblem("summary", "---"), null);
  assert.notEqual(cardValueProblem("summary", "一\n二"), null);
  // 全角空白は値の一部（前後の半角空白だけを除く）。全角空白だけの題名は空とみなす。
  assert.notEqual(cardValueProblem("title", "　"), null);
});
