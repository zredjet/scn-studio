// プロット表示の組み立て（T4-34、D092）：ルートごとの列に、シーンのカードを章のレーンごとに時間の順に並べる。
// React と DOM に依存させない（テストする）。
//
// - 列はルート（メタ情報の `route`）。開始シーンのルートの列を「共通」として先頭に置き、ほかは本文に初めて
//   現れた順（コアの通読 `route::reading_choices` と同じ考え）。`route` の無いシーンは1列にまとめ、開始シーンに
//   `route` が無ければ「共通」、あれば「ルート未設定」と呼ぶ（フロー図と同じ）。
// - 行は章（ファイル）ごとのレーン。レーンの中で、列ごとにファイルの中の順に詰める（R227）。
// - 挿入位置（スタブを書く位置）：セルの先頭は先頭のカードの直前、カードの後ろはそのカードの直後、空のセルは章の
//   末尾。新しいスタブのルートは列の値（R230）。

import { plotRequestRoute, type RunResult } from "../ai/model.ts";
import type {
  FileChange,
  Idea,
  LayoutPoint,
  PlotAt,
  PriorFieldProvenance,
  StubPlace,
  Summary,
  Synopsis,
} from "../core/types.ts";
import { type SceneMark, sceneMark } from "../scenes/list.ts";
import { NO_ROUTE, startSceneOf } from "./model.ts";

/** 列（ルート）。 */
export interface PlotColumn {
  /** 列を指す名前（ルートの値。`route` の無いシーンの列は空の文字列）。 */
  readonly key: string;
  readonly route: string | null;
  readonly label: string;
  /** 開始シーンのルートの列（共通）。 */
  readonly common: boolean;
  /** この列のあらすじ（`plot/*.md`。無ければ null。T4-36）。 */
  readonly synopsis: Synopsis | null;
}

/** カードの出口（行き先ごとに1つ）。 */
export interface PlotExit {
  readonly to: string;
  /** 行き先のシーンがあるか（無ければ E501）。 */
  readonly exists: boolean;
}

/** シーンのカード。 */
export interface PlotCard {
  /** React のキー（重なったシーンIDは `#1` などを付けて分ける）。 */
  readonly key: string;
  readonly id: string;
  readonly title: string;
  readonly summary: string | null;
  readonly file: string;
  readonly route: string | null;
  readonly mark: SceneMark;
  readonly chars: number;
  readonly exits: readonly PlotExit[];
  /** 選択肢の数（ジャンプの無い選択肢も数える）。 */
  readonly choices: number;
  /** 入ってくるシーンの数（自分からを除く）。 */
  readonly entries: number;
  readonly endings: readonly string[];
  readonly start: boolean;
}

/** 挿入位置（スタブを書く位置）。 */
export interface PlotSlot {
  readonly key: string;
  readonly file: string;
  readonly route: string | null;
  readonly place: StubPlace;
}

/**
 * 仮のカード（無いシーンへのジャンプの行き先。E501。T4-35）：最初の出元のセルに1枚。出元の直後に同じIDで
 * スタブを足すと、つなぎ直せる。
 */
export interface PlotGhost {
  readonly id: string;
  /** 出元のシーン（本文の順）。 */
  readonly from: readonly string[];
  readonly slot: PlotSlot;
}

/** レーンと列の交わり。`slots` は `cards` の前後（`slots[i]` が `cards[i]` の前、最後が末尾）。空のセルは章の末尾だけ。 */
export interface PlotCell {
  readonly column: string;
  readonly cards: readonly PlotCard[];
  readonly slots: readonly PlotSlot[];
  readonly ghosts: readonly PlotGhost[];
}

/** 章のレーン。 */
export interface PlotBand {
  readonly file: string;
  readonly title: string;
  readonly cells: readonly PlotCell[];
}

export interface Plot {
  readonly columns: readonly PlotColumn[];
  readonly bands: readonly PlotBand[];
}

export interface PlotOptions {
  /** シーンIDごとのエンディング（構造グラフのシーンの粒度から。無ければ出さない）。 */
  readonly endings?: ReadonlyMap<string, readonly string[]>;
  /** この列（`PlotColumn.key`）だけを出す。 */
  readonly route?: string | null;
  /** あらすじ（シーンの無いルートのあらすじは列を足す。T4-36）。 */
  readonly synopses?: readonly Synopsis[];
}

