// キャラクター相関図（T5-14、D100）の純粋計算モデル：自動配置、エッジ絞り込み、
// 平行・双方向・自己ループエッジの幾何計算、新規関係 ID の大文字小文字無視重複回避。

import type { LayoutPoint, RelationEdge, RelationNode } from "../core/types.ts";

export interface RelationFilter {
  readonly showReference: boolean;
  readonly showCoAppearance: boolean;
  /** `relationship` エッジの `relation_kind` 絞り込み（`null` で全表示）。 */
  readonly kindFilter: string | null;
}

/** フィルター条件に合うエッジを返す。 */
export function filterRelationEdges(
  edges: readonly RelationEdge[],
  filter: RelationFilter,
): readonly RelationEdge[] {
  return edges.filter((e) => {
    if (e.kind === "relationship") {
      if (filter.kindFilter !== null && e.relation_kind !== filter.kindFilter) {
        return false;
      }
      return true;
    }
    if (filter.kindFilter !== null) return false;
    if (e.kind === "reference") return filter.showReference;
    return filter.showCoAppearance;
  });
}

/** キャラクター検索に一致するか。 */
export function matchesCharacterQuery(
  node: RelationNode,
  query: string,
): boolean {
  const q = query.trim().toLowerCase();
  if (q === "") return true;
  return (
    node.name.toLowerCase().includes(q) ||
    node.id.toLowerCase().includes(q) ||
    (node.role ?? "").toLowerCase().includes(q)
  );
}

/**
 * キャラクターノードの自動配置座標を計算する（決定的な円形／2重リング配置）。
 * `Map` で返すことで `constructor`・`toString`・`__proto__` のような ID でもプロトタイプ衝突しない。
 */
export function computeAutoPositions(
  nodes: readonly RelationNode[],
  edges: readonly RelationEdge[],
): ReadonlyMap<string, LayoutPoint> {
  const out = new Map<string, LayoutPoint>();
  const n = nodes.length;
  if (n === 0) return out;
  if (n === 1) {
    const only = nodes[0];
    if (only !== undefined) out.set(only.id, { x: 320, y: 240 });
    return out;
  }

  const degree = new Map<string, number>();
  for (const node of nodes) degree.set(node.id, 0);
  for (const edge of edges) {
    const w = edge.kind === "relationship" ? 3 : 1;
    degree.set(edge.from, (degree.get(edge.from) ?? 0) + w);
    if (edge.to !== edge.from) {
      degree.set(edge.to, (degree.get(edge.to) ?? 0) + w);
    }
  }

  const sorted = [...nodes].sort((a, b) => {
    const d = (degree.get(b.id) ?? 0) - (degree.get(a.id) ?? 0);
    if (d !== 0) return d;
    return a.id.localeCompare(b.id);
  });

  const cx = 440;
  const cy = 320;

  if (n <= 10) {
    const rx = Math.max(210, n * 48);
    const ry = Math.max(165, n * 36);
    sorted.forEach((node, i) => {
      const angle = -Math.PI / 2 + (2 * Math.PI * i) / n;
      out.set(node.id, {
        x: Math.round(cx + rx * Math.cos(angle)),
        y: Math.round(cy + ry * Math.sin(angle)),
      });
    });
    return out;
  }

  const innerCount = Math.min(6, Math.floor(n / 3));
  const outerCount = n - innerCount;
  const innerRx = 220;
  const innerRy = 175;
  const outerRx = Math.max(440, outerCount * 42);
  const outerRy = Math.max(330, outerCount * 32);

  sorted.forEach((node, i) => {
    if (i < innerCount) {
      const angle = -Math.PI / 2 + (2 * Math.PI * i) / innerCount;
      out.set(node.id, {
        x: Math.round(cx + innerRx * Math.cos(angle)),
        y: Math.round(cy + innerRy * Math.sin(angle)),
      });
    } else {
      const oi = i - innerCount;
      const angle = -Math.PI / 2 + (2 * Math.PI * oi) / outerCount;
      out.set(node.id, {
        x: Math.round(cx + outerRx * Math.cos(angle)),
        y: Math.round(cy + outerRy * Math.sin(angle)),
      });
    }
  });
  return out;
}

export interface EdgeCurveLayout {
  readonly curvature: number;
  /** 同一キャラ上の自己ループ番号（0, 1, 2...。ループ高さの展開に使う）。 */
  readonly selfIndex: number;
}

/**
 * 同じキャラ組の複数・双方向エッジ、および同一キャラ上の複数自己ループに重ならない曲率・ループ番号を割り当てる。
 */
