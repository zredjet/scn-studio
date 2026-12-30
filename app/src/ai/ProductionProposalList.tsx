// 実制作 AI 提案（多言語翻訳・収録演技メモ）の共通レビュー＆安全採用リスト（T6-11・T6-12、D105）。
// 単発ワークベンチ・一括翻訳バッチ・並列比較・実行履歴で同一の保護ルールと編集・採用 UI を共有する。

import { useEffect, useMemo, useRef, useState } from "react";
import { adoptComments, adoptTranslations, copyText } from "../core/api.ts";
import type {
  ActingNoteProposalItem,
  CommentAdoptMode,
  CommentAdoptReport,
  LiveActingNoteCheck,
  LiveTranslationCheck,
  TranslateProposalResolution,
  TranslationAdoptReport,
  TranslationProposalItem,
} from "../core/types.ts";
import {
  buildCommentAdoptItems,
  buildTranslationAdoptItems,
  COMMENT_ADOPT_MODE_LABEL,
  defaultSelectedActingNoteLines,
  defaultSelectedTranslationLines,
  isSafeAutoAdoptTranslation,
  LINE_KIND_LABEL,
  TRANSLATION_STATE_LABEL,
  translationOriginLabel,
  validateTranslationDraft,
} from "./production.ts";

const RESOLUTION_LABEL: Readonly<Record<TranslateProposalResolution, string>> =
  {
    pending: "未採用",
    adopted: "採用済み",
    rejected: "却下済み",
  };

export interface TranslationProposalReviewProps {
  readonly lang: string;
  readonly items: readonly TranslationProposalItem[];
  readonly resetKey: string;
  readonly taskId: string;
  readonly model: string;
  readonly sessionId: number | null;
  readonly liveChecks?: Readonly<Record<string, LiveTranslationCheck>>;
  readonly resolutions?: Readonly<Record<string, TranslateProposalResolution>>;
  readonly hasYamlComments?: boolean;
  readonly disabled?: boolean;
  readonly lockedNote?: string | null;
  readonly onBeforeAdopt?: () => boolean;
  readonly onAdoptEnd?: (applied: boolean) => void;
  readonly onAdopted: (
    report: TranslationAdoptReport,
    adoptedLineIds: readonly string[],
  ) => void | Promise<void>;
  readonly onRejectLines?: (lineIds: readonly string[]) => void | Promise<void>;
  readonly onRestoreLines?: (
    lineIds: readonly string[],
  ) => void | Promise<void>;
  readonly onNotice?: (message: string) => void;
}

