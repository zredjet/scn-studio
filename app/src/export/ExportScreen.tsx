// 出力の画面（T1-12、D051）：台本（収録と校正の表）を CSV か Excel 形式（T2-10、D061）で書き出す。書き出す前に、
// 内容を表で見られる。書き出し先は作品フォルダの `export/script.csv`・`export/script.xlsx`（CLI の
// `scn export script` と同じ）。書き出した台本を収録の基準として記録すると、次から変わった台詞が再収録候補になる。
// Ren'Py への書き出し（T2-2、D053）は、出力プロファイル（export/renpy.yaml）に従って、書き出し先の
// game/scn/ を作り直す（CLI の `scn export renpy` と同じ）。ティラノスクリプト（T3-11、D072）も同じく、
// export/tyrano.yaml に従って data/scenario/scn/ と素材の data/*/scn/ を作り直す。宴（T3-12、D073）は
// export/utage.yaml に従って、シナリオと設定のシートの Excel 形式と素材を export/utage/ に書く。EPUB と縦書きPDF
// （T3-13、D074）は、経路を選んで export/epub/・export/pdf/（PDF を組むための印刷用の HTML）に書き、export/book.yaml の
// pdf_command があれば PDF も組む（T3-14）。書き出しのプラグイン（T3-14、D075）は、作品フォルダの export/<名前>.yaml
// （テンプレートか外部コマンド）で書き出す。作品フォルダのコマンドは、この端末で初めて実行する前と、コマンドが
// 変わったときに確認する。プレーンテキスト（T2-5、D056）は、経路（共通、ルート、エンディング）を選んで export/text/
// に書く（CLI の `scn export text` と同じ）。

