// 環境設定（左端のバーの「環境設定」。T3-5、D066）：頁を左の一覧で選ぶ（見本 11。T4-25）。AIの接続先は作品
// フォルダの project.toml の [ai.<名前>] に書き、URL・モデル・文脈の長さ（T4-1）・返す分の上限（T4-10）の上書き・
// クラウドへの送信の許可・キーは、この端末だけの設定にする。キーは入力をコアへ渡すだけで、画面には戻ってこない。
// ほかの頁（文字と表示、キーの割り当て、作品の情報、メッセージウィンドウ、エディタ）は `SettingsPages.tsx`。

import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { globalConnectionOptions } from "../ai/model.ts";
import { isComposingKey } from "../bible/fields.ts";
import {
  aiCliCheck,
  aiModels,
  confirm,
  projectSettings,
  setProjectSettings,
} from "../core/api.ts";
import type {
  AiConnection,
  AiConnectionChoice,
  AiConnections,
  AiEffort,
  AiProvider,
  AiVia,
  ProjectSettings,
  ProjectSettingsWritten,
  SceneSummary,
  SettingEdit,
} from "../core/types.ts";
import {
  type CliCheckRecord,
  canListModels,
  canStructureOutput,
  cliCheckTarget,
  cliCheckText,
  currentCliCheck,
  currentModelList,
  currentTest,
  type EffortChoice,
  effortChoice,
  effortLabel,
  inheritsProjectBudget,
  isCliVia,
  type ModelList,
  modelListBusy,
  modelListKey,
  modelListOf,
  modelListText,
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
  type TestRecord,
  type TestState,
  testTarget,
  usageText,
  viaCliName,
  viaLabel,
} from "./connection.ts";
import {
  DisplayPage,
  KeysPage,
  ProjectPage,
  type ViewPrefsValue,
} from "./SettingsPages.tsx";

interface Props {
  readonly data: AiConnections | null;
  readonly error: string | null;
  readonly tests: ReadonlyMap<string, TestRecord>;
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
  /** すべてのタスクで一括に使う接続先を変える（null ならタスク定義どおり。D093）。 */
  readonly onActiveConnection: (connection: string | null) => Promise<void>;
  /** タスク個別の接続先の上書きをすべて解除する（D093）。 */
  readonly onClearTaskConnections: () => Promise<void>;
  /** クラウドへ送る前に毎回送る中身を確認するかを変える（D093）。 */
  readonly onCloudConfirm: (confirm: boolean) => Promise<void>;
  readonly onAllow: (endpoint: string, allowed: boolean) => Promise<void>;
  readonly onSaveKey: (endpoint: string, key: string) => Promise<void>;
  readonly onDeleteKey: (endpoint: string) => Promise<void>;
  /** この端末での呼び方と CLI の場所（Messages API の接続先だけ。T4-26）。 */
  readonly onVia: (
    name: string,
    via: AiVia,
    cli: string | null,
  ) => Promise<void>;
  readonly onTest: (name: string, confirmedDestination: string | null) => void;
  readonly onCancel: (name: string) => void;
  /** 表示の好み（文字と表示の頁。T4-25）。 */
  readonly view: ViewPrefsValue;
  readonly onView: (next: Partial<ViewPrefsValue>) => void;
  /** シーン（開始シーンの選択肢）。 */
  readonly scenes: readonly SceneSummary[];
  /** 設定ファイルが外で変わった回数（project.toml を読み直す）。 */
  readonly settingsVersion: number;
  /** project.toml を書いた後（作品名・括弧・エディタの設定・解析の結果を入れる）。 */
  readonly onProjectWritten: (result: ProjectSettingsWritten) => void;
}

/** 頁（見本 11 の一覧のうち、今ある設定の頁）。 */
type Page = "display" | "ai" | "keys" | "project" | "window" | "editor";

