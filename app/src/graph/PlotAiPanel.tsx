// プロット表示の AI の欄（右の欄。T4-37、D092）：列（ルート）を選び、あらすじの下書きと書き直し（`draft_plot`）、
// 箱からあらすじへ（`plot_sync`）、あらすじから箱に割る（ルートの骨格。書かずに候補として見せる）を頼む。
//
// - クラウドの接続先では、送る中身を見せてから送る（`QuickRun`）。
// - あらすじの下書きは、空いていればコアが書き、あれば「今／案」を見せる。採用（人の操作）でコアが書く
//   （`adopt_plot_draft`。出自は ai）。箱からあらすじへは、いつも案。
// - 骨格の候補は、プロット表示の列に点線のカードで重ね、ここで選んで、書く章を決めて足す（`status: ai-draft`。
//   採用しなかった候補へのジャンプはコアが除く）。

import { useState } from "react";
import {
  plotRequestArg,
  type RunResult,
  type TaskRunner,
} from "../ai/model.ts";
import { QuickRun } from "../ai/QuickRun.tsx";
import type { PlotDraft, SkeletonScene } from "../core/types.ts";
import { AiMark } from "../shell/AiMark.tsx";
import { type PlotColumn, plotResultOf, skeletonResultOf } from "./plot.ts";

/** プロット表示の AI（App から）：タスクごとに、頼みの文字から作る実行と、最後の結果。 */
export interface PlotAiTask {
  /** タスクの名前（出自に記録する。定義が無ければ null）。 */
  readonly id: string | null;
  readonly runner: (request: string) => TaskRunner;
  readonly result: RunResult | undefined;
  /** このタスクを実行している最中か（前の回の結果を見せない）。 */
  readonly running: boolean;
}

export interface PlotAi {
  readonly draft: PlotAiTask;
  readonly sync: PlotAiTask;
  readonly skeleton: PlotAiTask;
  /** 結果を閉じる（回の番号）。 */
  readonly onHide: (run: number) => void;
  /** 前に作った作品に、あらすじのタスクの定義（ひな形）を足す。足すものが無ければ null。 */
  readonly onAddTasks: (() => Promise<string | null>) | null;
}

/** あらすじの結果のうち、その列（ルート）に頼んだもの（実行中は見せない）。 */
export function plotResultFor(
  task: PlotAiTask,
  route: string | null,
): RunResult | undefined {
  return plotResultOf(task.result, task.running, route);
}

/** 骨格の候補のうち、その列（ルート）に頼んで書かずに持ったもの（実行中は見せない）。 */
export function skeletonResultFor(
  task: PlotAiTask,
  route: string | null,
): RunResult | undefined {
  return skeletonResultOf(task.result, task.running, route);
}

interface Props {
  readonly ai: PlotAi;
  readonly columns: readonly PlotColumn[];
  /** 初めに選ぶ列（選んだカードの列）。 */
  readonly column: string | null;
  /** 足した骨格の候補（今の回の。残りを後で足せる）。 */
  readonly adopted: ReadonlySet<string>;
  /** 書く章の候補（骨格の候補を足す先）と、保存していない変更のある章。 */
  readonly chapters: readonly string[];
  /** 列のカードがある最後の章（骨格の候補を足す章の初めの値）。 */
  readonly chapterFor: (column: string) => string | null;
  readonly dirtyChapters: ReadonlySet<string>;
  /** あらすじの案を採用する。できなければ誤りの文。 */
  readonly onAdoptPlot: (
    draft: Extract<PlotDraft, { kind: "proposed" }>,
    task: string,
    model: string,
  ) => Promise<string | null>;
  /** 骨格の候補を足す。できなければ誤りの文。 */
  readonly onAdoptSkeleton: (
    scenes: readonly SkeletonScene[],
    route: string | null,
    file: string,
    task: string,
    run: number,
    model: string,
  ) => Promise<string | null>;
}