import {
  type RefObject,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { keyed } from "../bible/fields.ts";
import type { BookSettings, RenpyResult } from "../core/api.ts";
import type {
  AiLines,
  PluginItem,
  PluginRun,
  ReadingChoice,
  ReadingTarget,
  ScriptExportResult,
  ScriptFilter,
  ScriptFormat,
  ScriptSheet,
  Summary,
} from "../core/types.ts";
import {
  filterScriptPreviewRows,
  isBaselineBlockedByFilter,
  uniqueScriptCharacters,
} from "../editor/production.ts";
import {
  PanelResizeHandle,
  PanelWidthBar,
} from "../shell/PanelLayoutContext.tsx";
import { useScreenStatus } from "../shell/StatusBar.tsx";
import { exportStatus } from "../shell/status.ts";
import {
  outputTail,
  pluginKindLabel,
  pluginRunText,
  runApproved,
} from "./plugin.ts";
import {
  EXPORT_TILES,
  type ExportKind,
  GROUP_LABEL,
  tileFoot,
  tilesOf,
} from "./tiles.ts";

interface Props {
  /** 本文が変わったら、台本を取り直す。 */
  readonly summary: Summary;
  /** 行メモ・多言語翻訳の変更回数（T5-15）。 */
  readonly notesVersion?: number;
  /** 保存していないファイルの数（台本は、保存していない本文も含めて作る）。 */
  readonly unsaved: number;
  /** 台本を作る。`aiDrafts` が偽なら AI下書きのシーンの台詞を省く（T3-9）。`withComments` で行コメントを含める（T5-15）。 */
  readonly load: (
    aiDrafts: boolean,
    withComments?: boolean,
  ) => Promise<ScriptSheet>;
  /** 書き出す。書いたファイルのパスを返す（キャラ絞り込み・再収録候補・キャラ別分割に対応。T5-15）。 */
  readonly write: (
    format: ScriptFormat,
    baseline: boolean,
    aiDrafts: boolean,
    filter?: ScriptFilter | null,
    splitByCharacter?: boolean,
  ) => Promise<ScriptExportResult>;
  /** 収録済みボイスのプレビュー再生用 URL 変換（T5-15）。 */
  readonly assetUrl?: (path: string) => string;
  /** 出力画面から離脱したときにメインから再生中ボイスを止めるための ref（KeepAlive 配下対策）。 */
  readonly stopVoiceRef?: RefObject<(() => void) | null>;
  /** 多言語翻訳ファイルの一覧を読む（通読テキスト出力の言語選択用。T5-15）。 */
  readonly loadLanguages?: () => Promise<string[]>;
  /** Ren'Py へ書き出す。 */
  readonly writeRenpy: (aiDrafts: boolean) => Promise<RenpyResult>;
  /** ティラノスクリプトへ書き出す（T3-11）。 */
  readonly writeTyrano: (aiDrafts: boolean) => Promise<RenpyResult>;
  /** 宴へ書き出す（T3-12）。 */
  readonly writeUtage: (aiDrafts: boolean) => Promise<RenpyResult>;
  /** EPUB か印刷用の HTML を書き出す（T3-13）。`typeset` なら PDF も組む（T3-14）。 */
  readonly writeBook: (
    target: ReadingTarget,
    print: boolean,
    horizontal: boolean,
    notes: boolean,
    aiDrafts: boolean,
    typeset: boolean,
    approved: string | null,
  ) => Promise<PluginRun>;
  /** 書き出しのプラグインの一覧（T3-14）。 */
  readonly loadPlugins: () => Promise<PluginItem[]>;
  /** プラグインで書き出す（T3-14）。 */
  readonly runPlugin: (
    name: string,
    aiDrafts: boolean,
    approved: string | null,
  ) => Promise<PluginRun>;
  /** はい・いいえを聞く（作品フォルダのコマンドを実行する前）。 */
  readonly ask: (message: string, title: string) => Promise<boolean>;
  /** EPUB と縦書きPDFの出力プロファイルの書き方と注記（チェックの初めの値）。 */
  readonly loadBookSettings: () => Promise<BookSettings>;
  /** 通読の経路の候補。 */
  readonly loadChoices: () => Promise<ReadingChoice[]>;
  /** プレーンテキストを書き出す（`lang` 指定時は `i18n/<lang>.yaml` の訳文を適用。T5-15）。 */
  readonly writeText: (
    target: ReadingTarget,
    notes: boolean,
    aiDrafts: boolean,
    lang?: string | null,
  ) => Promise<{ readonly path: string }>;
  /** AIが書いた行の数（出自の記録。T3-4）。 */
  readonly loadProvenance: () => Promise<AiLines>;
  /** 発注リストを書き出す（素材の画面と同じ。T4-19）。 */
  readonly writeOrders: () => Promise<{
    readonly path: string;
    readonly rows: number;
  }>;
  /** 右パネルを出す（カードを選んだとき。設定と書き出すボタンが右パネルにあるため）。 */
  readonly onShowPanel: () => void;
  /** AIが書いた行の一覧を書き出す。 */
  readonly writeProvenance: () => Promise<{
    readonly path: string;
    readonly rows: number;
  }>;
}

/** AIの出自（T3-4、D065）：AIが書いた行の数と、一覧の書き出し（賞や公募の申告用）。 */
function ProvenanceCard({
  summary,
  notesVersion,
  load,
  write,
}: {
  readonly summary: Summary;
  readonly notesVersion: number;
  readonly load: () => Promise<AiLines>;
  readonly write: () => Promise<{
    readonly path: string;
    readonly rows: number;
  }>;
}) {
  const [data, setData] = useState<AiLines | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void summary;
    void notesVersion;
    let live = true;
    load()
      .then((d) => {
        if (live) setData(d);
      })
      .catch((e: unknown) => {
        if (live) setError(String(e));
      });
    return () => {
      live = false;
    };
  }, [summary, notesVersion, load]);
  return (
    <section className="export-card" aria-label="AIの出自">
      <div className="export-card-head">
        <div>
          <h2>AIの出自</h2>
          <p className="export-note">
            出自の記録（ai/provenance.jsonl）で、AIが書いた行（ai）と、AIが書いた行を人が直した行（ai-edited）の一覧。企画書と設定DBの、AIが書いた項目（とネタ出しで足したアイデアメモの本文）も続けて並べます。アプリで
            AI の行や項目を直して保存すると、ai-edited
            と記録します。書き出し先：export/provenance.csv
          </p>
        </div>
        <button
          type="button"
          className="btn btn-primary export-go"
          disabled={busy}
          onClick={() => {
            setBusy(true);
            write()
              .then((r) => {
                setNotice(`${r.path} に書き出しました（${r.rows}行）`);
                setError(null);
              })
              .catch((e: unknown) => setError(String(e)))
              .finally(() => setBusy(false));
          }}
        >
          書き出す
        </button>
      </div>
      {data !== null && (
        <p className="export-info">
          行IDのある行 {data.counts.lines} のうち、AIが書いた行{" "}
          {data.counts.ai + data.counts.ai_edited}（ai {data.counts.ai}
          、ai-edited {data.counts.ai_edited}）
          {data.field_counts.ai + data.field_counts.ai_edited > 0 &&
            `。企画書と設定DBの、AIが書いた項目 ${
              data.field_counts.ai + data.field_counts.ai_edited
            }（ai ${data.field_counts.ai}、ai-edited ${data.field_counts.ai_edited}）`}
          {data.production_counts !== undefined &&
            data.production_counts.ai + data.production_counts.ai_edited > 0 &&
            `。翻訳・行メモの、AIが書いた項目 ${
              data.production_counts.ai + data.production_counts.ai_edited
            }（ai ${data.production_counts.ai}、ai-edited ${data.production_counts.ai_edited}）`}
        </p>
      )}
      {data !== null && data.problems > 0 && (
        <p className="notice notice-warn">
          出自の記録に読めない行が {data.problems}{" "}
          あります（読み飛ばしました）。
        </p>
      )}
      {notice !== null && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}
      {error !== null && (
        <p className="notice notice-danger" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

/** プレーンテキストの書き出し（ルート単位の通読用。ルビはなろう・カクヨム記法。多言語翻訳対応。T5-15）。 */
function TextCard({
  summary,
  notesVersion,
  loadChoices,
  loadLanguages,
  writeText,
}: {
  readonly summary: Summary;
  readonly notesVersion: number;
  readonly loadChoices: () => Promise<ReadingChoice[]>;
  readonly loadLanguages?: () => Promise<string[]>;
  readonly writeText: (
    target: ReadingTarget,
    notes: boolean,
    lang: string | null,
  ) => Promise<{ readonly path: string }>;
}) {
  const [choices, setChoices] = useState<readonly ReadingChoice[]>([]);
  const [languages, setLanguages] = useState<readonly string[]>([]);
  const [selectedLang, setSelectedLang] = useState<string>("");
  const [selected, setSelected] = useState(0);
  const [notes, setNotes] = useState(true);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    void summary;
    let live = true;
    loadChoices()
      .then((c) => {
        if (live) setChoices(c);
      })
      .catch((e: unknown) => {
        if (live) setError(String(e));
      });
    return () => {
      live = false;
    };
  }, [summary, loadChoices]);
  useEffect(() => {
    void summary;
    void notesVersion;
    if (loadLanguages === undefined) return;
    let live = true;
    loadLanguages()
      .then((list) => {
        if (!live) return;
        setLanguages(list);
        setSelectedLang((cur) => (cur !== "" && list.includes(cur) ? cur : ""));
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [summary, notesVersion, loadLanguages]);
  const index = Math.max(0, Math.min(selected, choices.length - 1));
  const choice = choices[index];
  return (
    <section className="export-card" aria-label="プレーンテキスト">
      <div className="export-card-head">
        <div>
          <h2>プレーンテキスト</h2>
          <p className="export-note">
            経路を一本道にした通読用のテキスト。話者名は書かず、台詞は括弧で囲みます。ルビは
            ｜親文字《読み》、傍点は《《傍点》》（なろう・カクヨムの記法）。UTF-8・LF
            で書きます。書き出し先：export/text/（経路の名前）.txt
          </p>
        </div>
      </div>
      <div className="export-options">
        <label>
          経路
          <select
            value={index}
            onChange={(event) => setSelected(Number(event.target.value))}
          >
            {choices.map((c, i) => (
              <option key={c.label} value={i}>
                {c.label}
              </option>
            ))}
          </select>
        </label>
        {languages.length > 0 && (
          <label>
            言語（i18n/）
            <select
              value={selectedLang}
              onChange={(event) => setSelectedLang(event.target.value)}
            >
              <option value="">原文（日本語）</option>
              {languages.map((lang) => (
                <option key={lang} value={lang}>
                  {lang}（i18n/{lang}.yaml）
                </option>
              ))}
            </select>
          </label>
        )}
        <label>
          <input
            type="checkbox"
            checked={notes}
            onChange={(event) => setNotes(event.target.checked)}
          />
          選んだ選択肢とエンディングを注記する（〔選択：…〕）
        </label>
      </div>
      <button
        type="button"
        className="btn btn-primary export-go"
        disabled={busy || choice === undefined}
        onClick={() => {
          if (choice === undefined) return;
          setBusy(true);
          writeText(
            choice.target,
            notes,
            selectedLang === "" ? null : selectedLang,
          )
            .then((r) => {
              setNotice(`${r.path} に書き出しました`);
              setError(null);
            })
            .catch((e: unknown) => setError(String(e)))
            .finally(() => setBusy(false));
        }}
      >
        書き出す
      </button>
      {choices.length === 0 && (
        <p className="notice notice-warn">
          経路がありません（シーンのメタ情報に route
          を書くと、ルートごとに書き出せます）。
        </p>
      )}
      {notice !== null && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}
      {error !== null && (
        <p className="notice notice-danger" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

/** EPUB と縦書きPDF（T3-13、D074）：経路を選んで、EPUB か、PDF を組むための印刷用の HTML を書き出す。 */
function BookCard({
  summary,
  loadChoices,
  loadSettings,
  writeBook,
  ask,
}: {
  readonly summary: Summary;
  readonly loadChoices: () => Promise<ReadingChoice[]>;
  readonly loadSettings: () => Promise<BookSettings>;
  readonly writeBook: (
    target: ReadingTarget,
    print: boolean,
    horizontal: boolean,
    notes: boolean,
    typeset: boolean,
    approved: string | null,
  ) => Promise<PluginRun>;
  readonly ask: (message: string, title: string) => Promise<boolean>;
}) {
  const [choices, setChoices] = useState<readonly ReadingChoice[]>([]);
  const [selected, setSelected] = useState(0);
  const [notes, setNotes] = useState(true);
  const [horizontal, setHorizontal] = useState(false);
  /** PDF を組むコマンド（export/book.yaml の pdf_command）。 */
  const [pdfCommand, setPdfCommand] = useState<string | null>(null);
  const [typeset, setTypeset] = useState(true);
  const [notice, setNotice] = useState<string | null>(null);
  const [problems, setProblems] = useState<readonly string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [output, setOutput] = useState<PluginRun | null>(null);
  const [busy, setBusy] = useState(false);
  // チェックの初めの値は、出力プロファイル（export/book.yaml）の writing と notes。
  useEffect(() => {
    let live = true;
    loadSettings()
      .then((s) => {
        if (!live) return;
        setHorizontal(!s.vertical);
        setNotes(s.notes);
        setPdfCommand(s.pdf_command);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [loadSettings]);
  useEffect(() => {
    void summary;
    let live = true;
    loadChoices()
      .then((c) => {
        if (live) setChoices(c);
      })
      .catch((e: unknown) => {
        if (live) setError(String(e));
      });
    return () => {
      live = false;
    };
  }, [summary, loadChoices]);
  const index = Math.max(0, Math.min(selected, choices.length - 1));
  const choice = choices[index];
  const write = (print: boolean) => {
    if (choice === undefined) return;
    const typesetNow = print && typeset && pdfCommand !== null;
    setBusy(true);
    runApproved(
      (approved) =>
        writeBook(
          choice.target,
          print,
          horizontal,
          notes,
          typesetNow,
          approved,
        ),
      ask,
    )
      .then((r) => {
        if (r === null) {
          setNotice("コマンドを実行しませんでした（何も書いていません）");
          setOutput(null);
          return;
        }
        const path = r.path ?? "";
        setNotice(
          typeof r.pdf === "string"
            ? `${path} に書き出し、${r.pdf} を組みました`
            : print && !typesetNow
              ? `${path} に書き出しました。PDF は CSS 組版ツール（Vivliostyle など）で組みます`
              : `${path} に書き出しました`,
        );
        setProblems(r.problems ?? []);
        setError(r.error ?? null);
        setOutput(typesetNow ? r : null);
      })
      .catch((e: unknown) => setError(String(e)))
      .finally(() => setBusy(false));
  };
  return (
    <section className="export-card" aria-label="EPUB と縦書きPDF">
      <div className="export-card-head">
        <div>
          <h2>EPUB・縦書きPDF</h2>
          <p className="export-note">
            経路を一本道にした小説の形（話者名なし、台詞は括弧）で、EPUB 3
            と、縦書きPDFを組むための印刷用の HTML
            を書き出します。ルビ・傍点・縦中横を付けます。紙の大きさや書体は
            export/book.yaml
            で決めます。書き出し先：export/epub/・export/pdf/（経路の名前）
          </p>
        </div>
        <div className="export-buttons">
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy || choice === undefined}
            onClick={() => write(false)}
          >
            EPUB
          </button>
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy || choice === undefined}
            onClick={() => write(true)}
          >
            印刷用 HTML
          </button>
        </div>
      </div>
      <div className="export-options">
        <label>
          経路
          <select
            value={index}
            onChange={(event) => setSelected(Number(event.target.value))}
          >
            {choices.map((c, i) => (
              <option key={c.label} value={i}>
                {c.label}
              </option>
            ))}
          </select>
        </label>
        <label>
          <input
            type="checkbox"
            checked={horizontal}
            onChange={(event) => setHorizontal(event.target.checked)}
          />
          横書き
        </label>
        <label>
          <input
            type="checkbox"
            checked={notes}
            onChange={(event) => setNotes(event.target.checked)}
          />
          選んだ選択肢とエンディングを注記する
        </label>
        {pdfCommand !== null && (
          <label>
            <input
              type="checkbox"
              checked={typeset}
              onChange={(event) => setTypeset(event.target.checked)}
            />
            印刷用 HTML から PDF も組む（<code>{pdfCommand}</code>）
          </label>
        )}
      </div>
      {notice !== null && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}
      {output !== null && <CommandOutput run={output} />}
      {problems.length > 0 && (
        <div className="notice notice-warn">
          <div>
            <p className="export-list-head">
              出力プロファイルの誤り（読み飛ばして書き出しました）
            </p>
            <ul className="export-list">
              {keyed(problems, (p) => p).map(([key, p]) => (
                <li key={key}>{p}</li>
              ))}
            </ul>
          </div>
        </div>
      )}
      {error !== null && (
        <p className="notice notice-danger" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

/** 外部コマンドの標準出力と標準エラー（あれば）。 */
function CommandOutput({ run }: { readonly run: PluginRun }) {
  const stdout = run.stdout ?? "";
  const stderr = run.stderr ?? "";
  if (stdout === "" && stderr === "") return null;
  return (
    <details
      className="ai-preview-details"
      open={typeof run.error === "string"}
    >
      <summary>コマンドの出力</summary>
      {stderr !== "" && <pre className="ai-preview">{outputTail(stderr)}</pre>}
      {stdout !== "" && <pre className="ai-preview">{outputTail(stdout)}</pre>}
    </details>
  );
}

/**
 * 書き出しのプラグイン（T3-14、D075）：作品フォルダの export/<名前>.yaml（template か command）で書き出す（CLI の
 * `scn export <名前>` と同じ）。外部コマンドは、この端末で初めて実行する前と、コマンドが変わったときに確認する。
 */
function PluginCard({
  summary,
  load,
  run,
  ask,
}: {
  readonly summary: Summary;
  readonly load: () => Promise<PluginItem[]>;
  readonly run: (name: string, approved: string | null) => Promise<PluginRun>;
  readonly ask: (message: string, title: string) => Promise<boolean>;
}) {
  const [plugins, setPlugins] = useState<readonly PluginItem[]>([]);
  const [reload, setReload] = useState(0);
  const [results, setResults] = useState<
    Readonly<Record<string, PluginRun | string>>
  >({});
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    void summary;
    void reload;
    let live = true;
    load()
      .then((p) => {
        if (!live) return;
        setPlugins(p);
        setError(null);
      })
      .catch((e: unknown) => {
        if (live) setError(String(e));
      });
    return () => {
      live = false;
    };
  }, [summary, reload, load]);
  const start = (name: string) => {
    setBusy(name);
    runApproved((approved) => run(name, approved), ask)
      .then((r) =>
        setResults((all) => ({
          ...all,
          [name]: r ?? "コマンドを実行しませんでした",
        })),
      )
      .catch((e: unknown) =>
        setResults((all) => ({ ...all, [name]: String(e) })),
      )
      .finally(() => setBusy(null));
  };
  return (
    <section className="export-card" aria-label="書き出しのプラグイン">
      <div className="export-card-head">
        <div>
          <h2>書き出しのプラグイン</h2>
          <p className="export-note">
            作品フォルダの export/&lt;名前&gt;.yaml に template（minijinja
            のテンプレート）か command（IR の JSON
            を標準入力で受け取る外部コマンド）を書くと、ここから書き出せます（CLI
            の scn export &lt;名前&gt;
            と同じ）。外部コマンドは、この端末で初めて実行する前と、コマンドが変わったときに確認します。
          </p>
        </div>
        <button
          type="button"
          className="btn btn-sm"
          onClick={() => setReload((n) => n + 1)}
        >
          一覧を読み直す
        </button>
      </div>
      {plugins.length === 0 && (
        <p className="export-note">
          プラグインのプロファイルはありません（例：export/cast.yaml に
          template: tools/cast.csv.j2）
        </p>
      )}
      {plugins.length > 0 && (
        <ul className="plugin-list">
          {plugins.map((p) => {
            const result = results[p.name];
            return (
              <li key={p.name} className="plugin-row">
                <div className="plugin-head">
                  <strong>{p.name}</strong>
                  <span className="plugin-kind">{pluginKindLabel(p.kind)}</span>
                  <code className="plugin-detail">
                    {p.kind === "error" ? p.profile : p.detail}
                  </code>
                  <span className="flow-spacer" />
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busy !== null || p.kind === "error"}
                    onClick={() => start(p.name)}
                  >
                    {busy === p.name ? "書き出しています" : "書き出す"}
                  </button>
                </div>
                {p.kind !== "error" && (
                  <p className="export-note">書き出し先：{p.output}</p>
                )}
                {p.error !== null && (
                  <p className="notice notice-danger" role="alert">
                    {p.error}
                  </p>
                )}
                {typeof result === "string" && (
                  <p className="notice notice-danger" role="alert">
                    {result}
                  </p>
                )}
                {typeof result === "object" && (
                  <>
                    {pluginRunText(result) !== null && (
                      <p className="notice" role="status">
                        {pluginRunText(result)}
                      </p>
                    )}
                    {typeof result.error === "string" && (
                      <p className="notice notice-danger" role="alert">
                        {result.error}
                      </p>
                    )}
                    <CommandOutput run={result} />
                  </>
                )}
                {(typeof result === "object"
                  ? (result.problems ?? [])
                  : p.problems
                ).length > 0 && (
                  <div className="notice notice-warn">
                    <ul className="export-list">
                      {keyed(
                        typeof result === "object"
                          ? (result.problems ?? [])
                          : p.problems,
                        (x) => x,
                      ).map(([key, x]) => (
                        <li key={key}>{x}</li>
                      ))}
                    </ul>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {error !== null && (
        <p className="notice notice-danger" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

const COLUMNS = [
  "行ID",
  "シーン",
  "キャラ",
  "台詞",
  "直前の地の文",
  "ボイスファイル名",
  "備考",
] as const;

/** 発注リスト（まだファイルの無い素材の表。素材の画面と同じ書き出し。T4-19）。 */
function OrdersCard({
  write,
}: {
  readonly write: () => Promise<{
    readonly path: string;
    readonly rows: number;
  }>;
}) {
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  return (
    <section className="export-card" aria-label="発注リスト">
      <div className="export-card-head">
        <div>
          <h2>発注リスト</h2>
          <p className="export-note">
            まだファイルの無い素材（仮素材と未登録）を1行1件で書きます。列は種別・名前・キャラ・差分・使用回数・初出・使用シーン・備考。書き出し先：export/orders.csv
          </p>
        </div>
        <button
          type="button"
          className="btn btn-primary export-go"
          disabled={busy}
          onClick={() => {
            setBusy(true);
            write()
              .then((r) => {
                setNotice(`${r.path} に書き出しました（${r.rows}行）`);
                setError(null);
              })
              .catch((e: unknown) => setError(String(e)))
              .finally(() => setBusy(false));
          }}
        >
          書き出す
        </button>
      </div>
      {notice !== null && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}
      {error !== null && (
        <p className="notice notice-danger" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

/** ゲームエンジン（Ren'Py、ティラノスクリプト）への書き出し。書き出した後に、通知とプロファイルの誤りを並べる。 */
function EngineCard({
  name,
  note,
  unsaved,
  write,
}: {
  readonly name: string;
  readonly note: string;
  readonly unsaved: number;
  readonly write: () => Promise<RenpyResult>;
}) {
  const [result, setResult] = useState<RenpyResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  return (
    <section className="export-card" aria-label={name}>
      <div className="export-card-head">
        <div>
          <h2>{name}</h2>
          <p className="export-note">{note}</p>
        </div>
        <button
          type="button"
          className="btn btn-primary export-go"
          disabled={busy}
          onClick={() => {
            setBusy(true);
            write()
              .then((r) => {
                setResult(r);
                setError(null);
              })
              .catch((e: unknown) => setError(String(e)))
              .finally(() => setBusy(false));
          }}
        >
          書き出す
        </button>
      </div>
      {result !== null && (
        <p className="notice" role="status">
          {result.path} に書き出しました（{result.files}ファイル）
        </p>
      )}
      {error !== null && (
        <p className="notice notice-danger" role="alert">
          {error}
        </p>
      )}
      {unsaved > 0 && (
        <p className="notice notice-warn">
          保存していないファイルが {unsaved}{" "}
          あります。保存していない本文も含めて書き出します。
        </p>
      )}
      {result !== null && result.problems.length > 0 && (
        <div className="notice notice-warn">
          <div>
            <p className="export-list-head">
              出力プロファイルの誤り（読み飛ばして書き出しました）
            </p>
            <ul className="export-list">
              {keyed(result.problems, (p) => p).map(([key, p]) => (
                <li key={key}>{p}</li>
              ))}
            </ul>
          </div>
        </div>
      )}
      {result !== null && result.warnings.length > 0 && (
        <div className="export-info">
          <p className="export-list-head">通知</p>
          <ul className="export-list">
            {keyed(result.warnings, (w) => w).map(([key, w]) => (
              <li key={key}>{w}</li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}

export function ExportScreen({
  summary,
  notesVersion = 0,
  unsaved,
  load,
  write,
  assetUrl,
  stopVoiceRef,
  loadLanguages,
  writeRenpy,
  writeTyrano,
  writeUtage,
  writeBook,
  loadBookSettings,
  loadPlugins,
  runPlugin,
  ask,
  loadChoices,
  writeText,
  loadProvenance,
  writeProvenance,
  writeOrders,
  onShowPanel,
}: Props) {
  const [sheet, setSheet] = useState<ScriptSheet | null>(null);
  const [sheetLoading, setSheetLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [format, setFormat] = useState<ScriptFormat>("csv");
  const [baseline, setBaseline] = useState(false);
  const [selectedChars, setSelectedChars] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [retakesOnly, setRetakesOnly] = useState(false);
  const [withComments, setWithComments] = useState(false);
  const [splitByCharacter, setSplitByCharacter] = useState(false);
  const [playingVoiceKey, setPlayingVoiceKey] = useState<string | null>(null);
  const voiceAudioRef = useRef<HTMLAudioElement | null>(null);
  /** 書き出した回数（基準を記録したら、台本を取り直す）。 */
  const [written, setWritten] = useState(0);
  /** AI下書き（status: ai-draft）のシーンを含めるか（T3-9）。 */
  const [aiDrafts, setAiDrafts] = useState(true);
  /** このウィンドウで最後に書き出したもの（ステータスバー。T4-17、U05）と、カードごとの最後の時刻（T4-19）。 */
  const [last, setLast] = useState<string | null>(null);
  const [lastByTile, setLastByTile] = useState<ReadonlyMap<ExportKind, string>>(
    new Map(),
  );
  useScreenStatus("export", exportStatus(last));
  /** 選んだカード（設定を右パネルに出す。T4-19、U18）。 */
  const [kind, setKind] = useState<ExportKind>("script");

  const stopVoice = useCallback(() => {
    if (voiceAudioRef.current !== null) {
      voiceAudioRef.current.pause();
      voiceAudioRef.current = null;
    }
    setPlayingVoiceKey(null);
  }, []);

  useEffect(() => {
    if (stopVoiceRef === undefined) return;
    stopVoiceRef.current = stopVoice;
    return () => {
      if (stopVoiceRef.current === stopVoice) stopVoiceRef.current = null;
    };
  }, [stopVoice, stopVoiceRef]);

  useEffect(() => {
    return () => {
      if (voiceAudioRef.current !== null) {
        voiceAudioRef.current.pause();
        voiceAudioRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (kind !== "script") stopVoice();
  }, [kind, stopVoice]);

  const toggleVoiceRow = (key: string, voiceFile: string) => {
    if (assetUrl === undefined) return;
    if (playingVoiceKey === key) {
      stopVoice();
      return;
    }
    stopVoice();
    const audio = new Audio(assetUrl(voiceFile));
    voiceAudioRef.current = audio;
    const done = () => {
      if (voiceAudioRef.current === audio) voiceAudioRef.current = null;
      setPlayingVoiceKey((cur) => (cur === key ? null : cur));
    };
    audio.addEventListener("ended", done);
    audio.addEventListener("error", done);
    setPlayingVoiceKey(key);
    void audio.play().catch(done);
  };
  /** 書き出しを覚える。何も書かなかった回（外部コマンドの確認待ちなど）は覚えない。 */
  const track = <R,>(
    tile: ExportKind,
    name: string,
    promise: Promise<R>,
    wrote: (r: R) => boolean = () => true,
  ): Promise<R> =>
    promise.then((r) => {
      if (wrote(r)) {
        const at = clockText(new Date());
        setLast(`${at} · ${name}`);
        setLastByTile((m) => new Map(m).set(tile, at));
      }
      return r;
    });
  const pluginWrote = (r: PluginRun) =>
    r.needs_approval === undefined && (r.path ?? null) !== null;

  useEffect(() => {
    void summary;
    void written;
    void notesVersion;
    let live = true;
    setSheetLoading(true);
    load(aiDrafts, withComments)
      .then((s) => {
        if (live) {
          setSheet(s);
          setError(null);
          if (s.retakes === null) setRetakesOnly(false);
        }
      })
      .catch((e: unknown) => {
        if (live) setError(String(e));
      })
      .finally(() => {
        if (live) setSheetLoading(false);
      });
    return () => {
      live = false;
    };
  }, [summary, load, written, aiDrafts, withComments, notesVersion]);

  const charOptions = useMemo(
    () => (sheet === null ? [] : uniqueScriptCharacters(sheet.rows)),
    [sheet],
  );
  const activeSelectedChars = useMemo(() => {
    if (selectedChars.size === 0) return selectedChars;
    const valid = new Set(charOptions.map((c) => c.id));
    return new Set([...selectedChars].filter((id) => valid.has(id)));
  }, [selectedChars, charOptions]);
  // 選択中のキャラが aiDrafts 切替等で 0 人になった場合も、勝手に全員へ広げず 0 件として扱う。
  const emptyCharSelection =
    selectedChars.size > 0 && activeSelectedChars.size === 0;
  const previewRows = useMemo(
    () =>
      sheet === null
        ? []
        : filterScriptPreviewRows(sheet.rows, selectedChars, retakesOnly),
    [sheet, selectedChars, retakesOnly],
  );
  const previewRowKeys = useMemo(
    () => keyed(previewRows, (r) => `${r.line_id}:${r.scene}:${r.text}`),
    [previewRows],
  );

  // 絞り込み・再読み込みで再生中の行が表から消えたら音声を止める。
  useEffect(() => {
    if (playingVoiceKey === null) return;
    if (!previewRowKeys.some(([k]) => k === playingVoiceKey)) {
      stopVoice();
    }
  }, [playingVoiceKey, previewRowKeys, stopVoice]);

  const baselineBlocked = isBaselineBlockedByFilter(
    selectedChars,
    retakesOnly,
    aiDrafts,
  );
  const effectiveBaseline = baseline && !baselineBlocked;

  const toggleCharacter = (id: string) => {
    setSelectedChars((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  // カードごとの設定と結果（右パネル）。選んでいないカードも隠して残す（書き出しの途中の結果と状態を、カードを
  // 切り替えても失わないため。KeepAlive と同じ考え方）。
  const cardOf = (k: ExportKind) => {
    switch (k) {
      case "script":
        return (
          <section className="export-card" aria-label="台本">
            <div className="export-card-head">
              <div>
                <h2>収録の台本</h2>
                <p className="export-note">
                  収録と校正の表。1行が1つの台詞で、ボイスファイル名は「キャラID_行ID」。CSV
                  は UTF-8（BOM付き）と CRLF で書くので、Excel
                  でそのまま開けます。Excel
                  形式は、セルをすべて文字列にし、見出しの行を固定します。書き出し先：export/script.csv・export/script.xlsx
                </p>
              </div>
            </div>
            <div className="export-options">
              <label>
                形式
                <select
                  value={format}
                  onChange={(event) =>
                    setFormat(event.target.value === "xlsx" ? "xlsx" : "csv")
                  }
                >
                  <option value="csv">CSV</option>
                  <option value="xlsx">Excel（.xlsx）</option>
                </select>
              </label>
              <label>
                <input
                  type="checkbox"
                  checked={withComments}
                  onChange={(event) => setWithComments(event.target.checked)}
                />
                行メモ（notes/comments.yaml）を備考列へ含める
              </label>
              <label>
                <input
                  type="checkbox"
                  checked={retakesOnly}
                  disabled={sheet?.retakes === null}
                  onChange={(event) => {
                    const checked = event.target.checked;
                    setRetakesOnly(checked);
                    if (checked) setBaseline(false);
                  }}
                />
                再収録候補のみ出力（基準から変更・追加された台詞）
              </label>
              <label>
                <input
                  type="checkbox"
                  checked={splitByCharacter}
                  onChange={(event) =>
                    setSplitByCharacter(event.target.checked)
                  }
                />
                キャラクターごとに別ファイルへ分割出力（export/script_キャラID）
              </label>
              {charOptions.length > 0 && (
                <fieldset className="export-char-filter">
                  <legend className="t-caption t-2">
                    キャラクター絞り込み
                    {activeSelectedChars.size > 0
                      ? `（${activeSelectedChars.size}人選択）`
                      : "（全員）"}
                  </legend>
                  <div className="export-char-chips">
                    {charOptions.map((c) => (
                      <label key={c.id} className="export-char-chip">
                        <input
                          type="checkbox"
                          checked={activeSelectedChars.has(c.id)}
                          onChange={() => {
                            toggleCharacter(c.id);
                            setBaseline(false);
                          }}
                        />
                        <span>
                          {c.label}（{c.count}）
                        </span>
                      </label>
                    ))}
                  </div>
                  {selectedChars.size > 0 && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      onClick={() => setSelectedChars(new Set())}
                    >
                      全員に戻す
                    </button>
                  )}
                  {emptyCharSelection && (
                    <p className="t-caption t-3">
                      選択中のキャラクターは現在の条件に一致しません（「全員に戻す」で解除できます）。
                    </p>
                  )}
                </fieldset>
              )}
              <label>
                <input
                  type="checkbox"
                  checked={effectiveBaseline}
                  disabled={baselineBlocked}
                  onChange={(event) => setBaseline(event.target.checked)}
                />
                収録の基準として記録する（次から、変わった台詞を再収録候補にする）
              </label>
              {baselineBlocked && (
                <p className="t-caption t-3">
                  ※
                  キャラクター絞り込み・再収録候補のみ・AI下書き除外の出力中は収録基準を更新できません。
                </p>
              )}
            </div>
            <button
              type="button"
              className="btn btn-primary export-go"
              disabled={
                busy || sheet === null || sheetLoading || emptyCharSelection
              }
              onClick={() => {
                setBusy(true);
                const filter: ScriptFilter = {
                  characters: [...activeSelectedChars],
                  retakes_only: retakesOnly,
                  with_comments: withComments,
                };
                track(
                  "script",
                  "収録の台本",
                  write(
                    format,
                    effectiveBaseline,
                    aiDrafts,
                    filter,
                    splitByCharacter,
                  ),
                  (r) => r.path !== "",
                )
                  .then((r) => {
                    if (r.path === "") {
                      setNotice(
                        "条件に一致する台詞が無いため書き出しませんでした",
                      );
                      setError(null);
                      return;
                    }
                    const splitNote =
                      r.files !== undefined && r.files.length > 0
                        ? `（${r.files.length}ファイル / 合計${r.rows}行：${r.files
                            .map((f) => `${f.character}:${f.rows}行`)
                            .join("・")}）`
                        : `（${r.rows}行）`;
                    setNotice(
                      `${r.path} に書き出しました${splitNote}${effectiveBaseline ? "。収録の基準として記録しました" : ""}`,
                    );
                    setError(null);
                    if (effectiveBaseline) {
                      setBaseline(false);
                      setWritten((n) => n + 1);
                    }
                  })
                  .catch((e: unknown) => setError(String(e)))
                  .finally(() => setBusy(false));
              }}
            >
              {sheetLoading
                ? "読み込み中…"
                : `書き出す（${previewRows.length}行）`}
            </button>
            {notice !== null && (
              <p className="notice" role="status">
                {notice}
              </p>
            )}
            {error !== null && (
              <p className="notice notice-danger" role="alert">
                {error}
              </p>
            )}
            {sheet !== null && sheet.retakes !== null && (
              <p className="export-info">
                収録の基準（export/script-baseline.json）から：変わった台詞{" "}
                {sheet.retakes.changed} 行（備考に「再収録候補」）、足した台詞{" "}
                {sheet.retakes.added} 行、無くなった台詞 {sheet.retakes.removed}{" "}
                行
                {sheet.retakes.removed_ids.length > 0 &&
                  `（${sheet.retakes.removed_ids.join(" ")}）`}
              </p>
            )}
            {sheet !== null && sheet.baseline_problem !== null && (
              <p className="notice notice-warn">
                {sheet.baseline_problem}（再収録候補を付けずに作りました）
              </p>
            )}
            {sheet !== null &&
              sheet.comments_problem !== undefined &&
              sheet.comments_problem !== null && (
                <p className="notice notice-warn">
                  {sheet.comments_problem}（行メモを含めずに作りました）
                </p>
              )}
            {unsaved > 0 && (
              <p className="notice notice-warn">
                保存していないファイルが {unsaved}{" "}
                あります。台本は、保存していない本文も含めて作ります（保存すると、行IDの無い行に行IDが付きます）。
              </p>
            )}
            {sheet !== null && sheet.missing_line_ids > 0 && (
              <p className="notice notice-warn">
                行IDの無い台詞が {sheet.missing_line_ids}{" "}
                行あります。ボイスファイル名を付けられないので空にします（保存すると行IDが付きます）。
              </p>
            )}
          </section>
        );
      case "renpy":
        return (
          <EngineCard
            name="Ren'Py"
            note="出力プロファイル（export/renpy.yaml）に従って、Ren'Py のスクリプトを書き出します。書き出し先（既定は export/renpy）の game/scn/ だけを毎回作り直し、ほかのファイルには触れません。書き出したものは手で直さず、本文を直して書き出し直してください。"
            unsaved={unsaved}
            write={() => track("renpy", "Ren'Py", writeRenpy(aiDrafts))}
          />
        );
      case "tyrano":
        return (
          <EngineCard
            name="ティラノスクリプト"
            note={
              '出力プロファイル（export/tyrano.yaml）に従って、ティラノスクリプトのシナリオを書き出します。書き出し先（既定は export/tyrano）の data/scenario/scn/ と素材の data/*/scn/ だけを毎回作り直し、ほかのファイルには触れません。first.ks か title.ks から [jump storage="scn/scn_start.ks"] で始めます（プロファイルの first: true なら first.ks も書きます）。'
            }
            unsaved={unsaved}
            write={() =>
              track("tyrano", "ティラノスクリプト", writeTyrano(aiDrafts))
            }
          />
        );
      case "utage":
        return (
          <EngineCard
            name="宴"
            note="出力プロファイル（export/utage.yaml）に従って、宴のシナリオ（シーンごとのシート）と設定のシート（Character・Texture・Sound・Param）を Excel 形式で書き出します。書き出し先（既定は export/utage）をまるごと作り直します。宴のプロジェクトへは、シナリオのブックを足し、設定のシートの行と Texture・Sound のファイルを取り込みます（作品の Start のシートから Jump *scn_start で始めます）。"
            unsaved={unsaved}
            write={() => track("utage", "宴", writeUtage(aiDrafts))}
          />
        );
      case "orders":
        return (
          <OrdersCard
            write={() => track("orders", "発注リスト", writeOrders())}
          />
        );
      case "text":
        return (
          <TextCard
            summary={summary}
            notesVersion={notesVersion}
            loadChoices={loadChoices}
            loadLanguages={loadLanguages}
            writeText={(target, notes, lang) =>
              track(
                "text",
                lang === null ? "通読用テキスト" : `通読用テキスト(${lang})`,
                writeText(target, notes, aiDrafts, lang),
              )
            }
          />
        );
      case "book":
        return (
          <BookCard
            summary={summary}
            loadChoices={loadChoices}
            loadSettings={loadBookSettings}
            writeBook={(target, print, horizontal, notes, typeset, approved) =>
              track(
                "book",
                print ? "縦書きPDF" : "EPUB",
                writeBook(
                  target,
                  print,
                  horizontal,
                  notes,
                  aiDrafts,
                  typeset,
                  approved,
                ),
                pluginWrote,
              )
            }
            ask={ask}
          />
        );
      case "plugin":
        return (
          <PluginCard
            summary={summary}
            load={loadPlugins}
            run={(name, approved) =>
              track(
                "plugin",
                name,
                runPlugin(name, aiDrafts, approved),
                pluginWrote,
              )
            }
            ask={ask}
          />
        );
      case "provenance":
        return (
          <ProvenanceCard
            summary={summary}
            notesVersion={notesVersion ?? 0}
            load={loadProvenance}
            write={() => track("provenance", "AIの出自", writeProvenance())}
          />
        );
    }
  };
  const retakes = sheet?.retakes?.changed ?? 0;

  return (
    <div className="export-screen-body">
      <main className="export-main" aria-label="書き出す形">
        <header className="work-head export-head">
          <h1 className="h1">出力</h1>
          <span className="t-small t-3">
            書き出し先 <span className="mono">export/</span>
          </span>
          <span className="grow" />
          <label className="check">
            <input
              type="checkbox"
              checked={aiDrafts}
              onChange={(e) => {
                const checked = e.target.checked;
                setAiDrafts(checked);
                if (!checked) setBaseline(false);
              }}
            />
            AI下書き（status: ai-draft）のシーンを含める
          </label>
        </header>
        <div className="export-scroll">
          {(["handoff", "other"] as const).map((group) => (
            <section
              key={group}
              className="export-group"
              aria-label={GROUP_LABEL[group]}
            >
              <h2 className="h2">{GROUP_LABEL[group]}</h2>
              <div className="export-tiles">
                {tilesOf(group).map((t) => (
                  <button
                    key={t.id}
                    type="button"
                    className={
                      t.id === kind
                        ? "card export-tile is-selected"
                        : "card export-tile"
                    }
                    aria-pressed={t.id === kind}
                    onClick={() => {
                      setKind(t.id);
                      onShowPanel();
                    }}
                  >
                    <span className="export-tile-title">
                      <span className="card-title">{t.title}</span>
                      <span className="t-caption t-3">{t.format}</span>
                    </span>
                    <span className="t-small t-2">{t.desc}</span>
                    <span className="export-tile-foot t-caption t-3">
                      {tileFoot(lastByTile.get(t.id))}
                      {t.id === "script" && retakes > 0 && (
                        <span className="tag tag-warn">
                          再収録の候補 {retakes}行
                        </span>
                      )}
                      {t.id === kind && (
                        <span className="export-tile-here">右で設定</span>
                      )}
                    </span>
                  </button>
                ))}
              </div>
            </section>
          ))}
          {kind === "script" && (
            <section className="export-preview" aria-label="台本の内容">
              <div className="export-preview-head">
                <h2 className="h2">収録の台本の内容</h2>
                {sheet !== null && (
                  <span className="t-caption t-3">
                    {previewRows.length === sheet.rows.length
                      ? `全 ${sheet.rows.length}行`
                      : `絞り込み後 ${previewRows.length} / 全 ${sheet.rows.length}行`}
                  </span>
                )}
              </div>
              {sheet === null ? (
                <p className="placeholder">台本を作っています…</p>
              ) : previewRows.length === 0 ? (
                <p className="placeholder">
                  {sheet.rows.length === 0
                    ? "台詞がありません。"
                    : "絞り込み条件に一致する台詞がありません。"}
                </p>
              ) : (
                <div className="bible-table-wrap export-table-wrap">
                  <table className="bible-table export-table">
                    <thead>
                      <tr>
                        {COLUMNS.map((c) => (
                          <th key={c}>{c}</th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {previewRowKeys.map(([key, r]) => (
                        <tr key={key}>
                          <td className="mono">{r.line_id}</td>
                          <td>{r.scene}</td>
                          <td>{r.character}</td>
                          <td className="export-text">{r.text}</td>
                          <td className="export-text">{r.narration}</td>
                          <td className="mono">
                            <span className="export-voice-cell">
                              {r.voice_file != null &&
                                r.voice_file !== "" &&
                                assetUrl !== undefined && (
                                  <button
                                    type="button"
                                    className="btn btn-sm export-voice-btn"
                                    aria-label={
                                      playingVoiceKey === key
                                        ? `${r.voice} を停止`
                                        : `${r.voice} を再生`
                                    }
                                    aria-pressed={playingVoiceKey === key}
                                    onClick={() =>
                                      toggleVoiceRow(key, r.voice_file ?? "")
                                    }
                                  >
                                    {playingVoiceKey === key ? "■" : "▶"}
                                  </button>
                                )}
                              <span>{r.voice}</span>
                            </span>
                          </td>
                          <td>{r.note}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </section>
          )}
        </div>
      </main>
      <PanelResizeHandle />
      <aside className="export-side ctx-column" aria-label="選んだ形の設定">
        <PanelWidthBar />
        {EXPORT_TILES.map((t) => (
          <div key={t.id} className="export-slot" hidden={t.id !== kind}>
            {cardOf(t.id)}
          </div>
        ))}
      </aside>
    </div>
  );
}

/** 時刻（時:分）。 */
function clockText(d: Date): string {
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}