const APP_PAGES: readonly (readonly [Page, string])[] = [
  ["display", "文字と表示"],
  ["ai", "AIの接続"],
  ["keys", "キーの割り当て"],
];
const PROJECT_PAGES: readonly (readonly [Page, string])[] = [
  ["project", "作品の情報"],
  ["window", "メッセージウィンドウ"],
  ["editor", "エディタ"],
];
const PAGE_NOTES: Readonly<Record<Page, string>> = {
  display: "すぐに使われます",
  ai: "変えるとすぐに使われます",
  keys: "見るだけ",
  project: "project.toml",
  window: "project.toml",
  editor: "project.toml",
};

export function PreferencesScreen({
  data,
  error,
  tests,
  onOverride,
  onActiveConnection,
  onClearTaskConnections,
  onCloudConfirm,
  onAllow,
  onSaveKey,
  onDeleteKey,
  onVia,
  onTest,
  onCancel,
  view,
  onView,
  scenes,
  settingsVersion,
  onProjectWritten,
}: Props) {
  const [page, setPage] = useState<Page>("ai");
  // project.toml の値（開いたとき・外で変わったときに読み直し、書いたら書いた後の値にする。T4-25）。
  const [project, setProject] = useState<ProjectSettings | null>(null);
  const [projectError, setProjectError] = useState<string | null>(null);
  useEffect(() => {
    void settingsVersion;
    let live = true;
    projectSettings()
      .then((s) => {
        if (!live) return;
        setProject(s);
        setProjectError(null);
      })
      .catch((e: unknown) => {
        if (live) setProjectError(String(e));
      });
    return () => {
      live = false;
    };
  }, [settingsVersion]);
  const editProject = async (
    edits: readonly SettingEdit[],
  ): Promise<string | null> => {
    const result = await setProjectSettings(edits);
    setProject(result.settings);
    onProjectWritten(result);
    return result.edit.kind === "unsupported" ? result.edit.message : null;
  };
  const [globalBusy, setGlobalBusy] = useState(false);
  const [globalMessage, setGlobalMessage] = useState<string | null>(null);
  const connectionChoices: AiConnectionChoice[] = (data?.connections ?? []).map(
    (c) => {
      const m = (c.model ?? "").trim();
      const placeholder = m.startsWith("[") && m.endsWith("]") && m.length >= 2;
      return {
        name: c.name,
        cloud: c.endpoint === null ? null : c.cloud,
        ready: readiness(c) === null && !placeholder,
      };
    },
  );
  // 見せている（今の設定の）回だけを数える。前の設定の回が残っていても、ほかを押せなくしない。
  const running = (data?.connections ?? []).some(
    (c) => currentTest(c, tests)?.kind === "running",
  );
  const title =
    [...APP_PAGES, ...PROJECT_PAGES].find(([p]) => p === page)?.[1] ?? "";
  const pageButton = ([p, label]: readonly [Page, string]) => (
    <button
      key={p}
      type="button"
      className={p === page ? "lrow is-selected" : "lrow"}
      aria-current={p === page ? "page" : undefined}
      onClick={() => setPage(p)}
    >
      <span className="name">{label}</span>
    </button>
  );
  return (
    <div className="preferences-body">
      <nav className="preferences-list list-column" aria-label="設定の頁">
        <div className="panel-head">
          <h2 className="h-label">このアプリ（すべての作品）</h2>
        </div>
        {APP_PAGES.map(pageButton)}
        <div className="panel-head prefs-group">
          <h2 className="h-label">この作品（project.toml）</h2>
        </div>
        {PROJECT_PAGES.map(pageButton)}
      </nav>
      <main className="preferences-main" aria-label={title}>
        <header className="work-head">
          <h1 className="h1">{title}</h1>
          <span className="t-small t-3">{PAGE_NOTES[page]}</span>
        </header>
        {page === "display" && (
          <section className="preferences-scroll" aria-label={title}>
            <DisplayPage view={view} onView={onView} />
          </section>
        )}
        {page === "keys" && (
          <section className="preferences-scroll" aria-label={title}>
            <KeysPage />
          </section>
        )}
        {(page === "project" || page === "window" || page === "editor") && (
          <section className="preferences-scroll" aria-label={title}>
            <ProjectPage
              key={page}
              kind={page}
              settings={project}
              error={projectError}
              scenes={scenes}
              onEdit={editProject}
            />
          </section>
        )}
        <section
          className="preferences-scroll"
          aria-label="AIの接続先"
          hidden={page !== "ai"}
        >
          <div>
            <p className="export-note prefs-lead">
              組み込みの <code>local</code>（ローカル）と <code>cloud</code>
              （クラウド）は、project.toml
              を書き換えずにこの画面だけで設定して使えます（チームで共有したい場合だけ
              project.toml に <code>[ai.&lt;名前&gt;]</code> を書きます）。API
              キーのほか、ログイン済みの外部 CLI（Claude Code・Codex・AGY）も
              API キーなしでそのまま選べます。キーは OS
              のキーチェーンに置き、作品フォルダには書きません。クラウド送信やログイン済み
              CLI
              の利用（利用規約・モデル選択・利用枠の管理を含む）は既定で有効（使う側の責任）で、必要なら下で接続先ごとに無効化や送信前確認を有効にできます。
            </p>
          </div>
          {error !== null && <p className="notice notice-warn">{error}</p>}
          {data?.settings_problem && (
            <p className="notice notice-warn">
              {data.settings_problem}
              。直すか消すまで、AIの実行と端末設定の保存はできません。
            </p>
          )}
          {data?.key_problem && (
            <p className="notice notice-warn">{data.key_problem}</p>
          )}
          {data !== null && (
            <section className="ai-global-box" aria-label="AIの共通設定">
              <h2 className="h-label">
                すべてのタスクとクラウドの扱い（この端末）
              </h2>
              <label className="ai-global-row">
                <span>すべてのタスクで使う接続先</span>
                <select
                  className="select"
                  value={data.active_connection ?? ""}
                  disabled={globalBusy}
                  onChange={(e) => {
                    const value = e.target.value;
                    setGlobalBusy(true);
                    setGlobalMessage(null);
                    onActiveConnection(value === "" ? null : value)
                      .then(() =>
                        setGlobalMessage(
                          value === ""
                            ? "タスク定義どおり（未設定は自動切替）にしました"
                            : `すべてのタスクの既定を ${value} にしました`,
                        ),
                      )
                      .catch((err: unknown) => setGlobalMessage(String(err)))
                      .finally(() => setGlobalBusy(false));
                  }}
                >
                  {globalConnectionOptions(
                    connectionChoices,
                    data.active_connection,
                  ).map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              </label>
              {data.task_override_count > 0 && (
                <div className="ai-global-overrides">
                  <span className="t-small t-2">
                    タスク個別の接続先上書きが {data.task_override_count}
                    件あります（一括設定より優先されます）。
                  </span>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={globalBusy}
                    onClick={() => {
                      setGlobalBusy(true);
                      setGlobalMessage(null);
                      onClearTaskConnections()
                        .then(() =>
                          setGlobalMessage(
                            "タスク個別の接続先上書きを解除しました",
                          ),
                        )
                        .catch((err: unknown) => setGlobalMessage(String(err)))
                        .finally(() => setGlobalBusy(false));
                    }}
                  >
                    個別上書きをすべて解除
                  </button>
                </div>
              )}
              <label className="ai-allow">
                <input
                  type="checkbox"
                  checked={data.cloud_confirm}
                  disabled={globalBusy}
                  onChange={(e) => {
                    const next = e.target.checked;
                    setGlobalBusy(true);
                    setGlobalMessage(null);
                    onCloudConfirm(next)
                      .then(() =>
                        setGlobalMessage(
                          next
                            ? "クラウドへ送る前に毎回中身を確認します"
                            : "クラウドも確認なしで1クリック実行します",
                        ),
                      )
                      .catch((err: unknown) => setGlobalMessage(String(err)))
                      .finally(() => setGlobalBusy(false));
                  }}
                />
                <span>
                  クラウドへ送る前に、毎回送る中身を確認する（既定はオフ：1クリックで実行）
                </span>
              </label>
              {globalMessage !== null && (
                <p className="notice">{globalMessage}</p>
              )}
            </section>
          )}
          {data?.connections.map((c) => (
            <ConnectionCard
              key={c.name}
              connection={c}
              test={currentTest(c, tests)}
              otherRunning={
                running && currentTest(c, tests)?.kind !== "running"
              }
              onOverride={onOverride}
              onAllow={onAllow}
              onSaveKey={onSaveKey}
              onDeleteKey={onDeleteKey}
              onVia={onVia}
              onTest={onTest}
              onCancel={onCancel}
            />
          ))}
        </section>
      </main>
    </div>
  );
}

function ConnectionCard({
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
}: {
  readonly connection: AiConnection;
  readonly test: TestState | undefined;
  readonly otherRunning: boolean;
  readonly onOverride: Props["onOverride"];
  readonly onAllow: Props["onAllow"];
  readonly onSaveKey: Props["onSaveKey"];
  readonly onDeleteKey: Props["onDeleteKey"];
  readonly onVia: Props["onVia"];
  readonly onTest: Props["onTest"];
  readonly onCancel: Props["onCancel"];
}) {
  // 外部 CLI（Claude Code・Codex・AGY）の場所と、確かめた様子（T4-26、D094）。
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
  // 接続先の行き先・種類・呼び方が変わったら、入力中の未保存 API キーを別先へ誤保存しないよう消す（D093）。
  useEffect(() => {
    void c.endpoint;
    void c.provider;
    void c.via;
    setKey("");
  }, [c.endpoint, c.provider, c.via]);
  // 送り先やクラウド確認・許可が変わったら、古い確認パネルを閉じる（D093）。
  useEffect(() => {
    void target;
    void c.confirm_before_send;
    void c.cloud;
    void c.allowed;
    setConfirming(false);
  }, [target, c.confirm_before_send, c.cloud, c.allowed]);
  /** 最後に保存を頼んだ上書きの値（接続先を取り直す前の比べ先）。 */
  const sent = useRef<OverrideValues | null>(null);
  // 接続先に入っているモデルの一覧（T4-23、N4）。URL が変わったら前の一覧は見せない。
  // 一覧は、コアが頼んだ URL のものとして持つ（押したときに URL の欄から外れて上書きを保存しても、合う）。最後に
  // 頼んだものの返事だけを使う。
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
  // そう知らせる。ほかのボタン（接続を試す、上書きをやめる）を止めないよう、`busy` は立てない。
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
        <dt>考える量</dt>
        <dd>
          <code>{effortLabel(c.effort)}</code>
          {c.effort !== null && (
            <span className="ai-note">この端末で上書き</span>
          )}
        </dd>
        <dt>文脈の長さ</dt>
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
        <dt>返す分の上限</dt>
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
                既定（文脈の長さの4分の1、多くて4,096）
              </span>
            )
          )}
        </dd>
      </dl>
      {missing !== null && <p className="notice notice-warn">{missing}</p>}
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
                onClick={() => changeVia(option)}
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
                  onChange={(e) => setCli(e.target.value)}
                  onBlur={commitCli}
                  onKeyDown={(event) => {
                    if (event.key !== "Enter" || isComposingKey(event)) return;
                    event.preventDefault();
                    commitCli();
                  }}
                />
              </label>
              <div className="ai-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={viaBusy || cliCheck?.kind === "checking"}
                  onClick={checkCli}
                >
                  CLI を確かめる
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
                value={provider}
                onChange={(e) => {
                  const next = e.target.value as ProviderChoice;
                  setProvider(next);
                  setKey("");
                  commit({ ...draft, provider: next });
                }}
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
                value={url}
                placeholder={c.project_base_url ?? c.base_url ?? ""}
                spellCheck={false}
                onChange={(e) => setUrl(e.target.value)}
                onBlur={() => commit()}
                onKeyDown={commitOnEnter}
              />
            </label>
          </>
        )}
        <label>
          <span>モデル</span>
          <input
            type="text"
            value={model}
            placeholder={
              viaCli ? "省略可（CLI の既定モデル）" : (c.project_model ?? "")
            }
            spellCheck={false}
            onChange={(e) => setModel(e.target.value)}
            onBlur={() => commit()}
            onKeyDown={commitOnEnter}
          />
        </label>
        {canListModels(c) && (
          <button
            type="button"
            className="btn btn-sm"
            disabled={modelListBusy(c, models)}
            onClick={loadModels}
          >
            {models === null ? "一覧を読む" : "一覧を読み直す"}
          </button>
        )}
        {models?.kind === "done" && models.names.length > 0 && (
          <label>
            <span>入っているモデル</span>
            <select
              value={models.names.includes(model) ? model : ""}
              onChange={(e) => {
                const next = e.target.value;
                if (next === "") return;
                setModel(next);
                commit({ ...draft, model: next });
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
          <span>文脈の長さ（トークン）</span>
          <input
            type="text"
            inputMode="numeric"
            value={tokens}
            placeholder={
              inheritsBudget && c.project_context_tokens !== null
                ? String(c.project_context_tokens)
                : "既定"
            }
            spellCheck={false}
            aria-invalid={parsedTokens === "invalid"}
            onChange={(e) => setTokens(e.target.value)}
            onBlur={() => commit()}
            onKeyDown={commitOnEnter}
          />
        </label>
        <label>
          <span>
            {viaCli
              ? "返す分の上限（トークン。CLI では文脈の配分のみに使用し max_tokens は渡しません）"
              : "返す分の上限（トークン。考えるモデルは考える分も含む）"}
          </span>
          <input
            type="text"
            inputMode="numeric"
            value={output}
            placeholder={
              inheritsBudget && c.project_output_tokens !== null
                ? String(c.project_output_tokens)
                : "既定"
            }
            spellCheck={false}
            aria-invalid={parsedOutput === "invalid" || outputProblem !== null}
            onChange={(e) => setOutput(e.target.value)}
            onBlur={() => commit()}
            onKeyDown={commitOnEnter}
          />
        </label>
        {canStructure && (
          <label>
            <span>構造化出力（JSON の形を指定）</span>
            <select
              value={structured}
              onChange={(e) => {
                const next = e.target.value as StructuredChoice;
                setStructured(next);
                commit({ ...draft, structured: next });
              }}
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
          <span>考える量（考えるモデルだけ。高いほど時間と費用がかかる）</span>
          <select
            value={effort}
            onChange={(e) => {
              const next = e.target.value as EffortChoice;
              setEffort(next);
              commit({ ...draft, effort: next });
            }}
          >
            <option value="default">既定（送らない）</option>
            <option value="low">低</option>
            <option value="medium">中</option>
            <option value="high">高</option>
          </select>
        </label>
        {parsedTokens === "invalid" && (
          <span className="ai-field-problem">
            文脈の長さは正の整数で書きます（LM Studio
            などで読み込んだときの長さ）
          </span>
        )}
        {parsedOutput === "invalid" && (
          <span className="ai-field-problem">
            返す分の上限は正の整数で書きます（考えるモデルでは 16384 など）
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
              onClick={() => {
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
              }}
            >
              上書きをやめる
            </button>
          </div>
        )}
      </fieldset>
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
                  ? "この行き先へ送ることを許可しました"
                  : "許可をやめました",
              );
            }}
          />
          <span>
            この端末から、この行き先（<code>{c.endpoint}</code>
            ）へ作品の中身を送ることを許可する（既定で有効）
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
          <section className="ai-confirm" aria-label="送る中身の確認">
            <p>
              クラウドへ次の中身を送ります（作品の中身は入りません。キーは表示しません）。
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
          <summary>「接続を試す」で送る中身</summary>
          <pre className="ai-preview">{c.test_preview}</pre>
        </details>
      )}
      {message !== null && <p className="notice">{message}</p>}
    </article>
  );
}

function viaNote(via: AiVia): string {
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
