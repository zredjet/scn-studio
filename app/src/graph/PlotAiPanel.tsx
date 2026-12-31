// プロット表示の AI の欄（右パネル。T4-37・T4-38、D092）：列（ルート）を選び、次を依頼する。
//
// - あらすじ：下書きと書き直し（`draft_plot`）、カードからあらすじへ（`plot_sync`）。空いていればコアが書き、あれば
//   「今／案」を見せる。採用（人の操作）でコアが書く（`adopt_plot_draft`。出自は ai）。
// - カード：あらすじをカードに分割する（ルートの骨格。書かずに候補として、列に点線のカードで重ね、選んで書く章を決めて足す。
//   `status: ai-draft`。採用しなかった候補へのジャンプはコアが除く）。選んだカードの差し替えか前後に入るカード案
//   （`plot_alternatives`。T4-38）：前後なら StubDialog で書く行を見せてから `status: ai-draft` のスタブとして足し、
//   差し替えなら要約の「今／案」を見せて採用で書く（`edit_scene_card`）。
// - 点検（`plot_review`。T4-38）：指摘を並べ、シーンを選ぶとカードへ移る。
// - ネタ出し（`idea_brainstorm` にルートを添える。T4-38）：選んだ候補を採用のメモにし、未配置に出す。
//
// クラウドの接続先では、送信内容を見せてから送る（`QuickRun`）。結果は依頼した列にだけ見せる。

import { useState } from "react";
import {
  type FindingFixAi,
  FindingFixDrawer,
} from "../ai/FindingFixDrawer.tsx";
import { optionsForAiFinding } from "../ai/findingFix.ts";
import {
  ideaRequestRoute,
  plotCandidatesArg,
  plotRequestArg,
  plotRequestAt,
  type RunResult,
  SEVERITY_LABEL,
  type TaskRunner,
} from "../ai/model.ts";
import { QuickRun } from "../ai/QuickRun.tsx";
import { RefineBar } from "../ai/RefineBar.tsx";
import {
  plotCandidatesRefineOptions,
  plotRefineOptions,
} from "../ai/refineFormat.ts";
import {
  IdeaBrainstorm,
  type IdeaBrainstormAi,
} from "../concept/IdeaBrainstorm.tsx";
import type {
  AiFinding,
  PlotAt,
  PlotCandidate,
  PlotDraft,
  SceneSummary,
  SkeletonScene,
} from "../core/types.ts";
import { AiMark } from "../shell/AiMark.tsx";
import {
  type PlotColumn,
  plotAtText,
  plotResultOf,
  skeletonResultOf,
} from "./plot.ts";

/** プロット表示の AI（App から）：タスクごとに、依頼の文字から作る実行と、最後の結果。 */
export interface PlotAiTask {
  /** タスクの名前（出自に記録する。定義が無ければ null）。 */
  readonly id: string | null;
  readonly runner: (request: string) => TaskRunner;
  readonly result: RunResult | undefined;
  /** このタスクを実行している最中か（前の回の結果を見せない）。 */
  readonly running: boolean;
  /** 影響確認など別画面から同じタスクが走っているときの無効理由（T5-05）。 */
  readonly blockedReason?: string | null;
}

export interface PlotAi {
  readonly draft: PlotAiTask;
  readonly sync: PlotAiTask;
  readonly skeleton: PlotAiTask;
  /** カード案（T4-38）。 */
  readonly alternatives: PlotAiTask;
  /** プロットの点検（T4-38）と、最後の回の指摘（閉じた回は空）。 */
  readonly review: PlotAiTask & { readonly findings: readonly AiFinding[] };
  /** ルートを添えたネタ出し（T4-38。結果の `request` で依頼した列を見分ける）。 */
  readonly brainstorm: IdeaBrainstormAi;
  /** 結果を閉じる（回の番号）。 */
  readonly onHide: (run: number) => void;
  /** 前に作った作品に、プロットのタスクの定義（ひな形）を足す。足すものが無ければ null。 */
  readonly onAddTasks: (() => Promise<string | null>) | null;
}

/** あらすじ・カード案の結果のうち、その列（ルート）に依頼したもの（実行中は見せない）。 */
export function plotResultFor(
  task: PlotAiTask,
  route: string | null,
): RunResult | undefined {
  return plotResultOf(task.result, task.running, route);
}

