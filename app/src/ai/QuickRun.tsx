// ほかの画面（フロー図、企画の画面）から1つのAIタスクを実行するボタン（T3-10、D071）。実行はAI実行の画面と
// 同じく App が持つ（`TaskRunner`）。クラウドの接続先では、送る中身（節と見積もり）を見せて「送る」で送る
// （コアは確かめた中身の要約値と同じときだけ送る）。

import { useEffect, useRef, useState } from "react";
import type { AiPrepared } from "../core/types.ts";
import { AiMark } from "../shell/AiMark.tsx";
import {
  blocker,
  connectionBlocker,
  connectionOptions,
  effortNote,
  estimateText,
  needsCloudConfirm,
  preparedFor,
  progressText,
  STRUCTURED_NOTE,
  type TaskRunner,
  taskBlocker,
  trimmedText,
} from "./model.ts";

interface Props {
  readonly runner: TaskRunner;
  /** 対象のシーン（文脈に今のシーンを入れるタスク）。 */
  readonly scene: string | null;
  readonly label: string;
  /** ほかの実行が走っているなど、押せないわけ。 */
  readonly disabledReason?: string | null;
}

export function QuickRun({ runner, scene, label, disabledReason }: Props) {
  const { info, running } = runner;
  const [prepared, setPrepared] = useState<AiPrepared | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const prepareSeq = useRef(0);
  const currentDestination = info?.connection?.destination ?? null;
  const currentMustConfirm = info !== null && needsCloudConfirm(info);
  // タスク・シーン・接続先・確認設定が変わったら、見た中身と進行中の下見を捨てる（D093）。
  useEffect(() => {
    void info?.task.id;
    void scene;
    void currentDestination;
    void currentMustConfirm;
    prepareSeq.current += 1;
    setPrepared(null);
    setPreparing(false);
  }, [info?.task.id, scene, currentDestination, currentMustConfirm]);
  if (info === null) {
    return (
      <p className="context-faint">
        このためのAIタスク（ai/*.yaml）がありません。
      </p>
    );
  }
  const blocked = blocker(info);
  const thisRunning = running !== null && running.task === info.task.id;
  const cloud = info.connection?.cloud === true;
  const mustConfirm = currentMustConfirm;
  const canSwitch =
    runner.connections !== undefined &&
    runner.connections.length > 0 &&
    runner.onChooseConnection !== undefined;
  // 対象や接続先が変わった後の見た中身は使わない。
  const shown = preparedFor(prepared, info.task.id, scene, currentDestination)
    ? prepared
    : null;
  const start = () => {
    setError(null);
    if (!mustConfirm) {
      runner.onRun(info, scene, null);
      return;
    }
    const seq = ++prepareSeq.current;
    setPreparing(true);
    runner
      .onPrepare(info.task.id, scene)
      .then((p) => {
        if (seq === prepareSeq.current) setPrepared(p);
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
            value={info.override ?? ""}
            disabled={choosing || preparing || running !== null}
            title={
              info.connection === null
                ? "接続先未設定"
                : `使用中：${info.connection.name} · ${info.connection.model}（${cloud ? "クラウド" : "ローカル"}）`
            }
            onChange={(e) => {
              const value = e.target.value;
              const choose = runner.onChooseConnection;
              if (choose === undefined) return;
              setChoosing(true);
              setPrepared(null);
              setError(null);
              choose(info.task.id, value === "" ? null : value)
                .catch((err: unknown) => setError(String(err)))
                .finally(() => setChoosing(false));
            }}
          >
            {connectionOptions(
              info,
              runner.connections ?? [],
              runner.activeConnection ?? null,
            ).map((o) => (
              <option key={o.value} value={o.value}>
                {o.value === "" &&
                info.override === null &&
                info.connection !== null
                  ? `${info.connection.name}（${cloud ? "クラウド" : "ローカル"}${info.source === "fallback" ? "・自動" : info.source === "global" ? "・一括" : ""}）`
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
      {taskBlocker(info) !== null && (
        <p className="notice notice-warn">{taskBlocker(info)}</p>
      )}
      {error !== null && <p className="notice notice-warn">{error}</p>}
      {shown !== null && (
        <div className="ai-confirm">
          <p>
            クラウド（{shown.connection.name} · {shown.connection.model}
            ）へ次の中身を送ります：
            {shown.assembled.sections.map((s) => s.title).join("、")}
          </p>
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
              disabled={shown.assembled.problem !== null || running !== null}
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
