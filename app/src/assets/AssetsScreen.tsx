// 素材カタログの画面（T2-3、D054。docs/ui/mockups/05-assets.html）：意味名ごとの状態（ファイルあり・
// 仮素材・未登録）、使用回数、初出、立ち絵のキャラ×差分の表、使用シーン。未登録の意味名をカタログに足し、
// `assets/` の中のファイルを割り当て、発注リスト（CSV）を書き出す。カタログはコアがテキストの行を足すか
// 1行を差し替えて書く（ほかの行は変えない）。

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  addCatalogEntries,
  assetList,
  assetLocation,
  assetUrl,
  assignAssetFile,
  copyText,
  exportOrders,
  getWindowPixelScale,
  importAndAssignAssetFile,
  onAssetDragDrop,
  pickAssetFile,
} from "../core/api.ts";
import type {
  AssetList,
  AssetRow,
  CatalogWritten,
  SceneSummary,
  Summary,
} from "../core/types.ts";
import { placeholderColors } from "../preview/placeholder.ts";
import { Icon } from "../shell/icons.tsx";
import {
  PanelResizeHandle,
  PanelWidthBar,
} from "../shell/PanelLayoutContext.tsx";
import { useScreenStatus } from "../shell/StatusBar.tsx";
import { assetsStatus } from "../shell/status.ts";
import {
  type AssetTab,
  type AssetViewMode,
  addableKeys,
  assetKey,
  canDropAssign,
  countAssets,
  displayName,
  expressionMatrix,
  filterRows,
  isAllowedDropExtension,
  KIND_LABEL,
  ORDER_COLUMNS,
  physicalToCssPoint,
  rowId,
  STATE_LABEL,
  TABS,
  usesByScene,
} from "./model.ts";

const FILE = "assets/catalog.yaml";
const VIEW_MODE_KEY = "scn-studio.assets.view-mode";

function loadAssetViewMode(): AssetViewMode {
  try {
    return localStorage.getItem(VIEW_MODE_KEY) === "grid" ? "grid" : "table";
  } catch {
    return "table";
  }
}

/** Tauri の物理ピクセル座標から `[data-asset-drop-key]` 要素を逆引きする。 */
function dropTargetKeyAt(
  pos: {
    readonly x: number;
    readonly y: number;
  },
  scale: number,
): string | null {
  if (typeof document === "undefined") return null;
  const css = physicalToCssPoint(pos, scale);
  const hit = document.elementFromPoint(css.x, css.y);
  const el = hit?.closest<HTMLElement>("[data-asset-drop-key]") ?? null;
  return el?.dataset.assetDropKey ?? null;
}

interface Props {
  /** 作品フォルダ（ファイルを選ぶときの初めの場所）。 */
  readonly root: string;
  /** 本文が変わったら、一覧を取り直す（使用回数）。 */
  readonly summary: Summary;
  readonly scenes: readonly SceneSummary[];
  /** 設定ファイルが外部で変わったら増える。 */
  readonly settingsVersion: number;
  /** 画面を見せた回数（`assets/` に外部で置いたファイルを、見せるたびに読み直す。T4-13）。 */
  readonly shown: number;
  /** カタログを書いた後（補完の材料と解析の結果を入れる）。 */
  readonly onWritten: (result: CatalogWritten) => void;
  /** 使用箇所へ移る。 */
  readonly onOpenLocation: (file: string, offset: number) => void;
  /** 画面が表示中か（KeepAlive 配下では DOM の `[hidden]` 祖先も合わせて確認する。T5-12）。 */
  readonly visible?: boolean;
  /** UI ズーム倍率（変更時に D&D 物理→CSS スケールを再取得する。T5-12）。 */
  readonly uiZoom?: number;
  /** 選ぶ素材（パレットから。`seq` が変わったら、絞り込みを外して選ぶ。T4-20）。 */
  readonly request?: { readonly id: string; readonly seq: number } | null;
}

/** キャラ×差分の表のマスのクラス（モック v1 の .mx：あり・仮素材は琥珀の点線・未登録は琥珀の実線）。 */
const MX_CLASS: Readonly<Record<AssetRow["state"], string>> = {
  file: "has",
  placeholder: "ph",
  unregistered: "unreg",
};

