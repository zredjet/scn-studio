// 影響確認（T4-41）の指摘カードから修正案を直接生成・比較・採用・Undo する引き出しパネル（T5-05、D098）。
// - `scene` 指摘：`impact_fix_scene`（diff）→ ProposalPanel で行差分比較・採用（未保存章は保存を促す）＋出自復元付き Undo
// - 他エントリ指摘：`character_overhaul`（field_candidates）→ 対象エントリの項目差分比較・採用（退避可）＋ undoId 厳密一致の Undo
// - `synopsis` 指摘：`plot_sync`（plot）→ 前後比較・adoptPlotDraft ＋ 出自復元付き Undo
// Undo 状態は作品共有ストア（impactUndoByFinding）に保持し、絞り込みやタブ切替でアンマウントされても失わない。

import { useEffect, useMemo, useState } from "react";
import { fieldLabel, proposalValueText } from "../ai/fields.ts";
import type { ProposalSet, RunResult, TaskRunner } from "../ai/model.ts";
import { ProposalPanel } from "../ai/ProposalPanel.tsx";
import { QuickRun } from "../ai/QuickRun.tsx";
import type {
  CharacterDevStore,
  ImpactFindingUndoState,
} from "../app/useCharacterDevStore.ts";
import { adoptPlotDraft, readBible, readSynopses } from "../core/api.ts";
import type {
  AiProposalView,
  BibleData,
  FieldAdoptItem,
  FieldAdoptMode,
  FieldCandidate,
  FieldDef,
  FieldDiffItem,
  FileChange,
  ImpactFinding,
  JsonValue,
  PriorFieldProvenance,
  PriorLineProvenance,
  Synopsis,
} from "../core/types.ts";
import {
  adoptModeLabel,
  adoptModesForField,
  buildImpactFixEntryRequest,
  buildImpactFixSceneRequest,
  buildImpactFixSynopsisRequest,
  type EntryUndoRecord,
  editableTypeFields,
  type ImpactFixKind,
  impactFixKindOf,
  isEmptyFieldValue,
  isFieldCompatibleWithType,
  mergeStoryUndoSteps,
  valuesEqual,
} from "./characterDev.ts";
import { entryName, formFields } from "./fields.ts";
import { BODY_KEY } from "./origin.ts";

/** 影響指摘からの修正案生成（実行・キャッシュ）のアダプタ。 */
export interface ImpactFixRunnerAi {
  readonly runner: (
    findingKey: string,
    kind: ImpactFixKind,
    request: string,
    scene: string | null,
  ) => TaskRunner;
  readonly resultFor: (findingKey: string) => {
    readonly ok: Extract<RunResult, { readonly kind: "ok" }> | null;
    readonly failed: Extract<RunResult, { readonly kind: "failed" }> | null;
  };
  readonly runningForOther: (findingKey: string) => boolean;
  readonly otherTaskRunning: (kind: ImpactFixKind) => boolean;
  readonly onDismiss: (findingKey: string, run: number) => void;
}

