// 永続 AI 実行履歴（`.cache/ai-history.json`）の一覧・統計・オンデマンド詳細・安全再採用ビュー（T6-08、D104）。

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  adoptPlotDraft,
  aiHistoryClear,
  aiHistoryDelete,
  aiHistoryGet,
  copyText,
  previewConceptDraft,
  previewEntriesDraft,
  readBible,
  readComments,
  readSynopses,
  readTranslations,
  restoreProductionFile,
} from "../core/api.ts";
import type {
  AiHistoryDetail,
  AiHistoryList,
  AiHistoryPayload,
  AiHistoryRecord,
  AiHistoryRecordKind,
  AiProposalView,
  CachedSummary,
  EntryDraft,
  FieldAdoptItem,
  FieldCandidate,
  FieldsWritten,
  FileChange,
  FindingRecord,
  LiveActingNoteCheck,
  LiveTranslationCheck,
  ResolvedStoredFinding,
} from "../core/types.ts";
import { effortLabel, viaLabel } from "../preferences/connection.ts";
import type { AiAdoptAdapter } from "./adoptTypes.ts";
import { BranchProposals } from "./BranchProposals.tsx";
import { FieldProposals, PendingEntriesPanel } from "./FieldProposals.tsx";
import { FindingFixDrawer } from "./FindingFixDrawer.tsx";
import { proposalValueText } from "./fields.ts";
import {
  optionsForAiFinding,
  type PersistentUndoRecord,
} from "./findingFix.ts";
import {
  cacheHitPercent,
  describeHistoryReadoptPolicy,
  filterHistoryEntries,
  formatElapsedMs,
  formatHistoryStats,
  formatHistoryTime,
  HISTORY_KIND_LABEL,
} from "./history.ts";
import {
  type ProposalSet,
  ROLE_LABEL,
  SEVERITY_LABEL,
  tokensText,
} from "./model.ts";
import {
  ActingNoteProposalReview,
  TranslationProposalReview,
} from "./ProductionProposalList.tsx";
import { ProposalPanel } from "./ProposalPanel.tsx";

const KIND_OPTIONS: readonly (AiHistoryRecordKind | "all")[] = [
  "all",
  "normal",
  "refine",
  "finding_fix",
  "compare",
  "batch",
  "auto",
];

type LocalUndo =
  | { readonly kind: "persistent"; readonly record: PersistentUndoRecord }
  | {
      readonly kind: "summary";
      readonly label: string;
      readonly scene: string;
      readonly changes: readonly FileChange[];
      readonly priorSummaryCache: CachedSummary | null;
      readonly writtenSummaryCache?: CachedSummary | null;
      readonly storyRestored?: boolean;
    }
  | {
      readonly kind: "production";
      readonly label: string;
      readonly undoToken: string;
      readonly file: string;
      readonly lang?: string | null;
    };

interface Props {
  readonly list: AiHistoryList | null;
  readonly loading: boolean;
  readonly error: string | null;
  readonly selectedId: string | null;
  readonly onSelectId: (id: string | null) => void;
  readonly onReload: () => void;
  readonly adopt: AiAdoptAdapter;
}

