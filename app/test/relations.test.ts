// キャラクター相関図（T5-14、D100）のモデル・レイアウト・コマンドパレット回帰テスト。

import assert from "node:assert/strict";
import { test } from "node:test";
import { buildCommands } from "../src/app/commands.ts";
import type { RelationEdge, RelationNode } from "../src/core/types.ts";
import {
  computeAutoPositions,
  computeEdgeLayouts,
  computeRelationEdgeGeometry,
  filterRelationEdges,
  matchesCharacterQuery,
  suggestRelationshipId,
  toPointMap,
} from "../src/relations/model.ts";
import {
  maxContextWidth,
  presetWidth,
  workspaceWidthFor,
} from "../src/shell/layout.ts";
import { paletteCommands } from "../src/shell/palette.ts";
import { bibleStatus } from "../src/shell/status.ts";

function makeNode(
  id: string,
  name: string,
  role: string | null = null,
): RelationNode {
  return {
    id,
    path: `bible/entries/character/${id}.md`,
    name,
    role,
    portrait: null,
    scene_count: 1,
    line_count: 2,
    relation_count: 1,
    scenes: [],
  };
}

function makeEdge(
  id: string,
  kind: RelationEdge["kind"],
  from: string,
  to: string,
  relationKind: string | null = null,
): RelationEdge {
  return {
    id,
    kind,
    from,
    to,
    label: relationKind ?? id,
    bidirectional: false,
    entry_id: kind === "relationship" ? id : null,
    entry_path:
      kind === "relationship" ? `bible/entries/relationship/${id}.md` : null,
    entry_name: null,
    relation_kind: relationKind,
    from_view: null,
    to_view: null,
    start: null,
    change: null,
    secret: null,
    field_key: kind === "reference" ? "mentor" : null,
    weight: kind === "co_appearance" ? 2 : null,
    scenes: [],
  };
}

test("filterRelationEdges は種別フィルタと参照・共演トグルを正しく適用する", () => {
  const edges = [
    makeEdge("r1", "relationship", "a", "b", "幼なじみ"),
    makeEdge("r2", "relationship", "a", "c", "ライバル"),
    makeEdge("ref1", "reference", "a", "b"),
    makeEdge("co1", "co_appearance", "a", "b"),
  ];

  assert.deepEqual(
    filterRelationEdges(edges, {
      showReference: true,
      showCoAppearance: false,
      kindFilter: null,
    }).map((e) => e.id),
    ["r1", "r2", "ref1"],
  );

  assert.deepEqual(
    filterRelationEdges(edges, {
      showReference: false,
      showCoAppearance: true,
      kindFilter: null,
    }).map((e) => e.id),
    ["r1", "r2", "co1"],
  );

  assert.deepEqual(
    filterRelationEdges(edges, {
      showReference: true,
      showCoAppearance: true,
      kindFilter: "幼なじみ",
    }).map((e) => e.id),
    ["r1"],
  );
});

test("computeEdgeLayouts と computeRelationEdgeGeometry は双方向・複数自己ループ・一致端点を分離する", () => {
  const edges = [
    makeEdge("ab", "relationship", "a", "b", "師弟"),
    makeEdge("ba", "relationship", "b", "a", "ライバル"),
    makeEdge("ac", "relationship", "a", "c", "友人"),
    makeEdge("self1", "relationship", "a", "a", "葛藤"),
    makeEdge("self2", "reference", "a", "a"),
  ];
  const layouts = computeEdgeLayouts(edges);

  assert.deepEqual(layouts.get("ac"), { curvature: 0, selfIndex: 0 });
  const ab = layouts.get("ab");
  const ba = layouts.get("ba");
  assert.ok(ab !== undefined && ba !== undefined);
  assert.equal(ab.curvature, -28);
  assert.equal(ba.curvature, -28);

  // a(0,100) -> b(200,100) と b(200,100) -> a(0,100) でラベル Y が互いに反対側へ離れる。
  const geoAb = computeRelationEdgeGeometry({
    sourceX: 0,
    sourceY: 100,
    targetX: 200,
    targetY: 100,
    curvature: ab.curvature,
    isSelf: false,
    selfIndex: 0,
  });
  const geoBa = computeRelationEdgeGeometry({
    sourceX: 200,
    sourceY: 100,
    targetX: 0,
    targetY: 100,
    curvature: ba.curvature,
    isSelf: false,
    selfIndex: 0,
  });
  assert.ok(geoAb.labelY < 100);
  assert.ok(geoBa.labelY > 100);

  // 複数の自己ループは selfIndex で段階的に高さを変えて重ならない。
  const s1 = layouts.get("self1");
  const s2 = layouts.get("self2");
  assert.equal(s1?.selfIndex, 0);
  assert.equal(s2?.selfIndex, 1);
  const geoS1 = computeRelationEdgeGeometry({
    sourceX: 100,
    sourceY: 100,
    targetX: 100,
    targetY: 100,
    curvature: 0,
    isSelf: true,
    selfIndex: s1?.selfIndex ?? 0,
  });
  const geoS2 = computeRelationEdgeGeometry({
    sourceX: 100,
    sourceY: 100,
    targetX: 100,
    targetY: 100,
    curvature: 0,
    isSelf: true,
    selfIndex: s2?.selfIndex ?? 0,
  });
  assert.ok(geoS2.labelY < geoS1.labelY);

  // 端点が一致した非自己エッジも 0 長パスにならず弧を描く。
  const coincident = computeRelationEdgeGeometry({
    sourceX: 120,
    sourceY: 120,
    targetX: 120,
    targetY: 120,
    curvature: 28,
    isSelf: false,
    selfIndex: 0,
  });
  assert.ok(coincident.path.includes("Q "));
  assert.ok(coincident.labelY < 120);
});

