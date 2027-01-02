// 章プロット＆波及スタジオ（解像度 L2：選択ルート縦レーン・余白分岐帯・要約変更の書き直し字数プレビュー・範囲下書き委任。T7-05、D106）。

import { useEffect, useMemo, useRef, useState } from "react";
import { isComposingKey } from "../bible/fields.ts";
import {
  editSceneCard,
  markSceneReviewed,
  sceneSummaryImpact,
} from "../core/api.ts";
import type {
  ReviewSummary,
  SceneSummary,
  StoryWrittenResult,
  Summary,
  SummaryChangeImpact,
} from "../core/types.ts";
import { cardValueProblem } from "../graph/plot.ts";
import { sceneMark } from "../scenes/list.ts";
import { SceneMarkView } from "../scenes/SceneMark.tsx";
import { AiMark } from "../shell/AiMark.tsx";
import { formatChars } from "../shell/scene.ts";
import {
  buildChapterLaneView,
  formatSummaryImpact,
  type StoryResolution,
} from "./model.ts";
import { StoryResolutionBar } from "./StoryResolutionBar.tsx";

interface Props {
  readonly summary: Summary;
  readonly reviewSummary: ReviewSummary | null;
  readonly reviewError?: string | null;
  readonly openSeq: number;
  readonly sessionId: number | null;
  readonly chapters: readonly string[];
  readonly activeChapter: string;
  readonly activeRoute: string | null;
  readonly currentScene: string | null;
  readonly dirtyChapters: ReadonlySet<string>;
  readonly onActiveChapter: (file: string) => void;
  readonly onActiveRoute: (route: string | null) => void;
  readonly onResolution: (next: StoryResolution) => void;
  readonly onOpenScene: (scene: SceneSummary) => void;
  readonly onStoryWritten: (result: StoryWrittenResult) => void;
  readonly onReviewUpdated: (
    summary: ReviewSummary,
    originSessionId: number | null,
  ) => void;
  readonly onJumpFirstUnread: () => void;
  /** スタブ 1 件を AI で下書きする（既存 draft_stub へ委譲）。 */
  readonly onDraftStub: (sceneId: string) => void;
  /** 章の自律下書き（既存 AI 画面の自律タスクへ対象章を指定して遷移）。 */
  readonly onOpenChapterAuto: (chapterFile: string) => void;
  readonly aiBusy: boolean;
}

