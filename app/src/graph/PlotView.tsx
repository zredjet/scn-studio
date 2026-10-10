// プロット表示（フロー画面の切り替え。T4-34、D092）：ルートごとの列に、シーンのカードを章の帯ごとに時間の順に
// 並べる。組み立ては `plot.ts`。
//
// - カードを押すと選ぶ（フロー図と本文でも同じシーンを選ぶ。App が合わせる）。ダブルクリックで本文を開く。
// - 選んだカードの題名か要約を押すと、その場で直す欄になる。Enter（変換中でない）か欄を離れたときに書き、Esc で
//   やめる（R232）。書くのはコア（`edit_scene_card`。見出しの題名と summary の行だけ）。
// - 溝（「＋ ここにスタブ」）は、その位置とルートでスタブを足す欄を開く（書く前に、書き込む行を見せる）。
// - 保存していない変更のある章のカードは直せず、溝も使えない（コアも断る）。

import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { isComposingKey } from "../bible/fields.ts";
import { SceneMarkView } from "../scenes/SceneMark.tsx";
import {
  cardValueProblem,
  type Plot,
  type PlotCard,
  type PlotSlot,
  slotText,
} from "./plot.ts";

/** 出口の行き先を、いくつまでカードに書くか。 */
const MAX_EXITS = 3;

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
}

export function PlotView({
  plot,
  selected,
  dirtyChapters,
  onSelect,
  onOpen,
  onAddAt,
  onEdit,
}: Props) {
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
  return (
    // 帯の何も無いところを押すと、選択を外す（フロー図の背景と同じ）。
    // biome-ignore lint/a11y/useKeyWithClickEvents: キーでは各カードと溝を選ぶ
    // biome-ignore lint/a11y/noStaticElementInteractions: 背景を押したときだけ
    <div className="plot-view" onClick={() => onSelect(null)}>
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
                      onAdd={onAddAt}
                    />,
                    card !== undefined && (
                      <Card
                        key={card.key}
                        card={card}
                        selected={card.id === selected}
                        locked={locked}
                        onSelect={onSelect}
                        onOpen={onOpen}
                        onEdit={onEdit}
                      />
                    ),
                  ];
                })}
              </div>
            )),
          ];
        })}
      </div>
    </div>
  );
}

function Slot({
  slot,
  empty,
  locked,
  onAdd,
}: {
  readonly slot: PlotSlot;
  readonly empty: boolean;
  readonly locked: boolean;
  readonly onAdd: (slot: PlotSlot) => void;
}) {
  return (
    <button
      type="button"
      className={`plot-slot${empty ? " is-empty" : ""}`}
      disabled={locked}
      title={
        locked
          ? "この章には保存していない変更があります。保存してから足してください"
          : `${slotText(slot)}にスタブを足す`
      }
      onClick={(event) => {
        event.stopPropagation();
        onAdd(slot);
      }}
    >
      ＋ ここにスタブ
    </button>
  );
}

function Card({
  card,
  selected,
  locked,
  onSelect,
  onOpen,
  onEdit,
}: {
  readonly card: PlotCard;
  readonly selected: boolean;
  readonly locked: boolean;
  readonly onSelect: (id: string | null) => void;
  readonly onOpen: (id: string) => void;
  readonly onEdit: Props["onEdit"];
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
    </article>
  );
}
