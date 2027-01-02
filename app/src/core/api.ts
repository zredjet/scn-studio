// コアの呼び出し（Tauriの invoke）と、Tauriの機能（ダイアログ、通知、ウィンドウ）。
// コンポーネントから直接 invoke を呼ばない（.claude/rules/frontend.md）。

import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { emitTo, listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ask, open, save } from "@tauri-apps/plugin-dialog";
import type { PreviewData } from "./ir.ts";
import type {
  AddedChapter,
  AdoptResult,
  AiBatchChangedPayload,
  AiBatchLoadResult,
  AiBatchOptions,
  AiBatchPlan,
  AiBatchProgressPayload,
  AiBatchRunResult,
  AiBatchScope,
  AiBranches,
  AiCliCheck,
  AiComparePrepared,
  AiConnectionChoice,
  AiConnections,
  AiEffort,
  AiEffortOverride,
  AiHistoryDetail,
  AiHistoryList,
  AiHistoryRecordKind,
  AiIdeasAdded,
  AiLines,
  AiModelRole,
  AiModels,
  AiPrepared,
  AiProposal,
  AiProposalFile,
  AiProposalView,
  AiProvider,
  AiRoleStatus,
  AiRunOutcome,
  AiRunProgress,
  AiRunTargetOverride,
  AiTaskInfo,
  AiTestResult,
  AiVia,
  AiWindowContext,
  AiWindowMutation,
  AiWindowNavigate,
  AssetKey,
  AssetKind,
  AssetList,
  AutoEvent,
  AutoResult,
  AutoStages,
  BibleData,
  BibleRestored,
  BibleWritten,
  BranchProposal,
  CachedSummary,
  CatalogWritten,
  CommentAdoptItem,
  CommentAdoptReport,
  CommentsData,
  ConceptData,
  ConceptDraft,
  DefinitionTarget,
  DeletePreview,
  DevSettings,
  DiagnosticFixPlan,
  DraftReplaceResult,
  DraftWriteResult,
  EditorCompletion,
  EntriesDraft,
  EntriesWritten,
  EntriesWrittenResult,
  EntryCreatedResult,
  EntryDraft,
  EntryHistoryDiff,
  EntrySnapshotResult,
  EntryStage,
  EntryUsage,
  FieldAdoptItem,
  FieldDiffItem,
  FieldProposal,
  FieldRestoreItem,
  FieldsWritten,
  FieldsWrittenResult,
  FileChange,
  FileHistory,
  FindingFixHint,
  FlowEdge,
  GraphLevel,
  HistorySourceRef,
  HoverInfo,
  Idea,
  IdeaCandidate,
  ImpactScope,
  IrDiagnostic,
  JsonValue,
  KeptFile,
  LayoutLevel,
  LoadedLayout,
  MergeApplied,
  MergeChoice,
  MergeView,
  MiniStageAssets,
  MovePreview,
  OpenedProject,
  Playthrough,
  PlotDraft,
  PlotEditedResult,
  PlotWriteResult,
  PluginItem,
  PluginRun,
  PreviewRequest,
  PriorFieldProvenance,
  PriorLineProvenance,
  ProjectOverview,
  ProjectSettings,
  ProjectSettingsWritten,
  PromotedWritten,
  Promotion,
  ReadingChoice,
  ReadingResult,
  ReadingTarget,
  RecentProject,
  RefineRequest,
  RelationGraph,
  ReloadedFile,
  RenamePreview,
  RenameSymbol,
  RenameTarget,
  RenameWritten,
  Route,
  RouteStat,
  SavedFile,
  SceneGraphData,
  SceneInfo,
  ScriptExportResult,
  ScriptFilter,
  ScriptFormat,
  ScriptSheet,
  SearchRanges,
  SettingEdit,
  SkeletonScene,
  StoryHistoryDiff,
  StoryWrittenResult,
  StubPlace,
  SummarizeResult,
  Summary,
  SummaryDrift,
  SummaryWriteResult,
  Synopses,
  SynopsisWritten,
  TranslateBatchLoadResult,
  TranslateBatchMarkResult,
  TranslateBatchPlanResponse,
  TranslateBatchProgressPayload,
  TranslateBatchRunResult,
  TranslateBatchScope,
  TranslateMode,
  TranslateProposalResolution,
  TranslationAdoptItem,
  TranslationAdoptReport,
  TranslationFile,
  TranslationStatus,
  TypeEdit,
  TypeSource,
  TypeTemplate,
  VariablesData,
  VariablesWritten,
  ViewMode,
  W406QuickfixMode,
  W406QuickfixResult,
  WorkspaceChanged,
  WritePreview,
} from "./types.ts";

/** 作品フォルダを開く。ファイルの監視も始まる。 */
export function openProject(path: string): Promise<OpenedProject> {
  return invoke<OpenedProject>("open_project", { path });
}

/** 新しい作品フォルダを作って開く（無いフォルダか、空のフォルダに）。 */
export function createProject(path: string): Promise<OpenedProject> {
  return invoke<OpenedProject>("create_project", { path, title: null });
}

/**
 * 保存していない編集中の本文で、プロジェクト全体を解析し直す。表示に必要なデータだけを受け取る。
 * `scene` を渡すと、そのシーンの情報（文脈パネル）も受け取る。
 */
