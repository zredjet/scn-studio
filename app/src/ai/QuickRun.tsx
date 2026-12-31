// ほかの画面（フロー図、企画の画面）から1つのAIタスクを実行するボタン（T3-10、D071）。実行はAI実行の画面と
// 同じく App が持つ（`TaskRunner`）。クラウドの接続先では、送信内容（節と見積もり）を見せて「送る」で送る
// （コアは確認した内容の要約値と同じときだけ送る）。

import { useEffect, useRef, useState } from "react";
import type { AiPrepared } from "../core/types.ts";
import { AiMark } from "../shell/AiMark.tsx";
import {
  AUTO_REPAIR_CONFIRM_NOTE,
  blocker,
  connectionBlocker,
  connectionOptions,
  effortNote,
  estimateText,
  formatTaskTargetValue,
  isNormalRun,
  needsCloudConfirm,
  parseTaskTargetValue,
  preparedFor,
  progressText,
  ROLE_LABEL,
  type RunOrigin,
  STRUCTURED_NOTE,
  supportsJsonRepair,
  type TaskRunner,
  taskBlocker,
  trimmedText,
} from "./model.ts";
import { StreamingPreview } from "./StreamingPreview.tsx";

interface Props {
  readonly runner: TaskRunner;
  /** 対象のシーン（文脈に今のシーンを入れるタスク）。 */
  readonly scene: string | null;
  readonly label: string;
  /** ほかの実行が走っているなど、押せない理由。 */
  readonly disabledReason?: string | null;
  /** 依頼の内容（方向性・対象など）が変わったら、事前確認したクラウド確認を捨てる（T4-39）。 */
  readonly requestKey?: string;
  /** この実行ボタンの発生元（通常実行と指摘・診断修正ドロワーの実行中表示を分離する。T6-06）。 */
  readonly origin?: RunOrigin;
}

function matchesRunOrigin(
  runningOrigin: RunOrigin | undefined,
  expected: RunOrigin | undefined,
): boolean {
  if (expected === undefined || expected.kind === "normal") {
    return (runningOrigin?.kind ?? "normal") === "normal";
  }
  if (runningOrigin === undefined || runningOrigin.kind !== expected.kind) {
    return false;
  }
  if (expected.kind === "finding_fix" && runningOrigin.kind === "finding_fix") {
    return runningOrigin.findingKey === expected.findingKey;
  }
  if (
    expected.kind === "diagnostic_fix" &&
    runningOrigin.kind === "diagnostic_fix"
  ) {
    return runningOrigin.diagnosticKey === expected.diagnosticKey;
  }
  return false;
}