/** 章のファイルの見せ方（`story/` を除く）。 */
function fileLabel(file: string): string {
  return file.replace(/^story\//, "");
}

/**
 * 列：開始シーンのルートを先頭に、ほかは本文に初めて現れた順。シーンの無いルートのあらすじは、あらすじの順に
 * 後ろへ足す（あらすじから書き始めるため。T4-36）。
 */
function columnsOf(
  summary: Summary,
  synopses: readonly Synopsis[],
): PlotColumn[] {
  const start = startSceneOf(summary);
  const startRoute =
    summary.scenes.find((s) => s.id === start)?.meta.route ?? null;
  const routes: (string | null)[] = [];
  for (const s of summary.scenes) {
    const r = s.meta.route;
    if (!routes.includes(r)) routes.push(r);
  }
  if (start !== null) {
    routes.splice(routes.indexOf(startRoute), 1);
    routes.unshift(startRoute);
  }
  for (const s of synopses) {
    if (!routes.includes(s.route)) routes.push(s.route);
  }
  return routes.map((route) => {
    const common = start !== null && route === startRoute;
    return {
      key: route ?? "",
      route,
      label: route ?? (common || start === null ? "共通" : NO_ROUTE),
      common,
      synopsis: synopses.find((s) => s.route === route) ?? null,
    };
  });
}

export function buildPlot(summary: Summary, options: PlotOptions): Plot {
  const start = startSceneOf(summary);
  const ids = new Set(summary.scenes.map((s) => s.id));
  const columns = columnsOf(summary, options.synopses ?? []).filter(
    (c) =>
      options.route === undefined ||
      options.route === null ||
      c.key === options.route,
  );
  const files = summary.chapters.map((c) => c.file);
  for (const s of summary.scenes)
    if (!files.includes(s.file)) files.push(s.file);

  const seen = new Map<string, number>();
  const cards = summary.scenes.map((s) => {
    const n = seen.get(s.id) ?? 0;
    seen.set(s.id, n + 1);
    const out = summary.edges.filter((e) => e.from === s.id);
    const exits: PlotExit[] = [];
    for (const e of out) {
      if (!exits.some((x) => x.to === e.to)) {
        exits.push({ to: e.to, exists: ids.has(e.to) });
      }
    }
    const from = new Set(
      summary.edges
        .filter((e) => e.to === s.id && e.from !== s.id)
        .map((e) => e.from),
    );
    const card: PlotCard = {
      key: n === 0 ? s.id : `${s.id}#${n}`,
      id: s.id,
      title: s.title,
      summary: s.meta.summary,
      file: s.file,
      route: s.meta.route,
      mark: sceneMark(s),
      chars: s.chars,
      exits,
      choices: s.choices,
      entries: from.size,
      endings: options.endings?.get(s.id) ?? [],
      start: s.id === start,
    };
    return { card, column: s.meta.route ?? "" };
  });

  // 無いシーンへのジャンプ：行き先ごとに、出元（本文の順）。
  const missing = new Map<string, string[]>();
  for (const { card } of cards) {
    for (const e of card.exits) {
      if (e.exists) continue;
      const from = missing.get(e.to) ?? [];
      if (!from.includes(card.id)) from.push(card.id);
      missing.set(e.to, from);
    }
  }

  const bands = files.map((file) => {
    const title =
      summary.chapters.find((c) => c.file === file)?.title ?? fileLabel(file);
    const cells = columns.map((column) => {
      const here = cards
        .filter((c) => c.card.file === file && c.column === column.key)
        .map((c) => c.card);
      const slot = (place: StubPlace, i: number): PlotSlot => ({
        key: `${file}|${column.key}|${i}`,
        file,
        route: column.route,
        place,
      });
      const first = here[0];
      const slots: PlotSlot[] =
        first === undefined
          ? [slot({ kind: "end" }, 0)]
          : [
              slot({ kind: "before", scene: first.id }, 0),
              ...here.map((c, i) =>
                slot({ kind: "after", scene: c.id }, i + 1),
              ),
            ];
      const ghosts: PlotGhost[] = [...missing]
        .filter(([, from]) => here.some((c) => c.id === from[0]))
        .map(([id, from]) => ({
          id,
          from,
          slot: slot({ kind: "after", scene: from[0] ?? "" }, -1),
        }));
      return { column: column.key, cards: here, slots, ghosts };
    });
    return { file, title, cells };
  });
  return { columns, bands };
}

/** 挿入位置の書く位置の文（スタブを足す欄の見出しと、挿入位置の title）。 */
export function slotText(slot: PlotSlot | undefined): string {
  if (slot === undefined) return "";
  switch (slot.place.kind) {
    case "before":
      return `${slot.place.scene} の前`;
    case "after":
      return `${slot.place.scene} の後ろ`;
    default:
      return `${fileLabel(slot.file)} の末尾`;
  }
}

/**
 * カードの題名と要約の値を確認する（コアの `flowedit::meta_value` と同じ規則。前後の半角空白とタブを除き、
 * 全角空白は値の一部）。題名は空と改行を拒否する。要約は空（行を消す）を許し、改行・リスト（`[…]`）・`---` を拒否する。
 * 書けるなら null。
 */
export function cardValueProblem(
  field: "title" | "summary",
  value: string,
): string | null {
  const v = value.replace(/^[ \t]+|[ \t]+$/g, "");
  if (/[\r\n]/.test(v)) return "改行は入れられません";
  if (field === "title") {
    return v.replace(/　/g, "") === "" ? "題名が空です" : null;
  }
  if (v === "") return null;
  if ((v.startsWith("[") && v.endsWith("]")) || v === "---") {
    return "メタ情報のリストか区切りと読み違えるので、書けません";
  }
  return null;
}

/**
 * となりの挿入位置（Alt+↑↓。T4-35）：セルの中では、前（上）なら1つ前のカードの直前、後（下）なら1つ後のカードの直後。
 * セルの端では、前後の章のレーンの同じ列（前なら末尾、後なら先頭）。無ければ null。
 */
export function neighborSlot(
  plot: Plot,
  cardKey: string,
  dir: -1 | 1,
): PlotSlot | null {
  for (const [b, band] of plot.bands.entries()) {
    for (const cell of band.cells) {
      const i = cell.cards.findIndex((c) => c.key === cardKey);
      if (i < 0) continue;
      const inside = dir < 0 ? cell.slots[i - 1] : cell.slots[i + 2];
      if (
        inside !== undefined &&
        (dir < 0 ? i > 0 : i < cell.cards.length - 1)
      ) {
        return inside;
      }
      const next = plot.bands[b + dir]?.cells.find(
        (c) => c.column === cell.column,
      );
      if (next === undefined) return null;
      return (dir < 0 ? next.slots.at(-1) : next.slots[0]) ?? null;
    }
  }
  return null;
}

/** 動かす先の挿入位置で、ルートの行を直すか（列が変われば直す。`route` の無い列へは消す）。 */
export function routeChangeFor(
  card: PlotCard,
  slot: PlotSlot,
): { readonly set: boolean; readonly route: string | null } {
  return card.route === slot.route
    ? { set: false, route: null }
    : { set: true, route: slot.route };
}

/** プロット表示の取り消しの1段（T4-35）：書いたファイルの前と後と、除いたフロー図の位置。 */
export interface UndoEntry {
  /** 何をしたか（取り消しのボタンの title）。 */
  readonly label: string;
  readonly changes: readonly FileChange[];
  readonly layout: { readonly id: string; readonly point: LayoutPoint } | null;
  readonly priorFieldProvenance?: readonly PriorFieldProvenance[];
}

/** 取り消し履歴に追加する（上限を超えたら古いものから捨てる。書き換えていなければ積まない）。 */
export function pushUndo(
  stack: readonly UndoEntry[],
  entry: UndoEntry,
  max = 50,
): readonly UndoEntry[] {
  if (entry.changes.every((c) => c.before === c.after)) return stack;
  const next = [...stack, entry];
  return next.length > max ? next.slice(next.length - max) : next;
}

/** 未配置のメモ（T4-36）：採用で、まだ昇格していないもの（`withHold` なら保留も）。読めないメモは除く。 */
export function unplacedIdeas(
  ideas: readonly Idea[],
  withHold: boolean,
): Idea[] {
  return ideas.filter(
    (i) =>
      i.text !== null &&
      i.promoted_to === null &&
      (i.status === "採用" || (withHold && i.status === "保留")),
  );
}

/**
 * あらすじの AI の結果のうち、その列（ルート）に依頼したもの（T4-37）。実行中は見せない（前の回の結果を新しく依頼した
 * 列に出さない）。依頼したルートの分からない結果（AI実行の画面など）は見せない。
 */
export function plotResultOf(
  result: RunResult | undefined,
  running: boolean,
  route: string | null,
): RunResult | undefined {
  if (running || result === undefined) return undefined;
  if (result.kind !== "ok") return result;
  return typeof result.request === "string" &&
    plotRequestRoute(result.request) === route
    ? result
    : undefined;
}

/** 骨格の候補のうち、その列（ルート）に依頼して書かずに持ったもの（T4-37。ルートの無い列には無い）。 */
export function skeletonResultOf(
  result: RunResult | undefined,
  running: boolean,
  route: string | null,
): RunResult | undefined {
  if (running || result === undefined || route === null) return undefined;
  if (result.kind !== "ok") return result;
  return result.preview === true && result.request === route
    ? result
    : undefined;
}

/** カード案を出す位置の文。 */
export function plotAtText(at: PlotAt): string {
  switch (at.kind) {
    case "replace":
      return `${at.scene} の差し替え`;
    case "before":
      return `${at.scene} の前に入るカード`;
    case "after":
      return `${at.scene} の後ろに入るカード`;
  }
}