export function parseBuffer(
  file: string,
  text: string,
  scene: string | null = null,
  expectedSessionId?: number | null,
): Promise<{ summary: Summary; scene: SceneInfo | null }> {
  return invoke<{ summary: Summary; scene: SceneInfo | null }>("parse_buffer", {
    file,
    text,
    scene,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** シーンの情報（文脈パネル）。 */
export async function sceneInfo(scene: string): Promise<SceneInfo | null> {
  const result = await invoke<{ scene: SceneInfo | null }>("scene_info", {
    scene,
  });
  return result.scene;
}

// ---- 設定DBと変数（T1-10、D049） ----

/** 設定DBの内容。 */
export function readBible(): Promise<BibleData> {
  return invoke<BibleData>("read_bible");
}

/** エントリの逆引き（無いエントリなら null）。 */
export function entryUsage(path: string): Promise<EntryUsage | null> {
  return invoke<EntryUsage | null>("entry_usage", { path });
}

/**
 * エントリの1つの項目を直す（直したキーの値だけを差し替える）。`seen` は画面が知っているファイルの内容。
 * 外部でその項目も変わっていれば、書かずに衝突になる。
 */
export function setEntryField(
  path: string,
  key: string,
  value: JsonValue,
  seen: string,
  expectedSessionId?: number | null,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("set_entry_field", {
    path,
    key,
    value,
    seen,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** エントリの本文（フロントマターの後ろ）を直す。 */
export function setEntryBody(
  path: string,
  body: string,
  seen: string,
  expectedSessionId?: number | null,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("set_entry_body", {
    path,
    body,
    seen,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** エントリのファイル全体を書く（ソース表示）。`seen` が null なら上書きする。 */
export function writeEntrySource(
  path: string,
  text: string,
  seen: string | null,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("write_entry_source", { path, text, seen });
}

/** エントリを新しく作る（未登録の話者の登録も。D047、D049）。 */
export function createEntry(
  typeId: string,
  id: string,
  name: string,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("create_entry", { typeId, id, name });
}

/**
 * スタブのシーンを足す（フロー図は章の末尾。T2-9。プロット表示の挿入位置は、前のカードの直後か先頭のカードの直前で、
 * ルートは列の値。T4-34）。`aiDraft` は AI のカード案から足すとき（`status: ai-draft`。T4-38）。
 */
export function addStub(
  file: string,
  id: string,
  title: string,
  summary: string | null,
  route: string | null = null,
  place: StubPlace = { kind: "end" },
  aiDraft = false,
): Promise<StoryWrittenResult> {
  return invoke<StoryWrittenResult>("add_stub", {
    file,
    id,
    title,
    summary,
    route,
    place,
    aiDraft,
  });
}

/**
 * シーンのカードの題名と要約を直す（プロット表示。見出しの題名と summary の行だけ。要約を空にすると行を消す。
 * 直さないほうは null。T4-34）。
 */
export function editSceneCard(
  file: string,
  scene: string,
  title: string | null,
  summary: string | null,
  expectedSessionId?: number | null,
): Promise<StoryWrittenResult> {
  return invoke<StoryWrittenResult>("edit_scene_card", {
    file,
    scene,
    title,
    summary,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/**
 * シーンを動かすときに見せるもの（書かない。動かせなければ誤りの文で失敗する）。`setRoute` なら `route` に直す
 * （null は消す。T4-35）。
 */
export function moveScenePreview(
  scene: string,
  file: string,
  place: StubPlace,
  setRoute: boolean,
  route: string | null,
): Promise<MovePreview> {
  return invoke<MovePreview>("move_scene_preview", {
    scene,
    file,
    place,
    setRoute,
    route,
  });
}

/** シーンのブロックを動かす（プロット表示。章をまたいでもよい。T4-35）。 */
export function moveScene(
  scene: string,
  file: string,
  place: StubPlace,
  setRoute: boolean,
  route: string | null,
  expectedSessionId?: number | null,
): Promise<PlotEditedResult> {
  return invoke<PlotEditedResult>("move_scene", {
    scene,
    file,
    place,
    setRoute,
    route,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** スタブを消すときに見せるもの（書かない。T4-35）。 */
export function deleteStubPreview(
  scene: string,
  keepMemo: boolean,
): Promise<DeletePreview> {
  return invoke<DeletePreview>("delete_stub_preview", { scene, keepMemo });
}

/** スタブを消す（メモに残せる。入ってくるジャンプは消さない。T4-35）。 */
export function deleteStub(
  scene: string,
  keepMemo: boolean,
  expectedSessionId?: number | null,
): Promise<PlotEditedResult> {
  return invoke<PlotEditedResult>("delete_stub", {
    scene,
    keepMemo,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** プロット表示や影響修正の操作を取り消す（書いた後のままなら前の内容と出自に戻す。T4-35・T5-05・T6-06）。 */
export function restoreFiles(
  changes: readonly FileChange[],
  priorLineProvenance?: readonly PriorLineProvenance[],
  priorFieldProvenance?: readonly PriorFieldProvenance[],
  expectedSessionId?: number | null,
): Promise<PlotEditedResult> {
  return invoke<PlotEditedResult>("restore_files", {
    changes,
    priorLineProvenance:
      priorLineProvenance !== undefined && priorLineProvenance.length > 0
        ? priorLineProvenance
        : null,
    priorFieldProvenance:
      priorFieldProvenance !== undefined && priorFieldProvenance.length > 0
        ? priorFieldProvenance
        : null,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 章ごとの検索の範囲（本文と行ID。バイト位置。保存していない本文も。作品全体の検索。T4-22）。 */
export function storySearchRanges(): Promise<Record<string, SearchRanges>> {
  return invoke<Record<string, SearchRanges>>("story_search_ranges");
}

/** スタブを足すときに書き込む行（書かない。足せなければ誤りの文で失敗する。T4-20）。 */
export function stubPreview(
  file: string,
  id: string,
  title: string,
  summary: string | null,
  route: string | null = null,
  place: StubPlace = { kind: "end" },
  aiDraft = false,
): Promise<WritePreview> {
  return invoke<WritePreview>("stub_preview", {
    file,
    id,
    title,
    summary,
    route,
    place,
    aiDraft,
  });
}

/** 辺を足すときに書き込む行（書かない。足せなければ誤りの文で失敗する。T4-20）。 */
export function flowEdgePreview(edge: FlowEdge): Promise<WritePreview> {
  return invoke<WritePreview>("flow_edge_preview", { edge });
}

/** フロー図で引いた辺を、本文に書き足す（ジャンプか選択肢）。 */
export function addFlowEdge(edge: FlowEdge): Promise<StoryWrittenResult> {
  return invoke<StoryWrittenResult>("add_flow_edge", { edge });
}

/** カーソル位置（バイト位置）の、名前を変えられるもの（F2。T2-8）。 */
export function symbolAt(
  file: string,
  offset: number,
): Promise<RenameSymbol | null> {
  return invoke<RenameSymbol | null>("symbol_at", { file, offset });
}

/** 名前の変更の見積もり。名前が正しくなければ、誤りの文で失敗する。 */
export function renamePreview(
  target: RenameTarget,
  next: string,
): Promise<RenamePreview> {
  return invoke<RenamePreview>("rename_preview", { target, new: next });
}

/** 名前を変える（変わる本文は保存していない変更ごと書く）。 */
export function applyRename(
  target: RenameTarget,
  next: string,
  expectedSessionId?: number | null,
): Promise<RenameWritten> {
  return invoke<RenameWritten>("apply_rename", {
    target,
    new: next,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 章のファイル名を変える。 */
export function renameChapter(
  file: string,
  name: string,
  expectedSessionId?: number | null,
): Promise<{ file: string; summary: Summary; checks: IrDiagnostic[] }> {
  return invoke<{ file: string; summary: Summary; checks: IrDiagnostic[] }>(
    "rename_chapter",
    { file, name, expectedSessionId: expectedSessionId ?? null },
  );
}

/** 章を消す。 */
export function deleteChapter(
  file: string,
  expectedSessionId?: number | null,
): Promise<{ summary: Summary; checks: IrDiagnostic[] }> {
  return invoke<{ summary: Summary; checks: IrDiagnostic[] }>(
    "delete_chapter",
    { file, expectedSessionId: expectedSessionId ?? null },
  );
}

/** 共通とルートごとの文字数と、読み終えるまでの目安。 */
export function routeStats(): Promise<RouteStat[]> {
  return invoke<RouteStat[]>("route_stats");
}

/**
 * 外部の変更とのマージの結果（T2-7）。`base` は画面が覚えている元（通知の途中の競合で、読み込み直す前の
 * 内容）。null ならコアが知っている元を使う。
 */
export function mergeView(
  file: string,
  base: string | null,
  expectedSessionId?: number | null,
): Promise<MergeView> {
  return invoke<MergeView>("merge_view", {
    file,
    base,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/**
 * マージを適用する（競合ごとに選んだもの）。結果は保存していない変更として開く。`token` は見せたマージの
 * 見分けで、その後に本文か外部の内容が変わっていれば拒否される。
 */
export function applyMerge(
  file: string,
  base: string | null,
  choices: readonly MergeChoice[],
  token: string,
  expectedSessionId?: number | null,
): Promise<MergeApplied> {
  return invoke<MergeApplied>("apply_merge", {
    file,
    base,
    choices,
    token,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 設定ファイルのソース表示の3方向のマージ。競合は `<<<<<<<` のマーカーで囲む。 */
export function mergeSource(
  base: string,
  mine: string,
  theirs: string,
): Promise<{ text: string; conflicts: number }> {
  return invoke<{ text: string; conflicts: number }>("merge_source", {
    base,
    mine,
    theirs,
  });
}

/** アイデアメモの一覧（T2-6）。 */
export function readIdeas(): Promise<Idea[]> {
  return invoke<Idea[]>("read_ideas");
}

/** アイデアメモを新しく作る（`ideas/idea-NNN.md`）。 */
export function createIdea(
  body: string,
  tags: readonly string[],
): Promise<{ file: string; text: string }> {
  return invoke<{ file: string; text: string }>("create_idea", { body, tags });
}

/** アイデアメモを昇格する。`seen` は画面が知っているメモの内容。 */
export function promoteIdea(
  path: string,
  seen: string,
  promotion: Promotion,
): Promise<PromotedWritten> {
  return invoke<PromotedWritten>("promote_idea", { path, seen, promotion });
}

/** あらすじ（`plot/*.md`）と、読み飛ばしたもの（T4-36）。 */
export function readSynopses(): Promise<Synopses> {
  return invoke<Synopses>("read_synopses");
}

/**
 * あらすじの本文を書く（`file` が null なら `route` のあらすじを作る。`seen` は画面が読んだときの内容。外で
 * 変わっていれば書かずに `conflict`。T4-36）。
 */
export function writeSynopsis(
  file: string | null,
  route: string | null,
  seen: string | null,
  body: string,
): Promise<SynopsisWritten> {
  return invoke<SynopsisWritten>("write_synopsis", { file, route, seen, body });
}

/** 企画書の画面の内容。 */
export function readConcept(): Promise<ConceptData> {
  return invoke<ConceptData>("read_concept");
}

/** 企画書をひな形で作る。 */
export function createConcept(): Promise<BibleWritten> {
  return invoke<BibleWritten>("create_concept");
}

/** 型定義のファイルの内容（T2-10）。 */
export function typeText(typeId: string): Promise<string> {
  return invoke<string>("type_text", { typeId });
}

/** 型定義を編集する（項目を足す・直す・動かす・消す）。`seen` は書く前に読んだ内容。 */
export function editType(
  typeId: string,
  edit: TypeEdit,
  seen: string,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("edit_type", { typeId, edit, seen });
}

/** 型を作る（`source` は元にするもの。テンプレートと今ある型は項目ごとコピーする。T4-9）。 */
export function createType(
  typeId: string,
  name: string,
  source: TypeSource,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("create_type", { typeId, name, source });
}

/** 設定DBの型のテンプレート集（T4-9）。 */
export function typeTemplates(): Promise<TypeTemplate[]> {
  return invoke<TypeTemplate[]>("type_templates");
}

/** `project.toml` の、環境設定のページで直せる値（T4-25）。 */
export function projectSettings(): Promise<ProjectSettings> {
  return invoke<ProjectSettings>("project_settings");
}

/** `project.toml` のキーを直す（コメントと並びを残す。正しくない値は書かずに `unsupported`。T4-25）。 */
export function setProjectSettings(
  edits: readonly SettingEdit[],
): Promise<ProjectSettingsWritten> {
  return invoke<ProjectSettingsWritten>("set_project_settings", { edits });
}

/** 変数の宣言の1つの項目を直す（フォーム。T2-10）。`value` が null なら項目を消す。 */
export function setVariableField(
  key: string,
  field: string,
  value: JsonValue,
  seen: string,
): Promise<VariablesWritten> {
  return invoke<VariablesWritten>("set_variable_field", {
    key,
    field,
    value,
    seen,
  });
}

/** 変数を宣言する（フォーム。T2-10）。 */
export function addVariable(
  key: string,
  ty: string,
  values: readonly string[],
): Promise<VariablesWritten> {
  return invoke<VariablesWritten>("add_variable", { key, ty, values });
}

/** 変数の画面の内容。 */
export function readVariables(): Promise<VariablesData> {
  return invoke<VariablesData>("read_variables");
}

/** `variables.yaml` を書く。`seen` が null なら上書きする。 */
export function writeVariables(
  text: string,
  seen: string | null,
): Promise<VariablesWritten> {
  return invoke<VariablesWritten>("write_variables", { text, seen });
}

/**
 * 本文を保存する。行IDの無い行に行IDが付く（D045）。`disk` は、画面が知っているディスクの内容（外部で消されて
 * いれば null）。コアの知っている内容と違えば（外部の変更の通知の途中）、書かずに衝突になる。
 */
export function saveFile(
  file: string,
  text: string,
  disk: string | null,
  expectedSessionId?: number | null,
): Promise<SavedFile> {
  return invoke<SavedFile>("save_file", {
    file,
    text,
    disk,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 外部の変更と衝突したファイルを、外部の内容で読み込み直す。 */
export function reloadFile(
  file: string,
  expectedSessionId?: number | null,
): Promise<ReloadedFile> {
  return invoke<ReloadedFile>("reload_file", {
    file,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/**
 * 外部の変更と衝突したファイルで、自分の変更（`text`）を残す。外部で消されていれば、保存で作り直す。
 * ディスクの内容（外部の内容）を受け取る。
 */
export function keepMine(
  file: string,
  text: string,
  base: string | null = null,
  expectedSessionId?: number | null,
): Promise<KeptFile> {
  return invoke<KeptFile>("keep_mine", {
    file,
    text,
    base,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** `story/` に章を足す（`part1/ch01` のようにフォルダも書ける。無いフォルダは作る）。 */
export function addChapter(name: string): Promise<AddedChapter> {
  return invoke<AddedChapter>("add_chapter", { name });
}

/** 開いている作品フォルダの、ファイルごとの表示（覚えていないファイルは含まない）。 */
export function viewModes(): Promise<Record<string, ViewMode>> {
  return invoke<Record<string, ViewMode>>("view_modes");
}

/** ファイルの表示を覚える（アプリの設定のフォルダに。作品フォルダには書かない。D046）。 */
export function setViewMode(file: string, mode: ViewMode): Promise<void> {
  return invoke<void>("set_view_mode", { file, mode });
}

/** 構造グラフ（粒度ごと。D048）。 */
export function sceneGraph(level: GraphLevel): Promise<SceneGraphData> {
  return invoke<SceneGraphData>("scene_graph", { level });
}

/** 俯瞰ダッシュボード（出番マトリクス・伏線タイムライン・ルート別変数推移。T5-13、D100）。 */
export function projectOverview(): Promise<ProjectOverview> {
  return invoke<ProjectOverview>("project_overview");
}

/** キャラクター相関図（キャラクターノード・関係／参照／共演エッジ。T5-14、D100）。 */
export function relationGraph(): Promise<RelationGraph> {
  return invoke<RelationGraph>("relation_graph");
}

/** フロー図・相関図の配置（`layout.json`）を読む。 */
export function readLayout(): Promise<LoadedLayout> {
  return invoke<LoadedLayout>("read_layout");
}

/** 相関図から新しい関係エントリを原子的に作成する（型が無ければ同時作成。T5-14、D100）。 */
export function createRelationship(params: {
  readonly id: string;
  readonly from: string;
  readonly to: string;
  readonly kind: string;
  readonly fromView?: string | null;
  readonly toView?: string | null;
  readonly expectedRoot?: string | null;
}): Promise<BibleWritten> {
  return invoke<BibleWritten>("create_relationship", {
    id: params.id,
    from: params.from,
    to: params.to,
    kind: params.kind,
    fromView: params.fromView ?? null,
    toView: params.toView ?? null,
    expectedRoot: params.expectedRoot ?? null,
  });
}

/**
 * フロー図・相関図の配置を書く。`positions` をその粒度の位置に重ねる。`replace` なら、その粒度の位置を
 * 捨ててから書く（自動整列）。`expectedRoot` が現在作品と異なれば無視する。
 */
export function writeLayout(
  level: LayoutLevel,
  positions: Readonly<Record<string, readonly [number, number]>>,
  replace: boolean,
  expectedRoot?: string | null,
): Promise<void> {
  return invoke<void>("write_layout", {
    level,
    positions,
    replace,
    expectedRoot: expectedRoot ?? null,
  });
}

/** 最近開いた作品フォルダ（新しい順）。 */
export function recentProjects(): Promise<RecentProject[]> {
  return invoke<RecentProject[]>("recent_projects");
}

/** 開発用の設定。 */
export function devSettings(): Promise<DevSettings> {
  return invoke<DevSettings>("dev_settings");
}

/** 開発用：測った値をターミナルに書く。 */
export function devReport(text: string): Promise<void> {
  return invoke<void>("dev_report", { text });
}

/** 外部の変更の通知を受け取る。 */
export function onWorkspaceChanged(
  handler: (event: WorkspaceChanged) => void,
): Promise<UnlistenFn> {
  return listen<WorkspaceChanged>("workspace-changed", (event) =>
    handler(event.payload),
  );
}

/** 外部の変更を取り込めなかった通知を受け取る。 */
export function onWorkspaceError(
  handler: (message: string) => void,
): Promise<UnlistenFn> {
  return listen<string>("workspace-error", (event) => handler(event.payload));
}

/** 作品フォルダを選ぶ。選ばなければ null。 */
export async function pickProjectFolder(): Promise<string | null> {
  const picked = await open({
    directory: true,
    multiple: false,
    title: "作品フォルダを開く",
  });
  return typeof picked === "string" ? picked : null;
}

/** 新しい作品フォルダの場所と名前を選ぶ。選ばなければ null。 */
export async function pickNewProjectFolder(): Promise<string | null> {
  return save({ title: "新しい作品フォルダ" });
}

/** はい・いいえを聞く（ボタンの名前は日本語にする。OSの言語に合わせると Yes・No になるため）。 */
export function confirm(message: string, title: string): Promise<boolean> {
  return ask(message, {
    title,
    kind: "warning",
    okLabel: "はい",
    cancelLabel: "いいえ",
  });
}

/**
 * ウィンドウを閉じる前に聞く。`shouldClose` が false を返せば閉じない。
 * 片づけの関数を返す。
 */
export function guardClose(
  shouldClose: () => Promise<boolean>,
): Promise<UnlistenFn> {
  return getCurrentWindow().onCloseRequested(async (event) => {
    if (!(await shouldClose())) event.preventDefault();
  });
}

// ---- プレビュー（T1-11、D050） ----

/** プレビューのデータ（IR全体と、画面・変数・素材）。 */
export function previewData(): Promise<PreviewData> {
  return invoke<PreviewData>("preview_data");
}

/** 素材のファイル（絶対パス）を、アセットプロトコルのURLにする（作品の `assets/` の中だけ見せる）。 */
export function assetUrl(path: string): string {
  return convertFileSrc(path);
}

// ---- 台本（T1-12、D051） ----

/** AIが書いた行と数（出自の記録。T3-4）。 */
export function aiLines(): Promise<AiLines> {
  return invoke<AiLines>("ai_lines");
}

/** AIが書いた行の一覧を `export/provenance.csv` に書き出す。 */
export function exportProvenance(): Promise<{ path: string; rows: number }> {
  return invoke<{ path: string; rows: number }>("export_provenance");
}

/** AIの接続先の一覧（環境設定。T3-5）。キーはあるかどうかだけ。 */
export function aiConnections(): Promise<AiConnections> {
  return invoke<AiConnections>("ai_connections");
}

/** この端末での、接続先の URL・モデル・コンテキスト長・出力トークンの上限の上書き（空ならやめる。T4-1、T4-10）。 */
export function setAiOverride(
  name: string,
  provider: AiProvider | null,
  baseUrl: string | null,
  model: string | null,
  contextTokens: number | null,
  outputTokens: number | null,
  structuredOutput: boolean | null,
  effort: AiEffort | null,
): Promise<void> {
  return invoke<void>("set_ai_override", {
    name,
    provider,
    baseUrl,
    model,
    contextTokens,
    outputTokens,
    structuredOutput,
    effort,
  });
}

/** 役割別モデルプロファイル（高速／執筆／精密）を設定・解除する（T6-07、D104）。 */
export function setAiRoleProfile(
  role: AiModelRole,
  connection: string | null,
  model: string | null,
  effort: AiEffortOverride = "inherit",
  contextTokens: number | null = null,
  outputTokens: number | null = null,
  confirmModel: boolean | null = null,
): Promise<void> {
  return invoke<void>("set_ai_role_profile", {
    role,
    connection,
    model,
    effort,
    contextTokens,
    outputTokens,
    confirmModel,
  });
}

/** この端末で、すべてのタスクに一括で使う接続先を選ぶ（null なら役割またはタスク定義どおり。D093・D104）。 */
export function setAiActiveConnection(
  connection: string | null,
): Promise<void> {
  return invoke<void>("set_ai_active_connection", { connection });
}

/** この端末のタスク個別の接続先の上書きをすべて解除する（D093）。 */
export function clearAiTaskConnections(): Promise<void> {
  return invoke<void>("clear_ai_task_connections");
}

/** クラウドへ送る前に毎回送信内容を確認するかを変える（D093）。 */
export function setAiCloudConfirm(confirm: boolean): Promise<void> {
  return invoke<void>("set_ai_cloud_confirm", { confirm });
}

/** 企画書の下書きを書く（空いている項目にだけ。値のある項目は提案。T4-4）。 */
export function writeConceptDraft(
  draft: ConceptDraft,
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<FieldsWrittenResult> {
  return invoke<FieldsWrittenResult>("write_concept_draft", {
    draft,
    task,
    model,
    proposeOnly: false,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** JSON 自動修復で救済された企画書下書きを書き込まずに全項目を案へ変換する（T6-04、D102）。 */
export function previewConceptDraft(
  draft: ConceptDraft,
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<{ readonly written: FieldsWritten }> {
  return invoke<{ readonly written: FieldsWritten }>("write_concept_draft", {
    draft,
    task,
    model,
    proposeOnly: true,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 設定の下書きを書く（T4-5）。`only` があれば、そのエントリにだけ書く。 */
export function writeEntriesDraft(
  draft: EntriesDraft,
  task: string,
  model: string,
  only: string | null,
  expectedSessionId?: number | null,
): Promise<EntriesWrittenResult> {
  return invoke<EntriesWrittenResult>("write_entries_draft", {
    draft,
    task,
    model,
    only,
    proposeOnly: false,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** JSON 自動修復で救済された設定下書きを書き込まずに既存エントリ案と新規作成候補へ変換する（T6-04、D102）。 */
export function previewEntriesDraft(
  draft: EntriesDraft,
  task: string,
  model: string,
  only: string | null,
  expectedSessionId?: number | null,
): Promise<{
  readonly written: EntriesWritten;
  readonly pending_entries: readonly EntriesDraft["entries"][number][];
}> {
  return invoke<{
    readonly written: EntriesWritten;
    readonly pending_entries: readonly EntriesDraft["entries"][number][];
  }>("write_entries_draft", {
    draft,
    task,
    model,
    only,
    proposeOnly: true,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** AI の下書きの項目の案を採用する（人の操作。T4-4・T6-06）。`seen` は案を見せたときの内容。 */
export function adoptFieldProposal(
  proposal: FieldProposal,
  seen: string,
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("adopt_field_proposal", {
    file: proposal.file,
    key: proposal.key,
    value: proposal.proposed,
    seen,
    task,
    model,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** AI の項目案を1件または複数件まとめて採用する（置き換え・追記・リスト追加。T4-39・T4-40、D095・D096）。 */
export function adoptFieldProposals(
  file: string,
  items: readonly FieldAdoptItem[],
  seen: string,
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("adopt_field_proposals", {
    file,
    items,
    seen,
    task,
    model,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 企画書の `endings` 配列末尾へ 1 件だけ安全追記する（W702 用。T6-06、D103）。 */
export function appendConceptEnding(
  endingId: string,
  name: string,
  intent: string,
  seen: string,
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("append_concept_ending", {
    endingId,
    name,
    intent,
    seen,
    task,
    model,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** AI が提案した新規設定DBエントリを 1 件だけ安全作成する（既存衝突は必ず拒否。T6-05・T6-06、D103）。 */
export function createAiEntryOnly(
  draft: EntryDraft,
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<EntryCreatedResult> {
  return invoke<EntryCreatedResult>("create_ai_entry_only", {
    draft,
    task,
    model,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** `createAiEntryOnly` で作成した設定DBエントリを 1 手で取り消す（T6-05・T6-06、D103）。 */
export function undoCreatedEntry(
  path: string,
  expectedText: string,
  priorProvenance: readonly PriorFieldProvenance[],
  expectedSessionId?: number | null,
): Promise<BibleRestored> {
  return invoke<BibleRestored>("undo_created_entry", {
    path,
    expectedText,
    priorProvenance,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 設定DBエントリ・企画書への一括採用を `FileChange` ベースで原子的に取り消し、出自も巻き戻す（T4-40、D096）。 */
export function restoreBibleFiles(
  changes: readonly FileChange[],
  priorProvenance: readonly PriorFieldProvenance[],
  expectedSessionId?: number | null,
): Promise<BibleRestored> {
  return invoke<BibleRestored>("restore_bible_files", {
    changes,
    priorProvenance,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 設定DBエントリ・企画書の現在内容をアイデアメモ（`status: 保留`、人手出自）へ退避する（T4-40、D096）。 */
export function snapshotEntry(
  file: string,
  reason: string | null = null,
): Promise<EntrySnapshotResult> {
  return invoke<EntrySnapshotResult>("snapshot_entry", { file, reason });
}

/** エントリの影響範囲（登場シーン・関連あらすじ・他キャラ／関係／伏線・変数・差分）をコアの逆引きで求める（T4-41、D096）。 */
export function entryImpactScope(
  path: string,
  beforeText: string | null = null,
  diffs: readonly FieldDiffItem[] | null = null,
): Promise<ImpactScope> {
  return invoke<ImpactScope>("entry_impact_scope", {
    path,
    beforeText,
    diffs,
  });
}

/** この端末で、タスクに使う接続先または役割を選ぶ（どちらも null なら一括・役割・定義のまま。T4-1・T6-07）。 */
export function setAiTaskConnection(
  task: string,
  connection: string | null,
  role: AiModelRole | null = null,
): Promise<void> {
  return invoke<void>("set_ai_task_connection", { task, connection, role });
}

/** この端末から、クラウドのエンドポイントへ送ることを許可する・やめる。 */
export function setAiCloudAllowed(
  endpoint: string,
  allowed: boolean,
): Promise<void> {
  return invoke<void>("set_ai_cloud_allowed", { endpoint, allowed });
}

/** キーを OS のキーチェーンに保存する（コアは返さない）。 */
export function setAiKey(endpoint: string, key: string): Promise<void> {
  return invoke<void>("set_ai_key", { endpoint, key });
}

export function deleteAiKey(endpoint: string): Promise<void> {
  return invoke<void>("delete_ai_key", { endpoint });
}

/** 接続を試す（決まった短い問いを送る）。`run` は回の番号（取り消しに使う）。`confirmedDestination` はクラウド確認時に人が確認した送信先。 */
export function testAiConnection(
  name: string,
  run: number,
  confirmedDestination: string | null = null,
): Promise<AiTestResult> {
  return invoke<AiTestResult>("ai_test", { name, run, confirmedDestination });
}

/** 接続先に入っているモデルの一覧（ローカルの OpenAI 互換の接続先だけ。名前の順と、依頼した URL。T4-23）。 */
export function aiModels(name: string): Promise<AiModels> {
  return invoke<AiModels>("ai_models", { name });
}

/** この端末での呼び方（API キーか外部 CLI）と CLI の場所（T4-26、D094）。 */
export function setAiVia(
  name: string,
  via: AiVia,
  cli: string | null,
): Promise<void> {
  return invoke<void>("set_ai_via", { name, via, cli });
}

/** 外部 CLI（Claude Code・Codex・AGY）を確認する（見つかった場所とバージョン。`cli` が null なら探す。T4-26、D094）。 */
export function aiCliCheck(
  via: AiVia,
  cli: string | null,
): Promise<AiCliCheck> {
  return invoke<AiCliCheck>("ai_cli_check", { via, cli });
}

/**
 * ネタ出しの候補のうち選んだものを、アイデアメモ（未整理。プロット表示からは `adopted` で採用にして未配置に出す。
 * T4-38）として足す（本文の出自は ai。T4-29）。
 */
export function addAiIdeas(
  candidates: readonly IdeaCandidate[],
  task: string,
  model: string,
  adopted = false,
  expectedSessionId?: number | null,
): Promise<AiIdeasAdded> {
  return invoke<AiIdeasAdded>("add_ai_ideas", {
    candidates,
    task,
    model,
    adopted,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 組み込みのタスクの定義を、ひな形から作品フォルダに足す（T4-29）。足したパス。 */
export function addTaskTemplate(task: string): Promise<string> {
  return invoke<string>("add_task_template", { task });
}

/** 走っている回（「接続を試す」と AI タスクの実行）を取り消す。 */
export function cancelAi(run: number): Promise<void> {
  return invoke<void>("cancel_ai", { run });
}

/** AI実行の画面のタスクの一覧（T3-7）と、接続先・役割プロファイル・全タスク一括設定（T4-1・D093・T6-07）。 */
export function aiTaskList(): Promise<{
  readonly tasks: readonly AiTaskInfo[];
  readonly connections: readonly AiConnectionChoice[];
  readonly roles?: readonly AiRoleStatus[];
  readonly has_active_roles?: boolean;
  readonly active_connection: string | null;
  readonly task_override_count: number;
  readonly settings_problem: string | null;
}> {
  return invoke<{
    readonly tasks: readonly AiTaskInfo[];
    readonly connections: readonly AiConnectionChoice[];
    readonly roles?: readonly AiRoleStatus[];
    readonly has_active_roles?: boolean;
    readonly active_connection: string | null;
    readonly task_override_count: number;
    readonly settings_problem: string | null;
  }>("ai_tasks");
}

/** 実行する前に、組み立てた文脈（送信内容と見積もり）を見る（リファイン・指摘修正ヒント・ターゲット指定対応。T6-05〜T6-09）。 */
export function prepareAiTask(
  task: string,
  scene: string | null,
  route: string | null = null,
  refine: RefineRequest | null = null,
  fixHint: FindingFixHint | null = null,
  options?: {
    readonly targetOverride?: AiRunTargetOverride | null;
    readonly expectedSessionId?: number | null;
  },
): Promise<AiPrepared> {
  return invoke<AiPrepared>("ai_prepare", {
    task,
    scene,
    route,
    refine,
    fixHint,
    targetOverride: options?.targetOverride ?? null,
    expectedSessionId: options?.expectedSessionId ?? null,
  });
}

/**
 * AIタスクを実行する（T3-7・T6-05〜T6-09）。`run` は回の番号（取り消しに使う）。`digest` は人が確認した送信内容の
 * 要約値（クラウドの接続先では、これと同じ内容のときだけ送る）。
 */
export function runAiTask(
  task: string,
  scene: string | null,
  run: number,
  digest: string | null,
  route: string | null = null,
  refine: RefineRequest | null = null,
  fixHint: FindingFixHint | null = null,
  options?: {
    readonly targetOverride?: AiRunTargetOverride | null;
    readonly noSideEffects?: boolean;
    readonly historyKind?: AiHistoryRecordKind | null;
    readonly groupId?: string | null;
    readonly expectedSessionId?: number | null;
  },
): Promise<AiRunOutcome> {
  return invoke<AiRunOutcome>("ai_run", {
    task,
    scene,
    route,
    run,
    digest,
    refine,
    fixHint,
    targetOverride: options?.targetOverride ?? null,
    noSideEffects: options?.noSideEffects ?? null,
    historyKind: options?.historyKind ?? null,
    groupId: options?.groupId ?? null,
    expectedSessionId: options?.expectedSessionId ?? null,
  });
}

/** 提案ノードを採用する（人の操作。T3-10・T6-06）。スタブを足し、選択肢を書き足して保存し、検証する。 */
export function adoptBranchProposal(
  proposal: BranchProposal,
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<PlotWriteResult> {
  return invoke<PlotWriteResult>("adopt_branch_proposal", {
    proposal,
    task,
    model,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** ルートの骨格を章の末尾に書く（T3-10・T6-09）。`newChapter` なら、その名前の章を作って書く。 */
export function writeAiSkeleton(
  file: string | null,
  newChapter: string | null,
  scenes: readonly SkeletonScene[],
  route: string | null,
  task: string,
  model: string,
  adopted = false,
  expectedSessionId?: number | null,
): Promise<PlotWriteResult> {
  return invoke<PlotWriteResult>("write_ai_skeleton", {
    file,
    newChapter,
    scenes,
    route,
    task,
    model,
    // プロット表示で選んだ候補だけを書く（採用しなかった候補へのジャンプは除く。T4-37）。
    adopted,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** あらすじの下書き（AI の応答）を書く：空いていれば書き（`proposeOnly` なら書かない）、あれば案（T4-37・T6-09）。 */
export function writePlotDraft(
  route: string | null,
  body: string,
  proposeOnly: boolean,
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<{
  readonly draft: PlotDraft;
  readonly provenance_problem: string | null;
}> {
  return invoke("write_plot_draft", {
    route,
    body,
    proposeOnly,
    task,
    model,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** あらすじの案を採用する（人の操作。無ければ作る。T4-37・T6-06）。 */
export function adoptPlotDraft(
  route: string | null,
  file: string | null,
  seen: string | null,
  body: string,
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<SynopsisWritten> {
  return invoke<SynopsisWritten>("adopt_plot_draft", {
    route,
    file,
    seen,
    body,
    task,
    model,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** シーン要約とメタ情報の summary のずれと、章ごとの要約を作り直すシーンの数（T3-10）。 */
export function summaryDrift(): Promise<{
  readonly drift: readonly SummaryDrift[];
  readonly pending: Readonly<Record<string, number>>;
}> {
  return invoke("summary_drift");
}

/** シーンのメタ情報の summary を書く（同期のずれの採用・比較／履歴からの採用。T3-10・T6-09）。 */
export function setSceneSummary(
  file: string,
  scene: string,
  summary: string,
  text: string,
  disk: string | null,
  options?: {
    readonly cacheAdoptedSummary?: boolean;
    readonly expectedSessionId?: number | null;
  },
): Promise<SummaryWriteResult> {
  return invoke<SummaryWriteResult>("set_scene_summary", {
    file,
    scene,
    summary,
    text,
    disk,
    cacheAdoptedSummary: options?.cacheAdoptedSummary ?? null,
    expectedSessionId: options?.expectedSessionId ?? null,
  });
}

/** シーン要約採用の Undo 時に `.cache/summaries.json` の 1 シーン分を復元する（T6-09、D104）。 */
export function restoreSceneSummaryCache(
  scene: string,
  prior: CachedSummary | null,
  expectedCurrent: CachedSummary | null = null,
  expectedSessionId?: number | null,
): Promise<{ readonly ok: boolean; readonly restored?: boolean }> {
  return invoke<{ readonly ok: boolean; readonly restored?: boolean }>(
    "restore_scene_summary_cache",
    {
      scene,
      prior,
      expectedCurrent,
      expectedSessionId: expectedSessionId ?? null,
    },
  );
}

/** 章のシーンの要約をまとめて作り直す（T3-10）。`confirmedCloud` は人が確認したクラウドの送信先（T4-1）。 */
export function runAiSummarize(
  task: string,
  file: string,
  run: number,
  confirmedCloud: readonly string[],
  expectedSessionId?: number | null,
): Promise<SummarizeResult> {
  return invoke<SummarizeResult>("ai_summarize", {
    task,
    file,
    run,
    confirmedCloud,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 要約の作り直しの進み具合（T3-10）。 */
export function onAiSummarizeProgress(
  handler: (progress: {
    readonly run: number;
    readonly scene: string;
    readonly done: number;
    readonly total: number;
  }) => void,
): Promise<UnlistenFn> {
  return listen<{ run: number; scene: string; done: number; total: number }>(
    "ai-summarize-progress",
    (e) => handler(e.payload),
  );
}

/** 外部のAIエージェントが置いた提案（`ai/proposals/*.md`。T3-8）。 */
export function proposalFiles(): Promise<readonly AiProposalFile[]> {
  return invoke<readonly AiProposalFile[]>("proposal_files");
}

/** 提案を今の本文（保存していない本文も）と照合する。 */
export function viewProposals(
  proposals: readonly AiProposal[],
): Promise<readonly AiProposalView[]> {
  return invoke<readonly AiProposalView[]>("view_proposals", { proposals });
}

/**
 * 提案を採用する（人の操作）。`text` は今の本文、`disk` は知っているディスクの内容。採用できる行だけを置き換えて
 * 保存し、採用した行の出自を `ai` として記録する。
 */
export function adoptProposals(
  file: string,
  text: string,
  disk: string | null,
  proposals: readonly AiProposal[],
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<AdoptResult> {
  return invoke<AdoptResult>("adopt_proposals", {
    file,
    text,
    disk,
    proposals,
    task,
    model,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** スタブ下書きリファインの安全置換（初回スタブ基準で差し込み直し、Undo 情報を返す。T6-05、D103）。 */
export function replaceAiDraft(
  file: string,
  scene: string,
  stubBeforeText: string,
  expectedCurrentText: string,
  expectedWrittenIds: readonly string[],
  body: readonly string[],
  task: string,
  model: string,
  expectedSessionId?: number | null,
): Promise<DraftReplaceResult> {
  return invoke<DraftReplaceResult>("replace_ai_draft", {
    file,
    scene,
    stubBeforeText,
    expectedCurrentText,
    expectedWrittenIds,
    body,
    task,
    model,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 検証診断 1 件に対する修正可否・アクション一覧をコアの実解析から解決する（T6-06、D103）。 */
export function resolveDiagnosticFix(
  code: string,
  file: string,
  span: readonly [number, number],
  message: string,
): Promise<DiagnosticFixPlan> {
  return invoke<DiagnosticFixPlan>("resolve_diagnostic_fix", {
    code,
    file,
    span,
    message,
  });
}

/** W406（全角記号誤入力）を確定的に 1 クリック修正する（LLM 不要。T6-06、D103）。 */
export function applyW406Quickfix(
  file: string,
  span: readonly [number, number],
  mode: W406QuickfixMode,
  expectedText: string,
  expectedSessionId?: number | null,
): Promise<W406QuickfixResult> {
  return invoke<W406QuickfixResult>("apply_w406_quickfix", {
    file,
    span,
    mode,
    expectedText,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/**
 * 生成の下書きをスタブのシーンに書き込む（T3-9）。`text` は今の本文、`disk` は知っているディスクの内容。
 * 差し込んだ行にだけ行IDを付けて保存し、出自を `ai` と記録する。
 */
export function writeAiDraft(
  file: string,
  scene: string,
  body: readonly string[],
  task: string,
  model: string,
  text: string,
  disk: string | null,
  expectedSessionId?: number | null,
): Promise<DraftWriteResult> {
  return invoke<DraftWriteResult>("write_ai_draft", {
    file,
    scene,
    body,
    task,
    model,
    text,
    disk,
    expectedSessionId: expectedSessionId ?? null,
  });
}

// ---- Phase 6 Wave 2：実行履歴・並列比較・一括バッチ点検（T6-08〜T6-10、D104） ----

/** 実行履歴の軽量一覧とトークン・キャッシュ統計を読む（`.cache/ai-history.json`）。 */
export function aiHistoryList(
  expectedSessionId?: number | null,
): Promise<AiHistoryList> {
  return invoke<AiHistoryList>("ai_history_list", {
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 実行履歴 1 件の詳細ペイロードと位置再解決済み指摘をオンデマンドで読む。 */
export function aiHistoryGet(
  id: string,
  expectedSessionId?: number | null,
): Promise<AiHistoryDetail> {
  return invoke<AiHistoryDetail>("ai_history_get", {
    id,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 実行履歴 1 件を削除する。 */
export function aiHistoryDelete(
  id: string,
  expectedSessionId?: number | null,
): Promise<{ readonly removed: boolean }> {
  return invoke<{ readonly removed: boolean }>("ai_history_delete", {
    id,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 実行履歴（破損ファイル含む）をすべて消去する。 */
export function aiHistoryClear(
  expectedSessionId?: number | null,
): Promise<void> {
  return invoke<void>("ai_history_clear", {
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 全ウィンドウ共通：実行履歴が更新された通知を受け取る（T6-08）。 */
export function onAiHistoryChanged(
  handler: (payload: { readonly session_id: number }) => void,
): Promise<UnlistenFn> {
  return listen<{ session_id: number }>("ai-history-changed", (event) =>
    handler(event.payload),
  );
}

/** 複数モデル並列比較のスナップショットを凍結し、2〜3 スロットを一括プリフライトする（T6-09）。 */
export function aiComparePrepare(params: {
  readonly task: string;
  readonly scene: string | null;
  readonly route?: string | null;
  readonly refine?: RefineRequest | null;
  readonly fixHint?: FindingFixHint | null;
  readonly targets: readonly AiRunTargetOverride[];
  readonly expectedSessionId?: number | null;
}): Promise<AiComparePrepared> {
  return invoke<AiComparePrepared>("ai_compare_prepare", {
    task: params.task,
    scene: params.scene,
    route: params.route ?? null,
    refine: params.refine ?? null,
    fixHint: params.fixHint ?? null,
    targets: params.targets,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 凍結済み比較スナップショットの 1 スロットを副作用ゼロで並列実行する（T6-09）。 */
export function aiCompareRunSlot(params: {
  readonly compareId: string;
  readonly slotIndex: number;
  readonly run: number;
  readonly digest: string;
  readonly groupId?: string | null;
  readonly expectedSessionId?: number | null;
}): Promise<AiRunOutcome> {
  return invoke<AiRunOutcome>("ai_compare_run_slot", {
    compareId: params.compareId,
    slotIndex: params.slotIndex,
    run: params.run,
    digest: params.digest,
    groupId: params.groupId ?? null,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 一括バッチ AI 点検の事前計画を作成し不変 `plan_id` を凍結する（T6-10）。 */
export function aiBatchPlan(params: {
  readonly scope: AiBatchScope;
  readonly taskIds: readonly string[];
  readonly options?: AiBatchOptions;
  readonly resume?: boolean;
  readonly expectedSessionId?: number | null;
}): Promise<AiBatchPlan> {
  return invoke<AiBatchPlan>("ai_batch_plan", {
    scope: params.scope,
    taskIds: params.taskIds,
    options: params.options ?? null,
    resume: params.resume ?? false,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 凍結済み `plan_id` で一括バッチ AI 点検を実行する（T6-10）。 */
export function aiBatchRun(params: {
  readonly planId: string;
  readonly run: number;
  readonly confirmedCloud: readonly string[];
  readonly expectedSessionId?: number | null;
}): Promise<AiBatchRunResult> {
  return invoke<AiBatchRunResult>("ai_batch_run", {
    planId: params.planId,
    run: params.run,
    confirmedCloud: params.confirmedCloud,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 保存済みバッチチェックポイントと現行本文へ位置再解決した集約指摘を読む（T6-10）。 */
export function aiBatchLoad(
  expectedSessionId?: number | null,
): Promise<AiBatchLoadResult> {
  return invoke<AiBatchLoadResult>("ai_batch_load", {
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 保存済みバッチチェックポイント（破損ファイル含む）を消去する（T6-10）。 */
export function aiBatchClear(expectedSessionId?: number | null): Promise<void> {
  return invoke<void>("ai_batch_clear", {
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 一括バッチ AI 点検の進捗イベントを受け取る（T6-10）。 */
export function onAiBatchProgress(
  handler: (payload: AiBatchProgressPayload) => void,
): Promise<UnlistenFn> {
  return listen<AiBatchProgressPayload>("ai-batch-progress", (event) =>
    handler(event.payload),
  );
}

/** 全ウィンドウ共通：一括バッチ AI 点検の開始・終了・消去通知を受け取る（T6-10）。 */
export function onAiBatchChanged(
  handler: (payload: AiBatchChangedPayload) => void,
): Promise<UnlistenFn> {
  return listen<AiBatchChangedPayload>("ai-batch-changed", (event) =>
    handler(event.payload),
  );
}

/**
 * 自律で章のスタブを下書きにする（T3-9）。`branch` なら Git のブランチで行う。`confirmedCloud` は人が確認した
 * クラウドの送信先（T4-1）。
 */
export function runAiAuto(
  task: string,
  file: string,
  run: number,
  branch: boolean,
  confirmedCloud: readonly string[],
  stages: AutoStages,
  expectedSessionId?: number | null,
): Promise<AutoResult> {
  return invoke<AutoResult>("ai_auto", {
    task,
    file,
    run,
    branch,
    confirmedCloud,
    stages,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 自律の進み具合。 */
export function onAiAutoProgress(
  handler: (progress: {
    readonly run: number;
    readonly event: AutoEvent;
  }) => void,
): Promise<UnlistenFn> {
  return listen<{ run: number; event: AutoEvent }>("ai-auto-progress", (e) =>
    handler(e.payload),
  );
}

/** 自律で章に書き込んだ（エディタの本文を置き換える）。 */
export function onAiDraftWritten(
  handler: (written: {
    readonly run?: number;
    readonly file: string;
    /** 書く前のコアの本文（エディタがこれと同じなら置き換える）。 */
    readonly before: string | null;
    readonly text: string;
    readonly provenance_problem: string | null;
    readonly summary: Summary;
    readonly checks: readonly IrDiagnostic[];
  }) => void,
): Promise<UnlistenFn> {
  return listen<{
    run?: number;
    file: string;
    before: string | null;
    text: string;
    provenance_problem: string | null;
    summary: Summary;
    checks: IrDiagnostic[];
  }>("ai-draft-written", (e) => handler(e.payload));
}

/** AI のブランチの一覧。 */
export function aiBranches(): Promise<AiBranches> {
  return invoke<AiBranches>("ai_branches");
}

/** AI のブランチと今のブランチの差分。 */
export function aiBranchDiff(
  name: string,
): Promise<{ base: string; stat: string; patch: string }> {
  return invoke<{ base: string; stat: string; patch: string }>(
    "ai_branch_diff",
    { name },
  );
}

/** AI のブランチを今のブランチに取り込む。 */
export function aiBranchMerge(
  name: string,
  expectedSession?: number | null,
): Promise<void> {
  return invoke<void>("ai_branch_merge", {
    name,
    expectedSession: expectedSession ?? null,
  });
}

/** AI のブランチを捨てる。 */
export function aiBranchDelete(
  name: string,
  expectedSession?: number | null,
): Promise<void> {
  return invoke<void>("ai_branch_delete", {
    name,
    expectedSession: expectedSession ?? null,
  });
}

/** AIタスクの実行の進み具合（ストリーミング途中テキスト・思考・修復フェーズ含む。T6-05、D103）。 */
export function onAiRunProgress(
  handler: (progress: AiRunProgress) => void,
): Promise<UnlistenFn> {
  return listen<AiRunProgress>("ai-run-progress", (event) =>
    handler(event.payload),
  );
}

/** 自動巡回（検証の段階2。T3-2）。保存していない本文も含む。 */
export function runPlaythrough(): Promise<Playthrough> {
  return invoke<Playthrough>("playthrough");
}

/** 台本（書き出す前に内容を見る）。`withComments` が true なら `notes/comments.yaml` を備考へ含める（T5-15）。 */
export function scriptSheet(
  aiDrafts = true,
  withComments = false,
): Promise<ScriptSheet> {
  return invoke<ScriptSheet>("script_sheet", { aiDrafts, withComments });
}

/** 台本を作品フォルダの `export/script.csv`（Excel 形式は `export/script.xlsx`）に書き出す。`baseline` なら、
 * 書き出した台本を収録の基準として記録する（T2-10）。キャラ絞り込み・再収録候補・キャラ別分割出力に対応（T5-15）。 */
export function exportScript(
  format: ScriptFormat,
  baseline: boolean,
  aiDrafts = true,
  filter: ScriptFilter | null = null,
  splitByCharacter = false,
): Promise<ScriptExportResult> {
  return invoke<ScriptExportResult>("export_script", {
    format,
    baseline,
    aiDrafts,
    filter,
    splitByCharacter,
  });
}

/**
 * 素材の場所（T3-1、H5）：`file`（`assets/` からの相対パス）が null なら素材のフォルダ（`assets/`）。ファイルが無ければ
 * いちばん近いある親のフォルダ。`reveal` なら OS のファイルの画面（Finder、エクスプローラー）で開く。絶対のパスを返す。
 */
export function assetLocation(
  file: string | null,
  reveal: boolean,
): Promise<string> {
  return invoke<string>("asset_location", { file, reveal });
}

/**
 * 文字をクリップボードにコピーする（ボタンを押したその場で呼ぶ）。まず見えない入力欄で選んでコピー（WebView でも、押した
 * その場ならコピーできる）、だめならクリップボードの API で。どちらもできなければ false（画面にパスを見せているので、手で
 * コピーできる）。
 */
export async function copyText(text: string): Promise<boolean> {
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  let copied = false;
  try {
    // 古い書き方だが、押したその場で同期にコピーできる。
    copied = document.execCommand("copy");
  } catch {
    copied = false;
  } finally {
    area.remove();
  }
  if (copied) return true;
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

/** 素材の一覧（素材カタログの画面）。 */
export function assetList(): Promise<AssetList> {
  return invoke<AssetList>("asset_list");
}

/** カタログに意味名を足す（仮素材）。 */
export function addCatalogEntries(
  items: readonly AssetKey[],
): Promise<CatalogWritten> {
  return invoke<CatalogWritten>("add_catalog_entries", { items });
}

/** カタログの意味名に、選んだファイルを割り当てる（`assets/` の中だけ。コアで確認する）。 */
export function assignAssetFile(
  item: AssetKey,
  path: string,
): Promise<CatalogWritten> {
  return invoke<CatalogWritten>("assign_asset_file", { item, path });
}

/** D&D で渡されたファイルを素材へ割り当てる（作品外ファイルは `assets/` へ非破壊コピー。T5-12、D099）。 */
export function importAndAssignAssetFile(
  item: AssetKey,
  path: string,
): Promise<CatalogWritten> {
  return invoke<CatalogWritten>("import_and_assign_asset_file", { item, path });
}

export type AssetDragDropEvent =
  | {
      readonly type: "enter";
      readonly paths: readonly string[];
      readonly position: { readonly x: number; readonly y: number };
    }
  | {
      readonly type: "over";
      readonly position: { readonly x: number; readonly y: number };
    }
  | {
      readonly type: "drop";
      readonly paths: readonly string[];
      readonly position: { readonly x: number; readonly y: number };
    }
  | { readonly type: "leave" };

/**
 * Tauri の物理ピクセル座標を CSS ピクセル座標へ換算する実効スケール（`physicalWidth / innerWidth`）を返す。
 * macOS の `pageZoom` や Windows/Linux の 100% 未満ズームでも `devicePixelRatio` のずれを補正する（T5-12）。
 */
export async function getWindowPixelScale(): Promise<number> {
  try {
    const size = await getCurrentWindow().innerSize();
    if (
      typeof window !== "undefined" &&
      window.innerWidth > 0 &&
      size.width > 0
    ) {
      return size.width / window.innerWidth;
    }
  } catch {
    // テスト環境やブラウザ実行時は devicePixelRatio へフォールバック。
  }
  return typeof window !== "undefined" && window.devicePixelRatio > 0
    ? window.devicePixelRatio
    : 1;
}

/** WebView のネイティブファイルドラッグ＆ドロップイベントを購読する（T5-12）。 */
export function onAssetDragDrop(
  handler: (event: AssetDragDropEvent) => void,
): Promise<UnlistenFn> {
  return getCurrentWebview().onDragDropEvent((event) => {
    const p = event.payload;
    if (p.type === "enter") {
      handler({ type: "enter", paths: p.paths, position: p.position });
    } else if (p.type === "over") {
      handler({ type: "over", position: p.position });
    } else if (p.type === "drop") {
      handler({ type: "drop", paths: p.paths, position: p.position });
    } else {
      handler({ type: "leave" });
    }
  });
}

/** 発注リストを `export/orders.csv` に書き出す。 */
export function exportOrders(): Promise<{ path: string; rows: number }> {
  return invoke<{ path: string; rows: number }>("export_orders");
}

/** 素材のファイルを選ぶ（作品フォルダの `assets/` から始める）。選ばなければ null。 */
export async function pickAssetFile(
  root: string,
  kind: AssetKind,
): Promise<string | null> {
  const separator = root.includes("\\") ? "\\" : "/";
  const image = kind === "background" || kind === "expression";
  const picked = await open({
    directory: false,
    multiple: false,
    title: "素材のファイルを選ぶ（assets/ の中）",
    defaultPath: `${root}${separator}assets`,
    filters: [
      image
        ? { name: "画像", extensions: ["png", "jpg", "jpeg", "webp", "gif"] }
        : {
            name: "音",
            extensions: ["ogg", "opus", "mp3", "wav", "m4a", "flac"],
          },
      { name: "すべてのファイル", extensions: ["*"] },
    ],
  });
  return typeof picked === "string" ? picked : null;
}

/** Ren'Py の書き出しの結果（`export_renpy`）。 */
export interface RenpyResult {
  /** 書き出し先（Ren'Py のプロジェクトのフォルダ）。 */
  readonly path: string;
  readonly files: number;
  /** 通知（仮素材、対応の無いトランジション、行き止まり、フォントなど）。 */
  readonly warnings: readonly string[];
  /** 出力プロファイル（export/renpy.yaml）の誤り。読み飛ばして書き出した。 */
  readonly problems: readonly string[];
}

export function exportRenpy(aiDrafts = true): Promise<RenpyResult> {
  return invoke<RenpyResult>("export_renpy", { aiDrafts });
}

/** ティラノスクリプトへ書き出す（T3-11）。結果の形は Ren'Py と同じ。 */
export function exportTyrano(aiDrafts = true): Promise<RenpyResult> {
  return invoke<RenpyResult>("export_tyrano", { aiDrafts });
}

/** 宴へ書き出す（T3-12）。結果の形は Ren'Py と同じ。 */
export function exportUtage(aiDrafts = true): Promise<RenpyResult> {
  return invoke<RenpyResult>("export_utage", { aiDrafts });
}

// ---- カーソル位置から再生と、プレビューの別ウィンドウ（T2-4、D055） ----

/** 永続の変数の今の値（最短経路をプレビューと同じ初めの変数で探すため）。 */
export type PersistentValues = Readonly<
  Record<string, boolean | number | string>
>;

/** ファイルのある位置（バイト）から再生するための最短経路。始められる命令が無ければ null。 */
export function routeAt(
  file: string,
  offset: number,
  persistent: PersistentValues,
): Promise<Route | null> {
  return invoke<Route | null>("route_at", { file, offset, persistent });
}

/** シーンの頭から再生するための最短経路。命令の無いシーンなら null。 */
export function routeToScene(
  scene: string,
  persistent: PersistentValues,
): Promise<Route | null> {
  return invoke<Route | null>("route_to_scene", { scene, persistent });
}

/** このウィンドウの画面の倍率を変える（百分率。文字も部品もまとめて拡大・縮小する。T4-30）。Tauri の外で
 * 呼んでも投げずに、失敗の Promise を返す。 */
export async function setUiZoom(percent: number): Promise<void> {
  await getCurrentWebview().setZoom(percent / 100);
}

/** プレビューの別ウィンドウのラベル（コアと同じ）。 */
const PREVIEW_WINDOW = "preview";

/** このウィンドウが、プレビューの別ウィンドウか。 */
export function isPreviewWindow(): boolean {
  try {
    return getCurrentWindow().label === PREVIEW_WINDOW;
  } catch {
    return false;
  }
}

/** プレビューを別ウィンドウで開く（開いていれば前に出し、依頼を渡す）。 */
export function openPreviewWindow(
  request: PreviewRequest | null,
): Promise<void> {
  return invoke<void>("open_preview_window", { request });
}

/** 別ウィンドウを開いたときの再生の依頼を受け取る（一度だけ）。 */
export function takePreviewRequest(): Promise<PreviewRequest | null> {
  return invoke<PreviewRequest | null>("take_preview_request");
}

/** 別ウィンドウ：再生の依頼を受け取る。 */
export function onPreviewRequest(
  handler: (request: PreviewRequest) => void,
): Promise<UnlistenFn> {
  return listen<PreviewRequest>("preview-request", (event) =>
    handler(event.payload),
  );
}

/** 別ウィンドウのプレビュー中の行（エディタのマークに使う）。 */
export interface PreviewLinePayload {
  readonly file: string;
  readonly lineId: string | null;
  readonly span: readonly [number, number];
}

/** 別ウィンドウ → メインウィンドウ：プレビュー中の行（null でマークを消す）。 */
export function sendPreviewLine(
  line: PreviewLinePayload | null,
): Promise<void> {
  return emitTo("main", "preview-line", line);
}

export function onPreviewLine(
  handler: (line: PreviewLinePayload | null) => void,
): Promise<UnlistenFn> {
  return listen<PreviewLinePayload | null>("preview-line", (event) =>
    handler(event.payload),
  );
}

/** 別ウィンドウ → メインウィンドウ：その行をエディタで見せる。 */
export function sendShowInEditor(line: PreviewLinePayload): Promise<void> {
  return emitTo("main", "preview-show-in-editor", line);
}

export function onShowInEditor(
  handler: (line: PreviewLinePayload) => void,
): Promise<UnlistenFn> {
  return listen<PreviewLinePayload>("preview-show-in-editor", (event) =>
    handler(event.payload),
  );
}

/** メインウィンドウ → 別ウィンドウ：本文が変わった（プレビューのデータを取り直す）。 */
export function sendTextChanged(): Promise<void> {
  return emitTo(PREVIEW_WINDOW, "text-changed", null);
}

export function onTextChanged(handler: () => void): Promise<UnlistenFn> {
  return listen<null>("text-changed", () => handler());
}

/** 別ウィンドウが閉じた（メインウィンドウで受け取る）。 */
export function onPreviewWindowClosed(
  handler: () => void,
): Promise<UnlistenFn> {
  return listen<null>("preview-window-closed", () => handler());
}

/** このウィンドウを前に出す。 */
export function focusThisWindow(): Promise<void> {
  return getCurrentWindow().setFocus();
}

/** このウィンドウを閉じる。 */
export function closeThisWindow(): Promise<void> {
  return getCurrentWindow().close();
}

/** このウィンドウをしまう（Windows の自前のタイトルバー。T4-17）。 */
export function minimizeThisWindow(): Promise<void> {
  return getCurrentWindow().minimize();
}

/** このウィンドウを最大化する・元に戻す（Windows の自前のタイトルバー。T4-17）。 */
export function toggleMaximizeThisWindow(): Promise<void> {
  return getCurrentWindow().toggleMaximize();
}

/** 作品フォルダを OS のファイルの画面で見せる（作品メニューの「フォルダを表示」。T4-17）。 */
export function revealProject(): Promise<void> {
  return invoke<void>("reveal_project");
}

// ---- 通読（縦書きビュー）とプレーンテキスト（T2-5、D056） ----

/** 通読の経路の候補（共通、ルート、エンディング）。 */
export function readingChoices(): Promise<ReadingChoice[]> {
  return invoke<ReadingChoice[]>("reading_choices");
}

/** 通読する。`persistent` は永続の変数の今の値。 */
export function readRoute(
  target: ReadingTarget,
  persistent: PersistentValues,
  aiDrafts = true,
): Promise<ReadingResult> {
  return invoke<ReadingResult>("read_route", {
    target,
    persistent,
    aiDrafts,
  });
}

/** 通読の経路を EPUB（`print` なら縦書きPDFを組む印刷用の HTML）に書き出す（T3-13）。 */
/** EPUB と縦書きPDFの出力プロファイル（export/book.yaml）の書き方と注記（チェックの初めの値。T3-13）。 */
export function bookSettings(): Promise<BookSettings> {
  return invoke<BookSettings>("book_settings");
}

export interface BookSettings {
  readonly vertical: boolean;
  readonly notes: boolean;
  /** PDF を組むコマンド（`pdf_command`。T3-14）の1行。無ければ null。 */
  readonly pdf_command: string | null;
}

/**
 * EPUB か印刷用の HTML を書き出す（T3-13）。`typeset` なら、印刷用の HTML の後に `pdf_command` で PDF を組む
 * （T3-14。確認していなければ `needs_approval` を返す。`approved` に人が見たコマンドの1行を渡すと、それが今の
 * コマンドと同じときだけ実行する）。
 */
export function exportBook(
  target: ReadingTarget,
  print: boolean,
  horizontal: boolean,
  notes: boolean,
  aiDrafts = true,
  typeset = false,
  approved: string | null = null,
): Promise<PluginRun> {
  return invoke<PluginRun>("export_book", {
    target,
    print,
    horizontal,
    notes,
    aiDrafts,
    typeset,
    approved,
  });
}

/** 作品フォルダの書き出しのプラグイン（`export/*.yaml` のうち template か command のあるもの。T3-14）。 */
export function exportPlugins(): Promise<PluginItem[]> {
  return invoke<PluginItem[]>("export_plugins");
}

/**
 * プラグインで書き出す（T3-14）。外部コマンドは、この端末で確認していなければ `needs_approval` を返す。
 * `approved` に人が見たコマンドの1行を渡すと、それが今のコマンドと同じときだけ実行する。
 */
export function exportPlugin(
  name: string,
  aiDrafts: boolean,
  approved: string | null,
): Promise<PluginRun> {
  return invoke<PluginRun>("export_plugin", { name, aiDrafts, approved });
}

/** 通読の経路を `export/text/<経路の名前>.txt` に書き出す（`lang` 指定時は `i18n/<lang>.yaml` を適用。T5-15）。 */
export function exportText(
  target: ReadingTarget,
  notes: boolean,
  aiDrafts = true,
  lang: string | null = null,
): Promise<{ path: string }> {
  return invoke<{ path: string }>("export_text", {
    target,
    notes,
    aiDrafts,
    lang,
  });
}

/** エディタの現在行に対する補完候補をコア（`scn-core::complete`）から取得する（T5-02、X11）。 */
export function editorComplete(
  before: string,
  after: string,
  scenes: readonly (readonly [string, string])[],
): Promise<EditorCompletion[]> {
  return invoke<EditorCompletion[]>("editor_complete", {
    before,
    after,
    scenes,
  });
}

/** エディタの定義へ移動（F12・Mod-クリック）の解決先をコア（`scn-core::navigate`）から取得する（T5-02、X11）。 */
export function editorDefinition(
  file: string,
  text: string,
  offset: number,
): Promise<DefinitionTarget | null> {
  return invoke<DefinitionTarget | null>("editor_definition", {
    file,
    text,
    offset,
  });
}

/** エディタ内ホバー辞書（コアの `navigate::hover_info_in_source`。T5-09、D099）。 */
export function editorHover(
  file: string,
  text: string,
  offset: number,
): Promise<HoverInfo | null> {
  return invoke<HoverInfo | null>("editor_hover", {
    file,
    text,
    offset,
  });
}

/** エディタ連動ミニライブステージの素材カタログ・キャラ一覧（T5-10、D099）。 */
export function miniStageAssets(): Promise<MiniStageAssets> {
  return invoke<MiniStageAssets>("mini_stage_assets");
}

/** シーン開始時点の引き継ぎ舞台状態（開始シーンからの最短経路で算出。T5-10、D099）。 */
export function sceneEntryStage(scene: string): Promise<EntryStage> {
  return invoke<EntryStage>("scene_entry_stage", { scene });
}

/** 指定ファイルの履歴一覧（Git コミット＋退避スナップショット。T5-11、D099）。 */
export function fileHistory(path: string, limit = 40): Promise<FileHistory> {
  return invoke<FileHistory>("file_history", { path, limit });
}

/** 本文ファイルの過去コミットと現在エディタ本文のハンク差分（T5-11、D099）。 */
export function historyStoryDiff(
  path: string,
  rev: string,
  currentText: string,
): Promise<StoryHistoryDiff> {
  return invoke<StoryHistoryDiff>("history_story_diff", {
    path,
    rev,
    currentText,
  });
}

/** 設定DBエントリ・企画書の過去のバージョン（Git／退避）と現在の項目差分（T5-11、D099）。 */
export function historyEntryDiff(
  file: string,
  source: HistorySourceRef,
): Promise<EntryHistoryDiff> {
  return invoke<EntryHistoryDiff>("history_entry_diff", { file, source });
}

/** 履歴・退避スナップショットから選んだ設定DB項目を一括部分復元する（T5-11、D099）。 */
export function restoreEntryFieldsFromHistory(
  file: string,
  items: readonly FieldRestoreItem[],
  seen: string,
): Promise<BibleWritten> {
  return invoke<BibleWritten>("restore_entry_fields_from_history", {
    file,
    items,
    seen,
  });
}

// ---- 実制作支援（行コメント・多言語翻訳・収録ボイス。T5-15、D101） ----

/** 行コメント（`notes/comments.yaml`）を読む。 */
export function readComments(): Promise<CommentsData> {
  return invoke<CommentsData>("read_comments");
}

/** 行コメントを保存・削除する（`text` が空白のみなら削除。楽観的競合検知・セッション確認対応。T6-12、D105）。 */
export function setComment(
  lineId: string,
  text: string,
  kind: string | null = null,
  options?: {
    readonly expectedSessionId?: number | null;
    readonly checkExpected?: boolean;
    readonly expectedCurrentText?: string | null;
    readonly expectedCurrentKind?: string | null;
  },
): Promise<CommentsData> {
  return invoke<CommentsData>("set_comment", {
    lineId,
    text,
    kind,
    expectedSessionId: options?.expectedSessionId ?? null,
    checkExpected: options?.checkExpected ?? null,
    expectedCurrentText: options?.expectedCurrentText ?? null,
    expectedCurrentKind: options?.expectedCurrentKind ?? null,
  });
}

/** AI 収録演技メモ案を `notes/comments.yaml` へ一括採用する（Undo 用の差分・出自を返す。T6-12、D105）。 */
export function adoptComments(params: {
  readonly items: readonly CommentAdoptItem[];
  readonly task: string;
  readonly model: string;
  readonly expectedSessionId?: number | null;
}): Promise<CommentAdoptReport> {
  return invoke<CommentAdoptReport>("adopt_comments", {
    items: params.items,
    task: params.task,
    model: params.model,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 作品フォルダの `i18n/*.yaml` の言語コード一覧を返す。 */
export function listI18nLanguages(): Promise<string[]> {
  return invoke<string[]>("list_i18n_languages");
}

/** 指定言語の翻訳ファイルを読む。 */
export function readTranslations(lang: string): Promise<TranslationFile> {
  return invoke<TranslationFile>("read_translations", { lang });
}

/** 新しい言語ファイル（`i18n/<lang>.yaml`）を作成する。 */
export function createLanguage(
  lang: string,
  expectedSessionId?: number | null,
): Promise<TranslationFile> {
  return invoke<TranslationFile>("create_language", {
    lang,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 指定言語の行訳を保存・削除する（`text` が空白のみなら削除。クリーン章では `source_hash` を記録、楽観的競合検知・セッション確認対応。T6-11、D105）。 */
export function setTranslation(
  lang: string,
  lineId: string,
  text: string,
  options?: {
    readonly expectedSessionId?: number | null;
    readonly checkExpected?: boolean;
    readonly expectedCurrentText?: string | null;
  },
): Promise<TranslationFile> {
  return invoke<TranslationFile>("set_translation", {
    lang,
    lineId,
    text,
    expectedSessionId: options?.expectedSessionId ?? null,
    checkExpected: options?.checkExpected ?? null,
    expectedCurrentText: options?.expectedCurrentText ?? null,
  });
}

/** AI 翻訳案を人間訳保護・楽観的競合検知付きで `i18n/<lang>.yaml` へ一括採用する（T6-11、D105）。 */
export function adoptTranslations(params: {
  readonly lang: string;
  readonly items: readonly TranslationAdoptItem[];
  readonly task: string;
  readonly model: string;
  readonly expectedSessionId?: number | null;
}): Promise<TranslationAdoptReport> {
  return invoke<TranslationAdoptReport>("adopt_translations", {
    lang: params.lang,
    items: params.items,
    task: params.task,
    model: params.model,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 実制作ファイル（`i18n/<lang>.yaml`・`notes/comments.yaml`）の AI 採用を、バックエンド発行の単回 Undo トークンで 1 手戻す（T6-11・T6-12、D105）。 */
export function restoreProductionFile(params: {
  readonly undoToken: string;
  readonly expectedSessionId?: number | null;
}): Promise<void> {
  return invoke<void>("restore_production_file", {
    undoToken: params.undoToken,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

// ---- Phase 6 Wave 3：一括 AI 多言語翻訳バッチ（T6-11、D105） ----

/** 指定言語の一括翻訳チェックポイント・ライブ照合・アクティブ状態・チェックポイント言語一覧を読む。 */
export function aiTranslateBatchLoad(
  lang: string,
  expectedSessionId?: number | null,
): Promise<TranslateBatchLoadResult> {
  return invoke<TranslateBatchLoadResult>("ai_translate_batch_load", {
    lang,
    expectedSessionId: expectedSessionId ?? null,
  });
}

/** 一括翻訳バッチの事前計画を作成し不変 `plan_id` を凍結する。 */
export function aiTranslateBatchPlan(params: {
  readonly lang: string;
  readonly langLabel?: string | null;
  readonly scope: TranslateBatchScope;
  readonly mode?: TranslateMode;
  readonly skipStubs?: boolean;
  readonly instructions?: string | null;
  readonly resume?: boolean;
  readonly expectedSessionId?: number | null;
}): Promise<TranslateBatchPlanResponse> {
  return invoke<TranslateBatchPlanResponse>("ai_translate_batch_plan", {
    lang: params.lang,
    langLabel: params.langLabel ?? null,
    scope: params.scope,
    mode: params.mode ?? null,
    skipStubs: params.skipStubs ?? null,
    instructions: params.instructions ?? null,
    resume: params.resume ?? false,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 凍結済み `plan_id` の一括翻訳バッチを実行する（`i18n/<lang>.yaml` へは自動書込しない）。 */
export function aiTranslateBatchRun(params: {
  readonly planId: string;
  readonly run: number;
  readonly confirmedCloud?: readonly string[];
  readonly discardPending?: boolean;
  readonly expectedSessionId?: number | null;
}): Promise<TranslateBatchRunResult> {
  return invoke<TranslateBatchRunResult>("ai_translate_batch_run", {
    planId: params.planId,
    run: params.run,
    confirmedCloud: params.confirmedCloud ?? null,
    discardPending: params.discardPending ?? false,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 指定言語の一括翻訳チェックポイントを消去する（未採用提案保護・CAS 検証対応）。 */
export function aiTranslateBatchClear(params: {
  readonly lang: string;
  readonly allowDiscardPending?: boolean;
  readonly expectedBatchId?: string | null;
  readonly expectedRevision?: number | null;
  readonly expectedSessionId?: number | null;
}): Promise<void> {
  return invoke<void>("ai_translate_batch_clear", {
    lang: params.lang,
    allowDiscardPending: params.allowDiscardPending ?? false,
    expectedBatchId: params.expectedBatchId ?? null,
    expectedRevision: params.expectedRevision ?? null,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 一括翻訳チェックポイント内の指定行 ID の採用／却下状態を更新する（CAS 検証対応）。 */
export function aiTranslateBatchMark(params: {
  readonly lang: string;
  readonly lineIds: readonly string[];
  readonly resolution: TranslateProposalResolution;
  readonly expectedBatchId?: string | null;
  readonly expectedRevision?: number | null;
  readonly expectedSessionId?: number | null;
}): Promise<TranslateBatchMarkResult> {
  return invoke<TranslateBatchMarkResult>("ai_translate_batch_mark", {
    lang: params.lang,
    lineIds: params.lineIds,
    resolution: params.resolution,
    expectedBatchId: params.expectedBatchId ?? null,
    expectedRevision: params.expectedRevision ?? null,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

/** 一括翻訳バッチのリアルタイム進捗イベントを受け取る。 */
export function onAiTranslateBatchProgress(
  handler: (payload: TranslateBatchProgressPayload) => void,
): Promise<UnlistenFn> {
  return listen<TranslateBatchProgressPayload>(
    "ai-translate-batch-progress",
    (event) => handler(event.payload),
  );
}

/** 指定言語の翻訳進捗サマリを返す。 */
export function translationStatus(lang: string): Promise<TranslationStatus> {
  return invoke<TranslationStatus>("translation_status", { lang });
}

/** 話者IDと行IDから収録済みボイスの実在絶対パスを解決する（無ければ null）。 */
export function resolveVoice(
  speakerId: string,
  lineId: string,
): Promise<string | null> {
  return invoke<string | null>("resolve_voice", { speakerId, lineId });
}

// ---- AI ワークスペース別ウィンドウ（T5-17、D101） ----

const AI_WINDOW = "ai";

/** このウィンドウが AI ワークスペース別ウィンドウか。 */
export function isAiWindow(): boolean {
  try {
    return getCurrentWindow().label === AI_WINDOW;
  } catch {
    return false;
  }
}

/** 現在開いている作品のスナップショット（ファイル監視・履歴を触らずに復元。無ければ null）。 */
export function currentProjectSnapshot(): Promise<OpenedProject | null> {
  return invoke<OpenedProject | null>("current_project_snapshot");
}

/** AI ワークスペースを別ウィンドウで開く（開いていればコンテキストを同期して前面に出す）。 */
export function openAiWindow(context: AiWindowContext | null): Promise<void> {
  return invoke<void>("open_ai_window", { context });
}

/** 最後に同期された AI ウィンドウのコンテキストを読む。 */
export function readAiContext(): Promise<AiWindowContext | null> {
  return invoke<AiWindowContext | null>("read_ai_context");
}

/** メインウィンドウの現在地を AI ウィンドウへ同期する。 */
export function syncAiContext(context: AiWindowContext): Promise<void> {
  return invoke<void>("sync_ai_context", { context });
}

/** AI ウィンドウ側の書き込みをメインウィンドウへ通知する。 */
export function notifyAiWindowMutation(event: AiWindowMutation): Promise<void> {
  return invoke<void>("notify_ai_window_mutation", { event });
}

/** AI ウィンドウ側からメインウィンドウの指定先へ移動し前面へ出す。 */
export function notifyAiWindowNavigate(
  target: AiWindowNavigate,
): Promise<void> {
  return invoke<void>("notify_ai_window_navigate", { target });
}

/** AI ウィンドウ側：メインからのコンテキスト同期を受け取る。 */
export function onAiContextSync(
  handler: (context: AiWindowContext) => void,
): Promise<UnlistenFn> {
  return listen<AiWindowContext>("ai-context-sync", (event) =>
    handler(event.payload),
  );
}

/** メインウィンドウ側：AI 別ウィンドウが閉じた通知を受け取る。 */
export function onAiWindowClosed(handler: () => void): Promise<UnlistenFn> {
  return listen<null>("ai-window-closed", () => handler());
}

/** メインウィンドウ側：AI 別ウィンドウからの書き込み通知を受け取る。 */
export function onAiWindowMutated(
  handler: (event: AiWindowMutation) => void,
): Promise<UnlistenFn> {
  return listen<AiWindowMutation>("ai-window-mutated", (event) =>
    handler(event.payload),
  );
}

/** メインウィンドウ側：AI 別ウィンドウからの移動要求を受け取る。 */
export function onAiWindowNavigate(
  handler: (target: AiWindowNavigate) => void,
): Promise<UnlistenFn> {
  return listen<AiWindowNavigate>("ai-window-navigate", (event) =>
    handler(event.payload),
  );
}

/** 全ウィンドウ共通：端末 AI 接続設定・API キー変更通知を受け取る（T5-17）。 */
export function onAiConnectionsChanged(
  handler: () => void,
): Promise<UnlistenFn> {
  return listen<null>("ai-connections-changed", () => handler());
}

/** AI ウィンドウ側：メインウィンドウで別の作品（または同作品の再オープン）が開かれた通知を受け取る（T5-17）。 */
export function onAiProjectChanged(
  handler: (payload: {
    readonly session_id: number;
    readonly root: string;
  }) => void,
): Promise<UnlistenFn> {
  return listen<{ session_id: number; root: string }>(
    "ai-project-changed",
    (event) => handler(event.payload),
  );
}

// ---- Phase 7（T7-02〜T7-06、D106）：既読ゲート・波及コスト・無変化シーン・3 骨格 ----

export function readReviewSummary(options?: {
  readonly sceneLimit?: number;
  readonly charLimit?: number;
  readonly expectedSessionId?: number | null;
}): Promise<import("./types.ts").ReviewSummary> {
  return invoke("read_review_summary", {
    sceneLimit: options?.sceneLimit ?? null,
    charLimit: options?.charLimit ?? null,
    expectedSessionId: options?.expectedSessionId ?? null,
  });
}

export function markSceneReviewed(params: {
  readonly sceneId: string;
  readonly reviewed: boolean;
  readonly upToByte?: number | null;
  readonly sceneLimit?: number;
  readonly charLimit?: number;
  readonly expectedSessionId?: number | null;
}): Promise<import("./types.ts").MarkSceneReviewedResult> {
  return invoke("mark_scene_reviewed", {
    sceneId: params.sceneId,
    reviewed: params.reviewed,
    upToByte: params.upToByte ?? null,
    sceneLimit: params.sceneLimit ?? null,
    charLimit: params.charLimit ?? null,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

export function sceneSummaryImpact(
  sceneId: string,
  expectedSessionId?: number | null,
): Promise<import("./types.ts").SummaryChangeImpact | null> {
  return invoke("scene_summary_impact", {
    sceneId,
    expectedSessionId: expectedSessionId ?? null,
  });
}

export function staticScenesReport(
  flaggedSceneIds: readonly string[],
  expectedSessionId?: number | null,
): Promise<import("./types.ts").StaticScenesReport> {
  return invoke("static_scenes_report", {
    flaggedSceneIds: [...flaggedSceneIds],
    expectedSessionId: expectedSessionId ?? null,
  });
}

export function prepareStorySkeletons(params: {
  readonly request: import("./types.ts").StorySkeletonsRequest;
  readonly connection?: string | null;
  readonly expectedSessionId?: number | null;
}): Promise<import("./types.ts").PreparedStorySkeletons> {
  return invoke("prepare_story_skeletons", {
    request: params.request,
    connection: params.connection ?? null,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

export function aiStorySkeletons(params: {
  readonly run: number;
  readonly request: import("./types.ts").StorySkeletonsRequest;
  readonly connection?: string | null;
  readonly confirmedDigest?: string | null;
  readonly expectedSessionId?: number | null;
}): Promise<import("./types.ts").StorySkeletonsResult> {
  return invoke("ai_story_skeletons", {
    run: params.run,
    request: params.request,
    connection: params.connection ?? null,
    confirmedDigest: params.confirmedDigest ?? null,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

export function previewStorySkeletonAdoption(
  option: import("./types.ts").StorySkeletonOption,
  expectedSessionId?: number | null,
): Promise<import("./types.ts").SkeletonAdoptionPlan> {
  return invoke("preview_story_skeleton_adoption", {
    option,
    expectedSessionId: expectedSessionId ?? null,
  });
}

export function adoptStorySkeleton(params: {
  readonly option: import("./types.ts").StorySkeletonOption;
  readonly file: string | null;
  readonly newChapter: string | null;
  readonly writeSynopses: boolean;
  readonly model: string;
  readonly expectedSessionId?: number | null;
}): Promise<import("./types.ts").AdoptStorySkeletonResult> {
  return invoke("adopt_story_skeleton", {
    option: params.option,
    file: params.file,
    newChapter: params.newChapter,
    writeSynopses: params.writeSynopses,
    model: params.model,
    expectedSessionId: params.expectedSessionId ?? null,
  });
}

export function onAiSkeletonsProgress(
  handler: (payload: {
    readonly run: number;
    readonly thinking: boolean;
  }) => void,
): Promise<UnlistenFn> {
  return listen<{ run: number; thinking: boolean }>(
    "ai-skeletons-progress",
    (event) => handler(event.payload),
  );
}