export function QuickRun({
  runner,
  scene,
  label,
  disabledReason,
  requestKey,
  origin,
}: Props) {
  const { info, running } = runner;
  const [prepared, setPrepared] = useState<{
    readonly data: AiPrepared;
    readonly requestKey: string | undefined;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const prepareSeq = useRef(0);
  const currentDestination = info?.connection?.destination ?? null;
  const currentExecSig = info?.connection?.execution_signature ?? null;
  const currentMustConfirm = info !== null && needsCloudConfirm(info);
  // タスク・シーン・接続先・実行条件（思考量等）・確認設定・依頼内容が変わったら、見た内容・進行中の事前確認・古い誤りを捨てる（D093・T4-39・T6-07）。
  useEffect(() => {
    void info?.task.id;
    void scene;
    void currentDestination;
    void currentExecSig;
    void currentMustConfirm;
    void requestKey;
    prepareSeq.current += 1;
    setPrepared(null);
    setPreparing(false);
    setError(null);
  }, [
    info?.task.id,
    scene,
    currentDestination,
    currentExecSig,
    currentMustConfirm,
    requestKey,
  ]);
  if (info === null) {
    return (
      <p className="context-faint">
        このためのAIタスク（ai/*.yaml）がありません。
      </p>
    );
  }
  const blocked = blocker(info);
  const thisRunning =
    running !== null &&
    running.task === info.task.id &&
    (origin === undefined
      ? isNormalRun(running)
      : matchesRunOrigin(running.origin, origin));
  const cloud = info.connection?.cloud === true;
  const mustConfirm = currentMustConfirm;
  const canSwitch =
    runner.connections !== undefined &&
    runner.connections.length > 0 &&
    runner.onChooseConnection !== undefined;
  // 対象・接続先・実行条件・依頼内容が変わった後の見た内容は同期的に無効化する（1フレーム残り防止）。
  const shown =
    prepared !== null &&
    prepared.requestKey === requestKey &&
    preparedFor(
      prepared.data,
      info.task.id,
      scene,
      currentDestination,
      currentExecSig,
    )
      ? prepared.data
      : null;
  const start = () => {
    setError(null);
    if (!mustConfirm) {
      runner.onRun(info, scene, null);
      return;
    }
    const seq = ++prepareSeq.current;
    const reqKeyAtStart = requestKey;
    setPreparing(true);
    runner
      .onPrepare(info.task.id, scene)
      .then((p) => {
        if (seq !== prepareSeq.current) return;
        if (p.nothing_to_do === true) {
          setError(p.nothing_to_do_reason);
          return;
        }
        setPrepared({ data: p, requestKey: reqKeyAtStart });
      })
      .catch((e: unknown) => {
        if (seq === prepareSeq.current) setError(String(e));
      })
      .finally(() => {
        if (seq === prepareSeq.current) setPreparing(false);
      });
  };
  return (
    <div className="ai-quick">
      <div className="ai-run-actions">
        {thisRunning ? (
          <>
            <span className="ai-test-state" role="status">
              {info.task.name}を実行中 · {progressText(running)}
            </span>
            <button
              type="button"
              className="btn btn-sm"
              onClick={runner.onCancel}
            >
              取り消す
            </button>
          </>
        ) : (
          <button
            type="button"
            className="btn btn-sm ai-quick-button"
            disabled={
              blocked !== null ||
              running !== null ||
              preparing ||
              choosing ||
              shown !== null ||
              (disabledReason ?? null) !== null
            }
            title={blocked ?? disabledReason ?? undefined}
            onClick={start}
          >
            <AiMark locked={connectionBlocker(info) !== null} />
            {label}
          </button>
        )}
        {canSwitch ? (
          <select
            className="select ai-quick-select"
            aria-label={`${info.task.name}の接続先`}
            value={formatTaskTargetValue(info)}
            disabled={choosing || preparing || running !== null}
            title={
              info.connection === null
                ? "接続先未設定"
                : `使用中：${info.connection.name} · ${info.connection.model}（${cloud ? "クラウド" : "ローカル"}${info.effective_role ? `・役割：${ROLE_LABEL[info.effective_role]}` : ""}）`
            }
            onChange={(e) => {
              const target = parseTaskTargetValue(e.target.value);
              const choose = runner.onChooseConnection;
              if (choose === undefined) return;
              setChoosing(true);
              setPrepared(null);
              setError(null);
              choose(info.task.id, target.connection, target.role)
                .catch((err: unknown) => setError(String(err)))
                .finally(() => setChoosing(false));
            }}
          >
            {connectionOptions(
              info,
              runner.connections ?? [],
              runner.activeConnection ?? null,
              runner.roles ?? [],
            ).map((o) => (
              <option key={o.value} value={o.value}>
                {o.value === "" &&
                info.override === null &&
                (info.role_override ?? null) === null &&
                info.connection !== null
                  ? `${info.connection.name}（${cloud ? "クラウド" : "ローカル"}${info.source === "role" && info.effective_role ? `・${ROLE_LABEL[info.effective_role]}` : info.source === "fallback" ? "・自動" : info.source === "global" ? "・一括" : ""}）`
                  : o.label}
              </option>
            ))}
          </select>
        ) : (
          <span className="context-faint">
            {info.connection === null
              ? "接続先未設定"
              : `${info.connection.name}（${cloud ? "クラウド" : "ローカル"}）`}
          </span>
        )}
      </div>
      {thisRunning && (
        <StreamingPreview running={running} output={info.task.output} />
      )}
      {taskBlocker(info) !== null && (
        <p className="notice notice-warn">{taskBlocker(info)}</p>
      )}
      {error !== null && <p className="notice notice-warn">{error}</p>}
      {shown !== null && (
        <div className="ai-confirm">
          <p>
            クラウド（{shown.connection.name} · {shown.connection.model}
            ）へ次の内容を送ります：
            {shown.assembled.sections.map((s) => s.title).join("、")}
          </p>
          {supportsJsonRepair(info.task.output) && (
            <p className="context-faint ai-prepared-note">
              {AUTO_REPAIR_CONFIRM_NOTE}
            </p>
          )}
          <p className="context-faint">{estimateText(shown.assembled)}</p>
          {trimmedText(shown.assembled).map((t) => (
            <p key={t} className="context-faint ai-prepared-note">
              {t}
            </p>
          ))}
          {effortNote(shown.connection.effort) !== null && (
            <p className="context-faint ai-prepared-note">
              {effortNote(shown.connection.effort)}
            </p>
          )}
          {shown.connection.structured && (
            <p className="context-faint ai-prepared-note">{STRUCTURED_NOTE}</p>
          )}
          {shown.assembled.problem !== null && (
            <p className="notice notice-warn">{shown.assembled.problem}</p>
          )}
          <details>
            <summary>指示（system）と依頼（user）</summary>
            <pre className="ai-preview">{shown.assembled.system}</pre>
            <pre className="ai-preview">{shown.assembled.user}</pre>
          </details>
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-primary"
              disabled={
                shown.assembled.problem !== null ||
                running !== null ||
                blocked !== null ||
                (disabledReason ?? null) !== null
              }
              onClick={() => {
                setPrepared(null);
                runner.onRun(info, scene, shown.digest);
              }}
            >
              送る
            </button>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => setPrepared(null)}
            >
              やめる
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
