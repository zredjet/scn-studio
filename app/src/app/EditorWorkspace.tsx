// 本文画面（左：シーン一覧・中央：モード帯／競合帯／エディタ・右：文脈パネル）。

import type { FindingRecord } from "../ai/model.ts";
import type {
  AssistData,
  EditorSettings,
  IrDiagnostic,
  MergeChoice,
  SceneInfo,
  SceneSummary,
  ViewMode,
} from "../core/types.ts";
import { ConflictBar } from "../editor/ConflictBar.tsx";
import {
  type Analysis,
  Editor,
  type Focus,
  type Replace,
} from "../editor/Editor.tsx";
import { LineBreakBar } from "../editor/LineBreakBar.tsx";
import { MergePanel } from "../editor/MergePanel.tsx";
import { ModeBar } from "../editor/ModeBar.tsx";
import type { Definition } from "../editor/navigate.ts";
import type { FindSpec, FoundAll } from "../editor/projectSearch.ts";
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
}

export function EditorWorkspace({
  visible,
  project,
  openSeq,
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
}: EditorWorkspaceProps) {
  return (
    <section className="screen text-screen" hidden={!visible} aria-label="本文">
      {!viewPrefs.focus && (
        <SceneList
          files={project.files}
          scenes={project.summary.scenes}
          chapters={project.summary.chapters}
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
            onIdle={onIdle}
            onComposingChange={onComposingChange}
            onDirty={onDirty}
            onSave={onSave}
            onReplaceSkipped={onReplaceSkipped}
            onToggleView={onToggleView}
            assist={assist}
            editorSettings={editorSettings}
            onCursor={onCursor}
            onDefinition={onDefinition}
            onQuickOpen={onQuickOpen}
            onPlayHere={onPlayHere}
            onRename={(file, offset, text) => void onRename(file, offset, text)}
            typewriter={viewPrefs.typewriter}
            aiLines={aiLineMap}
            aiFindings={findingMap}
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
        />
      )}
    </section>
  );
}