/** 骨格の候補のうち、その列（ルート）に依頼して書かずに持ったもの（実行中は見せない）。 */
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
  /** 選んだシーン（カード案の位置。その列のカードのときだけ使う）。 */
  readonly selected: SceneSummary | null;
  /** シーンを引く（差し替えの案の「今」）。 */
  readonly sceneOf: (id: string) => SceneSummary | undefined;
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
  /** カード案を、その位置にスタブとして足す欄を開く（前後の案）。 */
  readonly onAddCandidate: (
    candidate: PlotCandidate,
    at: PlotAt,
    route: string | null,
  ) => void;
  /** 差し替えの案の要約を採用する（見せた今の要約とルートが変わっていれば書かない）。できなければ誤りの文。 */
  readonly onAdoptSummary: (
    scene: string,
    summary: string,
    shown: string | null,
    expectedRoute: string | null,
  ) => Promise<string | null>;
  /** 指摘のシーンを選ぶ（カードへ移る）。 */
  readonly onSelectScene: (id: string) => void;
  /** ルート選択を外側の対象バーで制御する場合（AiScreen ワークベンチ用。T5-04）。 */
  readonly controlledColumn?: boolean;
  /** Wave 1：プロット点検の指摘カードからの 1 クリック修正ドロワー（T6-06）。 */
  readonly findingFix?: FindingFixAi;
}