export function TranslationProposalReview({
  lang,
  items,
  resetKey,
  taskId,
  model,
  sessionId,
  liveChecks,
  resolutions,
  hasYamlComments = false,
  disabled = false,
  lockedNote = null,
  onBeforeAdopt,
  onAdoptEnd,
  onAdopted,
  onRejectLines,
  onRestoreLines,
  onNotice,
}: TranslationProposalReviewProps) {
  const [selectedLines, setSelectedLines] = useState<ReadonlySet<string>>(() =>
    defaultSelectedTranslationLines(items, liveChecks, resolutions),
  );
  const [editedTexts, setEditedTexts] = useState<ReadonlyMap<string, string>>(
    () => new Map(),
  );
  const [allowReplaceLines, setAllowReplaceLines] = useState<
    ReadonlySet<string>
  >(() => new Set());
  const [busy, setBusy] = useState(false);
  const [lastReport, setLastReport] = useState<TranslationAdoptReport | null>(
    null,
  );
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const itemsRef = useRef(items);
  itemsRef.current = items;
  const liveChecksRef = useRef(liveChecks);
  liveChecksRef.current = liveChecks;
  const resolutionsRef = useRef(resolutions);
  resolutionsRef.current = resolutions;

  // resetKey が変わったときだけ編集ドラフト・選択状態を初期化する（ライブ照合やフィルタ配列の再生成で編集中ドラフトを消さない）。
  useEffect(() => {
    void resetKey;
    setSelectedLines(
      defaultSelectedTranslationLines(
        itemsRef.current,
        liveChecksRef.current,
        resolutionsRef.current,
      ),
    );
    setEditedTexts(new Map());
    setAllowReplaceLines(new Set());
    setLastReport(null);
    setError(null);
    setCopied(false);
  }, [resetKey]);

  // ライブ照合・採用済み状態の変化時は、不適合・採用済みになった行だけを選択から非破壊除外する。
  useEffect(() => {
    const validIds = new Set(items.map((it) => it.line));
    setSelectedLines((prev) => {
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        const live = liveChecks?.[id] ?? null;
        const res = resolutions?.[id];
        if (
          !validIds.has(id) ||
          (live !== null && !live.adoptable) ||
          res === "adopted"
        ) {
          changed = true;
        } else {
          next.add(id);
        }
      }
      return changed ? next : prev;
    });
  }, [items, liveChecks, resolutions]);

  const safeCount = useMemo(
    () =>
      items.filter((item) =>
        isSafeAutoAdoptTranslation(item, liveChecks?.[item.line] ?? null, {
          resolution: resolutions?.[item.line],
          draftText: editedTexts.get(item.line),
        }),
      ).length,
    [items, liveChecks, resolutions, editedTexts],
  );

  const selectedAdoptableCount = useMemo(
    () =>
      buildTranslationAdoptItems({
        items,
        selectedLines,
        editedTexts,
        allowReplaceLines,
        liveChecks,
        resolutions,
      }).length,
    [
      items,
      selectedLines,
      editedTexts,
      allowReplaceLines,
      liveChecks,
      resolutions,
    ],
  );

  const rejectableSelectedIds = useMemo(
    () =>
      items
        .filter(
          (item) =>
            selectedLines.has(item.line) &&
            resolutions?.[item.line] !== "adopted" &&
            resolutions?.[item.line] !== "rejected",
        )
        .map((item) => item.line),
    [items, selectedLines, resolutions],
  );

  const toggleLine = (lineId: string) => {
    setSelectedLines((prev) => {
      const next = new Set(prev);
      if (next.has(lineId)) next.delete(lineId);
      else next.add(lineId);
      return next;
    });
  };

  const toggleAllowReplace = (lineId: string, checked: boolean) => {
    setAllowReplaceLines((prev) => {
      const next = new Set(prev);
      if (checked) next.add(lineId);
      else next.delete(lineId);
      return next;
    });
    if (checked) {
      setSelectedLines((prev) => new Set(prev).add(lineId));
    } else {
      setSelectedLines((prev) => {
        const next = new Set(prev);
        next.delete(lineId);
        return next;
      });
    }
  };

  const runAdopt = async (safeOnly: boolean) => {
    if (busy || disabled) return;
    const adoptItems = buildTranslationAdoptItems({
      items,
      selectedLines,
      editedTexts,
      allowReplaceLines,
      safeOnly,
      liveChecks,
      resolutions,
    });
    if (adoptItems.length === 0) {
      setError(
        safeOnly
          ? "安全に採用できる未訳・AI旧訳の行がありません"
          : "採用対象として選択されている行がありません",
      );
      return;
    }
    if (onBeforeAdopt !== undefined && !onBeforeAdopt()) {
      return;
    }
    setBusy(true);
    setError(null);
    let appliedAny = false;
    try {
      const report = await adoptTranslations({
        lang,
        items: adoptItems,
        task: taskId,
        model,
        expectedSessionId: sessionId,
      });
      setLastReport(report);
      if (report.applied.length > 0) {
        appliedAny = true;
        const appliedSet = new Set(report.applied);
        setSelectedLines((prev) => {
          const next = new Set(prev);
          for (const id of appliedSet) next.delete(id);
          return next;
        });
        await onAdopted(report, report.applied);
      } else if (report.skipped.length > 0) {
        onNotice?.(
          `すべての行がスキップされました（${report.skipped.length}件）`,
        );
      }
    } catch (err: unknown) {
      setError(String(err));
    } finally {
      setBusy(false);
      onAdoptEnd?.(appliedAny);
    }
  };

  const handleCopy = async () => {
    const text = items
      .map((it) => `${it.line}: ${editedTexts.get(it.line) ?? it.text}`)
      .join("\n");
    const ok = await copyText(text);
    setCopied(ok);
    onNotice?.(
      ok ? "翻訳案をクリップボードへコピーしました" : "コピーできませんでした",
    );
  };

  if (items.length === 0) {
    return <p className="context-empty">翻訳案はありません。</p>;
  }

  return (
    <div className="ai-prod-review">
      {lockedNote !== null && <p className="t-caption t-3">{lockedNote}</p>}
      {hasYamlComments && (
        <p className="notice notice-warn">
          i18n/{lang}.yaml に手書きの #
          コメントがあります。採用して保存すると手書きコメント行は再整形で失われます。
        </p>
      )}
      <div className="ai-prod-toolbar">
        <button
          type="button"
          className="btn btn-primary btn-sm"
          disabled={disabled || busy || selectedAdoptableCount === 0}
          onClick={() => void runAdopt(false)}
        >
          {busy
            ? "採用しています…"
            : `選択した案を採用（${selectedAdoptableCount}行）`}
        </button>
        <button
          type="button"
          className="btn btn-sm"
          disabled={disabled || busy || safeCount === 0}
          title="未訳行と AI 生成の旧訳（原文変更あり）のみを安全に採用します。人間訳・編集済み訳・却下済み・警告あり行は上書きしません"
          onClick={() => void runAdopt(true)}
        >
          安全な未訳・AI旧訳のみ採用（{safeCount}行）
        </button>
        {onRejectLines !== undefined && (
          <button
            type="button"
            className="btn btn-sm"
            disabled={disabled || busy || rejectableSelectedIds.length === 0}
            onClick={() => {
              const ids = rejectableSelectedIds;
              void onRejectLines(ids);
              setSelectedLines((prev) => {
                const next = new Set(prev);
                for (const id of ids) next.delete(id);
                return next;
              });
            }}
          >
            選択を却下（{rejectableSelectedIds.length}行）
          </button>
        )}
        <button
          type="button"
          className="btn btn-link btn-sm"
          disabled={busy}
          onClick={() =>
            setSelectedLines(
              defaultSelectedTranslationLines(
                items,
                liveChecks,
                resolutions,
                editedTexts,
              ),
            )
          }
        >
          安全行のみ選択
        </button>
        <button
          type="button"
          className="btn btn-link btn-sm"
          disabled={busy}
          onClick={() => setSelectedLines(new Set())}
        >
          選択解除
        </button>
        <span className="grow" />
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => void handleCopy()}
        >
          {copied ? "コピー済み" : "コピー"}
        </button>
      </div>

      {error !== null && (
        <p className="notice notice-danger" role="alert">
          {error}
        </p>
      )}
      {lastReport !== null && (
        <div className="notice">
          <p>
            {lastReport.file} へ {lastReport.applied.length} 行を採用しました
            {lastReport.skipped.length > 0
              ? `（スキップ ${lastReport.skipped.length} 行）`
              : ""}
            。
          </p>
          {lastReport.skipped.length > 0 && (
            <ul className="ai-prod-skip-list">
              {lastReport.skipped.map((s) => (
                <li key={`${s.line_id}-${s.code}`} className="t-caption">
                  <code>^{s.line_id}</code>：{s.reason}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      <div className="ai-prod-cards">
        {items.map((item) => {
          const live = liveChecks?.[item.line] ?? null;
          const res = resolutions?.[item.line];
          const isProtected =
            live?.protected_existing ?? item.protected_existing;
          const unadoptable = live !== null && !live.adoptable;
          const allowReplace = allowReplaceLines.has(item.line);
          const canCheck =
            !disabled &&
            !busy &&
            !unadoptable &&
            res !== "adopted" &&
            (!isProtected || allowReplace);
          const checked = canCheck && selectedLines.has(item.line);
          const currentDraft = editedTexts.get(item.line) ?? item.text;
          const isEdited = editedTexts.has(item.line);
          const liveWarnings = isEdited
            ? validateTranslationDraft(item.source_text, currentDraft)
            : Array.from(
                new Set([
                  ...item.warnings,
                  ...validateTranslationDraft(item.source_text, currentDraft),
                ]),
              );
          const stateLabel =
            TRANSLATION_STATE_LABEL[live?.live_state ?? item.baseline_state];
          const originText =
            (live?.live_text ?? item.baseline_text) != null
              ? translationOriginLabel(
                  live?.live_origin ?? item.baseline_origin,
                )
              : null;

          return (
            <article
              key={item.line}
              className={[
                "ai-result-card ai-prod-card",
                isProtected ? "is-protected" : null,
                unadoptable ? "is-blocked" : null,
                res === "adopted" ? "is-adopted" : null,
              ]
                .filter((c) => c !== null)
                .join(" ")}
            >
              <div className="ai-prod-card-head">
                <label className="ai-allow">
                  <input
                    type="checkbox"
                    checked={checked}
                    disabled={!canCheck}
                    onChange={() => toggleLine(item.line)}
                  />
                  <code className="mono t-caption">^{item.line}</code>
                </label>
                <span className="tag">{LINE_KIND_LABEL[item.line_kind]}</span>
                {item.speaker && <span className="tag">{item.speaker}</span>}
                <span
                  className={
                    item.baseline_state === "stale" ? "tag tag-warn" : "tag"
                  }
                >
                  {stateLabel}
                </span>
                {originText !== null && (
                  <span className="tag">{originText}</span>
                )}
                {isProtected && <span className="tag tag-warn">保護対象</span>}
                {res !== undefined && (
                  <span className={res === "adopted" ? "tag tag-ai" : "tag"}>
                    {RESOLUTION_LABEL[res]}
                  </span>
                )}
                {res === "rejected" && onRestoreLines !== undefined && (
                  <button
                    type="button"
                    className="btn btn-link btn-sm"
                    disabled={disabled || busy}
                    onClick={() => void onRestoreLines([item.line])}
                  >
                    未採用に戻す
                  </button>
                )}
                {unadoptable && live?.reason && (
                  <span className="tag tag-warn">{live.reason}</span>
                )}
              </div>

              <div className="ai-prod-source">
                <span className="t-caption t-3">原文</span>
                <p className="t-small">{item.source_text}</p>
              </div>

              {(live?.live_text ?? item.baseline_text) != null && (
                <div className="ai-prod-existing">
                  <span className="t-caption t-3">
                    既存の訳文（{originText ?? "記録なし"}）
                  </span>
                  <p className="t-small t-2">
                    {live?.live_text ?? item.baseline_text}
                  </p>
                </div>
              )}

              <div className="ai-prod-edit">
                <label
                  className="t-caption t-3"
                  htmlFor={`tr-edit-${resetKey}-${item.line}`}
                >
                  提案訳文（{lang}・編集してから採用可）
                </label>
                <textarea
                  id={`tr-edit-${resetKey}-${item.line}`}
                  className="notes-textarea"
                  rows={2}
                  disabled={
                    disabled || busy || unadoptable || res === "adopted"
                  }
                  value={currentDraft}
                  onChange={(e) => {
                    const nextVal = e.target.value;
                    setEditedTexts((prev) => {
                      const next = new Map(prev);
                      if (nextVal === item.text) next.delete(item.line);
                      else next.set(item.line, nextVal);
                      return next;
                    });
                  }}
                />
              </div>

              {item.note && (
                <p className="t-caption t-3">翻訳メモ：{item.note}</p>
              )}

              {liveWarnings.length > 0 && (
                <div className="notice notice-warn ai-prod-warnings">
                  {liveWarnings.map((w) => (
                    <p key={w} className="t-caption">
                      {w}
                    </p>
                  ))}
                </div>
              )}

              {isProtected && !unadoptable && res !== "adopted" && (
                <label className="ai-allow ai-prod-override-check">
                  <input
                    type="checkbox"
                    checked={allowReplace}
                    disabled={disabled || busy}
                    onChange={(e) =>
                      toggleAllowReplace(item.line, e.target.checked)
                    }
                  />
                  <span className="t-caption">
                    この行の既存訳（人間訳／編集済み／未計測／最新訳）の上書きを明示許可する
                  </span>
                </label>
              )}
            </article>
          );
        })}
      </div>
    </div>
  );
}

export interface ActingNoteProposalReviewProps {
  readonly items: readonly ActingNoteProposalItem[];
  readonly resetKey: string;
  readonly taskId: string;
  readonly model: string;
  readonly sessionId: number | null;
  readonly liveChecks?: Readonly<Record<string, LiveActingNoteCheck>>;
  readonly hasYamlComments?: boolean;
  readonly disabled?: boolean;
  readonly lockedNote?: string | null;
  readonly onBeforeAdopt?: () => boolean;
  readonly onAdoptEnd?: (applied: boolean) => void;
  readonly onAdopted: (report: CommentAdoptReport) => void | Promise<void>;
  readonly onNotice?: (message: string) => void;
}

export function ActingNoteProposalReview({
  items,
  resetKey,
  taskId,
  model,
  sessionId,
  liveChecks,
  hasYamlComments = false,
  disabled = false,
  lockedNote = null,
  onBeforeAdopt,
  onAdoptEnd,
  onAdopted,
  onNotice,
}: ActingNoteProposalReviewProps) {
  const [selectedLines, setSelectedLines] = useState<ReadonlySet<string>>(() =>
    defaultSelectedActingNoteLines(items, liveChecks),
  );
  const [editedTexts, setEditedTexts] = useState<ReadonlyMap<string, string>>(
    () => new Map(),
  );
  const [modeByLine, setModeByLine] = useState<
    ReadonlyMap<string, CommentAdoptMode>
  >(() => new Map());
  const [busy, setBusy] = useState(false);
  const [lastReport, setLastReport] = useState<CommentAdoptReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const itemsRef = useRef(items);
  itemsRef.current = items;
  const liveChecksRef = useRef(liveChecks);
  liveChecksRef.current = liveChecks;

  useEffect(() => {
    void resetKey;
    setSelectedLines(
      defaultSelectedActingNoteLines(itemsRef.current, liveChecksRef.current),
    );
    setEditedTexts(new Map());
    setModeByLine(new Map());
    setLastReport(null);
    setError(null);
    setCopied(false);
  }, [resetKey]);

  useEffect(() => {
    const validIds = new Set(items.map((it) => it.line));
    setSelectedLines((prev) => {
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        const live = liveChecks?.[id] ?? null;
        if (!validIds.has(id) || (live !== null && !live.adoptable)) {
          changed = true;
        } else {
          next.add(id);
        }
      }
      return changed ? next : prev;
    });
  }, [items, liveChecks]);

  const adoptableCount = useMemo(
    () =>
      buildCommentAdoptItems({
        items,
        selectedLines,
        editedTexts,
        modeByLine,
        liveChecks,
      }).length,
    [items, selectedLines, editedTexts, modeByLine, liveChecks],
  );

  const toggleLine = (lineId: string) => {
    setSelectedLines((prev) => {
      const next = new Set(prev);
      if (next.has(lineId)) next.delete(lineId);
      else next.add(lineId);
      return next;
    });
  };

  const runAdopt = async () => {
    if (busy || disabled) return;
    const adoptItems = buildCommentAdoptItems({
      items,
      selectedLines,
      editedTexts,
      modeByLine,
      liveChecks,
    });
    if (adoptItems.length === 0) {
      setError("採用対象として選択されている演技メモがありません");
      return;
    }
    if (onBeforeAdopt !== undefined && !onBeforeAdopt()) {
      return;
    }
    setBusy(true);
    setError(null);
    let appliedAny = false;
    try {
      const report = await adoptComments({
        items: adoptItems,
        task: taskId,
        model,
        expectedSessionId: sessionId,
      });
      setLastReport(report);
      if (report.applied.length > 0) {
        appliedAny = true;
        const appliedSet = new Set(report.applied);
        setSelectedLines((prev) => {
          const next = new Set(prev);
          for (const id of appliedSet) next.delete(id);
          return next;
        });
        await onAdopted(report);
      } else if (report.skipped.length > 0) {
        onNotice?.(
          `すべての行がスキップされました（${report.skipped.length}件）`,
        );
      }
    } catch (err: unknown) {
      setError(String(err));
    } finally {
      setBusy(false);
      onAdoptEnd?.(appliedAny);
    }
  };

  const handleCopy = async () => {
    const text = items
      .map((it) => `${it.line}: ${editedTexts.get(it.line) ?? it.formatted}`)
      .join("\n");
    const ok = await copyText(text);
    setCopied(ok);
    onNotice?.(
      ok
        ? "演技メモ案をクリップボードへコピーしました"
        : "コピーできませんでした",
    );
  };

  if (items.length === 0) {
    return <p className="context-empty">演技メモ案はありません。</p>;
  }

  return (
    <div className="ai-prod-review">
      {lockedNote !== null && <p className="t-caption t-3">{lockedNote}</p>}
      {hasYamlComments && (
        <p className="notice notice-warn">
          notes/comments.yaml に手書きの #
          コメントがあります。採用して保存すると手書きコメント行は再整形で失われます。
        </p>
      )}
      <div className="ai-prod-toolbar">
        <button
          type="button"
          className="btn btn-primary btn-sm"
          disabled={disabled || busy || adoptableCount === 0}
          onClick={() => void runAdopt()}
        >
          {busy
            ? "採用しています…"
            : `選択した演技メモを採用（${adoptableCount}件）`}
        </button>
        <button
          type="button"
          className="btn btn-link btn-sm"
          disabled={busy}
          onClick={() =>
            setSelectedLines(defaultSelectedActingNoteLines(items, liveChecks))
          }
        >
          未記入行のみ選択
        </button>
        <button
          type="button"
          className="btn btn-link btn-sm"
          disabled={busy}
          onClick={() => setSelectedLines(new Set())}
        >
          選択解除
        </button>
        <span className="grow" />
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => void handleCopy()}
        >
          {copied ? "コピー済み" : "コピー"}
        </button>
      </div>

      {error !== null && (
        <p className="notice notice-danger" role="alert">
          {error}
        </p>
      )}
      {lastReport !== null && (
        <div className="notice">
          <p>
            {lastReport.file} へ {lastReport.applied.length}{" "}
            件の演技メモを採用しました
            {lastReport.skipped.length > 0
              ? `（スキップ ${lastReport.skipped.length} 件）`
              : ""}
            。
          </p>
          {lastReport.skipped.length > 0 && (
            <ul className="ai-prod-skip-list">
              {lastReport.skipped.map((s) => (
                <li key={`${s.line_id}-${s.code}`} className="t-caption">
                  <code>^{s.line_id}</code>：{s.reason}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      <div className="ai-prod-cards">
        {items.map((item) => {
          const live = liveChecks?.[item.line] ?? null;
          const unadoptable = live !== null && !live.adoptable;
          const existingText = live?.live_text ?? item.existing_text ?? null;
          const existingKind = live?.live_kind ?? item.existing_kind ?? null;
          const hasExisting =
            existingText !== null && existingText.trim() !== "";
          const canCheck = !disabled && !busy && !unadoptable;
          const checked = canCheck && selectedLines.has(item.line);
          const currentDraft = editedTexts.get(item.line) ?? item.formatted;
          const currentMode = modeByLine.get(item.line) ?? "append";

          return (
            <article
              key={item.line}
              className={[
                "ai-result-card ai-prod-card",
                hasExisting ? "is-protected" : null,
                unadoptable ? "is-blocked" : null,
              ]
                .filter((c) => c !== null)
                .join(" ")}
            >
              <div className="ai-prod-card-head">
                <label className="ai-allow">
                  <input
                    type="checkbox"
                    checked={checked}
                    disabled={!canCheck}
                    onChange={() => toggleLine(item.line)}
                  />
                  <code className="mono t-caption">^{item.line}</code>
                </label>
                <span className="tag">{LINE_KIND_LABEL[item.line_kind]}</span>
                {item.speaker && <span className="tag">{item.speaker}</span>}
                {item.emotion && (
                  <span className="tag tag-ai">{item.emotion}</span>
                )}
                {item.tempo && <span className="tag">{item.tempo}</span>}
                {hasExisting && (
                  <span className="tag tag-warn">既存メモあり</span>
                )}
                {unadoptable && live?.reason && (
                  <span className="tag tag-warn">{live.reason}</span>
                )}
              </div>

              <div className="ai-prod-source">
                <span className="t-caption t-3">原文</span>
                <p className="t-small">{item.source_text}</p>
              </div>

              {hasExisting && (
                <div className="ai-prod-existing">
                  <span className="t-caption t-3">
                    既存の行メモ
                    {existingKind ? `（[${existingKind}]）` : ""}
                    {item.existing_origin
                      ? ` · ${translationOriginLabel(item.existing_origin)}`
                      : ""}
                  </span>
                  <p className="t-small t-2">{existingText}</p>
                  <label className="ai-prod-mode-row">
                    <span className="t-caption t-2">採用時の反映方法</span>
                    <select
                      className="select"
                      value={currentMode}
                      disabled={disabled || busy || unadoptable}
                      onChange={(e) => {
                        const mode = e.target.value as CommentAdoptMode;
                        setModeByLine((prev) =>
                          new Map(prev).set(item.line, mode),
                        );
                      }}
                    >
                      {(["append", "skip_if_exists", "replace"] as const).map(
                        (m) => (
                          <option key={m} value={m}>
                            {COMMENT_ADOPT_MODE_LABEL[m]}
                          </option>
                        ),
                      )}
                    </select>
                  </label>
                </div>
              )}

              <div className="ai-prod-edit">
                <label
                  className="t-caption t-3"
                  htmlFor={`an-edit-${resetKey}-${item.line}`}
                >
                  提案演技メモ（種別：収録・編集してから採用可）
                </label>
                <textarea
                  id={`an-edit-${resetKey}-${item.line}`}
                  className="notes-textarea"
                  rows={2}
                  disabled={disabled || busy || unadoptable}
                  value={currentDraft}
                  onChange={(e) => {
                    const nextVal = e.target.value;
                    setEditedTexts((prev) => {
                      const next = new Map(prev);
                      if (nextVal === item.formatted) next.delete(item.line);
                      else next.set(item.line, nextVal);
                      return next;
                    });
                  }}
                />
              </div>
            </article>
          );
        })}
      </div>
    </div>
  );
}
