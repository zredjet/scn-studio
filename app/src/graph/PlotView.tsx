// プロット表示（フロー画面の切り替え。T4-34、D092）：ルートごとの列に、シーンのカードを章のレーンごとに時間の順に
// 並べる。組み立ては `plot.ts`。
//
// - カードを押すと選ぶ（フロー図と本文でも同じシーンを選ぶ。App が合わせる）。ダブルクリックで本文を開く。
// - 選んだカードの題名か要約を押すと、その場で直す欄になる。Enter（変換中でない）か欄を離れたときに書き、Esc で
//   やめる（R232）。書くのはコア（`edit_scene_card`。見出しの題名と summary の行だけ）。
// - 挿入位置（「＋ ここにスタブ」）は、その位置とルートでスタブを足す欄を開く（書く前に、書き込む行を見せる）。
// - 動かす（T4-35）：カードをドラッグして挿入位置に落とす・選んだカードで Alt+↑↓・「動かす」の後に挿入位置を選ぶ。どれも
//   置き場所を決めたら、変わる行を見せてから書く（`MoveDialog`）。消す（スタブだけ）も見せてから。⌘Z で取り消す。
// - 無いシーンへのジャンプの行き先は、仮のカード（赤の点線）で見せ、同じIDのスタブを作ってつなぎ直せる。
// - あらすじ（T4-36）：列の見出しの下の欄で開いて書く（欄を離れたときと ⌘S で書く）。未配置の欄のメモは、
//   ドラッグか「置く」の後に挿入位置を選ぶと、その位置と列のルートでスタブに昇格する欄を開く。
// - 保存していない変更のある章のカードは直せず、動かせず、挿入位置も使えない（コアも拒否する）。

import {
  type KeyboardEvent,
  type PointerEvent,
  useEffect,
  useRef,
  useState,
} from "react";
import { isComposingKey } from "../bible/fields.ts";
import { defaultTitle, firstLine } from "../concept/ideas.ts";
import type { Idea, SkeletonScene } from "../core/types.ts";
import { SceneMarkView } from "../scenes/SceneMark.tsx";
import {
  cardValueProblem,
  neighborSlot,
  type Plot,
  type PlotCard,
  type PlotColumn,
  type PlotGhost,
  type PlotSlot,
  slotText,
} from "./plot.ts";

/** 出口の行き先を、いくつまでカードに書くか。 */
const MAX_EXITS = 3;
/** ドラッグを始めるまでに動かす距離（ピクセル。押しただけで動かさない）。 */
const DRAG_START = 6;

/** 前後の半角空白とタブを除く（全角空白は本文の一部なので残す）。 */
function trimHalf(text: string): string {
  return text.replace(/^[ \t]+|[ \t]+$/g, "");
}

export type CardField = "title" | "summary";

interface Props {
  readonly plot: Plot;
  readonly selected: string | null;
  readonly dirtyChapters: ReadonlySet<string>;
  readonly onSelect: (id: string | null) => void;
  readonly onOpen: (id: string) => void;
  readonly onAddAt: (slot: PlotSlot) => void;
  /** カードの題名か要約を書く。できなければ誤りの文を返す（できれば null）。 */
  readonly onEdit: (
    card: PlotCard,
    field: CardField,
    value: string,
  ) => Promise<string | null>;
  /** カードを挿入位置へ動かす（確認の欄を開く。T4-35）。 */
  readonly onMove: (card: PlotCard, slot: PlotSlot) => void;
  /** スタブを消す（確認の欄を開く。T4-35）。 */
  readonly onDelete: (card: PlotCard) => void;
  /** 仮のカードの行き先に、同じIDのスタブを作る（T4-35）。 */
  readonly onGhost: (ghost: PlotGhost) => void;
  /** いちばん新しい操作を取り消す（⌘Z。無ければ null。T4-35）。 */
  readonly onUndo: (() => void) | null;
  /** 列のあらすじを書く（`seen` は打ち始めたときの内容。T4-36）。 */
  readonly onSaveSynopsis: (
    column: PlotColumn,
    body: string,
    seen: string | null,
  ) => Promise<SynopsisSave>;
  /** 未配置のメモ（T4-36）と、保留も表示か。 */
  readonly unplaced: readonly Idea[];
  readonly withHold: boolean;
  readonly onWithHold: (withHold: boolean) => void;
  /** メモを挿入位置へ置く（スタブに昇格する欄を開く。T4-36）。 */
  readonly onPlaceMemo: (idea: Idea, slot: PlotSlot) => void;
  /** あらすじを読み飛ばした通知（同じルートが2つなど）。 */
  readonly notices: readonly string[];
  /** AI の骨格の候補（あらすじをカードに分割する。列に点線のカードで重ねる。T4-37）。 */
  readonly candidates: {
    readonly column: string;
    readonly scenes: readonly SkeletonScene[];
  } | null;
  /** 他画面（影響スキャンのあらすじ指摘など）から該当ルートのあらすじを開いて見せる指示（T4-41）。 */
  readonly focusSynopsis?: {
    readonly file: string | null;
    readonly route: string | null;
    readonly seq: number;
  } | null;
}

