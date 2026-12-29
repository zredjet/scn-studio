// AI 実行画面のキャラクター深掘り・見直し・影響確認ワークベンチ（T5-04、D097）。
// 作品単位の共有ストア（useCharacterDevStore）を介して設定DBと Undo・下書き・基準・差分を共有する。

import { useEffect, useMemo, useRef, useState } from "react";
import type { CharacterDevStore } from "../app/useCharacterDevStore.ts";
import {
  type CharacterDevAi,
  type CharacterDevDraft,
  CharacterDevPanel,
  type CharacterDevTab,
  type PartnerCharacter,
} from "../bible/CharacterDevPanel.tsx";
import { EMPTY_DIFFS, EMPTY_UNDO } from "../bible/characterDev.ts";
import { entryName, formFields } from "../bible/fields.ts";
import { BODY_KEY } from "../bible/origin.ts";
import { readBible } from "../core/api.ts";
import type {
  AiTask,
  BibleData,
  EntryFile,
  FieldAdoptItem,
  FieldDiffItem,
  SceneSummary,
} from "../core/types.ts";
import { proposalValueText } from "./fields.ts";
import { characterTabForTask, resolveTargetKey } from "./workbench.ts";

interface Props {
  readonly task: AiTask;
  readonly scenes: readonly SceneSummary[];
  readonly settingsVersion: number;
  readonly characterDev: CharacterDevAi;
  readonly store: CharacterDevStore;
  readonly onOpenLocation: (file: string, offset: number) => void;
  readonly onOpenEntry: (path: string) => void;
  readonly onOpenPlot: (target?: {
    readonly file: string | null;
    readonly route: string | null;
  }) => void;
}

