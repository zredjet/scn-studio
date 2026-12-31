// 俯瞰ダッシュボード（T5-13、D100）：フロー画面の 3 番目の表示（グラフ｜プロット｜俯瞰）。
// `.flow-screen-body` の直下に `.overview-main` と `<PanelResizeHandle />` + `<aside className="overview-panel ctx-column">`
// を兄弟配置し、フィルタ状態と選択 ID を共通管理して右パネルとの整合・スクロール・リサイズを保証する。

import {
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ProjectOverview, Span, TrackVarChange } from "../core/types.ts";
import {
  PanelResizeHandle,
  PanelWidthBar,
} from "../shell/PanelLayoutContext.tsx";
import {
  buildNumericChart,
  buildStepPath,
  changeKeyOf,
  chapterDisplayName,
  defaultSelectedNumericVars,
  FORESHADOW_STATUS_LABEL,
  type ForeshadowFilter,
  filterAppearances,
  filterForeshadows,
  formatVarValue,
  heatLevel,
  needsForeshadowAttention,
  seriesStyleFor,
  timelinePercent,
} from "./model.ts";

export type OverviewTab = "appearances" | "foreshadows" | "variables";

/** 選択はスナップショットではなく ID で保持し、フィルタや再集計後も常に最新表示と整合させる。 */
export type OverviewSelection =
  | { readonly kind: "none" }
  | {
      readonly kind: "cell";
      readonly characterId: string;
      readonly chapterFile: string;
    }
  | { readonly kind: "foreshadow"; readonly id: string }
  | {
      readonly kind: "change";
      readonly trackId: string;
      readonly changeKey: string;
    };

interface Props {
  readonly toolbar?: ReactNode;
  readonly overview: ProjectOverview | null;
  readonly loading: boolean;
  readonly error: string | null;
  readonly onReload: () => void;
  readonly onOpenScene: (sceneId: string) => void;
  readonly onOpenAt: (file: string, span: Span) => void;
  readonly onOpenEntry: (path: string) => void;
}

const CHART_WIDTH = 680;
const CHART_HEIGHT = 240;
const CHART_PAD = { top: 20, right: 36, bottom: 42, left: 48 };
const TAB_ORDER: readonly OverviewTab[] = [
  "appearances",
  "foreshadows",
  "variables",
];

