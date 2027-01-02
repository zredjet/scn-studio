// 解像度 3 段階・全編仮稿ワークスペースと既読/未読マークのテスト（Phase 7 Wave 3、T7-05、D106）。

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import type {
  ReviewSummary,
  SceneSummary,
  Summary,
  SummaryChangeImpact,
} from "../src/core/types.ts";
import { lineMarkKind } from "../src/editor/provenance.ts";
import {
  buildChapterLaneView,
  buildWholeStoryOutline,
  formatSummaryImpact,
  listStoryRoutes,
  sceneDensityOf,
  unreadSummaryLabel,
} from "../src/story/model.ts";

function makeScene(
  id: string,
  file: string,
  opts: {
    title?: string;
    route?: string | null;
    summary?: string | null;
    chars?: number;
    is_stub?: boolean;
  } = {},
): SceneSummary {
  return {
    id,
    title: opts.title ?? id,
    file,
    span: [0, 10],
    meta: {
      route: opts.route ?? null,
      status: opts.is_stub ? "stub" : "draft",
      summary: opts.summary ?? null,
      tags: [],
      extra: {},
    },
    is_stub: opts.is_stub ?? false,
    chars: opts.chars ?? 0,
    choices: 0,
  };
}

function makeSummary(): Summary {
  return {
    start_scene: "s01",
    target_chars: 10000,
    chapters: [
      { file: "story/ch01.scn", title: "第1章" },
      { file: "story/ch02.scn", title: "第2章" },
    ],
    scenes: [
      makeScene("s01", "story/ch01.scn", {
        title: "プロローグ",
        route: "共通",
        summary: "放課後の校舎で二人が出会う",
        chars: 600,
      }),
      makeScene("s02", "story/ch01.scn", {
        title: "灯の寄り道",
        route: "灯",
        summary: "灯と喫茶店へ行く",
        chars: 1500,
      }),
      makeScene("s03", "story/ch01.scn", {
        title: "紬の図書室",
        route: "紬",
        summary: "紬と古い本を探す",
        chars: 0,
        is_stub: true,
      }),
      makeScene("s04", "story/ch02.scn", {
        title: "灯の決意",
        route: "灯",
        chars: 200,
      }),
    ],
    edges: [
      {
        from: "s01",
        to: "s02",
        kind: "jump",
        via: "choice",
        label: "灯と帰る",
        cond_text: null,
        span: [0, 1],
      },
      {
        from: "s01",
        to: "s03",
        kind: "jump",
        via: "choice",
        label: "図書室へ行く",
        cond_text: null,
        span: [0, 1],
      },
      {
        from: "s02",
        to: "s04",
        kind: "jump",
        via: "direct",
        label: null,
        cond_text: null,
        span: [0, 1],
      },
    ],
    diagnostics: [],
  };
}

function makeReview(): ReviewSummary {
  return {
    total_chars: 2300,
    reviewed_chars: 800,
    unread_ai_chars: 1500,
    unread_ai_lines: 12,
    unread_ai_scenes: 1,
    unread_line_ids: ["a1b2", "c3d4"],
    reviewed_line_ids: ["e5f6"],
    scenes: [
      {
        scene_id: "s01",
        title: "プロローグ",
        file: "story/ch01.scn",
        route: "共通",
        kind: "reviewed",
        total_chars: 600,
        reviewed_chars: 600,
        unread_ai_chars: 0,
        reviewed_ai_lines: 0,
        unread_ai_lines: 0,
        has_unassigned_ai_lines: false,
        ai_line_ids: [],
        unread_line_ids: [],
      },
      {
        scene_id: "s02",
        title: "灯の寄り道",
        file: "story/ch01.scn",
        route: "灯",
        kind: "unread_ai",
        total_chars: 1500,
        reviewed_chars: 0,
        unread_ai_chars: 1500,
        reviewed_ai_lines: 0,
        unread_ai_lines: 12,
        has_unassigned_ai_lines: false,
        ai_line_ids: ["a1b2", "c3d4"],
        unread_line_ids: ["a1b2", "c3d4"],
      },
    ],
    gate: {
      blocked: false,
      unread_scenes: 1,
      unread_chars: 1500,
      scene_limit: 3,
      char_limit: 4000,
      first_unread_scene: "s02",
      message: null,
    },
    problems: [],
  };
}

test("紙面密度とルート一覧の判定（T7-05）", () => {
  const summary = makeSummary();
  assert.deepEqual(listStoryRoutes(summary), ["共通", "灯", "紬"]);
  const [s0, s1, s2, s3] = summary.scenes;
  assert.ok(s0 && s1 && s2 && s3);
  assert.equal(sceneDensityOf(s0), "medium");
  assert.equal(sceneDensityOf(s1), "dense");
  assert.equal(sceneDensityOf(s2), "stub");
  assert.equal(sceneDensityOf(s3), "light");
});

