// 用途別の役割別モデルプロファイル設定（高速／執筆／精密。T6-07、D104）。
// 各役割に「使う接続先・任意モデル名・思考量（接続先のまま／オフ／低／中／高）・任意トークン上限」を割り当てる。

import { useEffect, useRef, useState } from "react";
import { EFFORT_OVERRIDE_LABEL, ROLE_LABEL } from "../ai/model.ts";
import { isComposingKey } from "../bible/fields.ts";
import { aiModels } from "../core/api.ts";
import type {
  AiConnection,
  AiEffortOverride,
  AiModelRole,
  AiRoleStatus,
} from "../core/types.ts";
import {
  canListModels,
  currentModelList,
  effortLabel,
  type ModelList,
  modelListBusy,
  modelListKey,
  modelListOf,
  modelListText,
  outputTokensProblem,
  parseContextTokens,
  parseOutputTokens,
  placeLabel,
  viaLabel,
} from "./connection.ts";

const ROLE_ORDER: readonly AiModelRole[] = ["fast", "writing", "precise"];

const ROLE_DESCRIPTION: Readonly<Record<AiModelRole, string>> = {
  fast: "要約・表記・言い換え・分類・問い返しなど、応答速度を優先したいタスク",
  writing: "下書き・続き候補・掛け合い・あらすじ・ネタ出しなど、執筆系のタスク",
  precise:
    "口調・設定矛盾・構造点検・影響スキャン・指摘修正など、精度重視のタスク",
};

const EFFORT_CHOICES: readonly AiEffortOverride[] = [
  "inherit",
  "off",
  "low",
  "medium",
  "high",
];

interface Props {
  readonly roles: readonly AiRoleStatus[];
  readonly connections: readonly AiConnection[];
  readonly activeConnection: string | null;
  readonly onSave: (
    role: AiModelRole,
    connection: string | null,
    model: string | null,
    effort: AiEffortOverride,
    contextTokens: number | null,
    outputTokens: number | null,
    confirmModel?: boolean | null,
  ) => Promise<void>;
}

export function RoleProfilesSection({
  roles,
  connections,
  activeConnection,
  onSave,
}: Props) {
  const byRole = new Map<AiModelRole, AiRoleStatus>(
    roles.map((r) => [r.role, r]),
  );
  const [modelLists, setModelLists] = useState<ReadonlyMap<string, ModelList>>(
    () => new Map(),
  );
  const modelSeqRef = useRef<Map<string, number>>(new Map());

  const loadModels = (conn: AiConnection) => {
    const key = modelListKey(conn);
    const seq = (modelSeqRef.current.get(conn.name) ?? 0) + 1;
    modelSeqRef.current.set(conn.name, seq);
    setModelLists((prev) =>
      new Map(prev).set(conn.name, { kind: "loading", base: key }),
    );
    aiModels(conn.name)
      .then((res) => {
        if (modelSeqRef.current.get(conn.name) !== seq) return;
        setModelLists((prev) => new Map(prev).set(conn.name, modelListOf(res)));
      })
      .catch((err: unknown) => {
        if (modelSeqRef.current.get(conn.name) !== seq) return;
        setModelLists((prev) =>
          new Map(prev).set(conn.name, {
            kind: "failed",
            base: key,
            message: String(err),
          }),
        );
      });
  };

  return (
    <section className="ai-roles-box" aria-label="役割別モデルプロファイル">
      <div className="ai-roles-head">
        <h2 className="h-label">役割別モデルプロファイル（この端末）</h2>
        <span className="t-small t-3">
          用途ごとに接続先・モデル・思考量を自動振り分けします（タスク個別上書きより下位）
        </span>
      </div>
      {activeConnection !== null && (
        <p className="notice">
          現在「すべてのタスクで使う接続先（{activeConnection}
          ）」が設定されているため、役割プロファイルより一括設定が優先されます。役割別の自動振り分けを使うには、上の一括設定を解除してください。
        </p>
      )}
      <div className="ai-roles-grid">
        {ROLE_ORDER.map((roleKey) => {
          const status = byRole.get(roleKey) ?? {
            role: roleKey,
            label: ROLE_LABEL[roleKey],
            connection: null,
            model: null,
            expected_via: null,
            expected_provider: null,
            effort: "inherit" as const,
            context_tokens: null,
            output_tokens: null,
            effective_model: null,
            effective_effort: null,
            effective_context_tokens: null,
            effective_output_tokens: null,
            cloud: null,
            allowed: true,
            via: null,
            destination: null,
            execution_signature: null,
            has_key: false,
            needs_key: false,
            problem: null,
            task_names: [],
            local_task_names: [],
          };
          return (
            <RoleCard
              key={roleKey}
              status={status}
              connections={connections}
              modelLists={modelLists}
              onLoadModels={loadModels}
              onSave={onSave}
            />
          );
        })}
      </div>
    </section>
  );
}