export function PlotAiPanel({
  ai,
  columns,
  column: initial,
  selected,
  sceneOf,
  adopted,
  chapters,
  chapterFor,
  dirtyChapters,
  onAdoptPlot,
  onAdoptSkeleton,
  onAddCandidate,
  onAdoptSummary,
  onSelectScene,
  controlledColumn = false,
  findingFix,
}: Props) {
  const [picked, setPicked] = useState<string | null>(null);
  const key = controlledColumn
    ? (initial ?? columns[0]?.key ?? "")
    : (picked ?? initial ?? columns[0]?.key ?? "");
  const column = columns.find((c) => c.key === key) ?? columns[0];
  const [direction, setDirection] = useState("");
  const [mode, setMode] = useState<PlotAt["kind"]>("after");
  const [count, setCount] = useState(3);
  if (column === undefined) return null;
  const request = plotRequestArg(column.route, direction);
  const draftResult = plotResultFor(ai.draft, column.route);
  const syncResult = plotResultFor(ai.sync, column.route);
  const skeletonResult = skeletonResultFor(ai.skeleton, column.route);
  const candidatesResult = plotResultFor(ai.alternatives, column.route);
  // 選んだカードがこの列のものなら、カード案の位置にする。
  const card =
    selected !== null && (selected.meta.route ?? "") === column.key
      ? selected
      : null;
  const at: PlotAt | null =
    card === null ? null : { kind: mode, scene: card.id };
  const candidatesRequest =
    at === null ? null : plotCandidatesArg(column.route, at, count, direction);
  const brainstormResult = ai.brainstorm.result;
  const brainstorm: IdeaBrainstormAi = {
    ...ai.brainstorm,
    result:
      brainstormResult !== null &&
      ideaRequestRoute(brainstormResult.request) === column.route
        ? brainstormResult
        : null,
  };
  return (
    <section className="section plot-ai" aria-label="プロットのAI">
      <h3 className="h-label">
        <AiMark />
        プロットのAI
      </h3>
      {!controlledColumn && (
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
      )}
      <label className="field">
        <span className="lbl">
          方向性
          <span className="hint">
            あらすじの下書きとカード案で使う（省いてよい）
          </span>
        </span>
        <textarea
          className="input"
          rows={2}
          value={direction}
          onChange={(event) => setDirection(event.target.value)}
        />
      </label>
      {ai.onAddTasks !== null && <AddTasks onAdd={ai.onAddTasks} />}
      <div className="plot-ai-group">
        <h4 className="plot-ai-sub">あらすじ</h4>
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
            refineRunner={ai.draft.runner(
              draftResult.kind === "ok" && draftResult.request != null
                ? draftResult.request
                : request,
            )}
            baseRequestKey={
              draftResult.kind === "ok" && draftResult.request != null
                ? draftResult.request
                : request
            }
            onHide={ai.onHide}
            onAdopt={onAdoptPlot}
          />
        )}
        <QuickRun
          key={`sync:${column.key}`}
          runner={ai.sync.runner(plotRequestArg(column.route, ""))}
          scene={null}
          label="カードからあらすじへ"
          disabledReason={ai.sync.blockedReason ?? null}
        />
        {syncResult !== undefined && (
          <PlotDraftResult
            key={syncResult.run}
            task={ai.sync.id ?? "plot_sync"}
            result={syncResult}
            refineRunner={ai.sync.runner(
              syncResult.kind === "ok" && syncResult.request != null
                ? syncResult.request
                : plotRequestArg(column.route, ""),
            )}
            baseRequestKey={
              syncResult.kind === "ok" && syncResult.request != null
                ? syncResult.request
                : plotRequestArg(column.route, "")
            }
            disabledReason={ai.sync.blockedReason ?? null}
            onHide={ai.onHide}
            onAdopt={onAdoptPlot}
          />
        )}
      </div>
      <div className="plot-ai-group">
        <h4 className="plot-ai-sub">カード</h4>
        <QuickRun
          key={`skeleton:${column.key}`}
          runner={ai.skeleton.runner(column.route ?? "")}
          scene={null}
          label="あらすじをカードに分割する"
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
            controlledColumn={controlledColumn}
            onHide={ai.onHide}
            onAdopt={onAdoptSkeleton}
          />
        )}
        {card === null ? (
          <p className="hint">
            この列のカードを選ぶと、そのカードの差し替えか、前後に入るカード案を依頼できます。
          </p>
        ) : (
          <span className="plot-ai-row">
            <select
              className="select"
              aria-label="案を出す位置"
              value={mode}
              onChange={(event) =>
                setMode(event.target.value as PlotAt["kind"])
              }
            >
              <option value="after">{card.id} の後ろに入るカード</option>
              <option value="before">{card.id} の前に入るカード</option>
              <option value="replace">{card.id} の差し替え（要約の案）</option>
            </select>
            <select
              className="select plot-ai-count"
              aria-label="案の数"
              value={count}
              onChange={(event) => setCount(Number(event.target.value))}
            >
              {[1, 2, 3, 4, 5].map((n) => (
                <option key={n} value={n}>
                  {n}案
                </option>
              ))}
            </select>
          </span>
        )}
        {candidatesRequest !== null && (
          <QuickRun
            key={`alternatives:${candidatesRequest}`}
            runner={ai.alternatives.runner(candidatesRequest)}
            scene={null}
            label="カード案を出す"
          />
        )}
        {candidatesResult !== undefined && (
          <CandidatesResult
            key={candidatesResult.run}
            result={candidatesResult}
            route={column.route}
            sceneOf={sceneOf}
            refineRunner={ai.alternatives.runner(
              candidatesResult.kind === "ok" && candidatesResult.request != null
                ? candidatesResult.request
                : (candidatesRequest ?? ""),
            )}
            baseRequestKey={
              candidatesResult.kind === "ok" && candidatesResult.request != null
                ? candidatesResult.request
                : (candidatesRequest ?? "")
            }
            onHide={ai.onHide}
            onAdd={onAddCandidate}
            onAdoptSummary={onAdoptSummary}
          />
        )}
      </div>
      <div className="plot-ai-group">
        <h4 className="plot-ai-sub">点検</h4>
        <QuickRun
          key="review"
          runner={ai.review.runner("")}
          scene={null}
          label="プロットを点検"
        />
        <ReviewResult
          task={ai.review}
          route={column.route}
          sceneOf={sceneOf}
          findingFix={findingFix}
          onHide={ai.onHide}
          onSelect={onSelectScene}
        />
      </div>
      <div className="plot-ai-group">
        <IdeaBrainstorm key={column.key} ai={brainstorm} route={column.route} />
      </div>
    </section>
  );
}

