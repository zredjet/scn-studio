// 原因別レビュー＆設定改憲パネル（Phase 7 Wave 3、T7-06、D106）。
// 行単位の指摘を原因単位へ束ね、根拠の設定DB条項・波及件数と並べて
// 「本文を修正 / 設定を更新 / 原文を維持 / 直接書く」を 1 画面で裁定する。
// あわせて章ごとに 1 件「指摘なし AI シーンの抜き取り確認」を提示する。

import { useEffect, useMemo, useRef, useState } from "react";
import { isComposingKey } from "../bible/fields.ts";
import {
  entryUsage,
  readBible,
  setEntryBody,
  setEntryField,
  staticScenesReport,
} from "../core/api.ts";
import type {
  BibleData,
  BibleWritten,
  EntryUsage,
  SceneSummary,
  StaticScenesReport,
} from "../core/types.ts";
import { formatChars } from "../shell/scene.ts";
import { buildCauseGroups, type CauseGroup } from "./causeReview.ts";
import { type FindingFixAi, FindingFixDrawer } from "./FindingFixDrawer.tsx";
import { optionsForAiFinding } from "./findingFix.ts";
import { type FindingRecord, SEVERITY_LABEL } from "./model.ts";

interface Props {
  readonly sessionId: number | null;
  readonly settingsVersion: number;
  readonly savedVersion: number;
  readonly dirtySettings?: ReadonlySet<string>;
  readonly scenes: readonly SceneSummary[];
  readonly findings: readonly FindingRecord[];
  readonly findingFix?: FindingFixAi;
  readonly onGoToFinding: (record: FindingRecord) => void;
  readonly onDismissFinding: (id: string) => void;
  readonly onOpenScene: (scene: SceneSummary) => void;
  readonly onOpenEntry: (path: string) => void;
  readonly onBibleWritten?: (written: BibleWritten) => void;
}

