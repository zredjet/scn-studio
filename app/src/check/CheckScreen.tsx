// 検証の画面（docs/ui/decisions-v1.md の U19、モック 09-check.html。T4-19）：重大度のチップで絞り、種類ごと・ファイルごと・
// シーンごとにまとめた一覧。行ごとに行き先（今ある移り先）。段階1（保存のたび）と段階2（手で）を分けて示す。
// 右パネルに、選んだ問題の説明・該当の行・修正方法（`fixes.ts` の表）。段階2の結果（カバレッジとエンディング）は一覧の下。

import { useEffect, useMemo, useRef, useState } from "react";
import {
  type FindingFixAi,
  FindingFixDrawer,
} from "../ai/FindingFixDrawer.tsx";
import {
  diagnosticKeyOf,
  optionsForDiagnosticPlan,
  type PersistentUndoRecord,
} from "../ai/findingFix.ts";
import { resolveDiagnosticFix } from "../core/api.ts";
import type {
  DiagnosticFixPlan,
  FileChange,
  IrDiagnostic,
  Playthrough,
  SceneSummary,
  Severity,
  W406QuickfixMode,
} from "../core/types.ts";
import { Icon, type IconName } from "../shell/icons.tsx";
import {
  PanelResizeHandle,
  PanelWidthBar,
} from "../shell/PanelLayoutContext.tsx";
import {
  codeInfo,
  contextLines,
  destinationOf,
  filterBySeverity,
  GROUPING_LABEL,
  type Grouping,
  groupProblems,
  lineNumbers,
  sceneOf,
} from "./fixes.ts";
import { countBySeverity, unregisteredSpeaker } from "./group.ts";
import { PlaythroughResult } from "./PlaythroughPanel.tsx";

interface Props {
  readonly diagnostics: readonly IrDiagnostic[];
  /** 本文のファイル。 */
  readonly files: readonly string[];
  readonly scenes: readonly SceneSummary[];
  /** ファイルの今の内容（行の番号と該当の行）。 */
  readonly textOf: (file: string) => string | undefined;
  /** 行き先へ移る。 */
  readonly onOpen: (d: IrDiagnostic) => void;
  /** 未登録の話者を設定DBの画面で登録する。 */
  readonly onRegister: (name: string) => void;
  /** 右パネルを出す（問題を選んだとき。狭いウィンドウや閉じた欄でも、説明と修正方法が見えるように）。 */
  readonly onShowPanel: () => void;
  /** 段階2（自動巡回と表記の検査）。 */
  readonly stage2: {
    readonly report: Playthrough | null;
    readonly running: boolean;
    readonly error: string | null;
    /** 本文が変わったので、前の結果を捨てた。 */
    readonly discarded: boolean;
    /** 最後に調べた時刻（時:分）。 */
    readonly at: string | null;
    readonly onRun: () => void;
  };
  /** Wave 1：検証診断からの 1 クリック修正案生成・W406 クイックフィックス・永続 Undo バナー（T6-06、D103）。 */
  readonly sessionKey?: string;
  readonly findingFix?: FindingFixAi;
  readonly onApplyW406?: (
    file: string,
    span: readonly [number, number],
    mode: W406QuickfixMode,
  ) => Promise<{
    readonly ok: boolean;
    readonly message: string;
    readonly changes: readonly FileChange[];
  }>;
}

const SEVERITIES: readonly {
  readonly severity: Severity;
  readonly label: string;
  readonly icon: IconName;
}[] = [
  { severity: "error", label: "エラー", icon: "error" },
  { severity: "warning", label: "警告", icon: "warning" },
  { severity: "info", label: "情報", icon: "info" },
];

const ICON: Readonly<Record<Severity, IconName>> = {
  error: "error",
  warning: "warning",
  info: "info",
};

/** 診断の見分け（一覧の選択とキー：同一スパンの複数 W806 等も message を含めて区別する）。 */
const keyOf = diagnosticKeyOf;

