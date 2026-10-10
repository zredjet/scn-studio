// プロット表示（フロー画面の切り替え。T4-34、D092）：ルートごとの列に、シーンのカードを章の帯ごとに時間の順に
// 並べる。組み立ては `plot.ts`。
//
// - カードを押すと選ぶ（フロー図と本文でも同じシーンを選ぶ。App が合わせる）。ダブルクリックで本文を開く。
// - 選んだカードの題名か要約を押すと、その場で直す欄になる。Enter（変換中でない）か欄を離れたときに書き、Esc で
//   やめる（R232）。書くのはコア（`edit_scene_card`。見出しの題名と summary の行だけ）。
// - 溝（「＋ ここにスタブ」）は、その位置とルートでスタブを足す欄を開く（書く前に、書き込む行を見せる）。
// - 動かす（T4-35）：カードをドラッグして溝に落とす・選んだカードで Alt+↑↓・「動かす」の後に溝を選ぶ。どれも
//   置き場所を決めたら、変わる行を見せてから書く（`MoveDialog`）。消す（スタブだけ）も見せてから。⌘Z で取り消す。
// - 無いシーンへのジャンプの行き先は、仮のカード（赤の点線）で見せ、同じIDのスタブを作ってつなぎ直せる。
// - 保存していない変更のある章のカードは直せず、動かせず、溝も使えない（コアも断る）。

import {
  type KeyboardEvent,
  type PointerEvent,
  useEffect,
  useRef,
  useState,
} from "react";
import { isComposingKey } from "../bible/fields.ts";
import { SceneMarkView } from "../scenes/SceneMark.tsx";
import {
  cardValueProblem,
  neighborSlot,
  type Plot,
  type PlotCard,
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
  /** カードを溝へ動かす（確かめの欄を開く。T4-35）。 */
  readonly onMove: (card: PlotCard, slot: PlotSlot) => void;
  /** スタブを消す（確かめの欄を開く。T4-35）。 */
  readonly onDelete: (card: PlotCard) => void;
  /** 仮のカードの行き先に、同じIDのスタブを作る（T4-35）。 */
  readonly onGhost: (ghost: PlotGhost) => void;
  /** いちばん新しい操作を取り消す（⌘Z。無ければ null。T4-35）。 */
  readonly onUndo: (() => void) | null;
}

/** ドラッグしているカードと、指している溝。 */
interface Drag {
  readonly card: PlotCard;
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
}: Props) {
  /** 「動かす」を押して、置き場所の溝を選んでいるカード。 */
  const [moving, setMoving] = useState<PlotCard | null>(null);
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
  const onMoveRef = useRef(onMove);
  onMoveRef.current = onMove;

  /** カードを押した：少し動かしたらドラッグにする（入力欄とボタンからは始めない）。 */
  const startDrag = (card: PlotCard, event: PointerEvent<HTMLElement>) => {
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
      setDrag({ card, x: e.clientX, y: e.clientY, over });
    };
    const up = () => {
      finish();
      if (!active) return;
      dropped.current = true;
      setTimeout(() => {
        dropped.current = false;
      }, 0);
      const slot = over === null ? undefined : slotsRef.current.get(over);
      if (slot !== undefined) onMoveRef.current(card, slot);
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
    // 帯の何も無いところを押すと、選択を外す（フロー図の背景と同じ）。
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
          {moving.id} を置く場所の「ここへ動かす」を押します（Esc でやめる）。
        </p>
      )}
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
        {plot.bands.map((band) => {
          const locked = dirtyChapters.has(band.file);
          return [
            <div key={`band:${band.file}`} className="plot-band-head">
              <b>{band.title}</b>
              <span className="mono">{band.file.replace(/^story\//, "")}</span>
              {locked && (
                <span className="plot-locked">（保存していない変更あり）</span>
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
                        const card = moving;
                        setMoving(null);
                        onMove(card, s);
                      }}
                    />,
                    card !== undefined && (
                      <Card
                        key={card.key}
                        card={card}
                        selected={card.id === selected}
                        locked={locked}
                        dragging={drag?.card.key === card.key}
                        onSelect={(id) => {
                          if (!dropped.current) onSelect(id);
                        }}
                        onOpen={onOpen}
                        onEdit={onEdit}
                        onPointerDown={(event) => {
                          if (!locked) startDrag(card, event);
                        }}
                        onStartMove={() => setMoving(card)}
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
      </div>
      {drag !== null && (
        <div
          className="plot-drag-label"
          style={{ left: drag.x + 14, top: drag.y + 14 }}
          aria-hidden="true"
        >
          {drag.card.id} を動かす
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
  /** Alt+↑（-1）・Alt+↓（1）で、となりの溝へ動かす。 */
  readonly onNeighbor: (dir: -1 | 1) => void;
  readonly onDelete: () => void;
}) {
  const ref = useRef<HTMLElement>(null);
  const [editing, setEditing] = useState<CardField | null>(null);
  const [draft, setDraft] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  /** 打ったか（Enter の後に欄を離れても、同じ中身を2回書かない）。 */
  const touched = useRef(false);
  const inputRef = useRef<HTMLInputElement>(null);

  // 直す欄を開いたら、フォーカスを入れて中身を選ぶ（打てば置き換わる。矢印で一部だけ直せる）。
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
        // Enter で題名を直す（本文を開くのはダブルクリックか右の欄の「本文を開く」）。
        if (event.key === "Enter") {
          event.preventDefault();
          start("title");
        }
        // Alt+↑↓ でとなりの溝へ動かす（確かめてから書く。T4-35）。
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
            title="置き場所の溝を選んで動かす（ドラッグ、Alt+↑↓ でも）"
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