test("computeAutoPositions と toPointMap は決定的かつプロトタイプ衝突 ID に対して安全", () => {
  assert.equal(computeAutoPositions([], []).size, 0);
  const single = computeAutoPositions([makeNode("a", "A")], []);
  assert.deepEqual(single.get("a"), { x: 320, y: 240 });

  const many = Array.from({ length: 12 }, (_, i) =>
    makeNode(`c${i}`, `キャラ${i}`),
  );
  const edges = [makeEdge("r1", "relationship", "c0", "c1", "友人")];
  const posA = computeAutoPositions(many, edges);
  const posB = computeAutoPositions([...many].reverse(), edges);
  assert.equal(posA.size, 12);
  for (const [id, pt] of posA.entries()) {
    assert.ok(Number.isInteger(pt.x) && Number.isInteger(pt.y));
    assert.deepEqual(posB.get(id), pt);
  }

  // constructor / toString / __proto__ の ID でもクラッシュ・衝突しない。
  const tricky = [
    makeNode("constructor", "コンストラクタ"),
    makeNode("toString", "文字列化"),
  ];
  const trickyPos = computeAutoPositions(tricky, []);
  assert.equal(trickyPos.size, 2);
  assert.ok(trickyPos.get("constructor") !== undefined);
  assert.ok(trickyPos.get("toString") !== undefined);

  const saved = toPointMap({ constructor: { x: 10, y: 20 } });
  assert.deepEqual(saved.get("constructor"), { x: 10, y: 20 });
  assert.equal(saved.get("toString"), undefined);
});

test("suggestRelationshipId は大文字小文字を無視して重複回避し matchesCharacterQuery が動く", () => {
  const existing = new Set(["Akari_Tsumugi", "AKARI_TSUMUGI_2"]);
  assert.equal(
    suggestRelationshipId("akari", "tsumugi", existing),
    "akari_tsumugi_3",
  );
  assert.equal(suggestRelationshipId("a-1", "b/2", new Set()), "a_1_b_2");

  const akari = makeNode("akari", "灯", "放送部員");
  assert.equal(matchesCharacterQuery(akari, ""), true);
  assert.equal(matchesCharacterQuery(akari, "放送"), true);
  assert.equal(matchesCharacterQuery(akari, "AKARI"), true);
  assert.equal(matchesCharacterQuery(akari, "生徒会"), false);
});

test("相関図・俯瞰のステータス・コマンドパレット・左一覧なしパネル幅が整合する", () => {
  const relStatus = bibleStatus({
    type: { name: "キャラクター", entries: 3 },
    types: 2,
    entries: 5,
    broken: 0,
    mode: "relations",
  });
  assert.equal(relStatus[1]?.text, "キャラクター相関図");

  const noop = () => {};
  const cmds = buildCommands({
    viewPrefs: {
      theme: "light",
      zoom: 100,
      focus: false,
      typewriter: false,
      gothic: false,
    },
    currentFile: null,
    buffers: { current: new Map() },
    lastCursor: { current: null },
    selectScreen: noop,
    updateViewPrefs: noop,
    setQuickOpen: noop,
    sendPreview: noop,
    playAtCursor: noop,
    onRename: async () => {},
    toggleMode: noop,
    onDeleteChapter: async () => {},
    aiFocus: false,
    canAiFocus: false,
    toggleAiFocus: noop,
    onOpenOverview: noop,
    onOpenRelations: noop,
  });

  // フロー画面上から俯瞰へ、設定DB画面上から相関図へコマンドパレットで直接切り替えられる。
  assert.ok(
    paletteCommands(cmds, "flow", "").some((c) => c.id === "screen-overview"),
  );
  assert.ok(
    paletteCommands(cmds, "bible", "").some((c) => c.id === "screen-relations"),
  );

  // 相関図（hasListOverride: false）は左一覧 248px を引かない広いワークスペース幅を使う。
  assert.equal(
    workspaceWidthFor(1440, "bible", false, false) -
      workspaceWidthFor(1440, "bible", false),
    248,
  );
  assert.ok(
    maxContextWidth(1440, "bible", false, false) >
      maxContextWidth(1440, "bible", false),
  );
  assert.ok(
    presetWidth("half", 1440, "bible", false, false) >
      presetWidth("half", 1440, "bible", false),
  );
});