/** 影響指摘からの修正案の採用・Undo 操作（App から接続）。 */
export interface ImpactFixActions {
  readonly savedVersion: number;
  readonly plotVersion: number;
  readonly undoByEntry: Readonly<Record<string, readonly EntryUndoRecord[]>>;
  readonly impactUndoByFinding: Readonly<
    Record<string, ImpactFindingUndoState>
  >;
  readonly setImpactFindingUndo: CharacterDevStore["setImpactFindingUndo"];
  readonly onAdoptSceneProposals: (
    set: ProposalSet,
    views: readonly AiProposalView[],
    opts?: {
      readonly blockDirty?: boolean;
      readonly expectedFile?: string | null;
      readonly expectedScene?: string | null;
    },
  ) => Promise<{
    readonly message: string;
    readonly changes: readonly FileChange[];
    readonly priorLineProvenance: readonly PriorLineProvenance[];
  }>;
  readonly onUndoStoryChanges: (
    changes: readonly FileChange[],
    priorLineProvenance?: readonly PriorLineProvenance[],
    priorFieldProvenance?: readonly PriorFieldProvenance[],
  ) => Promise<string | null>;
  readonly onAdoptEntryBatch: (params: {
    readonly entryPath: string;
    readonly seen: string;
    readonly items: readonly FieldAdoptItem[];
    readonly taskId: string;
    readonly model: string;
    readonly undoLabel: string;
    readonly snapshotReason?: string | null;
    readonly onApplied?: (bible: BibleData) => void;
  }) => Promise<{
    readonly error: string | null;
    readonly changedCount: number;
    readonly undoId: number | null;
    readonly snapshotFile: string | null;
    readonly snapshotProblem: string | null;
  }>;
  readonly onUndoEntry: (
    entryPath: string,
    expectedUndoId?: number,
    onApplied?: (bible: BibleData) => void,
  ) => Promise<{
    readonly error: string | null;
    readonly provenanceProblem: string | null;
  }>;
  readonly onPlotWritten: () => void;
  readonly rejectedProposals: ReadonlyMap<string, ReadonlySet<number>>;
  readonly onToggleRejectProposal: (setId: string, index: number) => void;
  readonly onGoToProposal: (view: AiProposalView) => void;
}

export type ImpactFixAi = ImpactFixRunnerAi & ImpactFixActions;

interface Props {
  readonly findingKey: string;
  readonly finding: ImpactFinding;
  readonly sourceEntryPath: string;
  readonly sourceName: string;
  readonly activeDiffs: readonly FieldDiffItem[];
  readonly changeSummary: string;
  readonly fieldLabels: Readonly<Record<string, string>>;
  readonly settingsVersion: number;
  readonly staleScan?: boolean;
  readonly fixAi: ImpactFixAi;
}

