// 本文画面（左：シーン一覧・中央：モードバー／競合バナー／エディタ・右：文脈パネル）。

import {
  type RefObject,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { FindingFixAi } from "../ai/FindingFixDrawer.tsx";
import type { FindingRecord, StubDraftSnapshot } from "../ai/model.ts";
import type { FieldOrigin } from "../bible/origin.ts";
import type {
  AssistData,
  CommentsData,
  EditorSettings,
  FileChange,
  IrDiagnostic,
  LineComment,
  MergeChoice,
  PriorLineProvenance,
  SceneInfo,
  SceneSummary,
  ViewMode,
} from "../core/types.ts";
import { ConflictBar } from "../editor/ConflictBar.tsx";
import {
  type Analysis,
  Editor,
  type EditorInlineEdit,
  type EditorSelectionSnapshot,
  type Focus,
  type Replace,
} from "../editor/Editor.tsx";
import type { EditorAiAdapter } from "../editor/EditorAiPanel.tsx";
import { LineBreakBar } from "../editor/LineBreakBar.tsx";
import type {
  CommentDraftEntry,
  TranslationDraftEntry,
} from "../editor/LineNotesPanel.tsx";
import { MergePanel } from "../editor/MergePanel.tsx";
import { ModeBar } from "../editor/ModeBar.tsx";
import type { Definition } from "../editor/navigate.ts";
import type { FindSpec, FoundAll } from "../editor/projectSearch.ts";
import { HistoryModal } from "../history/HistoryModal.tsx";
import { outlineRows, sceneDiagnostics } from "../scenes/list.ts";
import { SceneList } from "../scenes/SceneList.tsx";
import { ContextPanel } from "../shell/ContextPanel.tsx";
import type { ViewPrefs } from "../shell/viewPrefs.ts";
import type { Conflict, ProjectView } from "./helpers.ts";
import type { MergeSession } from "./useWorkspaceSession.ts";

export interface EditorWorkspaceProps {
  readonly visible: boolean;
  readonly project: ProjectView;
  readonly openSeq: number;
  readonly settingsVersion: number;
  readonly savedVersion?: number;
  readonly notesVersion?: number;
  readonly commentsData?: CommentsData;
  readonly aiFieldMap?: ReadonlyMap<string, FieldOrigin>;
  readonly onCommentsUpdated?: (next: CommentsData) => void;
  readonly onNotesMutated?: () => void;
  readonly onOpenAiProduction?: (req: {
    readonly task: "translate_scene" | "acting_notes";
    readonly scene: string | null;
    readonly lang?: string | null;
  }) => void;
  readonly stopVoiceRef?: RefObject<(() => void) | null>;
  readonly currentFile: string | null;
  readonly currentText: string;
  readonly savedText: string;
  readonly currentScene: string | null;
  readonly currentSceneSummary: SceneSummary | undefined;
  readonly scene: SceneInfo | null;
  readonly mode: ViewMode;
  readonly titles: ReadonlyMap<string, string>;
  readonly analysis: Analysis | null;
  readonly focus: Focus | null;
  readonly replace: Replace | null;
  readonly dirty: ReadonlySet<string>;
  readonly conflict: Conflict | undefined;
  readonly merge: MergeSession | null;
  readonly mixedLineBreak: "\n" | "\r\n" | null;
  readonly allDiagnostics: readonly IrDiagnostic[];
  readonly assist: AssistData | null;
  readonly editorSettings: EditorSettings;
  readonly viewPrefs: ViewPrefs;
  readonly saveRequest: number;
  readonly openSearch: number;
  readonly editorFind?: {
    readonly body: {
      readonly ranges: readonly (readonly [number, number])[];
      readonly source: string;
    } | null;
    readonly scene: {
      readonly start: number;
      readonly end: number;
      readonly source: string;
    } | null;
    readonly onFindAll: (spec: FindSpec | null) => void;
    readonly onNeedRanges: () => void;
    readonly onClosed: () => void;
  };
  readonly found: FoundAll | null;
  readonly aiLineMap: ReadonlyMap<string, string>;
  readonly findingMap: ReadonlyMap<string, string>;
  readonly sceneFindings: readonly FindingRecord[];
  readonly previewMarker: {
    readonly file: string;
    readonly offset: number;
  } | null;
  readonly textOfBuffer: (file: string) => string | undefined;
  readonly onSelectScene: (scene: SceneSummary) => void;
  readonly onGoTo: (file: string, offset: number | null) => void;
  readonly onAddChapter: (name: string) => Promise<string | null>;
  readonly onRenameChapter: (
    file: string,
    name: string,
  ) => Promise<string | null>;
  readonly onDeleteChapter: (file: string) => Promise<void>;
  readonly onSelectMode: (file: string, mode: ViewMode) => void;
  readonly onOpenSearch: () => void;
  readonly onUpdateViewPrefs: (change: (prefs: ViewPrefs) => ViewPrefs) => void;
  readonly onResolveConflict: (file: string, reload: boolean) => Promise<void>;
  readonly onStartMerge: (file: string) => Promise<void>;
  readonly onFinishMerge: (choices: readonly MergeChoice[]) => Promise<void>;
  readonly onCancelMerge: () => void;
  readonly onIdle: (file: string, text: string) => Promise<void>;
  readonly onComposingChange: (composing: boolean) => void;
  readonly onDirty: (file: string, dirty: boolean) => void;
  readonly onSave: (file: string, text: string) => Promise<string | null>;
  readonly onReplaceSkipped: (file: string, text: string) => void;
  readonly onToggleView: (file: string) => void;
  readonly onCursor: (file: string, offset: number) => void;
  readonly onDefinition: (definition: Definition) => void;
  readonly onQuickOpen: () => void;
  readonly onPlayHere: (file: string, offset: number) => void;
  readonly onRename: (
    file: string,
    offset: number,
    text: string,
  ) => Promise<void>;
  readonly onCloseFound: () => void;
  readonly onRegister: (name: string) => void;
  readonly onOpenCharacter: (id: string) => void;
  readonly onGoToFinding: (record: FindingRecord) => void;
  readonly onDismissFinding: (id: string) => void;
  /** T5-07：本文右パネルの 1 クリック AI 支援アダプタ。 */
  readonly editorAi?: EditorAiAdapter;
  /** Wave 1：指摘 1 クリック修正ドロワー・スタブ下書きリファイン安全置換（T6-05・T6-06、D103）。 */
  readonly findingFix?: FindingFixAi;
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
}

export function EditorWorkspace({
  visible,
  project,
  openSeq,
  settingsVersion,
  savedVersion = 0,
  notesVersion = 0,
  commentsData,
  aiFieldMap,
  onCommentsUpdated,
  onNotesMutated,
  onOpenAiProduction,
  stopVoiceRef,
  currentFile,
  currentText,
  savedText,
  currentScene,
  currentSceneSummary,
  scene,
  mode,
  titles,
  analysis,
  focus,
  replace,
  dirty,
  conflict,
  merge,
  mixedLineBreak,
  allDiagnostics,
  assist,
  editorSettings,
  viewPrefs,
  saveRequest,
  openSearch,
  editorFind,
  found,
  aiLineMap,
  findingMap,
  sceneFindings,
  previewMarker,
  textOfBuffer,
  onSelectScene,
  onGoTo,
  onAddChapter,
  onRenameChapter,
  onDeleteChapter,
  onSelectMode,
  onOpenSearch,
  onUpdateViewPrefs,
  onResolveConflict,
  onStartMerge,
  onFinishMerge,
  onCancelMerge,
  onIdle,
  onComposingChange,
  onDirty,
  onSave,
  onReplaceSkipped,
  onToggleView,
  onCursor,
  onDefinition,
  onQuickOpen,
  onPlayHere,
  onRename,
  onCloseFound,
  onRegister,
  onOpenCharacter,
  onGoToFinding,
  onDismissFinding,
  editorAi,
  findingFix,
  stubSnapshots,
  onReplaceDraft,
  onUndoStoryChanges,
}: EditorWorkspaceProps) {
  const [selection, setSelection] = useState<EditorSelectionSnapshot | null>(
    null,
  );
  const [composing, setComposing] = useState(false);
  const [liveDoc, setLiveDoc] = useState<{
    readonly file: string;
    readonly text: string;
  } | null>(null);
  const [historyModal, setHistoryModal] = useState<{
    readonly file: string;
    readonly text: string;
  } | null>(null);
  const docReaderRef = useRef<(() => string | null) | null>(null);
  const applyDocumentRef = useRef<
    | ((
        file: string,
        expected: string,
        lines: readonly string[],
      ) =>
        | { readonly ok: true }
        | { readonly ok: false; readonly message: string })
    | null
  >(null);
  const playHereLiveRef = useRef<(() => void) | null>(null);
  const inlineSeqRef = useRef(0);
  const [inlineEdit, setInlineEdit] = useState<EditorInlineEdit | null>(null);
  // タブ切替で EditorAiPanel がアンマウントされても選択スナップショット・反映済みマーク・通知状態を保持する（openSeq で初期化）。
  const selectionByReqRef = useRef<Map<string, EditorSelectionSnapshot>>(
    new Map(),
  );
  // IME 変換中に selection が一時的に null になってもカーソル位置を維持する。
  const lastCursorByFileRef = useRef<Map<string, number>>(new Map());
  if (selection !== null) {
    lastCursorByFileRef.current.set(selection.file, selection.head);
  }
  const effectiveCursorUtf16 =
    selection !== null && selection.file === currentFile
      ? selection.head
      : currentFile !== null
        ? (lastCursorByFileRef.current.get(currentFile) ?? 0)
        : 0;
  // 行メモ・多言語翻訳の未保存下書き（タブ切替・カーソル移動でも失わない）。
  const commentDraftsRef = useRef<Map<string, CommentDraftEntry>>(new Map());
  const translationDraftsRef = useRef<Map<string, TranslationDraftEntry>>(
    new Map(),
  );
  const [appliedInlineKeys, setAppliedInlineKeys] = useState<
    ReadonlySet<string>
  >(() => new Set());
  const [inlineFeedback, setInlineFeedback] = useState<{
    readonly ok: boolean;
    readonly message: string;
  } | null>(null);

  const commentLineMap = useMemo<ReadonlyMap<string, LineComment>>(
    () => new Map(Object.entries(commentsData?.comments ?? {})),
    [commentsData],
  );

  useEffect(() => {
    void openSeq;
    setSelection(null);
    setComposing(false);
    setLiveDoc(null);
    setHistoryModal(null);
    setInlineEdit(null);
    selectionByReqRef.current = new Map();
    lastCursorByFileRef.current = new Map();
    commentDraftsRef.current = new Map();
    translationDraftsRef.current = new Map();
    setAppliedInlineKeys(new Set());
    setInlineFeedback(null);
  }, [openSeq]);

  useEffect(() => {
    void currentFile;
    setComposing(false);
    setLiveDoc(null);
    setHistoryModal(null);
    setInlineFeedback(null);
  }, [currentFile]);

  const handleRememberSelection = useCallback(
    (reqKey: string, snap: EditorSelectionSnapshot) => {
      selectionByReqRef.current.set(reqKey, snap);
    },
    [],
  );

  const handleGetSelectionSnapshot = useCallback(
    (reqKey: string): EditorSelectionSnapshot | null =>
      selectionByReqRef.current.get(reqKey) ?? null,
    [],
  );

  const handleApplyInlineEdit = useCallback(
    (edit: Omit<EditorInlineEdit, "seq" | "openSeq">) => {
      const seq = ++inlineSeqRef.current;
      setInlineEdit({ ...edit, seq, openSeq });
    },
    [openSeq],
  );

  const handleInlineEditResult = useCallback(
    (seq: number, ok: boolean, message: string, appliedKey?: string) => {
      setInlineEdit((cur) => (cur?.seq === seq ? null : cur));
      setInlineFeedback({ ok, message });
      if (ok && appliedKey !== undefined) {
        setAppliedInlineKeys((prev) => {
          if (prev.has(appliedKey)) return prev;
          const next = new Set(prev);
          next.add(appliedKey);
          return next;
        });
      }
    },
    [],
  );

  return (
    <section className="screen text-screen" hidden={!visible} aria-label="本文">
      {!viewPrefs.focus && (
        <SceneList
          files={project.files}
          scenes={project.summary.scenes}
          chapters={project.summary.chapters}
          targetChars={project.summary.target_chars ?? null}
          currentFile={currentFile}
          currentScene={currentScene}
          outline={
            scene === null ||
            scene.scene !== currentScene ||
            currentFile === null
              ? []
              : outlineRows(scene.outline, currentText)
          }
          dirty={dirty}
          onSelectScene={onSelectScene}
          onSelectFile={(file) => onGoTo(file, null)}
          onGoTo={(file, offset) => onGoTo(file, offset)}
          onAddChapter={onAddChapter}
          onRenameChapter={onRenameChapter}
          onDeleteChapter={(file) => void onDeleteChapter(file)}
        />
      )}
      <section
        className={viewPrefs.gothic ? "editor-pane font-gothic" : "editor-pane"}
        aria-label="エディタ"
      >
        {currentFile !== null && (
          <ModeBar
            file={currentFile}
            scene={
              currentSceneSummary === undefined ||
              currentSceneSummary.file !== currentFile
                ? null
                : {
                    id: currentSceneSummary.id,
                    title: currentSceneSummary.title,
                  }
            }
            mode={mode}
            onSelect={(m) => onSelectMode(currentFile, m)}
            onSearch={onOpenSearch}
            onOpenHistory={() => {
              const latestText =
                docReaderRef.current?.() ??
                (liveDoc !== null && liveDoc.file === currentFile
                  ? liveDoc.text
                  : currentText);
              setHistoryModal({ file: currentFile, text: latestText });
            }}
            view={{
              focus: viewPrefs.focus,
              typewriter: viewPrefs.typewriter,
              gothic: viewPrefs.gothic,
              onFocus: () =>
                onUpdateViewPrefs((p) => ({ ...p, focus: !p.focus })),
              onTypewriter: () =>
                onUpdateViewPrefs((p) => ({ ...p, typewriter: !p.typewriter })),
              onGothic: () =>
                onUpdateViewPrefs((p) => ({ ...p, gothic: !p.gothic })),
            }}
          />
        )}
        {currentFile !== null && conflict !== undefined && (
          <ConflictBar
            file={currentFile}
            deleted={conflict.deleted}
            onReload={() => void onResolveConflict(currentFile, true)}
            onKeep={() => void onResolveConflict(currentFile, false)}
            onMerge={() => void onStartMerge(currentFile)}
          />
        )}
        {merge !== null && merge.file === currentFile && (
          <MergePanel
            key={merge.view.token}
            file={merge.file}
            view={merge.view}
            onApply={onFinishMerge}
            onCancel={onCancelMerge}
          />
        )}
        {currentFile !== null && mixedLineBreak !== null && (
          <LineBreakBar lineBreak={mixedLineBreak} />
        )}
        {currentFile !== null ? (
          <Editor
            key={openSeq}
            openSeq={openSeq}
            visible={visible}
            saveRequest={saveRequest}
            file={currentFile}
            text={currentText}
            savedText={savedText}
            brackets={project.brackets}
            viewMode={mode}
            titles={titles}
            analysis={analysis}
            focus={focus}
            replace={replace}
            onIdle={(file, text) => {
              setLiveDoc({ file, text });
              return onIdle(file, text);
            }}
            onComposingChange={(flag) => {
              setComposing(flag);
              onComposingChange(flag);
            }}
            onDirty={onDirty}
            onSave={onSave}
            onReplaceSkipped={onReplaceSkipped}
            onToggleView={onToggleView}
            assist={assist}
            editorSettings={editorSettings}
            onCursor={onCursor}
            onSelection={setSelection}
            inlineEdit={inlineEdit}
            docReaderRef={docReaderRef}
            applyDocumentRef={applyDocumentRef}
            playHereLiveRef={playHereLiveRef}
            onInlineEditResult={handleInlineEditResult}
            onDefinition={onDefinition}
            onQuickOpen={onQuickOpen}
            onPlayHere={onPlayHere}
            onRename={(file, offset, text) => void onRename(file, offset, text)}
            typewriter={viewPrefs.typewriter}
            aiLines={aiLineMap}
            aiFindings={findingMap}
            commentLines={commentLineMap}
            previewLine={previewMarker}
            openSearch={openSearch}
            find={editorFind}
          />
        ) : (
          <p className="placeholder">
            章がありません。左の「＋ 章」で足してください。
          </p>
        )}
      </section>
      {!viewPrefs.focus && (
        <ContextPanel
          found={found}
          onOpenFound={(m) => onGoTo(m.file, m.start)}
          onCloseFound={onCloseFound}
          scene={scene}
          // シーンにいれば、そのシーンの問題だけ（無ければファイルの問題。U13）。
          diagnostics={sceneDiagnostics(
            allDiagnostics,
            project.summary.scenes,
            currentFile,
            scene === null ? null : currentScene,
          )}
          files={project.files}
          textOf={textOfBuffer}
          scenes={project.summary.scenes}
          onSelectDiagnostic={(d) => onGoTo(d.file, d.span[0])}
          onRegister={onRegister}
          onOpenCharacter={onOpenCharacter}
          findings={sceneFindings}
          onGoToFinding={onGoToFinding}
          onDismissFinding={onDismissFinding}
          visible={visible}
          currentFile={currentFile}
          currentSceneSummary={
            currentSceneSummary?.file === currentFile
              ? currentSceneSummary
              : null
          }
          selection={selection}
          editorAi={editorAi}
          onApplyInlineEdit={handleApplyInlineEdit}
          onRememberSelection={handleRememberSelection}
          getSelectionSnapshot={handleGetSelectionSnapshot}
          appliedInlineKeys={appliedInlineKeys}
          inlineFeedback={inlineFeedback}
          onSetInlineFeedback={setInlineFeedback}
          findingFix={findingFix}
          composing={composing}
          stubSnapshots={stubSnapshots}
          onReplaceDraft={onReplaceDraft}
          onUndoStoryChanges={onUndoStoryChanges}
          miniStage={
            currentFile === null
              ? undefined
              : {
                  openSeq,
                  settingsVersion,
                  savedVersion,
                  text:
                    liveDoc !== null && liveDoc.file === currentFile
                      ? liveDoc.text
                      : currentText,
                  cursorUtf16: effectiveCursorUtf16,
                  composing,
                  brackets: project.brackets,
                  characters: assist?.characters ?? [],
                  onPlayHere: () => {
                    if (playHereLiveRef.current !== null) {
                      playHereLiveRef.current();
                      return;
                    }
                    if (!composing) {
                      onPlayHere(
                        currentFile,
                        selection !== null && selection.file === currentFile
                          ? selection.head
                          : 0,
                      );
                    }
                  },
                }
          }
          lineNotes={
            commentsData !== undefined && onCommentsUpdated !== undefined
              ? {
                  sessionId: project.sessionId ?? null,
                  openSeq,
                  notesVersion,
                  savedVersion,
                  text:
                    liveDoc !== null && liveDoc.file === currentFile
                      ? liveDoc.text
                      : currentText,
                  cursorUtf16: effectiveCursorUtf16,
                  brackets: project.brackets,
                  characters: assist?.characters ?? [],
                  commentsData,
                  aiFieldMap,
                  onCommentsUpdated,
                  onNotesMutated,
                  onOpenAiProduction,
                  commentDraftsRef,
                  translationDraftsRef,
                  stopVoiceRef,
                  onGoTo: (file, byteOffset) => onGoTo(file, byteOffset),
                }
              : undefined
          }
        />
      )}
      {historyModal !== null && (
        <HistoryModal
          kind="story"
          file={historyModal.file}
          title={historyModal.file.replace(/^story\//, "")}
          currentText={historyModal.text}
          onApplyLines={(expectedText, lines) =>
            applyDocumentRef.current?.(
              historyModal.file,
              expectedText,
              lines,
            ) ?? {
              ok: false,
              message: "エディタが準備できていません。もう一度お試しください。",
            }
          }
          onClose={() => setHistoryModal(null)}
        />
      )}
    </section>
  );
}
