// プロット表示で動かす・消す前の確かめ（T4-35、D092）：コアに聞いた、抜き出す行と書き込む行（動かす）、抜き出す行と
// 入ってくるジャンプと残すメモ（消す）を見せてから書く。書くのはコア（`move_scene`・`delete_stub`）。

import { useEffect, useState } from "react";
import { deleteStubPreview, moveScenePreview } from "../core/api.ts";
import type { DeletePreview, MovePreview } from "../core/types.ts";
import { Dialog } from "../shell/Overlay.tsx";
import { removedAt, storyFile, writtenAt } from "../shell/writes.ts";
import {
  type PlotCard,
  type PlotSlot,
  routeChangeFor,
  slotText,
} from "./plot.ts";

/** 抜き出す行・書き込む行を、いくつまで見せるか。 */
const LINES_SHOWN = 8;

/** 行の並び（多ければ先頭から LINES_SHOWN 行と、ほかの行の数）。 */
function Lines({ lines }: { readonly lines: readonly string[] }) {
  const shown = lines.slice(0, LINES_SHOWN);
  return (
    <pre className="code-box">
      {shown.join("\n")}
      {lines.length > shown.length &&
        `\n…（ほか ${lines.length - shown.length}行）`}
    </pre>
  );
}

/** コアに1回聞く（`key` が変わったら聞き直す）。 */
function usePreview<T>(
  key: string,
  ask: () => Promise<T>,
): { readonly value: T | null; readonly problem: string | null } {
  const [state, setState] = useState<{
    readonly key: string | null;
    readonly value: T | null;
    readonly problem: string | null;
  }>({ key: null, value: null, problem: null });
  // biome-ignore lint/correctness/useExhaustiveDependencies: 聞く中身は `key` で決まる
  useEffect(() => {
    let live = true;
    ask()
      .then((value) => {
        if (live) setState({ key, value, problem: null });
      })
      .catch((e: unknown) => {
        if (live) setState({ key, value: null, problem: String(e) });
      });
    return () => {
      live = false;
    };
  }, [key]);
  return state.key === key
    ? { value: state.value, problem: state.problem }
    : { value: null, problem: null };
}