function EntryFixResult({
  findingKey,
  fixRun,
  targetPath,
  model,
  candidates,
  unread,
  tokens,
  settingsVersion,
  entryUndo,
  canUndo,
  onSetEntryUndo,
  onAdoptEntryBatch,
  onUndoEntry,
  onDismiss,
}: {
  readonly findingKey: string;
  readonly fixRun: number;
  readonly targetPath: string;
  readonly model: string;
  readonly candidates: readonly FieldCandidate[];
  readonly unread: readonly string[];
  readonly tokens: string;
  readonly settingsVersion: number;
  readonly entryUndo: ImpactFindingUndoState["entryUndo"];
  readonly canUndo: boolean;
  readonly onSetEntryUndo: (
    findingKey: string,
    fixRun: number,
    next: ImpactFindingUndoState["entryUndo"],
  ) => void;
  readonly onAdoptEntryBatch: ImpactFixActions["onAdoptEntryBatch"];
  readonly onUndoEntry: ImpactFixActions["onUndoEntry"];
  readonly onDismiss: () => void;
}) {
  const [bible, setBible] = useState<BibleData | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadErr, setLoadErr] = useState<string | null>(null);
  const [unchecked, setUnchecked] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [modes, setModes] = useState<Readonly<Record<string, FieldAdoptMode>>>(
    {},
  );
  const [snapshotBefore, setSnapshotBefore] = useState(true);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void targetPath;
    void settingsVersion;
    let live = true;
    setLoading(true);
    readBible()
      .then((next) => {
        if (live) {
          setBible(next);
          setLoadErr(null);
        }
      })
      .catch((e: unknown) => {
        if (live) setLoadErr(String(e));
      })
      .finally(() => {
        if (live) setLoading(false);
      });
    return () => {
      live = false;
    };
  }, [targetPath, settingsVersion]);

  const targetFile = bible?.files.find((f) => f.path === targetPath) ?? null;
  const entry = targetFile?.entry ?? null;
  const entryText = targetFile?.text ?? null;
  const entryType =
    entry === null
      ? undefined
      : bible?.types.find((t) => t.id === entry.type_id);
  const fields = useMemo(
    () => (entry === null ? [] : formFields(entryType, entry).fields),
    [entryType, entry],
  );
  const fieldMap = useMemo(
    () =>
      new Map<string, FieldDef>(
        editableTypeFields(fields).map((f) => [f.key, f]),
      ),
    [fields],
  );
  const labels = useMemo(
    () =>
      Object.fromEntries([
        ...fields.map((f) => [f.key, f.label] as const),
        [BODY_KEY, "本文"],
      ]),
    [fields],
  );

  if (loadErr !== null) {
    return (
      <p className="notice notice-warn">対象エントリを読めません：{loadErr}</p>
    );
  }
  if (bible === null) {
    return <p className="t-caption t-2">対象エントリを読み込んでいます…</p>;
  }
  if (entry === null || entryText === null) {
    return (
      <p className="notice notice-warn">
        対象エントリ（{targetPath}）が見つからないため採用できません。
      </p>
    );
  }

  const adopted = entryUndo !== null;
  const adoptedKeySet = new Set(entryUndo?.adoptedKeys ?? []);

  const currentValueOf = (key: string): JsonValue | undefined =>
    key === BODY_KEY
      ? entry.body.trim() === ""
        ? undefined
        : entry.body
      : entry.fields[key];

  const candidate = candidates[0] ?? null;
  const validItems =
    candidate === null
      ? []
      : candidate.fields.filter(
          (f) =>
            !adoptedKeySet.has(f.key) &&
            isFieldCompatibleWithType(f.key, f.value, fieldMap) &&
            !valuesEqual(currentValueOf(f.key), f.value),
        );

  const selectedItems: FieldAdoptItem[] = validItems
    .filter((f) => !unchecked.has(f.key))
    .map((f) => {
      const def = fieldMap.get(f.key);
      const cur = currentValueOf(f.key);
      const allowed = adoptModesForField(f.key, def, cur, f.value);
      const chosen = modes[f.key];
      const mode: FieldAdoptMode =
        chosen !== undefined && allowed.includes(chosen)
          ? chosen
          : (allowed[0] ?? "replace");
      return { key: f.key, value: f.value, mode };
    });

  const handleAdopt = async () => {
    if (selectedItems.length === 0 || busy || loading) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await onAdoptEntryBatch({
        entryPath: entry.path,
        seen: entryText,
        items: selectedItems,
        taskId: "character_overhaul",
        model,
        undoLabel: `影響修正を採用（${entryName(entry)}・${selectedItems.length}項目）`,
        snapshotReason: snapshotBefore
          ? `影響修正の適用前退避（${entryName(entry)}）`
          : null,
        onApplied: (nextBible) => setBible(nextBible),
      });
      if (res.error !== null) {
        setError(res.error);
      } else {
        if (res.undoId !== null) {
          onSetEntryUndo(findingKey, fixRun, {
            entryPath: entry.path,
            undoId: res.undoId,
            adoptedKeys: [
              ...adoptedKeySet,
              ...selectedItems.map((item) => item.key),
            ],
          });
        }
        const parts = [
          `${entryName(entry)}へ ${res.changedCount}項目を採用しました`,
        ];
        if (res.snapshotFile !== null) {
          parts.push(`変更前を ${res.snapshotFile} に退避`);
        }
        if (res.snapshotProblem !== null) {
          parts.push(`注意：${res.snapshotProblem}`);
        }
        setNotice(parts.join(" · "));
      }
    } finally {
      setBusy(false);
    }
  };

  const handleUndo = async () => {
    if (busy || loading || entryUndo === null) return;
    setBusy(true);
    setError(null);
    try {
      const res = await onUndoEntry(entry.path, entryUndo.undoId, (nextBible) =>
        setBible(nextBible),
      );
      if (res.error !== null) {
        setError(res.error);
      } else {
        onSetEntryUndo(findingKey, fixRun, null);
        setNotice(
          res.provenanceProblem === null
            ? `${entryName(entry)}の変更を元に戻しました`
            : `${entryName(entry)}を元に戻しました（出自注意：${res.provenanceProblem}）`,
        );
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="impact-fix-drawer">
      <div className="ai-result-head">
        <span className="t-caption t-2">
          設定修正案（{entryName(entry)}）· {tokens}
        </span>
        {adopted && <span className="tag impact-fix-adopted">採用済み</span>}
        <button type="button" className="btn btn-sm" onClick={onDismiss}>
          閉じる
        </button>
      </div>
      {unread.map((u, i) => (
        <p
          // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
          key={`ef-u-${i}`}
          className="context-faint ai-prepared-note"
        >
          {u}
        </p>
      ))}
      {error !== null && <p className="notice notice-warn">{error}</p>}
      {notice !== null && <p className="notice">{notice}</p>}
      {candidate === null || validItems.length === 0 ? (
        <p className="t-caption t-2">
          {adopted
            ? "修正案をすべて適用済みです。"
            : "採用できる設定変更案はありませんでした。"}
        </p>
      ) : (
        <>
          {candidate.reason !== null && (
            <p className="t-caption t-2">{candidate.reason}</p>
          )}
          <ul className="char-dev-diff-list">
            {validItems.map((f) => {
              const cur = currentValueOf(f.key);
              const def = fieldMap.get(f.key);
              const allowed = adoptModesForField(f.key, def, cur, f.value);
              const currentMode =
                modes[f.key] !== undefined &&
                allowed.includes(modes[f.key] as FieldAdoptMode)
                  ? (modes[f.key] as FieldAdoptMode)
                  : (allowed[0] ?? "replace");
              return (
                <li key={f.key} className="char-dev-diff-item">
                  <div className="impact-fix-field-head">
                    <label className="char-dev-check">
                      <input
                        type="checkbox"
                        checked={!unchecked.has(f.key)}
                        onChange={() =>
                          setUnchecked((prev) => {
                            const next = new Set(prev);
                            if (next.has(f.key)) next.delete(f.key);
                            else next.add(f.key);
                            return next;
                          })
                        }
                      />
                      <strong>{fieldLabel(f.key, labels)}</strong>
                    </label>
                    {allowed.length > 1 && (
                      <select
                        className="select"
                        aria-label={`${fieldLabel(f.key, labels)}の採用方法`}
                        value={currentMode}
                        onChange={(e) =>
                          setModes((prev) => ({
                            ...prev,
                            [f.key]: e.target.value as FieldAdoptMode,
                          }))
                        }
                      >
                        {allowed.map((m) => (
                          <option key={m} value={m}>
                            {adoptModeLabel(m, isEmptyFieldValue(cur))}
                          </option>
                        ))}
                      </select>
                    )}
                  </div>
                  <dl>
                    <dt>前</dt>
                    <dd>
                      {cur === undefined
                        ? "（未設定）"
                        : proposalValueText(cur)}
                    </dd>
                    <dt>後</dt>
                    <dd>{proposalValueText(f.value)}</dd>
                  </dl>
                </li>
              );
            })}
          </ul>
          <label className="char-dev-check">
            <input
              type="checkbox"
              checked={snapshotBefore}
              onChange={(e) => setSnapshotBefore(e.target.checked)}
            />
            <span>採用前に変更前をアイデアメモへ退避する</span>
          </label>
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={busy || loading || selectedItems.length === 0}
              onClick={() => void handleAdopt()}
            >
              対象エントリへ採用（{selectedItems.length}項目）
            </button>
            {canUndo && (
              <button
                type="button"
                className="btn btn-sm"
                disabled={busy || loading}
                onClick={() => void handleUndo()}
              >
                元に戻す
              </button>
            )}
          </div>
        </>
      )}
      {canUndo && (candidate === null || validItems.length === 0) && (
        <div className="ai-actions">
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy || loading}
            onClick={() => void handleUndo()}
          >
            元に戻す
          </button>
        </div>
      )}
    </div>
  );
}

