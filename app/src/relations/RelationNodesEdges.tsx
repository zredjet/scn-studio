// キャラクター相関図（T5-14、D100）のカスタムノードとカスタムエッジ。

import {
  BaseEdge,
  EdgeLabelRenderer,
  type EdgeProps,
  Handle,
  type NodeProps,
  Position,
} from "@xyflow/react";
import { initialOf } from "../bible/fields.ts";
import { assetUrl } from "../core/api.ts";
import type { RelationEdgeKind, RelationNode } from "../core/types.ts";
import { computeRelationEdgeGeometry } from "./model.ts";

export interface CharacterNodeData extends Record<string, unknown> {
  readonly node: RelationNode;
  readonly matched: boolean;
  readonly dimmed: boolean;
}

export interface RelationEdgeData extends Record<string, unknown> {
  readonly edgeId: string;
  readonly label: string;
  readonly kind: RelationEdgeKind;
  readonly curvature: number;
  readonly isSelf: boolean;
  readonly selfIndex: number;
  readonly selected: boolean;
  readonly onSelect: (edgeId: string) => void;
  readonly onOpen: (edgeId: string) => void;
}

/** 相関図のキャラクターカードノード。 */
export function CharacterGraphNode({ data, selected }: NodeProps) {
  const d = data as CharacterNodeData;
  const node = d.node;
  const portraitSrc = node.portrait !== null ? assetUrl(node.portrait) : null;
  const cls = [
    "relation-node",
    selected ? "is-selected" : "",
    d.matched ? "is-matched" : "",
    d.dimmed ? "is-dimmed" : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div className={cls}>
      <Handle
        type="target"
        position={Position.Left}
        className="relation-handle"
      />
      <div className="relation-node-avatar">
        {portraitSrc !== null ? (
          <img
            src={portraitSrc}
            alt={node.name}
            loading="lazy"
            draggable={false}
          />
        ) : (
          <span className="bible-initial">{initialOf(node.name)}</span>
        )}
      </div>
      <div className="relation-node-body">
        <div className="relation-node-name">{node.name}</div>
        {node.role !== null && (
          <div className="relation-node-role" title={node.role}>
            {node.role}
          </div>
        )}
        <div className="relation-node-stats">
          <span>{node.scene_count}シーン</span>
          <span>関係{node.relation_count}</span>
        </div>
      </div>
      <Handle
        type="source"
        position={Position.Right}
        className="relation-handle"
      />
    </div>
  );
}

/**
 * 平行・双方向・自己ループの重なりを避ける相関図エッジ。
 * ラベル札は `<EdgeLabelRenderer>`（SVG 辺の外側ポータル）に描画されるため、フォーカス可能な `<button>` として
 * クリック選択・ダブルクリック開くを直接受け付ける。
 */
export function RelationGraphEdge({
  sourceX,
  sourceY,
  targetX,
  targetY,
  markerEnd,
  markerStart,
  style,
  data,
}: EdgeProps) {
  const d = data as RelationEdgeData | undefined;
  const kind = d?.kind ?? "relationship";
  const label = d?.label ?? "";
  const { path, labelX, labelY } = computeRelationEdgeGeometry({
    sourceX,
    sourceY,
    targetX,
    targetY,
    curvature: d?.curvature ?? 0,
    isSelf: d?.isSelf === true,
    selfIndex: d?.selfIndex ?? 0,
  });

  return (
    <>
      <BaseEdge
        path={path}
        markerEnd={markerEnd}
        markerStart={markerStart}
        style={style}
      />
      {label !== "" && d !== undefined && (
        <EdgeLabelRenderer>
          <button
            type="button"
            className={`relation-edge-label nodrag nopan is-${kind}${d.selected ? " is-selected" : ""}`}
            style={{
              transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)`,
            }}
            title={label}
            onClick={(e) => {
              e.stopPropagation();
              d.onSelect(d.edgeId);
            }}
            onDoubleClick={(e) => {
              e.stopPropagation();
              d.onOpen(d.edgeId);
            }}
          >
            {label}
          </button>
        </EdgeLabelRenderer>
      )}
    </>
  );
}

export const relationNodeTypes = { character: CharacterGraphNode };
export const relationEdgeTypes = { relation: RelationGraphEdge };
