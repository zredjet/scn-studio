// 設定DBのキャラクター画面の「キャラ深掘りAI」（T4-39、D095）：
// 1. 観点別・項目別の複数案出し（既存値がある項目にも別解釈・深掘り案を出せる）
// 2. キャラへの問い返し → ラフ回答から関連項目の更新案を生成する1往復フロー
// 3. 試し掛け合い（5〜10行）→ 口調・口癖への反映案抽出＆アイデアメモ保存
// 重い独自チャットDBは持たず、案・質問・回答下書き・掛け合いは画面メモリ上の一時状態とする。

import {
  type KeyboardEvent,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { fieldLabel, proposalFolded, proposalValueText } from "../ai/fields.ts";
import type { RunResult, TaskRunner } from "../ai/model.ts";
import { QuickRun } from "../ai/QuickRun.tsx";
import { RefineBar } from "../ai/RefineBar.tsx";
import {
  dialogueRefineOptions,
  fieldCandidatesRefineOptions,
} from "../ai/refineFormat.ts";
import type {
  Entry,
  FieldAdoptItem,
  FieldAdoptMode,
  FieldCandidate,
  FieldDef,
  FieldDiffItem,
  IdeaCandidate,
  JsonValue,
  SceneSummary,
} from "../core/types.ts";
import { CharacterImpactTab } from "./CharacterImpactTab.tsx";
import { CharacterOverhaulTab } from "./CharacterOverhaulTab.tsx";
import {
  adoptModeLabel,
  adoptModesForField,
  availableAspects,
  buildAnswersRequest,
  buildCandidatesRequest,
  buildDialogueReflectRequest,
  buildDialogueRequest,
  buildQuestionsRequest,
  candidateFieldKey,
  DIALOGUE_REFLECT_KEYS,
  DIALOGUE_TOPICS,
  defaultBatchAdoptMode,
  dialogueToIdea,
  type EntryUndoRecord,
  editableTypeFields,
  isEmptyFieldValue,
  isFieldCompatibleWithType,
  isListSubset,
  type PartnerRef,
  parseDialogueReflectSource,
  parseDialogueRequestMeta,
  pendingCandidateFields,
  questionToIdea,
  RELATIONSHIP_REFLECT_KEYS,
  relationshipCharactersOf,
  requestKind,
  resolveAspectKeys,
  supportsDialogue,
  valuesEqual,
} from "./characterDev.ts";
import type { ImpactFixAi } from "./ImpactFixDrawer.tsx";
import { BODY_KEY } from "./origin.ts";

/** キャラ深掘りAIのサブタブ種別（第1段〜第3段）。 */
export type CharacterDevTab =
  | "candidates"
  | "questions"
  | "dialogue"
  | "overhaul"
  | "impact";

/** エントリごとの入力下書き（タブや別エントリへ移っても失わないよう親の BibleScreen が保持する）。 */
export interface CharacterDevDraft {
  readonly aspectId: string;
  readonly customKeys: readonly string[];
  readonly direction: string;
  readonly count: number;
  readonly focus: string;
  readonly answers: Readonly<Record<string, string>>;
  readonly memo: string;
  readonly partner: string;
  readonly customPartner: string;
  readonly topic: string;
  readonly overhaulDirection: string;
  readonly overhaulKeepKeys: readonly string[];
  readonly overhaulCount: number;
  readonly snapshotBeforeOverhaul: boolean;
  readonly impactSource: "recent" | "dry_run" | "manual";
  readonly impactSummary: string;
  readonly impactFocus: string;
}

/** キャラ深掘りAIで使う1つのタスク。 */
export interface CharacterDevTask {
  readonly id: string | null;
  readonly runner: (request: string) => TaskRunner;
  /** このエントリに対する最後の成功結果と直近の失敗（別キャラ実行や再実行失敗で前の成功を消さない）。 */
  readonly resultFor: (entryPath: string) => {
    readonly ok: Extract<RunResult, { readonly kind: "ok" }> | null;
    readonly failed: Extract<RunResult, { readonly kind: "failed" }> | null;
  };
  readonly runningForOtherEntry: (entryPath: string) => boolean;
  readonly otherTaskRunning: boolean;
}

/** 設定DBのキャラクター画面へ渡す「キャラ深掘りAI」の束。 */
export interface CharacterDevAi {
  readonly candidates: CharacterDevTask;
  readonly questions: CharacterDevTask;
  readonly fromAnswers: CharacterDevTask;
  readonly dialogue: CharacterDevTask;
  readonly dialogueReflect: CharacterDevTask;
  readonly overhaul: CharacterDevTask;
  readonly impactScan: CharacterDevTask;
  /** 影響確認の指摘カードから修正案を生成・採用・Undo する接続（T5-05）。 */
  readonly impactFix?: ImpactFixAi;
  readonly decisions: ReadonlyMap<string, "adopted" | "rejected">;
  readonly savedKeys: ReadonlySet<string>;
  readonly onMarkDecision: (
    run: number,
    candidateIndex: number,
    items: readonly { readonly key: string; readonly mode: FieldAdoptMode }[],
    decision: "adopted" | "rejected",
  ) => void;
  readonly onResetDecision: (decisionKey: string) => void;
  readonly onResetDecisions: (decisionKeys: readonly string[]) => void;
  readonly onDismiss: (run: number) => void;
  readonly onSaveIdea: (
    memoKey: string,
    candidate: IdeaCandidate,
    task: string,
    model: string,
  ) => Promise<{ readonly saved: boolean; readonly problem: string | null }>;
}

/** 相手キャラの候補1人。 */
export type PartnerCharacter = PartnerRef;

interface Props {
  readonly entry: Entry;
  readonly entryText: string | null;
  readonly characterName: string;
  /** 作品のキャラクター型ID（既定 `"character"`。T5-06）。 */
  readonly characterType?: string;
  /** 対象エントリの型表示名（例：`キャラクター`・`伏線`・`関係`）。 */
  readonly typeName?: string;
  readonly fields: readonly FieldDef[];
  readonly fieldLabels: Readonly<Record<string, string>>;
  readonly otherCharacters: readonly PartnerCharacter[];
  readonly scenes: readonly SceneSummary[];
  readonly settingsVersion: number;
  readonly ai: CharacterDevAi;
  /** 現在のサブタブ（親で保持）。 */
  readonly tab: CharacterDevTab;
  /** プログラム遷移時にアクティブなタブへキーボードフォーカスを移す連番。 */
  readonly focusTabSeq: number;
  readonly onTabChange: (tab: CharacterDevTab) => void;
  /** エントリごとの入力下書き（親で保持）。 */
  readonly draftsByEntry: Readonly<Record<string, CharacterDevDraft>>;
  readonly onPatchDraft: (
    entryPath: string,
    fallback: CharacterDevDraft,
    patch: Partial<CharacterDevDraft>,
  ) => void;
  /** ソース表示に未保存の変更があるなど、採用を止める理由。 */
  readonly adoptBlockedReason?: string | null;
  /** セッション内でこのエントリを開いたときの基準ファイル全文（第3段の手編集差分用）。 */
  readonly baselineText: string | null;
  /** このエントリのセッション内一括 Undo スタック（第2段）。 */
  readonly undoStack: readonly EntryUndoRecord[];
  /** 直近の一括採用による設定差分（第3段）。 */
  readonly lastAdoptDiffs: readonly FieldDiffItem[];
  /** 見直しタブから渡された採用前チェック用のドライラン差分（第3段）。 */
  readonly dryRun: {
    readonly diffs: readonly FieldDiffItem[];
    readonly label: string;
  } | null;
  /** 退避・採用・Undo の実行中ロック（親で保持）。 */
  readonly mutating: boolean;
  /** 見直しタブのチェック選択・採用モード（親で保持し影響確認タブとの往復で失わない）。 */
  readonly overhaulUnchecked: ReadonlySet<string>;
  readonly onToggleOverhaulUnchecked: (slotKey: string) => void;
  readonly overhaulModes: Readonly<Record<string, FieldAdoptMode>>;
  readonly onSetOverhaulMode: (slotKey: string, mode: FieldAdoptMode) => void;
  /** 1項目または複数項目をまとめて採用する（誤りの文を返す）。 */
  readonly onAdopt: (
    items: readonly FieldAdoptItem[],
    task: string,
    model: string,
    decisionKeys?: readonly string[],
  ) => Promise<string | null>;
  /** 見直し案の複数項目を一括採用し、Undo スタックと差分を記録する（第2段）。 */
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
  /** 直前の一括採用を取り消す（第2段）。 */
  readonly onUndo: () => Promise<{
    readonly error: string | null;
    readonly provenanceProblem: string | null;
  }>;
  /** 現在の設定をアイデアメモ（状態：保留）へ退避する（第2段）。 */
  readonly onSnapshot: (reason: string | null) => Promise<{
    readonly file: string | null;
    readonly error: string | null;
    readonly problem: string | null;
  }>;
  /** 影響確認タブへ移動する（ドライラン差分があれば添える）。 */
  readonly onOpenImpact: (
    fallbackDraft: CharacterDevDraft,
    dryRun?: {
      readonly diffs: readonly FieldDiffItem[];
      readonly label: string;
    },
  ) => void;
  readonly onOpenLocation: (file: string, offset: number) => void;
  readonly onOpenEntryPath: (path: string) => boolean;
  readonly onOpenPlot?: (target?: {
    readonly file: string | null;
    readonly route: string | null;
  }) => void;
}

const SOLO_PARTNER = "__solo__";
const CUSTOM_PARTNER = "__custom__";
const SUBTABS: readonly (readonly [CharacterDevTab, string])[] = [
  ["candidates", "案出し"],
  ["questions", "問い返し"],
  ["dialogue", "掛け合い"],
  ["overhaul", "見直し"],
  ["impact", "影響確認"],
];

function defaultEntryDraft(
  firstAspectId: string,
  firstPartnerPath: string,
): CharacterDevDraft {
  return {
    aspectId: firstAspectId,
    customKeys: [],
    direction: "",
    count: 3,
    focus: "",
    answers: {},
    memo: "",
    partner: firstPartnerPath,
    customPartner: "",
    topic: "",
    overhaulDirection: "",
    overhaulKeepKeys: [],
    overhaulCount: 1,
    snapshotBeforeOverhaul: true,
    impactSource: "recent",
    impactSummary: "",
    impactFocus: "",
  };
}

function taskDisabledReason(
  task: CharacterDevTask,
  entryPath: string,
  extraReason: string | null,
): string | null {
  if (extraReason !== null) return extraReason;
  if (task.runningForOtherEntry(entryPath)) {
    return "別のエントリでこのタスクを実行しています";
  }
  if (task.otherTaskRunning) return "ほかのタスクを実行しています";
  return null;
}

/** 候補リスト共通表示（案出し・回答からの更新案・掛け合いからの抽出で共用）。 */
function CandidateCards({
  run,
  taskId,
  model,
  candidates,
  unread,
  tokens,
  entry,
  fieldMap,
  fieldLabels,
  decisions,
  adoptBlockedReason,
  onAdopt,
  onMark,
  onReset,
  onDismiss,
}: {
  readonly run: number;
  readonly taskId: string;
  readonly model: string;
  readonly candidates: readonly FieldCandidate[];
  readonly unread: readonly string[];
  readonly tokens: string;
  readonly entry: Entry;
  readonly fieldMap: ReadonlyMap<string, FieldDef>;
  readonly fieldLabels: Readonly<Record<string, string>>;
  readonly decisions: ReadonlyMap<string, "adopted" | "rejected">;
  readonly adoptBlockedReason?: string | null;
  readonly onAdopt: (
    items: readonly FieldAdoptItem[],
    task: string,
    model: string,
    decisionKeys?: readonly string[],
  ) => Promise<string | null>;
  readonly onMark: (
    run: number,
    candidateIndex: number,
    items: readonly { readonly key: string; readonly mode: FieldAdoptMode }[],
    decision: "adopted" | "rejected",
  ) => void;
  readonly onReset: (decisionKey: string) => void;
  readonly onDismiss: (run: number) => void;
}) {
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [problems, setProblems] = useState<ReadonlyMap<string, string>>(
    () => new Map(),
  );
  const [opened, setOpened] = useState<ReadonlySet<string>>(() => new Set());

  const currentValueOf = (key: string): JsonValue | undefined =>
    key === BODY_KEY
      ? entry.body.trim() === ""
        ? undefined
        : entry.body
      : entry.fields[key];

  const toggleOpen = (key: string) =>
    setOpened((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });

  const runAdopt = (
    busyId: string,
    candidateIndex: number,
    items: readonly FieldAdoptItem[],
  ) => {
    setBusyKey(busyId);
    const dKeys = items.map((i) =>
      candidateFieldKey(run, candidateIndex, i.key),
    );
    void onAdopt(items, taskId, model, dKeys)
      .then((problem) => {
        setProblems((prev) => {
          const next = new Map(prev);
          if (problem === null) next.delete(busyId);
          else next.set(busyId, problem);
          return next;
        });
        if (problem === null) {
          onMark(
            run,
            candidateIndex,
            items.map((i) => ({ key: i.key, mode: i.mode })),
            "adopted",
          );
        }
      })
      .finally(() => setBusyKey(null));
  };

  return (
    <section className="char-dev-results" aria-label="生成された案">
      <div className="ai-result-head">
        <span className="t-small t-2">
          案 {candidates.length}件 · {tokens}
        </span>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => onDismiss(run)}
        >
          結果を閉じる
        </button>
      </div>
      {adoptBlockedReason !== null && adoptBlockedReason !== undefined && (
        <p className="notice notice-warn">{adoptBlockedReason}</p>
      )}
      {unread.map((u, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
        <p key={`${run}-u-${i}`} className="context-faint ai-prepared-note">
          {u}
        </p>
      ))}
      {candidates.length === 0 && (
        <p className="notice notice-warn">
          採用できる案を読み取れませんでした。方向性やモデルを変えてもう一度試してください。
        </p>
      )}
      {candidates.length > 0 && (
        <div className="char-dev-cards-grid">
          {candidates.map((candidate, ci) => {
            const pending = pendingCandidateFields(
              run,
              ci,
              candidate,
              currentValueOf,
              decisions,
              fieldMap,
            );
            const batchId = `batch:${run}:${ci}`;
            const batchProblem = problems.get(batchId);
            return (
              <article
                // biome-ignore lint/suspicious/noArrayIndexKey: 候補は回の中で順番が変わらない
                key={`${run}-${ci}-${candidate.label}`}
                className="char-dev-candidate"
              >
                <header className="char-dev-candidate-head">
                  <strong className="char-dev-candidate-title">
                    案 {ci + 1}：{candidate.label}
                  </strong>
                  {candidate.fields.length >= 2 && pending.length > 0 && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={busyKey !== null || adoptBlockedReason != null}
                      title="未決定の項目をまとめて反映します（リスト項目は追加、複数行項目と本文は末尾に追記、単値は置き換え）"
                      onClick={() => {
                        const items: FieldAdoptItem[] = pending.map((f) => ({
                          key: f.key,
                          value: f.value,
                          mode: defaultBatchAdoptMode(
                            f.key,
                            fieldMap.get(f.key),
                            currentValueOf(f.key),
                          ),
                        }));
                        runAdopt(batchId, ci, items);
                      }}
                    >
                      未決定をまとめて採用（{pending.length}）
                    </button>
                  )}
                </header>
                {candidate.reason !== null && (
                  <p className="char-dev-reason">{candidate.reason}</p>
                )}
                {batchProblem !== undefined && (
                  <p className="notice notice-warn">{batchProblem}</p>
                )}
                <div className="char-dev-fields">
                  {candidate.fields.map((field) => {
                    const key = candidateFieldKey(run, ci, field.key);
                    const decision = decisions.get(key);
                    const problem = problems.get(key);
                    const current = currentValueOf(field.key);
                    const empty = isEmptyFieldValue(current);
                    const same = valuesEqual(current, field.value);
                    const def = fieldMap.get(field.key);
                    const compatible = isFieldCompatibleWithType(
                      field.key,
                      field.value,
                      fieldMap,
                    );
                    const modes = compatible
                      ? adoptModesForField(field.key, def, current, field.value)
                      : [];
                    const subsetOnly =
                      compatible &&
                      !same &&
                      (def?.kind.kind === "list" ||
                        def?.kind.kind === "multiselect") &&
                      isListSubset(current, field.value);
                    const label = fieldLabel(field.key, fieldLabels);

                    if (proposalFolded(decision, opened.has(key))) {
                      return (
                        <div key={key} className="ai-field-proposal is-folded">
                          <header>
                            <span className="tag tag-ai">{label}</span>
                            <span className="context-faint">
                              {decision === "adopted"
                                ? "採用しました"
                                : "却下しました"}
                            </span>
                            <span className="grow" />
                            <button
                              type="button"
                              className="btn btn-link btn-sm"
                              aria-expanded={false}
                              onClick={() => toggleOpen(key)}
                            >
                              内容を見る
                            </button>
                          </header>
                        </div>
                      );
                    }

                    return (
                      <div key={key} className="ai-field-proposal">
                        <header>
                          <span className="tag tag-ai">{label}</span>
                          <span className="context-faint">
                            {!compatible
                              ? "型定義と不一致"
                              : same
                                ? "今と同じ"
                                : empty
                                  ? "空欄"
                                  : "既存あり"}
                          </span>
                          {decision !== undefined && (
                            <>
                              <span className="grow" />
                              <button
                                type="button"
                                className="btn btn-link btn-sm"
                                aria-expanded={true}
                                onClick={() => toggleOpen(key)}
                              >
                                畳む
                              </button>
                            </>
                          )}
                        </header>
                        <dl>
                          {!empty && (
                            <>
                              <dt>今</dt>
                              <dd className="ai-field-current">
                                {proposalValueText(current ?? null)}
                              </dd>
                            </>
                          )}
                          <dt>案</dt>
                          <dd className="ai-field-proposed">
                            {proposalValueText(field.value)}
                          </dd>
                        </dl>
                        {problem !== undefined && (
                          <p className="notice notice-warn">{problem}</p>
                        )}
                        {!compatible ? (
                          <p className="context-faint">
                            型定義が変わったため採用できません（案を作り直してください）
                          </p>
                        ) : same ? (
                          <p className="context-faint">
                            今の設定と同じ内容です
                          </p>
                        ) : decision === undefined ? (
                          <div className="ai-actions">
                            {modes.map((mode: FieldAdoptMode) => (
                              <button
                                key={mode}
                                type="button"
                                className="btn btn-sm"
                                disabled={
                                  busyKey !== null || adoptBlockedReason != null
                                }
                                onClick={() =>
                                  runAdopt(key, ci, [
                                    {
                                      key: field.key,
                                      value: field.value,
                                      mode,
                                    },
                                  ])
                                }
                              >
                                {adoptModeLabel(mode, empty)}
                              </button>
                            ))}
                            <button
                              type="button"
                              className="btn btn-sm"
                              disabled={busyKey !== null}
                              onClick={() =>
                                onMark(
                                  run,
                                  ci,
                                  [{ key: field.key, mode: "replace" }],
                                  "rejected",
                                )
                              }
                            >
                              却下
                            </button>
                            {subsetOnly && (
                              <span className="context-faint">
                                全要素が含まれています
                              </span>
                            )}
                          </div>
                        ) : (
                          <div className="ai-actions">
                            <span className="context-faint">
                              {decision === "adopted"
                                ? "採用しました"
                                : "却下しました"}
                            </span>
                            <button
                              type="button"
                              className="btn btn-link btn-sm"
                              disabled={busyKey !== null}
                              onClick={() => onReset(key)}
                            >
                              選び直す
                            </button>
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}

export function CharacterDevPanel({
  entry,
  entryText,
  characterName,
  characterType = "character",
  typeName = "キャラクター",
  fields,
  fieldLabels,
  otherCharacters,
  scenes,
  settingsVersion,
  ai,
  tab,
  focusTabSeq,
  onTabChange,
  draftsByEntry,
  onPatchDraft,
  adoptBlockedReason = null,
  baselineText,
  undoStack,
  lastAdoptDiffs,
  dryRun,
  mutating,
  overhaulUnchecked,
  onToggleOverhaulUnchecked,
  overhaulModes,
  onSetOverhaulMode,
  onAdopt,
  onAdoptBatch,
  onUndo,
  onSnapshot,
  onOpenImpact,
  onOpenLocation,
  onOpenEntryPath,
  onOpenPlot,
}: Props) {
  const [saveNotice, setSaveNotice] = useState<string | null>(null);
  const [savingIdea, setSavingIdea] = useState(false);
  const subtabRefs = useRef<(HTMLButtonElement | null)[]>([]);

  const isCharacter = entry.type_id === characterType;
  const isRelationship = entry.type_id === "relationship";
  const canDialogue = supportsDialogue(entry.type_id, characterType);
  const visibleSubtabs = useMemo(
    () => (canDialogue ? SUBTABS : SUBTABS.filter(([id]) => id !== "dialogue")),
    [canDialogue],
  );
  const activeTab: CharacterDevTab =
    !canDialogue && tab === "dialogue" ? "candidates" : tab;

  // プログラムによるサブタブ遷移時に新しいタブボタンへフォーカスを移す（キーボード操作保護）。
  // focusTabSeq が実際に増えたときだけ移動し、エントリ切替時の visibleSubtabs 再計算でフォーカスを奪わない。
  const lastFocusSeqRef = useRef(focusTabSeq);
  useEffect(() => {
    if (focusTabSeq === 0 || focusTabSeq <= lastFocusSeqRef.current) return;
    lastFocusSeqRef.current = focusTabSeq;
    const idx = visibleSubtabs.findIndex(([id]) => id === activeTab);
    if (idx >= 0) subtabRefs.current[idx]?.focus();
  }, [focusTabSeq, activeTab, visibleSubtabs]);

  // エントリやタブを切り替えたら前のメモ保存の警告バナーを消す。
  useEffect(() => {
    void entry.path;
    void activeTab;
    setSaveNotice(null);
  }, [entry.path, activeTab]);

  const editable = useMemo(() => editableTypeFields(fields), [fields]);
  const fieldMap = useMemo(
    () => new Map(editable.map((f) => [f.key, f])),
    [editable],
  );
  const aspects = useMemo(
    () => availableAspects(fields, entry.type_id, characterType),
    [fields, entry.type_id, characterType],
  );
  const relChars = useMemo(
    () =>
      isRelationship
        ? relationshipCharactersOf(
            fields,
            entry.fields,
            otherCharacters,
            characterType,
          )
        : [],
    [isRelationship, fields, entry.fields, otherCharacters, characterType],
  );
  const relFirst = relChars[0] ?? null;
  const relSecond = relChars[1] ?? null;
  const relPartnerCandidates = useMemo(
    () =>
      relFirst === null
        ? otherCharacters
        : otherCharacters.filter((c) => c.path !== relFirst.path),
    [otherCharacters, relFirst],
  );
  const defaultAspectId = aspects[0]?.id ?? "custom";
  const defaultPartner = isRelationship
    ? (relSecond?.path ?? relPartnerCandidates[0]?.path ?? SOLO_PARTNER)
    : (otherCharacters[0]?.path ?? SOLO_PARTNER);
  const fallbackDraft = defaultEntryDraft(defaultAspectId, defaultPartner);
  const draft = draftsByEntry[entry.path] ?? fallbackDraft;

  const patchDraft = (patch: Partial<CharacterDevDraft>) =>
    onPatchDraft(entry.path, fallbackDraft, patch);

  const onSubtabKeyDown = (
    event: KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => {
    let next = index;
    if (event.key === "ArrowRight") next = (index + 1) % visibleSubtabs.length;
    else if (event.key === "ArrowLeft")
      next = (index - 1 + visibleSubtabs.length) % visibleSubtabs.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = visibleSubtabs.length - 1;
    else return;
    event.preventDefault();
    const target = visibleSubtabs[next];
    if (target !== undefined) {
      onTabChange(target[0]);
      subtabRefs.current[next]?.focus();
    }
  };

  // ---- 1. 案出し ----
  const activeAspect =
    draft.aspectId === "custom"
      ? null
      : (aspects.find((a) => a.id === draft.aspectId) ?? aspects[0] ?? null);
  const targetKeys: readonly string[] =
    draft.aspectId === "custom"
      ? resolveAspectKeys(draft.customKeys, fields)
      : (activeAspect?.matchedKeys ?? [BODY_KEY]);
  const candidatesReq = buildCandidatesRequest({
    entry: entry.path,
    aspect: activeAspect?.label ?? null,
    keys: targetKeys,
    direction: draft.direction,
    count: draft.count,
  });
  const candidatesRunner = ai.candidates.runner(candidatesReq);
  const { ok: candidatesOkRaw, failed: candidatesFailed } =
    ai.candidates.resultFor(entry.path);
  const candidatesOk =
    candidatesOkRaw !== null &&
    (requestKind(candidatesOkRaw.request) === null ||
      requestKind(candidatesOkRaw.request) === "candidates")
      ? candidatesOkRaw
      : null;
  const candidatesDisabled = taskDisabledReason(
    ai.candidates,
    entry.path,
    draft.aspectId === "custom" && targetKeys.length === 0
      ? "対象の項目を1つ以上選びます"
      : null,
  );

  // ---- 2. 問い返し ----
  const questionsReq = buildQuestionsRequest({
    entry: entry.path,
    focus: draft.focus,
  });
  const questionsRunner = ai.questions.runner(questionsReq);
  const { ok: questionsOk, failed: questionsFailed } = ai.questions.resultFor(
    entry.path,
  );
  const questionsList = questionsOk?.entryQuestions ?? [];
  const answerItems =
    questionsOk !== null
      ? questionsList.map((q, i) => ({
          question: q.question,
          answer: draft.answers[`${questionsOk.run}:${i}`] ?? "",
          keys: q.keys,
        }))
      : [];
  const hasAnyAnswer =
    answerItems.some((a) => a.answer.trim() !== "") || draft.memo.trim() !== "";
  const answersReq = buildAnswersRequest({
    entry: entry.path,
    answers: answerItems,
    memo: draft.memo,
  });
  const fromAnswersRunner = ai.fromAnswers.runner(answersReq);
  const { ok: fromAnswersOkRaw, failed: fromAnswersFailed } =
    ai.fromAnswers.resultFor(entry.path);
  const fromAnswersOk =
    fromAnswersOkRaw !== null &&
    (requestKind(fromAnswersOkRaw.request) === null ||
      requestKind(fromAnswersOkRaw.request) === "answers")
      ? fromAnswersOkRaw
      : null;

  // ---- 3. 試し掛け合い ----
  const partnerPool = isRelationship ? relPartnerCandidates : otherCharacters;
  const partnerMissing =
    draft.partner !== SOLO_PARTNER &&
    draft.partner !== CUSTOM_PARTNER &&
    !partnerPool.some((c) => c.path === draft.partner);
  const resolvedPartner =
    isRelationship && relSecond !== null
      ? relSecond.path
      : partnerMissing
        ? defaultPartner
        : draft.partner;
  const selectedPartnerObj =
    partnerPool.find((c) => c.path === resolvedPartner) ?? null;
  const customPartnerEmpty =
    !(isRelationship && relSecond !== null) &&
    resolvedPartner === CUSTOM_PARTNER &&
    draft.customPartner.trim() === "";
  const relMissingSpeaker = isRelationship && relFirst === null;
  const dialogueReq = buildDialogueRequest({
    entry: entry.path,
    partnerEntry:
      isRelationship && relSecond !== null
        ? null
        : (selectedPartnerObj?.path ?? null),
    partnerName:
      !(isRelationship && relSecond !== null) &&
      resolvedPartner === CUSTOM_PARTNER
        ? draft.customPartner
        : null,
    topic: draft.topic,
  });
  const relSpeakerSig = isRelationship
    ? `${relFirst?.path ?? ""}\u0000${relSecond?.path ?? ""}`
    : null;
  const relSpeakersByRunRef = useRef<Map<number, string>>(new Map());
  const dialogueRunnerBase = ai.dialogue.runner(dialogueReq);
  const dialogueRunner = useMemo(
    () => ({
      ...dialogueRunnerBase,
      onRun: (
        info: Parameters<TaskRunner["onRun"]>[0],
        scene: string | null,
        digest: string | null,
        extra?: Parameters<TaskRunner["onRun"]>[3],
      ) => {
        if (relSpeakerSig !== null) {
          relSpeakersByRunRef.current.set(-1, relSpeakerSig);
        }
        dialogueRunnerBase.onRun(info, scene, digest, extra);
      },
    }),
    [dialogueRunnerBase, relSpeakerSig],
  );
  const { ok: dialogueOkRaw, failed: dialogueFailed } = ai.dialogue.resultFor(
    entry.path,
  );
  // 関係エントリで話者（from/to 等）が変わったときは、前の2キャラで生成した掛け合い・反映案を無効化する。
  const dialogueOk = useMemo(() => {
    if (dialogueOkRaw === null) return null;
    if (relSpeakerSig !== null) {
      const recorded = relSpeakersByRunRef.current.get(dialogueOkRaw.run);
      if (recorded === undefined) {
        const pending = relSpeakersByRunRef.current.get(-1);
        relSpeakersByRunRef.current.set(
          dialogueOkRaw.run,
          pending ?? relSpeakerSig,
        );
      } else if (recorded !== relSpeakerSig) {
        return null;
      }
    }
    return dialogueOkRaw;
  }, [dialogueOkRaw, relSpeakerSig]);
  const generatedDialogue = dialogueOk?.dialogue ?? null;
  const dialogueMeta = useMemo(
    () => parseDialogueRequestMeta(dialogueOk?.request, otherCharacters),
    [dialogueOk?.request, otherCharacters],
  );
  const reflectKeys = useMemo(() => {
    const base = isRelationship
      ? RELATIONSHIP_REFLECT_KEYS
      : DIALOGUE_REFLECT_KEYS;
    // `#body` 以外のプリセットキーが1つも無い独自スキーマの型では、全編集可能項目＋本文を対象にする。
    const nonBodyBase = base.filter((k) => k !== BODY_KEY);
    const matchedNonBody = resolveAspectKeys(nonBodyBase, fields);
    if (matchedNonBody.length > 0) return [...matchedNonBody, BODY_KEY];
    return [...editable.map((f) => f.key), BODY_KEY];
  }, [isRelationship, fields, editable]);
  const reflectReq = buildDialogueReflectRequest({
    entry: entry.path,
    dialogue: generatedDialogue ?? "",
    keys: reflectKeys,
  });
  const reflectRunner = ai.dialogueReflect.runner(reflectReq);
  const { ok: reflectOkRaw, failed: reflectFailed } =
    ai.dialogueReflect.resultFor(entry.path);
  // 掛け合いを作り直したり閉じた後は、前の掛け合いから抽出した古い案を出さない。
  const reflectOk =
    reflectOkRaw !== null &&
    generatedDialogue !== null &&
    parseDialogueReflectSource(reflectOkRaw.request) === generatedDialogue
      ? reflectOkRaw
      : null;

  const saveIdea = (
    memoKey: string,
    idea: IdeaCandidate,
    taskId: string,
    model: string,
  ) => {
    setSavingIdea(true);
    setSaveNotice(null);
    void ai
      .onSaveIdea(memoKey, idea, taskId, model)
      .then((res) => {
        if (res.problem !== null) {
          setSaveNotice(
            res.saved
              ? `メモは保存しましたが、出自を記録できませんでした：${res.problem}`
              : res.problem,
          );
        }
      })
      .finally(() => setSavingIdea(false));
  };

  return (
    <div className="char-dev-panel">
      <div
        className="char-dev-subtabs"
        role="tablist"
        aria-label={`${typeName}の深掘りAI機能`}
      >
        {visibleSubtabs.map(([id, label], idx) => (
          <button
            key={id}
            ref={(el) => {
              subtabRefs.current[idx] = el;
            }}
            id={`char-dev-tab-${id}`}
            type="button"
            role="tab"
            className="char-dev-subtab"
            aria-selected={activeTab === id}
            aria-controls={`char-dev-panel-${id}`}
            tabIndex={activeTab === id ? 0 : -1}
            onClick={() => onTabChange(id)}
            onKeyDown={(e) => onSubtabKeyDown(e, idx)}
          >
            {label}
          </button>
        ))}
      </div>

      {saveNotice !== null && (
        <div className="ai-result-head">
          <p className="notice notice-warn">{saveNotice}</p>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => setSaveNotice(null)}
          >
            閉じる
          </button>
        </div>
      )}

      {activeTab === "candidates" && (
        <section
          id="char-dev-panel-candidates"
          role="tabpanel"
          aria-labelledby="char-dev-tab-candidates"
          className="char-dev-body"
        >
          <p className="t-small t-2">
            観点や項目を選んで複数案を出します。すでに書いてある項目にも別解釈や深掘り案を出せます。
          </p>
          <fieldset className="char-dev-chips" aria-label="観点を選ぶ">
            {aspects.map((a) => (
              <button
                key={a.id}
                type="button"
                className="char-dev-chip"
                aria-pressed={
                  draft.aspectId !== "custom" && activeAspect?.id === a.id
                }
                title={a.description}
                onClick={() => patchDraft({ aspectId: a.id })}
              >
                {a.label}
              </button>
            ))}
            <button
              type="button"
              className="char-dev-chip"
              aria-pressed={draft.aspectId === "custom"}
              onClick={() => patchDraft({ aspectId: "custom" })}
            >
              項目を選ぶ
            </button>
          </fieldset>
          {draft.aspectId === "custom" ? (
            <fieldset className="char-dev-key-picker">
              <legend className="t-caption t-2">対象の項目</legend>
              <div className="char-dev-key-grid">
                {editable.map((f) => {
                  const checked = draft.customKeys.includes(f.key);
                  return (
                    <label key={f.key} className="char-dev-check">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={(e) => {
                          const next = e.target.checked
                            ? [...draft.customKeys, f.key]
                            : draft.customKeys.filter((k) => k !== f.key);
                          patchDraft({ customKeys: next });
                        }}
                      />
                      <span>{f.label}</span>
                    </label>
                  );
                })}
                <label className="char-dev-check">
                  <input
                    type="checkbox"
                    checked={draft.customKeys.includes(BODY_KEY)}
                    onChange={(e) => {
                      const next = e.target.checked
                        ? [...draft.customKeys, BODY_KEY]
                        : draft.customKeys.filter((k) => k !== BODY_KEY);
                      patchDraft({ customKeys: next });
                    }}
                  />
                  <span>本文</span>
                </label>
              </div>
            </fieldset>
          ) : (
            <p className="t-caption t-3 char-dev-targets">
              対象：
              {targetKeys.map((k) => fieldLabel(k, fieldLabels)).join("・")}
            </p>
          )}
          <label className="char-dev-field">
            <span>方向性（任意）</span>
            <textarea
              rows={2}
              value={draft.direction}
              placeholder="例：表向きは明るいが裏に罪悪感を抱えている方向に"
              onChange={(e) => patchDraft({ direction: e.target.value })}
            />
          </label>
          <div className="char-dev-row">
            <label className="char-dev-count">
              <span>案の数</span>
              <select
                className="select"
                value={draft.count}
                onChange={(e) => patchDraft({ count: Number(e.target.value) })}
              >
                {[1, 2, 3, 4, 5].map((n) => (
                  <option key={n} value={n}>
                    {n}案
                  </option>
                ))}
              </select>
            </label>
          </div>
          <QuickRun
            runner={candidatesRunner}
            scene={null}
            label="案を出す"
            disabledReason={candidatesDisabled}
            requestKey={candidatesReq}
          />
          {candidatesFailed !== null && (
            <div className="ai-result-head">
              <p className="notice notice-warn">{candidatesFailed.message}</p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.onDismiss(candidatesFailed.run)}
              >
                閉じる
              </button>
            </div>
          )}
          {candidatesOk !== null && (
            <>
              <CandidateCards
                run={candidatesOk.run}
                taskId={ai.candidates.id ?? "character_candidates"}
                model={candidatesOk.model}
                candidates={candidatesOk.fieldCandidates ?? []}
                unread={candidatesOk.unread}
                tokens={candidatesOk.tokens}
                entry={entry}
                fieldMap={fieldMap}
                fieldLabels={fieldLabels}
                decisions={ai.decisions}
                adoptBlockedReason={adoptBlockedReason}
                onAdopt={onAdopt}
                onMark={ai.onMarkDecision}
                onReset={ai.onResetDecision}
                onDismiss={ai.onDismiss}
              />
              {(candidatesOk.fieldCandidates ?? []).length > 0 &&
                (() => {
                  const parentReq = candidatesOk.request ?? candidatesReq;
                  return (
                    <RefineBar
                      runner={ai.candidates.runner(parentReq)}
                      scene={null}
                      baseRequestKey={parentReq}
                      options={fieldCandidatesRefineOptions(
                        candidatesOk.fieldCandidates ?? [],
                      )}
                      refineError={candidatesOk.refineError ?? null}
                      disabledReason={taskDisabledReason(
                        ai.candidates,
                        entry.path,
                        null,
                      )}
                      placeholder="一言足して設定案を作り直す（例：もう少し落ち着いた性格に）"
                    />
                  );
                })()}
            </>
          )}
        </section>
      )}

      {activeTab === "questions" && (
        <section
          id="char-dev-panel-questions"
          role="tabpanel"
          aria-labelledby="char-dev-tab-questions"
          className="char-dev-body"
        >
          <p className="t-small t-2">
            AIからの深掘り質問にラフに答えると、関連する設定項目の更新案にまとめます（1往復フロー）。
          </p>
          <label className="char-dev-field">
            <span>特に深掘りしたい点（任意）</span>
            <input
              type="text"
              value={draft.focus}
              placeholder="例：過去の転機、主人公との関係のねじれ"
              onChange={(e) => patchDraft({ focus: e.target.value })}
            />
          </label>
          <QuickRun
            runner={questionsRunner}
            scene={null}
            label={questionsList.length === 0 ? "問い返す" : "もう一度問い返す"}
            disabledReason={taskDisabledReason(ai.questions, entry.path, null)}
            requestKey={questionsReq}
          />
          {questionsFailed !== null && (
            <div className="ai-result-head">
              <p className="notice notice-warn">{questionsFailed.message}</p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.onDismiss(questionsFailed.run)}
              >
                閉じる
              </button>
            </div>
          )}
          {questionsOk !== null && (
            <div className="char-dev-questions">
              <div className="ai-result-head">
                <span className="t-small t-2">
                  質問 {questionsList.length}問 · {questionsOk.tokens}
                </span>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => ai.onDismiss(questionsOk.run)}
                >
                  質問を閉じる
                </button>
              </div>
              {questionsOk.unread.map((u, i) => (
                <p
                  // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
                  key={`${questionsOk.run}-qu-${i}`}
                  className="context-faint ai-prepared-note"
                >
                  {u}
                </p>
              ))}
              {questionsList.length === 0 && (
                <p className="notice notice-warn">
                  質問を読み取れませんでした。観点を変えてもう一度問い返してください。
                </p>
              )}
              {questionsList.length > 0 && (
                <div className="char-dev-questions-grid">
                  {questionsList.map((q, i) => {
                    const ansKey = `${questionsOk.run}:${i}`;
                    const memoKey = `q:${ansKey}`;
                    const saved = ai.savedKeys.has(memoKey);
                    return (
                      <article key={ansKey} className="char-dev-question-card">
                        <p className="char-dev-question-text">
                          <strong>Q{i + 1}.</strong> {q.question}
                        </p>
                        {q.intent !== null && (
                          <p className="t-caption t-2">{q.intent}</p>
                        )}
                        <div className="char-dev-q-meta">
                          {q.keys.map((k) => (
                            <span key={k} className="tag">
                              {fieldLabel(k, fieldLabels)}
                            </span>
                          ))}
                          <span className="grow" />
                          {saved ? (
                            <span className="context-faint">
                              メモに残しました
                            </span>
                          ) : (
                            <button
                              type="button"
                              className="btn btn-link btn-sm"
                              disabled={savingIdea}
                              onClick={() =>
                                saveIdea(
                                  memoKey,
                                  questionToIdea(characterName, q),
                                  ai.questions.id ?? "character_questions",
                                  questionsOk.model,
                                )
                              }
                            >
                              メモにする
                            </button>
                          )}
                        </div>
                        <textarea
                          rows={2}
                          aria-label={`Q${i + 1}への回答`}
                          value={draft.answers[ansKey] ?? ""}
                          placeholder="答えたい問いだけラフに書く（未入力は飛ばします）"
                          onChange={(e) =>
                            patchDraft({
                              answers: {
                                ...draft.answers,
                                [ansKey]: e.target.value,
                              },
                            })
                          }
                        />
                      </article>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          <label className="char-dev-field">
            <span>補足メモ（任意・質問なしでも使えます）</span>
            <textarea
              rows={2}
              value={draft.memo}
              placeholder="思いついた設定の方向性やラフメモを自由に書く"
              onChange={(e) => patchDraft({ memo: e.target.value })}
            />
          </label>
          <QuickRun
            runner={fromAnswersRunner}
            scene={null}
            label="回答から更新案を作る"
            disabledReason={taskDisabledReason(
              ai.fromAnswers,
              entry.path,
              !hasAnyAnswer ? "回答か補足メモを1つ以上入力します" : null,
            )}
            requestKey={answersReq}
          />
          {fromAnswersFailed !== null && (
            <div className="ai-result-head">
              <p className="notice notice-warn">{fromAnswersFailed.message}</p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.onDismiss(fromAnswersFailed.run)}
              >
                閉じる
              </button>
            </div>
          )}
          {fromAnswersOk !== null && (
            <>
              <CandidateCards
                run={fromAnswersOk.run}
                taskId={ai.fromAnswers.id ?? "character_from_answers"}
                model={fromAnswersOk.model}
                candidates={fromAnswersOk.fieldCandidates ?? []}
                unread={fromAnswersOk.unread}
                tokens={fromAnswersOk.tokens}
                entry={entry}
                fieldMap={fieldMap}
                fieldLabels={fieldLabels}
                decisions={ai.decisions}
                adoptBlockedReason={adoptBlockedReason}
                onAdopt={onAdopt}
                onMark={ai.onMarkDecision}
                onReset={ai.onResetDecision}
                onDismiss={ai.onDismiss}
              />
              {(fromAnswersOk.fieldCandidates ?? []).length > 0 &&
                (() => {
                  const parentReq = fromAnswersOk.request ?? answersReq;
                  return (
                    <RefineBar
                      runner={ai.fromAnswers.runner(parentReq)}
                      scene={null}
                      baseRequestKey={parentReq}
                      options={fieldCandidatesRefineOptions(
                        fromAnswersOk.fieldCandidates ?? [],
                      )}
                      refineError={fromAnswersOk.refineError ?? null}
                      disabledReason={taskDisabledReason(
                        ai.fromAnswers,
                        entry.path,
                        null,
                      )}
                      placeholder="一言足して更新案を作り直す（例：動機をもっと具体化する）"
                    />
                  );
                })()}
            </>
          )}
        </section>
      )}

      {activeTab === "dialogue" && canDialogue && (
        <section
          id="char-dev-panel-dialogue"
          role="tabpanel"
          aria-labelledby="char-dev-tab-dialogue"
          className="char-dev-body"
        >
          <p className="t-small t-2">
            {isRelationship
              ? "この関係に紐づく2人のキャラクターで 5〜10 行の試し掛け合いを生成し、距離感の確認や関係性項目の更新案につなげます。"
              : "今の設定で 5〜10 行の試し掛け合いを生成し、声の感触確認や口調・口癖への反映につなげます。"}
          </p>
          {isRelationship ? (
            relFirst === null ? (
              <p className="notice notice-warn">
                この関係エントリにキャラクター参照（人物・相手）が設定されていません。フォームでキャラクターを選ぶと掛け合いを試せます。
              </p>
            ) : relSecond !== null ? (
              <p className="t-caption t-2">
                話者：{relFirst.name}（{relFirst.id}） × {relSecond.name}（
                {relSecond.id}）
              </p>
            ) : (
              <>
                <p className="t-caption t-2">
                  話者1：{relFirst.name}（{relFirst.id}）
                </p>
                <label className="char-dev-field">
                  <span>話者2（相手キャラクター）</span>
                  <select
                    className="select"
                    value={resolvedPartner}
                    onChange={(e) => patchDraft({ partner: e.target.value })}
                  >
                    {relPartnerCandidates.map((c) => (
                      <option key={c.path} value={c.path}>
                        {c.name}（{c.id}）
                      </option>
                    ))}
                    <option value={SOLO_PARTNER}>
                      相手なし（独白・語りかけ）
                    </option>
                    <option value={CUSTOM_PARTNER}>仮の相手名を入力…</option>
                  </select>
                </label>
              </>
            )
          ) : (
            <label className="char-dev-field">
              <span>相手キャラクター</span>
              <select
                className="select"
                value={resolvedPartner}
                onChange={(e) => patchDraft({ partner: e.target.value })}
              >
                {otherCharacters.map((c) => (
                  <option key={c.path} value={c.path}>
                    {c.name}（{c.id}）
                  </option>
                ))}
                <option value={SOLO_PARTNER}>相手なし（独白・語りかけ）</option>
                <option value={CUSTOM_PARTNER}>仮の相手名を入力…</option>
              </select>
            </label>
          )}
          {!(isRelationship && relSecond !== null) &&
            resolvedPartner === CUSTOM_PARTNER && (
              <label className="char-dev-field">
                <span>仮の相手の名前</span>
                <input
                  type="text"
                  value={draft.customPartner}
                  placeholder="例：担任の先生、見知らぬ後輩"
                  onChange={(e) =>
                    patchDraft({ customPartner: e.target.value })
                  }
                />
              </label>
            )}
          <label className="char-dev-field">
            <span>短いお題・状況（任意）</span>
            <input
              type="text"
              value={draft.topic}
              placeholder="例：放課後の部室で秘密を隠しながら雑談する"
              onChange={(e) => patchDraft({ topic: e.target.value })}
            />
          </label>
          <fieldset className="char-dev-chips" aria-label="お題の例">
            {DIALOGUE_TOPICS.map((t) => (
              <button
                key={t}
                type="button"
                className="char-dev-chip"
                aria-pressed={draft.topic === t}
                onClick={() => patchDraft({ topic: t })}
              >
                {t}
              </button>
            ))}
          </fieldset>
          <QuickRun
            runner={dialogueRunner}
            scene={null}
            label={
              generatedDialogue === null ? "掛け合いを試す" : "もう一度試す"
            }
            disabledReason={taskDisabledReason(
              ai.dialogue,
              entry.path,
              relMissingSpeaker
                ? "関係エントリにキャラクター参照を設定します"
                : customPartnerEmpty
                  ? "仮の相手の名前を入力します"
                  : null,
            )}
            requestKey={dialogueReq}
          />
          {dialogueFailed !== null && (
            <div className="ai-result-head">
              <p className="notice notice-warn">{dialogueFailed.message}</p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.onDismiss(dialogueFailed.run)}
              >
                閉じる
              </button>
            </div>
          )}
          {dialogueOk !== null && (
            <div className="char-dev-dialogue-box">
              <div className="ai-result-head">
                <span className="t-small t-2">
                  {dialogueMeta.partnerLabel !== null
                    ? `相手：${dialogueMeta.partnerLabel} · `
                    : ""}
                  {dialogueOk.tokens}
                </span>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => ai.onDismiss(dialogueOk.run)}
                >
                  閉じる
                </button>
              </div>
              {dialogueMeta.topic !== "" && (
                <p className="t-caption t-2">お題：{dialogueMeta.topic}</p>
              )}
              {dialogueOk.unread.map((u, i) => (
                <p
                  // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
                  key={`${dialogueOk.run}-du-${i}`}
                  className="context-faint ai-prepared-note"
                >
                  {u}
                </p>
              ))}
              {generatedDialogue === null ? (
                <p className="notice notice-warn">
                  掛け合いの本文を読み取れませんでした。もう一度試してください。
                </p>
              ) : (
                <>
                  <pre className="char-dev-dialogue-text">
                    {generatedDialogue}
                  </pre>
                  <div className="char-dev-dialogue-actions">
                    <QuickRun
                      runner={reflectRunner}
                      scene={null}
                      label={
                        isCharacter
                          ? "口調・口癖の更新案を抽出"
                          : "関係性の更新案を抽出"
                      }
                      disabledReason={taskDisabledReason(
                        ai.dialogueReflect,
                        entry.path,
                        null,
                      )}
                      requestKey={reflectReq}
                    />
                    {ai.savedKeys.has(`dlg:${dialogueOk.run}`) ? (
                      <span className="context-faint">
                        アイデアメモに残しました
                      </span>
                    ) : (
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={savingIdea}
                        onClick={() =>
                          saveIdea(
                            `dlg:${dialogueOk.run}`,
                            dialogueToIdea(
                              characterName,
                              dialogueMeta.partnerLabel,
                              dialogueMeta.topic,
                              generatedDialogue,
                            ),
                            ai.dialogue.id ?? "character_dialogue",
                            dialogueOk.model,
                          )
                        }
                      >
                        アイデアメモに残す
                      </button>
                    )}
                  </div>
                  {(() => {
                    const parentReq = dialogueOk.request ?? dialogueReq;
                    const parentBase = ai.dialogue.runner(parentReq);
                    const refineDialogueRunner: TaskRunner = {
                      ...parentBase,
                      onRun: (info, sc, digest, extra) => {
                        if (relSpeakerSig !== null) {
                          relSpeakersByRunRef.current.set(-1, relSpeakerSig);
                        }
                        parentBase.onRun(info, sc, digest, extra);
                      },
                    };
                    return (
                      <RefineBar
                        runner={refineDialogueRunner}
                        scene={null}
                        baseRequestKey={parentReq}
                        options={dialogueRefineOptions(generatedDialogue)}
                        refineError={dialogueOk?.refineError ?? null}
                        disabledReason={taskDisabledReason(
                          ai.dialogue,
                          entry.path,
                          null,
                        )}
                        placeholder="一言足して掛け合いを作り直す（例：もう少し距離が近い口調で）"
                      />
                    );
                  })()}
                </>
              )}
            </div>
          )}
          {reflectFailed !== null && (
            <div className="ai-result-head">
              <p className="notice notice-warn">{reflectFailed.message}</p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => ai.onDismiss(reflectFailed.run)}
              >
                閉じる
              </button>
            </div>
          )}
          {reflectOk !== null && (
            <>
              <CandidateCards
                run={reflectOk.run}
                taskId={ai.dialogueReflect.id ?? "character_dialogue_reflect"}
                model={reflectOk.model}
                candidates={reflectOk.fieldCandidates ?? []}
                unread={reflectOk.unread}
                tokens={reflectOk.tokens}
                entry={entry}
                fieldMap={fieldMap}
                fieldLabels={fieldLabels}
                decisions={ai.decisions}
                adoptBlockedReason={adoptBlockedReason}
                onAdopt={onAdopt}
                onMark={ai.onMarkDecision}
                onReset={ai.onResetDecision}
                onDismiss={ai.onDismiss}
              />
              {(reflectOk.fieldCandidates ?? []).length > 0 &&
                (() => {
                  const parentReq = reflectOk.request ?? reflectReq;
                  return (
                    <RefineBar
                      runner={ai.dialogueReflect.runner(parentReq)}
                      scene={null}
                      baseRequestKey={parentReq}
                      options={fieldCandidatesRefineOptions(
                        reflectOk.fieldCandidates ?? [],
                      )}
                      refineError={reflectOk.refineError ?? null}
                      disabledReason={taskDisabledReason(
                        ai.dialogueReflect,
                        entry.path,
                        null,
                      )}
                      placeholder="一言足して抽出案を作り直す（例：口癖の例をもう少し絞る）"
                    />
                  );
                })()}
            </>
          )}
        </section>
      )}

      {activeTab === "overhaul" && (
        <CharacterOverhaulTab
          entry={entry}
          editableFields={editable}
          fieldMap={fieldMap}
          fieldLabels={fieldLabels}
          task={ai.overhaul}
          draft={draft}
          onPatchDraft={patchDraft}
          adoptBlockedReason={adoptBlockedReason}
          mutating={mutating}
          unchecked={overhaulUnchecked}
          onToggleUnchecked={onToggleOverhaulUnchecked}
          modeOverrides={overhaulModes}
          onSetModeOverride={onSetOverhaulMode}
          undoStack={undoStack}
          onAdoptBatch={onAdoptBatch}
          onUndo={onUndo}
          onSnapshot={onSnapshot}
          onOpenImpact={(d) => onOpenImpact(fallbackDraft, d)}
          onDismiss={ai.onDismiss}
          disabledReasonOf={(t, extra) =>
            taskDisabledReason(t, entry.path, extra)
          }
        />
      )}

      {activeTab === "impact" && (
        <CharacterImpactTab
          entry={entry}
          entryText={entryText}
          characterName={characterName}
          fieldLabels={fieldLabels}
          scenes={scenes}
          settingsVersion={settingsVersion}
          task={ai.impactScan}
          impactFix={ai.impactFix}
          draft={draft}
          onPatchDraft={patchDraft}
          baselineText={baselineText}
          lastAdoptDiffs={lastAdoptDiffs}
          dryRun={dryRun}
          savedKeys={ai.savedKeys}
          onSaveIdea={ai.onSaveIdea}
          onDismiss={ai.onDismiss}
          onOpenLocation={onOpenLocation}
          onOpenEntryPath={onOpenEntryPath}
          onOpenPlot={onOpenPlot}
          disabledReasonOf={(t, extra) =>
            taskDisabledReason(t, entry.path, extra)
          }
        />
      )}
    </div>
  );
}