/** あらすじの下書き・作り直しの結果：書いた、または今／案と採用・却下＋軽量リファイン。 */
function PlotDraftResult({
  task,
  result,
  refineRunner,
  baseRequestKey,
  disabledReason = null,
  onHide,
  onAdopt,
}: {
  readonly task: string;
  readonly result: RunResult | undefined;
  readonly refineRunner: TaskRunner;
  readonly baseRequestKey: string;
  readonly disabledReason?: string | null;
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
  // フロントマターを含まない純粋本文 `result.plotBody` をリファインのベースに使う（PlotDraft::Written でも安全。D103）。
  const cleanBody =
    result.plotBody ?? (draft.kind === "proposed" ? draft.proposed : "");
  const refineOptions = plotRefineOptions(cleanBody);
  if (draft.kind === "written") {
    return (
      <div className="plot-ai-result">
        <p className="hint">空いていたので、{draft.file} に書きました。</p>
        {refineOptions.length > 0 && (
          <RefineBar
            runner={refineRunner}
            scene={null}
            baseRequestKey={baseRequestKey}
            options={refineOptions}
            refineError={result.refineError ?? null}
            disabledReason={disabledReason}
            placeholder="一言足してあらすじを作り直す（確認案として表示されます）"
          />
        )}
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
      {refineOptions.length > 0 && (
        <RefineBar
          runner={refineRunner}
          scene={null}
          baseRequestKey={baseRequestKey}
          options={refineOptions}
          refineError={result.refineError ?? null}
          disabledReason={disabledReason}
          placeholder="一言足してあらすじを作り直す（例：中盤の葛藤を強める）"
        />
      )}
    </div>
  );
}

/** あらすじからカードに割った候補：選んで、書く章を決めて足す。 */
function SkeletonResult({
  task,
  result,
  route,
  adopted,
  defaultChapter,
  chapters,
  dirtyChapters,
  controlledColumn = false,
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
  readonly controlledColumn?: boolean;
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
    return <p className="hint">足すカードを読めませんでした</p>;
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
        {controlledColumn
          ? "追加する候補と書き込む章を選びます。"
          : "候補は列に点線のカードで出ています。足すものを選びます。"}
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
        この作品には、プロットのタスクの定義（ai/draft_plot.yaml・plot_sync.yaml・plot_alternatives.yaml・plot_review.yaml）の一部がありません。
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

/** カード案の結果：前後の案は「ここに足す」（書く行を見せる欄を開く）、差し替えの案は要約の今／案と採用＋軽量リファイン。 */
function CandidatesResult({
  result,
  route,
  sceneOf,
  refineRunner,
  baseRequestKey,
  onHide,
  onAdd,
  onAdoptSummary,
}: {
  readonly result: RunResult;
  readonly route: string | null;
  readonly sceneOf: Props["sceneOf"];
  readonly refineRunner: TaskRunner;
  readonly baseRequestKey: string;
  readonly onHide: (run: number) => void;
  readonly onAdd: Props["onAddCandidate"];
  readonly onAdoptSummary: Props["onAdoptSummary"];
}) {
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<ReadonlySet<number>>(new Set());
  const at = result.kind === "ok" ? plotRequestAt(result.request) : null;
  const scene = at === null ? undefined : sceneOf(at.scene);
  const current = scene?.meta.summary ?? null;
  // 結果が初めて表示された時点の要約を固定し、生成後に本文が変わっていたら採用時に検知する。
  const [shownSummary] = useState<string | null>(() => current);
  if (result.kind === "failed") {
    return (
      <p className="notice notice-danger" role="alert">
        {result.message}
      </p>
    );
  }
  if (result.kind !== "ok") return null;
  const candidates = result.plotCandidates ?? [];
  const close = (
    <button
      type="button"
      className="btn btn-sm"
      onClick={() => onHide(result.run)}
    >
      結果を閉じる
    </button>
  );
  if (at === null || candidates.length === 0) {
    return (
      <div className="plot-ai-result">
        <p className="hint">
          カード案を読めませんでした
          {result.unread.length > 0
            ? `（${result.unread[0]?.slice(0, 80)}）`
            : ""}
        </p>
        {close}
      </div>
    );
  }
  const routeChanged =
    scene !== undefined && (scene.meta.route ?? null) !== route;
  return (
    <div className="plot-ai-result">
      <span className="lbl">{plotAtText(at)}の案</span>
      {routeChanged && (
        <p className="notice notice-warn">
          {at.scene}{" "}
          は別のルートへ移動したため、この案はそのまま採用できません。もう一度案を出してください。
        </p>
      )}
      {at.kind === "replace" && (
        <>
          <span className="lbl">今</span>
          <p className="code-box plot-ai-text">
            {scene === undefined
              ? `（${at.scene} がありません）`
              : (current ?? "（要約なし）")}
          </p>
        </>
      )}
      <ul className="plot-ai-candidates">
        {candidates.map((c, i) => (
          <li
            // 案は回ごとに作り直すので、順番で見分ける。
            // biome-ignore lint/suspicious/noArrayIndexKey: 案の並びは変わらない
            key={i}
            className="plot-ai-candidate"
          >
            <strong>{c.title}</strong>
            <span className="card-proposal">{c.summary}</span>
            {c.reason !== "" && <span className="hint">{c.reason}</span>}
            {at.kind === "replace" ? (
              <button
                type="button"
                className="btn btn-sm btn-primary"
                disabled={
                  busy || scene === undefined || routeChanged || done.has(i)
                }
                onClick={() => {
                  setBusy(true);
                  setProblem(null);
                  void onAdoptSummary(
                    at.scene,
                    c.summary,
                    shownSummary,
                    route,
                  ).then((e) => {
                    setBusy(false);
                    setProblem(e);
                    if (e === null) setDone((d) => new Set(d).add(i));
                  });
                }}
              >
                {done.has(i) ? "採用しました" : "この要約にする"}
              </button>
            ) : (
              <button
                type="button"
                className="btn btn-sm"
                disabled={scene === undefined || routeChanged}
                onClick={() => onAdd(c, at, route)}
              >
                ここに足す…
              </button>
            )}
          </li>
        ))}
      </ul>
      {problem !== null && (
        <p className="notice notice-danger" role="alert">
          {problem}
        </p>
      )}
      {baseRequestKey !== "" && (
        <RefineBar
          runner={refineRunner}
          scene={null}
          baseRequestKey={baseRequestKey}
          options={plotCandidatesRefineOptions(candidates)}
          refineError={result.refineError ?? null}
          placeholder="一言足してカード案を作り直す（例：もう少し意外性のある展開に）"
        />
      )}
      {close}
    </div>
  );
}

/** プロットの点検の結果：指摘と、シーンを選ぶとカードへ移る＋1クリック修正ドロワー。 */
function ReviewResult({
  task,
  route,
  sceneOf,
  findingFix,
  onHide,
  onSelect,
}: {
  readonly task: PlotAi["review"];
  readonly route: string | null;
  readonly sceneOf: Props["sceneOf"];
  readonly findingFix?: FindingFixAi;
  readonly onHide: (run: number) => void;
  readonly onSelect: (id: string) => void;
}) {
  const result = task.running ? undefined : task.result;
  if (result === undefined) return null;
  if (result.kind === "failed") {
    return (
      <p className="notice notice-danger" role="alert">
        {result.message}
      </p>
    );
  }
  if (result.kind !== "ok") return null;
  return (
    <div className="plot-ai-result">
      {task.findings.length === 0 ? (
        <p className="hint">指摘はありません（閉じた指摘は出しません）。</p>
      ) : (
        <ul className="plot-ai-findings">
          {task.findings.map((f, i) => {
            const fixPlan =
              findingFix !== undefined
                ? optionsForAiFinding({
                    task: task.id ?? "plot_review",
                    finding: f,
                    sceneSummary:
                      f.scene !== null ? (sceneOf(f.scene) ?? null) : null,
                    route,
                  })
                : null;
            return (
              // biome-ignore lint/suspicious/noArrayIndexKey: 指摘の並びは回ごとに決まる
              <li key={`${result.run}:${i}`}>
                <span className={`ai-severity ${f.severity}`}>
                  {SEVERITY_LABEL[f.severity]}
                </span>
                {f.scene !== null && !f.unresolved ? (
                  <button
                    type="button"
                    className="btn-link mono plot-ai-finding-scene"
                    title="カードへ移る"
                    onClick={() => {
                      if (f.scene !== null) onSelect(f.scene);
                    }}
                  >
                    {f.scene}
                  </button>
                ) : (
                  f.scene !== null && (
                    <span className="mono context-faint plot-ai-finding-scene">
                      {f.scene}
                    </span>
                  )
                )}
                <span>{f.message}</span>
                {findingFix !== undefined && fixPlan !== null && (
                  <FindingFixDrawer
                    findingKey={`plot-review:${result.run}:${i}`}
                    originKind="finding_fix"
                    options={fixPlan.options}
                    blockedReason={fixPlan.blockedReason}
                    fixAi={findingFix}
                  />
                )}
              </li>
            );
          })}
        </ul>
      )}
      <button
        type="button"
        className="btn btn-sm"
        onClick={() => onHide(result.run)}
      >
        結果を閉じる
      </button>
    </div>
  );
}