function SynopsisFixResult({
  findingKey,
  fixRun,
  targetFile,
  targetRoute,
  draftBody,
  model,
  unread,
  tokens,
  plotVersion,
  synopsisUndo,
  onSetSynopsisUndo,
  onUndoStoryChanges,
  onPlotWritten,
  onDismiss,
}: {
  readonly findingKey: string;
  readonly fixRun: number;
  readonly targetFile: string;
  readonly targetRoute: string | null;
  readonly draftBody: string | null;
  readonly model: string;
  readonly unread: readonly string[];
  readonly tokens: string;
  readonly plotVersion: number;
  readonly synopsisUndo: ImpactFindingUndoState["synopsisUndo"];
  readonly onSetSynopsisUndo: (
    findingKey: string,
    fixRun: number,
    next: ImpactFindingUndoState["synopsisUndo"],
  ) => void;
  readonly onUndoStoryChanges: ImpactFixActions["onUndoStoryChanges"];
  readonly onPlotWritten: () => void;
  readonly onDismiss: () => void;
}) {
  const [synopsis, setSynopsis] = useState<Synopsis | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadErr, setLoadErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [reloadSeq, setReloadSeq] = useState(0);

  useEffect(() => {
    void plotVersion;
    void reloadSeq;
    let live = true;
    setLoading(true);
    readSynopses()
      .then((list) => {
        if (!live) return;
        // 指摘されたあらすじファイル（targetFile）に厳密一致させる（不在時に別ルートなしあらすじへ誤接続しない）。
        const found = list.synopses.find((s) => s.file === targetFile) ?? null;
        setSynopsis(found);
        setLoadErr(null);
      })
      .catch((e: unknown) => {
        if (live) setLoadErr(String(e));
      })
      .finally(() => {
        if (live) setLoading(false);
      });
    return () => {
      live = false;
    };
  }, [targetFile, plotVersion, reloadSeq]);

  const handleAdopt = async () => {
    if (draftBody === null || busy || loading || loadErr !== null) return;
    if (synopsis === null) {
      setError(
        `対象のあらすじファイル（${targetFile}）が見つからないため採用できません。`,
      );
      return;
    }
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const res = await adoptPlotDraft(
        targetRoute,
        synopsis.file,
        synopsis.text,
        draftBody,
        "plot_sync",
        model,
      );
      if (res.kind === "conflict") {
        setReloadSeq((n) => n + 1);
        setError(
          "あらすじが外部で変更されていたため採用を止め、最新の中身を読み込みました。",
        );
      } else {
        onSetSynopsisUndo(findingKey, fixRun, {
          changes: [{ path: res.file, before: res.before, after: res.text }],
          priorFieldProvenance:
            res.prior_provenance != null ? [res.prior_provenance] : [],
        });
        setReloadSeq((n) => n + 1);
        onPlotWritten();
        setNotice(`${res.file} へ採用しました`);
      }
    } catch (e: unknown) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleUndo = async () => {
    if (synopsisUndo === null || synopsisUndo.changes.length === 0 || busy)
      return;
    setBusy(true);
    setError(null);
    try {
      const err = await onUndoStoryChanges(
        synopsisUndo.changes,
        undefined,
        synopsisUndo.priorFieldProvenance,
      );
      if (err !== null) {
        setError(err);
      } else {
        onSetSynopsisUndo(findingKey, fixRun, null);
        setReloadSeq((n) => n + 1);
        onPlotWritten();
        setNotice("あらすじの変更を元に戻しました");
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="impact-fix-drawer">
      <div className="ai-result-head">
        <span className="t-caption t-2">
          あらすじ修正案（{targetRoute ?? "共通"}）· {tokens}
        </span>
        {synopsisUndo !== null && (
          <span className="tag impact-fix-adopted">採用済み</span>
        )}
        <button type="button" className="btn btn-sm" onClick={onDismiss}>
          閉じる
        </button>
      </div>
      {unread.map((u, i) => (
        <p
          // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
          key={`sf-u-${i}`}
          className="context-faint ai-prepared-note"
        >
          {u}
        </p>
      ))}
      {loadErr !== null && <p className="notice notice-warn">{loadErr}</p>}
      {error !== null && <p className="notice notice-warn">{error}</p>}
      {notice !== null && <p className="notice">{notice}</p>}
      {loading && synopsis === null ? (
        <p className="t-caption t-2">あらすじを読み込んでいます…</p>
      ) : draftBody === null || draftBody.trim() === "" ? (
        <p className="t-caption t-2">
          あらすじの修正案を読み取れませんでした。
        </p>
      ) : (
        <>
          <div className="char-dev-diff-item impact-fix-synopsis">
            <dl>
              <dt>今のあらすじ</dt>
              <dd>{synopsis?.body.trim() ? synopsis.body : "（未作成）"}</dd>
              <dt>修正案</dt>
              <dd>{draftBody}</dd>
            </dl>
          </div>
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={
                busy ||
                loading ||
                loadErr !== null ||
                synopsis === null ||
                synopsis.body.trim() === draftBody.trim()
              }
              onClick={() => void handleAdopt()}
            >
              あらすじへ採用
            </button>
            {synopsisUndo !== null && (
              <button
                type="button"
                className="btn btn-sm"
                disabled={busy || loading}
                onClick={() => void handleUndo()}
              >
                元に戻す
              </button>
            )}
          </div>
        </>
      )}
    </div>
  );
}

export function ImpactFixDrawer({
  findingKey,
  finding,
  sourceEntryPath,
  sourceName,
  activeDiffs,
  changeSummary,
  fieldLabels,
  settingsVersion,
  staleScan = false,
  fixAi,
}: Props) {
  const fixKind = impactFixKindOf(finding);
  const [sceneUndoNotice, setSceneUndoNotice] = useState<string | null>(null);
  const [sceneUndoBusy, setSceneUndoBusy] = useState(false);

  const request = useMemo(() => {
    if (fixKind === "scene") {
      return buildImpactFixSceneRequest({
        entry: sourceEntryPath,
        diffs: activeDiffs,
        changeSummary,
        finding,
      });
    }
    if (fixKind === "entry") {
      return buildImpactFixEntryRequest({
        sourceEntry: sourceEntryPath,
        sourceName,
        diffs: activeDiffs,
        changeSummary,
        finding,
      });
    }
    if (fixKind === "synopsis") {
      return buildImpactFixSynopsisRequest({
        sourceName,
        diffs: activeDiffs,
        changeSummary,
        finding,
        fieldLabels,
      });
    }
    return "";
  }, [
    fixKind,
    sourceEntryPath,
    sourceName,
    activeDiffs,
    changeSummary,
    finding,
    fieldLabels,
  ]);

  const { ok: fixOk, failed: fixFailed } = fixAi.resultFor(findingKey);
  const fixRun = fixOk?.run ?? null;
  const persistedUndo = fixAi.impactUndoByFinding[findingKey];
  const currentUndo =
    persistedUndo !== undefined &&
    fixRun !== null &&
    persistedUndo.run === fixRun
      ? persistedUndo
      : undefined;
  const sceneSteps = currentUndo?.sceneSteps ?? [];

  useEffect(() => {
    void fixRun;
    setSceneUndoNotice(null);
  }, [fixRun]);

  if (fixKind === null) {
    return (
      <span className="t-caption t-3">
        対象が未解決のため修正案を直接作れません
      </span>
    );
  }

  const targetScene = fixKind === "scene" ? finding.target_id : null;
  const runner = fixAi.runner(findingKey, fixKind, request, targetScene);
  const disabledReason = staleScan
    ? "前回のスキャン結果のため、先に影響範囲を再スキャンしてください"
    : fixAi.runningForOther(findingKey)
      ? "別の指摘の修正案を作成しています"
      : fixAi.otherTaskRunning(fixKind)
        ? "ほかの AI タスクを実行しています"
        : null;

  const proposalSet: ProposalSet | null =
    fixKind === "scene" && fixOk !== null
      ? {
          id: `impact-fix-${findingKey}-${fixOk.run}`,
          label: `影響修正：${finding.target_label}`,
          task: "impact_fix_scene",
          model: fixOk.model,
          proposals: fixOk.proposals,
        }
      : null;

  const handleAdoptScene = async (
    set: ProposalSet,
    views: readonly AiProposalView[],
  ): Promise<string> => {
    setSceneUndoNotice(null);
    const res = await fixAi.onAdoptSceneProposals(set, views, {
      blockDirty: true,
      expectedFile: finding.file,
      expectedScene: finding.target_id,
    });
    if (res.changes.length > 0 && fixRun !== null) {
      fixAi.setImpactFindingUndo(findingKey, (prev) => {
        const base =
          prev !== undefined && prev.run === fixRun
            ? prev
            : {
                run: fixRun,
                sceneSteps: [],
                entryUndo: null,
                synopsisUndo: null,
              };
        return {
          ...base,
          sceneSteps: [
            ...base.sceneSteps,
            {
              changes: res.changes,
              priorLineProvenance: res.priorLineProvenance,
            },
          ],
        };
      });
    }
    return res.message;
  };

  const handleUndoScene = async () => {
    if (sceneSteps.length === 0 || sceneUndoBusy || fixRun === null) return;
    setSceneUndoBusy(true);
    setSceneUndoNotice(null);
    try {
      const merged = mergeStoryUndoSteps(sceneSteps);
      const err = await fixAi.onUndoStoryChanges(
        merged.changes,
        merged.priorLineProvenance,
      );
      if (err !== null) {
        setSceneUndoNotice(err);
      } else {
        fixAi.setImpactFindingUndo(findingKey, (prev) => {
          if (prev === undefined || prev.run !== fixRun) return prev;
          const next = { ...prev, sceneSteps: [] };
          return next.entryUndo === null && next.synopsisUndo === null
            ? undefined
            : next;
        });
        setSceneUndoNotice("シーンの変更を元に戻しました");
      }
    } finally {
      setSceneUndoBusy(false);
    }
  };

  const handleSetEntryUndo = (
    key: string,
    run: number,
    next: ImpactFindingUndoState["entryUndo"],
  ) => {
    fixAi.setImpactFindingUndo(key, (prev) => {
      const base =
        prev !== undefined && prev.run === run
          ? prev
          : { run, sceneSteps: [], entryUndo: null, synopsisUndo: null };
      const updated = { ...base, entryUndo: next };
      return updated.sceneSteps.length === 0 &&
        updated.entryUndo === null &&
        updated.synopsisUndo === null
        ? undefined
        : updated;
    });
  };

  const handleSetSynopsisUndo = (
    key: string,
    run: number,
    next: ImpactFindingUndoState["synopsisUndo"],
  ) => {
    fixAi.setImpactFindingUndo(key, (prev) => {
      const base =
        prev !== undefined && prev.run === run
          ? prev
          : { run, sceneSteps: [], entryUndo: null, synopsisUndo: null };
      const updated = { ...base, synopsisUndo: next };
      return updated.sceneSteps.length === 0 &&
        updated.entryUndo === null &&
        updated.synopsisUndo === null
        ? undefined
        : updated;
    });
  };

  const entryUndo = currentUndo?.entryUndo ?? null;
  const canUndoEntry =
    entryUndo !== null &&
    fixAi.undoByEntry[entryUndo.entryPath]?.at(-1)?.id === entryUndo.undoId;

  return (
    <div className="impact-fix-wrap">
      <QuickRun
        runner={runner}
        scene={targetScene}
        label={fixOk === null ? "修正案を作る" : "修正案を作り直す"}
        disabledReason={disabledReason}
        requestKey={request}
      />
      {fixFailed !== null && (
        <div className="ai-result-head">
          <p className="notice notice-warn">{fixFailed.message}</p>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => fixAi.onDismiss(findingKey, fixFailed.run)}
          >
            閉じる
          </button>
        </div>
      )}
      {fixOk !== null && fixKind === "scene" && proposalSet !== null && (
        <div className="impact-fix-drawer">
          <div className="ai-result-head">
            <span className="t-caption t-2">
              シーン修正案（{finding.target_label}）· {fixOk.tokens}
            </span>
            {sceneSteps.length > 0 && (
              <span className="tag impact-fix-adopted">採用済み</span>
            )}
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => fixAi.onDismiss(findingKey, fixOk.run)}
            >
              閉じる
            </button>
          </div>
          {fixOk.unread.map((u, i) => (
            <p
              // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
              key={`${fixOk.run}-sc-u-${i}`}
              className="context-faint ai-prepared-note"
            >
              {u}
            </p>
          ))}
          {sceneUndoNotice !== null && (
            <p className="notice">{sceneUndoNotice}</p>
          )}
          <ProposalPanel
            set={proposalSet}
            version={fixAi.savedVersion}
            onAdopt={handleAdoptScene}
            onGoTo={fixAi.onGoToProposal}
            rejected={fixAi.rejectedProposals.get(proposalSet.id) ?? new Set()}
            onToggleReject={fixAi.onToggleRejectProposal}
          />
          {sceneSteps.length > 0 && (
            <div className="ai-actions">
              <button
                type="button"
                className="btn btn-sm"
                disabled={sceneUndoBusy}
                onClick={() => void handleUndoScene()}
              >
                シーンの変更を元に戻す
              </button>
            </div>
          )}
        </div>
      )}
      {fixOk !== null && fixKind === "entry" && finding.file !== null && (
        <EntryFixResult
          key={fixOk.run}
          findingKey={findingKey}
          fixRun={fixOk.run}
          targetPath={finding.file}
          model={fixOk.model}
          candidates={fixOk.fieldCandidates ?? []}
          unread={fixOk.unread}
          tokens={fixOk.tokens}
          settingsVersion={settingsVersion}
          entryUndo={entryUndo}
          canUndo={canUndoEntry}
          onSetEntryUndo={handleSetEntryUndo}
          onAdoptEntryBatch={fixAi.onAdoptEntryBatch}
          onUndoEntry={fixAi.onUndoEntry}
          onDismiss={() => fixAi.onDismiss(findingKey, fixOk.run)}
        />
      )}
      {fixOk !== null && fixKind === "synopsis" && finding.file !== null && (
        <SynopsisFixResult
          key={fixOk.run}
          findingKey={findingKey}
          fixRun={fixOk.run}
          targetFile={finding.file}
          targetRoute={finding.target_id}
          draftBody={
            fixOk.plotDraft?.kind === "proposed"
              ? fixOk.plotDraft.proposed
              : null
          }
          model={fixOk.model}
          unread={fixOk.unread}
          tokens={fixOk.tokens}
          plotVersion={fixAi.plotVersion}
          synopsisUndo={currentUndo?.synopsisUndo ?? null}
          onSetSynopsisUndo={handleSetSynopsisUndo}
          onUndoStoryChanges={fixAi.onUndoStoryChanges}
          onPlotWritten={fixAi.onPlotWritten}
          onDismiss={() => fixAi.onDismiss(findingKey, fixOk.run)}
        />
      )}
    </div>
  );
}
