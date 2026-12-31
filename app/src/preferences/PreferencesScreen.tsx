// 環境設定（左端のバーの「環境設定」。T3-5、D066）：ページを左の一覧で選ぶ（モック 11。T4-25）。AIの接続先は作品
// フォルダの project.toml の [ai.<名前>] に書き、URL・モデル・コンテキスト長（T4-1）・出力トークンの上限（T4-10）の上書き・
// クラウドへの送信の許可・キーは、この端末だけの設定にする。キーは入力をコアへ渡すだけで、画面には戻ってこない。
// ほかのページ（文字と表示、キーの割り当て、作品の情報、メッセージウィンドウ、エディタ）は `SettingsPages.tsx`。

import { useEffect, useState } from "react";
import { globalConnectionOptions } from "../ai/model.ts";
import { projectSettings, setProjectSettings } from "../core/api.ts";
import type {
  AiConnectionChoice,
  AiConnections,
  AiEffort,
  AiEffortOverride,
  AiModelRole,
  AiProvider,
  AiVia,
  ProjectSettings,
  ProjectSettingsWritten,
  SceneSummary,
  SettingEdit,
} from "../core/types.ts";
import { ConnectionCard } from "./ConnectionCard.tsx";
import { currentTest, readiness, type TestRecord } from "./connection.ts";
import { RoleProfilesSection } from "./RoleProfilesSection.tsx";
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
  /** 役割別モデルプロファイルを設定・解除する（T6-07、D104）。 */
  readonly onRoleProfile?: (
    role: AiModelRole,
    connection: string | null,
    model: string | null,
    effort: AiEffortOverride,
    contextTokens: number | null,
    outputTokens: number | null,
    confirmModel?: boolean | null,
  ) => Promise<void>;
  /** すべてのタスクで一括に使う接続先を変える（null なら役割またはタスク定義どおり。D093・D104）。 */
  readonly onActiveConnection: (connection: string | null) => Promise<void>;
  /** タスク個別の接続先の上書きをすべて解除する（D093）。 */
  readonly onClearTaskConnections: () => Promise<void>;
  /** クラウドへ送る前に毎回送信内容を確認するかを変える（D093）。 */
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
  /** 表示設定（文字と表示のページ。T4-25）。 */
  readonly view: ViewPrefsValue;
  readonly onView: (next: Partial<ViewPrefsValue>) => void;
  /** シーン（開始シーンの選択肢）。 */
  readonly scenes: readonly SceneSummary[];
  /** 設定ファイルが外部で変わった回数（project.toml を読み直す）。 */
  readonly settingsVersion: number;
  /** project.toml を書いた後（作品名・括弧・エディタの設定・解析の結果を入れる）。 */
  readonly onProjectWritten: (result: ProjectSettingsWritten) => void;
}

/** ページ（モック 11 の一覧のうち、今ある設定のページ）。 */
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
  onRoleProfile,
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
  // project.toml の値（開いたとき・外部で変わったときに読み直し、書いたら書いた後の値にする。T4-25）。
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
      <nav className="preferences-list list-column" aria-label="設定のページ">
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
                            ? data.has_active_roles === true
                              ? "役割プロファイル・タスク定義どおり（未設定は自動切替）にしました"
                              : "タスク定義どおり（未設定は自動切替）にしました"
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
                    data.has_active_roles === true,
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
                            ? "クラウドへ送る前に毎回内容を確認します"
                            : "クラウドも確認なしで1クリック実行します",
                        ),
                      )
                      .catch((err: unknown) => setGlobalMessage(String(err)))
                      .finally(() => setGlobalBusy(false));
                  }}
                />
                <span>
                  クラウドへ送る前に、毎回送信内容を確認する（既定はオフ：1クリックで実行）
                </span>
              </label>
              {globalMessage !== null && (
                <p className="notice">{globalMessage}</p>
              )}
            </section>
          )}
          {data !== null && onRoleProfile !== undefined && (
            <RoleProfilesSection
              roles={data.roles ?? []}
              connections={data.connections}
              activeConnection={data.active_connection}
              onSave={onRoleProfile}
            />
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
