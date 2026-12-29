// キャラクター深掘りAI 第3段「影響確認」サブタブ（T4-41、D096）：
// 「変更前 → 変更後」の設定差分とコアの逆引き（entry_usage・あらすじ・関連設定・伏線）を組み合わせ、
// AI 呼び出し前の事実ベース影響サマリ表示＋AI による矛盾洗い出し・該当箇所ジャンプ・メモ保存を行う。

import { useEffect, useMemo, useRef, useState } from "react";
import { fieldLabel, proposalValueText } from "../ai/fields.ts";
import { QuickRun } from "../ai/QuickRun.tsx";
import { entryImpactScope } from "../core/api.ts";
import type {
  Entry,
  FieldDiffItem,
  IdeaCandidate,
  ImpactFinding,
  ImpactScope,
  SceneSummary,
} from "../core/types.ts";
import type {
  CharacterDevDraft,
  CharacterDevTask,
} from "./CharacterDevPanel.tsx";
import {
  buildImpactScanRequest,
  EMPTY_DIFFS,
  filterImpactFindings,
  type ImpactFilter,
  impactFindingMemoKey,
  impactFindingsBundleToIdea,
  impactFindingToIdea,
  impactKindLabel,
  impactSeverityLabel,
  parseImpactScanRequest,
  resolveImpactDiffs,
} from "./characterDev.ts";
import { type ImpactFixAi, ImpactFixDrawer } from "./ImpactFixDrawer.tsx";

interface Props {
  readonly entry: Entry;
  readonly entryText: string | null;
  readonly characterName: string;
  readonly fieldLabels: Readonly<Record<string, string>>;
  readonly scenes: readonly SceneSummary[];
  readonly settingsVersion: number;
  readonly task: CharacterDevTask;
  readonly impactFix?: ImpactFixAi;
  readonly draft: CharacterDevDraft;
  readonly onPatchDraft: (patch: Partial<CharacterDevDraft>) => void;
  /** このセッションで最初にこのエントリを開いたときのファイル全文（手編集の差分検出に使う）。 */
  readonly baselineText: string | null;
  /** 直近の一括採用で記録された設定差分。 */
  readonly lastAdoptDiffs: readonly FieldDiffItem[];
  /** 見直しタブの「採用前に影響を確認」から渡されたドライラン差分。 */
  readonly dryRun: {
    readonly diffs: readonly FieldDiffItem[];
    readonly label: string;
  } | null;
  readonly savedKeys: ReadonlySet<string>;
  readonly onSaveIdea: (
    memoKey: string,
    candidate: IdeaCandidate,
    task: string,
    model: string,
  ) => Promise<{ readonly saved: boolean; readonly problem: string | null }>;
  readonly onDismiss: (run: number) => void;
  readonly onOpenLocation: (file: string, offset: number) => void;
  readonly onOpenEntryPath: (path: string) => boolean;
  readonly onOpenPlot?: (target?: {
    readonly file: string | null;
    readonly route: string | null;
  }) => void;
  readonly disabledReasonOf: (
    task: CharacterDevTask,
    extra: string | null,
  ) => string | null;
}

const FILTERS: readonly (readonly [ImpactFilter, string])[] = [
  ["all", "すべて"],
  ["error", "矛盾"],
  ["scene", "シーン"],
  ["synopsis", "あらすじ"],
  ["bible", "設定DB"],
];

const MAX_SCOPE_SCENE_LINKS = 12;

