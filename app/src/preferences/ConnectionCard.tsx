// 環境設定の AI 接続先 1 件分のカード：現在の解決結果・呼び方／上書き・キー管理・クラウド送信許可・接続テスト。

import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { isComposingKey } from "../bible/fields.ts";
import { aiCliCheck, aiModels, confirm } from "../core/api.ts";
import type {
  AiConnection,
  AiEffort,
  AiProvider,
  AiVia,
} from "../core/types.ts";
import { ConnectionOverrideFields } from "./ConnectionOverrideFields.tsx";
import {
  type CliCheckRecord,
  canStructureOutput,
  cliCheckTarget,
  currentCliCheck,
  currentModelList,
  type EffortChoice,
  effortChoice,
  effortLabel,
  inheritsProjectBudget,
  isCliVia,
  type ModelList,
  modelListKey,
  modelListOf,
  type OverrideDraft,
  type OverrideValues,
  overrideOutputProblem,
  overrideSave,
  type ProviderChoice,
  parseContextTokens,
  parseOutputTokens,
  placeLabel,
  providerChoice,
  readiness,
  replyText,
  type StructuredChoice,
  structuredChoice,
  type TestState,
  testTarget,
  usageText,
  viaLabel,
} from "./connection.ts";

export interface ConnectionCardProps {
  readonly connection: AiConnection;
  readonly test: TestState | undefined;
  readonly otherRunning: boolean;
  readonly onOverride: (
    name: string,
    provider: AiProvider | null,
    baseUrl: string | null,
    model: string | null,
    contextTokens: number | null,
    outputTokens: number | null,
    structuredOutput: boolean | null,
    effort: AiEffort | null,
  ) => Promise<void>;
  readonly onAllow: (endpoint: string, allowed: boolean) => Promise<void>;
  readonly onSaveKey: (endpoint: string, key: string) => Promise<void>;
  readonly onDeleteKey: (endpoint: string) => Promise<void>;
  readonly onVia: (
    name: string,
    via: AiVia,
    cli: string | null,
  ) => Promise<void>;
  readonly onTest: (name: string, confirmedDestination: string | null) => void;
  readonly onCancel: (name: string) => void;
}

