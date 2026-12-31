// 企画書（concept.md）のエンディング一覧をフォームから直接編集する部品（T5-09、D099）。
// 追加・編集・上下並べ替え・削除・未計画エンディングの1クリック取り込みを、IME 安全かつ衝突検知つきで行う。

import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { isComposingKey } from "../bible/fields.ts";
import type { ConceptData, EntryEdit } from "../core/types.ts";
import {
  canEditEndingsForm,
  draftsFromEndings,
  type EndingDraft,
  moveEnding,
  removeEnding,
  validateEndingDraft,
  validateEndingsList,
} from "./endings.ts";

interface Props {
  readonly concept: ConceptData;
  readonly onOpenLocation: (file: string, offset: number) => void;
  readonly onCommitEndings: (
    next: readonly EndingDraft[],
    seen: string,
  ) => Promise<EntryEdit | null>;
}

export function EndingsEditor({
  concept,
  onOpenLocation,
  onCommitEndings,
}: Props) {
  const editable = concept.text !== null && canEditEndingsForm(concept);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState<EndingDraft>({
    id: "",
    name: "",
    intent: "",
  });
  const [editSeen, setEditSeen] = useState<string>("");
  const [adding, setAdding] = useState(false);
  const [addDraft, setAddDraft] = useState<EndingDraft>({
    id: "",
    name: "",
    intent: "",
  });
  const [addSeen, setAddSeen] = useState<string>("");
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);

  // 外部で対象エンディングが消された場合は編集状態を閉じる。
  useEffect(() => {
    if (
      editingId !== null &&
      !concept.endings.some((e) => e.id === editingId)
    ) {
      setEditingId(null);
      setProblem(null);
    }
  }, [concept.endings, editingId]);

  const currentDrafts = draftsFromEndings(concept.endings);
  const editingIndex =
    editingId === null
      ? -1
      : concept.endings.findIndex((e) => e.id === editingId);
  const rowActionsBlocked = busy || editingId !== null || adding;

  const commit = async (next: readonly EndingDraft[], seen: string) => {
    if (busyRef.current) return false;
    const validated = validateEndingsList(next);
    if (!validated.ok) {
      setProblem(validated.message);
      return false;
    }
    busyRef.current = true;
    setBusy(true);
    setProblem(null);
    try {
      const edit = await onCommitEndings(validated.items, seen);
      if (edit?.kind === "conflict") {
        // 競合後は最新のディスク内容へ seen を更新し、再保存で無限競合に陥らないようにする。
        setEditSeen(edit.text);
        setAddSeen(edit.text);
        setProblem(
          "外部で企画書が変わっていたため保存していません。最新の内容を確認してもう一度保存してください",
        );
        return false;
      }
      if (edit?.kind === "unsupported") {
        setProblem(edit.message);
        return false;
      }
      return edit !== null && edit.kind === "saved";
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const startEdit = (index: number) => {
    if (busyRef.current) return;
    const item = concept.endings[index];
    if (item === undefined || concept.text === null) return;
    setAdding(false);
    setEditingId(item.id);
    setEditDraft({ id: item.id, name: item.name, intent: item.intent });
    setEditSeen(concept.text);
    setProblem(null);
  };

  const saveEdit = async () => {
    if (editingId === null || editingIndex < 0) return;
    const err = validateEndingDraft(editDraft, currentDrafts, editingIndex);
    if (err !== null) {
      setProblem(err);
      return;
    }
    const next = currentDrafts.map((item, i) =>
      i === editingIndex ? editDraft : item,
    );
    const ok = await commit(next, editSeen || (concept.text ?? ""));
    if (ok) {
      setEditingId(null);
    }
  };

  const startAdd = (prefillId = "") => {
    if (busyRef.current || concept.text === null) return;
    setEditingId(null);
    setAdding(true);
    setAddDraft({ id: prefillId, name: "", intent: "" });
    setAddSeen(concept.text);
    setProblem(null);
  };

  const saveAdd = async () => {
    const err = validateEndingDraft(addDraft, currentDrafts, -1);
    if (err !== null) {
      setProblem(err);
      return;
    }
    const ok = await commit(
      [...currentDrafts, addDraft],
      addSeen || (concept.text ?? ""),
    );
    if (ok) {
      setAdding(false);
      setAddDraft({ id: "", name: "", intent: "" });
    }
  };

  const onEditKeyDown = (
    event: KeyboardEvent<HTMLInputElement>,
    onConfirm: () => void,
    onCancel: () => void,
  ) => {
    if (isComposingKey(event)) return;
    if (event.key === "Enter") {
      event.preventDefault();
      onConfirm();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    }
  };

  return (
    <div className="concept-endings-box">
      {!editable && (
        <p className="concept-note">
          endings
          にフォーム未対応の形式が含まれるため、ソース表示で直してください。
        </p>
      )}
      {!concept.endings_listed && !adding ? (
        <p className="concept-note">
          企画書に endings が書かれていないので、本文と照合していません。
          {editable && (
            <>
              {" "}
              <button
                type="button"
                className="btn btn-sm"
                disabled={busy}
                onClick={() => startAdd()}
              >
                ＋ エンディングを足す
              </button>
            </>
          )}
        </p>
      ) : (
        <>
          <div className="bible-table-wrap">
            <table className="bible-table concept-endings">
              <thead>
                <tr>
                  <th scope="col">名前 / ID</th>
                  <th scope="col">到達イメージ</th>
                  <th scope="col">本文</th>
                  {editable && <th scope="col">操作</th>}
                </tr>
              </thead>
              <tbody>
                {concept.endings.map((e, index) => {
                  const seenBefore = concept.endings
                    .slice(0, index)
                    .filter((prev) => prev.id === e.id).length;
                  const rowKey =
                    seenBefore === 0 ? e.id : `${e.id}#${seenBefore}`;
                  return editingId === e.id ? (
                    <tr key={rowKey} className="concept-ending-edit">
                      <td>
                        <div className="concept-ending-fields">
                          <input
                            type="text"
                            className="input mono"
                            aria-label="エンディング ID"
                            placeholder="id（英数字と_）"
                            value={editDraft.id}
                            disabled={busy}
                            onChange={(ev) =>
                              setEditDraft((d) => ({
                                ...d,
                                id: ev.target.value,
                              }))
                            }
                            onKeyDown={(ev) =>
                              onEditKeyDown(
                                ev,
                                () => void saveEdit(),
                                () => {
                                  setEditingId(null);
                                  setProblem(null);
                                },
                              )
                            }
                          />
                          <input
                            type="text"
                            className="input"
                            aria-label="エンディング名"
                            placeholder="表示名"
                            value={editDraft.name}
                            disabled={busy}
                            onChange={(ev) =>
                              setEditDraft((d) => ({
                                ...d,
                                name: ev.target.value,
                              }))
                            }
                            onKeyDown={(ev) =>
                              onEditKeyDown(
                                ev,
                                () => void saveEdit(),
                                () => {
                                  setEditingId(null);
                                  setProblem(null);
                                },
                              )
                            }
                          />
                        </div>
                      </td>
                      <td>
                        <input
                          type="text"
                          className="input"
                          aria-label="到達イメージ"
                          placeholder="どんな結末か（1行）"
                          value={editDraft.intent}
                          disabled={busy}
                          onChange={(ev) =>
                            setEditDraft((d) => ({
                              ...d,
                              intent: ev.target.value,
                            }))
                          }
                          onKeyDown={(ev) =>
                            onEditKeyDown(
                              ev,
                              () => void saveEdit(),
                              () => {
                                setEditingId(null);
                                setProblem(null);
                              },
                            )
                          }
                        />
                      </td>
                      <td className="t-caption t-3">編集中</td>
                      <td>
                        <div className="concept-ending-actions">
                          <button
                            type="button"
                            className="btn btn-sm btn-primary"
                            disabled={busy}
                            onClick={() => void saveEdit()}
                          >
                            保存
                          </button>
                          <button
                            type="button"
                            className="btn btn-sm"
                            disabled={busy}
                            onClick={() => {
                              setEditingId(null);
                              setProblem(null);
                            }}
                          >
                            キャンセル
                          </button>
                        </div>
                      </td>
                    </tr>
                  ) : (
                    <tr key={rowKey}>
                      <td className="concept-ending-name">
                        {e.name === "" ? e.id : e.name}
                        <span className="concept-ending-id">{e.id}</span>
                      </td>
                      <td className="concept-intent">{e.intent}</td>
                      <td>
                        {e.scenes.length === 0 ? (
                          <span className="concept-missing-scene">未作成</span>
                        ) : (
                          e.scenes.map((s) => (
                            <button
                              key={s.id}
                              type="button"
                              className="concept-scene"
                              title={s.title}
                              onClick={() => onOpenLocation(s.file, s.span[0])}
                            >
                              {s.id}
                            </button>
                          ))
                        )}
                      </td>
                      {editable && (
                        <td>
                          <div className="concept-ending-actions">
                            <button
                              type="button"
                              className="btn btn-sm"
                              disabled={rowActionsBlocked}
                              onClick={() => startEdit(index)}
                            >
                              編集
                            </button>
                            <button
                              type="button"
                              className="btn btn-sm"
                              aria-label={`${e.id} を上へ`}
                              title="上へ"
                              disabled={rowActionsBlocked || index === 0}
                              onClick={() => {
                                if (concept.text === null) return;
                                void commit(
                                  moveEnding(currentDrafts, index, -1),
                                  concept.text,
                                );
                              }}
                            >
                              ↑
                            </button>
                            <button
                              type="button"
                              className="btn btn-sm"
                              aria-label={`${e.id} を下へ`}
                              title="下へ"
                              disabled={
                                rowActionsBlocked ||
                                index === concept.endings.length - 1
                              }
                              onClick={() => {
                                if (concept.text === null) return;
                                void commit(
                                  moveEnding(currentDrafts, index, 1),
                                  concept.text,
                                );
                              }}
                            >
                              ↓
                            </button>
                            <button
                              type="button"
                              className="btn btn-sm btn-danger"
                              aria-label={`${e.id} を削除`}
                              disabled={rowActionsBlocked}
                              onClick={() => {
                                if (concept.text === null) return;
                                void commit(
                                  removeEnding(currentDrafts, index),
                                  concept.text,
                                );
                              }}
                            >
                              削除
                            </button>
                          </div>
                        </td>
                      )}
                    </tr>
                  );
                })}
                {adding && (
                  <tr className="concept-ending-edit">
                    <td>
                      <div className="concept-ending-fields">
                        <input
                          type="text"
                          className="input mono"
                          aria-label="新しいエンディング ID"
                          placeholder="例: true_end"
                          value={addDraft.id}
                          disabled={busy}
                          onChange={(ev) =>
                            setAddDraft((d) => ({ ...d, id: ev.target.value }))
                          }
                          onKeyDown={(ev) =>
                            onEditKeyDown(
                              ev,
                              () => void saveAdd(),
                              () => {
                                setAdding(false);
                                setProblem(null);
                              },
                            )
                          }
                        />
                        <input
                          type="text"
                          className="input"
                          aria-label="新しいエンディング名"
                          placeholder="表示名"
                          value={addDraft.name}
                          disabled={busy}
                          onChange={(ev) =>
                            setAddDraft((d) => ({
                              ...d,
                              name: ev.target.value,
                            }))
                          }
                          onKeyDown={(ev) =>
                            onEditKeyDown(
                              ev,
                              () => void saveAdd(),
                              () => {
                                setAdding(false);
                                setProblem(null);
                              },
                            )
                          }
                        />
                      </div>
                    </td>
                    <td>
                      <input
                        type="text"
                        className="input"
                        aria-label="新しい到達イメージ"
                        placeholder="どんな結末か（1行）"
                        value={addDraft.intent}
                        disabled={busy}
                        onChange={(ev) =>
                          setAddDraft((d) => ({
                            ...d,
                            intent: ev.target.value,
                          }))
                        }
                        onKeyDown={(ev) =>
                          onEditKeyDown(
                            ev,
                            () => void saveAdd(),
                            () => {
                              setAdding(false);
                              setProblem(null);
                            },
                          )
                        }
                      />
                    </td>
                    <td className="t-caption t-3">新規</td>
                    <td>
                      <div className="concept-ending-actions">
                        <button
                          type="button"
                          className="btn btn-sm btn-primary"
                          disabled={busy}
                          onClick={() => void saveAdd()}
                        >
                          追加
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm"
                          disabled={busy}
                          onClick={() => {
                            setAdding(false);
                            setProblem(null);
                          }}
                        >
                          キャンセル
                        </button>
                      </div>
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
          {editable && !adding && (
            <div className="concept-ending-bar">
              <button
                type="button"
                className="btn btn-sm"
                disabled={rowActionsBlocked}
                onClick={() => startAdd()}
              >
                ＋ エンディングを足す
              </button>
            </div>
          )}
        </>
      )}
      {problem !== null && <p className="idea-problem">{problem}</p>}
      {concept.unplanned.length > 0 && (
        <div className="concept-note concept-unplanned-list">
          <span>
            {concept.endings_listed
              ? "企画書に無いエンディング（本文だけにある）："
              : "本文にあるエンディング（企画書に endings が未設定のため照合対象外）："}
          </span>
          {concept.unplanned.map((u) => (
            <span key={u.id} className="concept-unplanned">
              <span className="mono">{u.id}</span>
              {u.scenes.map((s) => (
                <button
                  key={s.id}
                  type="button"
                  className="concept-scene"
                  onClick={() => onOpenLocation(s.file, s.span[0])}
                >
                  {s.id}
                </button>
              ))}
              {editable && (
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={rowActionsBlocked}
                  onClick={() => {
                    if (concept.text === null) return;
                    void commit(
                      [...currentDrafts, { id: u.id, name: u.id, intent: "" }],
                      concept.text,
                    );
                  }}
                >
                  企画書へ追加
                </button>
              )}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}
