// キャラクター相関図（T5-14、D100）：設定DB画面の「相関図」表示。
// `@xyflow/react` でキャラクターノードと関係／参照／共演エッジを描画し、設定DB・本文への双方向ジャンプ、
// `layout.json` の `relation` への座標保存、ノード間ドラッグ接続による新規関係作成を提供する。

import {
  Background,
  type Connection,
  type Edge,
  MarkerType,
  type Node,
  type NodeChange,
  ReactFlow,
  ReactFlowProvider,
  useNodesInitialized,
  useNodesState,
  useReactFlow,
  useStore,
} from "@xyflow/react";
import {
  type FormEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { isComposingKey } from "../bible/fields.ts";
import {
  confirm,
  createRelationship,
  readLayout,
  relationGraph,
  writeLayout,
} from "../core/api.ts";
import type {
  BibleWritten,
  LayoutPoint,
  RelationEdge,
  RelationGraph,
  RelationNode,
  SceneSummary,
  Summary,
} from "../core/types.ts";
import { Icon } from "../shell/icons.tsx";
import { Dialog } from "../shell/Overlay.tsx";
import {
  PanelResizeHandle,
  PanelWidthBar,
} from "../shell/PanelLayoutContext.tsx";
import {
  computeAutoPositions,
  computeEdgeLayouts,
  filterRelationEdges,
  matchesCharacterQuery,
  suggestRelationshipId,
  toPointMap,
} from "./model.ts";
import {
  type CharacterNodeData,
  type RelationEdgeData,
  relationEdgeTypes,
  relationNodeTypes,
} from "./RelationNodesEdges.tsx";

export type RelationSelection =
  | { readonly kind: "none" }
  | { readonly kind: "node"; readonly id: string }
  | { readonly kind: "edge"; readonly id: string };

interface Props {
  readonly projectRoot: string;
  readonly visible: boolean;
  readonly settingsVersion: number;
  readonly savedVersion: number;
  readonly layoutVersion: number;
  readonly summary: Summary;
  readonly scenes: readonly SceneSummary[];
  /** 設定DBのエントリ（一覧・フォーム表示へ切り替えて開く）。 */
  readonly onOpenEntry: (path: string) => void;
  /** 本文のシーンを開く。 */
  readonly onOpenScene: (scene: SceneSummary) => void;
  /** 一覧・フォーム表示へ戻る。 */
  readonly onSwitchToList: () => void;
  /** 新規関係エントリ作成後に設定DBとアプリ全体を更新する。 */
  readonly onWritten: (written: BibleWritten) => void;
}

const SAVE_DELAY_MS = 400;
const REFRESH_DELAY_MS = 300;

function tokenColor(name: string): string {
  return getComputedStyle(document.documentElement)
    .getPropertyValue(name)
    .trim();
}

function FitRelationOnLoad({
  ids,
  idSignature,
  fitSeq,
  ready,
}: {
  readonly ids: ReadonlySet<string>;
  readonly idSignature: string;
  readonly fitSeq: number;
  readonly ready: boolean;
}) {
  const initialized = useNodesInitialized();
  const flow = useReactFlow();
  const width = useStore((s) => s.width);
  const height = useStore((s) => s.height);
  const nodes = useStore((s) => s.nodes);
  const doneKeyRef = useRef<string | null>(null);

  useEffect(() => {
    const key = `${fitSeq}\u0000${idSignature}`;
    if (
      !ready ||
      !initialized ||
      width <= 0 ||
      height <= 0 ||
      doneKeyRef.current === key
    ) {
      return;
    }
    if (
      nodes.length === 0 ||
      nodes.length !== ids.size ||
      nodes.some((n) => {
        const internal = flow.getInternalNode(n.id);
        return (
          !ids.has(n.id) ||
          internal === undefined ||
          !internal.measured.width ||
          !internal.measured.height
        );
      })
    ) {
      return;
    }
    doneKeyRef.current = key;
    void flow.fitView({ padding: 0.16, maxZoom: 1.15 });
  }, [
    ready,
    initialized,
    width,
    height,
    fitSeq,
    idSignature,
    flow,
    nodes,
    ids,
  ]);

  return null;
}

function RelationZoomControl() {
  const flow = useReactFlow();
  const zoom = useStore((s) => s.transform[2]);
  return (
    <fieldset className="zoom-control" aria-label="拡大率">
      <button
        type="button"
        className="btn btn-icon"
        aria-label="縮小"
        title="縮小"
        onClick={() => void flow.zoomOut()}
      >
        −
      </button>
      <button
        type="button"
        className="zoom-value"
        title="全体を収める"
        onClick={() => void flow.fitView({ padding: 0.16, maxZoom: 1.15 })}
      >
        {Math.round(zoom * 100)}%
      </button>
      <button
        type="button"
        className="btn btn-icon"
        aria-label="拡大"
        title="拡大"
        onClick={() => void flow.zoomIn()}
      >
        ＋
      </button>
    </fieldset>
  );
}

export function RelationGraphView({
  projectRoot,
  visible,
  settingsVersion,
  savedVersion,
  layoutVersion,
  summary,
  scenes,
  onOpenEntry,
  onOpenScene,
  onSwitchToList,
  onWritten,
}: Props) {
  const [graph, setGraph] = useState<RelationGraph | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [savedLayout, setSavedLayout] = useState<
    ReadonlyMap<string, LayoutPoint>
  >(() => new Map());
  const [movedLayout, setMovedLayout] = useState<
    ReadonlyMap<string, LayoutPoint>
  >(() => new Map());
  const [layoutProblem, setLayoutProblem] = useState<string | null>(null);
  const [layoutLoaded, setLayoutLoaded] = useState(false);

  // 絞り込み・検索・選択。
  const [showReference, setShowReference] = useState(true);
  const [showCoAppearance, setShowCoAppearance] = useState(false);
  const [kindFilter, setKindFilter] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [selection, setSelection] = useState<RelationSelection>({
    kind: "none",
  });
  const [fitSeq, setFitSeq] = useState(0);
  const [reloadNonce, setReloadNonce] = useState(0);
  const [newRelDraft, setNewRelDraft] = useState<{
    readonly from: string;
    readonly to: string;
  } | null>(null);

  // テーマ変更に追従して矢印マーカー色・線色を更新する。
  const [themeKey, setThemeKey] = useState<string>(() =>
    typeof document === "undefined"
      ? "light"
      : (document.documentElement.dataset.theme ?? "light"),
  );
  useEffect(() => {
    if (
      typeof document === "undefined" ||
      typeof MutationObserver === "undefined"
    ) {
      return;
    }
    const root = document.documentElement;
    const sync = () => setThemeKey(root.dataset.theme ?? "light");
    sync();
    const obs = new MutationObserver(sync);
    obs.observe(root, { attributes: true, attributeFilter: ["data-theme"] });
    return () => obs.disconnect();
  }, []);

  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const graphRef = useRef(graph);
  graphRef.current = graph;
  const loadedOnceRef = useRef(false);
  const reqSeqRef = useRef(0);
  const layoutStateRef = useRef<"ok" | "invalid" | "unreadable">("ok");
  const layoutReadSeqRef = useRef(0);
  const layoutEpochRef = useRef(0);
  const writeChainRef = useRef<Promise<void>>(Promise.resolve());
  const pendingRef = useRef<Map<string, readonly [number, number]>>(new Map());
  const inFlightKeysRef = useRef<Set<string>>(new Set());
  const saveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const flushLayout = useCallback(() => {
    if (saveTimerRef.current !== null) {
      clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    if (pendingRef.current.size === 0) return;
    const entries = [...pendingRef.current.entries()];
    pendingRef.current.clear();
    if (layoutStateRef.current !== "ok") return;

    const batch = Object.fromEntries(entries) as Record<
      string,
      readonly [number, number]
    >;
    const epoch = layoutEpochRef.current;
    const root = projectRoot;
    for (const [k] of entries) inFlightKeysRef.current.add(k);

    writeChainRef.current = writeChainRef.current
      .then(() => writeLayout("relation", batch, false, root))
      .then(() => {
        if (!mountedRef.current || layoutEpochRef.current !== epoch) return;
        setSavedLayout((prev) => {
          const next = new Map(prev);
          for (const [k, [x, y]] of entries) {
            next.set(k, { x, y });
          }
          return next;
        });
        setMovedLayout((prev) => {
          const next = new Map(prev);
          for (const [k] of entries) {
            if (!pendingRef.current.has(k)) {
              next.delete(k);
            }
          }
          return next;
        });
        setError(null);
      })
      .catch((e: unknown) => {
        if (mountedRef.current && layoutEpochRef.current === epoch) {
          setError(`配置を保存できません：${String(e)}`);
        }
      })
      .finally(() => {
        for (const [k] of entries) inFlightKeysRef.current.delete(k);
      });
  }, [projectRoot]);

  // アンマウント時も `projectRoot` ガード付きで未保存座標を安全にフラッシュする（他作品切替時はバックエンドが無視）。
  useEffect(() => () => flushLayout(), [flushLayout]);

  const scheduleMoves = useCallback(
    (
      moves: readonly {
        readonly id: string;
        readonly x: number;
        readonly y: number;
      }[],
    ) => {
      if (moves.length === 0) return;
      setMovedLayout((prev) => {
        const next = new Map(prev);
        for (const m of moves) {
          next.set(m.id, { x: m.x, y: m.y });
        }
        return next;
      });
      for (const m of moves) {
        pendingRef.current.set(m.id, [m.x, m.y]);
      }
      if (saveTimerRef.current !== null) clearTimeout(saveTimerRef.current);
      saveTimerRef.current = setTimeout(flushLayout, SAVE_DELAY_MS);
    },
    [flushLayout],
  );

  // 相関図データを取得する（初回は即座に、設定や本文の更新時は 300ms デバウンス）。
  useEffect(() => {
    void settingsVersion;
    void savedVersion;
    void summary;
    void reloadNonce;
    const seq = ++reqSeqRef.current;
    const delay = loadedOnceRef.current ? REFRESH_DELAY_MS : 0;
    const timer = setTimeout(() => {
      setLoading(true);
      relationGraph()
        .then((data) => {
          if (!mountedRef.current || reqSeqRef.current !== seq) return;
          loadedOnceRef.current = true;
          setGraph(data);
          setError(null);
        })
        .catch((e: unknown) => {
          if (!mountedRef.current || reqSeqRef.current !== seq) return;
          setError(String(e));
        })
        .finally(() => {
          if (mountedRef.current && reqSeqRef.current === seq) {
            setLoading(false);
          }
        });
    }, delay);
    return () => {
      clearTimeout(timer);
      reqSeqRef.current += 1;
    };
  }, [settingsVersion, savedVersion, summary, reloadNonce]);

  // `layout.json` の `relation` 座標を読む（古い応答・自動整列後の遅延応答を破棄）。
  useEffect(() => {
    void layoutVersion;
    const seq = ++layoutReadSeqRef.current;
    const epoch = layoutEpochRef.current;
    readLayout()
      .then((loaded) => {
        if (
          !mountedRef.current ||
          layoutReadSeqRef.current !== seq ||
          layoutEpochRef.current !== epoch
        ) {
          return;
        }
        setSavedLayout(toPointMap(loaded.layout.relation));
        setLayoutProblem(loaded.problem);
        layoutStateRef.current = loaded.state;
        setLayoutLoaded(true);
        setMovedLayout((prev) => {
          const next = new Map<string, LayoutPoint>();
          for (const [k, pt] of prev.entries()) {
            if (pendingRef.current.has(k) || inFlightKeysRef.current.has(k)) {
              next.set(k, pt);
            }
          }
          return next;
        });
      })
      .catch((e: unknown) => {
        if (!mountedRef.current || layoutReadSeqRef.current !== seq) return;
        setLayoutLoaded(true);
        setError(String(e));
      });
  }, [layoutVersion]);

  // 作品に実在する関係種別（絞り込みプルダウン用）。
  const usedKinds = useMemo(() => {
    const set = new Set<string>();
    for (const e of graph?.edges ?? []) {
      if (e.kind === "relationship" && e.relation_kind !== null) {
        set.add(e.relation_kind);
      }
    }
    return [...set];
  }, [graph]);

  // 削除・変更で消えた種別フィルタは自動的に "すべて" へ戻す。
  const activeKindFilter =
    kindFilter !== null && usedKinds.includes(kindFilter) ? kindFilter : null;

  const visibleEdges = useMemo(() => {
    if (graph === null) return [];
    return filterRelationEdges(graph.edges, {
      showReference,
      showCoAppearance,
      kindFilter: activeKindFilter,
    });
  }, [graph, showReference, showCoAppearance, activeKindFilter]);

  const autoPositions = useMemo(() => {
    if (graph === null) return new Map<string, LayoutPoint>();
    return computeAutoPositions(graph.nodes, graph.edges);
  }, [graph]);

  const edgeLayouts = useMemo(
    () => computeEdgeLayouts(visibleEdges),
    [visibleEdges],
  );

  const handleOpenEntry = useCallback(
    (path: string) => {
      flushLayout();
      onOpenEntry(path);
    },
    [flushLayout, onOpenEntry],
  );

  const handleSwitchToList = useCallback(() => {
    flushLayout();
    onSwitchToList();
  }, [flushLayout, onSwitchToList]);

  const handleSelectEdge = useCallback((edgeId: string) => {
    setSelection({ kind: "edge", id: edgeId });
  }, []);

  const handleOpenEdge = useCallback(
    (edgeId: string) => {
      const found = graphRef.current?.edges.find((x) => x.id === edgeId);
      if (found?.entry_path != null) {
        handleOpenEntry(found.entry_path);
      }
    },
    [handleOpenEntry],
  );

  const flowNodesData = useMemo((): Node<CharacterNodeData>[] => {
    if (graph === null) return [];
    const trimmed = query.trim();
    return graph.nodes.map((node) => {
      const pos = movedLayout.get(node.id) ??
        savedLayout.get(node.id) ??
        autoPositions.get(node.id) ?? { x: 0, y: 0 };
      const matched = trimmed !== "" && matchesCharacterQuery(node, trimmed);
      const dimmed = trimmed !== "" && !matched;
      return {
        id: node.id,
        type: "character",
        position: { x: pos.x, y: pos.y },
        selected: selection.kind === "node" && selection.id === node.id,
        data: { node, matched, dimmed },
      };
    });
  }, [graph, movedLayout, savedLayout, autoPositions, query, selection]);

  const flowEdges = useMemo((): Edge<RelationEdgeData>[] => {
    void themeKey;
    // 3テーマすべてで WCAG 非テキスト 3:1 以上を確保する高コントラスト線色を使う。
    const accent = tokenColor("--accent") || "#3343b8";
    const relLine = tokenColor("--text-2") || "#454d59";
    const refLine = tokenColor("--ai") || "#0b5d57";
    const coLine = tokenColor("--text-3") || "#6a727d";

    return visibleEdges.map((edge) => {
      const isSelected = selection.kind === "edge" && selection.id === edge.id;
      const stroke = isSelected
        ? accent
        : edge.kind === "relationship"
          ? relLine
          : edge.kind === "reference"
            ? refLine
            : coLine;
      const strokeWidth = isSelected
        ? 2.5
        : edge.kind === "relationship"
          ? 1.9
          : 1.4;
      const strokeDasharray =
        edge.kind === "relationship"
          ? undefined
          : edge.kind === "reference"
            ? "5 4"
            : "2 4";
      const marker = {
        type: MarkerType.ArrowClosed,
        width: 14,
        height: 14,
        color: stroke,
      };
      const layout = edgeLayouts.get(edge.id) ?? { curvature: 0, selfIndex: 0 };
      return {
        id: edge.id,
        type: "relation",
        source: edge.from,
        target: edge.to,
        selected: isSelected,
        markerEnd: edge.kind === "co_appearance" ? undefined : marker,
        markerStart:
          edge.kind === "relationship" && edge.bidirectional
            ? marker
            : undefined,
        style: { stroke, strokeWidth, strokeDasharray },
        data: {
          edgeId: edge.id,
          label: edge.label,
          kind: edge.kind,
          curvature: layout.curvature,
          isSelf: edge.from === edge.to,
          selfIndex: layout.selfIndex,
          selected: isSelected,
          onSelect: handleSelectEdge,
          onOpen: handleOpenEdge,
        },
      };
    });
  }, [
    visibleEdges,
    edgeLayouts,
    selection,
    themeKey,
    handleSelectEdge,
    handleOpenEdge,
  ]);

  const [rfNodes, setRfNodes, onNodesChange] = useNodesState(flowNodesData);
  useEffect(() => {
    setRfNodes((prev) => {
      const draggingById = new Map<string, Node<CharacterNodeData>>();
      for (const n of prev) {
        if (n.dragging) draggingById.set(n.id, n);
      }
      if (draggingById.size === 0) return flowNodesData;
      return flowNodesData.map((n) => {
        const live = draggingById.get(n.id);
        return live === undefined
          ? n
          : { ...n, position: live.position, dragging: true };
      });
    });
  }, [flowNodesData, setRfNodes]);

  const handleNodesChange = useCallback(
    (changes: NodeChange<Node<CharacterNodeData>>[]) => {
      onNodesChange(changes);
      const settled: { id: string; x: number; y: number }[] = [];
      for (const ch of changes) {
        if (
          ch.type === "position" &&
          ch.dragging === false &&
          ch.position !== undefined
        ) {
          settled.push({
            id: ch.id,
            x: Math.round(ch.position.x),
            y: Math.round(ch.position.y),
          });
        }
      }
      if (settled.length > 0) scheduleMoves(settled);
    },
    [onNodesChange, scheduleMoves],
  );

  const handleNodeDragStop = useCallback(
    (_event: unknown, node: Node, nodes: Node[]) => {
      const moved = nodes.length > 0 ? nodes : [node];
      scheduleMoves(
        moved.map((n) => ({
          id: n.id,
          x: Math.round(n.position.x),
          y: Math.round(n.position.y),
        })),
      );
    },
    [scheduleMoves],
  );

  const nodeIds = useMemo(
    () => new Set((graph?.nodes ?? []).map((n) => n.id)),
    [graph],
  );
  const idSignature = useMemo(
    () => [...nodeIds].sort().join("\u0001"),
    [nodeIds],
  );

  const handleAutoArrange = useCallback(() => {
    if (!layoutLoaded) return;
    const manual =
      savedLayout.size > 0 ||
      movedLayout.size > 0 ||
      pendingRef.current.size > 0;
    const run = () => {
      if (saveTimerRef.current !== null) {
        clearTimeout(saveTimerRef.current);
        saveTimerRef.current = null;
      }
      pendingRef.current.clear();
      layoutEpochRef.current += 1;
      const epoch = layoutEpochRef.current;
      const root = projectRoot;
      setSavedLayout(new Map());
      setMovedLayout(new Map());
      writeChainRef.current = writeChainRef.current
        .then(() => writeLayout("relation", {}, true, root))
        .then(() => {
          if (!mountedRef.current || layoutEpochRef.current !== epoch) return;
          layoutStateRef.current = "ok";
          setLayoutProblem(null);
          setError(null);
          setFitSeq((s) => s + 1);
        })
        .catch((e: unknown) => {
          if (mountedRef.current && layoutEpochRef.current === epoch) {
            setError(`配置を保存できません：${String(e)}`);
          }
        });
    };
    if (!manual) {
      run();
      return;
    }
    void confirm(
      "相関図で動かした位置を破棄して、自動で並べ直しますか？",
      "自動整列",
    ).then((ok) => {
      if (ok) run();
    });
  }, [layoutLoaded, savedLayout, movedLayout, projectRoot]);

  const handleConnect = useCallback((conn: Connection) => {
    if (conn.source === null || conn.target === null) return;
    setNewRelDraft({ from: conn.source, to: conn.target });
  }, []);

  // 選択中のノード・エッジ詳細。
  const selectedNode: RelationNode | null = useMemo(() => {
    if (graph === null || selection.kind !== "node") return null;
    return graph.nodes.find((n) => n.id === selection.id) ?? null;
  }, [graph, selection]);

  const selectedEdge: RelationEdge | null = useMemo(() => {
    if (graph === null || selection.kind !== "edge") return null;
    return graph.edges.find((e) => e.id === selection.id) ?? null;
  }, [graph, selection]);

  const nodeNameById = useMemo(
    () => new Map((graph?.nodes ?? []).map((n) => [n.id, n.name])),
    [graph],
  );
  const sceneById = useMemo(
    () => new Map(scenes.map((s) => [s.id, s])),
    [scenes],
  );

  // 選択ノードに紐づく関係エッジ一覧。
  const selectedNodeEdges = useMemo(() => {
    if (graph === null || selectedNode === null) return [];
    return graph.edges.filter(
      (e) =>
        e.kind === "relationship" &&
        (e.from === selectedNode.id || e.to === selectedNode.id),
    );
  }, [graph, selectedNode]);

  // 既存の relationship エントリ ID 集合（不完全・警告エントリも含めコアから受け取る）。
  const existingRelIds = useMemo(
    () => new Set(graph?.existing_relationship_ids ?? []),
    [graph],
  );

  const coEdgeCount = useMemo(
    () => (graph?.edges ?? []).filter((e) => e.kind === "co_appearance").length,
    [graph],
  );

  return (
    <ReactFlowProvider>
      <div className="relation-main">
        <div className="work-head relation-toolbar">
          <fieldset className="mode-switch" aria-label="設定DBの表示">
            <button
              type="button"
              aria-pressed={false}
              onClick={handleSwitchToList}
            >
              一覧・フォーム
            </button>
            <button type="button" aria-pressed={true} onClick={() => {}}>
              相関図
            </button>
          </fieldset>

          <label className="flow-filter">
            関係
            <select
              value={activeKindFilter ?? ""}
              onChange={(e) =>
                setKindFilter(e.target.value === "" ? null : e.target.value)
              }
            >
              <option value="">すべて</option>
              {usedKinds.map((k) => (
                <option key={k} value={k}>
                  {k}
                </option>
              ))}
            </select>
          </label>

          <label className="flow-filter">
            <input
              type="checkbox"
              checked={showReference}
              disabled={activeKindFilter !== null}
              onChange={(e) => setShowReference(e.target.checked)}
            />
            キャラ参照
          </label>

          <label className="flow-filter">
            <input
              type="checkbox"
              checked={showCoAppearance}
              disabled={activeKindFilter !== null}
              onChange={(e) => setShowCoAppearance(e.target.checked)}
            />
            同一シーン共演
          </label>

          <label className="search relation-search">
            <Icon name="search" size={14} />
            <input
              type="search"
              placeholder="人物を探す"
              aria-label="相関図の人物を探す"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>

          <span className="flow-spacer" />

          {layoutProblem !== null && (
            <span className="flow-problem" role="status">
              {layoutProblem}
            </span>
          )}
          {error !== null && (
            <span className="flow-problem" role="alert">
              {error}
            </span>
          )}

          <button
            type="button"
            className="btn btn-sm"
            disabled={(graph?.nodes.length ?? 0) < 2}
            title="新しい関係エントリを作って相関図へ追加する（ノード同士をドラッグでつないでも作れます）"
            onClick={() => {
              const first = graph?.nodes[0]?.id;
              const second = graph?.nodes[1]?.id ?? first;
              if (first !== undefined && second !== undefined) {
                setNewRelDraft({ from: first, to: second });
              }
            }}
          >
            ＋ 関係を追加
          </button>
          <button
            type="button"
            className="btn btn-sm"
            disabled={!layoutLoaded}
            onClick={handleAutoArrange}
          >
            自動整列
          </button>
          <RelationZoomControl />
        </div>

        <div className="relation-canvas">
          {loading && graph === null ? (
            <p className="placeholder">相関図を組み立てています…</p>
          ) : graph !== null && graph.nodes.length === 0 ? (
            <p className="placeholder">
              キャラクターがまだ登録されていません。「一覧・フォーム」からキャラクターを作成すると、ここに相関図が表示されます。
            </p>
          ) : (
            <ReactFlow
              id="relation-graph"
              nodes={rfNodes}
              edges={flowEdges}
              nodeTypes={relationNodeTypes}
              edgeTypes={relationEdgeTypes}
              minZoom={0.25}
              maxZoom={2}
              deleteKeyCode={null}
              selectionKeyCode={null}
              multiSelectionKeyCode={null}
              onNodesChange={handleNodesChange}
              onNodeDragStop={handleNodeDragStop}
              onConnect={handleConnect}
              onNodeClick={(_e, n) => setSelection({ kind: "node", id: n.id })}
              onNodeDoubleClick={(_e, n) => {
                const target = graph?.nodes.find((x) => x.id === n.id);
                if (target !== undefined) handleOpenEntry(target.path);
              }}
              onEdgeClick={(_e, edge) =>
                setSelection({ kind: "edge", id: edge.id })
              }
              onEdgeDoubleClick={(_e, edge) => handleOpenEdge(edge.id)}
              onPaneClick={() => setSelection({ kind: "none" })}
            >
              <Background gap={24} size={1} />
              <FitRelationOnLoad
                ids={nodeIds}
                idSignature={idSignature}
                fitSeq={fitSeq}
                ready={layoutLoaded && visible}
              />
            </ReactFlow>
          )}
        </div>
      </div>

      {/* 右の文脈パネル：`<PanelResizeHandle />` を兄弟直前に、`<PanelWidthBar />` を最上部に配置 */}
      <PanelResizeHandle />
      <aside className="relation-panel ctx-column" aria-label="相関図の詳細">
        <PanelWidthBar />
        <div className="panel-head">
          <h2 className="h-label">
            {selectedNode !== null
              ? "人物の詳細"
              : selectedEdge !== null
                ? "関係の詳細"
                : "キャラクター相関図"}
          </h2>
        </div>
        <div className="panel-body relation-detail">
          {selectedNode === null && selectedEdge === null && graph !== null && (
            <div className="overview-summary-box">
              <dl className="overview-kv">
                <dt className="overview-kv-key">キャラクター</dt>
                <dd className="overview-kv-val">{graph.nodes.length} 名</dd>
                <dt className="overview-kv-key">関係エントリ</dt>
                <dd className="overview-kv-val">
                  {graph.edges.filter((e) => e.kind === "relationship").length}{" "}
                  件
                </dd>
                <dt className="overview-kv-key">キャラ間参照</dt>
                <dd className="overview-kv-val">
                  {graph.edges.filter((e) => e.kind === "reference").length} 件
                </dd>
                <dt className="overview-kv-key">同一シーン共演</dt>
                <dd className="overview-kv-val">{coEdgeCount} 組</dd>
              </dl>
              {graph.co_appearance_truncated && (
                <p className="overview-notice" role="status">
                  同一シーン共演の組数が多いため、共演回数の多い上位{" "}
                  {coEdgeCount} 組までを表示しています。
                </p>
              )}
              <p className="overview-hint">
                人物ノードまたは関係の線・ラベルをクリックすると詳細が出ます。ダブルクリックで設定DBへ即移動し、ノードの右の点から別ノードへドラッグすると新しい関係を作れます。
              </p>
              {graph.warnings.length > 0 && (
                <div className="overview-detail-block">
                  <h4>確認が必要な関係（{graph.warnings.length}）</h4>
                  <ul className="overview-jump-list">
                    {graph.warnings.map((w) => (
                      <li key={`${w.entry_path}\u0000${w.message}`}>
                        <button
                          type="button"
                          className="overview-jump-btn"
                          onClick={() => handleOpenEntry(w.entry_path)}
                        >
                          <span>{w.message}</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </div>
          )}

          {selectedNode !== null && (
            <div className="overview-summary-box">
              <div className="overview-detail-head">
                <strong>{selectedNode.name}</strong>
                <code>{selectedNode.id}</code>
              </div>
              {selectedNode.role !== null && (
                <p className="overview-meta">{selectedNode.role}</p>
              )}
              <p className="overview-meta">
                登場 {selectedNode.scene_count} シーン ・ 台詞{" "}
                {selectedNode.line_count} 行 ・ 関係{" "}
                {selectedNode.relation_count} 件
              </p>
              <div className="relation-detail-actions">
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  onClick={() => handleOpenEntry(selectedNode.path)}
                >
                  設定DBで開く
                </button>
                {(graph?.nodes.length ?? 0) >= 2 && (
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => {
                      const other =
                        graph?.nodes.find((n) => n.id !== selectedNode.id)
                          ?.id ?? selectedNode.id;
                      setNewRelDraft({ from: selectedNode.id, to: other });
                    }}
                  >
                    この人物の関係を追加
                  </button>
                )}
              </div>

              <div className="overview-detail-block">
                <h4>紐づく関係（{selectedNodeEdges.length}）</h4>
                {selectedNodeEdges.length === 0 ? (
                  <p className="overview-hint">
                    関係エントリはまだありません。
                  </p>
                ) : (
                  <ul className="overview-jump-list">
                    {selectedNodeEdges.map((edge) => {
                      const partnerId =
                        edge.from === selectedNode.id ? edge.to : edge.from;
                      const partnerName =
                        nodeNameById.get(partnerId) ?? partnerId;
                      return (
                        <li key={edge.id}>
                          <button
                            type="button"
                            className="overview-jump-btn"
                            onClick={() =>
                              setSelection({ kind: "edge", id: edge.id })
                            }
                          >
                            <span>
                              {edge.from === selectedNode.id ? "→ " : "← "}
                              {partnerName}
                            </span>
                            <span className="overview-jump-meta">
                              {edge.label}
                            </span>
                          </button>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </div>

              <div className="overview-detail-block">
                <h4>登場シーン（{selectedNode.scene_count}）</h4>
                {selectedNode.scenes.length === 0 ? (
                  <p className="overview-hint">
                    本文での登場シーンはまだありません。
                  </p>
                ) : (
                  <>
                    <ul className="overview-jump-list">
                      {selectedNode.scenes.map((sc) => {
                        const target = sc.exists
                          ? sceneById.get(sc.id)
                          : undefined;
                        return (
                          <li key={sc.id}>
                            {target !== undefined ? (
                              <button
                                type="button"
                                className="overview-jump-btn"
                                onClick={() => onOpenScene(target)}
                              >
                                <span>{sc.title}</span>
                                <span className="overview-jump-meta">
                                  #{sc.id}
                                </span>
                              </button>
                            ) : (
                              <span className="overview-broken-note">
                                #{sc.id}（見つかりません）
                              </span>
                            )}
                          </li>
                        );
                      })}
                    </ul>
                    {selectedNode.scene_count > selectedNode.scenes.length && (
                      <p className="overview-hint">
                        全 {selectedNode.scene_count} シーンのうち先頭{" "}
                        {selectedNode.scenes.length} 件を表示しています。
                      </p>
                    )}
                  </>
                )}
              </div>
            </div>
          )}

          {selectedEdge !== null && (
            <div className="overview-summary-box">
              <div className="overview-detail-head">
                <strong>
                  {nodeNameById.get(selectedEdge.from) ?? selectedEdge.from}{" "}
                  {selectedEdge.bidirectional ? "↔" : "→"}{" "}
                  {nodeNameById.get(selectedEdge.to) ?? selectedEdge.to}
                </strong>
                <span className="overview-badge">{selectedEdge.label}</span>
              </div>

              {selectedEdge.entry_path !== null && (
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  onClick={() => {
                    if (selectedEdge.entry_path !== null) {
                      handleOpenEntry(selectedEdge.entry_path);
                    }
                  }}
                >
                  {selectedEdge.kind === "relationship"
                    ? "関係エントリを設定DBで開く"
                    : "参照元を設定DBで開く"}
                </button>
              )}

              {selectedEdge.kind === "relationship" && (
                <>
                  {selectedEdge.from_view !== null && (
                    <div className="overview-detail-block">
                      <h4>
                        {nodeNameById.get(selectedEdge.from) ??
                          selectedEdge.from}
                        から見た相手
                      </h4>
                      <p>{selectedEdge.from_view}</p>
                    </div>
                  )}
                  {selectedEdge.to_view !== null && (
                    <div className="overview-detail-block">
                      <h4>
                        {nodeNameById.get(selectedEdge.to) ?? selectedEdge.to}
                        から見た相手
                      </h4>
                      <p>{selectedEdge.to_view}</p>
                    </div>
                  )}
                  {selectedEdge.start !== null && (
                    <div className="overview-detail-block">
                      <h4>始まり</h4>
                      <p>{selectedEdge.start}</p>
                    </div>
                  )}
                  {selectedEdge.change !== null && (
                    <div className="overview-detail-block">
                      <h4>物語での変化</h4>
                      <p>{selectedEdge.change}</p>
                    </div>
                  )}
                  {selectedEdge.secret !== null && (
                    <div className="overview-detail-block">
                      <h4>隠していること</h4>
                      <p>{selectedEdge.secret}</p>
                    </div>
                  )}
                </>
              )}

              {selectedEdge.kind === "reference" && (
                <p className="overview-meta">
                  項目 <code>{selectedEdge.field_key ?? ""}</code>{" "}
                  からの参照です。
                </p>
              )}

              {selectedEdge.scenes.length > 0 && (
                <div className="overview-detail-block">
                  <h4>
                    {selectedEdge.kind === "co_appearance"
                      ? `共演シーン（${selectedEdge.weight ?? selectedEdge.scenes.length}）`
                      : `大事なシーン（${selectedEdge.scenes.length}）`}
                  </h4>
                  <ul className="overview-jump-list">
                    {selectedEdge.scenes.map((sc) => {
                      const target = sc.exists
                        ? sceneById.get(sc.id)
                        : undefined;
                      return (
                        <li key={sc.id}>
                          {target !== undefined ? (
                            <button
                              type="button"
                              className="overview-jump-btn"
                              onClick={() => onOpenScene(target)}
                            >
                              <span>{sc.title}</span>
                              <span className="overview-jump-meta">
                                #{sc.id}
                              </span>
                            </button>
                          ) : (
                            <span className="overview-broken-note">
                              #{sc.id}（見つかりません）
                            </span>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                  {selectedEdge.kind === "co_appearance" &&
                    selectedEdge.weight !== null &&
                    selectedEdge.weight > selectedEdge.scenes.length && (
                      <p className="overview-hint">
                        全 {selectedEdge.weight} シーンのうち先頭{" "}
                        {selectedEdge.scenes.length} 件を表示しています。
                      </p>
                    )}
                </div>
              )}
            </div>
          )}
        </div>
      </aside>

      {newRelDraft !== null && graph !== null && (
        <NewRelationDialog
          projectRoot={projectRoot}
          graph={graph}
          initialFrom={newRelDraft.from}
          initialTo={newRelDraft.to}
          existingIds={existingRelIds}
          onClose={() => setNewRelDraft(null)}
          onCreated={(written, edgeId) => {
            setNewRelDraft(null);
            onWritten(written);
            setReloadNonce((n) => n + 1);
            setSelection({ kind: "edge", id: edgeId });
          }}
        />
      )}
    </ReactFlowProvider>
  );
}

/** 相関図上から新しい `relationship` エントリを原子的に作成するダイアログ。 */
function NewRelationDialog({
  projectRoot,
  graph,
  initialFrom,
  initialTo,
  existingIds,
  onClose,
  onCreated,
}: {
  readonly projectRoot: string;
  readonly graph: RelationGraph;
  readonly initialFrom: string;
  readonly initialTo: string;
  readonly existingIds: ReadonlySet<string>;
  readonly onClose: () => void;
  readonly onCreated: (written: BibleWritten, edgeId: string) => void;
}) {
  const [from, setFrom] = useState(initialFrom);
  const [to, setTo] = useState(initialTo);
  const [kind, setKind] = useState(graph.relationship_kinds[0] ?? "その他");
  const [id, setId] = useState(() =>
    suggestRelationshipId(initialFrom, initialTo, existingIds),
  );
  const [idEdited, setIdEdited] = useState(false);
  const [fromView, setFromView] = useState("");
  const [toView, setToView] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const submittingRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const nameOf = (cid: string) =>
    graph.nodes.find((n) => n.id === cid)?.name ?? cid;

  const updatePair = (nextFrom: string, nextTo: string) => {
    setFrom(nextFrom);
    setTo(nextTo);
    if (!idEdited) {
      setId(suggestRelationshipId(nextFrom, nextTo, existingIds));
    }
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (submittingRef.current || busy) return;
    const cleanId = id.trim();
    if (!/^[A-Za-z0-9_]+$/.test(cleanId)) {
      setErr("ID は半角英数字と _ だけで指定してください");
      return;
    }
    submittingRef.current = true;
    setBusy(true);
    setErr(null);
    try {
      const created = await createRelationship({
        id: cleanId,
        from,
        to,
        kind,
        fromView: fromView.trim() === "" ? null : fromView.trim(),
        toView: toView.trim() === "" ? null : toView.trim(),
        expectedRoot: projectRoot,
      });
      if (!mountedRef.current) return;
      if (created.edit.kind !== "created") {
        setErr("関係エントリを作成できませんでした");
        return;
      }
      onCreated(created, `rel:${created.edit.path}`);
    } catch (e) {
      if (mountedRef.current) {
        setErr(String(e));
      }
    } finally {
      submittingRef.current = false;
      if (mountedRef.current) setBusy(false);
    }
  };

  return (
    <Dialog
      title="新しい関係を追加"
      closable={!busy}
      onClose={() => {
        if (!busy) onClose();
      }}
      width={480}
    >
      <form
        className="relation-dialog-form"
        onKeyDown={(e) => {
          if (e.key === "Enter" && isComposingKey(e)) {
            e.preventDefault();
          }
        }}
        onSubmit={(e) => void handleSubmit(e)}
      >
        {graph.relationship_type_id === null && (
          <p className="overview-notice" role="status">
            この作品にはまだ「関係（relationship）」型がありません。作成時に標準テンプレートから自動で追加します。
          </p>
        )}
        <div className="relation-dialog-pair">
          <label>
            人物（from）
            <select
              value={from}
              disabled={busy}
              onChange={(e) => updatePair(e.target.value, to)}
            >
              {graph.nodes.map((n) => (
                <option key={n.id} value={n.id}>
                  {n.name}（{n.id}）
                </option>
              ))}
            </select>
          </label>
          <label>
            相手（to）
            <select
              value={to}
              disabled={busy}
              onChange={(e) => updatePair(from, e.target.value)}
            >
              {graph.nodes.map((n) => (
                <option key={n.id} value={n.id}>
                  {n.name}（{n.id}）
                </option>
              ))}
            </select>
          </label>
        </div>

        <div className="relation-dialog-pair">
          <label>
            関係の種類
            <select
              value={kind}
              disabled={busy}
              onChange={(e) => setKind(e.target.value)}
            >
              {graph.relationship_kinds.map((k) => (
                <option key={k} value={k}>
                  {k}
                </option>
              ))}
            </select>
          </label>
          <label>
            エントリ ID（英数字と _）
            <input
              value={id}
              disabled={busy}
              pattern="[A-Za-z0-9_]+"
              required
              onChange={(e) => {
                setId(e.target.value);
                setIdEdited(true);
              }}
            />
          </label>
        </div>

        <label>
          {nameOf(from)}から見た{nameOf(to)}（任意）
          <textarea
            rows={2}
            value={fromView}
            disabled={busy}
            onChange={(e) => setFromView(e.target.value)}
          />
        </label>
        <label>
          {nameOf(to)}から見た{nameOf(from)}（任意）
          <textarea
            rows={2}
            value={toView}
            disabled={busy}
            onChange={(e) => setToView(e.target.value)}
          />
        </label>

        {err !== null && (
          <p className="bible-field-error" role="alert">
            {err}
          </p>
        )}

        <div className="relation-dialog-actions">
          <button
            type="button"
            className="btn"
            disabled={busy}
            onClick={onClose}
          >
            キャンセル
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy}>
            {busy ? "作成中…" : "関係を作る"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