export function CharacterImpactTab({
  entry,
  entryText,
  characterName,
  fieldLabels,
  scenes,
  settingsVersion,
  task,
  impactFix,
  draft,
  onPatchDraft,
  baselineText,
  lastAdoptDiffs,
  dryRun,
  savedKeys,
  onSaveIdea,
  onDismiss,
  onOpenLocation,
  onOpenEntryPath,
  onOpenPlot,
  disabledReasonOf,
}: Props) {
  const [scope, setScope] = useState<ImpactScope | null>(null);
  const [scopeError, setScopeError] = useState<string | null>(null);
  const [scopeDetailsOpen, setScopeDetailsOpen] = useState(false);
  const [filter, setFilter] = useState<ImpactFilter>("all");
  const [savingIdea, setSavingIdea] = useState(false);
  const [ideaError, setIdeaError] = useState<string | null>(null);
  const [navNotice, setNavNotice] = useState<string | null>(null);

  // 同期的に現在エントリ以外の scope を遮断する（切替直後の他キャラ差分混入を防ぐ）。
  const currentScope =
    scope !== null && scope.entry_path === entry.path ? scope : null;

  const { effectiveSource, explicitDiffs, activeDiffs, waitingScope } = useMemo(
    () =>
      resolveImpactDiffs({
        entryPath: entry.path,
        source: draft.impactSource,
        dryRunDiffs: dryRun?.diffs ?? null,
        lastAdoptDiffs,
        scopeEntryPath: currentScope?.entry_path ?? null,
        scopeDiffs: currentScope?.diffs ?? null,
      }),
    [
      entry.path,
      draft.impactSource,
      dryRun?.diffs,
      lastAdoptDiffs,
      currentScope,
    ],
  );

  // 配列参照ではなく内容キーを effect 依存に使い、manual モード等での無限 IPC ループを防ぐ。
  const explicitDiffsKey = useMemo(
    () => (explicitDiffs.length === 0 ? "" : JSON.stringify(explicitDiffs)),
    [explicitDiffs],
  );
  const explicitDiffsRef = useRef(explicitDiffs);
  explicitDiffsRef.current = explicitDiffs;

  // コアの逆引き影響範囲を取得する（本文の scenes 変更・設定変更でも最新化する）。
  useEffect(() => {
    void entryText;
    void scenes;
    void settingsVersion;
    void explicitDiffsKey;
    let live = true;
    setScope(null);
    setScopeError(null);
    const diffsToSend = explicitDiffsRef.current;
    const useBaseline =
      effectiveSource === "recent" && diffsToSend.length === 0
        ? baselineText
        : null;
    entryImpactScope(
      entry.path,
      useBaseline,
      diffsToSend.length > 0 ? diffsToSend : null,
    )
      .then((s) => {
        if (live) setScope(s);
      })
      .catch((e: unknown) => {
        if (live) {
          setScope(null);
          setScopeError(String(e));
        }
      });
    return () => {
      live = false;
    };
  }, [
    entry.path,
    entryText,
    effectiveSource,
    explicitDiffsKey,
    baselineText,
    scenes,
    settingsVersion,
  ]);

  useEffect(() => {
    void entry.path;
    setIdeaError(null);
    setNavNotice(null);
    setFilter("all");
  }, [entry.path]);

  const scanReq = useMemo(
    () =>
      buildImpactScanRequest({
        entry: entry.path,
        diffs: activeDiffs,
        changeSummary: draft.impactSummary,
        focus: draft.impactFocus,
      }),
    [entry.path, activeDiffs, draft.impactSummary, draft.impactFocus],
  );
  const scanRunner = useMemo(() => task.runner(scanReq), [task, scanReq]);
  const { ok: scanOk, failed: scanFailed } = task.resultFor(entry.path);
  const findings: readonly ImpactFinding[] = scanOk?.impactFindings ?? [];
  const staleScan =
    scanOk !== null &&
    scanOk.request !== undefined &&
    scanOk.request !== scanReq;

  // 絞り込み前に元のインデックスをペアリングし、絞り込み切替や同行2件でもメモキーがずれないようにする。
  const indexedFindings = useMemo(
    () => findings.map((finding, origIdx) => ({ finding, origIdx })),
    [findings],
  );
  const visibleFindings = useMemo(() => {
    const allowed = new Set(filterImpactFindings(findings, filter));
    return indexedFindings.filter((item) => allowed.has(item.finding));
  }, [findings, filter, indexedFindings]);

  const canRun =
    !waitingScope &&
    (activeDiffs.length > 0 || draft.impactSummary.trim() !== "");

  const saveIdea = async (
    memoKey: string,
    candidate: IdeaCandidate,
    model: string,
  ) => {
    setSavingIdea(true);
    setIdeaError(null);
    try {
      const res = await onSaveIdea(
        memoKey,
        candidate,
        task.id ?? "character_impact_scan",
        model,
      );
      if (res.problem !== null) {
        setIdeaError(
          res.saved
            ? `メモは保存しましたが、出自を記録できませんでした：${res.problem}`
            : res.problem,
        );
      }
    } finally {
      setSavingIdea(false);
    }
  };

  const openFinding = (f: ImpactFinding) => {
    setNavNotice(null);
    if (f.target_kind === "scene") {
      // 行IDが無い（または行ID未解決でシーン見出しへフォールバック）場合は最新のシーン位置を引く。
      if (f.target_id !== null && (f.line === null || f.unresolved)) {
        const liveScene = scenes.find((s) => s.id === f.target_id);
        if (liveScene !== undefined) {
          onOpenLocation(liveScene.file, liveScene.span[0]);
          return;
        }
      }
      if (f.file !== null && f.span !== null) {
        onOpenLocation(f.file, f.span[0]);
      }
      return;
    }
    if (f.target_kind === "synopsis") {
      if (f.file !== null && onOpenPlot !== undefined) {
        onOpenPlot({ file: f.file, route: f.target_id });
      }
      return;
    }
    if (f.file !== null) {
      if (!onOpenEntryPath(f.file)) {
        setNavNotice(
          `${f.target_label}（${f.file}）は削除または移動されたため開けません。`,
        );
      }
    }
  };

  const canOpenFinding = (f: ImpactFinding): boolean => {
    if (f.target_kind === "scene") return f.file !== null && f.span !== null;
    if (f.target_kind === "synopsis")
      return f.file !== null && onOpenPlot !== undefined;
    return f.file !== null;
  };

  const openScopeEntry = (path: string, name: string) => {
    setNavNotice(null);
    if (!onOpenEntryPath(path)) {
      setNavNotice(`${name}（${path}）は削除または移動されたため開けません。`);
    }
  };

  return (
    <section
      id="char-dev-panel-impact"
      role="tabpanel"
      aria-labelledby="char-dev-tab-impact"
      className="char-dev-body"
    >
      <p className="t-small t-2">
        設定の変更差分とコアの逆引き（登場・言及シーン・あらすじ・他キャラ・関係・伏線）から矛盾や要確認箇所を洗い出します。
      </p>

      {/* 1. コア計算の逆引きサマリ（AI 不要・即時） */}
      {scopeError !== null && (
        <p className="notice notice-warn">逆引きを読めません：{scopeError}</p>
      )}
      {navNotice !== null && <p className="notice notice-warn">{navNotice}</p>}
      {currentScope !== null && (
        <div className="char-dev-scope-box">
          <div className="char-dev-scope-cards">
            <div className="char-dev-scope-card">
              <strong>{currentScope.scenes.length}</strong>
              <span>シーン</span>
            </div>
            <div className="char-dev-scope-card">
              <strong>{currentScope.synopses.length}</strong>
              <span>あらすじ</span>
            </div>
            <div className="char-dev-scope-card">
              <strong>{currentScope.related_entries.length}</strong>
              <span>関連設定</span>
            </div>
            <div className="char-dev-scope-card">
              <strong>{currentScope.variables.length}</strong>
              <span>変数</span>
            </div>
          </div>
          {(currentScope.scenes.length > 0 ||
            currentScope.synopses.length > 0 ||
            currentScope.related_entries.length > 0) && (
            <>
              <button
                type="button"
                className="btn btn-sm"
                aria-expanded={scopeDetailsOpen}
                onClick={() => setScopeDetailsOpen((v) => !v)}
              >
                {scopeDetailsOpen
                  ? "逆引き一覧を閉じる"
                  : "逆引き対象を見る（直接移動）"}
              </button>
              {scopeDetailsOpen && (
                <div className="char-dev-scope-list">
                  {currentScope.scenes.length > 0 && (
                    <div>
                      <p className="t-caption t-2">登場・言及シーン</p>
                      <ul className="char-dev-jump-list">
                        {currentScope.scenes
                          .slice(0, MAX_SCOPE_SCENE_LINKS)
                          .map((sc) => (
                            <li key={sc.scene}>
                              <button
                                type="button"
                                className="bible-ref-item"
                                onClick={() =>
                                  onOpenLocation(sc.file, sc.span[0])
                                }
                              >
                                <span>
                                  {sc.scene} {sc.title}
                                </span>
                                <span className="bible-ref-note">
                                  {sc.mention_only
                                    ? `言及のみ ${sc.count}行`
                                    : sc.count > 0
                                      ? `${sc.count}行`
                                      : "登場"}
                                </span>
                              </button>
                            </li>
                          ))}
                      </ul>
                      {currentScope.scenes.length > MAX_SCOPE_SCENE_LINKS && (
                        <p className="t-caption t-2">
                          ほか{" "}
                          {currentScope.scenes.length - MAX_SCOPE_SCENE_LINKS}
                          件のシーンがあります（スキャン対象には含まれます）
                        </p>
                      )}
                    </div>
                  )}
                  {currentScope.synopses.length > 0 && (
                    <div>
                      <p className="t-caption t-2">関連あらすじ</p>
                      <ul className="char-dev-jump-list">
                        {currentScope.synopses.map((syn) => (
                          <li key={syn.file}>
                            <button
                              type="button"
                              className="bible-ref-item"
                              disabled={onOpenPlot === undefined}
                              onClick={() =>
                                onOpenPlot?.({
                                  file: syn.file,
                                  route: syn.route,
                                })
                              }
                            >
                              <span>{syn.route ?? "共通"}</span>
                              <span className="bible-ref-note">{syn.file}</span>
                            </button>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                  {currentScope.related_entries.length > 0 && (
                    <div>
                      <p className="t-caption t-2">関連する設定DB</p>
                      <ul className="char-dev-jump-list">
                        {currentScope.related_entries.map((rel) => (
                          <li key={rel.path}>
                            <button
                              type="button"
                              className="bible-ref-item"
                              onClick={() => openScopeEntry(rel.path, rel.name)}
                            >
                              <span>{rel.name}</span>
                              <span className="bible-ref-note">
                                {impactKindLabel(rel.target_kind)} ·{" "}
                                {rel.relation}
                              </span>
                            </button>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                </div>
              )}
            </>
          )}
        </div>
      )}

      {/* 2. 変更差分の選び方 */}
      <fieldset className="char-dev-chips" aria-label="比較する変更差分">
        <button
          type="button"
          className="char-dev-chip"
          aria-pressed={effectiveSource === "recent"}
          onClick={() => onPatchDraft({ impactSource: "recent" })}
        >
          直近の変更
        </button>
        {dryRun !== null && (
          <button
            type="button"
            className="char-dev-chip"
            aria-pressed={effectiveSource === "dry_run"}
            onClick={() => onPatchDraft({ impactSource: "dry_run" })}
          >
            採用前チェック（{dryRun.diffs.length}）
          </button>
        )}
        <button
          type="button"
          className="char-dev-chip"
          aria-pressed={effectiveSource === "manual"}
          onClick={() => onPatchDraft({ impactSource: "manual" })}
        >
          手入力で指定
        </button>
      </fieldset>

      {effectiveSource === "dry_run" && dryRun !== null && (
        <p className="notice">{dryRun.label}（まだ保存されていません）</p>
      )}

      {effectiveSource !== "manual" && (
        <div className="char-dev-diff-box">
          {waitingScope ? (
            <p className="t-small t-2">逆引きと設定差分を確認しています…</p>
          ) : activeDiffs.length === 0 ? (
            <p className="t-small t-2">
              まだこの画面での設定差分がありません。「見直し」で採用するか、フォームを編集するか、下の「変更内容」へ変更点を直接入力してスキャンできます。
            </p>
          ) : (
            <ul className="char-dev-diff-list">
              {activeDiffs.map((d) => (
                <li key={d.key} className="char-dev-diff-item">
                  <strong>{fieldLabel(d.key, fieldLabels)}</strong>
                  <dl>
                    <dt>前</dt>
                    <dd>
                      {d.before === null
                        ? "（未設定）"
                        : proposalValueText(d.before)}
                    </dd>
                    <dt>後</dt>
                    <dd>
                      {d.after === null
                        ? "（削除／未設定）"
                        : proposalValueText(d.after)}
                    </dd>
                  </dl>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      <label className="char-dev-field">
        <span>
          変更内容の補足
          {activeDiffs.length === 0 ? "（差分が無いときは入力）" : "（任意）"}
        </span>
        <textarea
          rows={2}
          value={draft.impactSummary}
          placeholder="例：一人称を『私』から『僕』へ変更し、紬への態度を警戒気味にした"
          onChange={(e) => onPatchDraft({ impactSummary: e.target.value })}
        />
      </label>

      <label className="char-dev-field">
        <span>特に見たい観点（任意）</span>
        <input
          type="text"
          value={draft.impactFocus}
          placeholder="例：序盤の台詞、髪留めの伏線との整合"
          onChange={(e) => onPatchDraft({ impactFocus: e.target.value })}
        />
      </label>

      <QuickRun
        runner={scanRunner}
        scene={null}
        label="影響範囲の矛盾をスキャン"
        disabledReason={disabledReasonOf(
          task,
          waitingScope
            ? "逆引きと差分を確認しています"
            : canRun
              ? null
              : "変更差分または変更内容を入力します",
        )}
        requestKey={scanReq}
      />

      {ideaError !== null && <p className="notice notice-warn">{ideaError}</p>}

      {scanFailed !== null && (
        <div className="ai-result-head">
          <p className="notice notice-warn">{scanFailed.message}</p>
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => onDismiss(scanFailed.run)}
          >
            閉じる
          </button>
        </div>
      )}

      {scanOk !== null && (
        <div className="char-dev-results">
          <div className="ai-result-head">
            <span className="t-small t-2">
              影響の指摘 {findings.length}件 · {scanOk.tokens}
            </span>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onDismiss(scanOk.run)}
            >
              閉じる
            </button>
          </div>
          {staleScan && (
            <p className="notice">
              前回のスキャン結果です（現在の変更差分・条件と異なります）。必要ならもう一度スキャンしてください。
            </p>
          )}
          {scanOk.unread.map((u, i) => (
            <p
              // biome-ignore lint/suspicious/noArrayIndexKey: 実行結果の注意書きは順序固定
              key={`${scanOk.run}-iu-${i}`}
              className="context-faint ai-prepared-note"
            >
              {u}
            </p>
          ))}
          {findings.length === 0 ? (
            <p className="context-empty">
              {scanOk.unread.length === 0
                ? "既存シーン・あらすじ・関連設定に明確な矛盾は見つかりませんでした。"
                : "指摘を読み取れませんでした。もう一度試してください。"}
            </p>
          ) : (
            <>
              <div className="char-dev-impact-bar">
                <fieldset
                  className="char-dev-chips"
                  aria-label="指摘を絞り込む"
                >
                  {FILTERS.map(([id, label]) => {
                    const count = filterImpactFindings(findings, id).length;
                    return (
                      <button
                        key={id}
                        type="button"
                        className="char-dev-chip"
                        aria-pressed={filter === id}
                        onClick={() => setFilter(id)}
                      >
                        {label}（{count}）
                      </button>
                    );
                  })}
                </fieldset>
                {savedKeys.has(`imp-all:${scanOk.run}`) ? (
                  <span className="context-faint">
                    まとめてメモに残しました
                  </span>
                ) : (
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={savingIdea}
                    onClick={() =>
                      void saveIdea(
                        `imp-all:${scanOk.run}`,
                        impactFindingsBundleToIdea(characterName, findings),
                        scanOk.model,
                      )
                    }
                  >
                    すべてメモに残す
                  </button>
                )}
              </div>

              {visibleFindings.length === 0 ? (
                <p className="context-empty">
                  この絞り込みに当てはまる指摘はありません。
                </p>
              ) : (
                <div className="char-dev-impact-findings">
                  {visibleFindings.map(({ finding: f, origIdx }) => {
                    const memoKey = impactFindingMemoKey(scanOk.run, origIdx);
                    const openable = canOpenFinding(f);
                    const sceneLineFallback =
                      f.target_kind === "scene" &&
                      f.unresolved &&
                      f.file !== null &&
                      f.span !== null;
                    return (
                      <article key={memoKey} className="char-dev-impact-card">
                        <header className="char-dev-impact-head">
                          <span className={`ai-severity ${f.severity}`}>
                            {impactSeverityLabel(f.severity)}
                          </span>
                          <span className="char-dev-impact-kind">
                            {impactKindLabel(f.target_kind)}
                          </span>
                          {f.unresolved && (
                            <span className="t-caption t-2">
                              {sceneLineFallback
                                ? "（行ID未解決・シーン先頭へ）"
                                : "（未解決）"}
                            </span>
                          )}
                        </header>
                        <button
                          type="button"
                          className="char-dev-impact-target"
                          disabled={!openable}
                          onClick={() => openFinding(f)}
                        >
                          <span>{f.target_label}</span>
                          {f.line !== null && !sceneLineFallback && (
                            <span className="mono"> ^{f.line}</span>
                          )}
                        </button>
                        <p className="char-dev-impact-msg">{f.message}</p>
                        {f.suggestion !== null && (
                          <p className="char-dev-impact-suggestion">
                            ヒント：{f.suggestion}
                          </p>
                        )}
                        <div className="char-dev-impact-card-actions">
                          {savedKeys.has(memoKey) ? (
                            <span className="context-faint">
                              メモに残しました
                            </span>
                          ) : (
                            <button
                              type="button"
                              className="btn btn-sm"
                              disabled={savingIdea}
                              onClick={() =>
                                void saveIdea(
                                  memoKey,
                                  impactFindingToIdea(characterName, f),
                                  scanOk.model,
                                )
                              }
                            >
                              メモに残す
                            </button>
                          )}
                        </div>
                        {impactFix !== undefined && (
                          <ImpactFixDrawer
                            findingKey={memoKey}
                            finding={f}
                            sourceEntryPath={entry.path}
                            sourceName={characterName}
                            activeDiffs={
                              parseImpactScanRequest(scanOk.request)?.diffs ??
                              activeDiffs
                            }
                            changeSummary={
                              parseImpactScanRequest(scanOk.request)
                                ?.changeSummary ?? draft.impactSummary
                            }
                            fieldLabels={fieldLabels}
                            settingsVersion={settingsVersion}
                            staleScan={staleScan}
                            fixAi={impactFix}
                          />
                        )}
                      </article>
                    );
                  })}
                </div>
              )}
            </>
          )}
        </div>
      )}
    </section>
  );
}
export { EMPTY_DIFFS };
