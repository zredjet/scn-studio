// 全編仮稿ビュー（解像度 L1：1ルート縦一覧・分岐折りたたみ・文字密度進捗・3骨格スタート。T7-05、D106）。

import { useEffect, useMemo, useRef, useState } from "react";
import { isComposingKey } from "../bible/fields.ts";
import { editSceneCard } from "../core/api.ts";
import type {
  AdoptStorySkeletonResult,
  AiConnectionChoice,
  FileChange,
  PriorFieldProvenance,
  PriorLineProvenance,
  ReviewSummary,
  SceneSummary,
  StoryWrittenResult,
  Summary,
} from "../core/types.ts";
import { cardValueProblem } from "../graph/plot.ts";
import { sceneMark } from "../scenes/list.ts";
import { SceneMarkView } from "../scenes/SceneMark.tsx";
import { AiMark } from "../shell/AiMark.tsx";
import { formatChars } from "../shell/scene.ts";
import { buildWholeStoryOutline, type StoryResolution } from "./model.ts";
import { SkeletonCompareDrawer } from "./SkeletonCompareDrawer.tsx";
import { StoryResolutionBar } from "./StoryResolutionBar.tsx";

interface Props {
  readonly summary: Summary;
  readonly reviewSummary: ReviewSummary | null;
  readonly openSeq: number;
  readonly sessionId: number | null;
  readonly savedVersion: number;
  readonly chapters: readonly string[];
  readonly dirtyChapters: ReadonlySet<string>;
  readonly connections: readonly AiConnectionChoice[];
  readonly activeRoute: string | null;
  readonly currentScene: string | null;
  readonly onActiveRoute: (route: string | null) => void;
  readonly onResolution: (next: StoryResolution) => void;
  readonly onOpenChapter: (chapterFile: string) => void;
  readonly onOpenScene: (scene: SceneSummary) => void;
  readonly onStoryWritten: (result: StoryWrittenResult) => void;
  readonly onSkeletonAdopted: (result: AdoptStorySkeletonResult) => void;
  readonly onUndoSkeletonChanges?: (
    changes: readonly FileChange[],
    priorLineProvenance?: readonly PriorLineProvenance[],
    priorFieldProvenance?: readonly PriorFieldProvenance[],
  ) => Promise<string | null>;
  readonly onJumpFirstUnread: () => void;
  readonly onOpenPreferences?: () => void;
}

