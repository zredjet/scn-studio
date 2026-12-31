// 環境設定の接続カード内の「使い方（API / 外部 CLI）」と「この端末での設定・上書き」入力欄。

import type { KeyboardEvent } from "react";
import { isComposingKey } from "../bible/fields.ts";
import type { AiConnection, AiVia } from "../core/types.ts";
import {
  type CliCheck,
  canListModels,
  canStructureOutput,
  cliCheckText,
  type EffortChoice,
  inheritsProjectBudget,
  isCliVia,
  type ModelList,
  modelListBusy,
  modelListText,
  type OverrideDraft,
  type ProviderChoice,
  type StructuredChoice,
  viaCliName,
  viaLabel,
} from "./connection.ts";

interface Props {
  readonly connection: AiConnection;
  readonly cli: string;
  readonly onCliChange: (value: string) => void;
  readonly onCommitCli: () => void;
  readonly viaBusy: boolean;
  readonly onChangeVia: (via: AiVia) => void;
  readonly cliCheck: CliCheck | null;
  readonly onCheckCli: () => void;
  readonly draft: OverrideDraft;
  readonly onProviderChange: (next: ProviderChoice) => void;
  readonly onUrlChange: (value: string) => void;
  readonly onModelChange: (value: string) => void;
  readonly onPickModel: (value: string) => void;
  readonly onTokensChange: (value: string) => void;
  readonly onOutputChange: (value: string) => void;
  readonly onStructuredChange: (next: StructuredChoice) => void;
  readonly onEffortChange: (next: EffortChoice) => void;
  readonly onCommit: () => void;
  readonly onCommitOnEnter: (event: KeyboardEvent<HTMLInputElement>) => void;
  readonly parsedTokens: number | null | "invalid";
  readonly parsedOutput: number | null | "invalid";
  readonly outputProblem: string | null;
  readonly models: ModelList | null;
  readonly onLoadModels: () => void;
  readonly overridden: boolean;
  readonly busy: boolean;
  readonly onClearOverride: () => void;
}

