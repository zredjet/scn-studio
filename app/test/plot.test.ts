// プロット表示の組み立て（graph/plot.ts、T4-34、D092）のテスト。列（ルート）の順と名前、章のレーンとセルの中の順、
// 挿入位置の書く位置、カードの出口・選択肢・入口・エンディング、ルートの絞り込み、カードの値の確認。

import assert from "node:assert/strict";
import { test } from "node:test";
import type { RunResult } from "../src/ai/model.ts";
import type {
  Idea,
  IrEdge,
  SceneSummary,
  Summary,
  Synopsis,
} from "../src/core/types.ts";
import {
  buildPlot,
  cardValueProblem,
  neighborSlot,
  type Plot,
  type PlotCell,
  plotAtText,
  plotResultOf,
  pushUndo,
  routeChangeFor,
  skeletonResultOf,
  slotText,
  type UndoEntry,
  unplacedIdeas,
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

test("レーン：章の順（シーンの無い章も）で、セルの中はファイルの中の順に詰める", () => {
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

test("挿入位置：先頭のカードの直前、カードの直後、空のセルは章の末尾。ルートは列の値", () => {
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

test("カード：題名・要約・マーク・字数・出口（行き先ごとに1つ、無いシーンも）・選択肢・入口・エンディング", () => {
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

test("ルートの絞り込み：その列だけを残す（バナーは残す）", () => {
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

test("カードの値：題名は空と改行を拒否する。要約は空（消す）を許し、リストと区切りと改行を拒否する", () => {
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

test("となりの挿入位置（Alt+↑↓。T4-35）：セルの中では前後のカードを越え、端では前後の章のレーンの同じ列へ", () => {
  const plot = buildPlot(
    summaryOf(
      [
        scene("s1", A, "灯"),
        scene("s2", A, "灯"),
        scene("s3", A, "灯"),
        scene("s4", B, "紬"),
      ],
      [],
      "s1",
    ),
    {},
  );
  const place = (key: string, dir: -1 | 1) => {
    const slot = neighborSlot(plot, key, dir);
    return slot === null ? null : [slot.file, slot.route, slot.place];
  };
  assert.deepEqual(place("s2", -1), [A, "灯", { kind: "before", scene: "s1" }]);
  assert.deepEqual(place("s2", 1), [A, "灯", { kind: "after", scene: "s3" }]);
  // レーンの端：前のレーンは無い。次のレーンの同じ列は空なので章の末尾。
  assert.equal(place("s1", -1), null);
  assert.deepEqual(place("s3", 1), [B, "灯", { kind: "end" }]);
  // 次のレーンから戻ると、前のレーンのセルの末尾（最後のカードの後ろ）。
  assert.deepEqual(place("s4", -1), [A, "紬", { kind: "end" }]);
});

test("仮のカード（T4-35）：無いシーンへのジャンプは、最初の出元のセルに1枚。出元の直後に同じIDで足せる", () => {
  const plot = buildPlot(
    summaryOf(
      [scene("s1", A, "灯"), scene("s2", A, "灯"), scene("s3", B, "紬")],
      [edge("s1", "s9"), edge("s3", "s9"), edge("s2", "s8")],
      "s1",
    ),
    {},
  );
  const akari = cell(plot, A, "灯");
  assert.deepEqual(
    akari.ghosts.map((g) => [g.id, g.from, g.slot.place]),
    [
      ["s9", ["s1", "s3"], { kind: "after", scene: "s1" }],
      ["s8", ["s2"], { kind: "after", scene: "s2" }],
    ],
  );
  assert.deepEqual(cell(plot, B, "紬").ghosts, []);
  assert.equal(akari.ghosts[0]?.slot.route, "灯");
});

test("動かす先のルート（T4-35）：列が変われば直す（route の無い列へは消す）、同じなら直さない", () => {
  const plot = buildPlot(
    summaryOf([scene("s1", A, "灯"), scene("s2", A, null)], [], "s1"),
    {},
  );
  const s1 = cell(plot, A, "灯").cards[0];
  const first = (file: string, column: string) => {
    const slot = cell(plot, file, column).slots[0];
    assert.ok(slot);
    return slot;
  };
  assert.ok(s1);
  assert.deepEqual(routeChangeFor(s1, first(A, "")), {
    set: true,
    route: null,
  });
  assert.deepEqual(routeChangeFor(s1, first(B, "灯")), {
    set: false,
    route: null,
  });
});

test("取り消し履歴（T4-35）：新しいものを上に、上限を超えたら古いものから捨てる", () => {
  const entry = (label: string): UndoEntry => ({
    label,
    changes: [{ path: "story/a.scn", before: "a", after: "b" }],
    layout: null,
  });
  let stack: readonly UndoEntry[] = [];
  for (const label of ["1", "2", "3"]) stack = pushUndo(stack, entry(label), 2);
  assert.deepEqual(
    stack.map((e) => e.label),
    ["2", "3"],
  );
  assert.equal(stack.at(-1)?.label, "3");
  // 前と後が同じ（書き換えなかった）なら積まない。
  const same: UndoEntry = {
    label: "x",
    changes: [{ path: "story/a.scn", before: "a", after: "a" }],
    layout: null,
  };
  assert.equal(pushUndo(stack, same, 2), stack);
});

function synopsis(
  route: string | null,
  file = `plot/${route ?? "none"}.md`,
): Synopsis {
  return { file, route, body: `${route ?? "全体"}の筋`, text: "" };
}

test("あらすじ（T4-36）：同じルートの列に付く。シーンの無いルートのあらすじは列を足す", () => {
  const plot = buildPlot(
    summaryOf([scene("s1", A, "灯"), scene("s2", B, "紬")], [], "s1"),
    { synopses: [synopsis("紬"), synopsis("湊"), synopsis(null)] },
  );
  assert.deepEqual(
    plot.columns.map((c) => [c.key, c.label, c.synopsis?.file ?? null]),
    [
      ["灯", "灯", null],
      ["紬", "紬", "plot/紬.md"],
      ["湊", "湊", "plot/湊.md"],
      ["", "ルート未設定", "plot/none.md"],
    ],
  );
  // シーンの無い列にも、レーンごとに空のセル（章の末尾の挿入位置）がある。
  assert.deepEqual(
    cell(plot, A, "湊").slots.map((s) => [s.route, s.place]),
    [["湊", { kind: "end" }]],
  );
});

test("未配置（T4-36）：採用で、まだ昇格していないメモ。保留は切り替えで足す", () => {
  const idea = (
    file: string,
    status: string,
    promoted: string | null,
  ): Idea => ({
    file,
    text: "x",
    status,
    tags: [],
    promoted_to: promoted,
    target: null,
    body: "x",
    problems: [],
  });
  const ideas = [
    idea("ideas/a.md", "採用", null),
    idea("ideas/b.md", "採用", "scene/s1"),
    idea("ideas/c.md", "保留", null),
    idea("ideas/d.md", "未整理", null),
    { ...idea("ideas/e.md", "採用", null), text: null },
  ];
  assert.deepEqual(
    unplacedIdeas(ideas, false).map((i) => i.file),
    ["ideas/a.md"],
  );
  assert.deepEqual(
    unplacedIdeas(ideas, true).map((i) => i.file),
    ["ideas/a.md", "ideas/c.md"],
  );
});

test("AI の結果を列に結ぶ（T4-37）：依頼したルートの結果だけ。実行中と、依頼したルートの分からない結果は見せない", () => {
  const ok = (extra: Record<string, unknown>) =>
    ({
      kind: "ok",
      run: 1,
      scene: null,
      summary: null,
      summaryProblem: null,
      proposals: [],
      model: "m",
      written: null,
      wroteOk: false,
      skeleton: [],
      branches: [],
      ideas: [],
      ideaCandidates: [],
      fields: [],
      created: [],
      notes: [],
      unread: [],
      tokens: "",
      ...extra,
    }) as unknown as RunResult;
  const draft = ok({ request: JSON.stringify({ route: "灯", direction: "" }) });
  assert.equal(plotResultOf(draft, false, "灯"), draft);
  assert.equal(plotResultOf(draft, false, "紬"), undefined);
  assert.equal(plotResultOf(draft, true, "灯"), undefined);
  assert.equal(plotResultOf(ok({}), false, null), undefined);
  const none = ok({ request: JSON.stringify({ route: null, direction: "" }) });
  assert.equal(plotResultOf(none, false, null), none);
  const failed = {
    kind: "failed",
    run: 2,
    scene: null,
    message: "x",
  } as RunResult;
  assert.equal(plotResultOf(failed, false, "灯"), failed);

  const skeleton = ok({ request: "灯", preview: true });
  assert.equal(skeletonResultOf(skeleton, false, "灯"), skeleton);
  assert.equal(skeletonResultOf(skeleton, false, "紬"), undefined);
  assert.equal(skeletonResultOf(skeleton, false, null), undefined);
  // AI実行の画面で書いた骨格（候補として持っていない）は重ねない。
  assert.equal(skeletonResultOf(ok({ request: "灯" }), false, "灯"), undefined);

  // カード案（T4-38）も、依頼した列にだけ見せる。
  const candidates = ok({
    request: JSON.stringify({
      route: "灯",
      direction: "",
      at: { kind: "after", scene: "s021" },
      count: 3,
    }),
  });
  assert.equal(plotResultOf(candidates, false, "灯"), candidates);
  assert.equal(plotResultOf(candidates, false, null), undefined);
});

test("カード案を出す位置の文（T4-38）", () => {
  assert.equal(
    plotAtText({ kind: "replace", scene: "s014" }),
    "s014 の差し替え",
  );
  assert.equal(
    plotAtText({ kind: "before", scene: "s013a" }),
    "s013a の前に入るカード",
  );
  assert.equal(
    plotAtText({ kind: "after", scene: "s021" }),
    "s021 の後ろに入るカード",
  );
});
