// キャラクター深掘りAI 第2段「見直し」サブタブ（T4-40、D096）：
// 方針転換の指示＋守る項目（制約）から関連項目を整合させた一括見直し案を生成し、
// 見直し前の設定をアイデアメモへ退避したうえで項目選択の一括採用と FileChange ベースの一括 Undo を行う。

import { useMemo, useRef, useState } from "react";
import { fieldLabel, proposalValueText } from "../ai/fields.ts";
import { QuickRun } from "../ai/QuickRun.tsx";
import { RefineBar } from "../ai/RefineBar.tsx";
import { fieldCandidatesRefineOptions } from "../ai/refineFormat.ts";
import type {
  Entry,
  FieldAdoptItem,
  FieldAdoptMode,
  FieldCandidate,
  FieldDef,
  FieldDiffItem,
  JsonValue,
} from "../core/types.ts";
import type {
  CharacterDevDraft,
  CharacterDevTask,
} from "./CharacterDevPanel.tsx";
import {
  adoptModeLabel,
  adoptModesForField,
  buildDryRunDiffs,
  buildOverhaulRequest,
  type EntryUndoRecord,
  isEmptyFieldValue,
  isFieldCompatibleWithType,
  valuesEqual,
} from "./characterDev.ts";
import { BODY_KEY } from "./origin.ts";

interface Props {
  readonly entry: Entry;
  readonly editableFields: readonly FieldDef[];
  readonly fieldMap: ReadonlyMap<string, FieldDef>;
  readonly fieldLabels: Readonly<Record<string, string>>;
  readonly task: CharacterDevTask;
  readonly draft: CharacterDevDraft;
  readonly onPatchDraft: (patch: Partial<CharacterDevDraft>) => void;
  readonly adoptBlockedReason: string | null;
  readonly mutating: boolean;
  readonly unchecked: ReadonlySet<string>;
  readonly onToggleUnchecked: (slotKey: string) => void;
  readonly modeOverrides: Readonly<Record<string, FieldAdoptMode>>;
  readonly onSetModeOverride: (slotKey: string, mode: FieldAdoptMode) => void;
  readonly undoStack: readonly EntryUndoRecord[];
  readonly onAdoptBatch: (
    items: readonly FieldAdoptItem[],
    task: string,
    model: string,
    undoLabel: string,
    options?: {
      readonly snapshotReason?: string | null;
      readonly overhaulSlotKeys?: readonly string[];
      readonly decisionKeys?: readonly string[];
    },
  ) => Promise<{
    readonly error: string | null;
    readonly changedCount: number;
    readonly snapshotFile: string | null;
    readonly snapshotProblem: string | null;
  }>;
  readonly onUndo: () => Promise<{
    readonly error: string | null;
    readonly provenanceProblem: string | null;
  }>;
  readonly onSnapshot: (reason: string | null) => Promise<{
    readonly file: string | null;
    readonly error: string | null;
    readonly problem: string | null;
  }>;
  readonly onOpenImpact: (dryRun?: {
    readonly diffs: readonly FieldDiffItem[];
    readonly label: string;
  }) => void;
  readonly onDismiss: (run: number) => void;
  readonly disabledReasonOf: (
    task: CharacterDevTask,
    extra: string | null,
  ) => string | null;
}

function currentValueOf(entry: Entry, key: string): JsonValue | undefined {
  return key === BODY_KEY ? entry.body : entry.fields[key];
}

