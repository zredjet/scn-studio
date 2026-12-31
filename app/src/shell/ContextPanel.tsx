// 文脈パネル（docs/ui/mockups/02-editor.html の「シーン情報」）：今のシーンの登場キャラ（一人称と口調メモ）、
// 読み書きした変数、使った素材と、このファイルの問題、今のシーンの AI の指摘（T3-7）。データはコアの
// assist::scene_info（T1-8、D047）。検索の欄で「すべての章」を探している間は、検索の結果（モック 02b。T4-22）。

import {
  type KeyboardEvent,
  type RefObject,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  type FindingFixAi,
  FindingFixDrawer,
} from "../ai/FindingFixDrawer.tsx";
import { optionsForAiFinding } from "../ai/findingFix.ts";
import {
  type FindingRecord,
  SEVERITY_LABEL,
  type StubDraftSnapshot,
} from "../ai/model.ts";
import type { FieldOrigin } from "../bible/origin.ts";
import { CheckList } from "../check/CheckList.tsx";
import type {
  AssistData,
  Bracket,
  CommentsData,
  FileChange,
  IrDiagnostic,
  PriorLineProvenance,
  SceneInfo,
  SceneSummary,
} from "../core/types.ts";
import type {
  EditorInlineEdit,
  EditorSelectionSnapshot,
} from "../editor/Editor.tsx";
import {
  type EditorAiAdapter,
  EditorAiPanel,
} from "../editor/EditorAiPanel.tsx";
import {
  type CommentDraftEntry,
  LineNotesPanel,
  type TranslationDraftEntry,
} from "../editor/LineNotesPanel.tsx";
import { MiniStage } from "../editor/MiniStage.tsx";
import { collectSceneComments } from "../editor/production.ts";
import {
  type FoundAll,
  type FoundMatch,
  sceneAt,
} from "../editor/projectSearch.ts";
import { Icon } from "./icons.tsx";
import {
  PanelLayoutContext,
  PanelResizeHandle,
  PanelWidthBar,
} from "./PanelLayoutContext.tsx";

interface Props {
  /** すべての章の検索の結果（探していなければ null。T4-22）。 */
  readonly found: FoundAll | null;
  /** 検索の結果の一致へ移る。 */
  readonly onOpenFound: (match: FoundMatch) => void;
  /** 検索の結果を閉じる。 */
  readonly onCloseFound: () => void;
  readonly scene: SceneInfo | null;
  readonly diagnostics: readonly IrDiagnostic[];
  readonly files: readonly string[];
  /** ファイルの今の内容とシーン（問題に行の番号とシーンを添える。T4-13、U17）。 */
  readonly textOf: (file: string) => string | undefined;
  readonly scenes: readonly SceneSummary[];
  readonly onSelectDiagnostic: (d: IrDiagnostic) => void;
  /** 未登録の話者を設定DBの画面で登録する。 */
  readonly onRegister: (name: string) => void;
  /** キャラクターを設定DBの画面で開く。 */
  readonly onOpenCharacter: (id: string) => void;
  /** 今のシーンの AI の指摘（T3-7）。 */
  readonly findings: readonly FindingRecord[];
  /** 指摘の行へ移る。 */
  readonly onGoToFinding: (record: FindingRecord) => void;
  /** 指摘を閉じる（一覧と行のマークから消す）。 */
  readonly onDismissFinding: (id: string) => void;
  /** T5-07：本文右パネルの 1 クリック AI 支援。 */
  readonly visible?: boolean;
  readonly currentFile?: string | null;
  readonly currentSceneSummary?: SceneSummary | null;
  readonly selection?: EditorSelectionSnapshot | null;
  readonly editorAi?: EditorAiAdapter;
  readonly onApplyInlineEdit?: (
    edit: Omit<EditorInlineEdit, "seq" | "openSeq">,
  ) => void;
  readonly onRememberSelection?: (
    reqKey: string,
    snap: EditorSelectionSnapshot,
  ) => void;
  readonly getSelectionSnapshot?: (
    reqKey: string,
  ) => EditorSelectionSnapshot | null;
  readonly appliedInlineKeys?: ReadonlySet<string>;
  readonly inlineFeedback?: {
    readonly ok: boolean;
    readonly message: string;
  } | null;
  readonly onSetInlineFeedback?: (
    feedback: { readonly ok: boolean; readonly message: string } | null,
  ) => void;
  /** Wave 1：指摘カードからの 1 クリック修正ドロワー・スタブ下書きリファイン安全置換。 */
  readonly findingFix?: FindingFixAi;
  readonly composing?: boolean;
  readonly stubSnapshots?: ReadonlyMap<string, StubDraftSnapshot>;
  readonly onReplaceDraft?: (
    scene: string,
    body: readonly string[],
    task: string,
    model: string,
  ) => Promise<{
    readonly ok: boolean;
    readonly message: string;
    readonly changes: readonly FileChange[];
    readonly priorLineProvenance: readonly PriorLineProvenance[];
    readonly beforeSnapshot?: StubDraftSnapshot;
  }>;
  readonly onUndoStoryChanges?: (
    changes: readonly FileChange[],
    priorLineProvenance?: readonly PriorLineProvenance[],
    priorFieldProvenance?: undefined,
    undoOpts?: {
      readonly restoreStubSnapshot?: StubDraftSnapshot;
    },
  ) => Promise<string | null>;
  /** T5-10：エディタ連動ミニライブステージ用。 */
  readonly miniStage?: {
    readonly openSeq: number;
    readonly settingsVersion: number;
    readonly savedVersion?: number;
    readonly text: string;
    readonly cursorUtf16: number;
    readonly composing: boolean;
    readonly brackets: readonly Bracket[];
    readonly characters: AssistData["characters"];
    readonly onPlayHere: () => void;
  };
  /** T5-15：行メモ・多言語翻訳・収録ボイス再生タブ用。 */
  readonly lineNotes?: {
    readonly sessionId?: number | null;
    readonly openSeq: number;
    readonly notesVersion: number;
    readonly savedVersion: number;
    readonly text: string;
    readonly cursorUtf16: number;
    readonly brackets: readonly Bracket[];
    readonly characters: AssistData["characters"];
    readonly commentsData: CommentsData;
    readonly aiFieldMap?: ReadonlyMap<string, FieldOrigin>;
    readonly onCommentsUpdated: (next: CommentsData) => void;
    readonly onNotesMutated?: () => void;
    readonly onOpenAiProduction?: (req: {
      readonly task: "translate_scene" | "acting_notes";
      readonly scene: string | null;
      readonly lang?: string | null;
    }) => void;
    readonly commentDraftsRef?: RefObject<Map<string, CommentDraftEntry>>;
    readonly translationDraftsRef?: RefObject<
      Map<string, TranslationDraftEntry>
    >;
    readonly stopVoiceRef?: RefObject<(() => void) | null>;
    readonly onGoTo: (file: string, byteOffset: number) => void;
  };
}

