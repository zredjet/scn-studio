// 結果カードからの軽量 1 往復リファインバー（Phase 6 Wave 1、T6-05、D103）。
// 直前の生成案＋短い追加指示だけで作り直す（重いチャット履歴 DB は持たない・自動書き込みゼロ・IME 安全・クラウド確認対応）。

import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { isComposingKey } from "../bible/fields.ts";
import type {
  AiPrepared,
  FindingFixHint,
  RefineRequest,
} from "../core/types.ts";
import { AiMark } from "../shell/AiMark.tsx";
import {
  AUTO_REPAIR_CONFIRM_NOTE,
  blocker,
  connectionBlocker,
  effortNote,
  estimateText,
  needsCloudConfirm,
  preparedFor,
  type RunOrigin,
  STRUCTURED_NOTE,
  supportsJsonRepair,
  type TaskRunExtra,
  type TaskRunner,
  trimmedText,
} from "./model.ts";
import { sanitizeDestinationLabel } from "./production.ts";
import {
  estimateMaxRefinePreviousChars,
  type RefineTargetOption,
  refineConfirmKey,
} from "./refineFormat.ts";
import { StreamingPreview } from "./StreamingPreview.tsx";

const MAX_INSTRUCTION_CHARS = 1_000;

interface Props {
  readonly runner: TaskRunner;
  readonly scene: string | null;
  /** 親実行の不変ターゲットキー（選択スナップショット・PlotAt・keep_keys 等の識別）。 */
  readonly baseRequestKey: string;
  /** リファイン対象（「全体」や各候補）。 */
  readonly options: readonly RefineTargetOption[];
  /** スタブ下書きリファイン時の元スタブ本文（`output: draft` のみ）。 */
  readonly stubBaseSceneText?: string | null;
  /** 指摘・診断修正ドロワー内で引き継ぐ補足ヒント。 */
  readonly fixHint?: FindingFixHint | null;
  /** 実行の発生元（通常 or 指摘・診断修正）。 */
  readonly origin?: RunOrigin;
  /** ほかの実行が走っているなど、押せない理由。 */
  readonly disabledReason?: string | null;
  readonly placeholder?: string;
  /** このバー自身の下にもストリーミング途中表示を出すか（QuickRun と並ばない場所向け）。 */
  readonly showStreaming?: boolean;
  /** リファインが失敗・取り消しになったときに直前案を保持したまま示す通知（T6-05）。 */
  readonly refineError?: string | null;
  readonly onBeforeRun?: () => void;
}