export function computeEdgeLayouts(
  edges: readonly RelationEdge[],
): ReadonlyMap<string, EdgeCurveLayout> {
  const pairGroups = new Map<string, RelationEdge[]>();
  const selfGroups = new Map<string, RelationEdge[]>();

  for (const edge of edges) {
    if (edge.from === edge.to) {
      const list = selfGroups.get(edge.from);
      if (list === undefined) selfGroups.set(edge.from, [edge]);
      else list.push(edge);
      continue;
    }
    const key =
      edge.from < edge.to
        ? `${edge.from}\u0000${edge.to}`
        : `${edge.to}\u0000${edge.from}`;
    const list = pairGroups.get(key);
    if (list === undefined) pairGroups.set(key, [edge]);
    else list.push(edge);
  }

  const out = new Map<string, EdgeCurveLayout>();
  for (const list of pairGroups.values()) {
    if (list.length === 1) {
      const only = list[0];
      if (only !== undefined) {
        out.set(only.id, { curvature: 0, selfIndex: 0 });
      }
      continue;
    }
    const mid = (list.length - 1) / 2;
    list.forEach((edge, idx) => {
      const mag = (idx - mid) * 56;
      const sign = edge.from < edge.to ? 1 : -1;
      out.set(edge.id, { curvature: mag * sign, selfIndex: 0 });
    });
  }
  for (const list of selfGroups.values()) {
    list.forEach((edge, idx) => {
      out.set(edge.id, { curvature: 0, selfIndex: idx });
    });
  }
  return out;
}

/** エッジの SVG パスとラベル中央座標を計算する（自己ループ・一致端点フォールバック対応）。 */
export function computeRelationEdgeGeometry(params: {
  readonly sourceX: number;
  readonly sourceY: number;
  readonly targetX: number;
  readonly targetY: number;
  readonly curvature: number;
  readonly isSelf: boolean;
  readonly selfIndex: number;
}): {
  readonly path: string;
  readonly labelX: number;
  readonly labelY: number;
} {
  const { sourceX, sourceY, targetX, targetY, curvature, isSelf, selfIndex } =
    params;
  if (isSelf) {
    const rx = 56 + selfIndex * 22;
    const ry = 54 + selfIndex * 30;
    const cx1 = sourceX + rx;
    const cy1 = sourceY - ry;
    const cx2 = targetX - rx;
    const cy2 = targetY - ry;
    return {
      path: `M ${sourceX} ${sourceY} C ${cx1} ${cy1}, ${cx2} ${cy2}, ${targetX} ${targetY}`,
      labelX: (sourceX + targetX) / 2,
      labelY: sourceY - ry - 6,
    };
  }
  const dx = targetX - sourceX;
  const dy = targetY - sourceY;
  const len = Math.hypot(dx, dy);
  if (len < 1) {
    // 端点同士が重なった場合でも 0 長パスにせず上方向へ小さな弧を描く。
    const lift = 36 + Math.abs(curvature);
    const cx = sourceX;
    const cy = sourceY - lift;
    return {
      path: `M ${sourceX} ${sourceY} Q ${cx} ${cy} ${targetX} ${targetY}`,
      labelX: sourceX,
      labelY: sourceY - lift * 0.5,
    };
  }
  const nx = -dy / len;
  const ny = dx / len;
  const cx = (sourceX + targetX) / 2 + nx * curvature;
  const cy = (sourceY + targetY) / 2 + ny * curvature;
  return {
    path: `M ${sourceX} ${sourceY} Q ${cx} ${cy} ${targetX} ${targetY}`,
    labelX: 0.25 * sourceX + 0.5 * cx + 0.25 * targetX,
    labelY: 0.25 * sourceY + 0.5 * cy + 0.25 * targetY,
  };
}

/** 既存の ID 集合（大文字小文字を無視して macOS/Windows FS 衝突も回避）と重ならない ASCII ID を提案する。 */
export function suggestRelationshipId(
  fromId: string,
  toId: string,
  existingIds: Iterable<string>,
): string {
  const lowerTaken = new Set<string>();
  for (const id of existingIds) lowerTaken.add(id.toLowerCase());
  const clean = (s: string) =>
    s.replace(/[^A-Za-z0-9_]+/g, "_").replace(/^_+|_+$/g, "") || "char";
  const base = `${clean(fromId)}_${clean(toId)}`;
  if (!lowerTaken.has(base.toLowerCase())) return base;
  for (let n = 2; n < 1000; n += 1) {
    const candidate = `${base}_${n}`;
    if (!lowerTaken.has(candidate.toLowerCase())) return candidate;
  }
  return `${base}_${Date.now()}`;
}

/** `Record<string, LayoutPoint>` をプロトタイプ継承に強い `Map` へ安全に変換する。 */
export function toPointMap(
  record: Readonly<Record<string, LayoutPoint>> | undefined,
): Map<string, LayoutPoint> {
  const map = new Map<string, LayoutPoint>();
  if (record === undefined) return map;
  for (const key of Object.keys(record)) {
    const pt = record[key];
    if (pt !== undefined) map.set(key, pt);
  }
  return map;
}