test("全編ビュー（L1）：1ルート選択時は共通＋選択ルートを縦表示し他ルートを折りたたむ", () => {
  const outline = buildWholeStoryOutline(makeSummary(), makeReview(), "灯");
  assert.equal(outline.totalScenes, 4);
  assert.equal(outline.visibleScenes, 3);
  assert.equal(outline.chapters.length, 2);
  const ch1 = outline.chapters[0];
  assert.ok(ch1);
  assert.deepEqual(
    ch1.scenes.map((r) => r.scene.id),
    ["s01", "s02"],
  );
  // s01 から「紬」ルートへの分岐が折りたたみ帯として付く。
  const s01Row = ch1.scenes[0];
  assert.ok(s01Row);
  assert.equal(s01Row.foldedBranches.length, 1);
  assert.equal(s01Row.foldedBranches[0]?.targetRoute, "紬");
  assert.equal(s01Row.foldedBranches[0]?.targetSceneId, "s03");
  assert.equal(ch1.unreadAiLines, 12);
});

test("章ビュー（L2）：選択章内のスタブと左右余白の分岐帯を抽出する", () => {
  const lane = buildChapterLaneView(
    makeSummary(),
    makeReview(),
    "story/ch01.scn",
    "灯",
  );
  assert.equal(lane.file, "story/ch01.scn");
  assert.deepEqual(
    lane.scenes.map((r) => r.scene.id),
    ["s01", "s02"],
  );
  // s01 -> s03（紬）が余白分岐帯に現れる。
  assert.equal(lane.ribbons.length, 1);
  assert.equal(lane.ribbons[0]?.direction, "outgoing");
  assert.equal(lane.ribbons[0]?.peerRoute, "紬");
  assert.deepEqual(lane.stubIds, []);

  const allLane = buildChapterLaneView(
    makeSummary(),
    makeReview(),
    "story/ch01.scn",
    null,
  );
  assert.deepEqual(allLane.stubIds, ["s03"]);
});

test("要約変更の波及コスト整形と未読サマリーラベル", () => {
  const impact: SummaryChangeImpact = {
    scene_id: "s01",
    self_chars: 600,
    self_is_stub: false,
    self_unread_ai_lines: 0,
    downstream_total: 3,
    downstream_written_scenes: 2,
    downstream_written_chars: 1700,
    downstream_stub_scenes: 1,
    downstream_human_reviewed_scenes: 1,
    downstream_scenes: [],
    upstream_unconfirmed_scenes: ["s00"],
  };
  const text = formatSummaryImpact(impact);
  assert.match(text.headline, /下流 3シーン/);
  assert.match(text.headline, /1,700字/);
  assert.match(text.caution ?? "", /人確認済み本文を含むシーンが 1件/);
  assert.match(text.upstreamNote ?? "", /s00/);

  assert.equal(unreadSummaryLabel(makeReview()), "未読AI 1シーン（1,500字）");
  assert.equal(unreadSummaryLabel(null), null);
});

test("エディタ行マーク：未読AI・既読確認済AI・人修正済AI・人執筆を区別する", () => {
  const origins = new Map([
    ["a1b2", "ai"],
    ["e5f6", "ai"],
    ["b7c8", "ai-edited"],
    ["d9e0", "human"],
  ]);
  const unread = new Set(["a1b2"]);

  assert.equal(
    lineMarkKind("灯「おはよう」 ^a1b2", origins, unread),
    "ai-unread",
  );
  assert.equal(
    lineMarkKind("灯「こんにちは」 ^e5f6", origins, unread),
    "ai-reviewed",
  );
  assert.equal(
    lineMarkKind("灯「こんばんは」 ^b7c8", origins, unread),
    "ai-edited",
  );
  assert.equal(lineMarkKind("　人の行。 ^d9e0", origins, unread), null);
  // 既読情報がまだ読まれていない（null）ときは従来の "ai" を返す。
  assert.equal(lineMarkKind("灯「おはよう」 ^a1b2", origins, null), "ai");
});

test("tri-review 回帰：ルート絞り込みで 0 件の章を選んでも第1章へ勝手にスナップバックせず、空白ルートで幽霊選択肢を出さない", () => {
  const base = makeSummary();
  const withBlankRoute: Summary = {
    ...base,
    scenes: [
      ...base.scenes,
      makeScene("s05", "story/ch02.scn", {
        title: "空白ルート",
        route: "   ",
        chars: 100,
      }),
    ],
  };
  // 空白のみの route は "共通" と同一扱いとなり、"ルート未設定" を重複追加しない。
  assert.deepEqual(listStoryRoutes(withBlankRoute), ["共通", "灯", "紬"]);

  // ch02 には "紬" ルートのシーンが無いが、ch02 を選んだまま 0 件レーンを返す（ch01 へ飛ばさない）。
  const lane = buildChapterLaneView(base, makeReview(), "story/ch02.scn", "紬");
  assert.equal(lane.file, "story/ch02.scn");
  assert.equal(lane.title, "第2章");
  assert.deepEqual(lane.scenes, []);
});

test("tri-review 回帰：.editor-pane[hidden] が display: none を持ち、未読AI行背景が選択ハイライトを隠さない透過色である", () => {
  const css = readFileSync(
    new URL("../src/styles/app.css", import.meta.url),
    "utf8",
  );
  assert.match(css, /\.editor-pane\[hidden\]\s*\{\s*display:\s*none;/);
  assert.match(
    css,
    /\.cm-ai-unread-line\s*\{[^}]*background:\s*color-mix\([^;]*transparent\)/,
  );
});
