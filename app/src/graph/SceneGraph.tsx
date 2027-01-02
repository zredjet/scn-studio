// フローの画面（構造グラフ。docs/ui/mockups/03-flow.html、T1-9、D048）。
//
// - 粒度（ルート・章・シーン）を切り替える。データはコアの構造グラフ（`scene_graph`）。フローの画面を
//   開いているときだけ取りに行き、本文が変わったら少し待って取り直す。
// - ノードを動かしたら、その位置を `layout.json` に保存する（コアが書く）。保存した位置の無いノードは
//   自動で置く。「自動整列」はその粒度の保存した位置を捨てる。
// - ノードを選ぶと文脈パネルに出口・入口・変数を出し、ダブルクリックか「本文を開く」で本文へ移る。
// - フロー図からの編集（スタブの追加、辺を引く）はフェーズ2、AIの提案ノードはフェーズ3（T3-10）。提案ノードは、
//   選んだシーンの分岐案（AI の結果）を、元のシーンの次の列に点線の仮ノードとして重ねる（位置は保存しない）。
// - 「グラフ／プロット」で、同じデータを縦に見るプロット表示（`PlotView`。T4-34、D092）に切り替える。プロット表示は
//   シーンの粒度の構造グラフを使い、右パネルは共通。選んだシーンは App と共有する（本文の画面のカーソルとも合わせる）。

import {
  Background,
  type Edge,
  getViewportForBounds,
  MarkerType,
  type Node,
  ReactFlow,
  ReactFlowProvider,
  useNodesInitialized,
  useNodesState,
  useReactFlow,
  useStore,
} from "@xyflow/react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FindingFixAi } from "../ai/FindingFixDrawer.tsx";
import type { RunResult, TaskRunner } from "../ai/model.ts";
import { branchTargetText, proposalLetter, resultKey } from "../ai/model.ts";
import { bodyOfText } from "../bible/fields.ts";
import {
  addFlowEdge,
  addStub,
  adoptPlotDraft,
  confirm,
  deleteStub,
  editSceneCard,
  moveScene,
  projectOverview,
  promoteIdea,
  readIdeas,
  readLayout,
  readSynopses,
  restoreFiles,
  sceneGraph,
  writeAiSkeleton,
  writeLayout,
  writeSynopsis,
} from "../core/api.ts";
import type {
  BranchProposal,
  FileChange,
  GraphLevel,
  Idea,
  IrDiagnostic,
  Layout,
  LayoutPoint,
  PlotCandidate,
  PlotEditedResult,
  ProjectOverview,
  ReviewSummary,
  SceneGraphData,
  SceneSummary,
  Span,
  StoryWrittenResult,
  Summary,
  Synopses,
} from "../core/types.ts";
import { OverviewWorkspace } from "../overview/OverviewScreen.tsx";
import { WritingProgressBar } from "../scenes/WritingProgressBar.tsx";
import { useScreenStatus } from "../shell/StatusBar.tsx";
import { flowStatus } from "../shell/status.ts";
import { LabeledEdge } from "./edges.tsx";
import { EdgeDialog, type StubAt, StubDialog } from "./FlowEditDialogs.tsx";
import { FlowPanel } from "./FlowPanel.tsx";
import {
  buildFlow,
  LEVEL_LABELS,
  legendCounts,
  NO_ROUTE,
  newStubPosition,
  proposalOverlay,
  readableViewport,
  startSceneOf,
} from "./model.ts";
import { nodeTypes } from "./nodes.tsx";
import { type PlotAi, PlotAiPanel, skeletonResultFor } from "./PlotAiPanel.tsx";
import { DeleteDialog, MoveDialog, RouteDialog } from "./PlotDialogs.tsx";
import { PlotView } from "./PlotView.tsx";
import {
  buildPlot,
  type PlotCard,
  type PlotSlot,
  pushUndo,
  routeChangeFor,
  slotText,
  type UndoEntry,
  unplacedIdeas,
} from "./plot.ts";

/** フローの画面の表示：構造グラフ、プロット表示（T4-34）、俯瞰ダッシュボード（T5-13、D100）。 */
export type FlowView = "graph" | "plot" | "overview";

/** 辺の種類（ラベルを行き先の手前に置く辺。T3-1、H3）。 */
const edgeTypes = { labeled: LabeledEdge };

interface Props {
  readonly projectRoot: string;
  readonly sessionId?: number | null;
  readonly summary: Summary;
  readonly reviewSummary?: ReviewSummary | null;
  readonly checks: readonly IrDiagnostic[];
  readonly level: GraphLevel;
  readonly onLevel: (level: GraphLevel) => void;
  /** グラフかプロット表示か（T4-34）。 */
  readonly view: FlowView;
  readonly onView: (view: FlowView) => void;
  /** ほか（本文の画面のカーソル）で選んだシーン（T4-34）。 */
  readonly selectedScene: string | null;
  /** `layout.json` が外部で変わった回数（読み直す）。 */
  readonly layoutVersion: number;
  /** 本文を開く。 */
  readonly onOpen: (scene: SceneSummary) => void;
  /** 指定ファイルの位置（`@設定` 等）を本文で開く（俯瞰ダッシュボード用。T5-13）。 */
  readonly onOpenAt?: (file: string, span: Span) => void;
  /** 設定DBのエントリを開く（俯瞰ダッシュボード用。T5-13）。 */
  readonly onOpenEntry?: (path: string) => void;
  /** 設定DB・変数が変わった回数（俯瞰データの再取得用。T5-13）。 */
  readonly settingsVersion?: number;
  /** 本文の章（スタブを足す先）と、保存していない変更のある章（T2-9）。 */
  readonly chapters: readonly string[];
  readonly dirtyChapters: ReadonlySet<string>;
  /** 本文に書き足した（App がエディタと表示をそろえる）。 */
  readonly onStoryWritten: (result: StoryWrittenResult) => void;
  /** AI の分岐案（提案ノード。T3-10）。 */
  readonly ai: FlowAi;
  /** 選んでいるシーン（シーン表示で選んだときだけ。タイトルバーの再生が、そのシーンから始める。T4-17）。 */
  readonly onSelectScene: (id: string | null) => void;
  /** 企画の画面を開く（企画書とのずれの問題から。T4-18）。 */
  readonly onOpenConcept: () => void;
  /** アイデアメモを書いた（消したスタブを残した・取り消した。企画の画面が読み直す。T4-35）。 */
  readonly onIdeasWritten: () => void;
  /** あらすじを書いた（AI実行ワークベンチ等が最新あらすじを読み直す。T5-04）。 */
  readonly onPlotWritten: () => void;
  /** 共有する骨格候補の採用済み状態（AI実行ワークベンチと二重追加を防ぐ。T5-04）。 */
  readonly adoptedSkeleton: {
    readonly run: number;
    readonly ids: ReadonlySet<string>;
  } | null;
  readonly onMarkAdoptedSkeleton: (
    run: number,
    addedIds: readonly string[],
  ) => ReadonlySet<string>;
  /** アイデアメモとあらすじが変わった回数、画面を見せた回数（読み直す。T4-36）。 */
  readonly ideasVersion: number;
  readonly plotVersion: number;
  readonly shown: number;
  /** プロットへの AI 支援（T4-37）。 */
  readonly plotAi: PlotAi;
  /** 他画面から特定のあらすじ欄を開いて見せる指示（T4-41）。 */
  readonly focusSynopsis?: {
    readonly file: string | null;
    readonly route: string | null;
    readonly seq: number;
  } | null;
  /** Wave 1：プロット点検指摘カードからの 1 クリック修正ドロワー（T6-06）。 */
  readonly findingFix?: FindingFixAi;
}