export function ConnectionOverrideFields({
  connection: c,
  cli,
  onCliChange,
  onCommitCli,
  viaBusy,
  onChangeVia,
  cliCheck,
  onCheckCli,
  draft,
  onProviderChange,
  onUrlChange,
  onModelChange,
  onPickModel,
  onTokensChange,
  onOutputChange,
  onStructuredChange,
  onEffortChange,
  onCommit,
  onCommitOnEnter,
  parsedTokens,
  parsedOutput,
  outputProblem,
  models,
  onLoadModels,
  overridden,
  busy,
  onClearOverride,
}: Props) {
  const viaCli = isCliVia(c.via);
  const canStructure = canStructureOutput(c);
  const inheritsBudget = inheritsProjectBudget(c);
  const inheritsStructured = !viaCli && c.in_project;

  return (
    <>
      {c.cli_supported && (
        <fieldset className="ai-override ai-via">
          <legend>使い方（この端末）</legend>
          <div className="seg">
            {(["api", "claude-code", "codex", "agy"] as const).map((option) => (
              <button
                key={option}
                type="button"
                aria-pressed={c.via === option}
                disabled={viaBusy}
                onClick={() => onChangeVia(option)}
              >
                {viaLabel(option)}
              </button>
            ))}
          </div>
          {viaCli && (
            <>
              <label>
                <span>CLI の場所</span>
                <input
                  type="text"
                  className="mono"
                  value={cli}
                  disabled={viaBusy}
                  placeholder={`自動で探す（${viaCliName(c.via) ?? ""}）`}
                  spellCheck={false}
                  onChange={(e) => onCliChange(e.target.value)}
                  onBlur={onCommitCli}
                  onKeyDown={(event) => {
                    if (event.key !== "Enter" || isComposingKey(event)) return;
                    event.preventDefault();
                    onCommitCli();
                  }}
                />
              </label>
              <div className="ai-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={viaBusy || cliCheck?.kind === "checking"}
                  onClick={onCheckCli}
                >
                  CLI を確認する
                </button>
              </div>
              {cliCheck !== null && (
                <span
                  className={
                    cliCheck.kind === "failed"
                      ? "ai-field-problem"
                      : "ai-field-note"
                  }
                >
                  {cliCheckText(cliCheck, c.via)}
                </span>
              )}
            </>
          )}
          <span className="ai-field-note">{viaNote(c.via)}</span>
        </fieldset>
      )}
      <fieldset className="ai-override">
        <legend>この端末での設定・上書き</legend>
        {!viaCli && (
          <>
            <label>
              <span>接続の種類</span>
              <select
                value={draft.provider}
                onChange={(e) =>
                  onProviderChange(e.target.value as ProviderChoice)
                }
              >
                <option value="default">
                  {c.in_project ? "project.toml のまま" : "組み込みのまま"}
                </option>
                <option value="openai-compatible">
                  openai-compatible（Ollama・LM Studio・互換API）
                </option>
                <option value="anthropic">anthropic（Claude）</option>
              </select>
            </label>
            <label>
              <span>URL</span>
              <input
                type="text"
                value={draft.url}
                placeholder={c.project_base_url ?? c.base_url ?? ""}
                spellCheck={false}
                onChange={(e) => onUrlChange(e.target.value)}
                onBlur={onCommit}
                onKeyDown={onCommitOnEnter}
              />
            </label>
          </>
        )}
        <label>
          <span>モデル</span>
          <input
            type="text"
            value={draft.model}
            placeholder={
              viaCli ? "省略可（CLI の既定モデル）" : (c.project_model ?? "")
            }
            spellCheck={false}
            onChange={(e) => onModelChange(e.target.value)}
            onBlur={onCommit}
            onKeyDown={onCommitOnEnter}
          />
        </label>
        {canListModels(c) && (
          <button
            type="button"
            className="btn btn-sm"
            disabled={modelListBusy(c, models)}
            onClick={onLoadModels}
          >
            {models === null ? "一覧を読む" : "一覧を読み直す"}
          </button>
        )}
        {models?.kind === "done" && models.names.length > 0 && (
          <label>
            <span>入っているモデル</span>
            <select
              value={models.names.includes(draft.model) ? draft.model : ""}
              onChange={(e) => {
                const next = e.target.value;
                if (next === "") return;
                onPickModel(next);
              }}
            >
              <option value="">一覧から選ぶ</option>
              {models.names.map((name) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
            </select>
          </label>
        )}
        {models !== null && (
          <span
            className={
              models.kind === "failed" ? "ai-field-problem" : "ai-field-note"
            }
            role={models.kind === "failed" ? "alert" : undefined}
          >
            {modelListText(models)}
          </span>
        )}
        <label>
          <span>コンテキスト長（トークン）</span>
          <input
            type="text"
            inputMode="numeric"
            value={draft.tokens}
            placeholder={
              inheritsBudget && c.project_context_tokens !== null
                ? String(c.project_context_tokens)
                : "既定"
            }
            spellCheck={false}
            aria-invalid={parsedTokens === "invalid"}
            onChange={(e) => onTokensChange(e.target.value)}
            onBlur={onCommit}
            onKeyDown={onCommitOnEnter}
          />
        </label>
        <label>
          <span>
            {viaCli
              ? "出力トークンの上限（トークン。CLI では文脈の配分のみに使用し max_tokens は渡しません）"
              : "出力トークンの上限（トークン。推論モデルは思考のトークンも含む）"}
          </span>
          <input
            type="text"
            inputMode="numeric"
            value={draft.output}
            placeholder={
              inheritsBudget && c.project_output_tokens !== null
                ? String(c.project_output_tokens)
                : "既定"
            }
            spellCheck={false}
            aria-invalid={parsedOutput === "invalid" || outputProblem !== null}
            onChange={(e) => onOutputChange(e.target.value)}
            onBlur={onCommit}
            onKeyDown={onCommitOnEnter}
          />
        </label>
        {canStructure && (
          <label>
            <span>構造化出力（JSON の形を指定）</span>
            <select
              value={draft.structured}
              onChange={(e) =>
                onStructuredChange(e.target.value as StructuredChoice)
              }
            >
              <option value="project">
                {inheritsStructured
                  ? "project.toml のまま"
                  : "既定のまま（使わない）"}
              </option>
              <option value="on">使う</option>
              <option value="off">使わない</option>
            </select>
          </label>
        )}
        <label>
          <span>思考量（推論モデルだけ。高いほど時間と費用がかかる）</span>
          <select
            value={draft.effort}
            onChange={(e) => onEffortChange(e.target.value as EffortChoice)}
          >
            <option value="default">既定（送らない）</option>
            <option value="low">低</option>
            <option value="medium">中</option>
            <option value="high">高</option>
          </select>
        </label>
        {parsedTokens === "invalid" && (
          <span className="ai-field-problem">
            コンテキスト長は正の整数で書きます（LM Studio
            などで読み込んだときの長さ）
          </span>
        )}
        {parsedOutput === "invalid" && (
          <span className="ai-field-problem">
            出力トークンの上限は正の整数で書きます（推論モデルでは 16384 など）
          </span>
        )}
        {outputProblem !== null && (
          <span className="ai-field-problem">{outputProblem}</span>
        )}
        <span className="ai-field-note">欄を離れると保存します</span>
        {overridden && (
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-sm"
              disabled={busy}
              onClick={onClearOverride}
            >
              上書きをやめる
            </button>
          </div>
        )}
      </fieldset>
    </>
  );
}

export function viaNote(via: AiVia): string {
  switch (via) {
    case "api":
      return "キーを OS のキーチェーンに保存して、API で呼びます。";
    case "claude-code":
      return "ログイン済みの Claude Code CLI（claude -p）で呼びます（API キー不要）。ツール・MCP・個人設定・会話履歴は遮断し、空の一時フォルダで実行します。max_tokens・温度・構造化出力は渡せません。利用規約・モデル選択・利用枠の管理は使う側の責任です。";
    case "codex":
      return "ログイン済みの Codex CLI（codex exec）で呼びます（API キー不要）。ツール・MCP・Web検索・個人設定・会話履歴は遮断し、空の一時フォルダ（read-only）で実行します。指示は標準入力へまとめて渡します。max_tokens・温度は渡せません（構造化出力は対応タスクのみ --output-schema を使用）。利用規約・モデル選択・利用枠の管理は使う側の責任です。";
    case "agy":
      return "ログイン済みの Antigravity CLI（agy）で呼びます（API キー不要）。空の一時フォルダ・--sandbox・--disable-slash-commands・承認必須モードで実行しますが、agy の仕様上ツール一覧・MCP・個人設定・会話履歴を完全に遮断するフラグはありません（履歴が agy conversations に残る場合があります）。指示は標準入力へまとめて渡します。max_tokens・温度は渡せません。利用規約・モデル選択・利用枠の管理は使う側の責任です。";
  }
}