export function OverviewWorkspace({
  toolbar,
  overview,
  loading,
  error,
  onReload,
  onOpenScene,
  onOpenAt,
  onOpenEntry,
}: Props) {
  const [tab, setTab] = useState<OverviewTab>("appearances");
  const [routeFilter, setRouteFilter] = useState<string | null>(null);
  const [hideZero, setHideZero] = useState(false);
  const [fsFilter, setFsFilter] = useState<ForeshadowFilter>("all");
  const [fsCharFilter, setFsCharFilter] = useState<string | null>(null);
  const [trackId, setTrackId] = useState<string>("");
  const [selectedVars, setSelectedVars] = useState<readonly string[] | null>(
    null,
  );
  const [selection, setSelection] = useState<OverviewSelection>({
    kind: "none",
  });
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);

  const hasUnroutedScenes = useMemo(
    () =>
      overview?.scenes.some((s) => s.route === null || s.route === "") ?? false,
    [overview],
  );

  // データ再読込で消えたルート・人物フィルタを安全に "すべて" へ戻す（M3/M6 回帰）。
  const effectiveRouteFilter = useMemo(() => {
    if (routeFilter === null || overview === null) return null;
    if (routeFilter === "") return hasUnroutedScenes ? "" : null;
    return overview.routes.includes(routeFilter) ? routeFilter : null;
  }, [routeFilter, overview, hasUnroutedScenes]);

  const registeredCharIds = useMemo(
    () =>
      new Set(
        (overview?.appearances.characters ?? [])
          .filter((c) => c.registered)
          .map((c) => c.id),
      ),
    [overview],
  );
  const effectiveFsCharFilter =
    fsCharFilter !== null && registeredCharIds.has(fsCharFilter)
      ? fsCharFilter
      : null;

  const tracks = overview?.variables.tracks ?? [];
  const activeTrack = useMemo(() => {
    if (tracks.length === 0) return null;
    return (
      tracks.find((t) => t.id === trackId) ??
      tracks.find((t) => t.reached) ??
      tracks[0] ??
      null
    );
  }, [tracks, trackId]);

  useEffect(() => {
    if (activeTrack !== null && activeTrack.id !== trackId) {
      setTrackId(activeTrack.id);
      // 経路が自動フォールバックしたときは数値変数選択も既定へ戻す。
      setSelectedVars(null);
    }
  }, [activeTrack, trackId]);

  const numericVars = useMemo(
    () => (overview?.variables.variables ?? []).filter((v) => v.type === "int"),
    [overview],
  );
  const allNumericKeys = useMemo(
    () => numericVars.map((v) => v.key),
    [numericVars],
  );
  const effectiveSelectedVars = useMemo(() => {
    if (overview === null) return [];
    const validKeys = new Set(allNumericKeys);
    if (selectedVars !== null) {
      return selectedVars.filter((k) => validKeys.has(k));
    }
    return defaultSelectedNumericVars(
      overview.variables.variables,
      activeTrack,
    );
  }, [overview, allNumericKeys, selectedVars, activeTrack]);

  const filteredMatrix = useMemo(() => {
    if (overview === null) return null;
    return filterAppearances(
      overview.appearances,
      overview.chapters,
      effectiveRouteFilter,
      hideZero,
    );
  }, [overview, effectiveRouteFilter, hideZero]);

  const filteredForeshadows = useMemo(() => {
    if (overview === null) return [];
    return filterForeshadows(
      overview.foreshadows.items,
      fsFilter,
      effectiveFsCharFilter,
    );
  }, [overview, fsFilter, effectiveFsCharFilter]);

  const attentionCount = useMemo(
    () =>
      overview === null
        ? 0
        : overview.foreshadows.items.filter(needsForeshadowAttention).length,
    [overview],
  );

  const chart = useMemo(() => {
    if (overview === null || activeTrack === null || !activeTrack.reached) {
      return null;
    }
    return buildNumericChart(
      activeTrack,
      overview.variables.variables,
      effectiveSelectedVars,
    );
  }, [overview, activeTrack, effectiveSelectedVars]);

  // 変化一覧に安定キーを付与する（選択復元・重複スパン対応）。
  const keyedChanges = useMemo(() => {
    if (activeTrack === null) return [];
    const counts = new Map<string, number>();
    return activeTrack.changes.map((ch) => {
      const base = `${ch.scene_step}:${ch.scene_id}:${ch.var}:${ch.span[0]}:${ch.span[1]}`;
      const occ = counts.get(base) ?? 0;
      counts.set(base, occ + 1);
      return { ch, key: changeKeyOf(ch, occ) };
    });
  }, [activeTrack]);

  const sceneTitleById = useMemo(
    () => new Map((overview?.scenes ?? []).map((s) => [s.id, s.title])),
    [overview],
  );

  const chapterStarts = useMemo(() => {
    if (overview === null) return [];
    const seen = new Set<string>();
    const out: { order: number; label: string }[] = [];
    const titleByFile = new Map(
      overview.chapters.map((c) => [c.file, chapterDisplayName(c)]),
    );
    for (const sc of overview.scenes) {
      if (seen.has(sc.file)) continue;
      seen.add(sc.file);
      out.push({
        order: sc.order,
        label: titleByFile.get(sc.file) ?? sc.file,
      });
    }
    return out;
  }, [overview]);

  // 右パネル用の解決済み選択データ（常に最新フィルタ結果から導出）。
  const resolvedCell = useMemo(() => {
    if (
      selection.kind !== "cell" ||
      overview === null ||
      filteredMatrix === null
    ) {
      return null;
    }
    const row = filteredMatrix.rows.find(
      (r) => r.character.id === selection.characterId,
    );
    const chapter = overview.chapters.find(
      (c) => c.file === selection.chapterFile,
    );
    if (row === undefined || chapter === undefined) return null;
    return {
      character: row.character,
      chapterTitle: chapterDisplayName(chapter),
      cell: row.byChapter.get(selection.chapterFile) ?? null,
    };
  }, [selection, overview, filteredMatrix]);

  const resolvedForeshadow = useMemo(() => {
    if (selection.kind !== "foreshadow") return null;
    return filteredForeshadows.find((f) => f.id === selection.id) ?? null;
  }, [selection, filteredForeshadows]);

  const resolvedChange = useMemo(() => {
    if (
      selection.kind !== "change" ||
      activeTrack === null ||
      activeTrack.id !== selection.trackId
    ) {
      return null;
    }
    return keyedChanges.find((k) => k.key === selection.changeKey)?.ch ?? null;
  }, [selection, activeTrack, keyedChanges]);

  const toggleVarKey = (key: string) => {
    const base = effectiveSelectedVars;
    if (base.includes(key)) {
      setSelectedVars(base.filter((k) => k !== key));
    } else {
      setSelectedVars([...base, key]);
    }
  };

  const onTabKeyDown = (
    event: KeyboardEvent<HTMLButtonElement>,
    idx: number,
  ) => {
    let next = idx;
    if (event.key === "ArrowRight") next = (idx + 1) % TAB_ORDER.length;
    else if (event.key === "ArrowLeft")
      next = (idx - 1 + TAB_ORDER.length) % TAB_ORDER.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = TAB_ORDER.length - 1;
    else return;
    event.preventDefault();
    const target = TAB_ORDER[next];
    if (target !== undefined) {
      setTab(target);
      tabRefs.current[next]?.focus();
    }
  };

  const endingTracks = tracks.filter((t) => t.kind === "ending");
  const routeTracks = tracks.filter((t) => t.kind === "route");

  return (
    <>
      <div className="flow-main">
        {toolbar}
        <div className="overview-main">
          <div className="overview-tabs-bar">
            <div
              className="overview-tabs"
              role="tablist"
              aria-label="俯瞰の切り口"
            >
              <button
                ref={(el) => {
                  tabRefs.current[0] = el;
                }}
                id="overview-tab-appearances"
                type="button"
                role="tab"
                className="overview-tab"
                aria-selected={tab === "appearances"}
                aria-controls="overview-panel-appearances"
                tabIndex={tab === "appearances" ? 0 : -1}
                onKeyDown={(e) => onTabKeyDown(e, 0)}
                onClick={() => setTab("appearances")}
              >
                出番マトリクス
                {overview !== null && (
                  <span className="overview-tab-count">
                    {overview.appearances.characters.length}
                  </span>
                )}
              </button>
              <button
                ref={(el) => {
                  tabRefs.current[1] = el;
                }}
                id="overview-tab-foreshadows"
                type="button"
                role="tab"
                className="overview-tab"
                aria-selected={tab === "foreshadows"}
                aria-controls="overview-panel-foreshadows"
                tabIndex={tab === "foreshadows" ? 0 : -1}
                onKeyDown={(e) => onTabKeyDown(e, 1)}
                onClick={() => setTab("foreshadows")}
              >
                伏線タイムライン
                {overview !== null && (
                  <span
                    className={
                      attentionCount > 0
                        ? "overview-tab-count is-warn"
                        : "overview-tab-count"
                    }
                  >
                    {overview.foreshadows.items.length}
                  </span>
                )}
              </button>
              <button
                ref={(el) => {
                  tabRefs.current[2] = el;
                }}
                id="overview-tab-variables"
                type="button"
                role="tab"
                className="overview-tab"
                aria-selected={tab === "variables"}
                aria-controls="overview-panel-variables"
                tabIndex={tab === "variables" ? 0 : -1}
                onKeyDown={(e) => onTabKeyDown(e, 2)}
                onClick={() => setTab("variables")}
              >
                ルート別変数推移
                {overview !== null && (
                  <span className="overview-tab-count">
                    {overview.variables.tracks.length}
                  </span>
                )}
              </button>
            </div>
            <span className="flow-spacer" />
            <button
              type="button"
              className="btn btn-sm"
              disabled={loading}
              onClick={onReload}
            >
              {loading ? "集計中…" : "再集計"}
            </button>
          </div>

          {error !== null && (
            <div className="overview-notice is-error" role="alert">
              {error}
            </div>
          )}
          {overview === null && loading && (
            <p className="overview-empty">作品全体を俯瞰集計しています…</p>
          )}

          {/* 1. 章×キャラの出番・台詞数マトリクス */}
          {overview !== null &&
            tab === "appearances" &&
            filteredMatrix !== null && (
              <div
                id="overview-panel-appearances"
                role="tabpanel"
                aria-labelledby="overview-tab-appearances"
                className="overview-section"
              >
                <div className="overview-filters">
                  <label className="flow-filter">
                    ルート
                    <select
                      value={effectiveRouteFilter ?? "\u0000"}
                      onChange={(e) =>
                        setRouteFilter(
                          e.target.value === "\u0000" ? null : e.target.value,
                        )
                      }
                    >
                      <option value={"\u0000"}>すべて</option>
                      {hasUnroutedScenes && (
                        <option value="">ルート未設定</option>
                      )}
                      {overview.routes.map((r) => (
                        <option key={r} value={r}>
                          {r}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="flow-filter">
                    <input
                      type="checkbox"
                      checked={hideZero}
                      onChange={(e) => setHideZero(e.target.checked)}
                    />
                    出番 0 の人物を隠す
                  </label>
                  <span className="flow-spacer" />
                  <span className="overview-meta">
                    総台詞 {filteredMatrix.totalLines.toLocaleString()} 行 ・{" "}
                    {filteredMatrix.rows.length} 名 × {overview.chapters.length}{" "}
                    章
                  </span>
                </div>

                {filteredMatrix.rows.length === 0 ||
                overview.chapters.length === 0 ? (
                  <p className="overview-empty">
                    該当する出番データがありません。
                  </p>
                ) : (
                  <div className="overview-matrix-wrap">
                    <table className="overview-matrix">
                      <thead>
                        <tr>
                          <th className="overview-matrix-th overview-sticky-col">
                            人物
                          </th>
                          <th className="overview-matrix-th overview-num-col">
                            合計
                          </th>
                          {overview.chapters.map((ch) => (
                            <th
                              key={ch.file}
                              className="overview-matrix-th"
                              title={ch.file}
                            >
                              <span className="overview-ch-title">
                                {chapterDisplayName(ch)}
                              </span>
                              <span className="overview-ch-sub">
                                {filteredMatrix.chapterTotals.get(ch.file) ?? 0}
                                行
                              </span>
                            </th>
                          ))}
                        </tr>
                      </thead>
                      <tbody>
                        {filteredMatrix.rows.map((row) => (
                          <tr key={row.character.id}>
                            <th className="overview-sticky-col">
                              <div className="overview-char-head">
                                {row.character.entry_path !== null ? (
                                  <button
                                    type="button"
                                    className="overview-link-btn"
                                    onClick={() => {
                                      if (row.character.entry_path !== null) {
                                        onOpenEntry(row.character.entry_path);
                                      }
                                    }}
                                    title="設定DBで開く"
                                  >
                                    {row.character.name}
                                  </button>
                                ) : (
                                  <span className="overview-unreg-name">
                                    {row.character.name}
                                    <span className="overview-badge">
                                      未登録
                                    </span>
                                  </span>
                                )}
                                <span className="overview-char-sub">
                                  {row.sceneCount}シーン
                                </span>
                              </div>
                            </th>
                            <td className="overview-num-col">
                              <span className="overview-total-lines">
                                {row.totalLines}
                              </span>
                              {row.totalShows > 0 && (
                                <span className="overview-cell-sub">
                                  立{row.totalShows}
                                </span>
                              )}
                            </td>
                            {overview.chapters.map((ch) => {
                              const cell = row.byChapter.get(ch.file) ?? null;
                              const lines = cell?.lines ?? 0;
                              const shows = cell?.shows ?? 0;
                              const heat = heatLevel(
                                lines,
                                shows,
                                filteredMatrix.maxCellLines,
                              );
                              const isSelected =
                                selection.kind === "cell" &&
                                selection.characterId === row.character.id &&
                                selection.chapterFile === ch.file;
                              return (
                                <td
                                  key={ch.file}
                                  className="overview-cell-td"
                                  data-heat={heat}
                                  data-selected={isSelected ? "on" : undefined}
                                >
                                  <button
                                    type="button"
                                    className="overview-cell-btn"
                                    onClick={() =>
                                      setSelection({
                                        kind: "cell",
                                        characterId: row.character.id,
                                        chapterFile: ch.file,
                                      })
                                    }
                                    onDoubleClick={() => {
                                      const first = cell?.scenes[0];
                                      if (first !== undefined) {
                                        onOpenScene(first.scene_id);
                                      }
                                    }}
                                    title={
                                      cell === null
                                        ? `${row.character.name} / ${chapterDisplayName(ch)}：出番なし`
                                        : `${row.character.name} / ${chapterDisplayName(ch)}：台詞 ${lines}行・立ち絵 ${shows}回（ダブルクリックで最初のシーンを開く）`
                                    }
                                  >
                                    {lines > 0 ? (
                                      <>
                                        <span>{lines}</span>
                                        {shows > 0 && (
                                          <span className="overview-cell-sub">
                                            立{shows}
                                          </span>
                                        )}
                                      </>
                                    ) : shows > 0 ? (
                                      <span className="overview-cell-sub">
                                        立{shows}
                                      </span>
                                    ) : (
                                      <span className="overview-cell-zero">
                                        ·
                                      </span>
                                    )}
                                  </button>
                                </td>
                              );
                            })}
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </div>
            )}

          {/* 2. 伏線の仕込み→回収タイムライン */}
          {overview !== null && tab === "foreshadows" && (
            <div
              id="overview-panel-foreshadows"
              role="tabpanel"
              aria-labelledby="overview-tab-foreshadows"
              className="overview-section"
            >
              {!overview.foreshadows.complete &&
                overview.foreshadows.limit !== null && (
                  <div className="overview-notice" role="status">
                    {overview.foreshadows.limit}
                    （未仕込み回収の有無は未確定の伏線が残る場合があります）
                  </div>
                )}

              <div className="overview-filters">
                <fieldset
                  className="mode-switch"
                  aria-label="伏線の状態で絞り込む"
                >
                  {(
                    [
                      ["all", "すべて"],
                      ["attention", `要確認 (${attentionCount})`],
                      ["unpaid", "未回収"],
                      ["resolved", "回収済"],
                    ] as const
                  ).map(([key, label]) => (
                    <button
                      key={key}
                      type="button"
                      aria-pressed={fsFilter === key}
                      onClick={() => setFsFilter(key)}
                    >
                      {label}
                    </button>
                  ))}
                </fieldset>
                <label className="flow-filter">
                  関わる人物
                  <select
                    value={effectiveFsCharFilter ?? ""}
                    onChange={(e) =>
                      setFsCharFilter(
                        e.target.value === "" ? null : e.target.value,
                      )
                    }
                  >
                    <option value="">すべて</option>
                    {overview.appearances.characters
                      .filter((c) => c.registered)
                      .map((c) => (
                        <option key={c.id} value={c.id}>
                          {c.name}
                        </option>
                      ))}
                  </select>
                </label>
                <span className="flow-spacer" />
                <span className="overview-meta">
                  ● 仕込み　◆ 回収（全 {overview.foreshadows.total_scenes}{" "}
                  シーン）
                </span>
              </div>

              {filteredForeshadows.length === 0 ? (
                <p className="overview-empty">
                  {overview.foreshadows.items.length === 0
                    ? "設定DBに伏線（foreshadow）エントリがまだありません。"
                    : "条件に合う伏線がありません。"}
                </p>
              ) : (
                <div className="overview-timeline">
                  <div className="overview-tl-header">
                    <div className="overview-tl-label-col">伏線</div>
                    <div className="overview-tl-track-col">
                      {chapterStarts.map((cs) => (
                        <span
                          key={`${cs.order}-${cs.label}`}
                          className="overview-tl-chapter-tick"
                          style={{
                            left: `${timelinePercent(cs.order, overview.foreshadows.total_scenes)}%`,
                          }}
                          title={cs.label}
                        >
                          {cs.label}
                        </span>
                      ))}
                    </div>
                  </div>

                  {filteredForeshadows.map((item) => {
                    const setupOrders = item.setups
                      .map((p) => p.order)
                      .filter((o): o is number => o !== null);
                    const payoffOrders = item.payoffs
                      .map((p) => p.order)
                      .filter((o): o is number => o !== null);
                    const setupOrderSet = new Set(setupOrders);
                    const payoffOrderSet = new Set(payoffOrders);
                    const allOrders = [...setupOrders, ...payoffOrders];
                    const minOrder =
                      allOrders.length > 0 ? Math.min(...allOrders) : null;
                    const maxOrder =
                      allOrders.length > 0 ? Math.max(...allOrders) : null;
                    const isSelected =
                      selection.kind === "foreshadow" &&
                      selection.id === item.id;
                    const brokenPins = [...item.setups, ...item.payoffs].filter(
                      (p) => !p.exists,
                    );

                    return (
                      <div
                        key={item.path}
                        className="overview-tl-row"
                        data-selected={isSelected ? "on" : undefined}
                      >
                        <div className="overview-tl-label-col">
                          <div className="overview-tl-title-line">
                            <button
                              type="button"
                              className="overview-link-btn"
                              onClick={() =>
                                setSelection({
                                  kind: "foreshadow",
                                  id: item.id,
                                })
                              }
                              onDoubleClick={() => onOpenEntry(item.path)}
                              title="クリックで詳細を表示、ダブルクリックで設定DBを開く"
                            >
                              {item.name}
                            </button>
                            <span
                              className="overview-status-badge"
                              data-status={item.status}
                            >
                              {FORESHADOW_STATUS_LABEL[item.status]}
                            </span>
                            {item.bypassable && (
                              <span
                                className="overview-status-badge"
                                data-status="out_of_order"
                                title="仕込みを通らずに回収へ着ける経路があります"
                              >
                                未仕込み回収あり
                              </span>
                            )}
                          </div>
                          <div className="overview-tl-sub">
                            {item.span_scenes !== null && (
                              <span>間隔 {item.span_scenes} シーン</span>
                            )}
                            {item.related.length > 0 && (
                              <span>
                                人物：
                                {item.related.map((r) => r.name).join("・")}
                              </span>
                            )}
                            {brokenPins.length > 0 && (
                              <span className="overview-broken-note">
                                不明シーン：
                                {brokenPins.map((p) => p.scene_id).join(", ")}
                              </span>
                            )}
                          </div>
                        </div>

                        <div className="overview-tl-track-col">
                          <div className="overview-tl-axis" />
                          {chapterStarts.map((cs) => (
                            <span
                              key={`grid-${cs.order}`}
                              className="overview-tl-gridline"
                              style={{
                                left: `${timelinePercent(cs.order, overview.foreshadows.total_scenes)}%`,
                              }}
                            />
                          ))}
                          {minOrder !== null &&
                            maxOrder !== null &&
                            maxOrder > minOrder && (
                              <span
                                className="overview-tl-span"
                                data-status={item.status}
                                style={{
                                  left: `${timelinePercent(minOrder, overview.foreshadows.total_scenes)}%`,
                                  width: `${
                                    timelinePercent(
                                      maxOrder,
                                      overview.foreshadows.total_scenes,
                                    ) -
                                    timelinePercent(
                                      minOrder,
                                      overview.foreshadows.total_scenes,
                                    )
                                  }%`,
                                }}
                              />
                            )}
                          {item.setups
                            .filter((p) => p.exists && p.order !== null)
                            .map((pin) => {
                              const overlap =
                                pin.order !== null &&
                                payoffOrderSet.has(pin.order);
                              return (
                                <button
                                  key={`setup-${pin.scene_id}`}
                                  type="button"
                                  className={
                                    overlap
                                      ? "overview-tl-pin is-setup is-overlap"
                                      : "overview-tl-pin is-setup"
                                  }
                                  style={{
                                    left: `${timelinePercent(pin.order ?? 0, overview.foreshadows.total_scenes)}%`,
                                  }}
                                  title={`仕込み：${pin.title ?? pin.scene_id} (#${pin.scene_id}) — クリックで詳細、ダブルクリックで本文を開く`}
                                  aria-label={`仕込み ${pin.title ?? pin.scene_id}`}
                                  onClick={() =>
                                    setSelection({
                                      kind: "foreshadow",
                                      id: item.id,
                                    })
                                  }
                                  onDoubleClick={() =>
                                    onOpenScene(pin.scene_id)
                                  }
                                />
                              );
                            })}
                          {item.payoffs
                            .filter((p) => p.exists && p.order !== null)
                            .map((pin) => {
                              const overlap =
                                pin.order !== null &&
                                setupOrderSet.has(pin.order);
                              return (
                                <button
                                  key={`payoff-${pin.scene_id}`}
                                  type="button"
                                  className={
                                    overlap
                                      ? "overview-tl-pin is-payoff is-overlap"
                                      : "overview-tl-pin is-payoff"
                                  }
                                  style={{
                                    left: `${timelinePercent(pin.order ?? 0, overview.foreshadows.total_scenes)}%`,
                                  }}
                                  title={`回収：${pin.title ?? pin.scene_id} (#${pin.scene_id}) — クリックで詳細、ダブルクリックで本文を開く`}
                                  aria-label={`回収 ${pin.title ?? pin.scene_id}`}
                                  onClick={() =>
                                    setSelection({
                                      kind: "foreshadow",
                                      id: item.id,
                                    })
                                  }
                                  onDoubleClick={() =>
                                    onOpenScene(pin.scene_id)
                                  }
                                />
                              );
                            })}
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          {/* 3. ルート／エンディング別 変数推移 */}
          {overview !== null && tab === "variables" && (
            <div
              id="overview-panel-variables"
              role="tabpanel"
              aria-labelledby="overview-tab-variables"
              className="overview-section"
            >
              {!overview.variables.complete &&
                overview.variables.limit !== null && (
                  <div className="overview-notice" role="status">
                    {overview.variables.limit}
                  </div>
                )}

              <div className="overview-filters">
                <label className="flow-filter">
                  たどる経路
                  <select
                    value={activeTrack?.id ?? ""}
                    onChange={(e) => {
                      setTrackId(e.target.value);
                      setSelectedVars(null);
                    }}
                  >
                    {endingTracks.length > 0 && (
                      <optgroup label="エンディング">
                        {endingTracks.map((t) => (
                          <option key={t.id} value={t.id}>
                            {t.label}
                            {t.reached
                              ? ""
                              : overview.variables.complete
                                ? "（到達不可）"
                                : "（未確認）"}
                          </option>
                        ))}
                      </optgroup>
                    )}
                    {routeTracks.length > 0 && (
                      <optgroup label="ルート">
                        {routeTracks.map((t) => (
                          <option key={t.id} value={t.id}>
                            ルート：{t.label}
                            {t.reached
                              ? ""
                              : overview.variables.complete
                                ? "（到達不可）"
                                : "（未確認）"}
                          </option>
                        ))}
                      </optgroup>
                    )}
                  </select>
                </label>
                {activeTrack?.reached && (
                  <span className="overview-meta">
                    通過 {activeTrack.scenes.length} シーン ・ 変化{" "}
                    {activeTrack.changes.length} 回
                    {activeTrack.truncated ? "（上限で省略）" : ""}
                  </span>
                )}
              </div>

              {activeTrack === null ? (
                <p className="overview-empty">
                  エンディングやルート設定のあるシーンがありません。
                </p>
              ) : !activeTrack.reached ? (
                <p className="overview-empty">
                  {overview.variables.complete
                    ? `開始シーンからこの経路（${activeTrack.label}）へ到達する経路が見つかりませんでした。`
                    : `探索上限に当たったため、この経路（${activeTrack.label}）への到達は未確認です。`}
                </p>
              ) : (
                <>
                  {activeTrack.choices.length > 0 && (
                    <div className="overview-choices-strip">
                      <span className="overview-choices-label">代表経路：</span>
                      <span>{activeTrack.choices.join(" → ")}</span>
                    </div>
                  )}

                  {numericVars.length > 0 && (
                    <div className="overview-var-chips">
                      {numericVars.map((v) => {
                        const checked = effectiveSelectedVars.includes(v.key);
                        const { colorSlot } = seriesStyleFor(
                          v.key,
                          allNumericKeys,
                        );
                        return (
                          <label
                            key={v.key}
                            className="overview-var-chip"
                            data-checked={checked ? "on" : undefined}
                          >
                            <input
                              type="checkbox"
                              checked={checked}
                              onChange={() => toggleVarKey(v.key)}
                            />
                            {checked && (
                              <span
                                className="overview-var-dot"
                                data-series={colorSlot}
                              />
                            )}
                            <span>{v.key}</span>
                          </label>
                        );
                      })}
                    </div>
                  )}

                  {chart !== null && chart.series.length > 0 && (
                    <div className="overview-chart-card">
                      <VariableStepChart
                        chart={chart}
                        track={activeTrack}
                        selectedChangeKey={
                          selection.kind === "change" &&
                          selection.trackId === activeTrack.id
                            ? selection.changeKey
                            : null
                        }
                        onSelectChange={(changeKey) =>
                          setSelection({
                            kind: "change",
                            trackId: activeTrack.id,
                            changeKey,
                          })
                        }
                        onOpenChange={(ch) => onOpenAt(ch.file, ch.span)}
                      />
                    </div>
                  )}

                  <div className="overview-subgrid">
                    <div className="overview-card">
                      <h3 className="overview-card-title">到達時の変数値</h3>
                      {overview.variables.variables.length === 0 ? (
                        <p className="overview-empty-sm">変数がありません。</p>
                      ) : (
                        <table className="overview-table">
                          <thead>
                            <tr>
                              <th className="overview-table-th">変数</th>
                              <th className="overview-table-th">型</th>
                              <th className="overview-table-th">初期値</th>
                              <th className="overview-table-th">到達値</th>
                            </tr>
                          </thead>
                          <tbody>
                            {overview.variables.variables.map((v) => {
                              const finalVal =
                                activeTrack.final_values[v.key] ?? null;
                              const changed = finalVal !== v.initial;
                              return (
                                <tr
                                  key={v.key}
                                  data-changed={changed ? "on" : undefined}
                                >
                                  <td className="overview-table-td">
                                    <code>{v.key}</code>
                                  </td>
                                  <td className="overview-table-td">
                                    {v.type}
                                  </td>
                                  <td className="overview-table-td">
                                    {formatVarValue(v.initial)}
                                  </td>
                                  <td className="overview-table-td overview-val-final">
                                    {formatVarValue(finalVal)}
                                  </td>
                                </tr>
                              );
                            })}
                          </tbody>
                        </table>
                      )}
                    </div>

                    <div className="overview-card">
                      <h3 className="overview-card-title">
                        経路上の変数変化（{keyedChanges.length}件）
                      </h3>
                      {keyedChanges.length === 0 ? (
                        <p className="overview-empty-sm">
                          この経路上に @設定 による変化はありません。
                        </p>
                      ) : (
                        <ul className="overview-change-list">
                          {keyedChanges.map(({ ch, key }) => {
                            const scTitle =
                              activeTrack.scenes[ch.scene_step]?.title ??
                              sceneTitleById.get(ch.scene_id) ??
                              ch.scene_id;
                            const isSelected =
                              selection.kind === "change" &&
                              selection.trackId === activeTrack.id &&
                              selection.changeKey === key;
                            return (
                              <li key={key}>
                                <button
                                  type="button"
                                  className="overview-change-btn"
                                  data-selected={isSelected ? "on" : undefined}
                                  title="クリックで詳細を表示、ダブルクリックで @設定 行を開く"
                                  onClick={() =>
                                    setSelection({
                                      kind: "change",
                                      trackId: activeTrack.id,
                                      changeKey: key,
                                    })
                                  }
                                  onDoubleClick={() =>
                                    onOpenAt(ch.file, ch.span)
                                  }
                                >
                                  <span className="overview-change-scene">
                                    {scTitle}
                                  </span>
                                  <code>{ch.var}</code>
                                  <span className="overview-change-diff">
                                    {formatVarValue(ch.before)} →{" "}
                                    <strong>{formatVarValue(ch.after)}</strong>
                                  </span>
                                </button>
                              </li>
                            );
                          })}
                        </ul>
                      )}
                    </div>
                  </div>
                </>
              )}
            </div>
          )}
        </div>
      </div>

      {/* `.flow-screen-body` の直接の子としてリサイズハンドルと右文脈パネルを配置 */}
      <PanelResizeHandle />
      <aside className="overview-panel ctx-column" aria-label="俯瞰の詳細">
        <PanelWidthBar />
        <div className="panel-head">
          <h2 className="h-label">
            {resolvedCell !== null
              ? "出番の詳細"
              : resolvedForeshadow !== null
                ? "伏線の詳細"
                : resolvedChange !== null
                  ? "変数変化の詳細"
                  : "作品の俯瞰"}
          </h2>
        </div>
        <div className="panel-body overview-detail">
          {resolvedCell === null &&
            resolvedForeshadow === null &&
            resolvedChange === null &&
            overview !== null && (
              <div className="overview-summary-box">
                <dl className="overview-kv">
                  <dt className="overview-kv-key">章 / シーン</dt>
                  <dd className="overview-kv-val">
                    {overview.chapters.length} 章 / {overview.scenes.length}{" "}
                    シーン
                  </dd>
                  <dt className="overview-kv-key">キャラクター</dt>
                  <dd className="overview-kv-val">
                    {
                      overview.appearances.characters.filter(
                        (c) => c.registered,
                      ).length
                    }{" "}
                    名
                  </dd>
                  <dt className="overview-kv-key">総台詞数</dt>
                  <dd className="overview-kv-val">
                    {overview.appearances.total_lines.toLocaleString()} 行
                  </dd>
                  <dt className="overview-kv-key">伏線</dt>
                  <dd className="overview-kv-val">
                    {overview.foreshadows.items.length} 件（要確認{" "}
                    {attentionCount} 件）
                  </dd>
                  <dt className="overview-kv-key">到達経路</dt>
                  <dd className="overview-kv-val">
                    {overview.variables.tracks.filter((t) => t.reached).length}{" "}
                    / {overview.variables.tracks.length}
                  </dd>
                </dl>
                <p className="overview-hint">
                  マトリクスのマス・伏線行・グラフの変化点をクリックすると、ここに詳細と本文／設定DBへのジャンプが出ます。
                </p>
              </div>
            )}

          {resolvedCell !== null && (
            <div className="overview-summary-box">
              <div className="overview-detail-head">
                <strong>{resolvedCell.character.name}</strong>
                <span>{resolvedCell.chapterTitle}</span>
              </div>
              {resolvedCell.character.entry_path !== null && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    if (resolvedCell.character.entry_path !== null) {
                      onOpenEntry(resolvedCell.character.entry_path);
                    }
                  }}
                >
                  設定DBで開く
                </button>
              )}
              {resolvedCell.cell === null ||
              resolvedCell.cell.scenes.length === 0 ? (
                <p className="overview-hint">
                  現在の絞り込み条件では、この章での登場はありません。
                </p>
              ) : (
                <>
                  <p className="overview-meta">
                    台詞 {resolvedCell.cell.lines} 行 ・ 立ち絵{" "}
                    {resolvedCell.cell.shows} 回 ・{" "}
                    {resolvedCell.cell.scenes.length} シーン
                  </p>
                  <ul className="overview-jump-list">
                    {resolvedCell.cell.scenes.map((hit) => (
                      <li key={hit.scene_id}>
                        <button
                          type="button"
                          className="overview-jump-btn"
                          onClick={() => onOpenScene(hit.scene_id)}
                        >
                          <span>{hit.title}</span>
                          <span className="overview-jump-meta">
                            台詞{hit.lines}
                            {hit.shows > 0 ? ` / 立${hit.shows}` : ""}
                          </span>
                        </button>
                      </li>
                    ))}
                  </ul>
                </>
              )}
            </div>
          )}

          {resolvedForeshadow !== null && (
            <div className="overview-summary-box">
              <div className="overview-detail-head">
                <strong>{resolvedForeshadow.name}</strong>
                <span
                  className="overview-status-badge"
                  data-status={resolvedForeshadow.status}
                >
                  {FORESHADOW_STATUS_LABEL[resolvedForeshadow.status]}
                </span>
              </div>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onOpenEntry(resolvedForeshadow.path)}
              >
                設定DBで開く
              </button>
              {resolvedForeshadow.hint !== "" && (
                <div className="overview-detail-block">
                  <h4>仕込む内容</h4>
                  <p>{resolvedForeshadow.hint}</p>
                </div>
              )}
              {resolvedForeshadow.truth !== "" && (
                <div className="overview-detail-block">
                  <h4>明かすこと</h4>
                  <p>{resolvedForeshadow.truth}</p>
                </div>
              )}
              {resolvedForeshadow.bypassable &&
                resolvedForeshadow.bypass_example !== null && (
                  <div className="overview-notice" role="status">
                    仕込みを通らず回収へ着く経路：
                    {resolvedForeshadow.bypass_example.length === 0
                      ? "選択肢なし"
                      : resolvedForeshadow.bypass_example.join(" → ")}
                  </div>
                )}
              <div className="overview-detail-block">
                <h4>仕込み（{resolvedForeshadow.setups.length}）</h4>
                {resolvedForeshadow.setups.length === 0 ? (
                  <p className="overview-hint">未設定</p>
                ) : (
                  <ul className="overview-jump-list">
                    {resolvedForeshadow.setups.map((p) => (
                      <li key={`s-${p.scene_id}`}>
                        {p.exists ? (
                          <button
                            type="button"
                            className="overview-jump-btn"
                            onClick={() => onOpenScene(p.scene_id)}
                          >
                            <span>{p.title ?? p.scene_id}</span>
                            <span className="overview-jump-meta">
                              #{p.scene_id}
                            </span>
                          </button>
                        ) : (
                          <span className="overview-broken-note">
                            #{p.scene_id}（見つかりません）
                          </span>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </div>
              <div className="overview-detail-block">
                <h4>回収（{resolvedForeshadow.payoffs.length}）</h4>
                {resolvedForeshadow.payoffs.length === 0 ? (
                  <p className="overview-hint">未設定</p>
                ) : (
                  <ul className="overview-jump-list">
                    {resolvedForeshadow.payoffs.map((p) => (
                      <li key={`p-${p.scene_id}`}>
                        {p.exists ? (
                          <button
                            type="button"
                            className="overview-jump-btn"
                            onClick={() => onOpenScene(p.scene_id)}
                          >
                            <span>{p.title ?? p.scene_id}</span>
                            <span className="overview-jump-meta">
                              #{p.scene_id}
                            </span>
                          </button>
                        ) : (
                          <span className="overview-broken-note">
                            #{p.scene_id}（見つかりません）
                          </span>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </div>
              {resolvedForeshadow.related.length > 0 && (
                <div className="overview-detail-block">
                  <h4>関わる人物</h4>
                  <div className="overview-related-list">
                    {resolvedForeshadow.related.map((r) =>
                      r.entry_path !== null ? (
                        <button
                          key={r.id}
                          type="button"
                          className="btn btn-sm"
                          onClick={() => {
                            if (r.entry_path !== null) {
                              onOpenEntry(r.entry_path);
                            }
                          }}
                        >
                          {r.name}
                        </button>
                      ) : (
                        <span key={r.id} className="overview-badge">
                          {r.name}
                        </span>
                      ),
                    )}
                  </div>
                </div>
              )}
            </div>
          )}

          {resolvedChange !== null && (
            <div className="overview-summary-box">
              <div className="overview-detail-head">
                <code>{resolvedChange.var}</code>
                <span>
                  {formatVarValue(resolvedChange.before)} →{" "}
                  <strong>{formatVarValue(resolvedChange.after)}</strong>
                </span>
              </div>
              <p className="overview-meta">
                シーン：
                {sceneTitleById.get(resolvedChange.scene_id) ??
                  resolvedChange.scene_id}
                （#{resolvedChange.scene_id} / {resolvedChange.file}）
              </p>
              <button
                type="button"
                className="btn btn-primary btn-sm"
                onClick={() =>
                  onOpenAt(resolvedChange.file, resolvedChange.span)
                }
              >
                @設定 の行を本文で開く
              </button>
            </div>
          )}
        </div>
      </aside>
    </>
  );
}

/** `tokens.css` 準拠の軽量インライン SVG ステップ折れ線グラフ。 */
function VariableStepChart({
  chart,
  track,
  selectedChangeKey,
  onSelectChange,
  onOpenChange,
}: {
  readonly chart: ReturnType<typeof buildNumericChart>;
  readonly track: NonNullable<ProjectOverview["variables"]["tracks"][number]>;
  readonly selectedChangeKey: string | null;
  readonly onSelectChange: (changeKey: string) => void;
  readonly onOpenChange: (change: TrackVarChange) => void;
}) {
  const innerW = CHART_WIDTH - CHART_PAD.left - CHART_PAD.right;
  const innerH = CHART_HEIGHT - CHART_PAD.top - CHART_PAD.bottom;
  const xOf = (step: number) =>
    CHART_PAD.left + (step / Math.max(1, chart.maxStep)) * innerW;
  const yOf = (val: number) => {
    const ratio = (val - chart.yMin) / Math.max(1, chart.yMax - chart.yMin);
    return CHART_PAD.top + innerH - ratio * innerH;
  };
  const labelEvery = Math.max(1, Math.ceil(track.scenes.length / 8));

  return (
    // biome-ignore lint/a11y/useSemanticElements: 対話点を含む SVG チャートは fieldset にできず role="img" だと子の button を隠すため
    <svg
      className="overview-svg-chart"
      viewBox={`0 0 ${CHART_WIDTH} ${CHART_HEIGHT}`}
      role="group"
      aria-label={`${track.label} の数値変数推移グラフ`}
    >
      {chart.ticks.map((tick) => {
        const y = yOf(tick);
        return (
          <g key={`y-${tick}`}>
            <line
              className="overview-chart-grid"
              x1={CHART_PAD.left}
              x2={CHART_WIDTH - CHART_PAD.right}
              y1={y}
              y2={y}
            />
            <text
              className="overview-chart-axis-text"
              x={CHART_PAD.left - 8}
              y={y + 4}
              textAnchor="end"
            >
              {tick}
            </text>
          </g>
        );
      })}

      <text
        className="overview-chart-axis-text"
        x={xOf(0)}
        y={CHART_HEIGHT - 12}
        textAnchor="start"
      >
        開始
      </text>
      {track.scenes.map((sc, idx) => {
        const step = idx + 1;
        const isLast = step === track.scenes.length;
        if (step % labelEvery !== 0 && !isLast) {
          return null;
        }
        const short =
          sc.title.length > 7 ? `${sc.title.slice(0, 6)}…` : sc.title;
        return (
          <text
            key={`x-${sc.step}-${sc.scene_id}`}
            className="overview-chart-axis-text"
            x={xOf(step)}
            y={CHART_HEIGHT - 12}
            textAnchor={isLast ? "end" : "middle"}
          >
            {short}
          </text>
        );
      })}

      {chart.series.map((s) => (
        <g key={s.key}>
          <path
            className="overview-chart-line"
            data-series={s.colorSlot}
            strokeDasharray={s.dashed ? "6 3" : undefined}
            d={buildStepPath(s.points, xOf, yOf)}
            fill="none"
          />
          {s.points.map((pt) => {
            if (pt.change === null || pt.changeKey === null) return null;
            const ch = pt.change;
            const key = pt.changeKey;
            const selected = selectedChangeKey === key;
            return (
              // biome-ignore lint/a11y/useSemanticElements: SVG 内の変化点マーカーは <button> にできないため
              <circle
                key={`${s.key}-${key}`}
                className="overview-chart-dot"
                data-series={s.colorSlot}
                data-selected={selected ? "on" : undefined}
                cx={xOf(pt.xStep)}
                cy={yOf(pt.value)}
                r={selected ? 6.5 : 5}
                tabIndex={0}
                role="button"
                aria-label={`${s.key}: ${formatVarValue(ch.before)} → ${formatVarValue(ch.after)} (${ch.scene_id})`}
                onClick={() => onSelectChange(key)}
                onDoubleClick={() => onOpenChange(ch)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    onSelectChange(key);
                  } else if (e.key === " ") {
                    e.preventDefault();
                    onOpenChange(ch);
                  }
                }}
              >
                <title>
                  {`${s.key}: ${formatVarValue(ch.before)} → ${formatVarValue(ch.after)} (#${ch.scene_id} / クリックで詳細、ダブルクリックで開く)`}
                </title>
              </circle>
            );
          })}
        </g>
      ))}
    </svg>
  );
}
