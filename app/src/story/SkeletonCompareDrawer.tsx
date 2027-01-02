// 3 骨格スタート（全編仮稿 3 案並列比較＆非破壊採用ドロワー。Phase 7 Wave 3、T7-04・T7-05、D106）。
// クラウド送信前確認（prepare_story_skeletons＋ダイジェスト検証）・閉鎖/アンマウント時キャンセル・
// 未保存章ブロック・プレビュー世代整合・完全 Undo（新章＋あらすじ＋出自）を備える。

import { useCallback, useEffect, useRef, useState } from "react";
import { isComposingKey } from "../bible/fields.ts";
import {
  adoptStorySkeleton,
  aiStorySkeletons,
  cancelAi,
  onAiSkeletonsProgress,
  prepareStorySkeletons,
  previewStorySkeletonAdoption,
  restoreFiles,
} from "../core/api.ts";
import type {
  AdoptStorySkeletonResult,
  AiConnectionChoice,
  FileChange,
  PreparedStorySkeletons,
  PriorFieldProvenance,
  PriorLineProvenance,
  SkeletonAdoptionPlan,
  StorySkeletonOption,
  StorySkeletonsResult,
} from "../core/types.ts";
import { AiMark } from "../shell/AiMark.tsx";
import { Dialog } from "../shell/Overlay.tsx";

const NEW_CHAPTER_VALUE = "\u0000new";

interface Props {
  readonly open: boolean;
  readonly openSeq: number;
  readonly sessionId: number | null;
  readonly savedVersion: number;
  readonly chapters: readonly string[];
  readonly dirtyChapters: ReadonlySet<string>;
  readonly connections: readonly AiConnectionChoice[];
  readonly onClose: () => void;
  readonly onAdopted: (result: AdoptStorySkeletonResult) => void;
  readonly onUndoSkeletonChanges?: (
    changes: readonly FileChange[],
    priorLineProvenance?: readonly PriorLineProvenance[],
    priorFieldProvenance?: readonly PriorFieldProvenance[],
  ) => Promise<string | null>;
  readonly onOpenPreferences?: () => void;
}