/** 動かす・置くもの：カードか、未配置のメモ。 */
type Payload =
  | { readonly kind: "card"; readonly card: PlotCard }
  | { readonly kind: "memo"; readonly idea: Idea };

/** 動かす・置くものの名前（通知とラベル）。 */
function payloadName(payload: Payload): string {
  return payload.kind === "card"
    ? payload.card.id
    : `メモ「${defaultTitle(payload.idea.body) || payload.idea.file}」`;
}

/** ドラッグしているものと、指している挿入位置。 */
interface Drag {
  readonly payload: Payload;
  readonly x: number;
  readonly y: number;
  readonly over: string | null;
}

export function PlotView({
  plot,
  selected,
  dirtyChapters,
  onSelect,
  onOpen,
  onAddAt,
  onEdit,
  onMove,
  onDelete,
  onGhost,
  onUndo,
  onSaveSynopsis,
  unplaced,
  withHold,
  onWithHold,
  onPlaceMemo,
  notices,
  candidates,
  focusSynopsis = null,
}: Props) {
  /** 「動かす」「置く」を押して、置き場所の挿入位置を選んでいるもの。 */
  const [moving, setMoving] = useState<Payload | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  /** ドラッグを落とした直後のクリックを、カードを選ぶ操作にしない。 */
  const dropped = useRef(false);
  const slots = new Map<string, PlotSlot>();
  for (const band of plot.bands) {
    for (const cell of band.cells) {
      for (const slot of cell.slots) slots.set(slot.key, slot);
    }
  }
  const slotsRef = useRef(slots);
  slotsRef.current = slots;
  /** 動かす・置くものを挿入位置へ落とした（カードは動かす欄、メモは昇格の欄を開く）。 */
  const drop = (payload: Payload, slot: PlotSlot) => {
    if (payload.kind === "card") onMove(payload.card, slot);
    else onPlaceMemo(payload.idea, slot);
  };
  const dropRef = useRef(drop);
  dropRef.current = drop;

  /** カードかメモを押した：少し動かしたらドラッグにする（入力欄とボタンからは始めない）。 */
  const startDrag = (payload: Payload, event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    if ((event.target as HTMLElement).closest("input, button") !== null) return;
    const from = { x: event.clientX, y: event.clientY };
    let active = false;
    let over: string | null = null;
    const finish = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", esc, true);
      setDrag(null);
    };
    /** ポインタが取り消された（OS が奪ったなど）：落とさずにやめる。 */
    const cancel = () => {
      active = false;
      finish();
    };
    const move = (e: globalThis.PointerEvent) => {
      if (
        !active &&
        Math.hypot(e.clientX - from.x, e.clientY - from.y) < DRAG_START
      )
        return;
      active = true;
      const hit = document
        .elementFromPoint(e.clientX, e.clientY)
        ?.closest<HTMLElement>("[data-slot]");
      over =
        hit !== null &&
        hit !== undefined &&
        !(hit as HTMLButtonElement).disabled
          ? (hit.dataset.slot ?? null)
          : null;
      setDrag({ payload, x: e.clientX, y: e.clientY, over });
    };
    const up = () => {
      finish();
      if (!active) return;
      dropped.current = true;
      setTimeout(() => {
        dropped.current = false;
      }, 0);
      const slot = over === null ? undefined : slotsRef.current.get(over);
      if (slot !== undefined) dropRef.current(payload, slot);
    };
    const esc = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      active = false;
      finish();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", esc, true);
  };

  const columns = plot.columns.length;
  if (columns === 0) {
    return (
      <div className="plot-view">
        <p className="hint plot-empty">
          シーンがまだありません。「＋ スタブを足す」から書き始めます。
        </p>
      </div>
    );
  }
  const counts = plot.columns.map((c) =>
    plot.bands.reduce(
      (n, b) =>
        n + (b.cells.find((x) => x.column === c.key)?.cards.length ?? 0),
      0,
    ),
  );
  const targeting = moving !== null || drag !== null;
  const classes = ["plot-view"];
  if (targeting) classes.push("is-moving");
  if (drag !== null) classes.push("is-dragging");
  return (
    // レーンの何も無い部分を押すと、選択を外す（フロー図の背景と同じ）。
    // biome-ignore lint/a11y/noStaticElementInteractions: 背景を押したときと、画面の中のキー（Esc・⌘Z）だけ
    <div
      className={classes.join(" ")}
      onClick={() => {
        // ドラッグを落とした直後のクリック（押した場所と離した場所の共通の親に届く）は無視する。
        if (dropped.current) return;
        if (moving !== null) setMoving(null);
        else onSelect(null);
      }}
      onKeyDown={(event) => {
        const target = event.target as HTMLElement;
        if (isComposingKey(event) || target.closest("input, textarea") !== null)
          return;
        if (event.key === "Escape" && moving !== null) {
          event.preventDefault();
          setMoving(null);
        }
        if (
          (event.metaKey || event.ctrlKey) &&
          !event.shiftKey &&
          event.key.toLowerCase() === "z" &&
          onUndo !== null
        ) {
          event.preventDefault();
          onUndo();
        }
      }}
    >
      {moving !== null && (
        <p className="notice plot-moving-notice" role="status">
          {payloadName(moving)} を置く場所の「ここへ動かす」を押します（Esc
          でやめる）。
        </p>
      )}
      {notices.map((n) => (
        <p key={n} className="notice notice-warn plot-notice" role="status">
          {n}
        </p>
      ))}
      <div className="plot-body">
        <Unplaced
          ideas={unplaced}
          withHold={withHold}
          onWithHold={onWithHold}
          moving={moving?.kind === "memo" ? moving.idea.file : null}
          onPointerDown={(idea, event) =>
            startDrag({ kind: "memo", idea }, event)
          }
          onPlace={(idea) => setMoving({ kind: "memo", idea })}
          dropped={dropped}
        />
        <div
          className="plot-grid"
          style={{
            gridTemplateColumns: `repeat(${columns}, minmax(220px, 280px))`,
          }}
        >
          {plot.columns.map((c, i) => (
            <div key={`head:${c.key}`} className="plot-col-head">
              <b>{c.label}</b>
              {c.common && c.label !== "共通" && (
                <span className="tag tag-accent">共通</span>
              )}
              <span className="plot-col-count">{counts[i]}枚</span>
            </div>
          ))}
          {plot.columns.map((c) => {
            const matchedFocus =
              focusSynopsis !== null &&
              ((focusSynopsis.file !== null &&
                c.synopsis?.file === focusSynopsis.file) ||
                (focusSynopsis.file === null &&
                  c.route === focusSynopsis.route) ||
                (focusSynopsis.route !== null &&
                  c.route === focusSynopsis.route))
                ? focusSynopsis.seq
                : null;
            return (
              <SynopsisBox
                key={`synopsis:${c.key}`}
                column={c}
                onSave={onSaveSynopsis}
                focusSeq={matchedFocus}
              />
            );
          })}
          {plot.bands.map((band) => {
            const locked = dirtyChapters.has(band.file);
            return [
              <div key={`band:${band.file}`} className="plot-band-head">
                <b>{band.title}</b>
                <span className="mono">
                  {band.file.replace(/^story\//, "")}
                </span>
                {locked && (
                  <span className="plot-locked">
                    （保存していない変更あり）
                  </span>
                )}
              </div>,
              ...band.cells.map((cell) => (
                <div
                  key={`cell:${band.file}:${cell.column}`}
                  className="plot-cell"
                >
                  {cell.slots.map((slot, i) => {
                    const card = cell.cards[i];
                    return [
                      <Slot
                        key={slot.key}
                        slot={slot}
                        empty={cell.cards.length === 0}
                        locked={locked}
                        target={targeting}
                        over={drag?.over === slot.key}
                        onAdd={(s) => {
                          if (moving === null) {
                            onAddAt(s);
                            return;
                          }
                          const payload = moving;
                          setMoving(null);
                          drop(payload, s);
                        }}
                      />,
                      card !== undefined && (
                        <Card
                          key={card.key}
                          card={card}
                          selected={card.id === selected}
                          locked={locked}
                          dragging={
                            drag?.payload.kind === "card" &&
                            drag.payload.card.key === card.key
                          }
                          onSelect={(id) => {
                            if (!dropped.current) onSelect(id);
                          }}
                          onOpen={onOpen}
                          onEdit={onEdit}
                          onPointerDown={(event) => {
                            if (!locked)
                              startDrag({ kind: "card", card }, event);
                          }}
                          onStartMove={() => setMoving({ kind: "card", card })}
                          onNeighbor={(dir) => {
                            const target = neighborSlot(plot, card.key, dir);
                            if (
                              target !== null &&
                              !dirtyChapters.has(target.file)
                            )
                              onMove(card, target);
                          }}
                          onDelete={() => onDelete(card)}
                        />
                      ),
                    ];
                  })}
                  {cell.ghosts.map((ghost) => (
                    <Ghost
                      key={`ghost:${ghost.id}`}
                      ghost={ghost}
                      locked={locked}
                      onCreate={() => onGhost(ghost)}
                    />
                  ))}
                </div>
              )),
            ];
          })}
          {candidates !== null &&
            candidates.scenes.length > 0 && [
              <div
                key="band:candidates"
                className="plot-band-head plot-candidates-head"
              >
                <b>AIの候補</b>
                <span>未採用。右パネルで選んで、書く章を決めて足します</span>
              </div>,
              ...plot.columns.map((c) => (
                <div key={`candidates:${c.key}`} className="plot-cell">
                  {c.key === candidates.column &&
                    candidates.scenes.map((s) => (
                      <article
                        key={s.id}
                        className="card card-proposal plot-card plot-candidate"
                        aria-label={`AIの候補 ${s.id} ${s.title}`}
                      >
                        <span className="plot-card-head">
                          <span className="tag tag-ai">AI案</span>
                          <span className="plot-card-id">{s.id}</span>
                        </span>
                        <b className="plot-card-title">{s.title}</b>
                        {s.summary !== null && (
                          <p className="plot-card-summary">{s.summary}</p>
                        )}
                      </article>
                    ))}
                </div>
              )),
            ]}
        </div>
      </div>
      {drag !== null && (
        <div
          className="plot-drag-label"
          style={{ left: drag.x + 14, top: drag.y + 14 }}
          aria-hidden="true"
        >
          {payloadName(drag.payload)} を
          {drag.payload.kind === "card" ? "動かす" : "置く"}
        </div>
      )}
    </div>
  );
}

function Slot({
  slot,
  empty,
  locked,
  target,
  over,
  onAdd,
}: {
  readonly slot: PlotSlot;
  readonly empty: boolean;
  readonly locked: boolean;
  /** 動かす先を選んでいる（「ここへ動かす」と見せる）。 */
  readonly target: boolean;
  /** ドラッグで指している。 */
  readonly over: boolean;
  readonly onAdd: (slot: PlotSlot) => void;
}) {
  const classes = ["plot-slot"];
  if (empty) classes.push("is-empty");
  if (target) classes.push("is-target");
  if (over) classes.push("is-over");
  return (
    <button
      type="button"
      className={classes.join(" ")}
      data-slot={slot.key}
      disabled={locked}
      title={
        locked
          ? "この章には保存していない変更があります。保存してから書き換えてください"
          : target
            ? `${slotText(slot)}へ動かす`
            : `${slotText(slot)}にスタブを足す`
      }
      onClick={(event) => {
        event.stopPropagation();
        onAdd(slot);
      }}
    >
      {target ? "ここへ動かす" : "＋ ここにスタブ"}
    </button>
  );
}

/** 仮のカード：無いシーンへのジャンプの行き先（E501。T4-35）。 */
function Ghost({
  ghost,
  locked,
  onCreate,
}: {
  readonly ghost: PlotGhost;
  readonly locked: boolean;
  readonly onCreate: () => void;
}) {
  return (
    <section
      className="card plot-ghost"
      aria-label={`${ghost.id}（無いシーン）`}
    >
      <span className="plot-card-head">
        <span className="plot-card-id">{ghost.id}</span>
        <span className="plot-ghost-tag">無いシーン（E501）</span>
      </span>
      <span className="plot-card-foot">← {ghost.from.join("、")}</span>
      <button
        type="button"
        className="btn btn-sm"
        disabled={locked}
        title={`${slotText(ghost.slot)}に ${ghost.id} のスタブを作り、ジャンプをつなぎ直す`}
        onClick={(event) => {
          event.stopPropagation();
          onCreate();
        }}
      >
        このIDでスタブを作る
      </button>
    </section>
  );
}

function Card({
  card,
  selected,
  locked,
  dragging,
  onSelect,
  onOpen,
  onEdit,
  onPointerDown,
  onStartMove,
  onNeighbor,
  onDelete,
}: {
  readonly card: PlotCard;
  readonly selected: boolean;
  readonly locked: boolean;
  readonly dragging: boolean;
  readonly onSelect: (id: string | null) => void;
  readonly onOpen: (id: string) => void;
  readonly onEdit: Props["onEdit"];
  readonly onPointerDown: (event: PointerEvent<HTMLElement>) => void;
  readonly onStartMove: () => void;
  /** Alt+↑（-1）・Alt+↓（1）で、となりの挿入位置へ動かす。 */
  readonly onNeighbor: (dir: -1 | 1) => void;
  readonly onDelete: () => void;
}) {
  const ref = useRef<HTMLElement>(null);
  const [editing, setEditing] = useState<CardField | null>(null);
  const [draft, setDraft] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  /** 打ったか（Enter の後に欄を離れても、同じ内容を2回書かない）。 */
  const touched = useRef(false);
  const inputRef = useRef<HTMLInputElement>(null);

  // 直す欄を開いたら、フォーカスを入れて内容を選ぶ（打てば置き換わる。矢印で一部だけ直せる）。
  useEffect(() => {
    if (editing === null) return;
    inputRef.current?.focus();
    inputRef.current?.select();
  }, [editing]);

  // ほか（フロー図、本文）で選んだら、見えるところまで動かす。
  useEffect(() => {
    if (selected)
      ref.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [selected]);

  const original = (field: CardField) =>
    field === "title" ? card.title : (card.summary ?? "");
  /** `event.detail` は押した回数（ダブルクリックの2回目では直す欄を開かない。本文を開く）。 */
  const start = (field: CardField, detail = 1) => {
    if (!selected || locked || editing !== null || detail > 1) return;
    touched.current = false;
    setDraft(original(field));
    setProblem(null);
    setEditing(field);
  };
  const cancel = () => {
    touched.current = false;
    setProblem(null);
    setEditing(null);
  };
  const commit = () => {
    if (editing === null) return;
    if (!touched.current || trimHalf(draft) === trimHalf(original(editing))) {
      cancel();
      return;
    }
    const found = cardValueProblem(editing, draft);
    if (found !== null) {
      setProblem(found);
      return;
    }
    touched.current = false;
    const field = editing;
    void onEdit(card, field, trimHalf(draft)).then((e) => {
      if (e === null) {
        setEditing((now) => (now === field ? null : now));
        setProblem(null);
      } else {
        setProblem(e);
      }
    });
  };
  const keys = (event: KeyboardEvent<HTMLInputElement>) => {
    event.stopPropagation();
    if (isComposingKey(event)) return;
    if (event.key === "Enter") {
      event.preventDefault();
      commit();
    }
    if (event.key === "Escape") {
      event.preventDefault();
      cancel();
      ref.current?.focus();
    }
  };
  const input = (field: CardField) => (
    <input
      className={`input plot-edit${field === "title" ? " plot-edit-title" : ""}`}
      aria-label={field === "title" ? "題名" : "要約"}
      ref={inputRef}
      value={draft}
      aria-invalid={problem !== null}
      onChange={(event) => {
        touched.current = true;
        setDraft(event.target.value);
        setProblem(null);
      }}
      onKeyDown={keys}
      onBlur={commit}
      onClick={(event) => event.stopPropagation()}
    />
  );

  const classes = ["card", "plot-card"];
  if (card.mark === "stub") classes.push("card-stub");
  if (card.mark === "ai") classes.push("card-ai");
  if (selected) classes.push("is-selected");
  if (dragging) classes.push("is-dragging");
  const editable = selected && !locked;
  const exits = card.exits.slice(0, MAX_EXITS);
  return (
    <article
      ref={ref}
      className={classes.join(" ")}
      aria-current={selected ? "true" : undefined}
      aria-label={`${card.id} ${card.title}`}
      // biome-ignore lint/a11y/noNoninteractiveTabindex: カードをキーで選ぶ
      tabIndex={0}
      onPointerDown={onPointerDown}
      onClick={(event) => {
        event.stopPropagation();
        onSelect(card.id);
      }}
      onFocus={(event) => {
        // キーで移ってきたときだけ選ぶ（押したときは onClick で選ぶ。先に選ぶと、1回目の押しで直す欄になる）。
        if (
          !selected &&
          event.target === event.currentTarget &&
          event.currentTarget.matches(":focus-visible")
        ) {
          onSelect(card.id);
        }
      }}
      onDoubleClick={() => {
        // 直す欄を開いた直後（まだ打っていない）なら閉じて本文を開く。打った後は、欄の中の語の選択とみなす。
        if (editing !== null) {
          if (touched.current) return;
          cancel();
        }
        onOpen(card.id);
      }}
      onKeyDown={(event) => {
        if (event.target !== event.currentTarget || isComposingKey(event))
          return;
        // Enter で題名を直す（本文を開くのはダブルクリックか右パネルの「本文を開く」）。
        if (event.key === "Enter") {
          event.preventDefault();
          start("title");
        }
        // Alt+↑↓ でとなりの挿入位置へ動かす（確認してから書く。T4-35）。
        if (
          event.altKey &&
          !locked &&
          (event.key === "ArrowUp" || event.key === "ArrowDown")
        ) {
          event.preventDefault();
          event.stopPropagation();
          onNeighbor(event.key === "ArrowUp" ? -1 : 1);
        }
      }}
    >
      <span className="plot-card-head">
        <SceneMarkView mark={card.mark} />
        <span className="plot-card-id">{card.id}</span>
        <span className="flow-marks">
          {card.start && <span className="flow-mark start">開始</span>}
          {card.endings.length > 0 && (
            <span className="flow-mark ending" title={card.endings.join("、")}>
              エンド
            </span>
          )}
        </span>
      </span>
      {editing === "title" ? (
        input("title")
      ) : (
        // biome-ignore lint/a11y/useKeyWithClickEvents: キーではカードの Enter で直す
        // biome-ignore lint/a11y/noStaticElementInteractions: 選んだカードの題名を押して直す
        <b
          className={`plot-card-title${editable ? " is-editable" : ""}`}
          title={editable ? "押して題名を直す" : undefined}
          onClick={(event) => start("title", event.detail)}
        >
          {card.title}
        </b>
      )}
      {editing === "summary" ? (
        input("summary")
      ) : (
        // biome-ignore lint/a11y/useKeyWithClickEvents: 押して直す（キーではカードを選んで題名から）
        <p
          className={`plot-card-summary${card.summary === null ? " is-empty" : ""}${editable ? " is-editable" : ""}`}
          title={editable ? "押して要約を直す" : undefined}
          onClick={(event) => start("summary", event.detail)}
        >
          {card.summary ?? (editable ? "要約を書く" : "要約なし")}
        </p>
      )}
      {problem !== null && (
        <span className="hint write-problem" role="alert">
          {problem}
        </span>
      )}
      <span className="plot-card-foot">
        <span>
          {card.mark === "stub"
            ? "スタブ"
            : `${card.chars.toLocaleString("en-US")}字`}
        </span>
        {card.exits.length > 0 && (
          <span className="plot-exits">
            →
            {exits.map((e) => (
              <span
                key={e.to}
                className={e.exists ? "plot-exit" : "plot-exit is-missing"}
                title={e.exists ? undefined : `${e.to} は無いシーン（E501）`}
              >
                {e.to}
              </span>
            ))}
            {card.exits.length > MAX_EXITS && (
              <span>+{card.exits.length - MAX_EXITS}</span>
            )}
          </span>
        )}
        {card.choices > 0 && <span>選択肢 {card.choices}</span>}
        {card.entries > 0 && (
          <span title="入ってくるシーンの数">← {card.entries}</span>
        )}
      </span>
      {editable && editing === null && (
        <span className="plot-card-actions">
          <button
            type="button"
            className="btn btn-sm"
            title="置き場所の挿入位置を選んで動かす（ドラッグ、Alt+↑↓ でも）"
            onClick={(event) => {
              event.stopPropagation();
              onStartMove();
            }}
          >
            動かす
          </button>
          {card.mark === "stub" && (
            <button
              type="button"
              className="btn btn-sm plot-delete"
              title="スタブを消す（メモに残せる）"
              onClick={(event) => {
                event.stopPropagation();
                onDelete();
              }}
            >
              消す
            </button>
          )}
        </span>
      )}
    </article>
  );
}

/** あらすじを書いた結果：書けた、競合した（今の内容）、書けなかった（理由）。 */
export type SynopsisSave =
  | { readonly kind: "saved" }
  | { readonly kind: "conflict"; readonly current: string | null }
  | { readonly kind: "failed"; readonly message: string };

/**
 * 列のあらすじの欄（T4-36）：たたんでいれば初めの行、開けば書ける欄。欄を離れたときと ⌘S で書く。書く前の内容
 * （seen）は打ち始めたときのものを持ち、その後に読み直しが届いても変えない（外部の変更を通知なしに上書きしない）。
 * 競合したら今の内容を見せ、下書きは残して、どちらにするかを選ばせる。
 */
function SynopsisBox({
  column,
  onSave,
  focusSeq,
}: {
  readonly column: PlotColumn;
  readonly onSave: Props["onSaveSynopsis"];
  readonly focusSeq: number | null;
}) {
  const body = column.synopsis?.body ?? "";
  const text = column.synopsis?.text ?? null;
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState(body);
  const [message, setMessage] = useState<string | null>(null);
  /** 競合したときの今の内容（本文。無ければ null）。選ぶまで書かない。 */
  const [conflict, setConflict] = useState<{
    readonly body: string | null;
  } | null>(null);
  /** 打ったか（打っていなければ、読み直した内容を出す）。 */
  const touched = useRef(false);
  /** 打ち始めたときの内容（書くときに seen として渡す）。 */
  const seen = useRef<string | null>(text);
  const boxRef = useRef<HTMLDivElement>(null);
  const ref = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (touched.current) return;
    setDraft(body);
    seen.current = text;
  }, [body, text]);
  useEffect(() => {
    if (focusSeq === null) return;
    setOpen(true);
    boxRef.current?.scrollIntoView({
      behavior: "smooth",
      block: "nearest",
      inline: "nearest",
    });
  }, [focusSeq]);
  useEffect(() => {
    if (open) ref.current?.focus();
  }, [open]);
  const save = (force = false) => {
    if (!touched.current || (conflict !== null && !force)) return;
    const value = draft;
    void onSave(column, value, seen.current).then((result) => {
      if (result.kind === "saved") {
        touched.current = false;
        setConflict(null);
        setMessage("書きました");
        return;
      }
      if (result.kind === "conflict") {
        setConflict({ body: result.current });
        setOpen(true);
        setMessage(null);
        return;
      }
      setOpen(true);
      setMessage(result.message);
    });
  };
  const preview = firstLine(body);
  return (
    <div ref={boxRef} className="plot-synopsis">
      {open ? (
        <>
          <textarea
            ref={ref}
            className="input plot-synopsis-text"
            aria-label={`${column.label}のあらすじ`}
            value={draft}
            rows={8}
            placeholder="このルートの筋を、散文で自由に書きます（カードと食い違っていてもかまいません）"
            onChange={(event) => {
              if (!touched.current) seen.current = text;
              touched.current = true;
              setDraft(event.target.value);
              setMessage(null);
            }}
            onBlur={() => save()}
            onKeyDown={(event) => {
              event.stopPropagation();
              if (isComposingKey(event)) return;
              if (
                (event.metaKey || event.ctrlKey) &&
                event.key.toLowerCase() === "s"
              ) {
                event.preventDefault();
                save();
              }
            }}
          />
          {conflict !== null && (
            <div
              className="notice notice-warn plot-synopsis-conflict"
              role="alert"
            >
              <span>
                入力中に、あらすじが外部で変わりました（下書きはそのまま残しています）。今の内容：
              </span>
              <pre className="code-box">
                {conflict.body ?? "（ファイルがありません）"}
              </pre>
              <span className="plot-synopsis-foot">
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    // 今の内容にする（下書きは捨てる）。
                    touched.current = false;
                    setConflict(null);
                    setDraft(conflict.body ?? "");
                    seen.current = text;
                  }}
                >
                  今の内容にする
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    // 今の内容に対して、下書きで書く。
                    seen.current = text;
                    setConflict(null);
                    save(true);
                  }}
                >
                  下書きで上書きする
                </button>
              </span>
            </div>
          )}
          <span className="plot-synopsis-foot">
            {message !== null && <span className="hint">{message}</span>}
            <button
              type="button"
              className="btn btn-sm"
              disabled={conflict !== null}
              onClick={() => {
                save();
                setOpen(false);
              }}
            >
              たたむ
            </button>
          </span>
        </>
      ) : (
        <button
          type="button"
          className={`plot-synopsis-toggle${preview === "" ? " is-empty" : ""}`}
          title={column.synopsis?.file ?? "あらすじ（plot/ に作ります）"}
          onClick={() => setOpen(true)}
        >
          <span className="plot-synopsis-label">あらすじ</span>
          {preview === "" ? "書く" : preview}
        </button>
      )}
    </div>
  );
}