function RoleCard({
  status,
  connections,
  modelLists,
  onLoadModels,
  onSave,
}: {
  readonly status: AiRoleStatus;
  readonly connections: readonly AiConnection[];
  readonly modelLists: ReadonlyMap<string, ModelList>;
  readonly onLoadModels: (conn: AiConnection) => void;
  readonly onSave: Props["onSave"];
}) {
  const [connection, setConnection] = useState(status.connection ?? "");
  const [model, setModel] = useState(status.model ?? "");
  const [effort, setEffort] = useState<AiEffortOverride>(status.effort);
  const [contextStr, setContextStr] = useState(
    status.context_tokens === null ? "" : String(status.context_tokens),
  );
  const [outputStr, setOutputStr] = useState(
    status.output_tokens === null ? "" : String(status.output_tokens),
  );
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    setConnection(status.connection ?? "");
    setModel(status.model ?? "");
    setEffort(status.effort);
    setContextStr(
      status.context_tokens === null ? "" : String(status.context_tokens),
    );
    setOutputStr(
      status.output_tokens === null ? "" : String(status.output_tokens),
    );
  }, [
    status.connection,
    status.model,
    status.effort,
    status.context_tokens,
    status.output_tokens,
  ]);

  const selectedConn = connections.find((c) => c.name === connection) ?? null;
  const parsedContext = parseContextTokens(contextStr);
  const parsedOutput = parseOutputTokens(outputStr);
  const effectiveContext =
    parsedContext === "invalid"
      ? null
      : (parsedContext ?? selectedConn?.context_tokens ?? null);
  const effectiveOutput =
    parsedOutput === "invalid"
      ? null
      : (parsedOutput ?? selectedConn?.output_tokens ?? null);
  const budgetProblem =
    parsedContext === "invalid"
      ? "コンテキスト長は正の整数で入力してください"
      : parsedOutput === "invalid"
        ? "出力トークンの上限は正の整数で入力してください"
        : contextStr.trim() !== "" || outputStr.trim() !== ""
          ? outputTokensProblem(effectiveContext, effectiveOutput)
          : null;

  const dirty =
    connection !== (status.connection ?? "") ||
    model.trim() !== (status.model ?? "") ||
    effort !== status.effort ||
    contextStr.trim() !==
      (status.context_tokens === null ? "" : String(status.context_tokens)) ||
    outputStr.trim() !==
      (status.output_tokens === null ? "" : String(status.output_tokens));

  const saveCurrent = async (
    nextConn = connection,
    nextModel = model,
    nextEffort = effort,
    nextCtx = contextStr,
    nextOut = outputStr,
    confirmModel: boolean | null = true,
  ) => {
    const c = nextConn.trim() === "" ? null : nextConn.trim();
    if (c === null) {
      setBusy(true);
      setMessage(null);
      try {
        await onSave(status.role, null, null, "inherit", null, null, true);
        setMessage("役割の割り当てを解除しました");
      } catch (err: unknown) {
        setMessage(String(err));
      } finally {
        setBusy(false);
      }
      return;
    }
    const ctxVal = parseContextTokens(nextCtx);
    const outVal = parseOutputTokens(nextOut);
    if (ctxVal === "invalid" || outVal === "invalid") {
      setMessage("トークン上限は正の整数で入力してください");
      return;
    }
    const targetConn = connections.find((item) => item.name === c) ?? null;
    const effCtx = ctxVal ?? targetConn?.context_tokens ?? null;
    const effOut = outVal ?? targetConn?.output_tokens ?? null;
    const prob =
      nextCtx.trim() !== "" || nextOut.trim() !== ""
        ? outputTokensProblem(effCtx, effOut)
        : null;
    if (prob !== null) {
      setMessage(prob);
      return;
    }
    setBusy(true);
    setMessage(null);
    try {
      await onSave(
        status.role,
        c,
        nextModel.trim() === "" ? null : nextModel.trim(),
        nextEffort,
        ctxVal,
        outVal,
        confirmModel,
      );
      setMessage(`${ROLE_LABEL[status.role]}プロファイルを保存しました`);
    } catch (err: unknown) {
      setMessage(String(err));
    } finally {
      setBusy(false);
    }
  };

  const rawModelsState =
    selectedConn !== null ? (modelLists.get(selectedConn.name) ?? null) : null;
  const modelsState =
    selectedConn !== null
      ? currentModelList(selectedConn, rawModelsState)
      : null;
  const listId = `role-models-${status.role}`;

  return (
    <div className="ai-role-card">
      <div className="ai-role-head">
        <div className="ai-role-title-row">
          <strong className="ai-role-name">{ROLE_LABEL[status.role]}</strong>
          <code className="t-caption t-3">{status.role}</code>
          {status.connection !== null ? (
            <span className="tag tag-ai">
              {status.connection}
              {status.effective_model ? ` · ${status.effective_model}` : ""}
            </span>
          ) : (
            <span className="tag">未割当</span>
          )}
          {status.via !== null && (
            <span className="tag">{viaLabel(status.via)}</span>
          )}
          {status.effective_effort !== null && (
            <span className="tag">
              思考量：{effortLabel(status.effective_effort)}
            </span>
          )}
        </div>
        {status.connection !== null && (
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy}
            onClick={() => void saveCurrent("", "", "inherit", "", "")}
          >
            解除
          </button>
        )}
      </div>
      <p className="t-small t-3 ai-role-desc">
        {ROLE_DESCRIPTION[status.role]}
      </p>

      <div className="ai-role-fields">
        <label className="ai-role-field">
          <span className="t-small t-2">接続先</span>
          <select
            className="select"
            value={connection}
            disabled={busy}
            onChange={(e) => {
              const next = e.target.value;
              setConnection(next);
              if (next === "") {
                setModel("");
                setEffort("inherit");
                setContextStr("");
                setOutputStr("");
                void saveCurrent("", "", "inherit", "", "");
              } else {
                // 接続先を切り替えたら旧接続先向けのモデル名が残って誤送信しないようリセットして保存する。
                const nextModel = next === status.connection ? model : "";
                setModel(nextModel);
                void saveCurrent(
                  next,
                  nextModel,
                  effort,
                  contextStr,
                  outputStr,
                );
              }
            }}
          >
            <option value="">未割当（タスク定義どおり）</option>
            {connections.map((c) => (
              <option key={c.name} value={c.name}>
                {c.name}（{c.endpoint === null ? "設定に誤り" : placeLabel(c)}
                {c.model ? ` · ${c.model}` : ""}）
              </option>
            ))}
            {connection !== "" &&
              !connections.some((c) => c.name === connection) && (
                <option value={connection}>{connection}（作品に無い）</option>
              )}
          </select>
        </label>

        {connection !== "" && (
          <>
            <label className="ai-role-field">
              <span className="t-small t-2">
                モデル名の上書き（空欄なら接続先のモデルを使用）
              </span>
              <div className="ai-role-model-row">
                <input
                  type="text"
                  className="input"
                  list={modelsState?.kind === "done" ? listId : undefined}
                  placeholder={selectedConn?.model ?? "接続先の既定モデル"}
                  value={model}
                  disabled={busy}
                  onChange={(e) => setModel(e.target.value)}
                  onKeyDown={(e) => {
                    if (isComposingKey(e)) return;
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void saveCurrent();
                    }
                  }}
                />
                {selectedConn !== null && canListModels(selectedConn) && (
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={
                      busy || modelListBusy(selectedConn, rawModelsState)
                    }
                    onClick={() => onLoadModels(selectedConn)}
                  >
                    一覧を読む
                  </button>
                )}
              </div>
              {modelsState?.kind === "done" && (
                <datalist id={listId}>
                  {modelsState.names.map((name) => (
                    <option key={name} value={name} />
                  ))}
                </datalist>
              )}
              {modelsState !== null && (
                <span className="t-caption t-3">
                  {modelListText(modelsState)}
                </span>
              )}
            </label>

            <label className="ai-role-field">
              <span className="t-small t-2">思考量</span>
              <select
                className="select"
                value={effort}
                disabled={busy}
                onChange={(e) => {
                  const next = e.target.value as AiEffortOverride;
                  setEffort(next);
                  void saveCurrent(
                    connection,
                    model,
                    next,
                    contextStr,
                    outputStr,
                    false,
                  );
                }}
              >
                {EFFORT_CHOICES.map((opt) => (
                  <option key={opt} value={opt}>
                    {EFFORT_OVERRIDE_LABEL[opt]}
                  </option>
                ))}
              </select>
            </label>

            <details className="ai-role-advanced">
              <summary className="t-small t-3">
                トークン上限の個別指定（任意）
              </summary>
              <div className="ai-role-budget-grid">
                <label className="ai-role-field">
                  <span className="t-caption t-2">コンテキスト長</span>
                  <input
                    type="text"
                    className="input"
                    inputMode="numeric"
                    placeholder={
                      selectedConn?.context_tokens != null
                        ? String(selectedConn.context_tokens)
                        : "接続先の既定"
                    }
                    value={contextStr}
                    disabled={busy}
                    onChange={(e) => setContextStr(e.target.value)}
                  />
                </label>
                <label className="ai-role-field">
                  <span className="t-caption t-2">出力トークンの上限</span>
                  <input
                    type="text"
                    className="input"
                    inputMode="numeric"
                    placeholder={
                      selectedConn?.output_tokens != null
                        ? String(selectedConn.output_tokens)
                        : "接続先の既定"
                    }
                    value={outputStr}
                    disabled={busy}
                    onChange={(e) => setOutputStr(e.target.value)}
                  />
                </label>
              </div>
            </details>

            {dirty && (
              <div className="ai-actions">
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  disabled={busy || budgetProblem !== null}
                  onClick={() => void saveCurrent()}
                >
                  保存
                </button>
              </div>
            )}
          </>
        )}
      </div>

      {budgetProblem !== null && (
        <p className="notice notice-warn">{budgetProblem}</p>
      )}
      {status.problem !== null && (
        <p className="notice notice-warn">{status.problem}</p>
      )}
      {status.connection !== null &&
        status.cloud === true &&
        status.local_task_names.length > 0 && (
          <p className="notice notice-warn">
            この役割にクラウド接続先を割り当てているため、元の定義が local
            のタスク（{status.local_task_names.join("・")}
            ）もクラウドへ送信されます。
          </p>
        )}
      {status.task_names.length > 0 && (
        <p className="t-caption t-3 ai-role-tasks">
          既定対象：{status.task_names.join("・")}
        </p>
      )}
      {message !== null && <p className="notice">{message}</p>}
    </div>
  );
}