export function CauseReviewPanel({
  sessionId,
  settingsVersion,
  savedVersion,
  dirtySettings,
  scenes,
  findings,
  findingFix,
  onGoToFinding,
  onDismissFinding,
  onOpenScene,
  onOpenEntry,
  onBibleWritten,
}: Props) {
  const [bible, setBible] = useState<BibleData | null>(null);
  const [report, setReport] = useState<StaticScenesReport | null>(null);
  const [selectedGroupId, setSelectedGroupId] = useState<string | null>(null);
  const [usage, setUsage] = useState<EntryUsage | null>(null);
  const [amending, setAmending] = useState(false);
  const [amendValue, setAmendValue] = useState("");
  const [savingAmend, setSavingAmend] = useState(false);
  const [feedback, setFeedback] = useState<{
    readonly ok: boolean;
    readonly message: string;
  } | null>(null);

  const sessionRef = useRef(sessionId);
  sessionRef.current = sessionId;
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const flaggedIds = useMemo(() => {
    const ids = new Set<string>();
    for (const f of findings) {
      if (f.finding.scene !== null) ids.add(f.finding.scene);
      else if (f.target !== null) ids.add(f.target);
    }
    return [...ids];
  }, [findings]);

  useEffect(() => {
    void settingsVersion;
    void sessionId;
    let cancelled = false;
    readBible()
      .then((b) => {
        if (!cancelled) setBible(b);
      })
      .catch(() => {
        if (!cancelled) setBible(null);
      });
    return () => {
      cancelled = true;
    };
  }, [settingsVersion, sessionId]);

  useEffect(() => {
    void savedVersion;
    let cancelled = false;
    staticScenesReport(flaggedIds, sessionId)
      .then((r) => {
        if (!cancelled) setReport(r);
      })
      .catch(() => {
        if (!cancelled) setReport(null);
      });
    return () => {
      cancelled = true;
    };
  }, [flaggedIds, savedVersion, sessionId]);

  const groups = useMemo(
    () => buildCauseGroups(findings, report?.static_scenes ?? [], bible),
    [findings, report?.static_scenes, bible],
  );

  const activeGroup: CauseGroup | null =
    groups.find((g) => g.id === selectedGroupId) ?? groups[0] ?? null;
  const clause = activeGroup?.relatedClause ?? null;
  const clauseIdentity =
    activeGroup !== null && clause !== null
      ? `${activeGroup.id}\u0000${clause.entryPath}\u0000${clause.fieldKey}`
      : null;
  const clauseEntryPath = clause?.entryPath ?? null;
  const clauseCurrentValue = clause?.currentValue ?? "";
  const entryDirty =
    clauseEntryPath !== null && (dirtySettings?.has(clauseEntryPath) ?? false);

  // 別の原因・条項へ切り替えたときだけ編集状態と通知を初期化する（更新や再集計で入力中ドラフトや完了通知を消さない）。
  const prevClauseIdRef = useRef<string | null>(clauseIdentity);
  useEffect(() => {
    if (prevClauseIdRef.current !== clauseIdentity) {
      prevClauseIdRef.current = clauseIdentity;
      setAmending(false);
      setAmendValue(clauseCurrentValue);
      setFeedback(null);
    }
  }, [clauseIdentity, clauseCurrentValue]);

  // 編集中でなければ最新の条項値へ追従する。
  useEffect(() => {
    if (!amending) {
      setAmendValue(clauseCurrentValue);
    }
  }, [amending, clauseCurrentValue]);

  // 逆引き件数は対象エントリや保存世代が変わったときだけ取り直す。
  useEffect(() => {
    void savedVersion;
    void sessionId;
    if (clauseEntryPath === null) {
      setUsage(null);
      return;
    }
    let cancelled = false;
    entryUsage(clauseEntryPath)
      .then((u) => {
        if (!cancelled) setUsage(u);
      })
      .catch(() => {
        if (!cancelled) setUsage(null);
      });
    return () => {
      cancelled = true;
    };
  }, [clauseEntryPath, savedVersion, sessionId]);

  const sceneById = useMemo(
    () => new Map(scenes.map((s) => [s.id, s])),
    [scenes],
  );

  const saveAmendment = async () => {
    if (clause === null || !clause.editableInline || entryDirty || savingAmend)
      return;
    const capturedSession = sessionRef.current;
    setSavingAmend(true);
    setFeedback(null);
    try {
      const res =
        clause.fieldKey === "#body"
          ? await setEntryBody(
              clause.entryPath,
              amendValue,
              clause.rawFileText,
              capturedSession,
            )
          : await setEntryField(
              clause.entryPath,
              clause.fieldKey,
              amendValue,
              clause.rawFileText,
              capturedSession,
            );
      if (!mountedRef.current || sessionRef.current !== capturedSession) {
        return;
      }
      if (res.edit.kind === "conflict") {
        setFeedback({
          ok: false,
          message:
            "設定ファイルが外部で変更されているため保存できませんでした。設定画面で確認してください。",
        });
      } else if (res.edit.kind === "unsupported") {
        setFeedback({
          ok: false,
          message: res.edit.message,
        });
      } else {
        setBible(res.bible);
        setAmending(false);
        setFeedback({
          ok: true,
          message: `${clause.entryName} の「${clause.fieldLabel}」を更新しました。`,
        });
        onBibleWritten?.(res);
      }
    } catch (e: unknown) {
      if (mountedRef.current && sessionRef.current === capturedSession) {
        setFeedback({ ok: false, message: String(e) });
      }
    } finally {
      if (mountedRef.current) setSavingAmend(false);
    }
  };

  const dismissGroup = (group: CauseGroup) => {
    for (const f of group.findings) {
      onDismissFinding(f.id);
    }
    setFeedback({
      ok: true,
      message: `「${group.title}」の指摘 ${group.findings.length}件を原文維持として閉じました。`,
    });
  };

  return (
    <div className="cause-review-layout">
      <div className="cause-review-list">
        <div className="cause-section-head">
          <h2 className="h-label">原因別の判断（{groups.length}件）</h2>
        </div>
        {groups.length === 0 ? (
          <p className="empty cause-empty">
            現在の AI 指摘や変化の薄いシーンはありません。一括点検やエディタ AI
            支援を実行すると、原因ごとに束ねてここへ届きます。
          </p>
        ) : (
          groups.map((g) => {
            const active = activeGroup?.id === g.id;
            return (
              <button
                key={g.id}
                type="button"
                className={
                  active ? "cause-list-item is-selected" : "cause-list-item"
                }
                aria-pressed={active}
                onClick={() => setSelectedGroupId(g.id)}
              >
                <div className="cause-list-title">{g.title}</div>
                <div className="t-caption t-3 cause-list-meta">
                  <span>{g.itemCount}件</span>
                  <span>·</span>
                  <span>{g.sceneCount}シーン</span>
                  {g.relatedClause !== null && (
                    <span className="tag tag-accent">設定連動</span>
                  )}
                </div>
              </button>
            );
          })
        )}

        <div className="cause-section-head cause-spot-head">
          <h2 className="h-label">
            指摘なし・抜き取り確認（{report?.spot_checks.length ?? 0}件）
          </h2>
          <span className="t-caption t-3">
            AI 点検で問題が出なかったシーンも章ごとに 1 件ずつ目で確かめます
          </span>
        </div>
        {(report?.spot_checks.length ?? 0) === 0 ? (
          <p className="t-caption t-3 cause-empty">
            抜き取り対象の AI 生成シーンはありません。
          </p>
        ) : (
          <ul className="cause-spot-list">
            {report?.spot_checks.map((sp) => (
              <li key={sp.scene_id}>
                <button
                  type="button"
                  className="lrow"
                  onClick={() => {
                    const sc = sceneById.get(sp.scene_id);
                    if (sc !== undefined) onOpenScene(sc);
                  }}
                >
                  <span className="name">
                    {sp.title || sp.scene_id}{" "}
                    <span className="id">{sp.scene_id}</span>
                  </span>
                  <span className="meta">
                    {sp.unread_ai_lines > 0
                      ? `未読 ${sp.unread_ai_lines}行`
                      : formatChars(sp.chars)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>

      <div className="cause-review-detail">
        {feedback !== null && (
          <p
            className={feedback.ok ? "notice" : "notice notice-warn"}
            role="status"
          >
            {feedback.message}
          </p>
        )}

        {activeGroup === null ? (
          <p className="empty">左の一覧から原因を選ぶと詳細を確認できます。</p>
        ) : (
          <>
            <div className="cause-detail-head">
              <div>
                <h2 className="h2">{activeGroup.title}</h2>
                <p className="t-small t-2">{activeGroup.summary}</p>
              </div>
              {activeGroup.findings.length > 0 && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => dismissGroup(activeGroup)}
                >
                  原文を維持（一括で閉じる）
                </button>
              )}
            </div>

            {clause !== null && (
              <section
                className="cause-clause-box"
                aria-label="根拠となる設定DB条項"
              >
                <div className="cause-clause-head">
                  <span className="h-label">
                    根拠設定：{clause.entryName} · {clause.fieldLabel}
                  </span>
                  {usage !== null && (
                    <span className="t-caption t-2">
                      設定更新の波及目安：{usage.scenes.length}シーン・台詞{" "}
                      {usage.lines}行
                    </span>
                  )}
                  <span className="grow" />
                  <button
                    type="button"
                    className="btn btn-link btn-sm"
                    onClick={() => onOpenEntry(clause.entryPath)}
                  >
                    設定DBで開く
                  </button>
                  {clause.editableInline && !amending && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={entryDirty}
                      title={
                        entryDirty
                          ? "設定画面に未保存の編集があります。先に保存または破棄してから更新してください"
                          : undefined
                      }
                      onClick={() => setAmending(true)}
                    >
                      設定を更新する
                    </button>
                  )}
                </div>

                {entryDirty && (
                  <p className="t-caption story-impact-warn">
                    このエントリには設定画面の未保存編集があるため、インライン更新を止めています。
                  </p>
                )}

                {!clause.editableInline && (
                  <p className="t-caption t-2">
                    この項目はリスト・選択肢などの構造化フィールドのため、上の「設定DBで開く」から編集してください。
                  </p>
                )}

                {amending && clause.editableInline ? (
                  <div className="cause-amend-editor">
                    <textarea
                      className="textarea"
                      rows={3}
                      value={amendValue}
                      disabled={savingAmend}
                      onChange={(e) => setAmendValue(e.target.value)}
                      onKeyDown={(e) => {
                        if (isComposingKey(e)) return;
                        if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
                          e.preventDefault();
                          void saveAmendment();
                        } else if (e.key === "Escape") {
                          e.preventDefault();
                          setAmending(false);
                          setAmendValue(clause.currentValue);
                        }
                      }}
                    />
                    <div className="cause-amend-actions">
                      <button
                        type="button"
                        className="btn btn-primary btn-sm"
                        disabled={savingAmend || entryDirty}
                        onClick={() => void saveAmendment()}
                      >
                        {savingAmend
                          ? "更新しています…"
                          : "設定DBへ反映（⌘Enter）"}
                      </button>
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={savingAmend}
                        onClick={() => {
                          setAmending(false);
                          setAmendValue(clause.currentValue);
                        }}
                      >
                        キャンセル
                      </button>
                    </div>
                  </div>
                ) : (
                  <p className="t-small cause-clause-text">
                    {clause.currentValue !== ""
                      ? clause.currentValue
                      : "（未記入）"}
                  </p>
                )}
              </section>
            )}

            {activeGroup.findings.length > 0 && (
              <section className="cause-items" aria-label="該当する指摘">
                <h3 className="h-label">
                  該当する指摘（{activeGroup.findings.length}件）
                </h3>
                {activeGroup.findings.map((r) => {
                  const sc =
                    r.finding.scene !== null
                      ? (sceneById.get(r.finding.scene) ?? null)
                      : null;
                  const fixPlan =
                    findingFix !== undefined
                      ? optionsForAiFinding({
                          task: r.task,
                          finding: r.finding,
                          sceneSummary: sc,
                        })
                      : null;
                  return (
                    <div key={r.id} className="cause-finding-row">
                      <div className="cause-finding-top">
                        <span className={`ai-severity ${r.finding.severity}`}>
                          {SEVERITY_LABEL[r.finding.severity]}
                        </span>
                        {r.finding.scene !== null && (
                          <span className="mono t-caption t-3">
                            {r.finding.scene}
                          </span>
                        )}
                        {r.finding.line !== null && (
                          <span className="mono t-caption t-3">
                            ^{r.finding.line}
                          </span>
                        )}
                        <span className="t-small">{r.finding.message}</span>
                      </div>
                      <div className="cause-finding-actions">
                        <button
                          type="button"
                          className="btn btn-sm"
                          disabled={
                            r.finding.file === null || r.finding.span === null
                          }
                          onClick={() => onGoToFinding(r)}
                        >
                          本文で直接書く
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => onDismissFinding(r.id)}
                        >
                          原文を維持
                        </button>
                      </div>
                      {findingFix !== undefined && fixPlan !== null && (
                        <FindingFixDrawer
                          findingKey={`cause:${r.id}`}
                          originKind="finding_fix"
                          options={fixPlan.options}
                          blockedReason={fixPlan.blockedReason}
                          fixAi={findingFix}
                        />
                      )}
                    </div>
                  );
                })}
              </section>
            )}

            {activeGroup.staticScenes.length > 0 && (
              <section
                className="cause-items"
                aria-label="構造変化の薄いシーン"
              >
                <h3 className="h-label">
                  変化の薄いシーン（{activeGroup.staticScenes.length}件）
                </h3>
                {activeGroup.staticScenes.map((st) => (
                  <div key={st.scene_id} className="cause-finding-row">
                    <div className="cause-finding-top">
                      <span className="tag tag-warn">変化なし</span>
                      <strong>{st.title || st.scene_id}</strong>
                      <span className="mono t-caption t-3">{st.scene_id}</span>
                      <span className="t-caption t-2">
                        {formatChars(st.chars)}
                      </span>
                    </div>
                    <p className="t-small t-2">{st.message}</p>
                    <div className="cause-finding-actions">
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() => {
                          const sc = sceneById.get(st.scene_id);
                          if (sc !== undefined) onOpenScene(sc);
                        }}
                      >
                        本文で開く
                      </button>
                    </div>
                  </div>
                ))}
              </section>
            )}
          </>
        )}
      </div>
    </div>
  );
}