export function SkeletonCompareDrawer({
  open,
  openSeq,
  sessionId,
  savedVersion,
  chapters,
  dirtyChapters,
  connections,
  onClose,
  onAdopted,
  onUndoSkeletonChanges,
  onOpenPreferences,
}: Props) {
  const [premise, setPremise] = useState("");
  const [routeCount, setRouteCount] = useState<number>(2);
  const [notes, setNotes] = useState("");
  const [connection, setConnection] = useState<string>("");
  const [preparing, setPreparing] = useState(false);
  const [prepared, setPrepared] = useState<PreparedStorySkeletons | null>(null);
  const [running, setRunning] = useState(false);
  const [thinking, setThinking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<StorySkeletonsResult | null>(null);
  const [selectedIdx, setSelectedIdx] = useState<number>(0);
  const [planState, setPlanState] = useState<{
    readonly key: string;
    readonly plan: SkeletonAdoptionPlan;
  } | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [planRetrySeq, setPlanRetrySeq] = useState(0);
  const [targetFile, setTargetFile] = useState<string>(
    chapters[0] ?? NEW_CHAPTER_VALUE,
  );
  const [newChapterName, setNewChapterName] = useState("第1章");
  const [writeSynopses, setWriteSynopses] = useState(true);
  const [adopting, setAdopting] = useState(false);
  const [adoptedFeedback, setAdoptedFeedback] = useState<{
    readonly result: AdoptStorySkeletonResult;
    readonly optionIdx: number;
  } | null>(null);

  const runIdRef = useRef<number>(Date.now() + 500_000);
  const activeRunRef = useRef<number | null>(null);
  const sessionRef = useRef({ openSeq, sessionId });
  sessionRef.current = { openSeq, sessionId };
  const mountedRef = useRef(true);

  const hasReadyConnection = connections.some((c) => c.ready);
  const isNewChapter = targetFile === NEW_CHAPTER_VALUE;
  const targetDirty = !isNewChapter && dirtyChapters.has(targetFile);

  const cancelActiveRun = useCallback(() => {
    const run = activeRunRef.current;
    if (run !== null) {
      activeRunRef.current = null;
      void cancelAi(run).catch(() => {});
    }
  }, []);

  // アンマウント時に実行中の生成を必ず取り消す。
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      cancelActiveRun();
    };
  }, [cancelActiveRun]);

  // 作品切替（openSeq / sessionId 変化）で全状態を初期化する。
  useEffect(() => {
    void openSeq;
    void sessionId;
    cancelActiveRun();
    setPreparing(false);
    setPrepared(null);
    setRunning(false);
    setThinking(false);
    setError(null);
    setResult(null);
    setSelectedIdx(0);
    setPlanState(null);
    setPlanError(null);
    setAdoptedFeedback(null);
  }, [openSeq, sessionId, cancelActiveRun]);

  // ドロワーを閉じたら実行中の生成をキャンセルし、一時表示をクリアする。
  useEffect(() => {
    if (!open) {
      cancelActiveRun();
      setPreparing(false);
      setPrepared(null);
      setRunning(false);
      setThinking(false);
      setError(null);
      setAdoptedFeedback(null);
    }
  }, [open, cancelActiveRun]);

  // 入力条件が変わったら事前確認ダイジェストを破棄する。
  useEffect(() => {
    void premise;
    void routeCount;
    void notes;
    void connection;
    setPrepared(null);
  }, [premise, routeCount, notes, connection]);

  useEffect(() => {
    if (!open) return;
    if (
      targetFile !== NEW_CHAPTER_VALUE &&
      !chapters.includes(targetFile) &&
      chapters[0] !== undefined
    ) {
      setTargetFile(chapters[0]);
    }
  }, [open, chapters, targetFile]);

  useEffect(() => {
    if (!open) return;
    let live = true;
    const unlisten = onAiSkeletonsProgress((ev) => {
      if (!live || ev.run !== activeRunRef.current) return;
      setThinking(ev.thinking);
    });
    return () => {
      live = false;
      void unlisten.then((fn) => fn());
    };
  }, [open]);

  const selectedOption: StorySkeletonOption | null =
    result?.skeletons[selectedIdx] ?? null;
  const planKey =
    selectedOption === null
      ? null
      : `${openSeq}:${sessionId ?? ""}:${savedVersion}:${selectedIdx}:${selectedOption.title}`;
  const plan =
    planState !== null && planKey !== null && planState.key === planKey
      ? planState.plan
      : null;

  useEffect(() => {
    void planRetrySeq;
    if (!open || selectedOption === null || planKey === null) {
      setPlanState(null);
      setPlanError(null);
      return;
    }
    let cancelled = false;
    // 案切替・保存直後に古いプレビューのまま採用できないよう即座に無効化する。
    setPlanState(null);
    setPlanError(null);
    previewStorySkeletonAdoption(selectedOption, sessionId)
      .then((p) => {
        if (!cancelled) setPlanState({ key: planKey, plan: p });
      })
      .catch((e: unknown) => {
        if (!cancelled) {
          setPlanState(null);
          setPlanError(String(e));
        }
      });
    return () => {
      cancelled = true;
    };
  }, [open, selectedOption, planKey, sessionId, planRetrySeq]);

  if (!open) return null;

  const buildRequest = () => ({
    premise: premise.trim(),
    route_count: routeCount,
    notes: notes.trim() === "" ? null : notes.trim(),
  });

  const executeGeneration = async (confirmedDigest: string | null) => {
    if (!hasReadyConnection || premise.trim() === "" || running || preparing)
      return;
    const captured = { ...sessionRef.current };
    const run = ++runIdRef.current;
    activeRunRef.current = run;
    setRunning(true);
    setThinking(false);
    setError(null);
    setAdoptedFeedback(null);
    try {
      const res = await aiStorySkeletons({
        run,
        request: buildRequest(),
        connection: connection === "" ? null : connection,
        confirmedDigest,
        expectedSessionId: captured.sessionId,
      });
      if (
        !mountedRef.current ||
        activeRunRef.current !== run ||
        sessionRef.current.openSeq !== captured.openSeq ||
        sessionRef.current.sessionId !== captured.sessionId
      ) {
        return;
      }
      setPrepared(null);
      setResult(res);
      setSelectedIdx(0);
      if (res.skeletons.length === 0) {
        setError(
          res.unread.join(" / ") ||
            "骨格案を読み取れませんでした。もう一度お試しください。",
        );
      }
    } catch (e: unknown) {
      if (
        mountedRef.current &&
        activeRunRef.current === run &&
        sessionRef.current.openSeq === captured.openSeq
      ) {
        setError(String(e));
      }
    } finally {
      if (activeRunRef.current === run) {
        activeRunRef.current = null;
        if (mountedRef.current) {
          setRunning(false);
          setThinking(false);
        }
      }
    }
  };

  const startGenerate = async () => {
    if (!hasReadyConnection || premise.trim() === "" || running || preparing)
      return;
    const captured = { ...sessionRef.current };
    setPreparing(true);
    setError(null);
    try {
      const prep = await prepareStorySkeletons({
        request: buildRequest(),
        connection: connection === "" ? null : connection,
        expectedSessionId: captured.sessionId,
      });
      if (
        !mountedRef.current ||
        sessionRef.current.openSeq !== captured.openSeq ||
        sessionRef.current.sessionId !== captured.sessionId
      ) {
        return;
      }
      if (prep.problem !== null) {
        setPrepared(null);
        setError(prep.problem);
        return;
      }
      if (prep.cloud && prep.confirm_before_send) {
        // クラウド送信前確認が有効な接続先では、送信先・トークン見積り・本文を確認してから実行する。
        setPrepared(prep);
        return;
      }
      setPrepared(null);
      setPreparing(false);
      await executeGeneration(prep.cloud ? prep.digest : null);
      return;
    } catch (e: unknown) {
      if (
        mountedRef.current &&
        sessionRef.current.openSeq === captured.openSeq
      ) {
        setError(String(e));
      }
    } finally {
      if (mountedRef.current) setPreparing(false);
    }
  };

  const cancel = () => {
    cancelActiveRun();
    setRunning(false);
    setThinking(false);
  };

  const alreadyAdoptedThis =
    adoptedFeedback !== null && adoptedFeedback.optionIdx === selectedIdx;

  const adopt = async () => {
    if (
      selectedOption === null ||
      result === null ||
      plan === null ||
      adopting ||
      targetDirty ||
      alreadyAdoptedThis
    )
      return;
    if (isNewChapter && newChapterName.trim() === "") {
      setError("新しい章の名前を入力してください。");
      return;
    }
    const captured = { ...sessionRef.current };
    setAdopting(true);
    setError(null);
    try {
      const res = await adoptStorySkeleton({
        option: selectedOption,
        file: isNewChapter ? null : targetFile,
        newChapter: isNewChapter ? newChapterName.trim() : null,
        writeSynopses,
        model: result.model,
        expectedSessionId: captured.sessionId,
      });
      if (
        !mountedRef.current ||
        sessionRef.current.openSeq !== captured.openSeq ||
        sessionRef.current.sessionId !== captured.sessionId
      ) {
        return;
      }
      setAdoptedFeedback({ result: res, optionIdx: selectedIdx });
      setPlanState(null);
      onAdopted(res);
    } catch (e: unknown) {
      if (
        mountedRef.current &&
        sessionRef.current.openSeq === captured.openSeq
      ) {
        setError(String(e));
      }
    } finally {
      if (mountedRef.current) setAdopting(false);
    }
  };

  const undoAdopt = async () => {
    if (
      adoptedFeedback === null ||
      adoptedFeedback.result.changes.length === 0 ||
      adopting
    )
      return;
    const captured = { ...sessionRef.current };
    const { changes, prior_line_provenance, prior_field_provenance } =
      adoptedFeedback.result;
    setAdopting(true);
    setError(null);
    try {
      if (onUndoSkeletonChanges !== undefined) {
        const problem = await onUndoSkeletonChanges(
          changes,
          prior_line_provenance,
          prior_field_provenance,
        );
        if (
          !mountedRef.current ||
          sessionRef.current.openSeq !== captured.openSeq
        )
          return;
        if (problem !== null) {
          setError(problem);
        } else {
          setAdoptedFeedback(null);
          setPlanRetrySeq((n) => n + 1);
        }
      } else {
        await restoreFiles(
          changes,
          prior_line_provenance,
          prior_field_provenance,
          captured.sessionId,
        );
        if (
          mountedRef.current &&
          sessionRef.current.openSeq === captured.openSeq
        ) {
          setAdoptedFeedback(null);
          setPlanRetrySeq((n) => n + 1);
        }
      }
    } catch (e: unknown) {
      if (
        mountedRef.current &&
        sessionRef.current.openSeq === captured.openSeq
      ) {
        setError(String(e));
      }
    } finally {
      if (mountedRef.current) setAdopting(false);
    }
  };

  return (
    <Dialog
      title="3 骨格の仮稿を比較して選ぶ"
      width={960}
      onClose={onClose}
      foot={
        <>
          {adoptedFeedback !== null &&
            adoptedFeedback.result.changes.length > 0 && (
              <button
                type="button"
                className="btn btn-sm"
                disabled={adopting}
                onClick={() => void undoAdopt()}
              >
                採用を取り消す
              </button>
            )}
          <span className="grow" />
          <button type="button" className="btn" onClick={onClose}>
            閉じる
          </button>
          {selectedOption !== null && (
            <button
              type="button"
              className="btn btn-primary"
              disabled={
                adopting ||
                running ||
                preparing ||
                plan === null ||
                targetDirty ||
                alreadyAdoptedThis
              }
              title={
                targetDirty
                  ? "選択中の章に未保存の変更があります。保存（⌘S）してから採用してください"
                  : alreadyAdoptedThis
                    ? "この案は採用済みです。やり直す場合は「採用を取り消す」を押してください"
                    : undefined
              }
              onClick={() => void adopt()}
            >
              {adopting
                ? "採用しています…"
                : alreadyAdoptedThis
                  ? `案 ${selectedIdx + 1} を採用済み`
                  : `案 ${selectedIdx + 1} をスタブとして採用`}
            </button>
          )}
        </>
      }
    >
      <div className="skeleton-drawer-body">
        {!hasReadyConnection && (
          <div className="notice notice-ai">
            <span>
              AI 接続先が未設定です。環境設定でローカル LLM・クラウド
              API・ログイン済み CLI のいずれかを設定してください。
            </span>
            {onOpenPreferences !== undefined && (
              <button
                type="button"
                className="btn btn-sm act"
                onClick={() => {
                  onClose();
                  onOpenPreferences();
                }}
              >
                AI の接続を設定
              </button>
            )}
          </div>
        )}

        <div className="skeleton-form">
          <label className="field">
            <span className="lbl">
              どんな話か（数行の前提）
              <span className="hint">
                結末と対立構造が異なる 3 つの全編仮稿を並べて生成します
              </span>
            </span>
            <textarea
              className="textarea"
              rows={3}
              value={premise}
              disabled={running || preparing}
              placeholder="例：夏の終わりの高校が舞台。転校を言い出せない幼馴染と、日常を続けたい主人公。2ルートで余韻のある別れと再会を描きたい。"
              onChange={(e) => setPremise(e.target.value)}
              onKeyDown={(e) => {
                if (isComposingKey(e)) return;
                if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
                  e.preventDefault();
                  void startGenerate();
                }
              }}
            />
          </label>
          <div className="skeleton-form-row">
            <label className="field">
              <span className="lbl">ルート数目安</span>
              <select
                className="select is-sm"
                value={routeCount}
                disabled={running || preparing}
                onChange={(e) => setRouteCount(Number(e.target.value))}
              >
                <option value={2}>2 ルート</option>
                <option value={3}>3 ルート</option>
                <option value={4}>4 ルート</option>
              </select>
            </label>
            <label className="field grow">
              <span className="lbl">方向性・制約（任意）</span>
              <input
                type="text"
                className="input is-sm"
                value={notes}
                disabled={running || preparing}
                placeholder="例：会話の間を重視・バッドエンドは入れない"
                onChange={(e) => setNotes(e.target.value)}
              />
            </label>
            <label className="field">
              <span className="lbl">接続先</span>
              <select
                className="select is-sm"
                value={connection}
                disabled={running || preparing}
                onChange={(e) => setConnection(e.target.value)}
              >
                <option value="">自動（既定）</option>
                {connections.map((c) => (
                  <option key={c.name} value={c.name}>
                    {c.name}
                    {c.ready ? "" : "（未設定）"}
                  </option>
                ))}
              </select>
            </label>
            <div className="skeleton-run-btn">
              {running ? (
                <button type="button" className="btn btn-sm" onClick={cancel}>
                  {thinking ? "思考中… 取り消す" : "生成中… 取り消す"}
                </button>
              ) : (
                <button
                  type="button"
                  className="btn"
                  disabled={
                    !hasReadyConnection || premise.trim() === "" || preparing
                  }
                  onClick={() => void startGenerate()}
                >
                  <AiMark locked={!hasReadyConnection} />
                  {preparing ? "確認中…" : "3 骨格を生成"}
                </button>
              )}
            </div>
          </div>
        </div>

        {prepared !== null && (
          <div
            className="notice notice-warn skeleton-cloud-confirm"
            role="status"
          >
            <div className="skeleton-cloud-confirm-head">
              <strong>クラウド送信の確認</strong>
              <span className="t-caption t-2">
                送信先：{prepared.destination} · {prepared.model}（約{" "}
                {prepared.estimated_input_tokens.toLocaleString("ja-JP")} /{" "}
                {prepared.input_limit_tokens.toLocaleString("ja-JP")} トークン）
              </span>
            </div>
            <p className="t-small t-2">
              前提メモ・既存キャラクター設定・エンディング案・既存シーンID一覧をクラウドへ送信します。応答の
              JSON が崩れた場合は修復のため最大もう 1 回送信します。
            </p>
            <details>
              <summary className="t-caption">送信するプロンプトを確認</summary>
              <pre className="ai-preview">{prepared.user}</pre>
            </details>
            <div className="skeleton-cloud-confirm-actions">
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={running}
                onClick={() => void executeGeneration(prepared.digest)}
              >
                内容を確認してクラウドへ送信
              </button>
              <button
                type="button"
                className="btn btn-sm"
                disabled={running}
                onClick={() => setPrepared(null)}
              >
                キャンセル
              </button>
            </div>
          </div>
        )}

        {error !== null && <p className="notice notice-warn">{error}</p>}

        {planError !== null && (
          <div className="notice notice-warn">
            <span>採用プレビューを取得できませんでした：{planError}</span>
            <button
              type="button"
              className="btn btn-sm act"
              onClick={() => setPlanRetrySeq((n) => n + 1)}
            >
              再取得
            </button>
          </div>
        )}

        {adoptedFeedback !== null && (
          <div className="notice notice-ai" role="status">
            <span>
              {adoptedFeedback.result.file} へ{" "}
              {adoptedFeedback.result.added_scenes} シーンのスタブを追加しました
              {adoptedFeedback.result.synopses_written.length > 0
                ? `（あらすじ ${adoptedFeedback.result.synopses_written.length}件も作成）`
                : ""}
              。既存の人執筆行は変更していません。
            </span>
          </div>
        )}

        {adoptedFeedback !== null &&
          adoptedFeedback.result.synopsis_errors.length > 0 && (
            <p className="notice notice-warn">
              一部のあらすじ書き込みに失敗しました：
              {adoptedFeedback.result.synopsis_errors.join(" / ")}
            </p>
          )}

        {result !== null && result.skeletons.length > 0 && (
          <>
            <fieldset className="skeleton-columns" aria-label="3 骨格の比較">
              {result.skeletons.map((sk, idx) => {
                const active = idx === selectedIdx;
                const totalScenes = sk.routes.reduce(
                  (sum, r) => sum + r.scenes.length,
                  0,
                );
                const key = `${sk.title}\u0000${sk.angle}\u0000${sk.routes.map((r) => r.name).join(",")}`;
                return (
                  <button
                    key={key}
                    type="button"
                    aria-pressed={active}
                    className={
                      active ? "skeleton-col is-selected" : "skeleton-col"
                    }
                    onClick={() => setSelectedIdx(idx)}
                  >
                    <div className="skeleton-col-head">
                      <span className="tag tag-ai">案 {idx + 1}</span>
                      <span className="t-caption t-3">
                        {sk.routes.length}ルート · {totalScenes}シーン
                      </span>
                    </div>
                    <strong className="skeleton-col-title">{sk.title}</strong>
                    <dl className="skeleton-col-meta">
                      <div>
                        <dt className="skeleton-meta-dt">切り口</dt>
                        <dd className="skeleton-meta-dd">{sk.angle}</dd>
                      </div>
                      <div>
                        <dt className="skeleton-meta-dt">対立</dt>
                        <dd className="skeleton-meta-dd">{sk.conflict}</dd>
                      </div>
                      <div>
                        <dt className="skeleton-meta-dt">結末像</dt>
                        <dd className="skeleton-meta-dd">{sk.ending_vision}</dd>
                      </div>
                    </dl>
                    <div className="skeleton-col-routes">
                      {sk.routes.map((r) => (
                        <div key={r.name} className="skeleton-route-block">
                          <div className="skeleton-route-name">{r.name}</div>
                          {r.synopsis !== "" && (
                            <p className="t-caption t-2 skeleton-route-syn">
                              {r.synopsis}
                            </p>
                          )}
                          <ol className="skeleton-scene-list">
                            {r.scenes.map((sc) => (
                              <li key={sc.id}>
                                <span className="mono t-caption t-3">
                                  {sc.id}
                                </span>{" "}
                                <strong>{sc.title}</strong>
                                {sc.summary !== "" && (
                                  <span className="t-caption t-2">
                                    {" "}
                                    — {sc.summary}
                                  </span>
                                )}
                              </li>
                            ))}
                          </ol>
                        </div>
                      ))}
                    </div>
                  </button>
                );
              })}
            </fieldset>

            {targetDirty && (
              <p className="notice notice-warn">
                選択中の章（{targetFile}
                ）には未保存の変更があります。本文エディタで保存（⌘S）するか、新しい章を選んで採用してください。
              </p>
            )}

            {plan !== null && (
              <div className="skeleton-adopt-bar">
                <label className="field">
                  <span className="lbl">書き込み先の章</span>
                  <select
                    className="select is-sm"
                    value={targetFile}
                    disabled={adopting}
                    onChange={(e) => setTargetFile(e.target.value)}
                  >
                    {chapters.map((ch) => (
                      <option key={ch} value={ch}>
                        {ch}
                        {dirtyChapters.has(ch) ? "（未保存）" : ""}
                      </option>
                    ))}
                    <option value={NEW_CHAPTER_VALUE}>新しい章を作る…</option>
                  </select>
                </label>
                {isNewChapter && (
                  <label className="field">
                    <span className="lbl">新しい章の名前</span>
                    <input
                      type="text"
                      className="input is-sm"
                      value={newChapterName}
                      disabled={adopting}
                      onChange={(e) => setNewChapterName(e.target.value)}
                    />
                  </label>
                )}
                <label className="check">
                  <input
                    type="checkbox"
                    checked={writeSynopses}
                    disabled={adopting}
                    onChange={(e) => setWriteSynopses(e.target.checked)}
                  />
                  <span>
                    空のルートあらすじも作成（新規 {plan.synopses.length}件）
                  </span>
                </label>
                <span className="t-caption t-2">
                  追加予定：{plan.scenes.length}スタブ
                  {plan.remapped_ids.length > 0
                    ? `（ID重複 ${plan.remapped_ids.length}件を自動調整）`
                    : ""}
                  {plan.skipped_existing_synopses.length > 0
                    ? ` · 既存あらすじ保護 ${plan.skipped_existing_synopses.length}件`
                    : ""}
                </span>
              </div>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