export function CharacterOverhaulTab({
  entry,
  editableFields,
  fieldMap,
  fieldLabels,
  task,
  draft,
  onPatchDraft,
  adoptBlockedReason,
  mutating,
  unchecked,
  onToggleUnchecked,
  modeOverrides,
  onSetModeOverride,
  undoStack,
  onAdoptBatch,
  onUndo,
  onSnapshot,
  onOpenImpact,
  onDismiss,
  disabledReasonOf,
}: Props) {
  const [keepOpen, setKeepOpen] = useState(false);
  // 一時通知は対象エントリパスを紐づけ、処理中に別キャラへ切り替えても誤表示しない。
  const [statusError, setStatusError] = useState<{
    readonly entryPath: string;
    readonly text: string;
  } | null>(null);
  const [statusInfo, setStatusInfo] = useState<{
    readonly entryPath: string;
    readonly text: string;
  } | null>(null);
  const [postAdoptNotice, setPostAdoptNotice] = useState<{
    readonly entryPath: string;
    readonly count: number;
    readonly snapshotFile: string | null;
    readonly snapshotProblem: string | null;
  } | null>(null);
  const activeEntryRef = useRef(entry.path);
  activeEntryRef.current = entry.path;

  const validKeepKeys = useMemo(() => {
    const allowed = new Set<string>([
      ...editableFields.map((f) => f.key),
      BODY_KEY,
    ]);
    return draft.overhaulKeepKeys.filter((k) => allowed.has(k));
  }, [editableFields, draft.overhaulKeepKeys]);
  const keepKeySet = useMemo(() => new Set(validKeepKeys), [validKeepKeys]);

  const allEditableCount = editableFields.length + 1;
  const allKept = validKeepKeys.length >= allEditableCount;

  const overhaulReq = useMemo(
    () =>
      buildOverhaulRequest({
        entry: entry.path,
        direction: draft.overhaulDirection,
        keepKeys: validKeepKeys,
        count: draft.overhaulCount,
      }),
    [entry.path, draft.overhaulDirection, validKeepKeys, draft.overhaulCount],
  );
  const overhaulRunner = useMemo(
    () => task.runner(overhaulReq),
    [task, overhaulReq],
  );
  const { ok: overhaulOk, failed: overhaulFailed } = task.resultFor(entry.path);
  const candidates: readonly FieldCandidate[] =
    overhaulOk?.fieldCandidates ?? [];
  const staleResult =
    overhaulOk !== null &&
    overhaulOk.request !== undefined &&
    overhaulOk.request !== overhaulReq;

  const toggleKeepKey = (key: string) => {
    const next = validKeepKeys.includes(key)
      ? validKeepKeys.filter((k) => k !== key)
      : [...validKeepKeys, key];
    onPatchDraft({ overhaulKeepKeys: next });
  };

  const handleManualSnapshot = async () => {
    if (mutating) return;
    const targetPath = entry.path;
    setStatusError(null);
    setStatusInfo(null);
    const reason = draft.overhaulDirection.trim() || "見直し前の手動退避";
    const res = await onSnapshot(reason);
    if (activeEntryRef.current !== targetPath) return;
    if (res.error !== null) {
      setStatusError({ entryPath: targetPath, text: res.error });
    } else if (res.file !== null) {
      setStatusInfo({
        entryPath: targetPath,
        text:
          res.problem !== null
            ? `${res.file} に退避しました（注：${res.problem}）`
            : `今の設定を ${res.file}（状態：保留）に退避しました`,
      });
    }
  };

  const handleUndo = async () => {
    if (mutating || undoStack.length === 0) return;
    const targetPath = entry.path;
    setStatusError(null);
    setStatusInfo(null);
    const res = await onUndo();
    if (activeEntryRef.current !== targetPath) return;
    if (res.error !== null) {
      setStatusError({ entryPath: targetPath, text: res.error });
    } else {
      setPostAdoptNotice(null);
      setStatusInfo({
        entryPath: targetPath,
        text:
          res.provenanceProblem !== null
            ? `直前の変更を元に戻しましたが、出自の記録で警告がありました：${res.provenanceProblem}`
            : "直前の変更を元に戻しました（出自も復元済み）。",
      });
    }
  };

  const handleAdoptCandidate = async (
    run: number,
    candidateIndex: number,
    candidate: FieldCandidate,
    selectedItems: readonly FieldAdoptItem[],
    model: string,
  ) => {
    if (mutating || selectedItems.length === 0) return;
    const targetPath = entry.path;
    setStatusError(null);
    setStatusInfo(null);
    setPostAdoptNotice(null);

    const slotKeys = selectedItems.map(
      (item) => `${run}:${candidateIndex}:${item.key}`,
    );
    const label = `見直し一括採用（${candidate.label}・${selectedItems.length}項目）`;
    const result = await onAdoptBatch(
      selectedItems,
      task.id ?? "character_overhaul",
      model,
      label,
      {
        snapshotReason: draft.snapshotBeforeOverhaul
          ? draft.overhaulDirection.trim() || candidate.label
          : null,
        overhaulSlotKeys: slotKeys,
      },
    );
    if (activeEntryRef.current !== targetPath) return;
    const snapNote =
      result.snapshotFile !== null
        ? result.snapshotProblem !== null
          ? `（退避メモ ${result.snapshotFile} は残しています。注：${result.snapshotProblem}）`
          : `（退避メモ ${result.snapshotFile} は残しています）`
        : "";
    if (result.error !== null) {
      setStatusError({
        entryPath: targetPath,
        text: `${result.error}${snapNote}`,
      });
      return;
    }
    if (result.changedCount === 0) {
      setStatusInfo({
        entryPath: targetPath,
        text: `現在の値と同じだったため、変更はありませんでした。${snapNote}`,
      });
      return;
    }
    setPostAdoptNotice({
      entryPath: targetPath,
      count: result.changedCount,
      snapshotFile: result.snapshotFile,
      snapshotProblem: result.snapshotProblem,
    });
  };

  const topUndo = undoStack.at(-1) ?? null;
  const shownError =
    statusError !== null && statusError.entryPath === entry.path
      ? statusError.text
      : null;
  const shownInfo =
    statusInfo !== null && statusInfo.entryPath === entry.path
      ? statusInfo.text
      : null;
  const shownPostAdopt =
    postAdoptNotice !== null && postAdoptNotice.entryPath === entry.path
      ? postAdoptNotice
      : null;

  return (
    <section
      id="char-dev-panel-overhaul"
      role="tabpanel"
      aria-labelledby="char-dev-tab-overhaul"
      className="char-dev-body"
    >
      <p className="t-small t-2">
        方針転換の指示から関連項目を整合させた一括見直し案を作り、退避・項目選択の一括採用・一括取り消し（Undo）まで安全に行えます。
      </p>

      {/* 安全網バー：手動スナップショット退避 & セッション内一括 Undo */}
      <div className="char-dev-safety-bar">
        <button
          type="button"
          className="btn btn-sm"
          disabled={mutating || adoptBlockedReason !== null}
          title={adoptBlockedReason ?? undefined}
          onClick={() => void handleManualSnapshot()}
        >
          今の設定をメモへ退避
        </button>
        {topUndo !== null && (
          <button
            type="button"
            className="btn btn-sm"
            disabled={mutating || adoptBlockedReason !== null}
            title={
              adoptBlockedReason ??
              `${topUndo.label} を取り消す（残り ${undoStack.length}段）`
            }
            onClick={() => void handleUndo()}
          >
            直前を取り消す（Undo
            {undoStack.length > 1 ? ` · ${undoStack.length}` : ""}）
          </button>
        )}
      </div>

      {topUndo !== null && (
        <p className="t-caption t-2">
          取り消し可能：{topUndo.label}
          {topUndo.snapshotFile !== null
            ? `（退避：${topUndo.snapshotFile}）`
            : ""}
        </p>
      )}

      {shownError !== null && (
        <p className="notice notice-warn">{shownError}</p>
      )}
      {shownInfo !== null && <p className="notice">{shownInfo}</p>}

      {shownPostAdopt !== null && (
        <div className="char-dev-post-adopt">
          <p className="t-small">
            <strong>{shownPostAdopt.count}項目を一括採用しました。</strong>
            {shownPostAdopt.snapshotFile !== null && (
              <span>（退避：{shownPostAdopt.snapshotFile}）</span>
            )}
          </p>
          {shownPostAdopt.snapshotProblem !== null && (
            <p className="t-caption t-2">
              退避メモの出自記録で警告：{shownPostAdopt.snapshotProblem}
            </p>
          )}
          <div className="char-dev-post-adopt-actions">
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onOpenImpact()}
            >
              影響範囲をスキャン →
            </button>
            {topUndo !== null && (
              <button
                type="button"
                className="btn btn-sm"
                disabled={mutating || adoptBlockedReason !== null}
                onClick={() => void handleUndo()}
              >
                取り消す（Undo）
              </button>
            )}
          </div>
        </div>
      )}

      <label className="char-dev-field">
        <span>方針転換・大幅見直しの指示（必須）</span>
        <textarea
          rows={3}
          value={draft.overhaulDirection}
          placeholder="例：臆病な優等生から、過去の過ちを隠して皮肉を言う防衛的な人物へ路線変更する"
          onChange={(e) => onPatchDraft({ overhaulDirection: e.target.value })}
        />
      </label>

      <div className="char-dev-keep-box">
        <button
          type="button"
          className="btn btn-sm"
          aria-expanded={keepOpen}
          onClick={() => setKeepOpen((v) => !v)}
        >
          守る項目（変えない制約）
          {validKeepKeys.length > 0 ? `：${validKeepKeys.length}件` : ""}
        </button>
        {keepOpen && (
          <fieldset className="char-dev-key-picker">
            <legend className="t-caption t-2">守る項目を選ぶ</legend>
            <div className="char-dev-key-grid">
              {editableFields.map((f) => (
                <label key={f.key} className="char-dev-check">
                  <input
                    type="checkbox"
                    checked={keepKeySet.has(f.key)}
                    onChange={() => toggleKeepKey(f.key)}
                  />
                  <span>{f.label}</span>
                </label>
              ))}
              <label className="char-dev-check">
                <input
                  type="checkbox"
                  checked={keepKeySet.has(BODY_KEY)}
                  onChange={() => toggleKeepKey(BODY_KEY)}
                />
                <span>本文</span>
              </label>
            </div>
          </fieldset>
        )}
      </div>

      <div className="char-dev-row">
        <label className="char-dev-inline">
          <span>案の数</span>
          <select
            className="select"
            value={draft.overhaulCount}
            onChange={(e) =>
              onPatchDraft({ overhaulCount: Number(e.target.value) })
            }
          >
            {[1, 2, 3].map((n) => (
              <option key={n} value={n}>
                {n}案
              </option>
            ))}
          </select>
        </label>
        <QuickRun
          runner={overhaulRunner}
          scene={null}
          label="一括見直し案を作る"
          disabledReason={disabledReasonOf(
            task,
            draft.overhaulDirection.trim() === ""
              ? "方針転換の指示を入力します"
              : allKept
                ? "すべての項目が守る項目になっています"
                : null,
          )}
          requestKey={overhaulReq}
        />
      </div>

      {overhaulFailed !== null && (
        <div className="ai-result-head">
          <p className="notice notice-warn">{overhaulFailed.message}</p>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => onDismiss(overhaulFailed.run)}
          >
            閉じる
          </button>
        </div>
      )}

      {overhaulOk !== null && (
        <div className="char-dev-results">
          <div className="ai-result-head">
            <span className="t-small t-2">
              見直し案 {candidates.length}件 · {overhaulOk.tokens}
            </span>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onDismiss(overhaulOk.run)}
            >
              閉じる
            </button>
          </div>
          {staleResult && (
            <p className="notice">
              前回の条件で作った案です。守る項目に選んだ項目は採用対象から自動で除外しています。
            </p>
          )}
          {overhaulOk.unread.map((u, i) => (
            <p
              // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
              key={`${overhaulOk.run}-ou-${i}`}
              className="context-faint ai-prepared-note"
            >
              {u}
            </p>
          ))}
          {candidates.length === 0 && (
            <p className="context-empty">
              採用できる見直し案を読み取れませんでした。指示を変えて試してください。
            </p>
          )}
          {candidates.length > 0 && (
            <div className="char-dev-cards-grid">
              {candidates.map((cand, ci) => {
                // 現在の「守る項目」に入ったキーは案の再生成前でも採用対象・ドライランから必ず除外する。
                const selectable = cand.fields.filter((f) => {
                  if (keepKeySet.has(f.key)) return false;
                  const cur = currentValueOf(entry, f.key);
                  return (
                    isFieldCompatibleWithType(f.key, f.value, fieldMap) &&
                    !valuesEqual(cur, f.value)
                  );
                });
                const selectedItems: FieldAdoptItem[] = selectable
                  .filter(
                    (f) => !unchecked.has(`${overhaulOk.run}:${ci}:${f.key}`),
                  )
                  .map((f) => {
                    const slotKey = `${overhaulOk.run}:${ci}:${f.key}`;
                    const cur = currentValueOf(entry, f.key);
                    const modes = adoptModesForField(
                      f.key,
                      fieldMap.get(f.key),
                      cur,
                      f.value,
                    );
                    const preferred = modeOverrides[slotKey] ?? "replace";
                    const mode: FieldAdoptMode = modes.includes(preferred)
                      ? preferred
                      : (modes[0] ?? "replace");
                    return { key: f.key, value: f.value, mode };
                  });
                const dryRunDiffs = buildDryRunDiffs(selectedItems, (k) =>
                  currentValueOf(entry, k),
                );

                return (
                  <section
                    // biome-ignore lint/suspicious/noArrayIndexKey: 案は回の中で順序が変わらない
                    key={`${overhaulOk.run}-ov-${ci}`}
                    className="char-dev-candidate"
                  >
                    <header className="char-dev-candidate-head">
                      <strong className="char-dev-candidate-title">
                        {cand.label}
                      </strong>
                      <span className="t-caption t-2">
                        選択 {selectedItems.length}/{selectable.length}件
                      </span>
                    </header>
                    {cand.reason !== null && (
                      <p className="char-dev-reason">{cand.reason}</p>
                    )}
                    <div className="char-dev-fields">
                      {cand.fields.map((f) => {
                        const slotKey = `${overhaulOk.run}:${ci}:${f.key}`;
                        const cur = currentValueOf(entry, f.key);
                        const kept = keepKeySet.has(f.key);
                        const compatible = isFieldCompatibleWithType(
                          f.key,
                          f.value,
                          fieldMap,
                        );
                        const same = valuesEqual(cur, f.value);
                        const modes = adoptModesForField(
                          f.key,
                          fieldMap.get(f.key),
                          cur,
                          f.value,
                        );
                        const currentMode: FieldAdoptMode = modes.includes(
                          modeOverrides[slotKey] ?? "replace",
                        )
                          ? (modeOverrides[slotKey] ?? "replace")
                          : (modes[0] ?? "replace");
                        const isChecked =
                          !kept &&
                          compatible &&
                          !same &&
                          !unchecked.has(slotKey);
                        const label = fieldLabel(f.key, fieldLabels);

                        return (
                          <div key={f.key} className="ai-field-proposal">
                            <header>
                              <label className="char-dev-check">
                                <input
                                  type="checkbox"
                                  checked={isChecked}
                                  disabled={
                                    kept || !compatible || same || mutating
                                  }
                                  onChange={() => onToggleUnchecked(slotKey)}
                                />
                                <strong>{label}</strong>
                              </label>
                              {kept ? (
                                <span className="t-caption t-2">守る項目</span>
                              ) : !compatible ? (
                                <span className="t-caption t-2">
                                  現在の型と不一致
                                </span>
                              ) : same ? (
                                <span className="t-caption t-2">変更なし</span>
                              ) : (
                                modes.length > 1 && (
                                  <select
                                    className="select char-dev-mode-select"
                                    aria-label={`${label} の採用方法`}
                                    value={currentMode}
                                    disabled={!isChecked || mutating}
                                    onChange={(e) =>
                                      onSetModeOverride(
                                        slotKey,
                                        e.target.value as FieldAdoptMode,
                                      )
                                    }
                                  >
                                    {modes.map((m) => (
                                      <option key={m} value={m}>
                                        {adoptModeLabel(
                                          m,
                                          isEmptyFieldValue(cur),
                                        )}
                                      </option>
                                    ))}
                                  </select>
                                )
                              )}
                            </header>
                            <dl>
                              {!isEmptyFieldValue(cur) && (
                                <>
                                  <dt>今</dt>
                                  <dd>{proposalValueText(cur ?? null)}</dd>
                                </>
                              )}
                              <dt>案</dt>
                              <dd>{proposalValueText(f.value)}</dd>
                            </dl>
                          </div>
                        );
                      })}
                    </div>

                    <label className="char-dev-check char-dev-snapshot-opt">
                      <input
                        type="checkbox"
                        checked={draft.snapshotBeforeOverhaul}
                        disabled={mutating}
                        onChange={(e) =>
                          onPatchDraft({
                            snapshotBeforeOverhaul: e.target.checked,
                          })
                        }
                      />
                      <span>採用前に今の設定をアイデアメモへ退避する</span>
                    </label>

                    <div className="char-dev-overhaul-actions">
                      <button
                        type="button"
                        className="btn btn-primary btn-sm"
                        disabled={
                          mutating ||
                          adoptBlockedReason !== null ||
                          selectedItems.length === 0
                        }
                        title={adoptBlockedReason ?? undefined}
                        onClick={() =>
                          void handleAdoptCandidate(
                            overhaulOk.run,
                            ci,
                            cand,
                            selectedItems,
                            overhaulOk.model,
                          )
                        }
                      >
                        選んだ {selectedItems.length} 項目を一括採用
                      </button>
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={dryRunDiffs.length === 0}
                        onClick={() =>
                          onOpenImpact({
                            diffs: dryRunDiffs,
                            label: `見直し案「${cand.label}」の採用前チェック`,
                          })
                        }
                      >
                        採用前に影響を確認 →
                      </button>
                    </div>
                  </section>
                );
              })}
            </div>
          )}
          {candidates.length > 0 && (
            <RefineBar
              runner={task.runner(overhaulOk.request ?? overhaulReq)}
              scene={null}
              baseRequestKey={overhaulOk.request ?? overhaulReq}
              options={fieldCandidatesRefineOptions(candidates)}
              refineError={overhaulOk.refineError ?? null}
              disabledReason={disabledReasonOf(task, null)}
              placeholder="一言足して見直し案を作り直す（固定項目はそのまま維持されます）"
            />
          )}
        </div>
      )}
    </section>
  );
}