export function HistoryView({
  list,
  loading,
  error,
  selectedId,
  onSelectId,
  onReload,
  adopt,
}: Props) {
  const [kindFilter, setKindFilter] = useState<AiHistoryRecordKind | "all">(
    "all",
  );
  const [taskFilter, setTaskFilter] = useState<string>("all");
  const [query, setQuery] = useState("");
  const [detail, setDetail] = useState<AiHistoryDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [undo, setUndo] = useState<LocalUndo | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const [previewRefreshSeq, setPreviewRefreshSeq] = useState(0);
  const detailSeq = useRef(0);
  const selectedIdRef = useRef(selectedId);
  selectedIdRef.current = selectedId;

  const entries = list?.entries ?? [];
  const taskChoices = useMemo(() => {
    const map = new Map<string, string>();
    for (const e of entries) {
      if (!map.has(e.task_id)) map.set(e.task_id, e.task_name);
    }
    return [...map.entries()];
  }, [entries]);

  const filtered = useMemo(
    () =>
      filterHistoryEntries(entries, {
        kind: kindFilter,
        task: taskFilter,
        query,
      }),
    [entries, kindFilter, taskFilter, query],
  );

  // 選択中 ID の詳細ペイロードをオンデマンド読込する（本文変更時も指摘を再解決。同一 ID の再読込中は詳細を維持してちらつきを抑止）。
  const loadDetail = useCallback(
    (id: string | null) => {
      const seq = ++detailSeq.current;
      if (id === null) {
        setDetail(null);
        setDetailError(null);
        setDetailLoading(false);
        return;
      }
      setDetail((prev) => (prev?.record?.id === id ? prev : null));
      setDetailLoading(true);
      setDetailError(null);
      aiHistoryGet(id, adopt.sessionId)
        .then((res) => {
          if (seq !== detailSeq.current) return;
          if (res.record === null) {
            setDetail(null);
            onSelectId(null);
            return;
          }
          setDetail(res);
        })
        .catch((err: unknown) => {
          if (seq !== detailSeq.current) return;
          setDetail(null);
          setDetailError(String(err));
        })
        .finally(() => {
          if (seq === detailSeq.current) setDetailLoading(false);
        });
    },
    [adopt.sessionId, onSelectId],
  );

  useEffect(() => {
    void adopt.savedVersion;
    void adopt.textVersion;
    void adopt.notesVersion;
    loadDetail(selectedId);
  }, [
    selectedId,
    adopt.savedVersion,
    adopt.textVersion,
    adopt.notesVersion,
    loadDetail,
  ]);

  useEffect(() => {
    void selectedId;
    setNotice(null);
    setUndo(null);
  }, [selectedId]);

  const handleDelete = async (id: string) => {
    setBusyAction(true);
    setNotice(null);
    try {
      await aiHistoryDelete(id, adopt.sessionId);
      if (selectedId === id) onSelectId(null);
      onReload();
    } catch (err: unknown) {
      setNotice(String(err));
    } finally {
      setBusyAction(false);
    }
  };

  const handleClear = async () => {
    setBusyAction(true);
    setNotice(null);
    setConfirmClear(false);
    try {
      await aiHistoryClear(adopt.sessionId);
      onSelectId(null);
      setDetail(null);
      setUndo(null);
      onReload();
      setNotice("実行履歴を消去しました");
    } catch (err: unknown) {
      setNotice(String(err));
    } finally {
      setBusyAction(false);
    }
  };

  const handleUndo = async () => {
    if (undo === null) return;
    setBusyAction(true);
    setNotice(null);
    try {
      if (undo.kind === "persistent") {
        const err = await adopt.findingFix.onUndoRecord(undo.record);
        if (err !== null) {
          setNotice(err);
        } else {
          setUndo(null);
          setPreviewRefreshSeq((n) => n + 1);
          setNotice("直前の採用を取り消しました");
        }
      } else if (undo.kind === "production") {
        try {
          await restoreProductionFile({
            undoToken: undo.undoToken,
            expectedSessionId: adopt.sessionId,
          });
          adopt.onProductionMutated?.({
            file: undo.file,
            lang: undo.lang ?? null,
          });
          setUndo(null);
          loadDetail(selectedId);
          setNotice("直前の採用を取り消しました");
        } catch (err: unknown) {
          setNotice(String(err));
        }
      } else {
        const res = await adopt.onUndoSummary({
          scene: undo.scene,
          changes: undo.changes,
          priorSummaryCache: undo.priorSummaryCache,
          writtenSummaryCache: undo.writtenSummaryCache ?? null,
          skipStoryRestore: undo.storyRestored === true,
        });
        if (res.error !== null) {
          if (res.storyRestored) {
            setUndo({ ...undo, storyRestored: true });
          }
          setNotice(res.error);
        } else {
          setUndo(null);
          setNotice("直前の採用を取り消しました");
        }
      }
    } finally {
      setBusyAction(false);
    }
  };

  return (
    <div className="ai-history-view">
      <div className="ai-history-bar">
        <div className="ai-history-stats">
          <span className="t-small">
            {list !== null
              ? formatHistoryStats(list.stats)
              : loading
                ? "履歴を読み込んでいます…"
                : "履歴がありません"}
          </span>
        </div>
        <div className="ai-actions">
          <button
            type="button"
            className="btn btn-sm"
            disabled={loading || busyAction}
            onClick={onReload}
          >
            更新
          </button>
          {confirmClear ? (
            <>
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={busyAction}
                onClick={() => void handleClear()}
              >
                本当にすべて消去
              </button>
              <button
                type="button"
                className="btn btn-sm"
                disabled={busyAction}
                onClick={() => setConfirmClear(false)}
              >
                やめる
              </button>
            </>
          ) : (
            <button
              type="button"
              className="btn btn-sm"
              disabled={
                busyAction ||
                (entries.length === 0 && (list?.problem ?? null) === null)
              }
              onClick={() => setConfirmClear(true)}
            >
              履歴を消去
            </button>
          )}
        </div>
      </div>

      {error !== null && <p className="notice notice-warn">{error}</p>}
      {notice !== null && <p className="notice">{notice}</p>}
      {list?.gitignore_warning && (
        <p className="notice notice-warn">{list.gitignore_warning}</p>
      )}
      {list?.problem && (
        <div className="notice notice-warn ai-history-corrupt">
          <span>{list.problem}</span>
          <button
            type="button"
            className="btn btn-sm"
            disabled={busyAction}
            onClick={() => void handleClear()}
          >
            履歴ファイルを消去して修復
          </button>
        </div>
      )}

      <div className="ai-history-filters">
        <select
          className="select"
          aria-label="実行種別で絞り込み"
          value={kindFilter}
          onChange={(e) =>
            setKindFilter(e.target.value as AiHistoryRecordKind | "all")
          }
        >
          {KIND_OPTIONS.map((k) => (
            <option key={k} value={k}>
              {k === "all" ? "すべての種別" : HISTORY_KIND_LABEL[k]}
            </option>
          ))}
        </select>
        <select
          className="select"
          aria-label="タスクで絞り込み"
          value={taskFilter}
          onChange={(e) => setTaskFilter(e.target.value)}
        >
          <option value="all">すべてのタスク</option>
          {taskChoices.map(([id, name]) => (
            <option key={id} value={id}>
              {name}
            </option>
          ))}
        </select>
        <input
          type="search"
          className="input ai-history-search"
          placeholder="モデル・対象・結果で絞り込み…"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </div>

      <div className="ai-history-split-wrap">
        <div className="ai-history-split">
          <ul className="ai-history-list" aria-label="実行履歴一覧">
            {filtered.length === 0 ? (
              <li className="context-empty">
                {entries.length === 0
                  ? "まだ実行履歴がありません。AI タスクを実行するとここに保存されます。"
                  : "条件に合う履歴がありません。"}
              </li>
            ) : (
              filtered.map((item) => {
                const hit = cacheHitPercent(
                  item.usage.input_tokens,
                  item.usage.cached_input_tokens ?? 0,
                );
                const selected = item.id === selectedId;
                return (
                  <li
                    key={item.id}
                    className={
                      selected
                        ? "ai-history-card is-selected"
                        : "ai-history-card"
                    }
                  >
                    <button
                      type="button"
                      className="ai-history-card-btn"
                      aria-current={selected ? "true" : undefined}
                      onClick={() => onSelectId(item.id)}
                    >
                      <div className="ai-history-card-top">
                        <span className="ai-history-card-title">
                          {item.task_name}
                        </span>
                        <span className="tag">
                          {HISTORY_KIND_LABEL[item.kind]}
                        </span>
                        {item.role != null && (
                          <span className="tag tag-ai">
                            {ROLE_LABEL[item.role]}
                          </span>
                        )}
                        {item.repaired && (
                          <span className="tag tag-warn">自動修復</span>
                        )}
                        <span className="grow" />
                        <span className="t-caption t-3">
                          {formatHistoryTime(item.at)}
                        </span>
                      </div>
                      <div className="ai-history-card-meta t-caption t-2">
                        <span>
                          {item.connection} · {item.model}
                        </span>
                        {item.target_label && <span>{item.target_label}</span>}
                        <span>{formatElapsedMs(item.elapsed_ms)}</span>
                        {hit !== null && <span>キャッシュ {hit}%</span>}
                      </div>
                      <div
                        className={
                          item.error != null
                            ? "ai-history-card-status is-err t-small"
                            : "ai-history-card-status t-small t-2"
                        }
                      >
                        {item.status}
                      </div>
                    </button>
                    <button
                      type="button"
                      className="btn btn-link btn-sm ai-history-del"
                      aria-label={`${item.task_name}の履歴を削除`}
                      disabled={busyAction}
                      onClick={() => void handleDelete(item.id)}
                    >
                      削除
                    </button>
                  </li>
                );
              })
            )}
          </ul>

          <section
            className="ai-history-detail"
            aria-label="履歴の詳細と再採用"
          >
            {selectedId === null ? (
              <p className="context-empty">
                左の履歴を選ぶと、出力内容の再確認・再採用やトークン内訳を見られます。
              </p>
            ) : detailLoading && detail?.record?.id !== selectedId ? (
              <p className="context-faint">履歴の詳細を読み込んでいます…</p>
            ) : detailError !== null ? (
              <p className="notice notice-warn">{detailError}</p>
            ) : detail?.record == null ? (
              <p className="context-empty">
                この履歴はすでに削除されたか見つかりませんでした。
              </p>
            ) : (
              <HistoryDetailBody
                record={detail.record}
                resolvedFindings={detail.resolved_findings}
                liveTranslations={detail.live_translations ?? null}
                liveActingNotes={detail.live_acting_notes ?? null}
                selectedIdRef={selectedIdRef}
                adopt={adopt}
                undo={undo}
                busyAction={busyAction}
                previewRefreshSeq={previewRefreshSeq}
                onNotice={setNotice}
                onUndoChange={setUndo}
                onRunUndo={() => void handleUndo()}
                onReloadDetail={() => loadDetail(selectedIdRef.current)}
              />
            )}
          </section>
        </div>
      </div>
    </div>
  );
}