export function WholeDraftView({
  summary,
  reviewSummary,
  openSeq,
  sessionId,
  savedVersion,
  chapters,
  dirtyChapters,
  connections,
  activeRoute,
  currentScene,
  onActiveRoute,
  onResolution,
  onOpenChapter,
  onOpenScene,
  onStoryWritten,
  onSkeletonAdopted,
  onUndoSkeletonChanges,
  onJumpFirstUnread,
  onOpenPreferences,
}: Props) {
  const [skeletonOpen, setSkeletonOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draftSummary, setDraftSummary] = useState("");
  const [editError, setEditError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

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

  // 作品切替時に編集状態をリセットする。
  useEffect(() => {
    void openSeq;
    setEditingId(null);
    setEditError(null);
    setSkeletonOpen(false);
  }, [openSeq]);

  // インライン要約編集を開いた直後にフォーカスを当てて即座に入力できるようにする。
  useEffect(() => {
    if (editingId !== null) {
      editInputRef.current?.focus();
    }
  }, [editingId]);

  const outline = useMemo(
    () => buildWholeStoryOutline(summary, reviewSummary, activeRoute),
    [summary, reviewSummary, activeRoute],
  );

  const startEdit = (scene: SceneSummary) => {
    if (dirtyChapters.has(scene.file) || saving) return;
    setEditingId(scene.id);
    setDraftSummary(scene.meta.summary ?? "");
    setEditError(null);
  };

  const commitEdit = async (scene: SceneSummary) => {
    if (editingId !== scene.id || saving) return;
    const trimmed = draftSummary.trim();
    if (trimmed === (scene.meta.summary ?? "").trim()) {
      setEditingId((cur) => (cur === scene.id ? null : cur));
      setEditError(null);
      return;
    }
    if (trimmed !== "") {
      const problem = cardValueProblem("summary", trimmed);
      if (problem !== null) {
        setEditError(problem);
        return;
      }
    }
    const captured = { ...sessionRef.current };
    setSaving(true);
    setEditError(null);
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
    } catch (e: unknown) {
      if (
        mountedRef.current &&
        sessionRef.current.openSeq === captured.openSeq
      ) {
        setEditError(String(e));
      }
    } finally {
      if (mountedRef.current) setSaving(false);
    }
  };

  const handleAdoptedSkeleton = (res: AdoptStorySkeletonResult) => {
    onSkeletonAdopted(res);
  };

  return (
    <div className="story-lod-shell">
      <header className="work-head story-lod-head">
        <StoryResolutionBar
          resolution="whole"
          onChange={onResolution}
          reviewSummary={reviewSummary}
          onJumpFirstUnread={onJumpFirstUnread}
        />
        <label className="story-route-filter">
          <span className="t-caption t-2">ルート</span>
          <select
            className="select is-sm"
            value={activeRoute ?? ""}
            onChange={(e) =>
              onActiveRoute(e.target.value === "" ? null : e.target.value)
            }
          >
            <option value="">すべて（{outline.totalScenes}）</option>
            {outline.routes.map((r) => (
              <option key={r} value={r}>
                {r}
              </option>
            ))}
          </select>
        </label>
        <span className="grow" />
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => setSkeletonOpen(true)}
        >
          <AiMark locked={!connections.some((c) => c.ready)} />3
          骨格の仮稿を作る
        </button>
      </header>

      <div className="story-lod-scroll">
        <div className="story-whole-sheet">
          <div className="story-density-bar">
            <span className="t-caption t-2">
              表示 {outline.visibleScenes} / 全 {outline.totalScenes}シーン
              {reviewSummary !== null
                ? ` · 既読 ${formatChars(reviewSummary.reviewed_chars)} / 全体 ${formatChars(reviewSummary.total_chars)}`
                : ""}
            </span>
            <span className="story-density-legend t-caption t-3">
              <span className="density-dot is-stub" /> スタブ
              <span className="density-dot is-unread" /> 未読AI
              <span className="density-dot is-reviewed" /> 既読・確定
            </span>
          </div>

          {editError !== null && (
            <p className="notice notice-warn">{editError}</p>
          )}

          {outline.chapters.length === 0 ? (
            <div className="story-empty-state">
              <p className="prose-sm">
                まだシーンがありません。前提を数行書いて 3
                つの骨格から始めるか、章ビューからスタブを追加してください。
              </p>
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => setSkeletonOpen(true)}
              >
                <AiMark />3 骨格の仮稿を作る
              </button>
            </div>
          ) : (
            outline.chapters.map((chapter) => {
              const locked = dirtyChapters.has(chapter.file);
              return (
                <section
                  key={chapter.file}
                  className="story-whole-chapter"
                  aria-label={chapter.title}
                >
                  <div className="story-whole-chapter-head">
                    <button
                      type="button"
                      className="story-chapter-link"
                      title="章ビュー（L2）で開く"
                      onClick={() => onOpenChapter(chapter.file)}
                    >
                      <span className="h2">{chapter.title}</span>
                      <span className="mono t-caption t-3">
                        {chapter.file.replace(/^story\//, "")}
                      </span>
                    </button>
                    <span className="story-chapter-stats t-caption t-2">
                      {chapter.scenes.length}シーン · 既読{" "}
                      {formatChars(chapter.reviewedChars)}
                      {chapter.stubCount > 0
                        ? ` · スタブ ${chapter.stubCount}`
                        : ""}
                      {chapter.unreadAiLines > 0
                        ? ` · 未読AI ${chapter.unreadAiLines}行`
                        : ""}
                      {locked ? " · 未保存変更あり" : ""}
                    </span>
                    <button
                      type="button"
                      className="btn btn-link btn-sm"
                      onClick={() => onOpenChapter(chapter.file)}
                    >
                      章を開く →
                    </button>
                  </div>

                  <div className="story-whole-rows">
                    {chapter.scenes.map((row) => {
                      const sc = row.scene;
                      const isSelected = sc.id === currentScene;
                      const isEditing = editingId === sc.id;
                      const hasUnread = (row.review?.unread_ai_lines ?? 0) > 0;
                      const isReviewedAi =
                        !hasUnread && (row.review?.reviewed_ai_lines ?? 0) > 0;
                      const rowClass = [
                        "story-whole-row",
                        `is-density-${row.density}`,
                        hasUnread
                          ? "is-unread-ai"
                          : isReviewedAi
                            ? "is-reviewed-ai"
                            : sc.is_stub
                              ? "is-stub"
                              : "is-human",
                        isSelected ? "is-selected" : null,
                      ]
                        .filter((c) => c !== null)
                        .join(" ");

                      return (
                        <div key={sc.id} className={rowClass}>
                          <div className="story-whole-row-main">
                            <span className="story-whole-mark">
                              <SceneMarkView mark={sceneMark(sc)} />
                            </span>
                            <button
                              type="button"
                              className="story-whole-title"
                              onClick={() => onOpenScene(sc)}
                              title="シーン本文（L3）を開く"
                            >
                              <span className="prose-sm">
                                {sc.title || sc.id}
                              </span>
                              <span className="mono t-caption t-3">
                                {sc.id}
                              </span>
                            </button>
                            <span className="t-caption t-3 story-whole-route">
                              {row.routeLabel}
                            </span>

                            <div className="story-whole-summary-wrap">
                              {isEditing ? (
                                <input
                                  ref={editInputRef}
                                  type="text"
                                  className="input is-sm"
                                  value={draftSummary}
                                  disabled={saving}
                                  placeholder="1 行の要約（意図）を入力…"
                                  onChange={(e) =>
                                    setDraftSummary(e.target.value)
                                  }
                                  onBlur={() => void commitEdit(sc)}
                                  onKeyDown={(e) => {
                                    if (isComposingKey(e)) return;
                                    if (e.key === "Enter") {
                                      e.preventDefault();
                                      void commitEdit(sc);
                                    } else if (e.key === "Escape") {
                                      e.preventDefault();
                                      setEditingId(null);
                                      setEditError(null);
                                    }
                                  }}
                                />
                              ) : (
                                <button
                                  type="button"
                                  className="story-summary-trigger"
                                  disabled={locked || saving}
                                  title={
                                    locked
                                      ? "未保存の変更を保存してから要約を編集します"
                                      : "クリックして 1 行要約（意図）を編集"
                                  }
                                  onClick={() => startEdit(sc)}
                                >
                                  {sc.meta.summary ?? (
                                    <span className="t-3">要約を追加…</span>
                                  )}
                                </button>
                              )}
                            </div>

                            <div className="story-whole-meta">
                              {hasUnread && (
                                <span className="tag tag-unread-ai">
                                  未読 {row.review?.unread_ai_lines}行
                                </span>
                              )}
                              {isReviewedAi && (
                                <span className="tag tag-reviewed">既読</span>
                              )}
                              <span className="story-whole-chars t-caption t-2">
                                {sc.is_stub ? "スタブ" : formatChars(sc.chars)}
                              </span>
                            </div>
                          </div>

                          {row.foldedBranches.length > 0 && (
                            <div className="story-folded-branches">
                              {row.foldedBranches.map((br) => (
                                <button
                                  key={`${br.targetRoute}:${br.targetSceneId}`}
                                  type="button"
                                  className="story-branch-ribbon"
                                  onClick={() => onActiveRoute(br.targetRoute)}
                                >
                                  <span>↳ 分岐：{br.targetRoute}</span>
                                  <span className="t-3">
                                    → {br.targetTitle}（{br.routeSceneCount}
                                    シーン）
                                  </span>
                                </button>
                              ))}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                </section>
              );
            })
          )}
        </div>
      </div>

      <SkeletonCompareDrawer
        open={skeletonOpen}
        openSeq={openSeq}
        sessionId={sessionId}
        savedVersion={savedVersion}
        chapters={chapters}
        dirtyChapters={dirtyChapters}
        connections={connections}
        onClose={() => setSkeletonOpen(false)}
        onAdopted={handleAdoptedSkeleton}
        onUndoSkeletonChanges={onUndoSkeletonChanges}
        onOpenPreferences={onOpenPreferences}
      />
    </div>
  );
}