/** 状態のラベルの部品のクラス（モック v1：仮素材は琥珀の点線、未登録は琥珀の実線）。 */
const TAG_CLASS: Readonly<Record<AssetRow["state"], string>> = {
  file: "tag",
  placeholder: "tag tag-ph",
  unregistered: "tag tag-warn",
};

function StateBadge({ row }: { readonly row: AssetRow }) {
  if (row.state === "file") {
    return <span className="assets-state-file">{STATE_LABEL.file}</span>;
  }
  return (
    <span className={TAG_CLASS[row.state]}>
      {row.state === "unregistered" && (
        <Icon name="warning" size={11} stroke={2.2} />
      )}
      {STATE_LABEL[row.state]}
    </span>
  );
}

function fileText(row: AssetRow): string {
  if (row.state === "unregistered") return "本文で使用、カタログに無し";
  if (row.file === null) return "—";
  return row.path === null ? `${row.file}（見つからない）` : row.file;
}

export function AssetsScreen({
  root,
  summary,
  scenes,
  settingsVersion,
  shown,
  onWritten,
  onOpenLocation,
  visible = true,
  uiZoom = 1,
  request = null,
}: Props) {
  const rootRef = useRef<HTMLDivElement>(null);
  const scaleRef = useRef<number>(
    typeof window !== "undefined" && window.devicePixelRatio > 0
      ? window.devicePixelRatio
      : 1,
  );
  useEffect(() => {
    void uiZoom;
    void shown;
    let alive = true;
    const refreshScale = () => {
      void getWindowPixelScale().then((s) => {
        if (alive && Number.isFinite(s) && s > 0) scaleRef.current = s;
      });
    };
    refreshScale();
    if (typeof window !== "undefined") {
      window.addEventListener("resize", refreshScale);
      return () => {
        alive = false;
        window.removeEventListener("resize", refreshScale);
      };
    }
    return () => {
      alive = false;
    };
  }, [uiZoom, shown]);
  const [list, setList] = useState<AssetList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** 素材のフォルダ（`assets/`）の絶対のパス（T3-1、H5。Finder で探さずに済むように見せる）。 */
  const [folder, setFolder] = useState<string | null>(null);
  useEffect(() => {
    void root;
    let live = true;
    assetLocation(null, false)
      .then((path) => {
        if (live) setFolder(path);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [root]);

  /** 素材の場所を OS のファイルの画面で開く（`file` が null なら素材のフォルダ）。 */
  const reveal = (file: string | null) => {
    assetLocation(file, true)
      .then(() => setError(null))
      .catch((e: unknown) => setError(String(e)));
  };

  /** パスをコピーする（押したその場でコピーする。待ってからだと、クリップボードに書かせてもらえないことがある）。 */
  const copyPath = (path: string | null) => {
    if (path === null) return;
    void copyText(path).then((ok) => {
      if (ok) {
        setNotice(`パスをコピーしました：${path}`);
        setError(null);
      } else {
        setError(
          `コピーできませんでした。パスを選んでコピーしてください：${path}`,
        );
      }
    });
  };
  const [tab, setTab] = useState<AssetTab>("all");
  const [viewMode, setViewMode] = useState<AssetViewMode>(loadAssetViewMode);
  const [missingOnly, setMissingOnly] = useState(false);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [dropHoverId, setDropHoverId] = useState<string | null>(null);
  const rowsRef = useRef<readonly AssetRow[]>([]);
  rowsRef.current = list?.rows ?? [];
  const busyRef = useRef(false);
  const requestSeq = request?.seq ?? 0;
  const requestId = request?.id ?? null;
  useEffect(() => {
    if (requestSeq === 0 || requestId === null) return;
    setTab("all");
    setMissingOnly(false);
    setQuery("");
    setSelected(requestId);
  }, [requestSeq, requestId]);

  useEffect(() => {
    void summary;
    void settingsVersion;
    void shown;
    let live = true;
    assetList()
      .then((l) => {
        if (live) setList(l);
      })
      .catch((e: unknown) => {
        if (live) setError(String(e));
      });
    return () => {
      live = false;
    };
  }, [summary, settingsVersion, shown]);

  const rows = useMemo(
    () => filterRows(list?.rows ?? [], { tab, missingOnly, query }),
    [list, tab, missingOnly, query],
  );
  const counts = useMemo(() => countAssets(list?.rows ?? []), [list]);
  useScreenStatus(
    "assets",
    assetsStatus({
      files: counts.registered - counts.placeholders,
      placeholders: counts.placeholders,
      unregistered: counts.unregistered,
    }),
  );
  const matrix = useMemo(
    () => (list === null ? null : expressionMatrix(list)),
    [list],
  );
  const addable = useMemo(() => addableKeys(list?.rows ?? []), [list]);
  const row = list?.rows.find((r) => rowId(r) === selected) ?? null;
  /** 選んだ素材の場所（ファイルか、置く場所のフォルダ。先に求めて見せておき、コピーはその場でコピーする）。 */
  const rowFile = row?.file ?? null;
  const rowPath = row?.path ?? null;
  const [rowLocation, setRowLocation] = useState<string | null>(null);
  useEffect(() => {
    void root;
    void rowPath; // ファイルが置かれたら（一覧の読み直し）、求め直す。
    setRowLocation(null);
    if (rowFile === null) return;
    let live = true;
    assetLocation(rowFile, false)
      .then((path) => {
        if (live) setRowLocation(path);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [rowFile, rowPath, root]);
  const titles = useMemo(
    () => new Map(scenes.map((s) => [s.id, s.title])),
    [scenes],
  );

  /** カタログを書く。書けなければ、理由を出す。 */
  const write = useCallback(
    (
      run: () => Promise<CatalogWritten>,
      done: string | ((result: CatalogWritten) => string),
      bypassBusy = false,
    ) => {
      if (!bypassBusy && busyRef.current) return;
      busyRef.current = true;
      setBusy(true);
      run()
        .then((result) => {
          setList(result.assets);
          onWritten(result);
          switch (result.edit.kind) {
            case "saved":
              setNotice(typeof done === "function" ? done(result) : done);
              setError(null);
              break;
            case "unchanged":
              setNotice("変わりませんでした（もうあります）");
              setError(null);
              break;
            case "unsupported":
              setNotice(null);
              setError(result.edit.message);
              break;
          }
        })
        .catch((e: unknown) => setError(String(e)))
        .finally(() => {
          busyRef.current = false;
          setBusy(false);
        });
    },
    [onWritten],
  );

  // T5-12：素材画面が表示中のみ Tauri ネイティブ D&D を受け取り、行・サムネイル・立ち絵セル・詳細欄へ割り当てる。
  // KeepAlive 配下では `visible: true -> false` の再描画が抑止されるため、実 DOM の `[hidden]` 祖先も毎回確認する。
  useEffect(() => {
    if (!visible) {
      setDropHoverId(null);
      return;
    }
    let alive = true;
    const unlisten = onAssetDragDrop((event) => {
      if (!alive) return;
      const rootEl = rootRef.current;
      if (rootEl === null || rootEl.closest("[hidden]") !== null) {
        setDropHoverId(null);
        return;
      }
      if (event.type === "leave") {
        setDropHoverId(null);
        return;
      }
      if (event.type === "enter" || event.type === "over") {
        setDropHoverId(dropTargetKeyAt(event.position, scaleRef.current));
        return;
      }
      const key = dropTargetKeyAt(event.position, scaleRef.current);
      setDropHoverId(null);
      if (busyRef.current || key === null || event.paths.length === 0) return;
      const target = rowsRef.current.find((r) => rowId(r) === key);
      if (target === undefined) return;
      if (!canDropAssign(target)) {
        setError(
          `${displayName(target)} のキャラクターが設定DBに未登録のため割り当てできません。先にキャラクターを登録してください`,
        );
        return;
      }
      const firstPath = event.paths[0];
      if (firstPath === undefined) return;
      if (!isAllowedDropExtension(target.kind, firstPath)) {
        setError(
          target.kind === "background" || target.kind === "expression"
            ? `${displayName(target)} には画像ファイル（png / jpg / webp / gif / avif）をドロップしてください`
            : `${displayName(target)} には音声ファイル（ogg / mp3 / wav / m4a / flac / opus）をドロップしてください`,
        );
        return;
      }
      const extraNote =
        event.paths.length > 1
          ? "（複数ドロップのため先頭1件を割り当てました）"
          : "";
      setSelected(key);
      write(
        () => importAndAssignAssetFile(assetKey(target), firstPath),
        (res) =>
          res.copied !== undefined && res.copied !== null
            ? `${displayName(target)} へ ${res.copied} をコピーして割り当てました${extraNote}`
            : `${displayName(target)} にファイルを割り当てました${extraNote}`,
      );
    }).catch(() => () => {});
    return () => {
      alive = false;
      void unlisten.then((fn) => fn());
    };
  }, [visible, write]);

  const assign = (target: AssetRow) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    pickAssetFile(root, target.kind)
      .then((path) => {
        if (path === null) {
          busyRef.current = false;
          setBusy(false);
          return;
        }
        write(
          () => assignAssetFile(assetKey(target), path),
          `${displayName(target)} にファイルを割り当てました`,
          true,
        );
      })
      .catch((e: unknown) => {
        setError(String(e));
        busyRef.current = false;
        setBusy(false);
      });
  };

  const firstUse = row === null ? null : (usesByScene(row)[0] ?? null);
  return (
    <div ref={rootRef} className="assets-screen-body">
      <main className="assets-main" aria-label="素材の一覧">
        <header className="work-head assets-head">
          <h1 className="h1">素材カタログ</h1>
          <span className="bible-path">{FILE}</span>
          <span className="tag">
            ファイルあり {counts.registered - counts.placeholders}
          </span>
          <span className="tag tag-ph">仮素材 {counts.placeholders}</span>
          <span className="tag tag-warn">
            <Icon name="warning" size={11} stroke={2.2} />
            未登録 {counts.unregistered}
          </span>
          <span className="grow" />
          <button
            type="button"
            className="btn"
            disabled={busy || addable.length === 0}
            title={
              addable.length === 0
                ? "カタログに足せる未登録の意味名はありません"
                : undefined
            }
            onClick={() =>
              write(
                () => addCatalogEntries(addable),
                `未登録の意味名をカタログに足しました（${addable.length}件。仮素材）`,
              )
            }
          >
            未登録をカタログに足す
          </button>
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy || list === null}
            onClick={() => {
              setBusy(true);
              exportOrders()
                .then((r) => {
                  setNotice(
                    `${r.path} に発注リストを書き出しました（${r.rows}行）`,
                  );
                  setError(null);
                })
                .catch((e: unknown) => setError(String(e)))
                .finally(() => setBusy(false));
            }}
          >
            発注リストを書き出す
          </button>
        </header>
        <div className="assets-toolbar">
          <fieldset className="mode-switch" aria-label="種別">
            {TABS.map((t) => (
              <button
                key={t.tab}
                type="button"
                aria-pressed={tab === t.tab}
                onClick={() => setTab(t.tab)}
              >
                {t.label}
              </button>
            ))}
          </fieldset>
          <fieldset className="mode-switch" aria-label="表示形式">
            <button
              type="button"
              aria-pressed={viewMode === "table"}
              onClick={() => {
                setViewMode("table");
                try {
                  localStorage.setItem(VIEW_MODE_KEY, "table");
                } catch {}
              }}
            >
              一覧
            </button>
            <button
              type="button"
              aria-pressed={viewMode === "grid"}
              onClick={() => {
                setViewMode("grid");
                try {
                  localStorage.setItem(VIEW_MODE_KEY, "grid");
                } catch {}
              }}
            >
              サムネイル
            </button>
          </fieldset>
          <label className="check">
            <input
              type="checkbox"
              checked={missingOnly}
              onChange={(event) => setMissingOnly(event.target.checked)}
            />
            仮素材と未登録だけ
          </label>
          <span className="grow" />
          <span className="assets-folder" title={folder ?? undefined}>
            <Icon name="folder" size={14} />
            <span className="assets-folder-path">{folder ?? "assets/"}</span>
          </span>
          <button
            type="button"
            className="btn btn-sm"
            title="素材のフォルダを Finder（Windows はエクスプローラー）で開く。無ければ作る"
            onClick={() => reveal(null)}
          >
            フォルダを開く
          </button>
          <button
            type="button"
            className="btn btn-sm"
            title="素材のフォルダのパスをクリップボードにコピーする"
            disabled={folder === null}
            onClick={() => copyPath(folder)}
          >
            パスをコピー
          </button>
          <label className="search assets-search">
            <Icon name="search" size={14} />
            <input
              type="search"
              aria-label="意味名で絞り込む"
              placeholder="意味名で絞り込む"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
        </div>
        {notice !== null && (
          <p className="notice assets-band" role="status">
            {notice}
          </p>
        )}
        {error !== null && (
          <p className="notice notice-danger assets-band" role="alert">
            {error}
          </p>
        )}
        {list === null ? (
          <p className="placeholder">素材を読んでいます…</p>
        ) : list.rows.length === 0 ? (
          <p className="placeholder">
            素材がありません。本文の @背景・@立ち絵・@BGM・@SE
            で使うと、ここに出ます。
          </p>
        ) : viewMode === "grid" ? (
          <div className="assets-table-scroll">
            <section className="assets-grid" aria-label="素材のサムネイル一覧">
              {rows.map((r) => {
                const id = rowId(r);
                const isSelected = id === selected;
                const isDropTarget = id === dropHoverId;
                const visual =
                  r.kind === "background" || r.kind === "expression";
                const ph = visual ? placeholderColors(displayName(r)) : null;
                return (
                  <article
                    key={id}
                    data-asset-drop-key={id}
                    className={[
                      "asset-card",
                      isSelected ? "is-selected" : "",
                      r.state === "unregistered" ? "is-unregistered" : "",
                      isDropTarget ? "is-drop-target" : "",
                    ]
                      .filter((c) => c !== "")
                      .join(" ")}
                  >
                    <button
                      type="button"
                      className="asset-card-body"
                      onClick={() => setSelected(id)}
                    >
                      <div
                        className={`asset-card-preview is-${r.kind}`}
                        style={
                          visual && r.path === null && ph !== null
                            ? {
                                background: `linear-gradient(135deg, ${ph[0]}, ${ph[1]})`,
                              }
                            : undefined
                        }
                      >
                        {visual && r.path !== null ? (
                          <img
                            className={`asset-card-img is-${r.kind}`}
                            src={assetUrl(r.path)}
                            alt={displayName(r)}
                            loading="lazy"
                          />
                        ) : visual ? (
                          <span className="asset-card-ph-label">
                            {isDropTarget
                              ? "ここにドロップして割り当て"
                              : displayName(r)}
                          </span>
                        ) : (
                          <span className="asset-card-audio-badge">
                            {r.kind === "bgm" ? "♪ BGM" : "✦ SE"}
                          </span>
                        )}
                      </div>
                      <div className="asset-card-meta">
                        <div className="asset-card-head">
                          <span className="t-caption t-3">
                            {KIND_LABEL[r.kind]}
                          </span>
                          <StateBadge row={r} />
                        </div>
                        <strong className="asset-card-title">
                          {displayName(r)}
                        </strong>
                        <span className="asset-card-sub mono">
                          {fileText(r)}
                        </span>
                      </div>
                    </button>
                    {!visual && r.path !== null && (
                      // biome-ignore lint/a11y/useMediaCaption: 素材の音を確認するだけで、字幕にする言葉が無い
                      <audio
                        className="asset-card-audio"
                        controls
                        preload="none"
                        src={assetUrl(r.path)}
                      />
                    )}
                  </article>
                );
              })}
            </section>
            {rows.length === 0 && (
              <p className="placeholder">条件に合う素材がありません。</p>
            )}
            <p className="assets-note">
              Finder（Windows
              はエクスプローラー）から画像・音声ファイルをカードや表の行へドラッグ＆ドロップすると直接割り当てできます（作品外のファイルは{" "}
              <span className="mono">assets/</span> へ安全にコピーされます）。
            </p>
          </div>
        ) : (
          <div className="assets-table-scroll">
            <table className="table assets-table">
              <thead>
                <tr>
                  <th>種別</th>
                  <th>意味名</th>
                  <th>ファイル</th>
                  <th>状態</th>
                  <th className="num">使用</th>
                  <th>初出</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((r) => {
                  const id = rowId(r);
                  const classes = [
                    id === selected ? "is-selected" : "",
                    r.state === "unregistered" ? "is-unregistered" : "",
                    id === dropHoverId ? "is-drop-target" : "",
                  ]
                    .filter((c) => c !== "")
                    .join(" ");
                  return (
                    <tr
                      key={id}
                      data-asset-drop-key={id}
                      className={classes || undefined}
                    >
                      <td className="assets-kind">{KIND_LABEL[r.kind]}</td>
                      <td>
                        <button
                          type="button"
                          className="assets-name"
                          onClick={() => setSelected(id)}
                        >
                          {displayName(r)}
                        </button>
                      </td>
                      <td
                        className={
                          r.file !== null && r.state !== "unregistered"
                            ? "mono assets-file"
                            : "assets-file muted"
                        }
                      >
                        {fileText(r)}
                      </td>
                      <td>
                        <StateBadge row={r} />
                      </td>
                      <td className="num">{r.uses.length}</td>
                      <td className="mono">{r.scenes[0] ?? "—"}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
            {rows.length === 0 && (
              <p className="placeholder">条件に合う素材がありません。</p>
            )}
            <p className="assets-note">
              意味名は本文の <span className="mono">@背景 屋上/夕方</span>{" "}
              などと一致します。ファイル名とエンジン側の名前への対応は、出力プロファイルで決めます。
            </p>
          </div>
        )}
      </main>
      <PanelResizeHandle />
      <aside className="assets-side ctx-column" aria-label="選んだ素材と立ち絵">
        <PanelWidthBar />
        <div className="panel-head">
          <h2 className="h-label">選んだ素材</h2>
        </div>
        <section
          className={
            row !== null && rowId(row) === dropHoverId
              ? "section assets-detail is-drop-target"
              : "section assets-detail"
          }
          data-asset-drop-key={row === null ? undefined : rowId(row)}
          aria-label="選んだ素材"
        >
          {row === null ? (
            <p className="empty">
              素材を選ぶと、使っているシーンとファイルの割り当てが出ます。
            </p>
          ) : (
            <>
              <div className="assets-detail-head">
                <span className="t-2">{KIND_LABEL[row.kind]}</span>
                <strong className="assets-detail-name">
                  {displayName(row)}
                </strong>
                <span className="grow" />
                <StateBadge row={row} />
              </div>
              <dl className="kv">
                <dt>ファイル</dt>
                <dd>
                  {row.state === "file" && row.file !== null ? (
                    <span className="mono">{row.file}</span>
                  ) : row.state === "placeholder" ? (
                    row.file === null ? (
                      `まだ無い（${row.kind === "bgm" || row.kind === "se" ? "プレビューでは無音" : "プレビューでは名前入りの色の矩形"}）`
                    ) : (
                      `${row.file} が見つかりません`
                    )
                  ) : (
                    "カタログに無い意味名です"
                  )}
                </dd>
                {rowLocation !== null && (
                  <>
                    <dt>{row.path !== null ? "場所" : "置く場所"}</dt>
                    <dd className="mono assets-location" title={rowLocation}>
                      {rowLocation}
                    </dd>
                  </>
                )}
                <dt>使っている</dt>
                <dd>
                  {usesByScene(row).length === 0
                    ? "本文で使われていません"
                    : usesByScene(row).map((s, i) => (
                        <span key={s.scene}>
                          {i > 0 && "・"}
                          <button
                            type="button"
                            className="btn-link-inline"
                            onClick={() => onOpenLocation(s.file, s.offset)}
                          >
                            {s.scene} {titles.get(s.scene) ?? ""}
                          </button>
                          （{s.count}回）
                        </span>
                      ))}
                </dd>
              </dl>
              {row.path !== null &&
                (row.kind === "background" || row.kind === "expression") && (
                  <img
                    className="assets-thumb"
                    src={assetUrl(row.path)}
                    alt={displayName(row)}
                  />
                )}
              {row.path !== null &&
                (row.kind === "bgm" || row.kind === "se") && (
                  // biome-ignore lint/a11y/useMediaCaption: 素材の音を確認するだけで、字幕にする言葉が無い
                  <audio
                    className="assets-audio"
                    controls
                    src={assetUrl(row.path)}
                  />
                )}
              <div className="assets-actions">
                {row.addable && (
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busy}
                    onClick={() =>
                      write(
                        () => addCatalogEntries([assetKey(row)]),
                        `${displayName(row)} をカタログに足しました（仮素材）`,
                      )
                    }
                  >
                    カタログに足す
                  </button>
                )}
                {row.state !== "unregistered" && (
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busy}
                    onClick={() => assign(row)}
                  >
                    ファイルを割り当てる
                  </button>
                )}
                {firstUse !== null && (
                  <button
                    type="button"
                    className="btn btn-link btn-sm"
                    onClick={() =>
                      onOpenLocation(firstUse.file, firstUse.offset)
                    }
                  >
                    本文で見る
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-sm"
                  title={
                    row.path !== null
                      ? "このファイルを Finder（Windows はエクスプローラー）で選んだ状態で開く"
                      : "このファイルを置く場所（無ければ、いちばん近いフォルダ）を開く"
                  }
                  onClick={() => reveal(row.file)}
                >
                  {row.path !== null ? "場所を開く" : "置く場所を開く"}
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  title="このファイル（無ければ、置く場所のフォルダ）のパスをコピーする"
                  disabled={rowLocation === null}
                  onClick={() => copyPath(rowLocation)}
                >
                  パスをコピー
                </button>
              </div>
              {canDropAssign(row) && (
                <p className="assets-drop-hint">
                  画像・音声ファイルをこの欄や一覧の行へドロップして割り当てできます
                </p>
              )}
              {row.state === "unregistered" && !row.addable && (
                <p className="empty">
                  キャラクターが設定DBに無いので、カタログに足せません。先に設定DBにキャラクターを登録してください。
                </p>
              )}
            </>
          )}
        </section>
        <section className="section" aria-label="立ち絵・キャラ×差分">
          <h3 className="h-label">立ち絵・キャラ×差分</h3>
          {matrix === null || matrix.columns.length === 0 ? (
            <p className="empty">立ち絵の差分がありません。</p>
          ) : (
            <>
              <p className="t-caption t-3 assets-side-note">
                数字は本文で使っている回数
              </p>
              <div className="assets-matrix-scroll">
                <table className="mx">
                  <thead>
                    <tr>
                      <th />
                      {matrix.columns.map((c) => (
                        <th key={c} scope="col">
                          {c}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {matrix.rows.map((m) => (
                      <tr key={m.id}>
                        <th scope="row">
                          {m.name}
                          {!m.registered && (
                            <span className="assets-matrix-unknown">
                              （未登録）
                            </span>
                          )}
                        </th>
                        {m.cells.map((cell, i) => {
                          const column = matrix.columns[i] ?? "";
                          if (cell === null) {
                            return (
                              <td key={column} className="none">
                                —
                              </td>
                            );
                          }
                          const id = rowId(cell.row);
                          return (
                            <td key={column} className="mx-cell">
                              <button
                                type="button"
                                data-asset-drop-key={id}
                                className={`mx-button ${MX_CLASS[cell.row.state]}${id === selected ? " is-selected" : ""}${id === dropHoverId ? " is-drop-target" : ""}${cell.row.path !== null ? " has-thumb" : ""}`}
                                title={`${displayName(cell.row)}：${STATE_LABEL[cell.row.state]}、${cell.uses}回（画像ドロップで割当可）`}
                                onClick={() => setSelected(id)}
                              >
                                {cell.row.path !== null ? (
                                  <img
                                    className="mx-thumb"
                                    src={assetUrl(cell.row.path)}
                                    alt={displayName(cell.row)}
                                    loading="lazy"
                                  />
                                ) : (
                                  cell.row.state === "unregistered" && (
                                    <Icon
                                      name="warning"
                                      size={10}
                                      stroke={2.4}
                                    />
                                  )
                                )}
                                <span className="mx-uses">{cell.uses}</span>
                              </button>
                            </td>
                          );
                        })}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              <div className="assets-legend t-caption t-3">
                <span>
                  <span className="mx-swatch has" aria-hidden="true" />
                  あり
                </span>
                <span>
                  <span className="mx-swatch ph" aria-hidden="true" />
                  仮素材
                </span>
                <span>
                  <span className="mx-swatch unreg" aria-hidden="true" />
                  未登録
                </span>
                <span>— 差分なし</span>
              </div>
            </>
          )}
        </section>
        <section className="section" aria-label="発注リスト">
          <h3 className="h-label">発注リスト</h3>
          <p className="t-small t-2 assets-orders-lead">
            仮素材 {counts.placeholders}件と未登録 {counts.unregistered}
            件を、1行1件で書き出す。
          </p>
          <dl className="kv">
            <dt>書き出し先</dt>
            <dd className="mono">export/orders.csv</dd>
            <dt>列</dt>
            <dd>{ORDER_COLUMNS.join("・")}</dd>
          </dl>
        </section>
      </aside>
    </div>
  );
}
