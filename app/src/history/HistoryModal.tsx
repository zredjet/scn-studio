// Git 履歴・退避スナップショットとの差分比較＆部分復元モーダル（T5-11、D099）。
// - kind === "story"：本文（`story/*.scn`）の Git 履歴をハンク単位で左右比較し、選んだ箇所をエディタへ反映（⌘Z Undo 対応）。
// - kind === "entry"：設定DBエントリの Git 履歴と `ideas/` 退避スナップショットを項目単位で左右比較し、チェック選択で復元。

import { useEffect, useMemo, useRef, useState } from "react";
import {
  fileHistory,
  historyEntryDiff,
  historyStoryDiff,
} from "../core/api.ts";
import type {
  EntryEdit,
  EntryFieldDiff,
  EntryHistoryDiff,
  FieldRestoreItem,
  FileHistory,
  HistoryItem,
  HistorySourceRef,
  StoryHistoryDiff,
} from "../core/types.ts";
import { Dialog } from "../shell/Overlay.tsx";
import { applySelectedStoryHunks, formatHistoryValue } from "./hunks.ts";

type Props =
  | {
      readonly kind: "story";
      readonly file: string;
      readonly title: string;
      readonly currentText: string;
      readonly onApplyLines: (
        expectedText: string,
        lines: readonly string[],
      ) =>
        | { readonly ok: true }
        | { readonly ok: false; readonly message: string };
      readonly onClose: () => void;
    }
  | {
      readonly kind: "entry";
      readonly file: string;
      readonly title: string;
      readonly onRestoreEntry: (
        file: string,
        items: readonly FieldRestoreItem[],
        seen: string,
      ) => Promise<EntryEdit | null>;
      readonly onClose: () => void;
    };

function itemKey(item: HistoryItem): string {
  return item.kind === "git" ? `git:${item.hash}` : `snap:${item.idea_file}`;
}

function fieldSelectionKey(field: EntryFieldDiff): string {
  return `${field.is_body ? "body" : "field"}:${field.key}`;
}

function toSourceRef(item: HistoryItem): HistorySourceRef {
  return item.kind === "git"
    ? { kind: "git", hash: item.hash }
    : { kind: "snapshot", idea_file: item.idea_file };
}