export function ChapterDraftView({
  summary,
  reviewSummary,
  reviewError = null,
  openSeq,
  sessionId,
  chapters,
  activeChapter,
  activeRoute,
  currentScene,
  dirtyChapters,
  onActiveChapter,
  onActiveRoute,
  onResolution,
  onOpenScene,
  onStoryWritten,
  onReviewUpdated,
  onJumpFirstUnread,
  onDraftStub,
  onOpenChapterAuto,
  aiBusy,
}: Props) {
  const [focusedSceneId, setFocusedSceneId] = useState<string | null>(
    currentScene,
  );
  const [impact, setImpact] = useState<SummaryChangeImpact | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draftSummary, setDraftSummary] = useState("");
  const [selectedStubs, setSelectedStubs] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [bypassGateFor, setBypassGateFor] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<{
    readonly ok: boolean;
    readonly message: string;
  } | null>(null);

  const editInputRef = useRef<HTMLInputElement | null>(null);
  const sessionRef = useRef({ openSeq, sessionId });
  sessionRef.current = { openSeq, sessionId };
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const lane = useMemo(
    () =>
      buildChapterLaneView(summary, reviewSummary, activeChapter, activeRoute),
    [summary, reviewSummary, activeChapter, activeRoute],
  );

  // 章・ルート・作品が変わったら編集状態・選択・通知をクリアする。
  useEffect(() => {
    void openSeq;
    void lane.file;
    void activeRoute;
    setEditingId(null);
    setSelectedStubs(new Set());
    setFeedback(null);
  }, [openSeq, lane.file, activeRoute]);

  useEffect(() => {
    if (editingId !== null) {
      editInputRef.current?.focus();
    }
  }, [editingId]);

  // フォーカス対象は常に現在の章レーン内に存在するシーンへ正規化する（他章の古いIDを持ち越さない）。
  const effectiveFocusedId = useMemo(() => {
    if (
      focusedSceneId !== null &&
      lane.scenes.some((r) => r.scene.id === focusedSceneId)
    ) {
      return focusedSceneId;
    }
    if (
      currentScene !== null &&
      lane.scenes.some((r) => r.scene.id === currentScene)
    ) {
      return currentScene;
    }
    return lane.scenes[0]?.scene.id ?? null;
  }, [focusedSceneId, currentScene, lane.scenes]);

  const chapterLocked = dirtyChapters.has(lane.file);
  const gateNeeded =
    reviewError !== null ||
    reviewSummary === null ||
    reviewSummary.gate.blocked === true;
  const gateSignature =
    reviewError !== null
      ? `err:${lane.file}:${reviewError}`
      : reviewSummary === null
        ? `loading:${lane.file}`
        : reviewSummary.gate.blocked
          ? `${lane.file}:${reviewSummary.gate.unread_scenes}:${reviewSummary.gate.unread_chars}`
          : null;
  const gateBlocked =
    gateNeeded &&
    (reviewSummary === null && reviewError === null
      ? true
      : gateSignature !== null && bypassGateFor !== gateSignature);

  // 選択中シーンが変わったら下流波及コストをコアから取得する。
  useEffect(() => {
    if (effectiveFocusedId === null) {
      setImpact(null);
      return;
    }
    let cancelled = false;
    sceneSummaryImpact(effectiveFocusedId, sessionId)
      .then((res) => {
        if (!cancelled) setImpact(res);
      })
      .catch(() => {
        if (!cancelled) setImpact(null);
      });
    return () => {
      cancelled = true;
    };
  }, [effectiveFocusedId, sessionId]);

  const chapterTitleMap = useMemo(
    () =>
      new Map(
        summary.chapters.map((c) => [
          c.file,
          c.title ?? c.file.replace(/^story\//, ""),
        ]),
      ),
    [summary.chapters],
  );

  const toggleStub = (id: string) => {
    setSelectedStubs((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const startEdit = (scene: SceneSummary) => {
    setFocusedSceneId(scene.id);
    if (chapterLocked || busyId !== null) return;
    setEditingId(scene.id);
    setDraftSummary(scene.meta.summary ?? "");
    setFeedback(null);
  };

  const commitEdit = async (scene: SceneSummary) => {
    if (editingId !== scene.id || busyId !== null) return;
    const trimmed = draftSummary.trim();
    if (trimmed === (scene.meta.summary ?? "").trim()) {
      setEditingId((cur) => (cur === scene.id ? null : cur));
      return;
    }
    if (trimmed !== "") {
      const problem = cardValueProblem("summary", trimmed);
      if (problem !== null) {
        setFeedback({ ok: false, message: problem });
        return;
      }
    }
    const captured = { ...sessionRef.current };
    setBusyId(scene.id);
    setFeedback(null);
    try {
      const res = await editSceneCard(
        scene.file,
        scene.id,
        null,
        trimmed === "" ? "" : trimmed,
        captured.sessionId,
      );
      if (
        !mountedRef.current ||
        sessionRef.current.openSeq !== captured.openSeq ||
        sessionRef.current.sessionId !== captured.sessionId
      ) {
        return;
      }
      onStoryWritten(res);
      setEditingId((cur) => (cur === scene.id ? null : cur));
      setFeedback({ ok: true, message: `${scene.id} の要約を更新しました。` });
    } catch (e: unknown) {
      if (
        mountedRef.current &&
        sessionRef.current.openSeq === captured.openSeq
      ) {
        setFeedback({ ok: false, message: String(e) });
      }
    } finally {
      if (mountedRef.current) setBusyId(null);
    }
  };

  const markReviewed = async (sceneId: string) => {
    if (chapterLocked || busyId !== null) return;
    const captured = { ...sessionRef.current };
    setBusyId(sceneId);
    setFeedback(null);
    try {
      const res = await markSceneReviewed({
        sceneId,
        reviewed: true,
        expectedSessionId: captured.sessionId,
      });
      if (
        !mountedRef.current ||
        sessionRef.current.openSeq !== captured.openSeq ||
        sessionRef.current.sessionId !== captured.sessionId
      ) {
        return;
      }
      onReviewUpdated(res.summary, captured.sessionId);
      setFeedback({
        ok: true,
        message: `${sceneId} の AI 行（${res.updated}行）を既読にしました。`,
      });
    } catch (e: unknown) {
      if (
        mountedRef.current &&
        sessionRef.current.openSeq === captured.openSeq
      ) {
        setFeedback({ ok: false, message: String(e) });
      }
    } finally {
      if (mountedRef.current) setBusyId(null);
    }
  };

  const activeSelectedStubs = [...selectedStubs].filter((id) =>
    lane.stubIds.includes(id),
  );

  const runDelegation = () => {
    setBypassGateFor(null);
    if (activeSelectedStubs.length === 1) {
      const only = activeSelectedStubs[0];
      if (only !== undefined) onDraftStub(only);
    } else {
      onOpenChapterAuto(lane.file);
    }
  };

  return (
    <div className="story-lod-shell">
      <header className="work-head story-lod-head">
        <StoryResolutionBar
          resolution="chapter"
          onChange={onResolution}
          reviewSummary={reviewSummary}
          onJumpFirstUnread={onJumpFirstUnread}
        />
        <label className="story-route-filter">
          <span className="t-caption t-2">章</span>
          <select
            className="select is-sm"
            value={lane.file}
            onChange={(e) => {
              onActiveChapter(e.target.value);
              setSelectedStubs(new Set());
            }}
          >
            {chapters.map((ch) => (
              <option key={ch} value={ch}>
                {chapterTitleMap.get(ch) ?? ch.replace(/^story\//, "")}
              </option>
            ))}
          </select>
        </label>
        <label className="story-route-filter">
          <span className="t-caption t-2">ルート</span>
          <select
            className="select is-sm"
            value={activeRoute ?? ""}
            onChange={(e) =>
              onActiveRoute(e.target.value === "" ? null : e.target.value)
            }
          >
            <option value="">すべて</option>
            {lane.routes.map((r) => (
              <option key={r} value={r}>
                {r}
              </option>
            ))}
          </select>
        </label>
        <span className="grow" />
        {lane.stubIds.length > 0 && (
          <button
            type="button"
            className="btn btn-sm"
            disabled={aiBusy || gateBlocked || chapterLocked}
            title={
              gateBlocked
                ? (reviewError ??
                  reviewSummary?.gate.message ??
                  "既読状態を確認中です")
                : chapterLocked
                  ? "未保存の変更を保存してから実行します"
                  : activeSelectedStubs.length === 1
                    ? "チェックした 1 件のスタブを AI で下書きします"
                    : "この章のスタブを対象にして自律実行画面を開きます"
            }
            onClick={runDelegation}
          >
            <AiMark />
            {activeSelectedStubs.length === 1
              ? "選んだ 1 件を下書き"
              : `この章のスタブを下書き委任（${lane.stubIds.length}件）`}
          </button>
        )}
      </header>

      <div className="story-lod-scroll">
        <div className="story-chapter-layout">
          <div className="story-chapter-column">
            {chapterLocked && (
              <p className="notice notice-warn">
                この章には未保存の変更があります。本文（シーン表示）で保存（⌘S）すると要約編集・既読化・下書き委任が使えます。
              </p>
            )}

            {reviewError !== null && (
              <div
                className="notice notice-warn story-gate-banner"
                role="status"
              >
                <div className="story-gate-text">
                  <strong>既読状態を読み込めませんでした</strong>
                  <span>{reviewError}</span>
                </div>
                <div className="story-gate-actions">
                  <label className="check t-caption">
                    <input
                      type="checkbox"
                      checked={
                        gateSignature !== null &&
                        bypassGateFor === gateSignature
                      }
                      onChange={(e) =>
                        setBypassGateFor(
                          e.target.checked ? gateSignature : null,
                        )
                      }
                    />
                    <span>既読確認をスキップして続行</span>
                  </label>
                </div>
              </div>
            )}

            {reviewError === null && reviewSummary?.gate.blocked === true && (
              <div
                className="notice notice-warn story-gate-banner"
                role="status"
              >
                <div className="story-gate-text">
                  <strong>未読 AI 生成ゲート</strong>
                  <span>{reviewSummary.gate.message}</span>
                </div>
                <div className="story-gate-actions">
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={onJumpFirstUnread}
                  >
                    未読シーンを読む
                  </button>
                  <label className="check t-caption">
                    <input
                      type="checkbox"
                      checked={
                        gateSignature !== null &&
                        bypassGateFor === gateSignature
                      }
                      onChange={(e) =>
                        setBypassGateFor(
                          e.target.checked ? gateSignature : null,
                        )
                      }
                    />
                    <span>未読のまま続行</span>
                  </label>
                </div>
              </div>
            )}

            {feedback !== null && (
              <p
                className={feedback.ok ? "notice" : "notice notice-warn"}
                role="status"
              >
                {feedback.message}
              </p>
            )}

            {lane.scenes.length === 0 ? (
              <p className="empty">
                この章・ルートにはシーンがありません。ルート切替を「すべて」にするか、全編ビューから仮稿を追加してください。
              </p>
            ) : (
              lane.scenes.map((row) => {
                const sc = row.scene;
                const focused = effectiveFocusedId === sc.id;
                const isEditing = editingId === sc.id;
                const hasUnread = (row.review?.unread_ai_lines ?? 0) > 0;
                const isReviewedAi =
                  !hasUnread && (row.review?.reviewed_ai_lines ?? 0) > 0;
                const sceneImpact =
                  focused && impact !== null && impact.scene_id === sc.id
                    ? formatSummaryImpact(impact)
                    : null;

                return (
                  <article
                    key={sc.id}
                    className={[
                      "story-chapter-item",
                      focused ? "is-focused" : null,
                      hasUnread
                        ? "is-unread-ai"
                        : isReviewedAi
                          ? "is-reviewed-ai"
                          : sc.is_stub
                            ? "is-stub"
                            : "is-human",
                    ]
                      .filter((c) => c !== null)
                      .join(" ")}
                    onFocus={() => setFocusedSceneId(sc.id)}
                  >
                    <div className="story-chapter-item-head">
                      {sc.is_stub && (
                        <input
                          type="checkbox"
                          checked={selectedStubs.has(sc.id)}
                          aria-label={`${sc.title || sc.id} を個別下書き候補に選ぶ`}
                          onChange={() => toggleStub(sc.id)}
                        />
                      )}
                      <SceneMarkView mark={sceneMark(sc)} />
                      <button
                        type="button"
                        className="story-chapter-title-btn"
                        aria-pressed={focused}
                        onClick={() => setFocusedSceneId(sc.id)}
                      >
                        <strong className="prose-sm">
                          {sc.title || sc.id}
                        </strong>
                        <span className="mono t-caption t-3">{sc.id}</span>
                      </button>
                      <span className="t-caption t-3">{row.routeLabel}</span>
                      <span className="grow" />
                      {hasUnread && (
                        <span className="tag tag-unread-ai">
                          未読AI {row.review?.unread_ai_lines}行
                        </span>
                      )}
                      {isReviewedAi && (
                        <span className="tag tag-reviewed">既読</span>
                      )}
                      <span className="t-caption t-2 story-whole-chars">
                        {sc.is_stub ? "スタブ" : formatChars(sc.chars)}
                      </span>
                    </div>

                    <div className="story-chapter-summary">
                      <span className="t-caption t-3">意図（要約）</span>
                      {isEditing ? (
                        <input
                          ref={editInputRef}
                          type="text"
                          className="input is-sm"
                          value={draftSummary}
                          disabled={busyId === sc.id}
                          placeholder="このシーンの意図・出来事を 1 行で書く…"
                          onChange={(e) => setDraftSummary(e.target.value)}
                          onBlur={() => void commitEdit(sc)}
                          onKeyDown={(e) => {
                            if (isComposingKey(e)) return;
                            if (e.key === "Enter") {
                              e.preventDefault();
                              void commitEdit(sc);
                            } else if (e.key === "Escape") {
                              e.preventDefault();
                              setEditingId(null);
                            }
                          }}
                        />
                      ) : (
                        <button
                          type="button"
                          className="story-summary-trigger"
                          disabled={chapterLocked || busyId !== null}
                          onClick={() => startEdit(sc)}
                        >
                          {sc.meta.summary ?? (
                            <span className="t-3">要約を追加…</span>
                          )}
                        </button>
                      )}
                    </div>

                    {sceneImpact !== null && (
                      <div className="story-impact-strip">
                        <span className="t-caption t-2">
                          {sceneImpact.headline}
                        </span>
                        {sceneImpact.caution !== null && (
                          <span className="t-caption story-impact-warn">
                            {sceneImpact.caution}
                          </span>
                        )}
                        {sceneImpact.upstreamNote !== null && (
                          <span className="t-caption story-impact-warn">
                            {sceneImpact.upstreamNote}
                          </span>
                        )}
                      </div>
                    )}

                    <div className="story-chapter-actions">
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() => onOpenScene(sc)}
                      >
                        本文を開く
                      </button>
                      {sc.is_stub && (
                        <button
                          type="button"
                          className="btn btn-sm"
                          disabled={aiBusy || gateBlocked || chapterLocked}
                          onClick={() => {
                            setBypassGateFor(null);
                            onDraftStub(sc.id);
                          }}
                        >
                          <AiMark />
                          スタブを下書き
                        </button>
                      )}
                      {hasUnread && (
                        <button
                          type="button"
                          className="btn btn-sm"
                          disabled={busyId === sc.id || chapterLocked}
                          title={
                            chapterLocked
                              ? "未保存の変更を保存（⌘S）してから既読にできます"
                              : undefined
                          }
                          onClick={() => void markReviewed(sc.id)}
                        >
                          既読にする
                        </button>
                      )}
                    </div>
                  </article>
                );
              })
            )}
          </div>

          <aside
            className="story-margin-ribbons"
            aria-label="他ルートとの分岐・合流"
          >
            <h2 className="h-label">余白の分岐帯</h2>
            {lane.ribbons.length === 0 ? (
              <p className="t-caption t-3">
                この章・ルートには別ルートへの分岐・合流はありません。
              </p>
            ) : (
              <ul className="story-ribbon-list">
                {lane.ribbons.map((r) => (
                  <li key={`${r.direction}:${r.sceneId}:${r.peerSceneId}`}>
                    <button
                      type="button"
                      className="story-ribbon-btn"
                      onClick={() => onActiveRoute(r.peerRoute)}
                    >
                      <span className="t-caption t-3">
                        {r.direction === "outgoing"
                          ? `${r.sceneId} から分岐`
                          : `${r.sceneId} へ合流`}
                      </span>
                      <strong>
                        {r.peerRoute} · {r.peerTitle}
                      </strong>
                      {(r.label !== null || r.condition !== null) && (
                        <span className="t-caption t-2">
                          {[r.label, r.condition].filter(Boolean).join(" / ")}
                        </span>
                      )}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </aside>
        </div>
      </div>
    </div>
  );
}