export function CheckScreen({
  diagnostics,
  files,
  scenes,
  textOf,
  onOpen,
  onRegister,
  onShowPanel,
  stage2,
  sessionKey = "",
  findingFix,
  onApplyW406,
}: Props) {
  const [severity, setSeverity] = useState<Severity | null>(null);
  const [grouping, setGrouping] = useState<Grouping>("category");
  const [selected, setSelected] = useState<string | null>(null);
  /** 採用後に段階1診断が消滅／段階2結果が破棄されても残る上位 Undo スタック（T6-06、D103）。 */
  const [undoStack, setUndoStack] = useState<readonly PersistentUndoRecord[]>(
    [],
  );
  const [undoBusy, setUndoBusy] = useState(false);
  const [undoNotice, setUndoNotice] = useState<{
    readonly ok: boolean;
    readonly text: string;
  } | null>(null);
  const [bannerDismissed, setBannerDismissed] = useState(false);
  const w406UndoSeq = useRef(100_000);

  useEffect(() => {
    void sessionKey;
    setUndoStack([]);
    setUndoNotice(null);
    setBannerDismissed(false);
  }, [sessionKey]);

  const pushUndo = (record: PersistentUndoRecord) => {
    setUndoStack((prev) => [...prev, record]);
    setUndoNotice({ ok: true, text: `適用しました：${record.label}` });
    setBannerDismissed(false);
  };

  const handleTopUndo = async () => {
    const top = undoStack[undoStack.length - 1];
    if (top === undefined || findingFix === undefined || undoBusy) return;
    setUndoBusy(true);
    setUndoNotice(null);
    setBannerDismissed(false);
    const err = await findingFix.onUndoRecord(top);
    setUndoBusy(false);
    if (err === null) {
      setUndoStack((prev) => prev.slice(0, -1));
      setUndoNotice({ ok: true, text: `元に戻しました：${top.label}` });
    } else {
      setUndoNotice({ ok: false, text: err });
    }
  };
  const topUndo = undoStack[undoStack.length - 1] ?? null;
  const counts = countBySeverity(diagnostics);
  const total = counts.error + counts.warning + counts.info;
  const groups = useMemo(
    () =>
      groupProblems(
        filterBySeverity(diagnostics, severity),
        grouping,
        files,
        scenes,
      ),
    [diagnostics, severity, grouping, files, scenes],
  );
  const lines = useMemo(
    () => lineNumbers(diagnostics, textOf),
    [diagnostics, textOf],
  );
  const current = diagnostics.find((d) => keyOf(d) === selected) ?? null;

  const place = (d: IrDiagnostic) => {
    const s = sceneOf(scenes, d);
    const line = lines.get(d) ?? null;
    const file = d.file.replace(/^story\//, "");
    return [s?.id, line === null ? file : `${file} ${line}行`]
      .filter((x) => x !== undefined)
      .join(" · ");
  };
  const stage2Text = stage2.running
    ? "調べています…"
    : stage2.report !== null
      ? `済み${stage2.at === null ? "" : `（${stage2.at} に調べた）`}`
      : stage2.discarded
        ? "本文が変わったので、前の結果を消しました"
        : "まだ";

  return (
    <div className="check-screen-body">
      <main className="check-main" aria-label="検証の一覧">
        <header className="work-head check-head">
          <h1 className="h1">検証</h1>
          <fieldset className="check-chips" aria-label="重大度で絞る">
            <button
              type="button"
              className="chip"
              aria-pressed={severity === null}
              onClick={() => setSeverity(null)}
            >
              すべて {total}
            </button>
            {SEVERITIES.map((s) => (
              <button
                key={s.severity}
                type="button"
                className={`chip chip-${s.severity}`}
                aria-pressed={severity === s.severity}
                onClick={() =>
                  setSeverity(severity === s.severity ? null : s.severity)
                }
              >
                <Icon name={s.icon} size={13} stroke={2} />
                {s.label} {counts[s.severity]}
              </button>
            ))}
          </fieldset>
          <select
            className="select check-grouping"
            aria-label="まとめ方"
            value={grouping}
            onChange={(event) => setGrouping(event.target.value as Grouping)}
          >
            {(Object.keys(GROUPING_LABEL) as Grouping[]).map((g) => (
              <option key={g} value={g}>
                {GROUPING_LABEL[g]}
              </option>
            ))}
          </select>
          <span className="grow" />
          <button
            type="button"
            className="btn"
            disabled={stage2.running}
            title="段階2（自動巡回と表記の検査）を実行する。保存していない本文も含める"
            onClick={stage2.onRun}
          >
            {stage2.running
              ? "調べています…"
              : stage2.report === null
                ? "段階2を調べる"
                : "段階2を調べ直す"}
          </button>
        </header>
        <div className="check-stages">
          <span>
            <Icon name="saved" size={13} stroke={2} />
            段階1 構文・参照・構造（保存のたびに）
          </span>
          <span>
            {stage2.report !== null ? (
              <Icon name="saved" size={13} stroke={2} />
            ) : (
              <span className="check-stage-dot" aria-hidden="true" />
            )}
            段階2 到達・条件・表記（手動）：{stage2Text}
          </span>
        </div>
        {stage2.error !== null && (
          <p className="notice notice-danger check-band" role="alert">
            {stage2.error}
          </p>
        )}
        {!bannerDismissed && (topUndo !== null || undoNotice !== null) && (
          <div
            className={
              undoNotice?.ok === false
                ? "check-undo-banner notice-warn"
                : "check-undo-banner"
            }
            role={undoNotice?.ok === false ? "alert" : "status"}
          >
            <span className="t-small">
              {undoNotice !== null
                ? undoNotice.text
                : `直前の修正を元に戻せます：${topUndo?.label ?? ""}`}
            </span>
            <span className="grow" />
            {topUndo !== null && findingFix !== undefined && (
              <button
                type="button"
                className="btn btn-sm"
                disabled={undoBusy}
                onClick={() => void handleTopUndo()}
              >
                元に戻す（Undo
                {undoStack.length > 1 ? ` · ${undoStack.length}` : ""}）
              </button>
            )}
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => {
                setUndoNotice(null);
                setBannerDismissed(true);
              }}
            >
              閉じる
            </button>
          </div>
        )}
        <div className="check-scroll">
          {total === 0 ? (
            <p className="empty">問題はありません。</p>
          ) : groups.length === 0 ? (
            <p className="empty">この重大度の問題はありません。</p>
          ) : (
            <div className="table-wrap">
              <table className="table check-table">
                <thead>
                  <tr>
                    <th>コード</th>
                    <th>内容</th>
                    <th>場所</th>
                    <th aria-label="行き先" />
                  </tr>
                </thead>
                <tbody>
                  {groups.map((g) => (
                    <GroupRows
                      key={g.label}
                      label={g.label}
                      items={g.items}
                      selected={selected}
                      files={files}
                      place={place}
                      onSelect={(d) => {
                        setSelected(keyOf(d));
                        onShowPanel();
                      }}
                      onOpen={onOpen}
                      onRegister={onRegister}
                    />
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {stage2.report !== null && (
            <PlaythroughResult report={stage2.report} />
          )}
        </div>
      </main>
      <PanelResizeHandle />
      <aside className="check-side ctx-column" aria-label="選んだ問題">
        <PanelWidthBar />
        {current === null ? (
          <>
            <div className="panel-head">
              <h2 className="h-label">選んだ問題</h2>
            </div>
            <p className="empty check-side-empty">
              問題を選ぶと、説明・該当の行・修正方法が出ます。
            </p>
          </>
        ) : (
          <Detail
            d={current}
            files={files}
            place={place(current)}
            text={textOf(current.file)}
            onOpen={onOpen}
            findingFix={findingFix}
            onApplyW406={onApplyW406}
            onUndoRegistered={pushUndo}
            nextLocalUndoId={() => ++w406UndoSeq.current}
          />
        )}
      </aside>
    </div>
  );
}

function GroupRows({
  label,
  items,
  selected,
  files,
  place,
  onSelect,
  onOpen,
  onRegister,
}: {
  readonly label: string;
  readonly items: readonly IrDiagnostic[];
  readonly selected: string | null;
  readonly files: readonly string[];
  readonly place: (d: IrDiagnostic) => string;
  readonly onSelect: (d: IrDiagnostic) => void;
  readonly onOpen: (d: IrDiagnostic) => void;
  readonly onRegister: (name: string) => void;
}) {
  return (
    <>
      <tr className="grp">
        <td colSpan={4}>
          {label} <span className="check-count">{items.length}</span>
        </td>
      </tr>
      {items.map((d) => {
        const destination = destinationOf(d, files);
        const speaker = unregisteredSpeaker(d);
        const isSelected = keyOf(d) === selected;
        return (
          <tr key={keyOf(d)} className={isSelected ? "is-selected" : undefined}>
            <td className={`check-code ${d.severity}`}>
              <button
                type="button"
                className="check-select"
                aria-pressed={isSelected}
                title="説明と修正方法を右パネルに出す"
                onClick={() => onSelect(d)}
              >
                <Icon name={ICON[d.severity]} size={13} stroke={2} />
                <span className="mono">{d.code}</span>
              </button>
            </td>
            <td>
              <button
                type="button"
                className="check-row-message"
                onClick={() => onSelect(d)}
              >
                {d.message}
              </button>
              {speaker !== null && (
                <button
                  type="button"
                  className="btn btn-link btn-sm"
                  onClick={() => onRegister(speaker)}
                >
                  {speaker} を登録
                </button>
              )}
            </td>
            <td className="check-row-place">{place(d)}</td>
            <td className="check-action">
              {destination !== null && (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => onOpen(d)}
                >
                  {destination}
                </button>
              )}
            </td>
          </tr>
        );
      })}
    </>
  );
}

function Detail({
  d,
  files,
  place,
  text,
  onOpen,
  findingFix,
  onApplyW406,
  onUndoRegistered,
  nextLocalUndoId,
}: {
  readonly d: IrDiagnostic;
  readonly files: readonly string[];
  readonly place: string;
  readonly text: string | undefined;
  readonly onOpen: (d: IrDiagnostic) => void;
  readonly findingFix?: FindingFixAi;
  readonly onApplyW406?: Props["onApplyW406"];
  readonly onUndoRegistered?: (record: PersistentUndoRecord) => void;
  readonly nextLocalUndoId?: () => number;
}) {
  const info = codeInfo(d.code);
  const destination = destinationOf(d, files);
  const around = contextLines(text, d.span[0]);
  const [fixPlan, setFixPlan] = useState<DiagnosticFixPlan | null>(null);
  const [planLoading, setPlanLoading] = useState(false);
  const [w406Busy, setW406Busy] = useState(false);
  const [w406Error, setW406Error] = useState<string | null>(null);

  const diagKey = diagnosticKeyOf(d);
  const spanStart = d.span[0];
  const spanEnd = d.span[1];
  const hasFindingFix = findingFix !== undefined;
  const savedVersion = findingFix?.savedVersion ?? 0;
  const settingsVersion = findingFix?.settingsVersion ?? 0;
  const lastDiagKeyRef = useRef<string | null>(null);

  // `findingFix` オブジェクト参照はストリーミング 100ms 進捗ごとに再生成されるため依存に含めない
  // （含めると毎フレーム resolveDiagnosticFix が再実行され FindingFixDrawer がアンマウントされる）。
  useEffect(() => {
    void savedVersion;
    void settingsVersion;
    if (!hasFindingFix) {
      setFixPlan(null);
      setPlanLoading(false);
      lastDiagKeyRef.current = null;
      return;
    }
    const diagChanged = lastDiagKeyRef.current !== diagKey;
    lastDiagKeyRef.current = diagKey;
    if (diagChanged) {
      setFixPlan(null);
    }
    let live = true;
    setPlanLoading(true);
    setW406Error(null);
    resolveDiagnosticFix(d.code, d.file, [spanStart, spanEnd], d.message)
      .then((plan) => {
        if (live) setFixPlan(plan);
      })
      .catch(() => {
        if (live) setFixPlan(null);
      })
      .finally(() => {
        if (live) setPlanLoading(false);
      });
    return () => {
      live = false;
    };
  }, [
    diagKey,
    hasFindingFix,
    savedVersion,
    settingsVersion,
    d.code,
    d.file,
    spanStart,
    spanEnd,
    d.message,
  ]);

  const resolved = useMemo(
    () => (fixPlan === null ? null : optionsForDiagnosticPlan(d, fixPlan)),
    [d, fixPlan],
  );

  const runW406 = async (
    file: string,
    span: readonly [number, number],
    mode: W406QuickfixMode,
  ) => {
    if (onApplyW406 === undefined || w406Busy) return;
    setW406Busy(true);
    setW406Error(null);
    const res = await onApplyW406(file, span, mode);
    setW406Busy(false);
    if (res.ok && res.changes.length > 0) {
      onUndoRegistered?.({
        id: nextLocalUndoId?.() ?? Date.now(),
        kind: "story",
        label: res.message,
        changes: res.changes,
      });
    } else if (!res.ok) {
      setW406Error(res.message);
    }
  };

  return (
    <>
      <div className="panel-head">
        <h2 className="h2">{info.title}</h2>
        <span className="mono t-caption t-3">{d.code}</span>
      </div>
      <section className="section" aria-label="説明">
        {info.about !== "" && (
          <p className="t-small check-about">{info.about}</p>
        )}
        <p className="t-small t-2 check-message-full">{d.message}</p>
        {around.length > 0 && (
          <pre className="check-snippet">
            {around.map((l) => (
              <span key={l.line} className={l.at ? "at" : undefined}>
                <span className="no">{l.line}</span>
                {l.text}
                {"\n"}
              </span>
            ))}
          </pre>
        )}
        <span className="t-caption t-3">{place}</span>
        {destination !== null && (
          <button
            type="button"
            className="btn btn-sm check-open"
            onClick={() => onOpen(d)}
          >
            {destination}
          </button>
        )}
      </section>
      {findingFix !== undefined && (
        <section className="section check-ai-fix" aria-label="1クリック修正">
          <h3 className="h-label">修正アクション</h3>
          {planLoading && fixPlan === null && (
            <p className="t-caption t-3">修正できるか確認しています…</p>
          )}
          {resolved?.w406Action != null && (
            <div className="check-w406-box">
              <p className="t-caption t-2">
                全角記号「{resolved.w406Action.symbol}」を LLM
                を呼ばずに確定的に直します。
              </p>
              {w406Error !== null && (
                <p className="notice notice-warn">{w406Error}</p>
              )}
              <div className="ai-actions">
                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  disabled={w406Busy}
                  title={resolved.w406Action.halfwidth_preview}
                  onClick={() => {
                    const act = resolved.w406Action;
                    if (act !== null) {
                      void runW406(act.file, act.span, "halfwidth");
                    }
                  }}
                >
                  半角にする
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={w406Busy}
                  title={resolved.w406Action.escape_preview}
                  onClick={() => {
                    const act = resolved.w406Action;
                    if (act !== null) {
                      void runW406(act.file, act.span, "escape");
                    }
                  }}
                >
                  \ で地の文のまま
                </button>
              </div>
            </div>
          )}
          {resolved !== null &&
            (resolved.options.length > 0 ||
              resolved.blockedReason !== null) && (
              <FindingFixDrawer
                key={fixPlan?.identity ?? diagKey}
                findingKey={`diag:${fixPlan?.identity ?? diagKey}`}
                originKind="diagnostic_fix"
                options={resolved.options}
                blockedReason={resolved.blockedReason}
                fixAi={findingFix}
                defaultOpen={true}
                onUndoRegistered={onUndoRegistered}
              />
            )}
        </section>
      )}
      {info.fixes.length > 0 && (
        <section className="section" aria-label="修正方法">
          <h3 className="h-label">修正方法</h3>
          <ol className="check-fixes">
            {info.fixes.map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ol>
        </section>
      )}
    </>
  );
}