export function PlotAiPanel({
  ai,
  columns,
  column: initial,
  adopted,
  chapters,
  chapterFor,
  dirtyChapters,
  onAdoptPlot,
  onAdoptSkeleton,
}: Props) {
  const [picked, setPicked] = useState<string | null>(null);
  const key = picked ?? initial ?? columns[0]?.key ?? "";
  const column = columns.find((c) => c.key === key) ?? columns[0];
  const [direction, setDirection] = useState("");
  if (column === undefined) return null;
  const request = plotRequestArg(column.route, direction);
  const draftResult = plotResultFor(ai.draft, column.route);
  const syncResult = plotResultFor(ai.sync, column.route);
  const skeletonResult = skeletonResultFor(ai.skeleton, column.route);
  return (
    <section className="section plot-ai" aria-label="プロットのAI">
      <h3 className="h-label">
        <AiMark />
        プロットのAI
      </h3>
      <label className="field">
        <span className="lbl">ルート（列）</span>
        <select
          className="select"
          value={column.key}
          onChange={(event) => setPicked(event.target.value)}
        >
          {columns.map((c) => (
            <option key={c.key} value={c.key}>
              {c.label}
            </option>
          ))}
        </select>
      </label>
      <label className="field">
        <span className="lbl">
          方向性
          <span className="hint">あらすじの下書きで使う（省いてよい）</span>
        </span>
        <textarea
          className="input"
          rows={2}
          value={direction}
          onChange={(event) => setDirection(event.target.value)}
        />
      </label>
      {ai.onAddTasks !== null && <AddTasks onAdd={ai.onAddTasks} />}
      <QuickRun
        key={`draft:${request}`}
        runner={ai.draft.runner(request)}
        scene={null}
        label="あらすじをAIで下書き"
      />
      {draftResult !== undefined && (
        <PlotDraftResult
          key={draftResult.run}
          task={ai.draft.id ?? "draft_plot"}
          result={draftResult}
          onHide={ai.onHide}
          onAdopt={onAdoptPlot}
        />
      )}
      <QuickRun
        key={`sync:${column.key}`}
        runner={ai.sync.runner(plotRequestArg(column.route, ""))}
        scene={null}
        label="箱からあらすじへ"
      />
      {syncResult !== undefined && (
        <PlotDraftResult
          key={syncResult.run}
          task={ai.sync.id ?? "plot_sync"}
          result={syncResult}
          onHide={ai.onHide}
          onAdopt={onAdoptPlot}
        />
      )}
      <QuickRun
        key={`skeleton:${column.key}`}
        runner={ai.skeleton.runner(column.route ?? "")}
        scene={null}
        label="あらすじから箱に割る"
        disabledReason={
          column.route === null
            ? "ルートの無い列では、ルートの骨格を作れません（ルートの名前が要ります）"
            : null
        }
      />
      {skeletonResult !== undefined && (
        <SkeletonResult
          key={skeletonResult.run}
          task={ai.skeleton.id ?? "route_skeleton"}
          result={skeletonResult}
          route={column.route}
          adopted={adopted}
          defaultChapter={chapterFor(column.key)}
          chapters={chapters}
          dirtyChapters={dirtyChapters}
          onHide={ai.onHide}
          onAdopt={onAdoptSkeleton}
        />
      )}
    </section>
  );
}

/** あらすじの下書き・作り直しの結果：書いた、または今／案と採用・却下。 */
function PlotDraftResult({
  task,
  result,
  onHide,
  onAdopt,
}: {
  readonly task: string;
  readonly result: RunResult | undefined;
  readonly onHide: (run: number) => void;
  readonly onAdopt: Props["onAdoptPlot"];
}) {
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  if (result === undefined) return null;
  if (result.kind === "failed") {
    return (
      <p className="notice notice-danger" role="alert">
        {result.message}
      </p>
    );
  }
  if (result.kind !== "ok") return null;
  const draft = result.plotDraft ?? null;
  if (draft === null) {
    return (
      <p className="hint">
        {result.notes[0] ??
          `あらすじを読めませんでした${
            result.unread.length > 0
              ? `（${result.unread[0]?.slice(0, 80)}）`
              : ""
          }`}
      </p>
    );
  }
  const close = (
    <button
      type="button"
      className="btn btn-sm"
      onClick={() => onHide(result.run)}
    >
      結果を閉じる
    </button>
  );
  if (draft.kind === "written") {
    return (
      <div className="plot-ai-result">
        <p className="hint">空いていたので、{draft.file} に書きました。</p>
        {close}
      </div>
    );
  }
  return (
    <div className="plot-ai-result">
      <span className="lbl">今</span>
      <pre className="code-box plot-ai-text">
        {draft.current === "" ? "（あらすじはまだありません）" : draft.current}
      </pre>
      <span className="lbl">案</span>
      <pre className="code-box plot-ai-text card-proposal">
        {draft.proposed}
      </pre>
      {problem !== null && (
        <p className="notice notice-danger" role="alert">
          {problem}
        </p>
      )}
      <span className="plot-ai-actions">
        <button
          type="button"
          className="btn btn-sm btn-primary"
          disabled={busy}
          onClick={() => {
            setBusy(true);
            void onAdopt(draft, task, result.model).then((e) => {
              setBusy(false);
              if (e === null) onHide(result.run);
              else setProblem(e);
            });
          }}
        >
          採用
        </button>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => onHide(result.run)}
        >
          却下
        </button>
      </span>
    </div>
  );
}