export function ConnectionCard({
  connection: c,
  test,
  otherRunning,
  onOverride,
  onAllow,
  onSaveKey,
  onDeleteKey,
  onVia,
  onTest,
  onCancel,
}: ConnectionCardProps) {
  // 外部 CLI（Claude Code・Codex・AGY）の場所と、確認した様子（T4-26、D094）。
  const [cli, setCli] = useState(c.cli ?? "");
  const [cliCheckRecord, setCliCheckRecord] = useState<CliCheckRecord | null>(
    null,
  );
  const [viaBusy, setViaBusy] = useState(false);
  const cliCheckSeq = useRef(0);
  const viaCli = isCliVia(c.via);
  const cliCheck = currentCliCheck(c.via, cli, cliCheckRecord);
  useEffect(() => {
    void c.via;
    setCli(c.cli ?? "");
  }, [c.via, c.cli]);
  const changeVia = (via: AiVia) => {
    if (via === c.via || viaBusy) return;
    setViaBusy(true);
    cliCheckSeq.current += 1;
    setCliCheckRecord(null);
    modelRequest.current += 1;
    setModelList(null);
    setKey("");
    setConfirming(false);
    const nextCli = isCliVia(via) ? (c.cli_paths?.[via] ?? null) : null;
    onVia(c.name, via, nextCli)
      .then(() =>
        setMessage(
          isCliVia(via)
            ? `この端末では ${viaLabel(via)}（CLI）で呼びます`
            : "この端末では API キーで呼びます",
        ),
      )
      .catch((e: unknown) => setMessage(String(e)))
      .finally(() => setViaBusy(false));
  };
  const commitCli = () => {
    if (!isCliVia(c.via) || viaBusy) return;
    const value = cli.trim();
    if (value === (c.cli ?? "")) return;
    onVia(c.name, c.via, value === "" ? null : value)
      .then(() => setMessage("CLI の場所を保存しました"))
      .catch((e: unknown) => setMessage(String(e)));
  };
  const checkCli = () => {
    if (!isCliVia(c.via) || viaBusy) return;
    const seq = ++cliCheckSeq.current;
    const targetVia = c.via;
    const normalized = cli.trim();
    const targetKey = cliCheckTarget(targetVia, normalized);
    setCliCheckRecord({ target: targetKey, state: { kind: "checking" } });
    aiCliCheck(targetVia, normalized === "" ? null : normalized)
      .then((r) => {
        if (seq === cliCheckSeq.current)
          setCliCheckRecord({
            target: targetKey,
            state: { kind: "found", ...r },
          });
      })
      .catch((e: unknown) => {
        if (seq === cliCheckSeq.current)
          setCliCheckRecord({
            target: targetKey,
            state: { kind: "failed", message: String(e) },
          });
      });
  };
  const [provider, setProvider] = useState<ProviderChoice>(
    providerChoice(c.override_provider),
  );
  const [url, setUrl] = useState(c.override_base_url ?? "");
  const [model, setModel] = useState(c.override_model ?? "");
  const [tokens, setTokens] = useState(
    c.override_context_tokens === null ? "" : String(c.override_context_tokens),
  );
  const parsedTokens = parseContextTokens(tokens);
  const [output, setOutput] = useState(
    c.override_output_tokens === null ? "" : String(c.override_output_tokens),
  );
  const parsedOutput = parseOutputTokens(output);
  const [structured, setStructured] = useState<StructuredChoice>(
    structuredChoice(c.override_structured_output),
  );
  const [effort, setEffort] = useState<EffortChoice>(effortChoice(c.effort));
  // 呼び方（API / Claude Code / Codex / AGY）を切り替えたら、新しい呼び方専用の上書き値を欄へ反映する（D094）。
  const prevVia = useRef<AiVia>(c.via);
  useEffect(() => {
    if (prevVia.current === c.via) return;
    prevVia.current = c.via;
    setModel(c.override_model ?? "");
    setTokens(
      c.override_context_tokens === null
        ? ""
        : String(c.override_context_tokens),
    );
    setOutput(
      c.override_output_tokens === null ? "" : String(c.override_output_tokens),
    );
    setStructured(structuredChoice(c.override_structured_output));
    setEffort(effortChoice(c.effort));
    sent.current = null;
  }, [
    c.via,
    c.override_model,
    c.override_context_tokens,
    c.override_output_tokens,
    c.override_structured_output,
    c.effort,
  ]);
  const draft: OverrideDraft = {
    provider,
    url,
    model,
    tokens,
    output,
    structured,
    effort,
  };
  const outputProblem = overrideOutputProblem(c, draft);
  // 構造化出力は OpenAI 互換 API・Codex CLI・AGY CLI に対応（T4-2、D094）。
  const canStructure = canStructureOutput(c);
  const inheritsBudget = inheritsProjectBudget(c);
  const inheritsStructured = !viaCli && c.in_project;
  const [key, setKey] = useState("");
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const target = testTarget(c);
  // 接続先のエンドポイント・種類・呼び方が変わったら、入力中の未保存 API キーを別先へ誤保存しないよう消す（D093）。
  useEffect(() => {
    void c.endpoint;
    void c.provider;
    void c.via;
    setKey("");
  }, [c.endpoint, c.provider, c.via]);
  // 送信先やクラウド確認・許可が変わったら、古い確認パネルを閉じる（D093）。
  useEffect(() => {
    void target;
    void c.confirm_before_send;
    void c.cloud;
    void c.allowed;
    setConfirming(false);
  }, [target, c.confirm_before_send, c.cloud, c.allowed]);
  /** 最後に保存を依頼した上書きの値（接続先を取り直す前の比べ先）。 */
  const sent = useRef<OverrideValues | null>(null);
  // 接続先に入っているモデルの一覧（T4-23、N4）。URL が変わったら前の一覧は見せない。
  const [modelList, setModelList] = useState<ModelList | null>(null);
  const modelRequest = useRef(0);
  const models = currentModelList(c, modelList);
  const loadModels = () => {
    const request = ++modelRequest.current;
    const base = modelListKey(c);
    setModelList({ kind: "loading", base });
    aiModels(c.name)
      .then((reply) => {
        if (request === modelRequest.current) setModelList(modelListOf(reply));
      })
      .catch((e: unknown) => {
        if (request === modelRequest.current)
          setModelList({ kind: "failed", base, message: String(e) });
      });
  };

  const missing = readiness(c);
  const act = (work: () => Promise<void>, done: string) => {
    setBusy(true);
    work()
      .then(() => setMessage(done))
      .catch((e: unknown) => setMessage(String(e)))
      .finally(() => setBusy(false));
  };
  const overridden =
    (!viaCli &&
      (c.override_provider !== null || c.override_base_url !== null)) ||
    c.override_model !== null ||
    c.override_context_tokens !== null ||
    c.override_output_tokens !== null ||
    c.override_structured_output !== null ||
    c.effort !== null;
  // 欄を離れたとき（変換中でない Enter、選んだとき）に保存する（T4-12、Z1）。正しくない欄があれば保存せずに
  // そう通知する。ほかのボタン（接続を試す、上書きをやめる）を止めないよう、`busy` は立てない。
  const commit = (next: OverrideDraft = draft) => {
    const decision = overrideSave(c, next, sent.current);
    if (decision.kind === "invalid") {
      setMessage("正しくない欄があるので、上書きを保存していません");
      return;
    }
    if (decision.kind !== "save") return;
    const v = decision.values;
    sent.current = v;
    onOverride(
      c.name,
      v.provider,
      v.base_url,
      v.model,
      v.context_tokens,
      v.output_tokens,
      v.structured_output,
      v.effort,
    )
      .then(() => setMessage("上書きを保存しました"))
      .catch((e: unknown) => {
        sent.current = null;
        setMessage(String(e));
      });
  };
  const commitOnEnter = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter" || isComposingKey(event)) return;
    event.preventDefault();
    commit();
  };
  const startTest = (confirmedDestination: string | null = null) => {
    setConfirming(false);
    setMessage(null);
    onTest(c.name, confirmedDestination);
  };
  const clearOverride = () => {
    setBusy(true);
    onOverride(c.name, null, null, null, null, null, null, null)
      .then(() => {
        setProvider("default");
        setUrl("");
        setModel("");
        setTokens("");
        setOutput("");
        setStructured("project");
        setEffort("default");
        sent.current = null;
        setMessage("上書きをやめました");
      })
      .catch((e: unknown) => {
        sent.current = null;
        setMessage(String(e));
      })
      .finally(() => setBusy(false));
  };
  return (
    <article
      className={c.cloud ? "ai-connection cloud" : "ai-connection"}
      aria-label={`接続先 ${c.name}`}
    >
      <div className="ai-connection-head">
        <h3>{c.name}</h3>
        {c.endpoint !== null && (
          <span className="tag tag-ai">{placeLabel(c)}</span>
        )}
        {c.is_default && <span className="tag tag-accent">既定</span>}
        {!c.in_project && <span className="tag">組み込み</span>}
        <span className="ai-provider">
          {viaCli ? `${viaLabel(c.via)}（CLI）` : c.provider}
        </span>
      </div>
      <dl className="ai-fields">
        {viaCli ? (
          <>
            <dt>呼び方</dt>
            <dd>
              <code>{viaLabel(c.via)}（CLI）</code>
              <span className="ai-note">この端末の設定（API キー不要）</span>
            </dd>
          </>
        ) : (
          <>
            <dt>接続の種類</dt>
            <dd>
              <code>{c.provider}</code>
              {c.override_provider !== null && (
                <span className="ai-note">
                  この端末で上書き（
                  {c.in_project
                    ? `project.toml：${c.project_provider ?? "openai-compatible"}`
                    : "組み込み"}
                  ）
                </span>
              )}
            </dd>
            <dt>URL</dt>
            <dd>
              <code>{c.base_url ?? "（なし）"}</code>
              {c.override_base_url !== null && (
                <span className="ai-note">
                  この端末で上書き（
                  {c.in_project
                    ? `project.toml：${c.project_base_url ?? "なし"}`
                    : "組み込み"}
                  ）
                </span>
              )}
              {c.url_hint !== null && (
                <span className="ai-url-hint">注意：{c.url_hint}</span>
              )}
            </dd>
          </>
        )}
        <dt>モデル</dt>
        <dd>
          <code>
            {c.model ?? (viaCli ? "（CLI の既定モデル）" : "（なし）")}
          </code>
          {c.override_model !== null && (
            <span className="ai-note">
              {viaCli
                ? "この端末で上書き（CLI 既定を上書き）"
                : `この端末で上書き（${
                    c.in_project
                      ? `project.toml：${c.project_model ?? "なし"}`
                      : "組み込み"
                  }）`}
            </span>
          )}
        </dd>
        {canStructure && (
          <>
            <dt>構造化出力</dt>
            <dd>
              <code>{c.structured_output === true ? "使う" : "使わない"}</code>
              {c.override_structured_output !== null && (
                <span className="ai-note">
                  {inheritsStructured
                    ? `この端末で上書き（project.toml：${
                        c.project_structured_output === null
                          ? "なし"
                          : c.project_structured_output
                            ? "使う"
                            : "使わない"
                      }）`
                    : "この端末で上書き"}
                </span>
              )}
            </dd>
          </>
        )}
        <dt>思考量</dt>
        <dd>
          <code>{effortLabel(c.effort)}</code>
          {c.effort !== null && (
            <span className="ai-note">この端末で上書き</span>
          )}
        </dd>
        <dt>コンテキスト長</dt>
        <dd>
          <code>
            {c.context_tokens === null
              ? "（なし）"
              : `${c.context_tokens.toLocaleString("ja-JP")} トークン`}
          </code>
          {c.override_context_tokens !== null && (
            <span className="ai-note">
              {inheritsBudget && c.in_project
                ? `この端末で上書き（project.toml：${c.project_context_tokens?.toLocaleString("ja-JP") ?? "なし"}）`
                : "この端末で上書き"}
            </span>
          )}
        </dd>
        <dt>出力トークンの上限</dt>
        <dd>
          <code>
            {c.output_tokens === null
              ? "（なし）"
              : `${c.output_tokens.toLocaleString("ja-JP")} トークン`}
          </code>
          {c.override_output_tokens !== null ? (
            <span className="ai-note">
              {inheritsBudget && c.in_project
                ? `この端末で上書き（project.toml：${c.project_output_tokens?.toLocaleString("ja-JP") ?? "なし"}）`
                : "この端末で上書き"}
            </span>
          ) : (
            (!inheritsBudget || c.project_output_tokens === null) && (
              <span className="ai-note">
                既定（コンテキスト長の4分の1、多くて4,096）
              </span>
            )
          )}
        </dd>
      </dl>
      {missing !== null && <p className="notice notice-warn">{missing}</p>}
      <ConnectionOverrideFields
        connection={c}
        cli={cli}
        onCliChange={setCli}
        onCommitCli={commitCli}
        viaBusy={viaBusy}
        onChangeVia={changeVia}
        cliCheck={cliCheck}
        onCheckCli={checkCli}
        draft={draft}
        onProviderChange={(next) => {
          setProvider(next);
          setKey("");
          commit({ ...draft, provider: next });
        }}
        onUrlChange={setUrl}
        onModelChange={setModel}
        onPickModel={(next) => {
          setModel(next);
          commit({ ...draft, model: next });
        }}
        onTokensChange={setTokens}
        onOutputChange={setOutput}
        onStructuredChange={(next) => {
          setStructured(next);
          commit({ ...draft, structured: next });
        }}
        onEffortChange={(next) => {
          setEffort(next);
          commit({ ...draft, effort: next });
        }}
        onCommit={() => commit()}
        onCommitOnEnter={commitOnEnter}
        parsedTokens={parsedTokens}
        parsedOutput={parsedOutput}
        outputProblem={outputProblem}
        models={models}
        onLoadModels={loadModels}
        overridden={overridden}
        busy={busy}
        onClearOverride={clearOverride}
      />
      {c.endpoint !== null && !viaCli && (
        <fieldset className="ai-key">
          <legend>
            キー
            {c.needs_key
              ? ""
              : c.cloud
                ? "（クラウドの多くは要ります）"
                : "（任意。ローカルのサーバーでは多くは不要）"}
          </legend>
          <p className="ai-key-state">
            {c.has_key ? "キーチェーンに保存してあります" : "ありません"}
          </p>
          <label>
            <span>新しいキー</span>
            <input
              type="password"
              value={key}
              autoComplete="off"
              spellCheck={false}
              onChange={(e) => setKey(e.target.value)}
            />
          </label>
          <div className="ai-actions">
            <button
              type="button"
              className="btn btn-sm"
              disabled={busy || key.trim() === ""}
              onClick={() => {
                const endpoint = c.endpoint;
                if (endpoint === null) return;
                const value = key;
                setKey("");
                act(
                  () => onSaveKey(endpoint, value),
                  "キーをキーチェーンに保存しました",
                );
              }}
            >
              キーを保存
            </button>
            {c.has_key && (
              <button
                type="button"
                className="btn btn-sm btn-danger"
                disabled={busy}
                onClick={() => {
                  const endpoint = c.endpoint;
                  if (endpoint === null) return;
                  // 消したキーは戻せないので、聞いてから消す（T4-12、U4）。
                  void confirm(
                    `接続先 ${c.name} のキーを、この端末のキーチェーンから消しますか？`,
                    "キーを消す",
                  ).then((ok) => {
                    if (ok)
                      act(() => onDeleteKey(endpoint), "キーを消しました");
                  });
                }}
              >
                キーを消す
              </button>
            )}
          </div>
        </fieldset>
      )}
      {c.cloud && c.endpoint !== null && (
        <label className="ai-allow">
          <input
            type="checkbox"
            checked={c.allowed}
            disabled={busy}
            onChange={(e) => {
              const endpoint = c.endpoint;
              if (endpoint === null) return;
              const allowed = e.target.checked;
              act(
                () => onAllow(endpoint, allowed),
                allowed
                  ? "このエンドポイントへ送ることを許可しました"
                  : "許可をやめました",
              );
            }}
          />
          <span>
            この端末から、このエンドポイント（<code>{c.endpoint}</code>
            ）へ作品の内容を送ることを許可する（既定で有効）
          </span>
        </label>
      )}
      <div className="ai-test">
        {test?.kind === "running" ? (
          <>
            <span className="ai-test-state">試しています…</span>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onCancel(c.name)}
            >
              取り消す
            </button>
          </>
        ) : (
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy || missing !== null || otherRunning || confirming}
            onClick={() =>
              c.cloud && c.confirm_before_send
                ? setConfirming(true)
                : startTest()
            }
          >
            接続を試す
          </button>
        )}
        {test?.kind === "ok" && (
          <span className="ai-test-state ok">
            {replyText(test.result)} · {usageText(test.result)}
          </span>
        )}
        {test?.kind === "failed" && (
          <span className="ai-test-state failed">{test.message}</span>
        )}
        {test?.kind === "cancelled" && (
          <span className="ai-test-state">取り消しました</span>
        )}
      </div>
      {confirming &&
        c.cloud &&
        c.confirm_before_send &&
        missing === null &&
        c.test_preview !== null && (
          <section className="ai-confirm" aria-label="送信内容の確認">
            <p>
              クラウドへ次の内容を送ります（作品の内容は入りません。キーは表示しません）。
            </p>
            <pre className="ai-preview">{c.test_preview}</pre>
            <div className="ai-actions">
              <button
                type="button"
                className="btn btn-primary"
                disabled={busy || missing !== null || otherRunning}
                onClick={() => startTest(c.destination)}
              >
                送る
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setConfirming(false)}
              >
                やめる
              </button>
            </div>
          </section>
        )}
      {!confirming && c.test_preview !== null && (
        <details className="ai-preview-details">
          <summary>「接続を試す」で送る内容</summary>
          <pre className="ai-preview">{c.test_preview}</pre>
        </details>
      )}
      {message !== null && <p className="notice">{message}</p>}
    </article>
  );
}