export function RefineBar({
  runner,
  scene,
  baseRequestKey,
  options,
  stubBaseSceneText = null,
  fixHint = null,
  origin,
  disabledReason = null,
  placeholder = "一言足して作り直す（例：もう少し皮肉っぽく／3行短く）",
  showStreaming = false,
  refineError = null,
  onBeforeRun,
}: Props) {
  const { info, running } = runner;
  const [instruction, setInstruction] = useState("");
  const [optionId, setOptionId] = useState(options[0]?.id ?? "all");
  const [prepared, setPrepared] = useState<{
    readonly data: AiPrepared;
    readonly key: string;
  } | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const prepareSeq = useRef(0);
  const pendingClearRef = useRef(false);
  const prevPreviousRef = useRef<string | null>(null);

  const selected = options.find((o) => o.id === optionId) ?? options[0] ?? null;
  const currentDestination = info?.connection?.destination ?? null;
  const currentExecSig = info?.connection?.execution_signature ?? null;
  const mustConfirm = info !== null && needsCloudConfirm(info);
  const confirmKey = refineConfirmKey({
    baseRequestKey,
    instruction,
    targetLabel: selected?.targetLabel ?? null,
    destination: currentExecSig ?? currentDestination,
    previous: selected?.previous ?? "",
    stubBaseSceneText,
    fixHint,
  });

  // 追加指示・前回案・候補・スタブ基準本文・補足ヒント・接続先・対象が変わったら古いクラウド確認を即無効化する（1文字変化でも再確認）。
  useEffect(() => {
    void info?.task.id;
    void scene;
    void confirmKey;
    void mustConfirm;
    prepareSeq.current += 1;
    setPrepared(null);
    setPreparing(false);
    setError(null);
  }, [info?.task.id, scene, confirmKey, mustConfirm]);

  // リファイン実行が成功して前回案が新しく差し替わったときだけ入力欄をクリアし、失敗・キャンセル時は追加指示を保持する。
  const currentPrevious = selected?.previous ?? null;
  useEffect(() => {
    if (
      pendingClearRef.current &&
      prevPreviousRef.current !== null &&
      currentPrevious !== prevPreviousRef.current
    ) {
      pendingClearRef.current = false;
      setInstruction("");
    }
    prevPreviousRef.current = currentPrevious;
  }, [currentPrevious]);

  useEffect(() => {
    if (refineError !== null) {
      pendingClearRef.current = false;
    }
  }, [refineError]);

  if (info === null || selected === null) return null;

  const blocked = blocker(info);
  const trimmedInstruction = instruction.trim();
  const instructionTooLong =
    [...trimmedInstruction].length > MAX_INSTRUCTION_CHARS;
  const maxPrevious = estimateMaxRefinePreviousChars(
    info.connection?.context_tokens,
    info.connection?.output_tokens,
  );
  const previousLen = [...selected.previous].length;
  const previousTooLong = previousLen > maxPrevious;
  const thisRunning =
    running !== null &&
    running.task === info.task.id &&
    (origin === undefined ||
      (origin.kind === "normal"
        ? (running.origin?.kind ?? "normal") === "normal"
        : running.origin?.kind === origin.kind &&
          ((origin.kind === "finding_fix" &&
            running.origin.kind === "finding_fix" &&
            running.origin.findingKey === origin.findingKey) ||
            (origin.kind === "diagnostic_fix" &&
              running.origin.kind === "diagnostic_fix" &&
              running.origin.diagnosticKey === origin.diagnosticKey))));

  const shown =
    prepared !== null &&
    prepared.key === confirmKey &&
    preparedFor(
      prepared.data,
      info.task.id,
      scene,
      currentDestination,
      currentExecSig,
    )
      ? prepared.data
      : null;

  const buildExtra = (): TaskRunExtra => {
    const refine: RefineRequest = {
      previous: selected.previous,
      instruction: trimmedInstruction,
      target_label: selected.targetLabel,
      stub_base_scene_text: stubBaseSceneText,
    };
    return {
      refine,
      fixHint,
      writePolicy: "propose",
      origin,
    };
  };

  const canSubmit =
    trimmedInstruction !== "" &&
    !instructionTooLong &&
    !previousTooLong &&
    blocked === null &&
    running === null &&
    !preparing &&
    shown === null &&
    disabledReason === null;

  const start = () => {
    if (!canSubmit) return;
    setError(null);
    const extra = buildExtra();
    if (!mustConfirm) {
      pendingClearRef.current = true;
      onBeforeRun?.();
      runner.onRun(info, scene, null, extra);
      return;
    }
    const seq = ++prepareSeq.current;
    const keyAtStart = confirmKey;
    setPreparing(true);
    runner
      .onPrepare(info.task.id, scene, extra)
      .then((p) => {
        if (seq !== prepareSeq.current) return;
        if (p.nothing_to_do === true) {
          setError(p.nothing_to_do_reason);
          return;
        }
        setPrepared({ data: p, key: keyAtStart });
      })
      .catch((e: unknown) => {
        if (seq === prepareSeq.current) setError(String(e));
      })
      .finally(() => {
        if (seq === prepareSeq.current) setPreparing(false);
      });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter" || isComposingKey(event)) return;
    event.preventDefault();
    start();
  };

  return (
    <div className="ai-refine-bar">
      <div className="ai-refine-row">
        {options.length > 1 && (
          <select
            className="select ai-refine-target"
            aria-label="作り直す対象"
            value={selected.id}
            disabled={running !== null || preparing}
            onChange={(e) => setOptionId(e.target.value)}
          >
            {options.map((opt) => (
              <option key={opt.id} value={opt.id}>
                {opt.label}
              </option>
            ))}
          </select>
        )}
        <input
          type="text"
          className="input ai-refine-input"
          value={instruction}
          placeholder={placeholder}
          aria-label="追加の指示"
          disabled={running !== null || preparing || blocked !== null}
          onChange={(e) => {
            pendingClearRef.current = false;
            setInstruction(e.target.value);
          }}
          onKeyDown={onKeyDown}
        />
        {thisRunning ? (
          <button
            type="button"
            className="btn btn-sm"
            onClick={runner.onCancel}
          >
            取り消す
          </button>
        ) : (
          <button
            type="button"
            className="btn btn-sm"
            disabled={!canSubmit}
            title={blocked ?? disabledReason ?? undefined}
            onClick={start}
          >
            <AiMark locked={connectionBlocker(info) !== null} />
            作り直す
          </button>
        )}
      </div>
      {previousTooLong && (
        <p className="t-caption notice notice-warn ai-refine-note">
          {options.length > 1
            ? `直前の案が長すぎます（${previousLen.toLocaleString("ja-JP")}文字 / 上限目安 ${maxPrevious.toLocaleString("ja-JP")}文字）。上の選択肢から 1 案だけ選んで作り直してください。`
            : `直前の案が接続先の入力上限目安（${maxPrevious.toLocaleString("ja-JP")}文字）を超えているため、この接続先ではリファインできません。`}
        </p>
      )}
      {instructionTooLong && (
        <p className="t-caption notice notice-warn ai-refine-note">
          追加の指示が長すぎます（上限 {MAX_INSTRUCTION_CHARS}文字）。
        </p>
      )}
      {error !== null && <p className="notice notice-warn">{error}</p>}
      {error === null && refineError !== null && (
        <p className="notice notice-warn">{refineError}</p>
      )}
      {showStreaming && thisRunning && (
        <StreamingPreview running={running} output={info.task.output} />
      )}
      {shown !== null && (
        <div className="ai-confirm">
          <p>
            クラウド（{shown.connection.name} · {shown.connection.model}
            {sanitizeDestinationLabel(shown.connection.destination) !== ""
              ? ` · ${sanitizeDestinationLabel(shown.connection.destination)}`
              : ""}
            ）へリファイン依頼を送ります：
            {shown.assembled.sections.map((s) => s.title).join("、")}
          </p>
          {shown.production_meta != null && (
            <>
              {shown.production_meta.disclosure_categories.length > 0 && (
                <p className="t-caption t-2">
                  送信カテゴリ：
                  {shown.production_meta.disclosure_categories.join("・")}
                </p>
              )}
              {shown.production_meta.has_yaml_comments && (
                <p className="notice notice-warn">
                  対象の YAML ファイルに手書きの #
                  コメントがあります。採用して保存すると手書きコメント行は再整形で失われます。
                </p>
              )}
            </>
          )}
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
          {shown.assembled.notes.map((n) => (
            <p key={n} className="context-faint ai-prepared-note">
              {n}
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
                disabledReason !== null
              }
              onClick={() => {
                const extra = buildExtra();
                setPrepared(null);
                pendingClearRef.current = true;
                onBeforeRun?.();
                runner.onRun(info, scene, shown.digest, extra);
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