function HistoryDetailBody({
  record,
  resolvedFindings,
  liveTranslations,
  liveActingNotes,
  selectedIdRef,
  adopt,
  undo,
  busyAction,
  previewRefreshSeq,
  onNotice,
  onUndoChange,
  onRunUndo,
  onReloadDetail,
}: {
  readonly record: AiHistoryRecord;
  readonly resolvedFindings: readonly ResolvedStoredFinding[] | null;
  readonly liveTranslations: readonly LiveTranslationCheck[] | null;
  readonly liveActingNotes: readonly LiveActingNoteCheck[] | null;
  readonly selectedIdRef: { readonly current: string | null };
  readonly adopt: AiAdoptAdapter;
  readonly undo: LocalUndo | null;
  readonly busyAction: boolean;
  readonly previewRefreshSeq: number;
  readonly onNotice: (msg: string | null) => void;
  readonly onUndoChange: (next: LocalUndo | null) => void;
  readonly onRunUndo: () => void;
  readonly onReloadDetail: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [prodHasYamlComments, setProdHasYamlComments] = useState(false);
  const [conceptPreview, setConceptPreview] = useState<FieldsWritten | null>(
    null,
  );
  const [entriesPreview, setEntriesPreview] = useState<{
    readonly written: readonly FieldsWritten[];
    readonly pending: readonly EntryDraft[];
    readonly notes: readonly string[];
  } | null>(null);
  const [skeletonChapter, setSkeletonChapter] = useState(
    adopt.chapters[0] ?? "",
  );
  const [skeletonNewName, setSkeletonNewName] = useState("");
  const [skeletonCreateNew, setSkeletonCreateNew] = useState(
    adopt.chapters.length === 0,
  );
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const sessionIdRef = useRef(adopt.sessionId);
  sessionIdRef.current = adopt.sessionId;

  useEffect(() => {
    void record.id;
    setConceptPreview(null);
    setEntriesPreview(null);
    setCopiedId(null);
    setProdHasYamlComments(false);
  }, [record.id]);

  // 実制作履歴では手書き YAML `#` コメントの有無を取得し、採用前に警告表示できるようにする。
  useEffect(() => {
    void adopt.notesVersion;
    const payload = record.payload;
    if (payload == null) {
      setProdHasYamlComments(false);
      return;
    }
    let live = true;
    if (payload.kind === "translations") {
      readTranslations(payload.lang)
        .then((file) => {
          if (live) setProdHasYamlComments(file.has_comments === true);
        })
        .catch(() => {
          if (live) setProdHasYamlComments(false);
        });
    } else if (payload.kind === "acting_notes") {
      readComments()
        .then((data) => {
          if (live) setProdHasYamlComments(data.has_comments === true);
        })
        .catch(() => {
          if (live) setProdHasYamlComments(false);
        });
    } else {
      setProdHasYamlComments(false);
    }
    return () => {
      live = false;
    };
  }, [record.payload, adopt.notesVersion]);

  // concept / entries はオンデマンドで propose_only プレビューを展開する（自動書込ゼロ）。
  useEffect(() => {
    void record.id;
    void previewRefreshSeq;
    const payload = record.payload;
    if (payload == null) return;
    let live = true;
    const capturedSession = sessionIdRef.current;
    if (payload.kind === "concept") {
      previewConceptDraft(
        payload.draft,
        record.task_id,
        record.model,
        capturedSession,
      )
        .then((res) => {
          if (live && sessionIdRef.current === capturedSession) {
            setConceptPreview(res.written);
          }
        })
        .catch((err: unknown) => {
          if (live) onNotice(String(err));
        });
    } else if (payload.kind === "entries") {
      const resolveOnlyPath = async (): Promise<string | null> => {
        if (payload.only_entry == null) return null;
        const [typeId, entryId] = payload.only_entry;
        try {
          const bible = await readBible();
          const matched = bible.files.find(
            (f) => f.entry?.type_id === typeId && f.entry?.id === entryId,
          );
          if (matched !== undefined) return matched.path;
        } catch {
          // 読めない場合は規約パスへフォールバック。
        }
        return `bible/entries/${typeId}/${entryId}.md`;
      };
      void resolveOnlyPath()
        .then((onlyPath) => {
          if (!live || sessionIdRef.current !== capturedSession) return null;
          return previewEntriesDraft(
            payload.draft,
            record.task_id,
            record.model,
            onlyPath,
            capturedSession,
          );
        })
        .then((res) => {
          if (
            res !== null &&
            live &&
            sessionIdRef.current === capturedSession
          ) {
            setEntriesPreview({
              written: res.written.files,
              pending: res.pending_entries,
              notes: res.written.notes,
            });
          }
        })
        .catch((err: unknown) => {
          if (live) onNotice(String(err));
        });
    }
    return () => {
      live = false;
    };
  }, [
    record.id,
    record.payload,
    record.task_id,
    record.model,
    previewRefreshSeq,
    onNotice,
  ]);

  const targetScene =
    record.target.kind === "scene" ? record.target.scene : null;
  const targetFile =
    record.target.kind === "scene"
      ? (record.target.file ??
        adopt.scenes.find((s) => s.id === targetScene)?.file ??
        null)
      : null;

  const policy = describeHistoryReadoptPolicy(
    record.payload,
    adopt.scenes,
    targetScene,
  );

  const doCopy = async (tag: string, text: string) => {
    const ok = await copyText(text);
    if (ok) {
      setCopiedId(tag);
      onNotice("クリップボードへコピーしました");
    } else {
      onNotice("コピーできませんでした");
    }
  };

  return (
    <div className="ai-history-detail-body">
      <header className="ai-history-detail-head">
        <div>
          <h3 className="ai-history-detail-title">{record.task_name}</h3>
          <p className="t-caption t-2">
            {formatHistoryTime(record.at)} · {HISTORY_KIND_LABEL[record.kind]}
            {record.target_label ? ` · ${record.target_label}` : ""}
          </p>
        </div>
        <div className="ai-history-badges">
          <span className="tag">
            {record.connection} · {record.model}
          </span>
          {record.role != null && (
            <span className="tag tag-ai">役割：{ROLE_LABEL[record.role]}</span>
          )}
          {record.via != null && (
            <span className="tag">{viaLabel(record.via)}</span>
          )}
          {record.effort != null && (
            <span className="tag">考える量：{effortLabel(record.effort)}</span>
          )}
          {record.repaired && <span className="tag tag-warn">自動修復</span>}
        </div>
      </header>

      <p className="t-small t-2">
        {tokensText(record.usage)} · 所要 {formatElapsedMs(record.elapsed_ms)}
      </p>

      {record.error != null && (
        <p className="notice notice-warn">{record.error}</p>
      )}
      {undo !== null && (
        <div className="notice ai-undo-bar">
          <span>
            {undo.kind === "persistent" ? undo.record.label : undo.label}
          </span>
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy || busyAction}
            onClick={onRunUndo}
          >
            取り消す
          </button>
        </div>
      )}

      {record.payload_omitted && (
        <p className="notice">
          出力サイズが上限（256
          KiB）を超えたため、本文ペイロードは保存せずメタ情報のみ保持しています。
        </p>
      )}

      {policy.copyOnlyReason !== null && (
        <p className="notice">{policy.copyOnlyReason}</p>
      )}

      {record.payload != null && (
        <HistoryPayloadSection
          record={record}
          payload={record.payload}
          resolvedFindings={resolvedFindings}
          liveTranslations={liveTranslations}
          liveActingNotes={liveActingNotes}
          prodHasYamlComments={prodHasYamlComments}
          selectedIdRef={selectedIdRef}
          adopt={adopt}
          targetScene={targetScene}
          targetFile={targetFile}
          canDirectAdopt={policy.canDirectAdopt}
          busy={busy || busyAction}
          copiedId={copiedId}
          conceptPreview={conceptPreview}
          entriesPreview={entriesPreview}
          onUpdateConceptText={(nextText) =>
            setConceptPreview((prev) =>
              prev === null ? null : { ...prev, text: nextText },
            )
          }
          onUpdateEntryText={(file, nextText) =>
            setEntriesPreview((prev) =>
              prev === null
                ? null
                : {
                    ...prev,
                    written: prev.written.map((w) =>
                      w.file === file ? { ...w, text: nextText } : w,
                    ),
                  },
            )
          }
          sessionIdRef={sessionIdRef}
          skeletonChapter={skeletonChapter}
          skeletonNewName={skeletonNewName}
          skeletonCreateNew={skeletonCreateNew}
          onSkeletonChapter={setSkeletonChapter}
          onSkeletonNewName={setSkeletonNewName}
          onSkeletonCreateNew={setSkeletonCreateNew}
          onBusy={setBusy}
          onNotice={onNotice}
          onUndoChange={onUndoChange}
          onCopy={(tag, text) => void doCopy(tag, text)}
          onReloadDetail={onReloadDetail}
        />
      )}
    </div>
  );
}