/** あらすじから箱に割った候補：選んで、書く章を決めて足す。 */
function SkeletonResult({
  task,
  result,
  route,
  adopted,
  defaultChapter,
  chapters,
  dirtyChapters,
  onHide,
  onAdopt,
}: {
  readonly task: string;
  readonly result: RunResult | undefined;
  readonly route: string | null;
  readonly adopted: ReadonlySet<string>;
  readonly defaultChapter: string | null;
  readonly chapters: readonly string[];
  readonly dirtyChapters: ReadonlySet<string>;
  readonly onHide: (run: number) => void;
  readonly onAdopt: Props["onAdoptSkeleton"];
}) {
  const [unchecked, setUnchecked] = useState<ReadonlySet<string>>(new Set());
  const clean = chapters.filter((c) => !dirtyChapters.has(c));
  const [chapter, setChapter] = useState(
    defaultChapter !== null && clean.includes(defaultChapter)
      ? defaultChapter
      : (clean[clean.length - 1] ?? ""),
  );
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  if (result === undefined) return null;
  if (result.kind === "failed") {
    return (
      <p className="notice notice-danger" role="alert">
        {result.message}
      </p>
    );
  }
  if (result.kind !== "ok") return null;
  if (result.skeleton.length === 0) {
    return <p className="hint">足す箱を読めませんでした</p>;
  }
  // 足した候補は除く（残りを後で、別の章にも足せる）。
  const scenes = result.skeleton.filter((s) => !adopted.has(s.id));
  const chosen = scenes.filter((s) => !unchecked.has(s.id));
  const add = (list: readonly (typeof scenes)[number][]) => {
    if (list.length === 0 || chapter === "") return;
    setBusy(true);
    void onAdopt(list, route, chapter, task, result.run, result.model).then(
      (e) => {
        setBusy(false);
        setProblem(e);
      },
    );
  };
  return (
    <div className="plot-ai-result">
      <span className="hint">
        候補は列に点線のカードで出ています。足すものを選びます。
      </span>
      <ul className="plot-ai-candidates">
        {scenes.map((s) => (
          <li key={s.id}>
            <label className="plot-check">
              <input
                type="checkbox"
                checked={!unchecked.has(s.id)}
                onChange={(event) =>
                  setUnchecked((u) => {
                    const next = new Set(u);
                    if (event.target.checked) next.delete(s.id);
                    else next.add(s.id);
                    return next;
                  })
                }
              />
              <span className="mono">{s.id}</span> {s.title}
            </label>
          </li>
        ))}
      </ul>
      <label className="field">
        <span className="lbl">書く章</span>
        <select
          className="select"
          value={chapter}
          onChange={(event) => setChapter(event.target.value)}
        >
          {chapters.map((c) => (
            <option key={c} value={c} disabled={dirtyChapters.has(c)}>
              {c.replace(/^story\//, "")}
              {dirtyChapters.has(c) ? "（保存していない変更あり）" : ""}
            </option>
          ))}
        </select>
      </label>
      {problem !== null && (
        <p className="notice notice-danger" role="alert">
          {problem}
        </p>
      )}
      <span className="plot-ai-actions">
        <button
          type="button"
          className="btn btn-sm btn-primary"
          disabled={busy || chosen.length === 0 || chapter === ""}
          onClick={() => add(chosen)}
        >
          選んだものを足す（{chosen.length}）
        </button>
        <button
          type="button"
          className="btn btn-sm"
          disabled={busy || chapter === ""}
          onClick={() => add(scenes)}
        >
          全部を足す
        </button>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => onHide(result.run)}
        >
          閉じる
        </button>
      </span>
    </div>
  );
}

/** 前に作った作品に、あらすじのタスクの定義を足す。 */
function AddTasks({ onAdd }: { readonly onAdd: () => Promise<string | null> }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <div className="plot-ai-result">
      <span className="hint">
        この作品には、あらすじのタスクの定義（ai/draft_plot.yaml・plot_sync.yaml）がありません。
      </span>
      <button
        type="button"
        className="btn btn-sm"
        disabled={busy}
        onClick={() => {
          setBusy(true);
          void onAdd().then((e) => {
            setBusy(false);
            setProblem(e);
          });
        }}
      >
        タスクの定義を足す
      </button>
      {problem !== null && (
        <p className="notice notice-danger" role="alert">
          {problem}
        </p>
      )}
    </div>
  );
}