export function CharacterWorkbench({
  task,
  scenes,
  settingsVersion,
  characterDev,
  store,
  onOpenLocation,
  onOpenEntry,
  onOpenPlot,
}: Props) {
  const [data, setData] = useState<BibleData | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [tab, setTab] = useState<CharacterDevTab>(() =>
    characterTabForTask(task),
  );
  const [focusTabSeq, setFocusTabSeq] = useState(0);
  const readSeqRef = useRef(0);

  // サイドバーで別のキャラ系タスクを選んだら対応するサブタブへ同期する（同じタブの別タスクでも同期）。
  const taskId = task.id;
  const taskTab = characterTabForTask(task);
  useEffect(() => {
    void taskId;
    setTab(taskTab);
  }, [taskId, taskTab]);

  // 設定DBの最新状態を読む（世代番号で古い応答を捨てる）。
  const syncFromBible = store.syncFromBible;
  useEffect(() => {
    void settingsVersion;
    const seq = ++readSeqRef.current;
    readBible()
      .then((next) => {
        if (seq !== readSeqRef.current) return;
        setData(next);
        setLoadError(null);
        syncFromBible(next);
      })
      .catch((e: unknown) => {
        if (seq === readSeqRef.current) setLoadError(String(e));
      });
  }, [settingsVersion, syncFromBible]);

  const characters = useMemo(
    () =>
      (data?.files ?? []).filter(
        (
          f,
        ): f is EntryFile & {
          readonly entry: NonNullable<EntryFile["entry"]>;
        } => f.entry !== null && f.entry.type_id === data?.character_type,
      ),
    [data],
  );

  const activePath = resolveTargetKey(characters, selectedPath, (f) => f.path);
  const activeFile =
    activePath === null
      ? null
      : (characters.find((f) => f.path === activePath) ?? null);
  const entry = activeFile?.entry ?? null;
  const entryText = activeFile?.text ?? null;

  const charType = useMemo(
    () => data?.types.find((t) => t.id === data.character_type) ?? null,
    [data],
  );
  const fields = useMemo(
    () =>
      entry === null ? [] : formFields(charType ?? undefined, entry).fields,
    [charType, entry],
  );
  const fieldLabels = useMemo(
    () =>
      Object.fromEntries([
        ...fields.map((f) => [f.key, f.label] as const),
        [BODY_KEY, "本文"],
      ]),
    [fields],
  );
  const otherCharacters = useMemo<readonly PartnerCharacter[]>(
    () =>
      characters
        .filter((f) => f.path !== activePath)
        .map((f) => ({
          id: f.entry.id,
          name: entryName(f.entry),
          path: f.path,
        })),
    [characters, activePath],
  );

  const adoptBatch = (
    items: readonly FieldAdoptItem[],
    adoptTaskId: string,
    model: string,
    undoLabel: string,
    options?: {
      readonly snapshotReason?: string | null;
      readonly overhaulSlotKeys?: readonly string[];
      readonly decisionKeys?: readonly string[];
    },
  ) => {
    if (entry === null || entryText === null) {
      return Promise.resolve({
        error: "キャラクターが選ばれていません",
        changedCount: 0,
        snapshotFile: null,
        snapshotProblem: null,
      });
    }
    // クリック時点で表示していたスナップショットを seen に固定する。
    const seen = entryText;
    return store.adoptBatch({
      entryPath: entry.path,
      seen,
      items,
      taskId: adoptTaskId,
      model,
      undoLabel,
      snapshotReason: options?.snapshotReason,
      overhaulSlotKeys: options?.overhaulSlotKeys,
      decisionKeys: options?.decisionKeys,
      onApplied: (nextBible) => {
        readSeqRef.current += 1;
        setData(nextBible);
      },
    });
  };

  const adoptItems = (
    items: readonly FieldAdoptItem[],
    adoptTaskId: string,
    model: string,
    decisionKeys?: readonly string[],
  ): Promise<string | null> =>
    adoptBatch(items, adoptTaskId, model, `AI案を採用（${items.length}項目）`, {
      decisionKeys,
    }).then((r) => r.error);

  const undoChanges = () => {
    if (entry === null) {
      return Promise.resolve({
        error: "キャラクターが選ばれていません",
        provenanceProblem: null,
      });
    }
    return store.undoChanges({
      entryPath: entry.path,
      onApplied: (nextBible) => {
        readSeqRef.current += 1;
        setData(nextBible);
      },
    });
  };

  const snapshot = (reason: string | null) => {
    if (entry === null) {
      return Promise.resolve({
        file: null,
        error: "キャラクターが選ばれていません",
        problem: null,
      });
    }
    return store.snapshot({
      entryPath: entry.path,
      reason,
    });
  };

  const openImpact = (
    fallbackDraft: CharacterDevDraft,
    dryRun?: {
      readonly diffs: readonly FieldDiffItem[];
      readonly label: string;
    },
  ) => {
    if (entry !== null) {
      store.setDryRun(entry.path, fallbackDraft, dryRun);
    }
    setTab("impact");
    setFocusTabSeq((n) => n + 1);
  };

  const openEntryPath = (targetPath: string): boolean => {
    const exists = data?.files.some((f) => f.path === targetPath) ?? false;
    if (!exists) return false;
    onOpenEntry(targetPath);
    return true;
  };

  if (loadError !== null) {
    return <p className="notice notice-warn">{loadError}</p>;
  }
  if (data === null) {
    return <p className="context-empty">設定DBを読み込んでいます…</p>;
  }
  if (characters.length === 0 || entry === null) {
    return (
      <div className="ai-workbench-empty">
        <p className="context-empty">
          キャラクターのエントリがありません。設定DBの画面でキャラクターを作成すると、ここから深掘り・見直し・影響確認を行えます。
        </p>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => onOpenEntry("")}
        >
          設定DBを開く
        </button>
      </div>
    );
  }

  const filledFields = fields
    .map((f) => ({
      key: f.key,
      label: f.label,
      value: entry.fields[f.key],
    }))
    .filter(
      (x) =>
        x.value !== undefined &&
        x.value !== null &&
        (typeof x.value !== "string" || x.value.trim() !== "") &&
        (!Array.isArray(x.value) || x.value.length > 0),
    );
  const lastAdopt = store.lastDiffByEntry[entry.path];
  const lastAdoptDiffs =
    lastAdopt !== undefined &&
    entryText !== null &&
    lastAdopt.postText === entryText
      ? lastAdopt.diffs
      : EMPTY_DIFFS;

  return (
    <div className="ai-workbench">
      <div className="ai-workbench-target">
        <label className="ai-scene-select">
          <span>対象のキャラクター</span>
          <select
            className="select"
            value={entry.path}
            onChange={(e) => setSelectedPath(e.target.value)}
          >
            {characters.map((f) => (
              <option key={f.path} value={f.path}>
                {entryName(f.entry)}（{f.entry.id}）
              </option>
            ))}
          </select>
        </label>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => onOpenEntry(entry.path)}
        >
          設定DBで開く
        </button>
      </div>

      <details className="ai-workbench-summary">
        <summary>
          現在の設定（{entryName(entry)} · 入力済み {filledFields.length}項目
          {entry.body.trim() !== "" ? "＋本文" : ""}）
        </summary>
        <dl className="kv ai-workbench-kv">
          {filledFields.map((f) => (
            <div key={f.key} className="kv-row">
              <dt>{f.label}</dt>
              <dd>{proposalValueText(f.value ?? null)}</dd>
            </div>
          ))}
          {entry.body.trim() !== "" && (
            <div className="kv-row">
              <dt>本文</dt>
              <dd>{entry.body}</dd>
            </div>
          )}
        </dl>
      </details>

      <div className="ai-workbench-panel">
        <CharacterDevPanel
          entry={entry}
          entryText={entryText}
          characterName={entryName(entry)}
          fields={fields}
          fieldLabels={fieldLabels}
          otherCharacters={otherCharacters}
          scenes={scenes}
          settingsVersion={settingsVersion}
          ai={characterDev}
          tab={tab}
          focusTabSeq={focusTabSeq}
          onTabChange={setTab}
          draftsByEntry={store.draftsByEntry}
          onPatchDraft={store.patchDraft}
          baselineText={store.baselineByEntry[entry.path] ?? null}
          undoStack={store.undoByEntry[entry.path] ?? EMPTY_UNDO}
          lastAdoptDiffs={lastAdoptDiffs}
          dryRun={store.dryRunByEntry[entry.path] ?? null}
          mutating={store.mutating}
          overhaulUnchecked={store.overhaulUnchecked}
          onToggleOverhaulUnchecked={store.toggleOverhaulUnchecked}
          overhaulModes={store.overhaulModes}
          onSetOverhaulMode={store.setOverhaulMode}
          onAdopt={adoptItems}
          onAdoptBatch={adoptBatch}
          onUndo={undoChanges}
          onSnapshot={snapshot}
          onOpenImpact={openImpact}
          onOpenLocation={onOpenLocation}
          onOpenEntryPath={openEntryPath}
          onOpenPlot={onOpenPlot}
        />
      </div>
    </div>
  );
}