/** フロー図の AI の分岐案（T3-10）。 */
export interface FlowAi {
  readonly runner: TaskRunner;
  /** 分岐案のタスクの最後の結果。 */
  readonly result: RunResult | undefined;
  /** 採用・却下した案。 */
  readonly hidden: ReadonlySet<string>;
  readonly onAdopt: (
    proposal: BranchProposal,
    key: string,
    model: string,
  ) => Promise<string>;
  readonly onReject: (key: string) => void;
}

/** 本文が変わってから、構造グラフを取り直すまでの時間（ミリ秒）。 */
const REFRESH_DELAY_MS = 300;
/** ノードを動かしてから、位置を保存するまでの時間（ミリ秒）。 */
const SAVE_DELAY_MS = 400;

const LEVELS: readonly GraphLevel[] = ["route", "chapter", "scene"];

const EMPTY_LAYOUT: Layout = {
  scene: {},
  chapter: {},
  route: {},
  relation: {},
};

/**
 * デザイントークンの色の値を読む。xyflow は矢印の色を SVG の id に入れるので、`var(--…)` のままでは渡さない。
 */
function tokenColor(name: string): string {
  return getComputedStyle(document.documentElement)
    .getPropertyValue(name)
    .trim();
}

/**
 * グラフを読み込んだときと、粒度を変えたときに1回、全体が収まるように表示し直す。ノードの大きさを
 * 計測し終えてから行う（測る前だと、はみ出す）。収めると節の文字が読めないほど小さくなるときは、読める縮尺で
 * 開始のノードのあたりを見せる（`start` は開始のノードのID。T4-13、U6）。
 */
function FitOnLoad({
  level,
  start,
  ids,
}: {
  readonly level: GraphLevel;
  readonly start: string | null;
  /** この粒度のノードのID（粒度を変えた直後は、前の粒度のノードが残っているので、届くまで待つ）。 */
  readonly ids: ReadonlySet<string>;
}) {
  const initialized = useNodesInitialized();
  const flow = useReactFlow();
  const width = useStore((s) => s.width);
  const height = useStore((s) => s.height);
  const nodes = useStore((s) => s.nodes);
  const fitted = useRef<GraphLevel | null>(null);
  useEffect(() => {
    if (!initialized || fitted.current === level) return;
    // この粒度のノードがそろい、大きさを計測し終えてから求める。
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
    fitted.current = level;
    // 収めた表示を先に求め（fitView と同じ式）、小さすぎるなら読める縮尺にする。
    const bounds = flow.getNodesBounds(nodes);
    const fit = getViewportForBounds(bounds, width, height, 0.2, 1, 0.08);
    const node = start === null ? undefined : flow.getInternalNode(start);
    const view = readableViewport(
      fit,
      bounds,
      node === undefined
        ? null
        : {
            ...node.internals.positionAbsolute,
            width: node.measured.width ?? 0,
            height: node.measured.height ?? 0,
          },
      { width, height },
    );
    void flow.setViewport(view ?? fit);
  }, [initialized, level, flow, start, width, height, nodes, ids]);
  return null;
}