function HistoryPayloadSection({
  record,
  payload,
  resolvedFindings,
  liveTranslations,
  liveActingNotes,
  prodHasYamlComments,
  selectedIdRef,
  adopt,
  targetScene,
  targetFile,
  canDirectAdopt,
  busy,
  copiedId,
  conceptPreview,
  entriesPreview,
  onUpdateConceptText,
  onUpdateEntryText,
  sessionIdRef,
  skeletonChapter,
  skeletonNewName,
  skeletonCreateNew,
  onSkeletonChapter,
  onSkeletonNewName,
  onSkeletonCreateNew,
  onBusy,
  onNotice,
  onUndoChange,
  onCopy,
  onReloadDetail,
}: {
  readonly record: AiHistoryRecord;
  readonly payload: AiHistoryPayload;
  readonly resolvedFindings: readonly ResolvedStoredFinding[] | null;
  readonly liveTranslations: readonly LiveTranslationCheck[] | null;
  readonly liveActingNotes: readonly LiveActingNoteCheck[] | null;
  readonly prodHasYamlComments: boolean;
  readonly selectedIdRef: { readonly current: string | null };
  readonly adopt: AiAdoptAdapter;
  readonly targetScene: string | null;
  readonly targetFile: string | null;
  readonly canDirectAdopt: boolean;
  readonly busy: boolean;
  readonly copiedId: string | null;
  readonly conceptPreview: FieldsWritten | null;
  readonly entriesPreview: {
    readonly written: readonly FieldsWritten[];
    readonly pending: readonly EntryDraft[];
    readonly notes: readonly string[];
  } | null;
  readonly onUpdateConceptText: (nextText: string) => void;
  readonly onUpdateEntryText: (file: string, nextText: string) => void;
  readonly sessionIdRef: { readonly current: number | null };
  readonly skeletonChapter: string;
  readonly skeletonNewName: string;
  readonly skeletonCreateNew: boolean;
  readonly onSkeletonChapter: (v: string) => void;
  readonly onSkeletonNewName: (v: string) => void;
  readonly onSkeletonCreateNew: (v: boolean) => void;
  readonly onBusy: (v: boolean) => void;
  readonly onNotice: (msg: string | null) => void;
  readonly onUndoChange: (next: LocalUndo | null) => void;
  readonly onCopy: (tag: string, text: string) => void;
  readonly onReloadDetail: () => void;
}) {
  const liveTranslationMap = useMemo(() => {
    if (liveTranslations === null) return undefined;
    const map: Record<string, LiveTranslationCheck> = {};
    for (const c of liveTranslations) {
      map[c.line] = c;
    }
    return map;
  }, [liveTranslations]);

  const liveActingNoteMap = useMemo(() => {
    if (liveActingNotes === null) return undefined;
    const map: Record<string, LiveActingNoteCheck> = {};
    for (const c of liveActingNotes) {
      map[c.line] = c;
    }
    return map;
  }, [liveActingNotes]);

  switch (payload.kind) {
    case "diff": {
      if (!canDirectAdopt) {
        return (
          <div className="ai-history-cards">
            {payload.proposals.map((p, i) => (
              <article
                // biome-ignore lint/suspicious/noArrayIndexKey: 履歴内の提案順序は固定
                key={`${p.line}-${i}`}
                className="ai-result-card"
              >
                {p.before !== null && (
                  <p className="t-caption t-3">前：{p.before}</p>
                )}
                <p className="ai-history-pre">{p.after}</p>
                {p.reason !== null && (
                  <p className="t-caption t-3">理由：{p.reason}</p>
                )}
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => onCopy(`diff-${i}`, p.after)}
                >
                  {copiedId === `diff-${i}` ? "コピー済み" : "コピー"}
                </button>
              </article>
            ))}
          </div>
        );
      }
      const set: ProposalSet = {
        id: `history:${record.id}`,
        label: record.task_name,
        task: record.task_id,
        model: record.model,
        proposals: payload.proposals,
      };
      return (
        <ProposalPanel
          set={set}
          version={adopt.savedVersion + adopt.textVersion}
          rejected={
            adopt.findingFix.rejectedProposals.get(set.id) ?? new Set<number>()
          }
          onToggleReject={adopt.findingFix.onToggleRejectProposal}
          onGoTo={adopt.findingFix.onGoToProposal}
          onAdopt={async (s: ProposalSet, views: readonly AiProposalView[]) => {
            const res = await adopt.findingFix.onAdoptSceneProposals(s, views, {
              blockDirty: true,
              expectedFile: payload.target_file ?? targetFile,
              expectedScene: payload.target_scene ?? targetScene,
            });
            if (res.changes.length > 0) {
              onUndoChange({
                kind: "persistent",
                record: {
                  id: Date.now(),
                  kind: "story",
                  label: `${record.task_name} の履歴提案を採用しました`,
                  changes: res.changes,
                  priorLineProvenance: res.priorLineProvenance,
                },
              });
            }
            return res.message;
          }}
        />
      );
    }

    case "findings": {
      const items = resolvedFindings ?? [];
      const toRecords = (): FindingRecord[] =>
        items.map((item, i) => ({
          id: `hist-${record.id}-${i}`,
          run: 0,
          task: record.task_id,
          taskName: record.task_name,
          target: targetScene,
          source: `${record.connection} · ${record.model}`,
          finding: item.finding,
        }));
      return (
        <div className="ai-history-cards">
          {items.length > 0 && (
            <div className="ai-actions">
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  adopt.onImportFindings(toRecords(), [
                    { task: record.task_id, target: targetScene },
                  ]);
                  onNotice("エディタの指摘表示へ反映しました");
                }}
              >
                エディタの表示へ反映
              </button>
            </div>
          )}
          {items.length === 0 ? (
            <p className="context-empty">指摘はありませんでした。</p>
          ) : (
            items.map((item, i) => {
              const f = item.finding;
              const sceneSummary =
                f.scene !== null
                  ? (adopt.scenes.find((s) => s.id === f.scene) ?? null)
                  : null;
              const fixPlan = optionsForAiFinding({
                task: record.task_id,
                finding: f,
                sceneSummary,
              });
              return (
                <article
                  // biome-ignore lint/suspicious/noArrayIndexKey: 履歴内の指摘順序は固定
                  key={`${record.id}-f-${i}`}
                  className="ai-result-card ai-finding-card"
                >
                  <div className="ai-finding-head">
                    <span className={`tag tag-${f.severity}`}>
                      {SEVERITY_LABEL[f.severity]}
                    </span>
                    {f.scene && <code className="t-caption">{f.scene}</code>}
                    {f.line && <code className="t-caption">^{f.line}</code>}
                    {item.stale && (
                      <span
                        className="tag tag-warn"
                        title={item.stale_reason ?? undefined}
                      >
                        本文変更あり
                      </span>
                    )}
                    <span className="grow" />
                    {f.file !== null && (
                      <button
                        type="button"
                        className="btn btn-link btn-sm"
                        onClick={() => adopt.onGoToFinding(f)}
                      >
                        移動
                      </button>
                    )}
                  </div>
                  <p>{f.message}</p>
                  {item.stale && item.stale_reason && (
                    <p className="t-caption t-3">{item.stale_reason}</p>
                  )}
                  <FindingFixDrawer
                    findingKey={`hist:${record.id}:${i}`}
                    originKind="finding_fix"
                    options={fixPlan.options}
                    blockedReason={fixPlan.blockedReason}
                    fixAi={adopt.findingFix}
                    onUndoRegistered={(u) =>
                      onUndoChange({ kind: "persistent", record: u })
                    }
                  />
                </article>
              );
            })
          )}
        </div>
      );
    }

    case "summary":
      return (
        <article className="ai-result-card">
          <p className="ai-history-pre">{payload.summary}</p>
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCopy("summary", payload.summary)}
            >
              {copiedId === "summary" ? "コピー済み" : "コピー"}
            </button>
            {targetFile !== null && targetScene !== null && (
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={busy}
                onClick={async () => {
                  onBusy(true);
                  onNotice(null);
                  try {
                    const res = await adopt.onAdoptSummary({
                      file: targetFile,
                      scene: targetScene,
                      summary: payload.summary,
                    });
                    onNotice(res.message);
                    if (
                      res.ok &&
                      res.changes !== undefined &&
                      res.changes.length > 0
                    ) {
                      onUndoChange({
                        kind: "summary",
                        label: `${targetScene} の summary を更新しました`,
                        scene: targetScene,
                        changes: res.changes,
                        priorSummaryCache: res.priorSummaryCache ?? null,
                        writtenSummaryCache: res.writtenSummaryCache ?? null,
                      });
                    }
                  } finally {
                    onBusy(false);
                  }
                }}
              >
                シーンの summary に採用
              </button>
            )}
          </div>
        </article>
      );

    case "draft": {
      const text = payload.lines.join("\n");
      return (
        <article className="ai-result-card">
          <pre className="ai-preview">{text}</pre>
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCopy("draft", text)}
            >
              {copiedId === "draft" ? "コピー済み" : "コピー"}
            </button>
            {canDirectAdopt && targetFile !== null && targetScene !== null && (
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={busy}
                onClick={async () => {
                  onBusy(true);
                  onNotice(null);
                  try {
                    const res = await adopt.onWriteDraft({
                      file: targetFile,
                      scene: targetScene,
                      body: payload.lines,
                      task: record.task_id,
                      model: record.model,
                    });
                    onNotice(res.message);
                    if (
                      res.ok &&
                      res.changes !== undefined &&
                      res.changes.length > 0
                    ) {
                      onUndoChange({
                        kind: "persistent",
                        record: {
                          id: Date.now(),
                          kind: "story",
                          label: `${targetScene} へ下書きを書き込みました`,
                          changes: res.changes,
                          priorLineProvenance: res.priorLineProvenance ?? [],
                        },
                      });
                    }
                  } finally {
                    onBusy(false);
                  }
                }}
              >
                スタブへ書き込む
              </button>
            )}
          </div>
        </article>
      );
    }

    case "plot":
      return (
        <article className="ai-result-card">
          <pre className="ai-preview">{payload.text}</pre>
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCopy("plot", payload.text)}
            >
              {copiedId === "plot" ? "コピー済み" : "コピー"}
            </button>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={busy}
              onClick={async () => {
                onBusy(true);
                onNotice(null);
                const capturedSession = sessionIdRef.current;
                try {
                  const synopses = await readSynopses();
                  if (sessionIdRef.current !== capturedSession) {
                    onNotice("作品が切り替わったため採用を中止しました");
                    return;
                  }
                  const route = payload.route ?? null;
                  const existing = synopses.synopses.find(
                    (f) => f.route === route,
                  );
                  const written = await adoptPlotDraft(
                    route,
                    existing?.file ?? null,
                    existing?.text ?? null,
                    payload.text,
                    record.task_id,
                    record.model,
                    capturedSession,
                  );
                  if (written.kind === "saved") {
                    adopt.findingFix.onPlotWritten();
                    onNotice(`${written.file} へあらすじを採用しました`);
                    onUndoChange({
                      kind: "persistent",
                      record: {
                        id: Date.now(),
                        kind: "story",
                        label: `${written.file} のあらすじを更新しました`,
                        changes: [
                          {
                            path: written.file,
                            before: written.before,
                            after: written.text,
                          },
                        ],
                        priorFieldProvenance:
                          written.prior_provenance != null
                            ? [written.prior_provenance]
                            : [],
                      },
                    });
                  } else {
                    onNotice(
                      "あらすじファイルが他で変更されたため採用できませんでした（最新を確認してください）",
                    );
                  }
                } catch (err: unknown) {
                  onNotice(String(err));
                } finally {
                  onBusy(false);
                }
              }}
            >
              あらすじとして採用
            </button>
          </div>
        </article>
      );

    case "branches":
      return (
        <BranchProposals
          result={{
            kind: "ok",
            run: 0,
            scene: targetScene,
            summary: null,
            summaryProblem: null,
            proposals: [],
            model: record.model,
            written: null,
            wroteOk: false,
            skeleton: [],
            branches: payload.proposals,
            ideas: [],
            ideaCandidates: [],
            fields: [],
            created: [],
            notes: [],
            unread: [],
            tokens: "",
          }}
          scenes={adopt.scenes}
          hidden={adopt.findingFix.branchHidden}
          keyPrefix={`hist:${record.id}`}
          onReject={adopt.findingFix.onRejectBranch}
          onAdopt={async (proposal, key, model) => {
            const res = await adopt.findingFix.onAdoptBranch(
              proposal,
              key,
              model,
              record.task_id,
            );
            if (res.ok && res.changes.length > 0) {
              onUndoChange({
                kind: "persistent",
                record: {
                  id: Date.now(),
                  kind: "story",
                  label: `分岐案「${proposal.name}」を採用しました`,
                  changes: res.changes,
                  priorLineProvenance: res.priorLineProvenance,
                  resetBranchKey: key,
                },
              });
            }
            return res.message;
          }}
        />
      );

    case "field_candidates":
      return (
        <div className="ai-history-cards">
          {payload.candidates.map((cand: FieldCandidate, i: number) => (
            <article
              // biome-ignore lint/suspicious/noArrayIndexKey: 履歴内の候補順序は固定
              key={`${cand.label}-${i}`}
              className="ai-result-card"
            >
              <strong>{cand.label}</strong>
              {cand.reason && <p className="t-caption t-3">{cand.reason}</p>}
              <ul className="ai-field-cand-list">
                {cand.fields.map((f) => (
                  <li key={f.key}>
                    <code>{f.key}</code>：{proposalValueText(f.value)}
                  </li>
                ))}
              </ul>
              <div className="ai-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() =>
                    onCopy(
                      `fc-${i}`,
                      cand.fields
                        .map((f) => `${f.key}: ${proposalValueText(f.value)}`)
                        .join("\n"),
                    )
                  }
                >
                  {copiedId === `fc-${i}` ? "コピー済み" : "コピー"}
                </button>
                {payload.entry_path != null && (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    disabled={busy}
                    onClick={async () => {
                      const entryPath = payload.entry_path;
                      if (entryPath == null) return;
                      onBusy(true);
                      onNotice(null);
                      const capturedSession = sessionIdRef.current;
                      try {
                        const bible = await readBible();
                        if (sessionIdRef.current !== capturedSession) {
                          onNotice("作品が切り替わったため採用を中止しました");
                          return;
                        }
                        const ef = bible.files.find(
                          (f) => f.path === entryPath,
                        );
                        if (ef == null || ef.text === null) {
                          onNotice(
                            `${entryPath} が見つからないため採用できません`,
                          );
                          return;
                        }
                        const allowed = payload.allowed_keys ?? null;
                        const items: FieldAdoptItem[] = cand.fields
                          .filter(
                            (f) => allowed === null || allowed.includes(f.key),
                          )
                          .map((f) => ({
                            key: f.key,
                            value: f.value,
                            mode: "replace",
                          }));
                        if (items.length === 0) {
                          onNotice("採用できる項目がありません");
                          return;
                        }
                        const res = await adopt.findingFix.onAdoptEntryBatch({
                          entryPath,
                          seen: ef.text,
                          items,
                          taskId: record.task_id,
                          model: record.model,
                        });
                        if (res.error !== null) {
                          onNotice(res.error);
                        } else {
                          onNotice(
                            `${entryPath} へ「${cand.label}」を採用しました`,
                          );
                          if (res.changes.length > 0) {
                            onUndoChange({
                              kind: "persistent",
                              record: {
                                id: Date.now(),
                                kind: "bible",
                                label: `${entryPath} へ候補を採用しました`,
                                changes: res.changes,
                                priorFieldProvenance: res.priorProvenance,
                              },
                            });
                          }
                        }
                      } catch (err: unknown) {
                        onNotice(String(err));
                      } finally {
                        onBusy(false);
                      }
                    }}
                  >
                    この候補を反映
                  </button>
                )}
              </div>
            </article>
          ))}
        </div>
      );

    case "concept":
      return conceptPreview === null ? (
        <p className="context-faint">企画書の差分を照らし合わせています…</p>
      ) : (
        <FieldProposals
          written={conceptPreview}
          run={`hist-${record.id}`}
          decisions={adopt.findingFix.fieldDecisions}
          onReject={(p) =>
            adopt.findingFix.onRejectField(`hist-${record.id}`, p)
          }
          onAdopt={async (p) => {
            const runKey = `hist-${record.id}`;
            const beforeText = conceptPreview.text;
            const res = await adopt.findingFix.onAdoptField(
              runKey,
              p,
              conceptPreview,
              record.task_id,
              record.model,
            );
            if (res.error === null) {
              const changes = res.changes ?? [];
              const beforeOnDisk = changes[0]?.before;
              const safeToAdvanceSeen =
                changes.length === 0 ||
                beforeOnDisk === beforeText ||
                (beforeOnDisk === null && beforeText === "");
              if (res.newText !== undefined && safeToAdvanceSeen) {
                onUpdateConceptText(res.newText);
              }
              if (changes.length > 0) {
                onUndoChange({
                  kind: "persistent",
                  record: {
                    id: Date.now(),
                    kind: "bible",
                    label: `企画書の ${p.key} を更新しました`,
                    changes,
                    priorFieldProvenance: res.priorProvenance ?? [],
                    resetField: { run: runKey, proposal: p, beforeText },
                  },
                });
              }
            }
            return res.error;
          }}
        />
      );

    case "entries":
      return entriesPreview === null ? (
        <p className="context-faint">設定DBの差分を照らし合わせています…</p>
      ) : (
        <div className="ai-history-cards">
          {entriesPreview.notes.map((n) => (
            <p key={n} className="context-faint ai-prepared-note">
              {n}
            </p>
          ))}
          {entriesPreview.written.map((w) => (
            <FieldProposals
              key={w.file}
              written={w}
              run={`hist-${record.id}-${w.file}`}
              decisions={adopt.findingFix.fieldDecisions}
              onReject={(p) =>
                adopt.findingFix.onRejectField(`hist-${record.id}-${w.file}`, p)
              }
              onAdopt={async (p) => {
                const runKey = `hist-${record.id}-${w.file}`;
                const beforeText = w.text;
                const res = await adopt.findingFix.onAdoptField(
                  runKey,
                  p,
                  w,
                  record.task_id,
                  record.model,
                );
                if (res.error === null) {
                  const changes = res.changes ?? [];
                  const beforeOnDisk = changes[0]?.before;
                  const safeToAdvanceSeen =
                    changes.length === 0 ||
                    beforeOnDisk === beforeText ||
                    (beforeOnDisk === null && beforeText === "");
                  if (res.newText !== undefined && safeToAdvanceSeen) {
                    onUpdateEntryText(w.file, res.newText);
                  }
                  if (changes.length > 0) {
                    onUndoChange({
                      kind: "persistent",
                      record: {
                        id: Date.now(),
                        kind: "bible",
                        label: `${w.file} の ${p.key} を更新しました`,
                        changes,
                        priorFieldProvenance: res.priorProvenance ?? [],
                        resetField: { run: runKey, proposal: p, beforeText },
                      },
                    });
                  }
                }
                return res.error;
              }}
            />
          ))}
          {entriesPreview.pending.length > 0 && (
            <PendingEntriesPanel
              entries={entriesPreview.pending}
              onCreate={async (entry) => {
                const res = await adopt.findingFix.onCreateEntry(
                  entry,
                  record.task_id,
                  record.model,
                );
                if (res.created !== undefined) {
                  onUndoChange({
                    kind: "persistent",
                    record: {
                      id: Date.now(),
                      kind: "created_entry",
                      label: `${res.created.path} を作成しました`,
                      path: res.created.path,
                      expectedText: res.created.text,
                      priorFieldProvenance: res.created.priorProvenance,
                    },
                  });
                }
                return res.error;
              }}
            />
          )}
        </div>
      );

    case "idea_candidates":
      return (
        <div className="ai-history-cards">
          {payload.candidates.map((c, i) => (
            <article
              // biome-ignore lint/suspicious/noArrayIndexKey: 履歴内の候補順序は固定
              key={`${c.title}-${i}`}
              className="ai-result-card"
            >
              <strong>{c.title}</strong>
              <p className="ai-history-pre">{c.body}</p>
              {c.tags.length > 0 && (
                <p className="t-caption t-3">タグ：{c.tags.join("・")}</p>
              )}
              <div className="ai-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => onCopy(`idea-${i}`, `${c.title}\n${c.body}`)}
                >
                  {copiedId === `idea-${i}` ? "コピー済み" : "コピー"}
                </button>
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  disabled={busy}
                  onClick={async () => {
                    onBusy(true);
                    onNotice(null);
                    try {
                      const res = await adopt.onAddIdeas({
                        candidates: [c],
                        task: record.task_id,
                        model: record.model,
                      });
                      onNotice(res.message);
                    } finally {
                      onBusy(false);
                    }
                  }}
                >
                  アイデアメモに追加（取り消し不可）
                </button>
              </div>
            </article>
          ))}
        </div>
      );

    case "skeleton":
      return (
        <div className="ai-history-cards">
          {payload.scenes.map((s) => (
            <article key={s.id} className="ai-result-card">
              <strong>
                {s.id} · {s.title}
              </strong>
              {s.summary && <p className="t-small t-2">{s.summary}</p>}
            </article>
          ))}
          <div className="ai-skeleton-adopt">
            <label className="ai-allow">
              <input
                type="checkbox"
                checked={skeletonCreateNew}
                onChange={(e) => onSkeletonCreateNew(e.target.checked)}
              />
              <span>新しい章を作って書き込む（新規章は 1 手 Undo 不可）</span>
            </label>
            {skeletonCreateNew ? (
              <input
                type="text"
                className="input"
                placeholder="新しい章名（例：ch05）"
                value={skeletonNewName}
                onChange={(e) => onSkeletonNewName(e.target.value)}
              />
            ) : (
              <select
                className="select"
                value={skeletonChapter}
                onChange={(e) => onSkeletonChapter(e.target.value)}
              >
                {adopt.chapters.map((ch) => (
                  <option key={ch} value={ch}>
                    {ch}
                  </option>
                ))}
              </select>
            )}
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={
                busy ||
                (skeletonCreateNew
                  ? skeletonNewName.trim() === ""
                  : skeletonChapter === "")
              }
              onClick={async () => {
                onBusy(true);
                onNotice(null);
                try {
                  const res = await adopt.onWriteSkeleton({
                    file: skeletonCreateNew ? null : skeletonChapter,
                    newChapter: skeletonCreateNew
                      ? skeletonNewName.trim()
                      : null,
                    scenes: payload.scenes,
                    route: payload.route ?? null,
                    task: record.task_id,
                    model: record.model,
                  });
                  onNotice(res.message);
                  if (
                    res.ok &&
                    res.changes !== undefined &&
                    res.changes.length > 0
                  ) {
                    onUndoChange({
                      kind: "persistent",
                      record: {
                        id: Date.now(),
                        kind: "story",
                        label: "ルートの骨格を章末へ追加しました",
                        changes: res.changes,
                        priorLineProvenance: res.priorLineProvenance ?? [],
                      },
                    });
                  }
                } finally {
                  onBusy(false);
                }
              }}
            >
              骨格を書き込む
            </button>
          </div>
        </div>
      );

    case "continuation_candidates":
      return (
        <div className="ai-history-cards">
          {payload.candidates.map((c, i) => (
            <article
              // biome-ignore lint/suspicious/noArrayIndexKey: 履歴内の候補順序は固定
              key={`${c.label}-${i}`}
              className="ai-result-card"
            >
              <strong>{c.label}</strong>
              {c.reason && <p className="t-caption t-3">{c.reason}</p>}
              <pre className="ai-preview">{c.text}</pre>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onCopy(`cont-${i}`, c.text)}
              >
                {copiedId === `cont-${i}` ? "コピー済み" : "コピー"}
              </button>
            </article>
          ))}
        </div>
      );

    case "dialogue":
      return (
        <article className="ai-result-card">
          <pre className="ai-preview">{payload.text}</pre>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => onCopy("dialogue", payload.text)}
          >
            {copiedId === "dialogue" ? "コピー済み" : "コピー"}
          </button>
        </article>
      );

    case "plot_candidates":
      return (
        <div className="ai-history-cards">
          {payload.candidates.map((c, i) => (
            <article
              // biome-ignore lint/suspicious/noArrayIndexKey: 履歴内の候補順序は固定
              key={`${c.title}-${i}`}
              className="ai-result-card"
            >
              <strong>{c.title}</strong>
              <p>{c.summary}</p>
              <p className="t-caption t-3">{c.reason}</p>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onCopy(`pc-${i}`, `${c.title}\n${c.summary}`)}
              >
                {copiedId === `pc-${i}` ? "コピー済み" : "コピー"}
              </button>
            </article>
          ))}
        </div>
      );

    case "entry_questions":
      return (
        <div className="ai-history-cards">
          {payload.questions.map((q, i) => (
            <article
              // biome-ignore lint/suspicious/noArrayIndexKey: 履歴内の質問順序は固定
              key={`${q.question}-${i}`}
              className="ai-result-card"
            >
              <p>{q.question}</p>
              {q.intent && <p className="t-caption t-3">{q.intent}</p>}
              {q.keys.length > 0 && (
                <p className="t-caption t-3">関連項目：{q.keys.join("・")}</p>
              )}
            </article>
          ))}
        </div>
      );

    case "impact_findings":
      return (
        <div className="ai-history-cards">
          {payload.findings.map((f, i) => (
            <article
              // biome-ignore lint/suspicious/noArrayIndexKey: 履歴内の指摘順序は固定
              key={`${f.target_label}-${i}`}
              className="ai-result-card"
            >
              <div className="ai-finding-head">
                <span className={`tag tag-${f.severity}`}>
                  {SEVERITY_LABEL[f.severity]}
                </span>
                <strong>{f.target_label}</strong>
              </div>
              <p>{f.message}</p>
              {f.suggestion && (
                <p className="t-caption t-2">修正案：{f.suggestion}</p>
              )}
            </article>
          ))}
        </div>
      );

    case "ideas":
      return (
        <div className="ai-history-cards">
          {payload.suggestions.map((s, i) => (
            <article
              // biome-ignore lint/suspicious/noArrayIndexKey: 履歴内の分類順序は固定
              key={`${s.file}-${i}`}
              className="ai-result-card"
            >
              <strong>{s.file}</strong>
              {s.status && <p className="t-small">状態：{s.status}</p>}
              {s.tags.length > 0 && (
                <p className="t-caption t-3">タグ：{s.tags.join("・")}</p>
              )}
              {s.reason && <p className="t-caption t-3">{s.reason}</p>}
            </article>
          ))}
        </div>
      );

    case "translations": {
      return (
        <div className="ai-history-cards">
          {(payload.missing_line_ids?.length ?? 0) > 0 && (
            <p className="notice notice-warn">
              欠落行：
              {payload.missing_line_ids?.map((id) => `^${id}`).join("、")}
            </p>
          )}
          <TranslationProposalReview
            lang={payload.lang}
            items={payload.items}
            resetKey={`hist-tr:${record.id}`}
            taskId={record.task_id}
            model={record.model}
            sessionId={adopt.sessionId}
            liveChecks={liveTranslationMap}
            hasYamlComments={prodHasYamlComments}
            disabled={busy || !canDirectAdopt}
            onNotice={onNotice}
            onAdopted={(report, appliedIds) => {
              adopt.onProductionMutated?.({
                file: report.file,
                lang: payload.lang,
              });
              if (selectedIdRef.current !== record.id) return;
              if (report.undo_token != null) {
                onUndoChange({
                  kind: "production",
                  label: `${report.file} へ ${appliedIds.length} 行の翻訳を再採用しました`,
                  undoToken: report.undo_token,
                  file: report.file,
                  lang: payload.lang,
                });
              }
              onReloadDetail();
            }}
          />
        </div>
      );
    }

    case "acting_notes": {
      return (
        <div className="ai-history-cards">
          <ActingNoteProposalReview
            items={payload.items}
            resetKey={`hist-an:${record.id}`}
            taskId={record.task_id}
            model={record.model}
            sessionId={adopt.sessionId}
            liveChecks={liveActingNoteMap}
            hasYamlComments={prodHasYamlComments}
            disabled={busy || !canDirectAdopt}
            onNotice={onNotice}
            onAdopted={(report) => {
              adopt.onProductionMutated?.({ file: report.file });
              if (selectedIdRef.current !== record.id) return;
              if (report.undo_token != null) {
                onUndoChange({
                  kind: "production",
                  label: `${report.file} へ ${report.applied.length} 件の演技メモを再採用しました`,
                  undoToken: report.undo_token,
                  file: report.file,
                });
              }
              onReloadDetail();
            }}
          />
        </div>
      );
    }
  }
}
