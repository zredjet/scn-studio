// プロット表示の組み立て（T4-34、D092）：ルートごとの列に、シーンのカードを章の帯ごとに時間の順に並べる。
// React と DOM に依存させない（テストする）。
//
// - 列はルート（メタ情報の `route`）。開始シーンのルートの列を「共通」として先頭に置き、ほかは本文に初めて
//   現れた順（コアの通読 `route::reading_choices` と同じ考え）。`route` の無いシーンは1列にまとめ、開始シーンに
//   `route` が無ければ「共通」、あれば「ルート未設定」と呼ぶ（フロー図と同じ）。
// - 行は章（ファイル）ごとの帯。帯の中で、列ごとにファイルの中の順に詰める（R227）。
// - 溝（スタブを書く位置）：セルの先頭は先頭のカードの直前、カードの後ろはそのカードの直後、空のセルは章の
//   末尾。新しいスタブのルートは列の値（R230）。

import type { StubPlace, Summary } from "../core/types.ts";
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

/** 溝（スタブを書く位置）。 */
export interface PlotSlot {
  readonly key: string;
  readonly file: string;
  readonly route: string | null;
  readonly place: StubPlace;
}

/** 帯と列の交わり。`slots` は `cards` の前後（`slots[i]` が `cards[i]` の前、最後が末尾）。空のセルは章の末尾だけ。 */
export interface PlotCell {
  readonly column: string;
  readonly cards: readonly PlotCard[];
  readonly slots: readonly PlotSlot[];
}

/** 章の帯。 */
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
}

/** 章のファイルの見せ方（`story/` を除く）。 */
function fileLabel(file: string): string {
  return file.replace(/^story\//, "");
}

/** 列：開始シーンのルートを先頭に、ほかは本文に初めて現れた順。 */
function columnsOf(summary: Summary): PlotColumn[] {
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
  return routes.map((route) => {
    const common = start !== null && route === startRoute;
    return {
      key: route ?? "",
      route,
      label: route ?? (common ? "共通" : NO_ROUTE),
      common,
    };
  });
}

export function buildPlot(summary: Summary, options: PlotOptions): Plot {
  const start = startSceneOf(summary);
  const ids = new Set(summary.scenes.map((s) => s.id));
  const columns = columnsOf(summary).filter(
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
      return { column: column.key, cards: here, slots };
    });
    return { file, title, cells };
  });
  return { columns, bands };
}

/** 溝の書く位置の文（スタブを足す欄の見出しと、溝の title）。 */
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
 * カードの題名と要約の値を確かめる（コアの `flowedit::meta_value` と同じ規則。前後の半角空白とタブを除き、
 * 全角空白は値の一部）。題名は空と改行を断る。要約は空（行を消す）を許し、改行・リスト（`[…]`）・`---` を断る。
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