const ASSET_KIND = {
  background: "背景",
  expression: "立ち絵",
  bgm: "BGM",
  se: "SE",
} as const;

/** 変数の使い方（このシーンでの回数）。 */
function usage(reads: number, writes: number): string {
  const parts: string[] = [];
  if (writes > 0) parts.push(`書き ${writes}`);
  if (reads > 0) parts.push(`読み ${reads}`);
  return parts.join(" · ");
}

export function ContextPanel({
  found,
  onOpenFound,
  onCloseFound,
  scene,
  diagnostics,
  files,
  textOf,
  scenes,
  onSelectDiagnostic,
  onRegister,
  onOpenCharacter,
  findings,
  onGoToFinding,
  onDismissFinding,
  currentFile = null,
  currentSceneSummary = null,
  selection = null,
  editorAi,
  onApplyInlineEdit,
  visible = true,
  onRememberSelection,
  getSelectionSnapshot,
  appliedInlineKeys,
  inlineFeedback = null,
  onSetInlineFeedback,
  findingFix,
  composing = false,
  stubSnapshots,
  onReplaceDraft,
  onUndoStoryChanges,
  miniStage,
  lineNotes,
}: Props) {
  const [tab, setTab] = useState<"scene" | "notes" | "ai">("scene");
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const layout = useContext(PanelLayoutContext);
  const prevAiFocusRef = useRef((layout?.aiFocus ?? false) && visible);

  // 本文画面が表示されているときに AI フォーカス（⌥⌘A）を有効化したら自動で「AI 支援」タブを開く（T5-07）。
  // 全章検索結果が開いている場合は閉じて AI 支援パネルが見えるようにする。
  useEffect(() => {
    const now = (layout?.aiFocus ?? false) && visible;
    if (now && !prevAiFocusRef.current && editorAi !== undefined) {
      setTab("ai");
      if (found !== null) onCloseFound();
    }
    prevAiFocusRef.current = now;
  }, [layout?.aiFocus, visible, editorAi, found, onCloseFound]);

  const tabOrder: readonly ("scene" | "notes" | "ai")[] = [
    "scene",
    ...(lineNotes !== undefined ? (["notes"] as const) : []),
    ...(editorAi !== undefined ? (["ai"] as const) : []),
  ];
  tabRefs.current.length = tabOrder.length;

  const onTabKeyDown = (
    event: KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => {
    let next = index;
    if (event.key === "ArrowRight") {
      next = (index + 1) % tabOrder.length;
    } else if (event.key === "ArrowLeft") {
      next = (index - 1 + tabOrder.length) % tabOrder.length;
    } else if (event.key === "Home") {
      next = 0;
    } else if (event.key === "End") {
      next = tabOrder.length - 1;
    } else {
      return;
    }
    event.preventDefault();
    const target = tabOrder[next];
    if (target !== undefined) setTab(target);
    tabRefs.current[next]?.focus();
  };

  // 素材は種類ごとに1行にまとめる（立ち絵は「灯/笑顔・灯/真顔」）。カタログに無いものは仮素材。
  const assets = new Map<string, { name: string; registered: boolean }[]>();
  for (const a of scene?.assets ?? []) {
    const name = a.character === null ? a.name : `${a.character}/${a.name}`;
    const kind = ASSET_KIND[a.kind];
    assets.set(kind, [
      ...(assets.get(kind) ?? []),
      { name, registered: a.registered },
    ]);
  }

  const sceneCommentCount = useMemo(
    () =>
      lineNotes === undefined
        ? 0
        : collectSceneComments(
            lineNotes.text,
            currentSceneSummary,
            lineNotes.commentsData.comments,
          ).length,
    [lineNotes, currentSceneSummary],
  );

  if (found !== null) {
    return (
      <FoundList
        found={found}
        scenes={scenes}
        onOpen={onOpenFound}
        onClose={onCloseFound}
      />
    );
  }

  const activeTab: "scene" | "notes" | "ai" =
    tab === "ai" && editorAi !== undefined
      ? "ai"
      : tab === "notes" && lineNotes !== undefined
        ? "notes"
        : "scene";
  const sceneBody = (
    <>
      {miniStage !== undefined && currentFile !== null && (
        <MiniStage
          visible={visible && activeTab === "scene"}
          openSeq={miniStage.openSeq}
          settingsVersion={miniStage.settingsVersion}
          savedVersion={miniStage.savedVersion ?? 0}
          currentFile={currentFile}
          sceneId={currentSceneSummary?.id ?? scene?.scene ?? null}
          text={miniStage.text}
          cursorUtf16={miniStage.cursorUtf16}
          composing={miniStage.composing}
          brackets={miniStage.brackets}
          characters={miniStage.characters}
          onPlayHere={miniStage.onPlayHere}
        />
      )}
      {scene !== null && (
        <>
          <section className="section" aria-label="登場キャラ">
            <h3 className="h-label">登場キャラ</h3>
            {scene.characters.length === 0 && (
              <p className="empty">このシーンには出ていません。</p>
            )}
            {scene.characters.map((c) => (
              <div key={c.id} className="card character-card">
                <div className="character-head">
                  <span className="character-initial" aria-hidden="true">
                    {[...c.name][0] ?? ""}
                  </span>
                  <div className="character-name">
                    <strong>{c.name}</strong>
                    <span className="t-caption t-3">
                      {c.id} · このシーンの台詞 {c.lines}行
                    </span>
                  </div>
                  <button
                    type="button"
                    className="btn btn-link btn-sm"
                    title="設定DBで開く"
                    onClick={() => onOpenCharacter(c.id)}
                  >
                    設定
                  </button>
                </div>
                {(c.first_person !== null || c.speech !== null) && (
                  <dl className="kv">
                    {c.first_person !== null && (
                      <>
                        <dt>一人称</dt>
                        <dd>{c.first_person}</dd>
                      </>
                    )}
                    {c.speech !== null && (
                      <>
                        <dt>口調</dt>
                        <dd>{c.speech}</dd>
                      </>
                    )}
                  </dl>
                )}
              </div>
            ))}
          </section>
          <section className="section" aria-label="変数">
            <h3 className="h-label">変数</h3>
            {scene.variables.length === 0 ? (
              <p className="empty">読み書きしていません。</p>
            ) : (
              <ul className="context-rows">
                {scene.variables.map((v) => (
                  <li key={v.key}>
                    <span className="mono context-var">{v.key}</span>
                    {v.type === null && (
                      <span className="tag tag-warn">宣言なし</span>
                    )}
                    <span className="context-right">
                      {usage(v.reads, v.writes)}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </section>
          <section className="section" aria-label="素材">
            <h3 className="h-label">素材</h3>
            {assets.size === 0 ? (
              <p className="empty">使っていません。</p>
            ) : (
              <dl className="kv">
                {[...assets].map(([kind, list]) => (
                  <div key={kind} className="kv-row">
                    <dt>{kind}</dt>
                    <dd>
                      {list.map((a, i) => (
                        <span key={a.name}>
                          {i > 0 && "・"}
                          {a.name}
                          {!a.registered && (
                            <span className="tag tag-ph context-ph">
                              仮素材
                            </span>
                          )}
                        </span>
                      ))}
                    </dd>
                  </div>
                ))}
              </dl>
            )}
          </section>
        </>
      )}
      <div className="section context-problems">
        <CheckList
          heading={scene === null ? "このファイルの問題" : "このシーンの問題"}
          diagnostics={diagnostics}
          files={files}
          onSelect={onSelectDiagnostic}
          onRegister={onRegister}
          textOf={textOf}
          scenes={scenes}
        />
      </div>
      {findings.length > 0 && (
        <section className="section context-ai-findings" aria-label="AIの指摘">
          <h3 className="h-label">AIの指摘</h3>
          {findings.map((r) => (
            <div key={r.id} className="ai-finding-card">
              <span className="ai-finding-source">
                {r.taskName} · {r.source}
              </span>
              <span>
                <span className={`ai-severity ${r.finding.severity}`}>
                  {SEVERITY_LABEL[r.finding.severity]}
                </span>
                {r.finding.line !== null && (
                  <span className="context-mono"> ^{r.finding.line} </span>
                )}
                {r.finding.message}
                {r.finding.unresolved && (
                  <span className="context-faint">（行が見つかりません）</span>
                )}
              </span>
              <div className="ai-finding-actions">
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={r.finding.file === null || r.finding.span === null}
                  onClick={() => onGoToFinding(r)}
                >
                  行へ移動
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => onDismissFinding(r.id)}
                >
                  閉じる
                </button>
              </div>
              {findingFix !== undefined &&
                (() => {
                  const fixPlan = optionsForAiFinding({
                    task: r.task,
                    finding: r.finding,
                    sceneSummary: currentSceneSummary,
                  });
                  return (
                    <FindingFixDrawer
                      findingKey={`ctx:${r.id}`}
                      originKind="finding_fix"
                      options={fixPlan.options}
                      blockedReason={fixPlan.blockedReason}
                      fixAi={findingFix}
                    />
                  );
                })()}
            </div>
          ))}
        </section>
      )}
    </>
  );

  return (
    <>
      <PanelResizeHandle />
      <aside
        className="context-panel ctx-column"
        aria-label={
          activeTab === "ai"
            ? "本文AI支援"
            : activeTab === "notes"
              ? "行メモと多言語翻訳"
              : "このシーン"
        }
      >
        <PanelWidthBar />
        {tabOrder.length > 1 ? (
          <div
            className="bible-right-tabs"
            role="tablist"
            aria-label="右パネルの表示切替"
          >
            {tabOrder.map((id, idx) => (
              <button
                key={id}
                ref={(el) => {
                  tabRefs.current[idx] = el;
                }}
                id={`editor-right-tab-${id}`}
                type="button"
                role="tab"
                className="bible-right-tab"
                aria-selected={activeTab === id}
                aria-controls={`editor-right-panel-${id}`}
                tabIndex={activeTab === id ? 0 : -1}
                onClick={() => setTab(id)}
                onKeyDown={(e) => onTabKeyDown(e, idx)}
              >
                {id === "scene"
                  ? scene === null
                    ? "このファイル"
                    : "このシーン"
                  : id === "notes"
                    ? `メモ・翻訳${sceneCommentCount > 0 ? `（${sceneCommentCount}）` : ""}`
                    : `AI 支援${findings.length > 0 ? `（${findings.length}）` : ""}`}
              </button>
            ))}
          </div>
        ) : (
          <div className="panel-head">
            <h2 className="h-label">
              {scene === null ? "このファイル" : "このシーン"}
            </h2>
          </div>
        )}
        {tabOrder.length > 1 ? (
          <>
            <div
              id="editor-right-panel-scene"
              role="tabpanel"
              aria-labelledby="editor-right-tab-scene"
              hidden={activeTab !== "scene"}
            >
              {activeTab === "scene" && sceneBody}
            </div>
            {lineNotes !== undefined && (
              <div
                id="editor-right-panel-notes"
                role="tabpanel"
                aria-labelledby="editor-right-tab-notes"
                hidden={activeTab !== "notes"}
              >
                {activeTab === "notes" && (
                  <LineNotesPanel
                    visible={visible && activeTab === "notes"}
                    sessionId={lineNotes.sessionId}
                    openSeq={lineNotes.openSeq}
                    notesVersion={lineNotes.notesVersion}
                    savedVersion={lineNotes.savedVersion}
                    currentFile={currentFile}
                    currentSceneSummary={currentSceneSummary}
                    text={lineNotes.text}
                    cursorUtf16={lineNotes.cursorUtf16}
                    brackets={lineNotes.brackets}
                    characters={lineNotes.characters}
                    commentsData={lineNotes.commentsData}
                    aiFieldMap={lineNotes.aiFieldMap}
                    onCommentsUpdated={lineNotes.onCommentsUpdated}
                    onNotesMutated={lineNotes.onNotesMutated}
                    onOpenAiProduction={lineNotes.onOpenAiProduction}
                    commentDraftsRef={lineNotes.commentDraftsRef}
                    translationDraftsRef={lineNotes.translationDraftsRef}
                    stopVoiceRef={lineNotes.stopVoiceRef}
                    onGoTo={lineNotes.onGoTo}
                  />
                )}
              </div>
            )}
            {editorAi !== undefined && onApplyInlineEdit !== undefined && (
              <div
                id="editor-right-panel-ai"
                role="tabpanel"
                aria-labelledby="editor-right-tab-ai"
                hidden={activeTab !== "ai"}
              >
                {activeTab === "ai" && (
                  <EditorAiPanel
                    currentFile={currentFile}
                    currentScene={currentSceneSummary}
                    selection={selection}
                    findings={findings}
                    onGoToFinding={onGoToFinding}
                    onDismissFinding={onDismissFinding}
                    ai={editorAi}
                    onApplyInlineEdit={onApplyInlineEdit}
                    onRememberSelection={onRememberSelection}
                    getSelectionSnapshot={getSelectionSnapshot}
                    appliedKeys={appliedInlineKeys}
                    editFeedback={inlineFeedback}
                    onSetEditFeedback={onSetInlineFeedback}
                    findingFix={findingFix}
                    composing={composing}
                    stubSnapshots={stubSnapshots}
                    onReplaceDraft={onReplaceDraft}
                    onUndoStoryChanges={onUndoStoryChanges}
                  />
                )}
              </div>
            )}
          </>
        ) : (
          sceneBody
        )}
      </aside>
    </>
  );
}

/** すべての章の検索の結果（章ごとに、行・シーン・前後の文字）。 */
function FoundList({
  found,
  scenes,
  onOpen,
  onClose,
}: {
  readonly found: FoundAll;
  readonly scenes: readonly SceneSummary[];
  readonly onOpen: (match: FoundMatch) => void;
  readonly onClose: () => void;
}) {
  return (
    <>
      <PanelResizeHandle />
      <aside className="context-panel ctx-column" aria-label="検索の結果">
        <PanelWidthBar />
        <div className="panel-head">
          <h2 className="h-label">検索の結果</h2>
          <span className="t-caption t-3">
            {found.capped ? `${found.total}+` : found.total}件 ·{" "}
            {found.files.length}章
          </span>
          <button
            type="button"
            className="btn btn-icon"
            aria-label="検索の結果を閉じる"
            title="検索の結果を閉じる"
            onClick={onClose}
          >
            <Icon name="close" size={14} />
          </button>
        </div>
        {found.invalid && (
          <p className="empty found-note">正規表現が正しくありません。</p>
        )}
        {!found.invalid && found.total === 0 && (
          <p className="empty found-note">見つかりません。</p>
        )}
        {found.files.map((f) => (
          <section key={f.file} className="found-file" aria-label={f.file}>
            <h3 className="menu-label">
              {f.file.replace(/^story\//, "")}
              <span className="found-count">{f.matches.length}</span>
            </h3>
            {f.matches.map((m) => (
              <button
                key={`${m.start}`}
                type="button"
                className="lrow found-row"
                onClick={() => onOpen(m)}
              >
                <span className="found-place">
                  <span className="id">{m.line}行</span>
                  <span className="id">{sceneAt(scenes, m)?.id ?? ""}</span>
                </span>
                <span className="found-text t-small">
                  {m.before}
                  <mark>{m.match}</mark>
                  {m.after}
                </span>
              </button>
            ))}
          </section>
        ))}
        {found.capped && (
          <p className="empty found-note">
            多いので、ここまでで探すのをやめました。言葉を足して絞ってください。
          </p>
        )}
      </aside>
    </>
  );
}