export function SceneGraph({
  projectRoot,
  sessionId = null,
  summary,
  reviewSummary = null,
  checks,
  level,
  onLevel,
  view,
  onView,
  selectedScene: outerScene,
  layoutVersion,
  onOpen,
  onOpenAt,
  onOpenEntry,
  settingsVersion = 0,
  chapters,
  dirtyChapters,
  onStoryWritten,
  ai,
  onSelectScene,
  onOpenConcept,
  onIdeasWritten,
  onPlotWritten,
  adoptedSkeleton,
  onMarkAdoptedSkeleton,
  ideasVersion,
  plotVersion,
  shown,
  plotAi,
  focusSynopsis = null,
  findingFix,
}: Props) {
  /**
   * スタブを足す欄を開いているか（挿入位置から開いたときは、その位置とルート。T4-34。仮のカードからは、そのID。
   * T4-35）、書き足す辺（T2-9）。
   */
  const [stubOpen, setStubOpen] = useState<
    | {
        readonly at: StubAt | null;
        readonly id?: string;
        /** 未配置のメモから置く（T4-36）。 */
        readonly memo?: Idea;
        /** AI のカード案から足す（題名と要約の初めの値。`status: ai-draft`。T4-38）。 */
        readonly candidate?: PlotCandidate;
      }
    | false
  >(false);
  /** あらすじ（T4-36）。プロット表示のときだけ読む。 */
  const [synopses, setSynopses] = useState<Synopses | null>(null);
  /** アイデアメモ（未配置の欄。T4-36）と、保留も表示か。 */
  const [ideas, setIdeas] = useState<readonly Idea[]>([]);
  const [withHold, setWithHold] = useState(false);
  /** 「＋ ルート」の欄（T4-36）。 */
  const [routeOpen, setRouteOpen] = useState(false);
  /** プロット表示の取り消し（そのセッションの中で複数段。T4-35、R229）。 */
  const [undo, setUndo] = useState<readonly UndoEntry[]>([]);
  /** 動かす・消す前の確認の欄（T4-35）。 */
  const [moveTarget, setMoveTarget] = useState<{
    readonly card: PlotCard;
    readonly slot: PlotSlot;
  } | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<PlotCard | null>(null);
  const [edgeDraft, setEdgeDraft] = useState<{
    readonly from: string;
    readonly to: string;
  } | null>(null);
  const [graph, setGraph] = useState<SceneGraphData | null>(null);
  const [overview, setOverview] = useState<ProjectOverview | null>(null);
  const [overviewLoading, setOverviewLoading] = useState(false);
  const [overviewError, setOverviewError] = useState<string | null>(null);
  const [overviewNonce, setOverviewNonce] = useState(0);
  const overviewSeqRef = useRef(0);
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
    const observer = new MutationObserver(sync);
    observer.observe(root, {
      attributes: true,
      attributeFilter: ["data-theme"],
    });
    return () => observer.disconnect();
  }, []);
  const [layout, setLayout] = useState<Layout>(EMPTY_LAYOUT);
  const [problem, setProblem] = useState<string | null>(null);
  /** まだ保存していない、動かした位置（粒度ごと）。 */
  const [moved, setMoved] = useState<
    Record<GraphLevel, Record<string, LayoutPoint>>
  >({
    scene: {},
    chapter: {},
    route: {},
  });
  /** 章・ルートの粒度で選んでいるまとまり（シーンの選択は App と共有する `outerScene`。T4-34）。 */
  const [groupSelected, setGroupSelected] = useState<string | null>(null);
  const [route, setRoute] = useState<string | null>(null);
  const [showConditions, setShowConditions] = useState(true);
  const [error, setError] = useState<string | null>(null);
  /** まだ書いていない位置と、その粒度。 */
  const pending = useRef<{
    level: GraphLevel;
    positions: Record<string, [number, number]>;
  }>({ level, positions: {} });
  const saveTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** 取る構造グラフの粒度（プロット表示はシーンの粒度）。 */
  const graphLevel: GraphLevel = view === "plot" ? "scene" : level;

  // 構造グラフを取る（粒度が変わったとき、本文が変わったとき。俯瞰表示中はスキップ）。
  useEffect(() => {
    if (view === "overview") return;
    // 本文が変わったら（summary が新しくなったら）取り直す。
    void summary;
    const timer = setTimeout(() => {
      sceneGraph(graphLevel)
        .then((g) => {
          setGraph(g);
          setError(null);
        })
        .catch((e: unknown) => setError(String(e)));
    }, REFRESH_DELAY_MS);
    return () => clearTimeout(timer);
  }, [graphLevel, summary, view]);

  // 俯瞰ダッシュボードを取る（俯瞰表示を開いているときだけ。画面往復だけの shown では再集計しない。T5-13、D100）。
  useEffect(() => {
    if (view !== "overview") return;
    void summary;
    void settingsVersion;
    void overviewNonce;
    const seq = ++overviewSeqRef.current;
    const timer = setTimeout(() => {
      setOverviewLoading(true);
      projectOverview()
        .then((data) => {
          if (overviewSeqRef.current !== seq) return;
          setOverview(data);
          setOverviewError(null);
        })
        .catch((e: unknown) => {
          if (overviewSeqRef.current !== seq) return;
          setOverviewError(String(e));
        })
        .finally(() => {
          if (overviewSeqRef.current === seq) {
            setOverviewLoading(false);
          }
        });
    }, REFRESH_DELAY_MS);
    return () => {
      clearTimeout(timer);
      overviewSeqRef.current += 1;
    };
  }, [view, summary, settingsVersion, overviewNonce]);

  // 配置を読む（開いたとき、外部で変わったとき）。まだ書いていない位置は残す（読み直しで戻さない）。
  useEffect(() => {
    void layoutVersion;
    readLayout()
      .then((loaded) => {
        setLayout(loaded.layout);
        setProblem(loaded.problem);
        const waiting = pending.current;
        const keep = (lv: GraphLevel, m: Record<string, LayoutPoint>) =>
          lv !== waiting.level
            ? {}
            : Object.fromEntries(
                Object.entries(m).filter(([key]) =>
                  Object.hasOwn(waiting.positions, key),
                ),
              );
        setMoved((m) => ({
          scene: keep("scene", m.scene),
          chapter: keep("chapter", m.chapter),
          route: keep("route", m.route),
        }));
      })
      .catch((e: unknown) => setError(String(e)));
  }, [layoutVersion]);

  const scenesById = useMemo(
    () => new Map(summary.scenes.map((s) => [s.id, s])),
    [summary.scenes],
  );
  /**
   * 選んでいるもの：シーンを見ているとき（シーンの粒度とプロット表示）は App と共有するシーン（本文の画面の
   * カーソルのシーンとも合う。T4-34、R233）、章・ルートの粒度ではこの画面の中のまとまり。
   */
  const selected =
    graphLevel === "scene"
      ? outerScene !== null && scenesById.has(outerScene)
        ? outerScene
        : null
      : groupSelected;
  /** 人が選んだ（押した・キーで移った・足した）。シーンなら App に通知する（本文の画面のカーソルも合わせる）。 */
  const setSelected = useCallback(
    (id: string | null) => {
      if (graphLevel === "scene") onSelectScene(id);
      else setGroupSelected(id);
    },
    [graphLevel, onSelectScene],
  );
  /**
   * 粒度・表示を切り替える。選択を外す（まとまりの粒度へ移るときはシーンの選択も外す。ルートの絞り込みは、
   * シーンの粒度に戻ったときのために残す）。プロット表示とシーンの粒度の間では、選んだシーンを残す。
   */
  const switchTo = (nextView: FlowView, nextLevel: GraphLevel) => {
    setGroupSelected(null);
    if (nextView === "graph" && nextLevel !== "scene") onSelectScene(null);
    onView(nextView);
    onLevel(nextLevel);
  };

  /** プロット表示の書き込みを取り消し履歴に追加する（T4-35）。 */
  const record = (
    label: string,
    changes: readonly FileChange[] | undefined,
    layout: UndoEntry["layout"] = null,
    priorFieldProvenance?: UndoEntry["priorFieldProvenance"],
  ) => {
    if (changes === undefined) return;
    setUndo((u) =>
      pushUndo(u, { label, changes, layout, priorFieldProvenance }),
    );
  };
  /** 動かした・消した・戻した章をエディタと表示に入れる。メモを書いたら企画の画面に通知する。 */
  const applyEdited = (
    result: PlotEditedResult,
    changes: readonly FileChange[],
  ) => {
    for (const w of result.written) {
      onStoryWritten({
        file: w.file,
        text: w.text,
        summary: result.summary,
        checks: result.checks,
      });
    }
    if (changes.some((c) => c.path.startsWith("ideas/"))) onIdeasWritten();
  };
  /** フロー図の位置を、画面の中でも除く・戻す（コアが layout.json を書いた後。自分の書き込みは知らされない）。 */
  const setScenePosition = (id: string, point: LayoutPoint | null) => {
    const apply = (points: Readonly<Record<string, LayoutPoint>>) => {
      const rest = Object.fromEntries(
        Object.entries(points).filter(([key]) => key !== id),
      );
      return point === null ? rest : { ...rest, [id]: point };
    };
    setLayout((l) => ({ ...l, scene: apply(l.scene) }));
    setMoved((m) => ({ ...m, scene: apply(m.scene) }));
  };
  /** 足した骨格の候補（その回の共有採用済み ID と実在シーン ID の合算）。 */
  const adoptedFor = (run: number | undefined): ReadonlySet<string> => {
    const merged = new Set<string>(summary.scenes.map((s) => s.id));
    if (adoptedSkeleton !== null && adoptedSkeleton.run === run) {
      for (const id of adoptedSkeleton.ids) merged.add(id);
    }
    return merged;
  };
  /** 列に重ねる骨格の候補（その列に依頼して書かずに持ったもの。足したものは除く。T4-37）。 */
  const candidatesOf = (
    columns: readonly { readonly key: string; readonly route: string | null }[],
  ) => {
    for (const c of columns) {
      const result = skeletonResultFor(plotAi.skeleton, c.route);
      if (result?.kind !== "ok") continue;
      const adopted = adoptedFor(result.run);
      return {
        column: c.key,
        scenes: result.skeleton.filter((s) => !adopted.has(s.id)),
      };
    }
    return null;
  };

  /** 未配置のメモを挿入位置へ置く（スタブに昇格する。T4-36）。できなければ誤りの文。 */
  const placeMemo = async (
    memo: Idea,
    file: string,
    id: string,
    title: string,
    at: StubAt | null,
  ): Promise<string | null> => {
    if (memo.text === null) return "メモを読めません";
    try {
      const result = await promoteIdea(memo.file, memo.text, {
        kind: "scene",
        file,
        id,
        title,
        place: at?.place ?? { kind: "end" },
        route: at?.route ?? null,
      });
      const edit = result.edit;
      if (edit.kind === "conflict") {
        onIdeasWritten();
        return "メモが外部で変わっていました。読み直したので、もう一度置いてください";
      }
      if (edit.kind === "unsupported") return edit.message;
      if (edit.scene !== null) {
        onStoryWritten({
          file: edit.scene.file,
          text: edit.scene.text,
          summary: result.summary,
          checks: result.checks,
        });
      }
      onIdeasWritten();
      if (edit.kind === "memo_unwritten") {
        setError(
          `スタブは足しましたが、メモを書けませんでした：${edit.message}`,
        );
      } else {
        record(`メモを ${id} に置く`, edit.changes);
      }
      setSelected(id);
      return null;
    } catch (e) {
      return String(e);
    }
  };

  /** いちばん新しい操作を取り消す（後で変わっていれば戻さず、その段は捨てる）。 */
  const undoLast = () => {
    const entry = undo.at(-1);
    if (entry === undefined) return;
    setUndo((u) => u.slice(0, -1));
    restoreFiles(
      entry.changes,
      undefined,
      entry.priorFieldProvenance,
      sessionId,
    )
      .then((result) => {
        applyEdited(result, entry.changes);
        if (entry.changes.some((c) => c.path.startsWith("plot/"))) {
          reloadSynopses();
          onPlotWritten();
        }
        if (entry.layout !== null) {
          const { id, point } = entry.layout;
          setScenePosition(id, point);
          return writeLayout(
            "scene",
            { [id]: [point.x, point.y] },
            false,
            projectRoot,
          );
        }
        return undefined;
      })
      .then(() => setError(null))
      .catch((e: unknown) =>
        setError(`取り消せません（${entry.label}）：${String(e)}`),
      );
  };

  const routes = useMemo(() => {
    const list: string[] = [];
    for (const s of summary.scenes) {
      const r = s.meta.route ?? NO_ROUTE;
      if (!list.includes(r)) list.push(r);
    }
    return list;
  }, [summary.scenes]);

  // あらすじとアイデアメモを読む（プロット表示のとき。外部で変わったとき、書いたとき。T4-36）。
  const reloadSynopses = useCallback(() => {
    readSynopses()
      .then(setSynopses)
      .catch((e: unknown) => setError(`あらすじを読めません：${String(e)}`));
  }, []);
  useEffect(() => {
    void plotVersion;
    if (view === "plot") reloadSynopses();
  }, [view, plotVersion, reloadSynopses]);
  useEffect(() => {
    void ideasVersion;
    // 画面を見せるたびにも読み直す（企画の画面で採用にしたメモは、通知が来ないため）。
    void shown;
    if (view !== "plot") return;
    readIdeas()
      .then(setIdeas)
      .catch((e: unknown) => setError(`メモを読めません：${String(e)}`));
  }, [view, ideasVersion, shown]);

  // プロット表示（T4-34）。エンディングはシーンの粒度の構造グラフから。
  const plotAll = useMemo(() => {
    if (view !== "plot") return null;
    const endings = new Map<string, readonly string[]>();
    if (graph?.level === "scene") {
      for (const g of graph.groups) {
        if (g.id !== null && g.endings.length > 0) endings.set(g.id, g.endings);
      }
    }
    return { summary, endings, synopses: synopses?.synopses ?? [] };
  }, [view, graph, summary, synopses]);
  /** プロット表示の列（ルートの絞り込みの選択肢）。 */
  const plotColumns = useMemo(
    () => (plotAll === null ? [] : buildPlot(plotAll.summary, plotAll).columns),
    [plotAll],
  );
  const [plotRoute, setPlotRoute] = useState<string | null>(null);
  const plot = useMemo(
    () =>
      plotAll === null
        ? null
        : buildPlot(plotAll.summary, { ...plotAll, route: plotRoute }),
    [plotAll, plotRoute],
  );

  const flow = useMemo(() => {
    if (graph === null || graph.level !== level) return null;
    const saved = { ...layout[level], ...moved[level] };
    return buildFlow(graph, summary, saved, {
      selected,
      route: level === "scene" ? route : null,
      showConditions,
    });
  }, [graph, level, layout, moved, summary, selected, route, showConditions]);

  // 提案ノード（シーンの粒度で、分岐案の元のシーンがあるとき）。
  const overlay = useMemo(() => {
    const result = ai.result;
    if (level !== "scene" || result?.kind !== "ok" || result.scene === null)
      return null;
    const from = flow?.nodes.find((n) => n.id === result.scene);
    if (from === undefined) return null;
    const items = result.branches
      .map((p, i) => ({ p, i, key: resultKey(result.run, i) }))
      .filter(({ key }) => !ai.hidden.has(key))
      .map(({ p, i, key }) => ({
        key,
        letter: proposalLetter(i),
        label: p.label === "" ? p.name : p.label,
        target: branchTargetText(p, summary.scenes),
        problem: p.problems.length > 0,
      }));
    return items.length === 0 ? null : proposalOverlay(from, from.id, items);
  }, [ai.result, ai.hidden, flow, level, summary.scenes]);

  const built: Node[] = useMemo(
    () => [
      ...(flow?.nodes ?? []).map((n) => ({
        id: n.id,
        type: n.type,
        position: { x: n.x, y: n.y },
        data: { ...n.data, key: n.key },
        draggable: n.key !== null,
        selectable: n.type !== "band",
        style:
          n.type === "band" ? { width: n.width, height: n.height } : undefined,
        zIndex: n.type === "band" ? -1 : undefined,
      })),
      ...(overlay?.nodes ?? []).map((n) => ({
        id: n.id,
        type: "proposal",
        position: { x: n.x, y: n.y },
        data: { ...n.data },
        draggable: false,
        connectable: false,
      })),
    ],
    [flow, overlay],
  );
  const [nodes, setNodes, onNodesChange] = useNodesState<Node>(built);
  useEffect(() => setNodes(built), [built, setNodes]);
  const builtIds = useMemo(() => new Set(built.map((n) => n.id)), [built]);

  const edges: Edge[] = useMemo(() => {
    void themeKey;
    return [
      ...(flow?.edges ?? []).map((e) => ({
        id: e.id,
        source: e.source,
        target: e.target,
        type: "labeled",
        data: { label: e.label, slot: e.labelSlot, out: e.out },
        className: `flow-edge${e.out ? " out" : ""}${e.call ? " call" : ""}`,
        markerEnd: {
          type: MarkerType.ArrowClosed,
          color: tokenColor(e.out ? "--accent" : "--stub-line"),
          width: 16,
          height: 16,
        },
      })),
      ...(overlay?.edges ?? []).map((e) => ({
        id: e.id,
        source: e.source,
        target: e.target,
        type: "smoothstep",
        className: "flow-edge proposal",
        markerEnd: {
          type: MarkerType.ArrowClosed,
          color: tokenColor("--ai-line"),
          width: 16,
          height: 16,
        },
      })),
    ];
  }, [flow, overlay, themeKey]);

  /** まだ書いていない位置を、すぐに書く。 */
  const flush = useCallback(() => {
    if (saveTimer.current !== null) clearTimeout(saveTimer.current);
    saveTimer.current = null;
    const { level: target, positions } = pending.current;
    pending.current = { level: target, positions: {} };
    if (Object.keys(positions).length === 0) return;
    writeLayout(target, positions, false, projectRoot)
      .then(() => setError(null))
      .catch((e: unknown) => setError(`配置を保存できません：${String(e)}`));
  }, [projectRoot]);

  /** 動かした位置を、少し待ってまとめて保存する。 */
  const save = useCallback(
    (moves: readonly { key: string; x: number; y: number }[]) => {
      if (moves.length === 0) return;
      // 別の粒度の書いていない位置は、先に書く（粒度を混ぜない）。
      if (pending.current.level !== level) flush();
      pending.current.level = level;
      for (const { key, x, y } of moves) {
        pending.current.positions[key] = [x, y];
      }
      setMoved((m) => {
        const next = { ...m[level] };
        for (const { key, x, y } of moves) next[key] = { x, y };
        return { ...m, [level]: next };
      });
      if (saveTimer.current !== null) clearTimeout(saveTimer.current);
      saveTimer.current = setTimeout(flush, SAVE_DELAY_MS);
    },
    [level, flush],
  );

  const arrange = useCallback(() => {
    // この粒度の書いていない位置は捨てる（整列の後に戻ってこないように）。別の粒度のものは先に書く。
    if (pending.current.level !== level) flush();
    if (saveTimer.current !== null) clearTimeout(saveTimer.current);
    saveTimer.current = null;
    pending.current = { level, positions: {} };
    setMoved((m) => ({ ...m, [level]: {} }));
    setLayout((l) => ({ ...l, [level]: {} }));
    writeLayout(level, {}, true, projectRoot)
      .then(() => {
        setError(null);
        setProblem(null);
      })
      .catch((e: unknown) => setError(`配置を保存できません：${String(e)}`));
  }, [level, flush, projectRoot]);

  const counts = legendCounts(
    summary,
    checks,
    level === "scene" ? graph : null,
  );
  const selectedScene =
    graphLevel === "scene" && selected !== null
      ? (scenesById.get(selected) ?? null)
      : null;
  useScreenStatus(
    "flow",
    flowStatus({
      level:
        view === "plot" ? "plot" : view === "overview" ? "overview" : level,
      scenes: summary.scenes.length,
      stubs: counts.stubs,
      aiDrafts: counts.aiDrafts,
      selected:
        view === "overview"
          ? null
          : selectedScene !== null
            ? `${selectedScene.id} ${selectedScene.title}`
            : selected,
    }),
  );

  const toolbar = (
    <div className="work-head flow-toolbar">
      {/* グラフの粒度（ルート・章・シーン）と、プロット表示（T4-34）。ツールバーに収めるため1つに並べる。 */}
      <fieldset className="mode-switch" aria-label="表示">
        {LEVELS.map((l) => (
          <button
            key={l}
            type="button"
            aria-pressed={view === "graph" && level === l}
            onClick={() => switchTo("graph", l)}
          >
            {LEVEL_LABELS[l]}
          </button>
        ))}
        <span className="mode-sep" aria-hidden="true" />
        <button
          type="button"
          aria-pressed={view === "plot"}
          title="ルートごとの列に、シーンを時間の順に並べる"
          onClick={() => switchTo("plot", level)}
        >
          プロット
        </button>
        <button
          type="button"
          aria-pressed={view === "overview"}
          title="章×キャラの出番マトリクス・伏線タイムライン・ルート別変数推移を俯瞰する"
          onClick={() => switchTo("overview", level)}
        >
          俯瞰
        </button>
      </fieldset>
      {view === "overview" && (
        <WritingProgressBar
          compact
          scenes={summary.scenes}
          chapters={summary.chapters}
          targetChars={summary.target_chars ?? null}
          reviewSummary={reviewSummary}
        />
      )}
      {view === "plot" && (
        <>
          <label className="flow-filter">
            ルート
            <select
              value={plotRoute ?? "\u0000"}
              onChange={(event) =>
                setPlotRoute(
                  event.target.value === "\u0000" ? null : event.target.value,
                )
              }
            >
              <option value={"\u0000"}>すべて</option>
              {plotColumns.map((c) => (
                <option key={c.key} value={c.key}>
                  {c.label}
                </option>
              ))}
            </select>
          </label>
          <WritingProgressBar
            compact
            scenes={summary.scenes}
            chapters={summary.chapters}
            targetChars={summary.target_chars ?? null}
            reviewSummary={reviewSummary}
          />
        </>
      )}
      {view === "graph" && level === "scene" && (
        <label className="flow-filter">
          ルート
          <select
            value={route ?? ""}
            onChange={(event) =>
              setRoute(event.target.value === "" ? null : event.target.value)
            }
          >
            <option value="">すべて</option>
            {routes.map((r) => (
              <option key={r} value={r}>
                {r}
              </option>
            ))}
          </select>
        </label>
      )}
      {view === "graph" && (
        <label className="flow-filter">
          <input
            type="checkbox"
            checked={showConditions}
            onChange={(event) => setShowConditions(event.target.checked)}
          />
          条件を表示
        </label>
      )}
      <span className="flow-spacer" />
      {problem !== null && (
        <span className="flow-problem" role="status">
          {problem}
        </span>
      )}
      {error !== null && (
        <span className="flow-problem" role="alert">
          {error}
        </span>
      )}
      {view === "plot" && (
        <button
          type="button"
          className="btn btn-sm"
          title="新しいルートの列を作り、あらすじから書き始める"
          onClick={() => setRouteOpen(true)}
        >
          ＋ ルート
        </button>
      )}
      {view === "plot" && (
        <button
          type="button"
          className="btn btn-sm"
          disabled={undo.length === 0}
          title={
            undo.length === 0
              ? "取り消す操作はありません"
              : `取り消す：${undo.at(-1)?.label ?? ""}（⌘Z）`
          }
          onClick={undoLast}
        >
          取り消す
        </button>
      )}
      {view !== "overview" && graphLevel === "scene" && (
        <button
          type="button"
          className="btn"
          onClick={() => setStubOpen({ at: null })}
        >
          ＋ スタブを足す
        </button>
      )}
      {view === "graph" && (
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => {
            // 人が動かした位置があれば、捨ててよいかを聞く（T4-12、U4）。
            const manual =
              Object.keys(layout[level]).length > 0 ||
              Object.keys(moved[level]).length > 0;
            if (!manual) {
              arrange();
              return;
            }
            void confirm(
              "この粒度で動かした位置を破棄して、自動で並べ直しますか？",
              "自動整列",
            ).then((ok) => {
              if (ok) arrange();
            });
          }}
        >
          自動整列
        </button>
      )}
      {view === "graph" && <ZoomControl />}
    </div>
  );

  return (
    <ReactFlowProvider>
      <div className="flow-screen-body">
        {view === "overview" ? (
          <OverviewWorkspace
            toolbar={toolbar}
            overview={overview}
            loading={overviewLoading}
            error={overviewError}
            onReload={() => setOverviewNonce((n) => n + 1)}
            onOpenScene={(sceneId) => {
              const sc = scenesById.get(sceneId);
              if (sc !== undefined) onOpen(sc);
            }}
            onOpenAt={(file, span) => {
              if (onOpenAt !== undefined) {
                onOpenAt(file, span);
              } else {
                const sc = summary.scenes.find((s) => s.file === file);
                if (sc !== undefined) onOpen(sc);
              }
            }}
            onOpenEntry={(path) => {
              onOpenEntry?.(path);
            }}
          />
        ) : (
          <div className="flow-main">
            {toolbar}
            {view === "plot" && plot !== null && (
              <PlotView
                plot={plot}
                selected={selected}
                dirtyChapters={dirtyChapters}
                onSelect={setSelected}
                onOpen={(id) => {
                  const scene = scenesById.get(id);
                  if (scene !== undefined) onOpen(scene);
                }}
                onAddAt={(slot) =>
                  setStubOpen({
                    at: {
                      file: slot.file,
                      place: slot.place,
                      route: slot.route,
                      label: slotText(slot),
                    },
                  })
                }
                onEdit={async (card, field, value) => {
                  try {
                    const result = await editSceneCard(
                      card.file,
                      card.id,
                      field === "title" ? value : null,
                      field === "summary" ? value : null,
                    );
                    onStoryWritten(result);
                    record(
                      `${card.id} の${field === "title" ? "題名" : "要約"}を直す`,
                      result.changes,
                    );
                    return null;
                  } catch (e) {
                    return String(e);
                  }
                }}
                onMove={(card, slot) => setMoveTarget({ card, slot })}
                onDelete={setDeleteTarget}
                onGhost={(ghost) =>
                  setStubOpen({
                    at: {
                      file: ghost.slot.file,
                      place: ghost.slot.place,
                      route: ghost.slot.route,
                      label: slotText(ghost.slot),
                    },
                    id: ghost.id,
                  })
                }
                onUndo={undo.length > 0 ? undoLast : null}
                onSaveSynopsis={async (column, body, seen) => {
                  try {
                    const result = await writeSynopsis(
                      column.synopsis?.file ?? null,
                      column.synopsis === null ? column.route : null,
                      seen,
                      body,
                    );
                    reloadSynopses();
                    onPlotWritten();
                    if (result.kind === "saved") return { kind: "saved" };
                    return {
                      kind: "conflict",
                      current:
                        result.text === null ? null : bodyOfText(result.text),
                    };
                  } catch (e) {
                    return { kind: "failed", message: String(e) };
                  }
                }}
                unplaced={unplacedIdeas(ideas, withHold)}
                withHold={withHold}
                onWithHold={setWithHold}
                onPlaceMemo={(idea, slot) =>
                  setStubOpen({
                    at: {
                      file: slot.file,
                      place: slot.place,
                      route: slot.route,
                      label: slotText(slot),
                    },
                    memo: idea,
                  })
                }
                notices={synopses?.problems ?? []}
                candidates={candidatesOf(plot.columns)}
                focusSynopsis={focusSynopsis}
              />
            )}
            {view === "graph" && (
              <div className="scene-graph">
                <ReactFlow
                  id="scene-graph"
                  nodes={nodes}
                  edges={edges}
                  nodeTypes={nodeTypes}
                  edgeTypes={edgeTypes}
                  onNodesChange={onNodesChange}
                  // 初めの表示は FitOnLoad が決める（収めると読めないときは読める縮尺にするため。T4-13）。
                  minZoom={0.2}
                  // シーンの粒度では、ノードの右の点から別のノードへ引くと、辺を書き足す（T2-9）。
                  nodesConnectable={level === "scene"}
                  // 無いシーンの仮のノードと、IDの無いシーン（`_anon_…`）にはつながない（IDで書けないため）。
                  isValidConnection={(c) =>
                    [c.source, c.target].every(
                      (id) =>
                        id !== null &&
                        !id.startsWith("missing:") &&
                        !id.startsWith("proposal:") &&
                        !id.startsWith("_anon_"),
                    )
                  }
                  onConnect={(c) => {
                    if (c.source !== null && c.target !== null)
                      setEdgeDraft({ from: c.source, to: c.target });
                  }}
                  // ノードを消すキー、範囲選択、複数選択は使わない（本文を消さないため）。
                  deleteKeyCode={null}
                  selectionKeyCode={null}
                  multiSelectionKeyCode={null}
                  onNodeClick={(_, node) => {
                    // レーン（キーが無い）の中を押したら、何も選ばない。
                    setSelected((node.data as { key: string | null }).key);
                  }}
                  onNodeDoubleClick={(_, node) => {
                    if (level !== "scene") return;
                    const scene = scenesById.get(node.id);
                    if (scene !== undefined) onOpen(scene);
                  }}
                  onNodeDragStop={(_, _node, dragged) => {
                    const moves: { key: string; x: number; y: number }[] = [];
                    for (const n of dragged) {
                      const key = (n.data as { key: string | null }).key;
                      if (key !== null) {
                        moves.push({ key, x: n.position.x, y: n.position.y });
                      }
                    }
                    save(moves);
                  }}
                  onPaneClick={() => setSelected(null)}
                >
                  <Background />
                  <FitOnLoad
                    level={level}
                    start={level === "scene" ? startSceneOf(summary) : null}
                    ids={builtIds}
                  />
                </ReactFlow>
                <div className="flow-legend">
                  <span className="legend-item">
                    <span className="legend-line" />辺
                  </span>
                  <span className="legend-item">
                    <span className="legend-line out" />
                    選択中の出口
                  </span>
                  <span className="legend-item">
                    <span className="legend-line call" />
                    呼び出し
                  </span>
                  <span className="legend-item">
                    <span className="legend-box ai" />
                    AI下書き
                  </span>
                  <span className="legend-item">
                    <span className="legend-box stub" />
                    スタブ（本文なし）
                  </span>
                  {overlay !== null && (
                    <span className="legend-item">
                      <span className="legend-box proposal" />
                      AI提案（未採用）
                    </span>
                  )}
                </div>
              </div>
            )}
          </div>
        )}
        {stubOpen !== false && (
          <StubDialog
            chapters={chapters}
            dirtyChapters={dirtyChapters}
            defaultChapter={
              selected === null
                ? null
                : (scenesById.get(selected)?.file ?? null)
            }
            sceneIds={summary.scenes.map((s) => s.id)}
            at={stubOpen.at}
            fixedId={stubOpen.id ?? null}
            memo={stubOpen.memo ?? null}
            candidate={stubOpen.candidate ?? null}
            onSubmit={async (file, id, title, text) => {
              const at = stubOpen.at;
              const memo = stubOpen.memo;
              if (memo !== undefined)
                return placeMemo(memo, file, id, title, at);
              try {
                const result = await addStub(
                  file,
                  id,
                  title,
                  text === "" ? null : text,
                  at?.route ?? null,
                  at?.place ?? { kind: "end" },
                  stubOpen.candidate !== undefined,
                );
                // フロー図に新しいノードの位置を置く（プロット表示から足したものは自動の配置に任せる）。
                if (view === "graph") {
                  const from =
                    selected === null
                      ? null
                      : (nodes.find((n) => n.id === selected)?.position ??
                        null);
                  const pos = newStubPosition(
                    nodes
                      .filter((n) => n.type === "scene")
                      .map((n) => n.position),
                    from,
                  );
                  save([{ key: id, x: pos.x, y: pos.y }]);
                }
                onStoryWritten(result);
                if (view === "plot") record(`${id} を足す`, result.changes);
                setSelected(id);
                return null;
              } catch (e) {
                return String(e);
              }
            }}
            onClose={() => setStubOpen(false)}
          />
        )}
        {routeOpen && (
          <RouteDialog
            routes={plotColumns.map((c) => c.route)}
            onSubmit={async (name, body) => {
              try {
                const result = await writeSynopsis(null, name, null, body);
                reloadSynopses();
                onPlotWritten();
                return result.kind === "saved"
                  ? null
                  : "外部で変わっていたので、書きませんでした";
              } catch (e) {
                return String(e);
              }
            }}
            onClose={() => setRouteOpen(false)}
          />
        )}
        {moveTarget !== null && (
          <MoveDialog
            card={moveTarget.card}
            slot={moveTarget.slot}
            onSubmit={async () => {
              const { card, slot } = moveTarget;
              const route = routeChangeFor(card, slot);
              try {
                const result = await moveScene(
                  card.id,
                  slot.file,
                  slot.place,
                  route.set,
                  route.route,
                );
                applyEdited(result, result.changes);
                const point = result.layout_removed;
                if (point !== null) setScenePosition(card.id, null);
                record(
                  `${card.id} を動かす`,
                  result.changes,
                  point === null ? null : { id: card.id, point },
                );
                return null;
              } catch (e) {
                return String(e);
              }
            }}
            onClose={() => setMoveTarget(null)}
          />
        )}
        {deleteTarget !== null && (
          <DeleteDialog
            card={deleteTarget}
            onSubmit={async (keepMemo) => {
              const card = deleteTarget;
              try {
                const result = await deleteStub(card.id, keepMemo);
                applyEdited(result, result.changes);
                const point = result.layout_removed;
                if (point !== null) setScenePosition(card.id, null);
                record(
                  `${card.id} を消す`,
                  result.changes,
                  point === null ? null : { id: card.id, point },
                );
                setSelected(null);
                return null;
              } catch (e) {
                return String(e);
              }
            }}
            onClose={() => setDeleteTarget(null)}
          />
        )}
        {edgeDraft !== null && (
          <EdgeDialog
            from={edgeDraft.from}
            to={edgeDraft.to}
            onSubmit={async (kind, label) => {
              const { from, to } = edgeDraft;
              try {
                const result = await addFlowEdge(
                  kind === "jump"
                    ? { kind, from, to }
                    : { kind, from, to, label },
                );
                onStoryWritten(result);
                return null;
              } catch (e) {
                return String(e);
              }
            }}
            onClose={() => setEdgeDraft(null)}
          />
        )}
        {view !== "overview" &&
          graph !== null &&
          graph.level === graphLevel && (
            <FlowPanel
              graph={graph}
              scenes={summary.scenes}
              selected={selected}
              onOpen={onOpen}
              ai={ai}
              extra={
                view === "plot" && plot !== null ? (
                  <PlotAiPanel
                    ai={plotAi}
                    columns={plotColumns}
                    column={
                      selectedScene === null
                        ? null
                        : (selectedScene.meta.route ?? "")
                    }
                    selected={selectedScene}
                    sceneOf={(id) => scenesById.get(id)}
                    onAddCandidate={(candidate, at, route) => {
                      const scene = scenesById.get(at.scene);
                      if (scene === undefined || at.kind === "replace") return;
                      const slot = {
                        key: "",
                        file: scene.file,
                        route,
                        place: at,
                      };
                      setStubOpen({
                        at: {
                          file: scene.file,
                          place: at,
                          route,
                          label: slotText(slot),
                        },
                        candidate,
                      });
                    }}
                    onAdoptSummary={async (id, text, shown, expectedRoute) => {
                      const scene = scenesById.get(id);
                      if (scene === undefined)
                        return `シーン ${id} がありません`;
                      if ((scene.meta.route ?? null) !== expectedRoute)
                        return `${id} は別のルートへ移動しました。もう一度案を出してください`;
                      // 見せた「今」から変わっていたら書かない（案を見直してもらう）。
                      if ((scene.meta.summary ?? null) !== shown)
                        return `${id} の要約が、案を出した後に変わりました。もう一度依頼するか、カードで直します`;
                      if (dirtyChapters.has(scene.file))
                        return `${scene.file} に保存していない変更があります。保存してから採用します`;
                      try {
                        const result = await editSceneCard(
                          scene.file,
                          id,
                          null,
                          text,
                        );
                        onStoryWritten(result);
                        record(`${id} の要約をAIの案にする`, result.changes);
                        return null;
                      } catch (e) {
                        return String(e);
                      }
                    }}
                    onSelectScene={(id) => setSelected(id)}
                    adopted={adoptedFor(plotAi.skeleton.result?.run)}
                    chapters={chapters}
                    chapterFor={(column) =>
                      [...plot.bands]
                        .reverse()
                        .find((b) =>
                          b.cells.some(
                            (c) => c.column === column && c.cards.length > 0,
                          ),
                        )?.file ?? null
                    }
                    dirtyChapters={dirtyChapters}
                    findingFix={findingFix}
                    onAdoptPlot={async (draft, task, model) => {
                      try {
                        const written = await adoptPlotDraft(
                          draft.route,
                          draft.file,
                          draft.seen,
                          draft.proposed,
                          task,
                          model,
                          sessionId,
                        );
                        if (written.kind === "saved") {
                          record(
                            `あらすじ（${written.file}）を採用`,
                            [
                              {
                                path: written.file,
                                before: written.before,
                                after: written.text,
                              },
                            ],
                            null,
                            written.prior_provenance != null
                              ? [written.prior_provenance]
                              : undefined,
                          );
                          reloadSynopses();
                          onPlotWritten();
                          return null;
                        }
                        return "あらすじが外部で変わっていたので、書きませんでした。もう一度依頼してください";
                      } catch (e) {
                        return String(e);
                      }
                    }}
                    onAdoptSkeleton={async (
                      scenes,
                      route,
                      file,
                      task,
                      run,
                      model,
                    ) => {
                      try {
                        const result = await writeAiSkeleton(
                          file,
                          null,
                          scenes,
                          route,
                          task,
                          model,
                          true,
                        );
                        if (result.kind === "refused") return result.reason;
                        if (result.kind === "conflict")
                          return "章が外部で変わっていたので、書きませんでした";
                        onStoryWritten({
                          file: result.file,
                          text: result.text,
                          summary: result.summary,
                          checks: result.checks,
                        });
                        record(
                          `AIのカード（${scenes.length}）を足す`,
                          result.changes,
                        );
                        // 足した候補を共有状態へ覚え、全部を足したら結果を閉じる。
                        const ids = onMarkAdoptedSkeleton(
                          run,
                          scenes.map((s) => s.id),
                        );
                        const curResult = plotAi.skeleton.result;
                        if (
                          curResult?.kind === "ok" &&
                          curResult.run === run &&
                          curResult.skeleton.length > 0 &&
                          curResult.skeleton.every((s) => ids.has(s.id))
                        ) {
                          plotAi.onHide(run);
                        }
                        return null;
                      } catch (e) {
                        return String(e);
                      }
                    }}
                  />
                ) : null
              }
              overview={{
                checks,
                counts,
                endingsKnown: graphLevel === "scene",
                start: startSceneOf(summary),
                onSelect: (id) => {
                  // 章・ルートの粒度からは、シーンの粒度へ移って選ぶ（T4-18）。
                  onSelectScene(id);
                  if (graphLevel !== "scene") switchTo("graph", "scene");
                },
                onOpenConcept,
                plot: view === "plot",
              }}
            />
          )}
      </div>
    </ReactFlowProvider>
  );
}

/** 拡大率（ヘッダーバー。xyflow の既定の操作部品の代わり。T4-18、U15）。 */
function ZoomControl() {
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
        onClick={() => void flow.fitView({ padding: 0.1 })}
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