export function HistoryModal(props: Props) {
  const { kind, file, title, onClose } = props;

  const [history, setHistory] = useState<FileHistory | null>(null);
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [loadingList, setLoadingList] = useState(true);
  const [loadingDiff, setLoadingDiff] = useState(false);
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [storyDiff, setStoryDiff] = useState<{
    readonly sourceKey: string;
    readonly data: StoryHistoryDiff;
  } | null>(null);
  const [selectedHunks, setSelectedHunks] = useState<ReadonlySet<number>>(
    () => new Set(),
  );

  const [entryDiff, setEntryDiff] = useState<{
    readonly sourceKey: string;
    readonly data: EntryHistoryDiff;
  } | null>(null);
  const [selectedFields, setSelectedFields] = useState<ReadonlySet<string>>(
    () => new Set(),
  );

  const storyText = kind === "story" ? props.currentText : "";
  const reqSeq = useRef(0);

  // 履歴一覧を取得する。ファイル切替時は直ちに前回の履歴・差分をクリアして誤復元を防ぐ。
  useEffect(() => {
    let live = true;
    reqSeq.current += 1;
    setHistory(null);
    setSelectedKey(null);
    setStoryDiff(null);
    setEntryDiff(null);
    setSelectedHunks(new Set());
    setSelectedFields(new Set());
    setLoadingList(true);
    setLoadingDiff(false);
    setError(null);
    setNotice(null);
    fileHistory(file, 40)
      .then((res) => {
        if (!live) return;
        setHistory(res);
        setSelectedKey(
          res.items[0] !== undefined ? itemKey(res.items[0]) : null,
        );
      })
      .catch((e: unknown) => {
        if (live) setError(String(e));
      })
      .finally(() => {
        if (live) setLoadingList(false);
      });
    return () => {
      live = false;
    };
  }, [file]);

  const selectedItem = useMemo(
    () => history?.items.find((it) => itemKey(it) === selectedKey) ?? null,
    [history, selectedKey],
  );

  // 選択された履歴ソースとの差分を取得する。切替直後は古い差分を必ず消し、進行中の応答を無効化する。
  useEffect(() => {
    reqSeq.current += 1;
    const seq = reqSeq.current;
    setStoryDiff(null);
    setEntryDiff(null);
    setSelectedHunks(new Set());
    setSelectedFields(new Set());
    if (selectedItem === null) {
      setLoadingDiff(false);
      return () => {
        reqSeq.current += 1;
      };
    }
    const sourceKey = itemKey(selectedItem);
    setLoadingDiff(true);
    setError(null);
    setNotice(null);

    if (kind === "story") {
      if (selectedItem.kind !== "git") {
        setLoadingDiff(false);
        return () => {
          reqSeq.current += 1;
        };
      }
      historyStoryDiff(file, selectedItem.hash, storyText)
        .then((diff) => {
          if (reqSeq.current !== seq) return;
          setStoryDiff({ sourceKey, data: diff });
          setSelectedHunks(new Set(diff.hunks.map((h) => h.id)));
        })
        .catch((e: unknown) => {
          if (reqSeq.current === seq) setError(String(e));
        })
        .finally(() => {
          if (reqSeq.current === seq) setLoadingDiff(false);
        });
    } else {
      historyEntryDiff(file, toSourceRef(selectedItem))
        .then((diff) => {
          if (reqSeq.current !== seq) return;
          setEntryDiff({ sourceKey, data: diff });
          setSelectedFields(
            new Set(
              diff.fields
                .filter((f) => f.changed)
                .map((f) => fieldSelectionKey(f)),
            ),
          );
        })
        .catch((e: unknown) => {
          if (reqSeq.current === seq) setError(String(e));
        })
        .finally(() => {
          if (reqSeq.current === seq) setLoadingDiff(false);
        });
    }
    return () => {
      reqSeq.current += 1;
    };
  }, [kind, file, selectedItem, storyText]);

  const activeStoryDiff =
    storyDiff !== null && storyDiff.sourceKey === selectedKey && !loadingDiff
      ? storyDiff.data
      : null;
  const activeEntryDiff =
    entryDiff !== null && entryDiff.sourceKey === selectedKey && !loadingDiff
      ? entryDiff.data
      : null;

  const changedEntryFields = useMemo(
    () => (activeEntryDiff?.fields ?? []).filter((f) => f.changed),
    [activeEntryDiff],
  );

  const safeClose = () => {
    if (!applying) onClose();
  };

  const handleApplyStory = () => {
    if (props.kind !== "story" || activeStoryDiff === null) return;
    const applied = applySelectedStoryHunks(
      props.currentText,
      activeStoryDiff.hunks,
      selectedHunks,
    );
    if (!applied.ok) {
      setError(applied.message);
      return;
    }
    const dispatched = props.onApplyLines(props.currentText, applied.lines);
    if (!dispatched.ok) {
      setError(dispatched.message);
      return;
    }
    onClose();
  };

  const handleApplyEntry = async () => {
    if (props.kind !== "entry" || activeEntryDiff === null || applying) return;
    const items: FieldRestoreItem[] = changedEntryFields
      .filter((f) => selectedFields.has(fieldSelectionKey(f)))
      .map((f) => ({
        key: f.key,
        is_body: f.is_body,
        present: f.old_present,
        value: f.old_value,
      }));
    if (items.length === 0) {
      setError("復元する項目を 1 つ以上選んでください");
      return;
    }
    setApplying(true);
    setError(null);
    try {
      const edit = await props.onRestoreEntry(
        file,
        items,
        activeEntryDiff.current_text,
      );
      if (edit === null) {
        setError("復元に失敗しました。履歴を開き直してもう一度お試しください");
      } else if (edit.kind === "conflict") {
        setError(
          "外部で同じ項目が変わっていたため復元していません。履歴を開き直してください",
        );
      } else if (edit.kind === "unsupported") {
        setError(edit.message);
      } else {
        setNotice(`${items.length} 項目を復元しました`);
        onClose();
      }
    } catch (e: unknown) {
      setError(String(e));
    } finally {
      setApplying(false);
    }
  };

  return (
    <Dialog
      width={960}
      label={`${title} の履歴と比較`}
      title={
        kind === "story"
          ? "履歴と比較（本文）"
          : "履歴・退避スナップショット比較"
      }
      head={<span className="t-caption t-3 mono">{file}</span>}
      onClose={safeClose}
    >
      <div className="history-modal-inner">
        {error !== null && <p className="error">{error}</p>}
        {notice !== null && <p className="hint">{notice}</p>}

        <div className="history-modal-body">
          <aside className="history-list" aria-label="履歴の一覧">
            {loadingList ? (
              <p className="placeholder">履歴を読んでいます…</p>
            ) : history === null || history.items.length === 0 ? (
              <div className="history-empty">
                <p className="hint">
                  {history !== null && !history.is_git
                    ? kind === "story"
                      ? "この作品フォルダは Git リポジトリではないため、本文の履歴がありません。"
                      : "Git リポジトリではなく、このエントリの退避スナップショットもありません。「深掘りAI → 見直し」の退避を使うとここに並びます。"
                    : "このファイルの過去履歴はまだありません。"}
                </p>
              </div>
            ) : (
              <ul className="history-items">
                {history.items.map((item) => {
                  const key = itemKey(item);
                  const active = key === selectedKey;
                  return (
                    <li key={key}>
                      <button
                        type="button"
                        className={
                          active ? "history-item is-active" : "history-item"
                        }
                        disabled={applying}
                        onClick={() => setSelectedKey(key)}
                      >
                        <div className="history-item-top">
                          <span
                            className={
                              item.kind === "snapshot" ? "tag tag-ai" : "tag"
                            }
                          >
                            {item.kind === "snapshot" ? "退避" : "Git"}
                          </span>
                          <span className="t-caption t-3 mono">
                            {item.kind === "git"
                              ? item.short_hash
                              : item.idea_file.replace(/^ideas\//, "")}
                          </span>
                          <span className="grow" />
                          <span className="t-caption t-3">{item.date}</span>
                        </div>
                        <span className="history-item-title">
                          {item.kind === "git"
                            ? item.subject
                            : (item.reason ?? item.title)}
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </aside>

          <section className="history-diff-pane" aria-label="差分と部分復元">
            {selectedItem === null ? (
              <p className="placeholder">
                左から比較する履歴を選んでください。
              </p>
            ) : loadingDiff ? (
              <p className="placeholder">差分を計算しています…</p>
            ) : kind === "story" ? (
              activeStoryDiff === null ? null : activeStoryDiff.hunks.length ===
                0 ? (
                <p className="placeholder">現在の本文と差分はありません。</p>
              ) : (
                <>
                  <div className="history-diff-toolbar">
                    <span className="t-small">
                      変更箇所 {activeStoryDiff.hunks.length} 件（選択中{" "}
                      {selectedHunks.size} 件）
                    </span>
                    <div className="history-diff-actions">
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() =>
                          setSelectedHunks(
                            new Set(activeStoryDiff.hunks.map((h) => h.id)),
                          )
                        }
                      >
                        すべて選ぶ
                      </button>
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() => setSelectedHunks(new Set())}
                      >
                        選択解除
                      </button>
                      <button
                        type="button"
                        className="btn btn-sm btn-primary"
                        disabled={selectedHunks.size === 0}
                        onClick={handleApplyStory}
                      >
                        選んだ箇所を本文へ反映（⌘Zで戻せます）
                      </button>
                    </div>
                  </div>
                  <div className="history-hunks">
                    {activeStoryDiff.hunks.map((hunk) => {
                      const checked = selectedHunks.has(hunk.id);
                      return (
                        <article
                          key={hunk.id}
                          className={
                            checked
                              ? "history-hunk is-selected"
                              : "history-hunk"
                          }
                        >
                          <label className="history-hunk-head">
                            <input
                              type="checkbox"
                              checked={checked}
                              onChange={(e) => {
                                setSelectedHunks((prev) => {
                                  const next = new Set(prev);
                                  if (e.target.checked) next.add(hunk.id);
                                  else next.delete(hunk.id);
                                  return next;
                                });
                              }}
                            />
                            <span className="mono t-caption">
                              過去 {hunk.old_start + 1}行目（{hunk.old_count}
                              行） → 現在 {hunk.new_start + 1}行目（
                              {hunk.new_count}行）
                            </span>
                          </label>
                          <div className="history-compare-grid">
                            <div className="history-side is-old">
                              <span className="history-side-label">
                                過去（復元元）
                              </span>
                              <pre className="history-code mono">
                                {hunk.old_lines.length === 0
                                  ? "（この箇所は空でした）"
                                  : hunk.old_lines.join("\n")}
                              </pre>
                            </div>
                            <div className="history-side is-new">
                              <span className="history-side-label">現在</span>
                              <pre className="history-code mono">
                                {hunk.new_lines.length === 0
                                  ? "（現在は削除されています）"
                                  : hunk.new_lines.join("\n")}
                              </pre>
                            </div>
                          </div>
                        </article>
                      );
                    })}
                  </div>
                </>
              )
            ) : activeEntryDiff === null ? null : changedEntryFields.length ===
              0 ? (
              <p className="placeholder">現在の設定と差分はありません。</p>
            ) : (
              <>
                <div className="history-diff-toolbar">
                  <span className="t-small">
                    変更のある項目 {changedEntryFields.length} 件（選択中{" "}
                    {selectedFields.size} 件）
                  </span>
                  <div className="history-diff-actions">
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={applying}
                      onClick={() =>
                        setSelectedFields(
                          new Set(
                            changedEntryFields.map((f) => fieldSelectionKey(f)),
                          ),
                        )
                      }
                    >
                      すべて選ぶ
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={applying}
                      onClick={() => setSelectedFields(new Set())}
                    >
                      選択解除
                    </button>
                    <button
                      type="button"
                      className="btn btn-sm btn-primary"
                      disabled={applying || selectedFields.size === 0}
                      onClick={() => void handleApplyEntry()}
                    >
                      {applying ? "復元中…" : "選んだ項目を復元"}
                    </button>
                  </div>
                </div>
                <div className="history-hunks">
                  {changedEntryFields.map((field) => {
                    const selKey = fieldSelectionKey(field);
                    const checked = selectedFields.has(selKey);
                    return (
                      <article
                        key={selKey}
                        className={
                          checked ? "history-hunk is-selected" : "history-hunk"
                        }
                      >
                        <label className="history-hunk-head">
                          <input
                            type="checkbox"
                            checked={checked}
                            disabled={applying}
                            onChange={(e) => {
                              setSelectedFields((prev) => {
                                const next = new Set(prev);
                                if (e.target.checked) next.add(selKey);
                                else next.delete(selKey);
                                return next;
                              });
                            }}
                          />
                          <strong>{field.label}</strong>
                          <span className="t-caption t-3 mono">
                            {field.is_body ? "本文" : field.key}
                          </span>
                        </label>
                        <div className="history-compare-grid">
                          <div className="history-side is-old">
                            <span className="history-side-label">
                              過去（復元元）
                            </span>
                            <pre className="history-code">
                              {formatHistoryValue(
                                field.old_value,
                                field.old_present,
                              )}
                            </pre>
                          </div>
                          <div className="history-side is-new">
                            <span className="history-side-label">現在</span>
                            <pre className="history-code">
                              {formatHistoryValue(
                                field.current_value,
                                field.current_present,
                              )}
                            </pre>
                          </div>
                        </div>
                      </article>
                    );
                  })}
                </div>
              </>
            )}
          </section>
        </div>
      </div>
    </Dialog>
  );
}