/** 未配置の欄（T4-36）：採用で、まだ置いていないメモ。ドラッグか「置く」の後に挿入位置を選ぶ。 */
function Unplaced({
  ideas,
  withHold,
  onWithHold,
  moving,
  onPointerDown,
  onPlace,
  dropped,
}: {
  readonly ideas: readonly Idea[];
  readonly withHold: boolean;
  readonly onWithHold: (withHold: boolean) => void;
  /** 「置く」を押して置き場所を選んでいるメモ。 */
  readonly moving: string | null;
  readonly onPointerDown: (
    idea: Idea,
    event: PointerEvent<HTMLElement>,
  ) => void;
  readonly onPlace: (idea: Idea) => void;
  readonly dropped: { readonly current: boolean };
}) {
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: 背景の押しを止めるだけ
    <aside
      className="plot-unplaced"
      aria-label="未配置"
      onClick={(event) => event.stopPropagation()}
    >
      <div className="plot-unplaced-head">
        <b>未配置</b>
        <span className="plot-col-count">{ideas.length}</span>
      </div>
      <label className="plot-check">
        <input
          type="checkbox"
          checked={withHold}
          onChange={(event) => onWithHold(event.target.checked)}
        />
        保留も表示
      </label>
      {ideas.length === 0 ? (
        <p className="hint">
          採用のメモで、まだ置いていないものはありません。企画の画面でメモを「採用」にすると、ここに出ます。
        </p>
      ) : (
        ideas.map((idea) => (
          <div
            key={idea.file}
            className={`card plot-memo${moving === idea.file ? " is-selected" : ""}`}
            onPointerDown={(event) => onPointerDown(idea, event)}
            onClickCapture={(event) => {
              if (dropped.current) event.stopPropagation();
            }}
          >
            <b className="plot-memo-title">
              {defaultTitle(idea.body) || idea.file}
            </b>
            <span className="plot-memo-body">{firstLine(idea.body)}</span>
            <span className="plot-card-foot">
              <span>{idea.status}</span>
              {idea.tags.map((t) => (
                <span key={t}>#{t}</span>
              ))}
            </span>
            <button
              type="button"
              className="btn btn-sm"
              title="置き場所の挿入位置を選んで、スタブにする（ドラッグでも）"
              onClick={() => onPlace(idea)}
            >
              置く
            </button>
          </div>
        ))
      )}
    </aside>
  );
}