/** シーンを動かす前の確かめ。 */
export function MoveDialog({
  card,
  slot,
  onSubmit,
  onClose,
}: {
  readonly card: PlotCard;
  readonly slot: PlotSlot;
  /** 動かす。できなければ誤りの文を返す（できれば null）。 */
  readonly onSubmit: () => Promise<string | null>;
  readonly onClose: () => void;
}) {
  const route = routeChangeFor(card, slot);
  const preview = usePreview<MovePreview>(
    JSON.stringify([card.id, slot.file, slot.place, route]),
    () =>
      moveScenePreview(card.id, slot.file, slot.place, route.set, route.route),
  );
  const [failed, setFailed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const ready = !busy && preview.value !== null;
  const submit = () => {
    if (!ready) return;
    setBusy(true);
    void onSubmit().then((e) => {
      setBusy(false);
      if (e === null) onClose();
      else setFailed(e);
    });
  };
  const p = preview.value;
  return (
    <Dialog
      title={`${card.id} を動かす（${slotText(slot)}）`}
      onClose={onClose}
      width={600}
      foot={
        <>
          <button type="button" className="btn" onClick={onClose}>
            キャンセル
          </button>
          <button
            type="button"
            className="btn btn-primary"
            disabled={!ready}
            // 見せる中身が届いたら、Enter で動かせるように。
            ref={(el) => {
              if (el !== null && ready && document.activeElement !== el)
                el.focus();
            }}
            onClick={submit}
          >
            動かす
          </button>
        </>
      }
    >
      {p === null ? (
        preview.problem !== null ? (
          <p className="notice notice-danger" role="alert">
            {preview.problem}
          </p>
        ) : (
          <span className="hint">変わる行を求めています…</span>
        )
      ) : (
        <>
          <div className="write-places">
            <span className="lbl">
              抜き出す行<span className="hint">{removedAt(p.removed)}</span>
            </span>
            <Lines lines={p.removed.lines} />
          </div>
          <div className="write-places">
            <span className="lbl">
              書き込む行<span className="hint">{writtenAt(p.inserted)}</span>
            </span>
            <Lines lines={p.inserted.lines} />
          </div>
          {p.route !== null && (
            <p className="hint">
              ルートの行を直す：{p.route.from ?? "（無し）"} →{" "}
              {p.route.to ?? "（消す）"}
            </p>
          )}
          <p className="hint">
            辺（ジャンプ・選択肢）は変わりません。動かした後も「取り消す」で戻せます。
          </p>
        </>
      )}
      {failed !== null && (
        <p className="notice notice-danger" role="alert">
          {failed}
        </p>
      )}
    </Dialog>
  );
}

/** スタブを消す前の確かめ（メモに残すのが既定）。 */
export function DeleteDialog({
  card,
  onSubmit,
  onClose,
}: {
  readonly card: PlotCard;
  /** 消す。できなければ誤りの文を返す（できれば null）。 */
  readonly onSubmit: (keepMemo: boolean) => Promise<string | null>;
  readonly onClose: () => void;
}) {
  const [keepMemo, setKeepMemo] = useState(true);
  const preview = usePreview<DeletePreview>(
    JSON.stringify([card.id, keepMemo]),
    () => deleteStubPreview(card.id, keepMemo),
  );
  const [failed, setFailed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const ready = !busy && preview.value !== null;
  const submit = () => {
    if (!ready) return;
    setBusy(true);
    void onSubmit(keepMemo).then((e) => {
      setBusy(false);
      if (e === null) onClose();
      else setFailed(e);
    });
  };
  const p = preview.value;
  return (
    <Dialog
      title={`${card.id} ${card.title} を消す`}
      onClose={onClose}
      width={600}
      foot={
        <>
          <button
            type="button"
            className="btn btn-danger dialog-foot-left"
            disabled={!ready}
            onClick={submit}
          >
            消す
          </button>
          <button type="button" className="btn" onClick={onClose}>
            キャンセル
          </button>
        </>
      }
    >
      <label className="plot-check">
        <input
          type="checkbox"
          checked={keepMemo}
          onChange={(event) => setKeepMemo(event.target.checked)}
        />
        メモとして残す（題名・要約・元の行を、アイデアメモに「保留」で書く）
      </label>
      {p === null ? (
        preview.problem !== null ? (
          <p className="notice notice-danger" role="alert">
            {preview.problem}
          </p>
        ) : (
          <span className="hint">消す行を求めています…</span>
        )
      ) : (
        <>
          <div className="write-places">
            <span className="lbl">
              消す行<span className="hint">{removedAt(p.removed)}</span>
            </span>
            <Lines lines={p.removed.lines} />
          </div>
          {p.memo !== null && <p className="hint">残すメモ：{p.memo}</p>}
          {p.start && (
            <p className="notice notice-warn" role="status">
              このシーンは開始シーンです。消すと開始シーンが無くなります（project.toml
              の start_scene を直すか、同じIDのスタブを作り直してください）。
            </p>
          )}
          <div className="write-places">
            <span className="lbl">入ってくるジャンプ</span>
            {p.incoming.length === 0 ? (
              <span className="hint">ありません。</span>
            ) : (
              <>
                <ul className="plot-incoming">
                  {p.incoming.map((i) => (
                    <li key={`${i.from}:${i.file}:${i.line}`}>
                      {i.from}（{storyFile(i.file)} {i.line}行目）→ {card.id}
                    </li>
                  ))}
                </ul>
                <span className="hint">
                  ジャンプは消しません。消した後は行き先の無いジャンプ（E501）になり、仮のカードから同じIDのスタブを作ってつなぎ直せます。
                </span>
              </>
            )}
          </div>
        </>
      )}
      {failed !== null && (
        <p className="notice notice-danger" role="alert">
          {failed}
        </p>
      )}
    </Dialog>
  );
}

/** 「＋ ルート」（T4-36）：新しいルートの名前と、あらすじ（省いてよい）。`plot/` にあらすじを作り、列ができる。 */
export function RouteDialog({
  routes,
  onSubmit,
  onClose,
}: {
  /** 今ある列のルート（同じ名前は作らない）。 */
  readonly routes: readonly (string | null)[];
  readonly onSubmit: (name: string, body: string) => Promise<string | null>;
  readonly onClose: () => void;
}) {
  const [name, setName] = useState("");
  const [body, setBody] = useState("");
  const [failed, setFailed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const trimmed = name.replace(/^[ \t]+|[ \t]+$/g, "");
  const problem =
    trimmed === ""
      ? null
      : routes.includes(trimmed)
        ? `ルート「${trimmed}」はもうあります`
        : /[\r\n]/.test(trimmed) ||
            (trimmed.startsWith("[") && trimmed.endsWith("]"))
          ? "ルートの名前は1行で、[…] の形にはしません"
          : null;
  const ready = !busy && trimmed !== "" && problem === null;
  const submit = () => {
    if (!ready) return;
    setBusy(true);
    void onSubmit(trimmed, body).then((e) => {
      setBusy(false);
      if (e === null) onClose();
      else setFailed(e);
    });
  };
  return (
    <Dialog
      title="ルートを足す"
      onClose={onClose}
      foot={
        <>
          <button type="button" className="btn" onClick={onClose}>
            キャンセル
          </button>
          <button
            type="button"
            className="btn btn-primary"
            disabled={!ready}
            onClick={submit}
          >
            作る
          </button>
        </>
      }
    >
      <label className="field">
        <span className="lbl">
          ルートの名前<span className="hint">メタ情報の route に書く名前</span>
        </span>
        <input
          className="input"
          value={name}
          autoFocus
          onChange={(event) => setName(event.target.value)}
        />
      </label>
      <label className="field">
        <span className="lbl">
          あらすじ
          <span className="hint">
            省いてよい（plot/ に書く。後で列の上の欄で直せる）
          </span>
        </span>
        <textarea
          className="input"
          rows={6}
          value={body}
          onChange={(event) => setBody(event.target.value)}
        />
      </label>
      {problem !== null && (
        <span className="hint write-problem" role="alert">
          {problem}
        </span>
      )}
      {failed !== null && (
        <p className="notice notice-danger" role="alert">
          {failed}
        </p>
      )}
    </Dialog>
  );
}
