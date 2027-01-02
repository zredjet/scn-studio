// コアから受け取る型（IRと診断）。形は仕様書17節（docs/spec/scn-format-v0.md）。
// フロントでは、コアの型をここ1か所で定義する（.claude/rules/frontend.md）。

/** UTF-8のバイト位置の範囲 `[開始, 終了]`。CodeMirrorの位置に使う前に position.ts で変換する。 */
export type ByteSpan = readonly [start: number, end: number];

export type Severity = "error" | "warning" | "info";

export interface IrDiagnostic {
  readonly code: string;
  readonly severity: Severity;
  readonly file: string;
  readonly span: ByteSpan;
  readonly message: string;
}

export interface IrMeta {
  readonly summary: string | null;
  readonly status: string | null;
  readonly route: string | null;
  readonly tags: readonly string[];
  readonly extra: Readonly<Record<string, string>>;
}

export interface IrInline {
  readonly kind: string;
  readonly text?: string;
}

/** シーンの一覧の1つ（IRのシーンから命令列を除いたもの。D042）。 */
export interface SceneSummary {
  readonly id: string;
  readonly title: string;
  readonly file: string;
  readonly span: ByteSpan;
  readonly meta: IrMeta;
  readonly is_stub: boolean;
  /** 表示する文字の数（D047）。 */
  readonly chars: number;
  /** 選択肢の数（`@選択` の中の選択肢。入れ子も数える。プロット表示のカード。T4-34）。 */
  readonly choices: number;
}

export interface IrEdge {
  readonly from: string;
  readonly to: string;
  readonly kind: "jump" | "call";
  readonly via: "direct" | "choice" | "if" | "else";
  readonly label: string | null;
  readonly cond_text: string | null;
  readonly span: ByteSpan;
}

/** スタブのシーンを書く位置（コアの `flowedit::StubPlace`。プロット表示の挿入位置。T4-34）。 */
export type StubPlace =
  | { readonly kind: "end" }
  | { readonly kind: "before"; readonly scene: string }
  | { readonly kind: "after"; readonly scene: string };

/** 書き換えたファイルの前と後（プロット表示の取り消し。null は無いファイル。コアの `FileChange`。T4-35）。 */
export interface FileChange {
  readonly path: string;
  readonly before: string | null;
  readonly after: string | null;
}

/** 動かすときに直すルート（null はルートの無い列）。 */
export interface RouteChange {
  readonly from: string | null;
  readonly to: string | null;
}

/** シーンを動かす前に見せるもの（抜き出す行と書き込む行。T4-35）。 */
export interface MovePreview {
  readonly removed: WritePreview;
  readonly inserted: WritePreview;
  readonly route: RouteChange | null;
}

/** スタブを消す前に見せるもの（抜き出す行、入ってくるジャンプ、残すメモ。T4-35）。 */
export interface DeletePreview {
  readonly removed: WritePreview;
  readonly incoming: readonly {
    readonly from: string;
    readonly file: string;
    readonly line: number;
  }[];
  readonly memo: string | null;
  /** 開始シーン（消すと開始シーンが無くなる）。 */
  readonly start: boolean;
}

/** プロット表示で動かした・消した・戻した結果（T4-35）。 */
export interface PlotEditedResult {
  readonly written: readonly { readonly file: string; readonly text: string }[];
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
  readonly changes: readonly FileChange[];
  readonly layout_removed: LayoutPoint | null;
  readonly memo: string | null;
}

/** あらすじ（`plot/*.md`。コアの `synopsis::Synopsis`。T4-36）。 */
export interface Synopsis {
  readonly file: string;
  /** 結ぶルート（null はルートの無いシーンの列）。 */
  readonly route: string | null;
  readonly body: string;
  /** ファイルの内容（書くときに、読んだときの内容として渡す）。 */
  readonly text: string;
}

/** 作品のあらすじと、読み飛ばしたもの。 */
export interface Synopses {
  readonly synopses: readonly Synopsis[];
  readonly problems: readonly string[];
}

/** あらすじを書いた結果（コアの `workspace::SynopsisWritten`）。 */
export type SynopsisWritten =
  | {
      readonly kind: "saved";
      readonly file: string;
      readonly before: string | null;
      readonly text: string;
      readonly prior_provenance?: PriorFieldProvenance | null;
    }
  | {
      readonly kind: "conflict";
      readonly file: string;
      readonly text: string | null;
    };

/** 構造グラフの粒度（D048）。 */
export type GraphLevel = "scene" | "chapter" | "route";

/** 構造グラフの辺（コアの `graph::GraphEdge`）。 */
export interface GraphEdge {
  readonly from: string;
  readonly to: string;
  readonly kind: "jump" | "call";
  readonly via: "direct" | "choice" | "if" | "else";
  readonly label: string | null;
  readonly cond_text: string | null;
  /** 行き先のシーンがあるか（無ければ E501）。 */
  readonly to_exists: boolean;
  /** 行き先のまとまり（ルートの無いシーンや、無いシーンなら null）。 */
  readonly to_group: string | null;
}

/** 構造グラフのまとまり（シーン、章、ルート。コアの `graph::Group`）。 */
export interface GraphGroup {
  /** シーンID、章のファイル、ルートの名前。ルートの無いシーンのまとまりは null。 */
  readonly id: string | null;
  readonly title: string | null;
  readonly file: string | null;
  readonly route: string | null;
  readonly status: string | null;
  readonly is_stub: boolean | null;
  readonly scenes: readonly string[];
  readonly exits: readonly GraphEdge[];
  readonly endings: readonly string[];
  readonly reads: readonly string[];
  readonly writes: readonly string[];
}

/** 構造グラフ（コアの `graph::Graph`）。 */
export interface SceneGraphData {
  readonly level: GraphLevel;
  readonly groups: readonly GraphGroup[];
}

export interface LayoutPoint {
  readonly x: number;
  readonly y: number;
}

/** `layout.json` の粒度（フロー図 3 種 ＋ 相関図 `relation`。D100）。 */
export type LayoutLevel = GraphLevel | "relation";

/** フロー図・相関図の配置（`layout.json`。D048・D100）。 */
export type Layout = Readonly<
  Record<LayoutLevel, Readonly<Record<string, LayoutPoint>>>
>;

/** `read_layout` の結果。`problem` は読み飛ばしたもの。 */
export interface LoadedLayout {
  readonly layout: Layout;
  readonly problem: string | null;
  /**
   * `invalid`：壊れている（ノードを動かしても上書きしない。自動整列のときだけ書き直す）。
   * `unreadable`：読めない（書かない）。
   */
  readonly state: "ok" | "invalid" | "unreadable";
}

/** 表示に必要なデータ（診断、シーンの一覧、辺）。入力が止まるたびに受け取る（D042）。 */
export interface Summary {
  readonly start_scene: string | null;
  readonly scenes: readonly SceneSummary[];
  /** 章ごとの見出し（`# ` の行。無ければ null。T4-18）。 */
  readonly chapters: readonly ChapterTitle[];
  readonly edges: readonly IrEdge[];
  /** 読み込み・構文解析・意味解析の診断（段階0）。 */
  readonly diagnostics: readonly IrDiagnostic[];
  /** 企画書の想定文字数（`concept.md` の `volume.chars`。T5-11、D099）。 */
  readonly target_chars?: number | null;
}

/** 台詞の括弧（project.toml の [dialogue.brackets]）。 */
export interface Bracket {
  readonly open: string;
  readonly close: string;
}

export interface SourceText {
  readonly path: string;
  readonly text: string;
  /** ディスク上の基準本文（スナップショット復元時に未保存バッファと区別する。T5-17）。 */
  readonly disk?: string | null;
  /** ワークスペース上で未保存の変更があるか（T5-17）。 */
  readonly dirty?: boolean;
}

/** `open_project`・`create_project` の結果。 */
export interface OpenedProject {
  /** 作品を開くたびに単調増加するセッション ID（マルチウィンドウ間の古い操作を拒否する。T5-17）。 */
  readonly session_id?: number;
  readonly root: string;
  readonly title: string;
  readonly files: readonly SourceText[];
  readonly brackets: readonly Bracket[];
  readonly editor: EditorSettings;
  readonly assist: AssistData;
  readonly summary: Summary;
  /** 検証の段階1の診断（D043）。 */
  readonly checks: readonly IrDiagnostic[];
}

/**
 * `save_file` の結果。`text` は書いた本文（保存のときに付けた行IDを含む。D045）。
 * まだ取り込んでいない外部の変更があれば、書かずに `conflict`（`deleted` なら外部で消された）。
 */
export type SavedFile =
  | {
      readonly kind: "saved";
      readonly text: string;
      readonly assigned: number;
      /** 人が直した AI の行として、出自を `ai-edited` に書き足した行ID（T3-4）。 */
      readonly provenance: readonly string[];
      /** 出自の記録を読めなかった・書けなかった理由（保存は済んでいる）。 */
      readonly provenance_problem: string | null;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    }
  | { readonly kind: "conflict"; readonly deleted: boolean };

/** `reload_file` の結果。外部で消されていれば `text` は null。 */
export interface ReloadedFile {
  readonly text: string | null;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** `keep_mine` の結果。`disk` はディスクの内容（外部の内容。消されていれば null）。 */
export interface KeptFile {
  readonly disk: string | null;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** `add_chapter` の結果。 */
export interface AddedChapter {
  readonly file: string;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 外部の変更を取り込んだ結果（コアの `workspace::Change`）。 */
export type Change =
  | { readonly kind: "reloaded"; readonly file: string; readonly text: string }
  | { readonly kind: "added"; readonly file: string; readonly text: string }
  | { readonly kind: "removed"; readonly file: string }
  | {
      readonly kind: "conflict";
      readonly file: string;
      readonly deleted: boolean;
    }
  | { readonly kind: "unreadable"; readonly file: string }
  | { readonly kind: "layout" }
  | { readonly kind: "settings" }
  /** アイデアメモ（`ideas/*.md`）が外部で変わった（T2-6）。 */
  | { readonly kind: "ideas" }
  /** あらすじ（`plot/*.md`）が外部で変わった（T4-36）。 */
  | { readonly kind: "plot" }
  | { readonly kind: "provenance" }
  /** 外部のAIエージェントの提案（`ai/proposals/*.md`）が変わった（T3-8）。 */
  | { readonly kind: "proposals" }
  /** 行コメント（`notes/comments.yaml`）または多言語翻訳（`i18n/*.yaml`）が外部で変わった（T5-15）。 */
  | { readonly kind: "notes" };

/** `workspace-changed` の通知。 */
export interface WorkspaceChanged {
  readonly changes: readonly Change[];
  readonly brackets: readonly Bracket[];
  readonly title: string;
  readonly editor: EditorSettings;
  readonly assist: AssistData;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 補完の材料（コアの `assist::completion_data`。D047）。 */
export interface AssistData {
  readonly characters: readonly {
    readonly id: string;
    readonly name: string;
    readonly aliases: readonly string[];
  }[];
  readonly backgrounds: readonly string[];
  /** キャラクターIDごとの立ち絵の差分。 */
  readonly expressions: Readonly<Record<string, readonly string[]>>;
  readonly bgm: readonly string[];
  readonly se: readonly string[];
  readonly variables: readonly {
    readonly key: string;
    readonly type: string;
    readonly values: readonly string[];
  }[];
  readonly directives: readonly {
    readonly ja: string;
    readonly en: string;
    readonly args: string;
  }[];
  readonly positions: readonly string[];
  readonly bgm_stop: string;
}

/** エディタの入力補助の設定（`project.toml` の `[editor]`。D047）。 */
export interface EditorSettings {
  readonly normalize_ellipsis: boolean;
  readonly indent_narration: boolean;
}

/** 章の見出し（コアの `ir::ChapterTitle`、T4-18）。 */
export interface ChapterTitle {
  readonly file: string;
  readonly title: string | null;
}

/** シーンのアウトラインの1行（コアの `assist::OutlineItem`、T4-18、U14）。`start` はバイト位置。 */
export interface OutlineItem {
  readonly kind: "direction" | "choice" | "branch" | "exit";
  readonly text: string;
  readonly start: number;
}

/** 今のシーンの情報（文脈パネル。コアの `assist::SceneInfo`）。 */
export interface SceneInfo {
  readonly scene: string;
  /** シーンの頭の演出・選択・条件分岐・出口（T4-18）。 */
  readonly outline: readonly OutlineItem[];
  readonly characters: readonly {
    readonly id: string;
    readonly name: string;
    readonly first_person: string | null;
    readonly speech: string | null;
    readonly lines: number;
  }[];
  readonly variables: readonly {
    readonly key: string;
    readonly type: string | null;
    readonly reads: number;
    readonly writes: number;
  }[];
  readonly assets: readonly {
    readonly kind: "background" | "expression" | "bgm" | "se";
    readonly character: string | null;
    readonly name: string;
    readonly registered: boolean;
  }[];
}

// ---- 設定DBと変数（T1-10、D049） ----

/** JSONの値（設定DBのフロントマターの値）。 */
export type JsonValue =
  | null
  | boolean
  | number
  | string
  | readonly JsonValue[]
  | { readonly [key: string]: JsonValue };

/** 項目の型（コアの `bible::FieldType`）。 */
export type FieldKind =
  | {
      readonly kind:
        | "text"
        | "longtext"
        | "number"
        | "bool"
        | "date"
        | "select"
        | "multiselect"
        | "asset";
    }
  | { readonly kind: "ref"; readonly target: string }
  | { readonly kind: "list"; readonly item: FieldKind };

/** 型の項目の定義。 */
export interface FieldDef {
  readonly key: string;
  readonly label: string;
  /** 書かれたとおりの型。 */
  readonly type: string;
  readonly kind: FieldKind;
  readonly options: readonly string[];
}

/** 設定DBの型（`bible/types/<型>.yaml`）。 */
export interface EntryType {
  readonly id: string;
  readonly name: string;
  readonly builtin: string | null;
  readonly fields: readonly FieldDef[];
}

/** 設定DBの型のテンプレート（コアの `scaffold::TypeTemplateRow`。T4-9、D082）。 */
export interface TypeTemplate {
  /** 型IDの既定。 */
  readonly id: string;
  readonly name: string;
  /** 何に使う型か。 */
  readonly description: string;
  /** 項目の名前（並びのとおり）。 */
  readonly labels: readonly string[];
  /** `scn new` が作品フォルダに置く型か（置かないのは汎用）。 */
  readonly placed: boolean;
}

/** 型を作るときの元（コアの `typedef::TypeSource`。T4-9）。 */
export type TypeSource =
  | { readonly kind: "empty" }
  | { readonly kind: "template"; readonly id: string }
  | { readonly kind: "type"; readonly id: string };

/** 設定DBのエントリ（読めたもの）。 */
export interface Entry {
  readonly type_id: string;
  readonly id: string;
  readonly path: string;
  readonly fields: Readonly<Record<string, JsonValue>>;
  /** フロントマターのキーの位置（診断の位置と同じ）。 */
  readonly key_spans: Readonly<Record<string, readonly [number, number]>>;
  readonly body: string;
}

/** エントリのファイル（読めなかったものを含む）。 */
export interface EntryFile {
  readonly path: string;
  /** ファイルの内容。UTF-8で読めなければ null。 */
  readonly text: string | null;
  /** 読めたエントリ。読めなければ（E801・E802）null。 */
  readonly entry: Entry | null;
}

/** 設定DBの内容（`read_bible`）。 */
export interface BibleData {
  readonly character_type: string;
  readonly types: readonly EntryType[];
  readonly files: readonly EntryFile[];
  /** キャラクターIDごとの立ち絵の差分（素材カタログ）。 */
  readonly expressions: Readonly<Record<string, readonly string[]>>;
  /** キャラクターIDごとの、ファイルの無い差分（仮素材。T2-3）。 */
  readonly placeholders: Readonly<Record<string, readonly string[]>>;
}

/** 設定DBと変数を書いた結果（コアの `workspace::EntryEdit`・`AdoptEdit` と、エントリを作ったとき）。 */
export type EntryEdit =
  | {
      readonly kind: "saved";
      readonly text: string;
      /** 一括採用時のファイル変更（無変更なら空。一括 Undo に渡せる。T4-40）。 */
      readonly changes?: readonly FileChange[];
      /** 一括採用時の項目ごとの変更前→変更後差分（影響範囲スキャンへ渡せる。T4-41）。 */
      readonly diffs?: readonly FieldDiffItem[];
      /** 一括採用前の項目出自（一括 Undo で出自を正確に巻き戻す。T4-40）。 */
      readonly prior_provenance?: readonly PriorFieldProvenance[];
    }
  | { readonly kind: "conflict"; readonly text: string }
  | { readonly kind: "unsupported"; readonly message: string }
  | { readonly kind: "created"; readonly path: string };

/** 設定DB新規エントリ作成結果（`create_ai_entry_only`。T6-05・T6-06、D103）。 */
export interface EntryCreatedEdit {
  readonly path: string;
  readonly text: string;
  readonly written: readonly string[];
  readonly prior_provenance: readonly PriorFieldProvenance[];
}

export interface EntryCreatedResult extends SettingsWrittenExtra {
  readonly edit: EntryCreatedEdit;
  readonly bible: BibleData;
  readonly assist: AssistData;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 設定DBの一括 Undo 後に受け取るもの（`restore_bible_files`。T4-40、D096）。 */
export interface BibleRestored extends SettingsWrittenExtra {
  readonly edit: {
    readonly kind: "restored";
    readonly paths: readonly string[];
  };
  readonly bible: BibleData;
  readonly assist: AssistData;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 設定DBを書いた後に受け取るもの。 */
export interface BibleWritten extends SettingsWrittenExtra {
  readonly edit: EntryEdit;
  readonly bible: BibleData;
  readonly assist: AssistData;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 設定を書いた後に付いてくるもの（T4-3）：AI の項目と、その出自を書けなかった理由。 */
export interface SettingsWrittenExtra {
  readonly ai_fields?: readonly AiFieldRecord[];
  readonly provenance_problem?: string | null;
}

/** 企画書の下書き（コアの `ai::ConceptDraft`。T4-4）。 */
export interface ConceptDraft {
  readonly values: Readonly<Record<string, JsonValue>>;
  readonly body: string | null;
}

/** 設定の下書きのエントリ 1 件（コアの `ai::EntryDraft`。T4-5・T6-04）。 */
export interface EntryDraft {
  readonly type: string;
  readonly id: string;
  readonly name: string;
  readonly fields: Readonly<Record<string, JsonValue>>;
  readonly body: string | null;
}

/** 設定の下書き（コアの `ai::EntriesDraft`。T4-5）。 */
export interface EntriesDraft {
  readonly entries: readonly EntryDraft[];
}

/** 設定の下書きを書いた結果（コアの `workspace::EntriesWritten`。T4-5）。 */
export interface EntriesWritten {
  readonly created: readonly string[];
  readonly files: readonly FieldsWritten[];
  readonly notes: readonly string[];
  readonly provenance_problem: string | null;
}

/** 設定の下書きを書いた後の応答。 */
export interface EntriesWrittenResult extends SettingsWrittenExtra {
  readonly edit: EntriesWritten;
  readonly assist: AssistData;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 値のある項目への AI の案（コアの `ai::FieldProposal`。T4-4）。本文は key が `#body`。 */
export interface FieldProposal {
  readonly file: string;
  readonly key: string;
  readonly current: JsonValue;
  readonly proposed: JsonValue;
}

/** 企画書・エントリに AI の下書きを書いた結果（コアの `workspace::FieldsWritten`。T4-4）。 */
export interface FieldsWritten {
  readonly file: string;
  readonly text: string;
  readonly written: readonly string[];
  readonly proposals: readonly FieldProposal[];
  readonly notes: readonly string[];
  readonly provenance_problem: string | null;
}

/** 下書きを書いた後の応答（書いた結果と、設定を書いた後に返すもの）。 */
export interface FieldsWrittenResult extends SettingsWrittenExtra {
  readonly edit: FieldsWritten;
  readonly assist: AssistData;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 企画書と設定DBの AI の項目（コアの出自の記録。T4-3）。 */
export interface AiFieldRecord {
  readonly file: string;
  readonly key: string;
  readonly origin: string;
}

/** 本文の中の位置（コアの `index::Location`）。 */
export interface Location {
  readonly scene: string;
  readonly file: string;
  readonly span: readonly [number, number];
}

/** 変数の一覧の1行（コアの `bible::VariableRow`）。 */
export interface VariableRow {
  readonly key: string;
  readonly declared: boolean;
  readonly type: string | null;
  readonly values: readonly string[];
  readonly default: string | null;
  readonly range: readonly [number, number] | null;
  readonly scope: string | null;
  readonly desc: string | null;
  /** `variables.yaml` の中の宣言の位置。 */
  readonly span: readonly [number, number] | null;
  readonly reads: readonly Location[];
  readonly writes: readonly Location[];
}

/** 項目の参照（コアの `bible::EntryRef`）。 */
export interface EntryRef {
  readonly field: string;
  readonly label: string;
  readonly kind: "entry" | "scene";
  readonly type_id: string | null;
  readonly id: string;
  readonly name: string | null;
  readonly path: string | null;
  readonly exists: boolean;
}

/** エントリの逆引き（コアの `bible::EntryUsage`）。 */
export interface EntryUsage {
  readonly character: boolean;
  readonly scenes: readonly {
    readonly scene: string;
    readonly title: string;
    readonly file: string;
    readonly span: readonly [number, number];
    readonly count: number;
  }[];
  readonly lines: number;
  readonly first: string | null;
  readonly refs_out: readonly EntryRef[];
  readonly refs_in: readonly EntryRef[];
  readonly variables: readonly VariableRow[];
  /** AIに渡す内容（コアの `ai::entry_context`、T3-6）。 */
  readonly ai: EntryAiContext | null;
}

/** 設定DBのエントリが AI タスクの文脈に渡る内容（コアの `ai::EntryContext`）。 */
export interface EntryAiContext {
  /** キャラクターとして（登場するシーンで）渡る。いいえなら用語として（名前が出るシーンで）。 */
  readonly character: boolean;
  /** 全部を渡すときの部分（項目のラベルと字数）。 */
  readonly parts: readonly { readonly label: string; readonly chars: number }[];
  /** このエントリを文脈に入れるタスク。 */
  readonly tasks: readonly {
    readonly id: string;
    readonly name: string;
    readonly labels: readonly string[];
    readonly chars: number;
  }[];
}

/** 変数の画面の内容（`read_variables`）。 */
export interface VariablesData {
  /** `variables.yaml` の内容（無ければ null）。 */
  readonly text: string | null;
  readonly rows: readonly VariableRow[];
}

/** `variables.yaml` を書いた後に受け取るもの。 */
export interface VariablesWritten {
  readonly edit: EntryEdit;
  readonly variables: VariablesData;
  readonly assist: AssistData;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 環境設定の「この作品」のページに出す `project.toml` の値（T4-25、N6）。無いキーは null（括弧は既定の「」）。 */
export interface ProjectSettings {
  readonly title: string | null;
  readonly start_scene: string | null;
  readonly brackets: readonly {
    /** 開き括弧と閉じ括弧の2文字。 */
    readonly pair: string;
    readonly style: string;
  }[];
  readonly screen: { readonly width: number; readonly height: number } | null;
  readonly message_window: {
    readonly lines: number;
    readonly chars_per_line: number;
  } | null;
  readonly editor: EditorSettings;
  /** `project.toml` の診断（コードと文）。 */
  readonly problems: readonly string[];
}

/** `project.toml` の1つのキーの修正方法（コアの `projectedit::SettingEdit`）。`value` が null なら消す。 */
export interface SettingEdit {
  readonly path: readonly string[];
  readonly value: string | number | boolean | null;
}

/** `project.toml` を直した後に受け取るもの（外部で変わったときの通知と同じものと、読み直した値）。 */
export interface ProjectSettingsWritten {
  readonly edit: EntryEdit;
  readonly settings: ProjectSettings;
  readonly title: string;
  readonly brackets: readonly Bracket[];
  readonly editor: EditorSettings;
  readonly assist: AssistData;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** エディタの表示：執筆表示（記号を畳む）か、ソース表示（生のテキスト）か（D046）。 */
export type ViewMode = "writing" | "source";

export interface RecentProject {
  readonly path: string;
  readonly title: string;
}

/** 開発用の設定（リリースビルドでは project は null、measure_ipc は false）。 */
export interface DevSettings {
  readonly project: string | null;
  readonly measure_ipc: boolean;
}

// ---- 台本（T1-12、D051） ----

/** 数（全体のうち、着いた・選べた数。コアの `playthrough::Coverage`）。 */
export interface Coverage {
  readonly reached: number;
  readonly total: number;
}

/** 思考量（コアの `ai::Effort`。T4-28）。 */
export type AiEffort = "low" | "medium" | "high";

/** 用途別の役割プロファイル（コアの `ai::ModelRole`。T6-07、D104）。 */
export type AiModelRole = "fast" | "writing" | "precise";

/** 役割・比較スロットにおける思考量の上書き（コアの `ai::EffortOverride`。T6-07・T6-09、D104）。 */
export type AiEffortOverride = "inherit" | "off" | "low" | "medium" | "high";

/** AI 呼び出しのトークン使用量（コアの `ai::Usage`。T6-02・T6-08）。 */
export interface AiUsage {
  readonly input_tokens: number;
  readonly output_tokens: number;
  readonly cached_input_tokens?: number;
  readonly cache_creation_input_tokens?: number;
  readonly estimated: boolean;
}

/** シーン要約キャッシュの 1 件（コアの `ai::CachedSummary`。T6-09 Undo 復元用）。 */
export interface CachedSummary {
  readonly hash: string;
  readonly summary: string;
}

/** 役割別モデルプロファイルの状態（コアの `ai::RoleStatus`。T6-07、D104）。 */
export interface AiRoleStatus {
  readonly role: AiModelRole;
  readonly label: string;
  readonly connection: string | null;
  readonly model: string | null;
  readonly expected_via: AiVia | null;
  readonly expected_provider: AiProvider | null;
  readonly effort: AiEffortOverride;
  readonly context_tokens: number | null;
  readonly output_tokens: number | null;
  readonly effective_model: string | null;
  readonly effective_effort: AiEffort | null;
  readonly effective_context_tokens: number | null;
  readonly effective_output_tokens: number | null;
  readonly cloud: boolean | null;
  readonly allowed: boolean;
  readonly via: AiVia | null;
  readonly destination: string | null;
  readonly execution_signature: string | null;
  readonly has_key: boolean;
  readonly needs_key: boolean;
  readonly problem: string | null;
  readonly task_names: readonly string[];
  readonly local_task_names: readonly string[];
}

/** 並列比較・直接実行向けのターゲット指定（コアの `ai::RunTargetOverride`。T6-09、D104）。 */
export type AiRunTargetOverride =
  | { readonly kind: "role"; readonly role: AiModelRole }
  | {
      readonly kind: "connection";
      readonly connection: string;
      readonly model?: string | null;
      readonly expected_via?: AiVia | null;
      readonly expected_provider?: AiProvider | null;
      readonly effort?: AiEffortOverride;
      readonly context_tokens?: number | null;
      readonly output_tokens?: number | null;
    };

/** この端末での呼び方（コアの `ai::Via`。T4-26、D094）。 */
export type AiVia = "api" | "claude-code" | "codex" | "agy";

/** 外部 CLI を確認した結果（`ai_cli_check`。T4-26、D094）。 */
export interface AiCliCheck {
  readonly path: string;
  readonly version: string;
  /** ログインしているか（分からなければ null）。 */
  readonly logged_in: boolean | null;
}

/** 接続先に入っているモデルの一覧（`ai_models`。T4-23）。`base_url` は依頼した URL。 */
export interface AiModels {
  readonly base_url: string;
  /** 名前の順。読めなければ null。 */
  readonly names: readonly string[] | null;
  readonly error: string | null;
}

/** エンディングの到達条件（コアの `playthrough::EndingReach`）。 */
export interface EndingReach {
  readonly id: string;
  readonly scene: string;
  readonly reached: boolean;
  readonly states: number;
  /** 選択肢のいちばん少ない経路で選ぶ選択肢の表示文。 */
  readonly example: readonly string[];
  /** 着いたときの、流れに関わる変数の値（多ければ先頭だけ）。 */
  readonly values: Readonly<
    Record<string, readonly (boolean | number | string)[]>
  >;
  /** 値が多くて、`values` に書ききれなかった変数。 */
  readonly more: readonly string[];
}

/** AIが書いた行（`ai_lines`、T3-4）。 */
export interface AiLines {
  /** 行IDから、今の出自（`ai`・`ai-edited`）。 */
  readonly lines: Readonly<Record<string, string>>;
  readonly counts: {
    /** 本文の、行IDのある行。 */
    readonly lines: number;
    readonly ai: number;
    readonly ai_edited: number;
  };
  /** 出自の記録の読めない行の数。 */
  readonly problems: number;
  /** 企画書と設定DB・実制作（翻訳・行メモ）の AI の項目（T4-3・T6-11・T6-12）。 */
  readonly fields: readonly AiFieldRecord[];
  readonly field_counts: { readonly ai: number; readonly ai_edited: number };
  /** 実制作ファイル（`i18n/*.yaml`・`notes/comments.yaml`）の AI 項目件数（T6-11・T6-12）。 */
  readonly production_counts?: {
    readonly ai: number;
    readonly ai_edited: number;
  };
}

/** AIの接続の種類（`openai-compatible` か `anthropic`。D093）。 */
export type AiProvider = "openai-compatible" | "anthropic";

/** AIの接続先の様子（コアの `ai::ConnectionStatus`、T3-5、D093）。キーそのものは持たない。 */
export interface AiConnection {
  readonly name: string;
  /** `project.toml` に書かれた接続先か（偽なら組み込みの `local`・`cloud`）。 */
  readonly in_project: boolean;
  /** `openai-compatible` か `anthropic`（書かれていなければ `openai-compatible`）。 */
  readonly provider: string;
  /** `project.toml` に書かれた接続の種類（組み込みでは null）。 */
  readonly project_provider: string | null;
  /** この端末での接続の種類の上書き。 */
  readonly override_provider: AiProvider | null;
  /** 使う URL とモデル（この端末の上書きを重ねたもの）。 */
  readonly base_url: string | null;
  readonly model: string | null;
  /** `project.toml` に書かれた値。 */
  readonly project_base_url: string | null;
  readonly project_model: string | null;
  /** この端末の上書き。 */
  readonly override_base_url: string | null;
  readonly override_model: string | null;
  /** クラウド（ローカルと LAN 以外）の行き先。 */
  readonly cloud: boolean;
  /** 行き先（キーとクラウドの制限の単位）。解決できなければ null。 */
  readonly endpoint: string | null;
  /** 送信先（行き先・モデル・呼び方。解決でき仮モデル名でないとき。接続テストの確認照合に使う。D093）。 */
  readonly destination: string | null;
  /** この端末から送ってよい（ローカル・クラウドとも既定で真。環境設定で無効にできる）。 */
  readonly allowed: boolean;
  /** クラウドへ送る前に毎回送信内容を確認するか（既定は偽）。 */
  readonly confirm_before_send: boolean;
  readonly has_key: boolean;
  readonly needs_key: boolean;
  /** この端末での呼び方と、書いた CLI の場所（T4-26、D094）。 */
  readonly via: AiVia;
  readonly cli: string | null;
  /** 呼び方ごとに保存した CLI の場所（タブ切替時の復元用。D094）。 */
  readonly cli_paths?: Readonly<Partial<Record<AiVia, string>>>;
  /** 外部 CLI（Claude Code・Codex・AGY）を選べる接続先か（D094）。 */
  readonly cli_supported: boolean;
  /** コンテキスト長（解決できたときだけ）、project.toml の値、この端末の上書き（T4-1）。 */
  readonly context_tokens: number | null;
  readonly project_context_tokens: number | null;
  readonly override_context_tokens: number | null;
  /**
   * 出力トークンの上限（解決できたときだけ。書いていなければコンテキスト長から決めた値）、project.toml の値、この端末の
   * 上書き（T4-10）。
   */
  readonly output_tokens: number | null;
  readonly project_output_tokens: number | null;
  readonly override_output_tokens: number | null;
  /** 構造化出力を使うか（解決できたときだけ）、project.toml の値、この端末の上書き（T4-2）。 */
  readonly structured_output: boolean | null;
  readonly project_structured_output: boolean | null;
  readonly override_structured_output: boolean | null;
  /** 思考量（この端末の上書き。無ければ送らない。T4-28）。 */
  readonly effort: AiEffort | null;
  /** 解決できない理由。 */
  readonly problem: string | null;
  /** URL の書き方の通知（パスが無い。コアの `missing_path_hint`、T3-1）。 */
  readonly url_hint: string | null;
  readonly is_default: boolean;
  /** 「接続を試す」で送る内容。 */
  readonly test_preview: string | null;
}

export interface AiConnections {
  readonly connections: readonly AiConnection[];
  /** 用途別の役割モデルプロファイル（高速／執筆／精密。T6-07、D104）。 */
  readonly roles?: readonly AiRoleStatus[];
  /** 有効な役割プロファイルが 1 件以上設定されているか（T6-07）。 */
  readonly has_active_roles?: boolean;
  /** この端末で全タスク一括に選んだ接続先（null なら役割またはタスク定義どおり。D093・D104）。 */
  readonly active_connection: string | null;
  /** クラウドへ送る前に毎回送信内容を確認するか（D093。既定は偽）。 */
  readonly cloud_confirm: boolean;
  /** タスク個別の接続先・役割の上書きの件数（D093・D104）。 */
  readonly task_override_count: number;
  /** 端末の設定を読めなかった。 */
  readonly settings_problem: string | null;
  /** キーチェーンを読めなかった。 */
  readonly key_problem: string | null;
}

/** 「接続を試す」の結果。 */
export interface AiTestResult {
  readonly text: string;
  readonly usage: {
    readonly input_tokens: number;
    readonly output_tokens: number;
    /** キャッシュから読まれた入力トークン数（`input_tokens` の内数。T6-02）。 */
    readonly cached_input_tokens?: number;
    /** キャッシュへ新規書き込みされた入力トークン数（`input_tokens` の内数。T6-02）。 */
    readonly cache_creation_input_tokens?: number;
    /** 応答に数が無く、文字数から見積もった。 */
    readonly estimated: boolean;
  };
  readonly stop_reason: string | null;
  /** 思考内容の字数（本文から除いたもの。T4-2）。 */
  readonly thinking_chars: number;
  readonly elapsed_ms: number;
}

/** AIタスクの定義（コアの `ai::AiTask`、T3-6）。 */
export interface AiTask {
  readonly id: string;
  readonly path: string;
  readonly name: string;
  readonly level: "review" | "propose" | "generate" | "auto";
  readonly model: string | null;
  readonly context: readonly {
    readonly kind: string;
    readonly fields?: readonly string[] | null;
  }[];
  readonly output:
    | "findings"
    | "summary"
    | "diff"
    | "proposals"
    | "draft"
    | "ideas"
    | "concept"
    | "entries"
    | "idea_candidates"
    | "plot"
    | "plot_candidates"
    | "field_candidates"
    | "entry_questions"
    | "dialogue"
    | "impact_findings"
    | "continuation_candidates"
    | "translations"
    | "acting_notes";
  readonly scope: string | null;
  readonly branch: string | null;
  readonly checks: readonly string[];
  readonly max_iterations: number | null;
  readonly budget_tokens: number | null;
  readonly prompt: string | null;
}

/** AI実行の画面のタスク（`ai_tasks`）。 */
export interface AiTaskInfo {
  readonly task: AiTask;
  /** 使う接続先（解決できなければ null）。 */
  readonly connection: {
    readonly name: string;
    readonly model: string;
    /** 送信先（エンドポイントとモデル）。人がクラウドへ送ることを確認する単位（T4-1）。 */
    readonly destination: string;
    /** 実行条件フィンガープリント（モデル・思考量・コンテキスト長・構造化出力を含む。T6-07、D104）。 */
    readonly execution_signature?: string;
    /** 解決済みの思考量（役割オーバーレイ適用後。T6-07）。 */
    readonly effort?: AiEffort | null;
    readonly cloud: boolean;
    readonly allowed: boolean;
    readonly confirm_before_send: boolean;
    readonly context_tokens: number;
    readonly output_tokens?: number | null;
  } | null;
  readonly connection_problem: string | null;
  /** 接続先をどこで決めたか（個別・一括・役割・自動・定義・既定。T4-1、D093、T6-07、D104）。接続先が無ければ null。 */
  readonly source:
    | "machine"
    | "global"
    | "role"
    | "fallback"
    | "task"
    | "default"
    | null;
  /** タスク種別に対する既定の役割（T6-07）。 */
  readonly default_role?: AiModelRole;
  /** 実際に適用された役割プロファイル（無ければ null。T6-07）。 */
  readonly effective_role?: AiModelRole | null;
  /** この端末でタスク個別に選んだ役割の上書き（無ければ null。T6-07）。 */
  readonly role_override?: AiModelRole | null;
  /** この端末で選んだ接続先の名前（選んでいなければ null。作品に無い名前のこともある）。 */
  readonly override: string | null;
  /** まだ実行できない段階の理由（提案・生成・自律）。 */
  readonly unsupported: string | null;
}

/** タスクに選べる接続先（`ai_tasks` の `connections`。T4-1、D093）。`cloud` は解決できなければ null。 */
export interface AiConnectionChoice {
  readonly name: string;
  readonly cloud: boolean | null;
  readonly ready?: boolean;
  readonly via?: AiVia;
  readonly provider?: AiProvider | null;
}

/** 組み立てた文脈（コアの `ai::Assembled`）。 */
export interface AiAssembled {
  readonly task: string;
  readonly scene: string | null;
  readonly context_tokens: number;
  /** 出力トークンの上限（`max_tokens`。T4-10）。 */
  readonly output_tokens: number;
  readonly limit: number;
  readonly sections: readonly {
    readonly item: string;
    readonly title: string;
    readonly text: string;
    readonly tokens: number;
  }[];
  readonly trimmed: readonly {
    readonly item: string;
    readonly title: string;
    readonly tokens: number;
    readonly how: "removed" | "shortened";
  }[];
  readonly notes: readonly string[];
  readonly system: string;
  readonly user: string;
  readonly stable_prefix_bytes?: number | null;
  readonly fixed_prefix?: boolean;
  readonly structured?: boolean;
  readonly tokens: number;
  readonly problem: string | null;
}

/** 実制作タスク準備時の追加メタ情報（チャンク残数・YAML `#` コメント警告・送信カテゴリ開示。T6-11・T6-12、D105）。 */
export interface AiProductionPrepareMeta {
  readonly target_line_ids: readonly string[];
  readonly total_eligible_lines: number;
  readonly remaining_line_ids: readonly string[];
  readonly next_chunk_line_ids?: readonly string[];
  readonly duplicate_ids_in_scene: readonly string[];
  readonly has_yaml_comments: boolean;
  readonly disclosure_categories: readonly string[];
}

/** 実行する前に見る内容（実行可能な状態。`ai_prepare`）。 */
export interface AiPreparedReady {
  readonly nothing_to_do?: false;
  readonly nothing_to_do_reason?: null;
  /** 送信内容の要約値。クラウドへは、これを添えて依頼したときだけ送る（コアが組み立て直して照合する）。 */
  readonly digest: string;
  readonly assembled: AiAssembled;
  /** 適用された役割プロファイル（無ければ null。T6-07）。 */
  readonly role?: AiModelRole | null;
  /** 実制作タスク（翻訳・演技メモ）の準備メタ情報（T6-11・T6-12）。 */
  readonly production_meta?: AiProductionPrepareMeta | null;
  readonly connection: {
    readonly name: string;
    readonly model: string;
    /** 送信先（行き先・モデル・呼び方）。接続先が変わった古い事前確認を見分ける（D093）。 */
    readonly destination: string;
    /** 実行条件フィンガープリント（思考量・予算変化も検知。T6-07、D104）。 */
    readonly execution_signature?: string;
    readonly cloud: boolean;
    readonly allowed: boolean;
    readonly confirm_before_send?: boolean;
    /** 構造化出力（返す形の JSON Schema）を付けて送る（T4-2）。 */
    readonly structured: boolean;
    /** 思考量（T4-28・T6-07。無ければ送らない）。 */
    readonly effort: AiEffort | null;
  };
}

/** 対象行 0 件でモデル解決・トークン消費を行わずに完了した `ai_prepare` 応答（T6-11・T6-12、D105）。 */
export interface AiPreparedNoTargets {
  readonly nothing_to_do: true;
  readonly nothing_to_do_reason: string;
  readonly digest: null;
  readonly assembled: null;
  readonly role: null;
  readonly connection: null;
  readonly production_meta?: null;
}

/** 実行する前に見る内容（`ai_prepare`）。 */
export type AiPrepared = AiPreparedReady | AiPreparedNoTargets;

/** AIの指摘（コアの `ai::Finding`）。 */
export interface AiFinding {
  readonly line: string | null;
  readonly scene: string | null;
  readonly severity: "error" | "warning" | "info";
  readonly message: string;
  readonly file: string | null;
  readonly span: readonly [number, number] | null;
  readonly unresolved: boolean;
}

/** AIタスクの実行の結果（コアの `ai::RunOutcome`）。 */
export interface AiRunOutcome {
  readonly task: string;
  readonly scene: string | null;
  readonly connection: string;
  readonly model: string;
  readonly findings: readonly AiFinding[];
  readonly summary: string | null;
  /** 提案（`output: diff`。T3-8）。 */
  readonly proposals: readonly AiProposal[];
  /** 生成の下書き（書き込む本文の行。T3-9）。 */
  readonly draft: readonly string[];
  /** 提案ノード（`output: proposals`。T3-10）。 */
  readonly branches: readonly BranchProposal[];
  /** ルートの骨格（足すスタブのシーン。T3-10）。 */
  readonly skeleton: readonly SkeletonScene[];
  /** アイデアメモの分類案（`output: ideas`。T3-10）。 */
  readonly ideas: readonly IdeaSuggestion[];
  /** アイデアの候補（`output: idea_candidates`。T4-29）。足すのは別（`add_ai_ideas`）。 */
  readonly idea_candidates: readonly IdeaCandidate[];
  /** 企画書の下書き（`output: concept`。T4-4）。書くのは別（`write_concept_draft`）。 */
  readonly concept: ConceptDraft | null;
  /** 設定の下書き（`output: entries`。T4-5）。書くのは別（`write_entries_draft`）。 */
  readonly entries: EntriesDraft | null;
  /** あらすじ（`output: plot`。T4-37）。書くのは別（`write_plot_draft`）。 */
  readonly plot: string | null;
  /** カード案（`output: plot_candidates`。T4-38）。足すのと要約の採用は人の操作。 */
  readonly plot_candidates: readonly PlotCandidate[];
  /** 設定DBエントリの項目候補（`output: field_candidates`。T4-39、D095）。 */
  readonly field_candidates: readonly FieldCandidate[];
  /** 設定DBエントリへの問い返し質問（`output: entry_questions`。T4-39、D095）。 */
  readonly entry_questions: readonly EntryQuestion[];
  /** 試し掛け合いの本文（`output: dialogue`。T4-39、D095）。 */
  readonly dialogue: string | null;
  /** 影響範囲スキャンの指摘（`output: impact_findings`。T4-41、D096）。 */
  readonly impact_findings: readonly ImpactFinding[];
  /** カーソル位置の続き複数方向提案（`output: continuation_candidates`。T5-07、D098）。 */
  readonly continuation_candidates: readonly ContinuationCandidate[];
  /** AI 多言語翻訳提案（`output: translations`。T6-11、D105）。 */
  readonly translations?: readonly TranslationProposalItem[];
  /** 翻訳要求行のうちモデル応答から欠落した行 ID（T6-11、D105）。 */
  readonly missing_line_ids?: readonly string[];
  /** AI 収録演技メモ提案（`output: acting_notes`。T6-12、D105）。 */
  readonly acting_notes?: readonly ActingNoteProposalItem[];
  /** 対象行 0 件でトークン消費ゼロで終了したか（T6-11・T6-12、D105）。 */
  readonly nothing_to_do?: boolean;
  readonly nothing_to_do_reason?: string | null;
  /** 実制作タスクのチャンク残数・開示カテゴリ（T6-11・T6-12）。 */
  readonly production_meta?: AiProductionPrepareMeta | null;
  readonly unread: readonly string[];
  readonly text: string;
  readonly completion: {
    readonly usage: {
      readonly input_tokens: number;
      readonly output_tokens: number;
      readonly cached_input_tokens?: number;
      readonly cache_creation_input_tokens?: number;
      readonly estimated: boolean;
    };
    readonly stop_reason: string | null;
  };
  /** JSON パース失敗からの 1 回自動修復リトライで結果を採用したか（T6-04、D102）。 */
  readonly repaired?: boolean;
  /** JSON 自動修復リトライを試行したか（T6-04、D102）。 */
  readonly repair_attempted?: boolean;
  /** 固定プレフィックスで送信したか（T6-10）。 */
  readonly fixed_prefix?: boolean;
  /** 入力文脈のダイジェスト（T6-10）。 */
  readonly input_digest?: string | null;
  /** 実行所要時間（ミリ秒。T6-08・T6-09）。 */
  readonly elapsed_ms?: number;
  /** 適用された役割プロファイル（T6-07・T6-08）。 */
  readonly role?: AiModelRole | null;
  /** 実行履歴の保存に失敗した理由（非致命。T6-08）。 */
  readonly history_problem?: string | null;
  /** シーンの要約をキャッシュに書けなかった理由。 */
  readonly summary_problem: string | null;
}

/** 提案ノード（コアの `ai::BranchProposal`、T3-10）：対象のシーンに足す選択肢と、その行き先。 */
export interface BranchProposal {
  readonly name: string;
  readonly from: string;
  readonly label: string;
  readonly effects: readonly string[];
  readonly target: string;
  readonly stubs: readonly {
    readonly id: string;
    readonly title: string;
    readonly summary: string | null;
  }[];
  readonly reason: string | null;
  /** 採用できない理由。 */
  readonly problems: readonly string[];
}

/** ルートの骨格の1つのシーン（コアの `ai::SkeletonScene`、T3-10）。 */
export interface SkeletonScene {
  readonly id: string;
  readonly title: string;
  readonly summary: string | null;
  readonly route: string | null;
  readonly lines: readonly string[];
}

/** ネタ出しのアイデアの候補（コアの `ai::IdeaCandidate`。T4-29）。 */
export interface IdeaCandidate {
  readonly title: string;
  readonly body: string;
  readonly tags: readonly string[];
}

/** カード案（コアの `ai::PlotCandidate`。T4-38）。 */
export interface PlotCandidate {
  readonly title: string;
  /** 1行の要約。 */
  readonly summary: string;
  readonly reason: string;
}

/** 設定DBエントリの1項目の更新案（コアの `ai::FieldCandidateItem`。T4-39、D095）。 */
export interface FieldCandidateItem {
  readonly key: string;
  readonly value: JsonValue;
}

/** 設定DBエントリの項目群の候補1案（コアの `ai::FieldCandidate`。T4-39、D095）。 */
export interface FieldCandidate {
  readonly label: string;
  readonly reason: string | null;
  readonly fields: readonly FieldCandidateItem[];
}

/** 設定DBエントリへの問い返し質問1件（コアの `ai::EntryQuestion`。T4-39、D095）。 */
export interface EntryQuestion {
  readonly question: string;
  readonly intent: string | null;
  readonly keys: readonly string[];
}

/** AI の項目案を採用するときの反映方法（コアの `workspace::FieldAdoptMode`。T4-39、D095）。 */
export type FieldAdoptMode = "replace" | "append" | "add_unique";

/** AI の項目案の採用1件（コアの `workspace::FieldAdoptItem`。T4-39、D095）。 */
export interface FieldAdoptItem {
  readonly key: string;
  readonly value: JsonValue;
  readonly mode: FieldAdoptMode;
}

/** 本文の行採用前の出自スナップショット（シーン修正 Undo 用。T5-05）。 */
export interface PriorLineProvenance {
  readonly line: string;
  readonly origin: string | null;
  readonly task: string;
  readonly model: string;
}

/** 項目採用前の出自スナップショット（一括 Undo 用。コアの `workspace::PriorFieldProvenance`。T4-40、D096）。 */
export interface PriorFieldProvenance {
  readonly file: string;
  readonly key: string;
  readonly origin: string | null;
  readonly task: string;
  readonly model: string;
}

/** 設定項目の「変更前 → 変更後」差分1件（コアの `ai::FieldDiffItem`。T4-41、D096）。 */
export interface FieldDiffItem {
  readonly key: string;
  readonly before: JsonValue | null;
  readonly after: JsonValue | null;
}

/** 影響先の種別（コアの `ai::ImpactTargetKind`。T4-41、D096）。 */
export type ImpactTargetKind =
  | "scene"
  | "synopsis"
  | "character"
  | "relationship"
  | "foreshadow"
  | "entry";

/** 影響範囲スキャンの指摘1件（コアの `ai::ImpactFinding`。T4-41、D096）。 */
export interface ImpactFinding {
  readonly target_kind: ImpactTargetKind;
  readonly target_id: string | null;
  readonly target_label: string;
  readonly file: string | null;
  readonly span: readonly [number, number] | null;
  readonly line: string | null;
  readonly severity: "error" | "warning" | "info";
  readonly message: string;
  readonly suggestion: string | null;
  readonly unresolved: boolean;
}

/** コアの逆引きで求めた影響シーン1件（T4-41）。 */
export interface ImpactSceneRef {
  readonly scene: string;
  readonly title: string;
  readonly file: string;
  readonly route: string | null;
  readonly span: readonly [number, number];
  readonly count: number;
  readonly summary: string;
  readonly mention_only?: boolean;
}

/** コアの逆引きで求めた影響あらすじ1件（T4-41）。 */
export interface ImpactSynopsisRef {
  readonly file: string;
  readonly route: string | null;
  readonly direct_mention: boolean;
  readonly excerpt: string;
}

/** コアの逆引きで求めた関連エントリ1件（T4-41）。 */
export interface ImpactEntryRef {
  readonly target_kind: ImpactTargetKind;
  readonly type_id: string;
  readonly type_name: string;
  readonly id: string;
  readonly name: string;
  readonly path: string;
  readonly relation: string;
}

/** コアの逆引きで求めた影響範囲の全体（コアの `ai::ImpactScope`。T4-41、D096）。 */
export interface ImpactScope {
  readonly entry_path: string;
  readonly entry_id: string;
  readonly entry_name: string;
  readonly entry_type: string;
  readonly scenes: readonly ImpactSceneRef[];
  readonly synopses: readonly ImpactSynopsisRef[];
  readonly related_entries: readonly ImpactEntryRef[];
  readonly variables: readonly string[];
  readonly diffs: readonly FieldDiffItem[];
}

/** スナップショット退避の結果（`snapshot_entry`。T4-40、D096）。 */
export interface EntrySnapshotResult {
  readonly file: string;
  readonly text: string;
  readonly provenance_problem: string | null;
}

/** カード案を出す位置（コアの `ai::PlotAt`。T4-38）：そのカードの差し替え・直前・直後。 */
export type PlotAt =
  | { readonly kind: "replace"; readonly scene: string }
  | { readonly kind: "before"; readonly scene: string }
  | { readonly kind: "after"; readonly scene: string };

/** ネタ出しの依頼（コアの `ai::IdeaRequest`。T4-29）。 */
export interface IdeaRequest {
  readonly direction: string;
  readonly count: number;
}

/** 候補をメモにした結果（`add_ai_ideas`）。 */
export interface AiIdeasAdded {
  readonly added: readonly { readonly file: string; readonly text: string }[];
  readonly ai_fields: readonly {
    readonly file: string;
    readonly key: string;
    readonly origin: string;
  }[];
  readonly provenance_problem: string | null;
}

/** アイデアメモの分類案（コアの `ai::IdeaSuggestion`、T3-10）。 */
export interface IdeaSuggestion {
  readonly file: string;
  readonly status: string | null;
  readonly tags: readonly string[];
  readonly reason: string | null;
}

/** シーン要約とメタ情報の summary のずれ（コアの `ai::SummaryDrift`、T3-10）。 */
export interface SummaryDrift {
  readonly scene: string;
  readonly title: string;
  readonly file: string;
  readonly current: string | null;
  readonly proposed: string;
  readonly diff: readonly AiDiffPart[];
}

/** 軽量 1 往復リファインの依頼（コアの `ai::RefineRequest`。T6-05、D103）。 */
export interface RefineRequest {
  readonly previous: string;
  readonly instruction: string;
  readonly target_label?: string | null;
  readonly stub_base_scene_text?: string | null;
}

/** 指摘・診断修正用の補足引数（コアの `ai::FindingFixHint`。T6-06、D103）。 */
export interface FindingFixHint {
  readonly source: string;
  readonly code?: string | null;
  readonly message: string;
  readonly hint?: string | null;
  readonly target_entry_type?: string | null;
  readonly target_entry_id?: string | null;
  readonly target_entry_name?: string | null;
  readonly ref_field_key?: string | null;
  readonly target_scene_id?: string | null;
  readonly target_ending_id?: string | null;
}

/** `finding_fix_scene` 構造化リクエスト（コアの `ai::FindingFixSceneRequest`。T6-06、D103）。 */
export interface FindingFixSceneRequest {
  readonly kind: "finding_fix_scene";
  readonly source: string;
  readonly scene: string;
  readonly line?: string | null;
  readonly excerpt?: string | null;
  readonly code?: string | null;
  readonly message: string;
  readonly hint?: string | null;
  readonly strict_line_scope?: boolean;
}

/** ストリーミング途中表示のフェーズ（コアの `ai::StreamPhase`。T6-05、D103）。 */
export type AiStreamPhase = "thinking" | "text" | "repairing";

/** Tauri `ai-run-progress` イベントのペイロード（後方互換維持。T6-05、D103）。 */
export interface AiRunProgress {
  readonly run: number;
  readonly seq?: number;
  readonly attempt?: number;
  readonly phase?: AiStreamPhase;
  readonly chars: number;
  readonly thinking: boolean;
  readonly delta?: string;
  readonly reset?: boolean;
}

/** 検証画面での W504 接続元シーン候補 1 件（コアの `ai::SceneChoiceOption`。T6-06、D103）。 */
export interface SceneChoiceOption {
  readonly id: string;
  readonly title: string;
  readonly file: string;
}

/** 検証診断 1 件に対する修正アクション（コアの `ai::DiagnosticFixAction`。T6-06、D103）。 */
export type DiagnosticFixAction =
  | {
      readonly kind: "scene_diff";
      readonly label: string;
      readonly scene: string;
      readonly line: string;
      readonly excerpt: string;
      readonly strict_line_scope: boolean;
    }
  | {
      readonly kind: "quickfix_w406";
      readonly label: string;
      readonly file: string;
      readonly span: readonly [number, number];
      readonly symbol: string;
      readonly halfwidth_preview: string;
      readonly escape_preview: string;
    }
  | {
      readonly kind: "entry_overhaul";
      readonly label: string;
      readonly entry_path: string;
      readonly field_key: string;
      readonly direction: string;
      readonly ref_field_key: string | null;
    }
  | {
      readonly kind: "create_missing_entry";
      readonly label: string;
      readonly entry_type: string;
      readonly entry_id: string;
      readonly suggested_name: string;
    }
  | {
      readonly kind: "append_concept_ending";
      readonly label: string;
      readonly ending_id: string;
      readonly source_scene: string | null;
    }
  | {
      readonly kind: "branch_fix";
      readonly label: string;
      readonly from_scene: string | null;
      readonly target_scene: string | null;
      readonly candidate_from_scenes: readonly SceneChoiceOption[];
    };

/** 検証診断 1 件に対する適合解決結果（コアの `ai::DiagnosticFixPlan`。T6-06、D103）。 */
export interface DiagnosticFixPlan {
  readonly identity: string;
  readonly actions: readonly DiagnosticFixAction[];
  readonly blocked_reason: string | null;
}

/** W406 クイックフィックスの適用モード（コアの `workspace::W406QuickfixMode`。T6-06）。 */
export type W406QuickfixMode = "halfwidth" | "escape";

/** W406 クイックフィックスの適用結果（`apply_w406_quickfix`。T6-06）。 */
export interface W406QuickfixResult {
  readonly kind: "saved";
  readonly file: string;
  readonly text: string;
  readonly changes: readonly FileChange[];
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** スタブ下書きリファインの置換結果（`replace_ai_draft`。T6-05、D103）。 */
export type DraftReplaceResult =
  | {
      readonly kind: "saved";
      readonly text: string;
      readonly ids: readonly string[];
      readonly changes: readonly FileChange[];
      readonly prior_provenance: readonly PriorLineProvenance[];
      readonly provenance_problem: string | null;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    }
  | { readonly kind: "conflict"; readonly deleted: boolean }
  | { readonly kind: "refused"; readonly reason: string };

/** 提案ノードの採用・ルートの骨格を書いた結果（T3-10）。 */
export type PlotWriteResult =
  | {
      readonly kind: "saved";
      readonly file: string;
      readonly text: string;
      readonly ids: readonly string[];
      /** 書いた後の検証（足したシーンの誤りと警告）。 */
      readonly verification: readonly string[];
      readonly provenance_problem: string | null;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
      /** 今ある章に書いたときの前と後（プロット表示の取り消し。T4-37）。 */
      readonly changes?: readonly FileChange[];
      /** 追加行の直前出自スナップショット（1 手 Undo 用。T6-06）。 */
      readonly prior_line_provenance?: readonly PriorLineProvenance[];
    }
  | { readonly kind: "conflict"; readonly deleted: boolean }
  | { readonly kind: "refused"; readonly reason: string };

/** あらすじの下書き（コアの `workspace::PlotDraft`。T4-37）：空いていたので書いたか、案にしたか。 */
export type PlotDraft =
  | {
      readonly kind: "written";
      readonly file: string;
      readonly before: string | null;
      readonly text: string;
    }
  | {
      readonly kind: "proposed";
      /** 今のあらすじ（無ければ null。採用すると作る）。 */
      readonly file: string | null;
      readonly route: string | null;
      readonly current: string;
      readonly proposed: string;
      /** 案を見せたときのあらすじの内容（採用のときに比べる）。 */
      readonly seen: string | null;
    };

/** summary を書いた結果（T3-10・T6-09）。 */
export type SummaryWriteResult =
  | {
      readonly kind: "saved";
      readonly text: string;
      readonly changes?: readonly FileChange[];
      readonly prior_summary_cache?: CachedSummary | null;
      readonly written_summary_cache?: CachedSummary | null;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
      readonly cache_problem: string | null;
    }
  | { readonly kind: "conflict"; readonly deleted: boolean }
  | { readonly kind: "refused"; readonly reason: string };

/** 章の要約をまとめて作り直した結果（T3-10）。 */
export interface SummarizeResult {
  readonly done: readonly string[];
  readonly problems: readonly string[];
  readonly stopped: string | null;
  readonly total: number;
}

/** 行ごとの提案（コアの `ai::Proposal`、T3-8）。 */
export interface AiProposal {
  readonly line: string;
  readonly before: string | null;
  readonly after: string;
  readonly reason: string | null;
}

/** 提案を今の本文と照合したもの（コアの `ai::ProposalView`）。 */
export interface AiProposalView {
  readonly proposal: AiProposal;
  readonly file: string | null;
  readonly scene: string | null;
  readonly span: readonly [number, number] | null;
  readonly current: string | null;
  readonly status:
    | { readonly kind: "ready" }
    | { readonly kind: "same" }
    | { readonly kind: "blocked"; readonly reason: string };
  readonly diff: readonly AiDiffPart[];
}

/** 文字ごとの差分の1つ（コアの `ai::DiffPart`）。 */
export interface AiDiffPart {
  readonly kind: "equal" | "delete" | "insert";
  readonly text: string;
}

/** `ai/proposals/` の1つのファイル（コアの `ai::ProposalFile`）。 */
export interface AiProposalFile {
  readonly path: string;
  readonly task: string | null;
  readonly model: string | null;
  readonly at: string | null;
  readonly proposals: readonly AiProposal[];
  readonly problems: readonly string[];
}

/** 提案を採用した結果（`adopt_proposals`）。 */
export type AdoptResult =
  | {
      readonly kind: "saved";
      readonly text: string;
      readonly applied: readonly string[];
      readonly skipped: readonly {
        readonly line: string;
        readonly reason: string;
      }[];
      readonly prior_provenance?: readonly PriorLineProvenance[];
      readonly provenance_problem: string | null;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    }
  | {
      readonly kind: "conflict";
      readonly deleted: boolean;
      readonly skipped: readonly {
        readonly line: string;
        readonly reason: string;
      }[];
    }
  | {
      readonly kind: "none";
      readonly skipped: readonly {
        readonly line: string;
        readonly reason: string;
      }[];
    };

/** 生成の下書きを書き込んだ結果（`write_ai_draft`、T3-9・T6-09）。 */
export type DraftWriteResult =
  | {
      readonly kind: "saved";
      readonly text: string;
      readonly ids: readonly string[];
      readonly changes?: readonly FileChange[];
      readonly prior_provenance?: readonly PriorLineProvenance[];
      readonly provenance_problem: string | null;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    }
  | { readonly kind: "conflict"; readonly deleted: boolean }
  | { readonly kind: "refused"; readonly reason: string };

/** 自律のシーンの結果（コアの `ai::AutoScene`）。 */
export interface AutoScene {
  readonly scene: string;
  readonly title: string;
  readonly status: "written" | "skipped" | "failed";
  readonly chars: number;
  readonly iterations: number;
  readonly issues: readonly string[];
  readonly message: string | null;
  readonly ids: readonly string[];
}

/** 自律の進み具合（コアの `ai::AutoEvent`）。 */
export type AutoEvent =
  | { readonly kind: "planned"; readonly scenes: readonly string[] }
  | {
      readonly kind: "step";
      readonly scene: string;
      readonly step: "beats" | "draft" | "check" | "fix" | "write";
      readonly iteration: number;
    }
  | { readonly kind: "scene_done"; readonly scene: AutoScene }
  | {
      readonly kind: "tokens";
      readonly used: number;
      readonly cached?: number;
    }
  | { readonly kind: "stage"; readonly stage: AutoStageName }
  | { readonly kind: "stage_done"; readonly stage: AutoStage };

/** 自律の企画と設定の段階（コアの `ai::AutoStages`。T4-6）。 */
export interface AutoStages {
  readonly concept: boolean;
  readonly entries: boolean;
  readonly entries_after: boolean;
}

/** 段階の名前（前段の企画書・前段の設定・章の後の設定）。 */
export type AutoStageName = "concept" | "entries" | "entries_after";

/** 段階の結果（コアの `ai::AutoStage`。T4-6）。 */
export interface AutoStage {
  readonly stage: AutoStageName;
  readonly task: string;
  readonly model: string;
  readonly status: "written" | "skipped" | "failed";
  readonly message: string | null;
  readonly created: readonly string[];
  readonly files: readonly FieldsWritten[];
  readonly notes: readonly string[];
  readonly issues: readonly string[];
  /** JSON 自動修復で救済された新規エントリ作成候補（人の確認後に作成。T6-04、D102）。 */
  readonly pending_entries?: readonly EntryDraft[];
}

/** 自律の結果（`ai_auto`）。 */
export interface AutoResult {
  readonly outcome: {
    readonly task: string;
    readonly file: string;
    readonly scenes: readonly AutoScene[];
    readonly tokens: number;
    readonly cached_tokens?: number;
    readonly budget: number | null;
    readonly stopped: string | null;
    /** 企画と設定の段階の結果（行った順。T4-6）。 */
    readonly stages: readonly AutoStage[];
  };
  /** 企画と設定の段階で書いたとき、読み直した設定から作ったもの（T4-6）。 */
  readonly settings:
    | ({
        readonly assist: AssistData;
        readonly summary: Summary;
        readonly checks: readonly IrDiagnostic[];
      } & SettingsWrittenExtra)
    | null;
  /** ブランチで実行したとき。 */
  readonly branch: {
    readonly name: string;
    readonly base: string;
    readonly committed: boolean | null;
    /** ブランチを残した（何も書かなければ消す）。 */
    readonly kept: boolean;
    readonly problem: string | null;
  } | null;
  /** 実行履歴の保存に失敗した理由（非致命。T6-08）。 */
  readonly history_problem?: string | null;
}

/** AI のブランチ（`ai_branches`）。 */
export interface AiBranches {
  readonly repo: boolean;
  readonly current: string | null;
  readonly branches: readonly string[];
}

/** 変数ごとの、調べた経路で出た値（コアの `playthrough::VariableValues`。T4-24）。 */
export interface VariableValues {
  /** 値の順。多ければ先に出たものだけ。 */
  readonly values: readonly (boolean | number | string)[];
  /** 値が多くて、書ききれなかった。 */
  readonly more: boolean;
  /** 流れに関わる変数か（関わらない変数は、まとめた経路の先で出る値を数えないことがある）。 */
  readonly flow: boolean;
}

/** 自動巡回の結果（検証の段階2。コアの `playthrough::Playthrough`、T3-2）。 */
export interface Playthrough {
  readonly complete: boolean;
  readonly limit: string | null;
  readonly states: number;
  readonly starts: number;
  readonly scenes: Coverage;
  readonly options: Coverage;
  readonly endings: readonly EndingReach[];
  /** 変数ごとの、調べた経路で出た値（名前の順。T4-24）。 */
  readonly variables: Readonly<Record<string, VariableValues>>;
  readonly diagnostics: readonly IrDiagnostic[];
}

/** 再収録候補の種類（コアの `script::RetakeKind`、T5-15）。 */
export type RetakeKind = "changed" | "added";

/** 台本の1行（コアの `script::ScriptRow`）。 */
export interface ScriptRow {
  readonly line_id: string;
  readonly scene: string;
  readonly character: string;
  readonly text: string;
  readonly narration: string;
  readonly voice: string;
  readonly note: string;
  /** 話者ID（キャラ別絞り込み・分割出力用。T5-15）。 */
  readonly speaker_id?: string;
  /** 解決できた収録済みボイス音声ファイルの絶対パス（T5-15）。 */
  readonly voice_file?: string | null;
  /** 収録基準からの変更種別（T5-15）。 */
  readonly retake?: RetakeKind | null;
}

/** 台本の絞り込み条件（コアの `script::ScriptFilter`、T5-15）。 */
export interface ScriptFilter {
  readonly characters: readonly string[];
  readonly retakes_only: boolean;
  readonly with_comments: boolean;
}

/** キャラ別分割出力の1ファイル情報（コアの `script::ScriptExportFile`、T5-15）。 */
export interface ScriptExportFile {
  readonly path: string;
  readonly speaker_id: string;
  readonly character: string;
  readonly rows: number;
}

/** `export_script` の結果（T5-15）。 */
export interface ScriptExportResult {
  readonly path: string;
  readonly files?: readonly ScriptExportFile[];
  readonly rows: number;
}

/** 台本（コアの `script::ScriptSheet`）。 */
export interface ScriptSheet {
  readonly rows: readonly ScriptRow[];
  /** 行IDの無い台詞の数。 */
  readonly missing_line_ids: number;
  /** 収録の基準と比べた数（基準が無ければ null。T2-10）。 */
  readonly retakes: {
    readonly changed: number;
    readonly added: number;
    readonly removed: number;
    /** 基準にあって、今の台本に無い行ID。 */
    readonly removed_ids: readonly string[];
  } | null;
  /** 収録の基準を読めなかった理由。 */
  readonly baseline_problem: string | null;
  /** 行コメントを読めなかった理由（T5-15）。 */
  readonly comments_problem?: string | null;
}

/** 台本の形式（コアの `script::ScriptFormat`）。 */
export type ScriptFormat = "csv" | "xlsx";

/** 素材の種類（コアの索引と同じ）。 */
export type AssetKind = "background" | "expression" | "bgm" | "se";

/** 素材の状態（コアの `assets::AssetState`）。 */
export type AssetState = "file" | "placeholder" | "unregistered";

/** 素材の一覧の1行（コアの `assets::AssetRow`）。 */
export interface AssetRow {
  readonly kind: AssetKind;
  /** 立ち絵のキャラクターID（解決できなければ書かれた名前）。 */
  readonly character: string | null;
  readonly character_name: string | null;
  readonly name: string;
  readonly state: AssetState;
  /** カタログに書かれたファイル（`assets/` から）。 */
  readonly file: string | null;
  /** 実在するファイルの絶対パス。 */
  readonly path: string | null;
  readonly uses: readonly Location[];
  /** 使用シーン（初めて使われた順）。最初が初出。 */
  readonly scenes: readonly string[];
  /** カタログに足せるか。 */
  readonly addable: boolean;
}

export interface AssetCharacter {
  readonly id: string;
  readonly name: string;
  readonly registered: boolean;
}

/** 素材の一覧（コアの `assets::AssetList`）。 */
export interface AssetList {
  readonly rows: readonly AssetRow[];
  readonly characters: readonly AssetCharacter[];
}

/** 素材を指すもの（コアの `workspace::AssetKey`）。 */
export interface AssetKey {
  readonly kind: AssetKind;
  readonly character: string | null;
  readonly name: string;
}

/** カタログを書いた結果（コアの `workspace::CatalogEdit`）。 */
export type CatalogEdit =
  | { readonly kind: "saved"; readonly text: string }
  | { readonly kind: "unchanged" }
  | { readonly kind: "unsupported"; readonly message: string };

/** カタログを書いた後に受け取るもの。 */
export interface CatalogWritten {
  readonly edit: CatalogEdit;
  /** 作品外からドロップして `assets/` へコピーしたときの相対パス（T5-12）。 */
  readonly copied?: string | null;
  readonly assets: AssetList;
  readonly assist: AssistData;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 最短経路で選ぶ選択肢（コアの `route::RouteStep`）。 */
export interface RouteStep {
  readonly scene: string;
  readonly choice: readonly [number, number];
  readonly option: number;
}

/** 最短経路（コアの `route::Route`。T2-4、D055）。 */
export interface Route {
  readonly target: {
    readonly scene: string;
    readonly file: string;
    readonly span: readonly [number, number];
    readonly line_id: string | null;
  };
  readonly reachable: boolean;
  readonly steps: readonly RouteStep[];
  readonly variables: Readonly<Record<string, boolean | number | string>>;
  readonly calls: readonly string[];
  readonly message: string | null;
}

/** プレビューへの再生の依頼（メインウィンドウの画面にも、別ウィンドウにも渡す）。`seq` で見分ける。 */
export type PreviewRequest =
  /** 最初から再生する。 */
  | { readonly seq: number; readonly kind: "start" }
  /** ファイルのある位置（バイト）から、最短経路で再生する。 */
  | {
      readonly seq: number;
      readonly kind: "at";
      readonly file: string;
      readonly offset: number;
    }
  /** シーンの頭から、最短経路で再生する。 */
  | { readonly seq: number; readonly kind: "scene"; readonly scene: string };

/** 通読の文中の記法（IR と同じ形）。 */
type ReadingInline = import("./ir.ts").IrInline;

/** 通読する経路（コアの `route::ReadingTarget`。T2-5、D056）。 */
export type ReadingTarget =
  | { readonly kind: "common" }
  | { readonly kind: "route"; readonly name: string }
  | { readonly kind: "ending"; readonly id: string }
  | { readonly kind: "steps"; readonly steps: readonly RouteStep[] };

/** 通読の経路の候補（コアの `route::ReadingChoice`）。 */
export interface ReadingChoice {
  readonly label: string;
  readonly target: ReadingTarget;
}

/** 通読の本文の並び（コアの `route::ReadingItem`）。 */
export type ReadingItem =
  | {
      readonly kind: "scene";
      readonly id: string;
      readonly title: string;
      readonly route: string | null;
      readonly file: string;
      readonly span: readonly [number, number];
    }
  | {
      readonly kind: "say";
      readonly file: string;
      readonly span: readonly [number, number];
      readonly line_id: string | null;
      readonly speaker: string;
      readonly style: string;
      readonly text: readonly ReadingInline[];
    }
  | {
      readonly kind: "narrate";
      readonly file: string;
      readonly span: readonly [number, number];
      readonly line_id: string | null;
      readonly text: readonly ReadingInline[];
    }
  | { readonly kind: "break" }
  | {
      readonly kind: "choice";
      readonly file: string;
      readonly span: readonly [number, number];
      readonly prompt: readonly ReadingInline[] | null;
      readonly options: readonly {
        readonly text: readonly ReadingInline[];
        readonly enabled: boolean;
      }[];
      readonly chosen: number;
    }
  | { readonly kind: "ending"; readonly id: string | null };

/** 通読の結果（コアの `route::Reading` と、経路の名前）。 */
export interface ReadingResult {
  readonly label: string;
  readonly reading: {
    readonly target: ReadingTarget;
    readonly items: readonly ReadingItem[];
    /** `ending`・`dead_end`・`route_changed`・`limit`・`unreachable`。 */
    readonly stop: string;
    readonly message: string | null;
  };
}

/** アイデアメモの昇格先（コアの `ideas::IdeaTarget`）。 */
export type IdeaTarget =
  | {
      readonly kind: "scene";
      readonly id: string;
      readonly title: string;
      readonly file: string;
      readonly span: readonly [number, number];
    }
  | {
      readonly kind: "entry";
      readonly type_id: string;
      readonly type_name: string;
      readonly id: string;
      readonly name: string;
      readonly path: string;
    }
  | { readonly kind: "missing"; readonly value: string };

/** アイデアメモ1枚（コアの `ideas::Idea`、T2-6）。 */
export interface Idea {
  readonly file: string;
  /** ファイルの内容（UTF-8で読めなければ null）。 */
  readonly text: string | null;
  /** `未整理`・`採用`・`保留`・`没`。 */
  readonly status: string;
  readonly tags: readonly string[];
  readonly promoted_to: string | null;
  readonly target: IdeaTarget | null;
  readonly body: string;
  readonly problems: readonly string[];
}

/** 昇格のしかた（コアの `ideas::Promotion`）。 */
export type Promotion =
  | {
      readonly kind: "entry";
      readonly type_id: string;
      readonly id: string;
      readonly name: string;
    }
  | {
      readonly kind: "scene";
      readonly file: string;
      readonly id: string;
      readonly title: string;
      /** 書く位置（省くと章の末尾）と、メタ情報の route（プロット表示の未配置から挿入位置へ置くとき。T4-36）。 */
      readonly place?: StubPlace;
      readonly route?: string | null;
    };

/** 昇格の結果（コアの `workspace::Promoted`）。 */
export type Promoted =
  | {
      readonly kind: "saved";
      readonly text: string;
      readonly target: string;
      readonly scene: { readonly file: string; readonly text: string } | null;
      /** スタブにしたときの、メモと章の前と後（プロット表示の取り消し。T4-36）。 */
      readonly changes?: readonly FileChange[];
    }
  | {
      /** 昇格先は作ったが、メモを書けなかった。 */
      readonly kind: "memo_unwritten";
      readonly target: string;
      readonly scene: { readonly file: string; readonly text: string } | null;
      readonly message: string;
    }
  | { readonly kind: "conflict"; readonly text: string }
  | { readonly kind: "unsupported"; readonly message: string };

/** 昇格した後に受け取るもの（設定DBを書いた後と同じ形）。 */
export interface PromotedWritten extends Omit<BibleWritten, "edit"> {
  readonly edit: Promoted;
}

/** 本文のシーン（企画書のエンディングの場所）。 */
export interface ConceptScene {
  readonly id: string;
  readonly title: string;
  readonly file: string;
  readonly span: readonly [number, number];
}

/** 企画書の画面のデータ（コアの `concept::ConceptData`、T2-6）。 */
export interface ConceptData {
  /** `concept.md` の内容（無ければ null）。 */
  readonly text: string | null;
  readonly problems: readonly string[];
  /** フロントマターの値（フォームの入力欄の値）。 */
  readonly fields: Readonly<Record<string, JsonValue>>;
  readonly logline: string;
  readonly theme: string;
  readonly tone: string;
  readonly volume_chars: number | null;
  readonly volume_routes: number | null;
  readonly main_characters: readonly {
    readonly id: string;
    readonly name: string | null;
    readonly path: string | null;
    readonly traits: readonly {
      readonly label: string;
      readonly value: string;
    }[];
  }[];
  readonly endings: readonly {
    readonly id: string;
    readonly name: string;
    readonly intent: string;
    readonly scenes: readonly ConceptScene[];
  }[];
  readonly endings_listed: boolean;
  readonly unplanned: readonly {
    readonly id: string;
    readonly scenes: readonly ConceptScene[];
  }[];
  readonly body: string;
}

/** マージの結果の一続き（コアの `merge::Hunk`、T2-7）。 */
export type MergeHunk =
  | { readonly kind: "merged"; readonly text: string }
  | {
      readonly kind: "conflict";
      readonly base: string;
      readonly mine: string;
      readonly theirs: string;
    };

/** 外部の変更とのマージの結果（コアの `merge::Merge`）。 */
export interface MergeView {
  readonly hunks: readonly MergeHunk[];
  readonly conflicts: number;
  /** 入力（元・自分・外部）の見分け。適用するときに返す。 */
  readonly token: string;
}

/** 競合の選び方（コアの `merge::Choice`）。 */
export type MergeChoice = "mine" | "theirs" | "both";

/** マージを適用した結果。 */
export interface MergeApplied {
  readonly text: string;
  readonly disk: string | null;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
}

/** 名前を変えるもの（コアの `rename::RenameTarget`、T2-8）。 */
export type RenameTarget =
  | { readonly kind: "scene"; readonly id: string }
  | { readonly kind: "character_name"; readonly id: string }
  | { readonly kind: "variable"; readonly key: string }
  | {
      readonly kind: "entry_id";
      readonly type_id: string;
      readonly id: string;
    };

/** カーソル位置の、名前を変えられるもの（コアの `rename::Symbol`）。 */
export interface RenameSymbol {
  readonly target: RenameTarget;
  readonly current: string;
  readonly label: string;
  /** 本文の中の名前の範囲（言語サーバーが使う。T3-15。画面が作る名前の変更には無い）。 */
  readonly span?: ByteSpan;
}

/** 名前の変更の見積もり。 */
export interface RenamePreview {
  readonly story_edits: number;
  readonly story: readonly string[];
  /** 変わる場所（章ごとの行と、置き換えの数。T4-20）。 */
  readonly places: readonly RenamePlace[];
  readonly settings: readonly string[];
  readonly moves: readonly { readonly from: string; readonly to: string }[];
  /** 通知（変えないもの、変わってしまうもの）。 */
  readonly notes: readonly string[];
}

/** 名前の変更で変わる本文の場所（コアの `rename::StoryChange` の `lines`）。 */
export interface RenamePlace {
  readonly file: string;
  readonly lines: readonly number[];
  readonly edits: number;
}

/** 名前を変えた後に受け取るもの（設定DBを書いた後と同じ形）。 */
export interface RenameWritten extends Omit<BibleWritten, "edit"> {
  readonly edit: {
    readonly story: readonly { readonly file: string; readonly text: string }[];
    readonly settings: readonly string[];
    readonly story_edits: number;
    readonly notes: readonly string[];
    /** 途中で書けなかったとき、その理由（それまでに書いたものは story と settings にある）。 */
    readonly problem: string | null;
  };
}

/** 経路の文字数と、読み終えるまでの目安（コアの `route::RouteStat`）。 */
export interface RouteStat {
  readonly label: string;
  readonly route: string | null;
  readonly chars: number;
  readonly minutes: number;
  readonly stop: string;
}

/** フロー図で引いた辺（コアの `flowedit::FlowEdge`、T2-9）。 */
export type FlowEdge =
  | { readonly kind: "jump"; readonly from: string; readonly to: string }
  | {
      readonly kind: "choice";
      readonly from: string;
      readonly to: string;
      readonly label: string;
    };

/** 章の検索の範囲（コアの `search::SearchRanges`。バイト位置。T4-22）。 */
export interface SearchRanges {
  /** 本文（台詞と地の文）。 */
  readonly text: readonly (readonly [number, number])[];
  /** 行ID（`^` から）。 */
  readonly line_ids: readonly (readonly [number, number])[];
}

/** 書き足す前に見せる、書き込む行（コアの `workspace::WritePreview`。T4-20）。 */
export interface WritePreview {
  readonly file: string;
  /** 書き込む最初の行の番号（書き足した後の章で、1から）。 */
  readonly line: number;
  readonly lines: readonly string[];
}

/** 本文に書き足した結果（章と、表示に必要なデータ）。 */
export interface StoryWrittenResult {
  readonly file: string;
  readonly text: string;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
  /** 書いた章の前と後（スタブを足す・カードを直す。プロット表示の取り消しに使う。T4-35）。 */
  readonly changes?: readonly FileChange[];
}

/** 型定義の編集（コアの `typedef::TypeEdit`、T2-10）。 */
export type TypeEdit =
  | {
      readonly kind: "add";
      readonly key: string;
      readonly label: string;
      readonly type: string;
      readonly options: readonly string[];
    }
  | {
      readonly kind: "set";
      readonly key: string;
      readonly label: string;
      readonly type: string;
      readonly options: readonly string[];
    }
  | { readonly kind: "move"; readonly key: string; readonly delta: number }
  | { readonly kind: "remove"; readonly key: string };

/** 書き出しのプラグイン（作品フォルダの出力プロファイル `export/<名前>.yaml`。T3-14、D075）。 */
export interface PluginItem {
  readonly name: string;
  /** プロファイルのファイル（`export/<名前>.yaml`）。 */
  readonly profile: string;
  /** `error` はプロファイルを読めない。 */
  readonly kind: "template" | "command" | "error";
  /** テンプレートのファイルか、コマンドの1行。 */
  readonly detail: string;
  /** 書き出し先（作品フォルダから）。 */
  readonly output: string;
  readonly problems: readonly string[];
  readonly error: string | null;
}

/**
 * プラグインと PDF の組版の実行の結果。`needs_approval`（コマンドの1行）があれば、まだ何もしていない
 * （人に確認してから、確認したこととして呼び直す）。
 */
export interface PluginRun {
  readonly needs_approval?: string;
  readonly profile?: string;
  /** 書いたファイルかフォルダ（外部コマンドが失敗したら null）。 */
  readonly path?: string | null;
  /** 組んだ PDF（PDF の組版だけ）。 */
  readonly pdf?: string | null;
  readonly problems?: readonly string[];
  /** 外部コマンドの失敗。 */
  readonly error?: string | null;
  readonly stdout?: string;
  readonly stderr?: string;
}

/** 補完候補の追加動作（コアの `complete::CompletionAction`。T5-02、X11）。 */
export type EditorCompletionAction =
  | { readonly kind: "insert" }
  | { readonly kind: "create_stub"; readonly scene_id: string };

/** コアの `editor_complete` が返す補完候補（UTF-16 単位。T5-02、X11）。 */
export interface EditorCompletion {
  readonly label: string;
  readonly detail: string;
  readonly kind:
    | "scene"
    | "character"
    | "variable"
    | "asset"
    | "directive"
    | "keyword";
  /** 行頭からの置換開始位置（UTF-16 コード単位）。 */
  readonly replace_from_utf16: number;
  readonly insert: string;
  /** 挿入文字列の先頭からのカーソル位置（UTF-16 コード単位。無ければ末尾）。 */
  readonly cursor_utf16: number | null;
  readonly action: EditorCompletionAction;
}

/** コアの `editor_definition` が返す型付き定義先（コアの `navigate::DefinitionTarget`。T5-02、X11）。 */
export type DefinitionTarget =
  | {
      readonly kind: "scene";
      readonly id: string;
      readonly file: string;
      readonly span: readonly [number, number];
    }
  | {
      readonly kind: "entry";
      readonly type_id: string;
      readonly id: string;
      readonly path: string;
      readonly span: readonly [number, number];
    }
  | {
      readonly kind: "variable";
      readonly key: string;
      readonly file: string;
      readonly span: readonly [number, number];
      readonly declared: boolean;
    }
  | {
      readonly kind: "unresolved";
      readonly symbol: string;
      readonly message: string;
    };

/** エディタ内ホバー辞書の対象種別（コアの `navigate::HoverKind`。T5-09、D099）。 */
export type HoverKind = "scene" | "character" | "entry" | "variable";

/** エディタ内ホバー辞書の構造化情報（コアの `navigate::HoverInfo`。T5-09、D099）。 */
export interface HoverInfo {
  readonly kind: HoverKind;
  readonly badge: string;
  readonly title: string;
  readonly subtitle: string | null;
  readonly facts: readonly string[];
  readonly summary: string | null;
  readonly span: readonly [number, number];
}

/** エディタ連動ミニライブステージの立ち絵スロット（T5-10、D099）。 */
export interface SpriteSlot {
  readonly character: string;
  readonly expression: string;
}

/** シーン開始時点の引き継ぎ舞台状態（コアの `preview::EntryStage`。T5-10、D099）。 */
export interface EntryStage {
  readonly background: string | null;
  readonly sprites: Readonly<
    Partial<Record<"left" | "center" | "right", SpriteSlot>>
  >;
  readonly bgm: string | null;
  readonly inherited: boolean;
}

/** エディタ連動ミニライブステージ用の素材・キャラ設定（コアの `preview::MiniStageAssets`。T5-10、D099）。 */
export interface MiniStageAssets {
  readonly screen: { readonly width: number; readonly height: number };
  readonly brackets: readonly {
    readonly open: string;
    readonly close: string;
    readonly style: string;
  }[];
  readonly characters: readonly {
    readonly id: string;
    readonly name: string;
  }[];
  readonly assets: {
    readonly backgrounds: Readonly<Record<string, string | null>>;
    readonly expressions: Readonly<
      Record<string, Readonly<Record<string, string | null>>>
    >;
    readonly bgm: Readonly<
      Record<string, { readonly file: string | null; readonly loop: boolean }>
    >;
    readonly se: Readonly<
      Record<string, { readonly file: string | null; readonly loop: boolean }>
    >;
  };
}

/** 履歴一覧の 1 項目（Git コミットまたは `ideas/` 退避スナップショット。T5-11、D099）。 */
export type HistoryItem =
  | {
      readonly kind: "git";
      readonly hash: string;
      readonly short_hash: string;
      readonly date: string;
      readonly author: string;
      readonly subject: string;
    }
  | {
      readonly kind: "snapshot";
      readonly idea_file: string;
      readonly date: string;
      readonly reason: string | null;
      readonly title: string;
    };

export interface FileHistory {
  readonly is_git: boolean;
  readonly items: readonly HistoryItem[];
}

export type HistorySourceRef =
  | { readonly kind: "git"; readonly hash: string }
  | { readonly kind: "snapshot"; readonly idea_file: string };

export interface EntryFieldDiff {
  readonly key: string;
  readonly label: string;
  readonly is_body: boolean;
  readonly old_present: boolean;
  readonly current_present: boolean;
  readonly old_value: JsonValue;
  readonly current_value: JsonValue;
  readonly changed: boolean;
}

export interface FieldRestoreItem {
  readonly key: string;
  readonly is_body: boolean;
  readonly present: boolean;
  readonly value: JsonValue;
}

export interface LineHunk {
  readonly id: number;
  readonly old_start: number;
  readonly old_count: number;
  readonly new_start: number;
  readonly new_count: number;
  readonly old_lines: readonly string[];
  readonly new_lines: readonly string[];
  readonly context_before: readonly string[];
  readonly context_after: readonly string[];
}

export interface StoryHistoryDiff {
  readonly old_text: string;
  readonly hunks: readonly LineHunk[];
}

export interface EntryHistoryDiff {
  readonly old_text: string;
  readonly current_text: string;
  readonly fields: readonly EntryFieldDiff[];
}

/** カーソル位置の続き提案 1 案（`output: continuation_candidates`。T5-07、D098）。 */
export interface ContinuationCandidate {
  readonly label: string;
  readonly reason: string | null;
  readonly text: string;
}

// ---- Wave 3：俯瞰ダッシュボード（T5-13）・キャラクター相関図（T5-14）（D100） ----

export type Span = readonly [number, number];
export type VarValue = boolean | number | string;

export interface OverviewChapter {
  readonly file: string;
  readonly title: string | null;
  readonly scene_count: number;
  readonly dialogue_lines: number;
}

export interface OverviewScene {
  readonly order: number;
  readonly id: string;
  readonly title: string;
  readonly file: string;
  readonly route: string | null;
  readonly is_stub: boolean;
}

export interface AppearanceSceneHit {
  readonly scene_id: string;
  readonly title: string;
  readonly route: string | null;
  readonly lines: number;
  readonly shows: number;
}

export interface AppearanceCell {
  readonly chapter: string;
  readonly lines: number;
  readonly shows: number;
  readonly scenes: readonly AppearanceSceneHit[];
}

export interface AppearanceCharacter {
  readonly id: string;
  readonly name: string;
  readonly registered: boolean;
  readonly entry_path: string | null;
  readonly total_lines: number;
  readonly total_shows: number;
  readonly scene_count: number;
  readonly first_scene: string | null;
  readonly cells: readonly AppearanceCell[];
}

export interface AppearanceMatrix {
  readonly characters: readonly AppearanceCharacter[];
  readonly total_lines: number;
  readonly max_cell_lines: number;
}

export type ForeshadowStatus =
  | "resolved"
  | "unpaid"
  | "no_setup"
  | "out_of_order"
  | "broken_ref"
  | "empty";

export interface ForeshadowPin {
  readonly scene_id: string;
  readonly exists: boolean;
  readonly order: number | null;
  readonly title: string | null;
  readonly file: string | null;
  readonly route: string | null;
}

export interface ForeshadowRelated {
  readonly id: string;
  readonly name: string;
  readonly entry_path: string | null;
}

export interface ForeshadowItem {
  readonly id: string;
  readonly path: string;
  readonly name: string;
  readonly hint: string;
  readonly truth: string;
  readonly related: readonly ForeshadowRelated[];
  readonly setups: readonly ForeshadowPin[];
  readonly payoffs: readonly ForeshadowPin[];
  readonly status: ForeshadowStatus;
  readonly span_scenes: number | null;
  readonly bypassable: boolean;
  readonly bypass_example: readonly string[] | null;
}

export interface ForeshadowTimeline {
  readonly items: readonly ForeshadowItem[];
  readonly total_scenes: number;
  readonly complete: boolean;
  readonly limit: string | null;
}

export interface OverviewVariable {
  readonly key: string;
  readonly type: string;
  readonly declared: boolean;
  readonly scope: string | null;
  readonly initial: VarValue | null;
  readonly range: readonly [number, number] | null;
  readonly desc: string | null;
}

export type TrackKind = "ending" | "route";

export interface TrackScene {
  readonly step: number;
  readonly scene_id: string;
  readonly title: string;
  readonly file: string;
  readonly route: string | null;
}

export interface TrackVarChange {
  readonly scene_step: number;
  readonly scene_id: string;
  readonly file: string;
  readonly span: Span;
  readonly var: string;
  readonly before: VarValue | null;
  readonly after: VarValue;
}

export interface ReplayReset {
  readonly scene_step: number;
  readonly values: Readonly<Record<string, VarValue>>;
}

export interface VariableTrack {
  readonly id: string;
  readonly kind: TrackKind;
  readonly label: string;
  readonly reached: boolean;
  readonly choices: readonly string[];
  readonly scenes: readonly TrackScene[];
  readonly changes: readonly TrackVarChange[];
  readonly replay_resets: readonly ReplayReset[];
  readonly final_values: Readonly<Record<string, VarValue>>;
  readonly truncated: boolean;
}

export interface VariableOverview {
  readonly complete: boolean;
  readonly limit: string | null;
  readonly variables: readonly OverviewVariable[];
  readonly tracks: readonly VariableTrack[];
}

export interface ProjectOverview {
  readonly chapters: readonly OverviewChapter[];
  readonly routes: readonly string[];
  readonly scenes: readonly OverviewScene[];
  readonly appearances: AppearanceMatrix;
  readonly foreshadows: ForeshadowTimeline;
  readonly variables: VariableOverview;
}

export type RelationEdgeKind = "relationship" | "reference" | "co_appearance";

export interface RelationSceneRef {
  readonly id: string;
  readonly title: string;
  readonly file: string;
  readonly route: string | null;
  readonly exists: boolean;
}

export interface RelationNode {
  readonly id: string;
  readonly path: string;
  readonly name: string;
  readonly role: string | null;
  readonly portrait: string | null;
  readonly scene_count: number;
  readonly line_count: number;
  readonly relation_count: number;
  readonly scenes: readonly RelationSceneRef[];
}

export interface RelationEdge {
  readonly id: string;
  readonly kind: RelationEdgeKind;
  readonly from: string;
  readonly to: string;
  readonly label: string;
  readonly bidirectional: boolean;
  readonly entry_id: string | null;
  readonly entry_path: string | null;
  readonly entry_name: string | null;
  readonly relation_kind: string | null;
  readonly from_view: string | null;
  readonly to_view: string | null;
  readonly start: string | null;
  readonly change: string | null;
  readonly secret: string | null;
  readonly field_key: string | null;
  readonly weight: number | null;
  readonly scenes: readonly RelationSceneRef[];
}

export interface RelationWarning {
  readonly entry_id: string;
  readonly entry_path: string;
  readonly message: string;
}

export interface RelationGraph {
  readonly character_type_id: string;
  readonly relationship_type_id: string | null;
  readonly relationship_kinds: readonly string[];
  readonly existing_relationship_ids: readonly string[];
  readonly nodes: readonly RelationNode[];
  readonly edges: readonly RelationEdge[];
  readonly co_appearance_truncated: boolean;
  readonly warnings: readonly RelationWarning[];
}

// ---- 実制作支援（行コメント・多言語翻訳・AI 別ウィンドウ。T5-15・T5-17、D101） ----

/** 行コメント 1 件（コアの `comments::LineComment`）。 */
export interface LineComment {
  readonly text: string;
  readonly kind?: string | null;
  readonly updated_at?: string | null;
}

/** `notes/comments.yaml` の読み込み結果（コアの `comments::CommentsData`）。 */
export interface CommentsData {
  readonly comments: Readonly<Record<string, LineComment>>;
  readonly has_comments?: boolean;
  readonly problem: string | null;
}

/** `i18n/<lang>.yaml` の読み込み結果（コアの `i18n::TranslationFile`）。 */
export interface TranslationFile {
  readonly lang: string;
  readonly entries: Readonly<Record<string, string>>;
  readonly source_hashes?: Readonly<Record<string, string>>;
  readonly invalid_hash_ids?: readonly string[];
  readonly has_comments?: boolean;
  /** 手動保存（`set_translation`）で `source_hash` を計測・記録できたか（T6-11）。 */
  readonly measured?: boolean;
  /** 手動保存時に対象章が未保存／競合中だったか（T6-11）。 */
  readonly dirty_chapter?: boolean;
  readonly problem: string | null;
}

/** シーンごとの翻訳進捗（コアの `i18n::SceneTranslationProgress`）。 */
export interface SceneTranslationProgress {
  readonly scene_id: string;
  readonly title: string;
  readonly file: string;
  readonly total: number;
  readonly translated: number;
  readonly stale?: number;
  readonly unmeasured?: number;
}

/** 言語ごとの翻訳状況サマリ（コアの `i18n::TranslationStatus`）。 */
export interface TranslationStatus {
  readonly lang: string;
  readonly total_lines: number;
  readonly translated_lines: number;
  readonly untranslated_lines: number;
  readonly stale_lines?: number;
  readonly unmeasured_lines?: number;
  readonly stale_ids?: readonly string[];
  readonly unmeasured_ids?: readonly string[];
  readonly duplicate_ids?: readonly string[];
  readonly invalid_hash_ids?: readonly string[];
  readonly orphan_ids: readonly string[];
  readonly scenes: readonly SceneTranslationProgress[];
  readonly problem: string | null;
}

/** メインウィンドウから AI 別ウィンドウへ同期する現在地コンテキスト（T5-17・T6-11・T6-12）。 */
export interface AiWindowContext {
  readonly projectRoot: string | null;
  readonly screen: string;
  readonly currentScene: string | null;
  readonly dirtyChapters: readonly string[];
  readonly dirtySettings?: readonly string[];
  readonly openSeq: number;
  readonly savedVersion: number;
  readonly settingsVersion: number;
  readonly ideasVersion: number;
  readonly plotVersion: number;
  readonly notesVersion?: number;
  readonly requestedTask?: string | null;
  readonly requestedScene?: string | null;
  readonly requestedFile?: string | null;
  readonly requestedLang?: string | null;
  readonly requestedSeq?: number;
}

/** 画面から AI 実行画面・別ウィンドウへ渡すタスク選択要求（T3-10・T6-11・T6-12・T7-05）。 */
export interface AiScreenRequest {
  readonly task: string;
  readonly scene?: string | null;
  readonly file?: string | null;
  readonly lang?: string | null;
  readonly seq: number;
}

/** 画面が持つ指摘（実行ごと。T3-7・T6-10）。 */
export interface FindingRecord {
  readonly id: string;
  readonly run: number;
  readonly task: string;
  readonly taskName: string;
  /** 実行の対象のシーン（同じタスクを同じシーンでやり直したら、前の指摘を置き換える）。 */
  readonly target: string | null;
  /** 接続先の名前とモデル（`local · qwen3`）。 */
  readonly source: string;
  readonly finding: AiFinding;
}

/** AI 別ウィンドウでの書き込みをメインウィンドウへ送る通知（T5-17・T6-09・T6-10）。 */
export type AiWindowMutation =
  | { readonly kind: "settings" }
  | { readonly kind: "ideas" }
  | { readonly kind: "plot" }
  | { readonly kind: "branches" }
  | {
      readonly kind: "story";
      readonly file?: string;
      readonly text?: string;
    }
  | {
      readonly kind: "findings";
      readonly session_id: number;
      readonly records: readonly FindingRecord[];
      readonly replace_keys?: readonly {
        readonly task: string;
        readonly target: string | null;
      }[];
    }
  | {
      readonly kind: "notes";
      readonly session_id?: number;
      readonly file?: string;
      readonly lang?: string | null;
    };

// ---- Phase 6 Wave 2：実行履歴・並列比較・一括バッチ点検（T6-08〜T6-10、D104） ----

/** 実行履歴の種別（コアの `ai::HistoryRecordKind`）。 */
export type AiHistoryRecordKind =
  | "normal"
  | "refine"
  | "finding_fix"
  | "compare"
  | "batch"
  | "auto";

/** 実行履歴の対象情報（コアの `ai::HistoryTarget`）。 */
export type AiHistoryTarget =
  | {
      readonly kind: "scene";
      readonly scene: string;
      readonly file?: string | null;
      readonly lang?: string | null;
    }
  | {
      readonly kind: "plot";
      readonly route?: string | null;
      readonly at?: PlotAt | null;
    }
  | {
      readonly kind: "entry";
      readonly path: string;
      readonly allowed_keys?: readonly string[] | null;
    }
  | {
      readonly kind: "skeleton";
      readonly route?: string | null;
    }
  | { readonly kind: "project" };

/** 永続化用の指摘（コアの `ai::StoredFinding`）。 */
export interface StoredFinding {
  readonly line?: string | null;
  readonly scene?: string | null;
  readonly severity: "error" | "warning" | "info";
  readonly message: string;
  readonly excerpt?: string | null;
  readonly line_hash?: string | null;
  readonly scene_hash?: string | null;
  readonly unresolved?: boolean;
}

/** 現行本文へ位置再解決済みの指摘（コアの `ai::ResolvedStoredFinding`）。 */
export interface ResolvedStoredFinding {
  readonly finding: AiFinding;
  readonly stale: boolean;
  readonly stale_reason: string | null;
}

/** `output: diff` の対象スコープ（コアの `ai::DiffScope`）。 */
export type AiDiffScope =
  | { readonly kind: "line_ids" }
  | { readonly kind: "selection" };

/** 実行履歴の構造化ペイロード（コアの `ai::HistoryPayload`）。 */
export type AiHistoryPayload =
  | {
      readonly kind: "diff";
      readonly scope?: AiDiffScope | null;
      readonly target_scene?: string | null;
      readonly target_file?: string | null;
      readonly proposals: readonly AiProposal[];
    }
  | {
      readonly kind: "findings";
      readonly findings: readonly StoredFinding[];
    }
  | { readonly kind: "summary"; readonly summary: string }
  | { readonly kind: "draft"; readonly lines: readonly string[] }
  | {
      readonly kind: "plot";
      readonly text: string;
      readonly route?: string | null;
    }
  | {
      readonly kind: "plot_candidates";
      readonly candidates: readonly PlotCandidate[];
      readonly route?: string | null;
      readonly at?: PlotAt | null;
    }
  | {
      readonly kind: "branches";
      readonly proposals: readonly BranchProposal[];
    }
  | {
      readonly kind: "continuation_candidates";
      readonly candidates: readonly ContinuationCandidate[];
    }
  | { readonly kind: "dialogue"; readonly text: string }
  | {
      readonly kind: "field_candidates";
      readonly entry_path?: string | null;
      readonly candidates: readonly FieldCandidate[];
      readonly allowed_keys?: readonly string[] | null;
    }
  | {
      readonly kind: "idea_candidates";
      readonly candidates: readonly IdeaCandidate[];
      readonly route?: string | null;
    }
  | {
      readonly kind: "entry_questions";
      readonly questions: readonly EntryQuestion[];
    }
  | {
      readonly kind: "impact_findings";
      readonly findings: readonly ImpactFinding[];
    }
  | {
      readonly kind: "skeleton";
      readonly scenes: readonly SkeletonScene[];
      readonly route?: string | null;
    }
  | {
      readonly kind: "ideas";
      readonly suggestions: readonly IdeaSuggestion[];
    }
  | { readonly kind: "concept"; readonly draft: ConceptDraft }
  | {
      readonly kind: "entries";
      readonly draft: EntriesDraft;
      readonly only_entry?: readonly [string, string] | null;
    }
  | {
      readonly kind: "translations";
      readonly lang: string;
      readonly scene: string;
      readonly items: readonly TranslationProposalItem[];
      readonly missing_line_ids?: readonly string[];
    }
  | {
      readonly kind: "acting_notes";
      readonly scene: string;
      readonly items: readonly ActingNoteProposalItem[];
    };

/** 実行履歴の軽量一覧項目（コアの `ai::AiHistorySummary`）。 */
export interface AiHistorySummary {
  readonly id: string;
  readonly at: string;
  readonly group_id: string | null;
  readonly task_id: string;
  readonly task_name: string;
  readonly task_level: AiTask["level"];
  readonly task_output: AiTask["output"];
  readonly target: AiHistoryTarget;
  readonly target_label: string | null;
  readonly connection: string;
  readonly model: string;
  readonly role: AiModelRole | null;
  readonly via: AiVia | null;
  readonly effort: AiEffort | null;
  readonly kind: AiHistoryRecordKind;
  readonly status: string;
  readonly usage: AiUsage;
  readonly elapsed_ms: number;
  readonly repaired: boolean;
  readonly error: string | null;
  readonly has_payload: boolean;
  readonly payload_omitted: boolean;
}

/** 実行履歴の詳細レコード（コアの `ai::AiHistoryRecord`）。 */
export interface AiHistoryRecord extends Omit<AiHistorySummary, "has_payload"> {
  readonly payload?: AiHistoryPayload | null;
}

/** 履歴全体の集計統計（コアの `ai::AiHistoryStats`）。 */
export interface AiHistoryStats {
  readonly total_runs: number;
  readonly input_tokens: number;
  readonly output_tokens: number;
  readonly cached_input_tokens: number;
  readonly cache_creation_input_tokens: number;
}

/** `ai_history_list` の返却形。 */
export interface AiHistoryList {
  readonly entries: readonly AiHistorySummary[];
  readonly stats: AiHistoryStats;
  readonly problem: string | null;
  readonly gitignore_warning: string | null;
}

/** `ai_history_get` の返却形。 */
export interface AiHistoryDetail {
  readonly record: AiHistoryRecord | null;
  readonly resolved_findings: readonly ResolvedStoredFinding[] | null;
  readonly live_translations?: readonly LiveTranslationCheck[] | null;
  readonly live_acting_notes?: readonly LiveActingNoteCheck[] | null;
}

/** `ai_compare_prepare` のスロット別接続先情報。 */
export interface AiCompareSlotConnection {
  readonly name: string;
  readonly model: string;
  readonly destination: string;
  readonly execution_signature: string;
  readonly cloud: boolean;
  readonly allowed: boolean;
  readonly confirm_before_send: boolean;
  readonly structured: boolean;
  readonly effort: AiEffort | null;
  readonly context_tokens: number;
  readonly output_tokens: number;
}

/** `ai_compare_prepare` のスロット 1 件。 */
export interface AiCompareSlotPrepared {
  readonly slot_index: number;
  readonly target: AiRunTargetOverride;
  readonly ready: boolean;
  readonly error: string | null;
  readonly digest: string | null;
  readonly assembled: AiAssembled | null;
  readonly role: AiModelRole | null;
  readonly connection: AiCompareSlotConnection | null;
}

/** `ai_compare_prepare` の返却形。 */
export interface AiComparePrepared {
  readonly nothing_to_do?: boolean;
  readonly nothing_to_do_reason?: string | null;
  readonly compare_id: string | null;
  readonly all_ready?: boolean;
  readonly session_id: number;
  readonly slots: readonly AiCompareSlotPrepared[];
  readonly production_meta?: AiProductionPrepareMeta | null;
}

/** バッチ点検の対象範囲（コアの `ai::BatchScope`）。 */
export type AiBatchScope =
  | { readonly kind: "chapter"; readonly file: string }
  | {
      readonly kind: "route";
      readonly route?: string | null;
      readonly include_common?: boolean;
    }
  | { readonly kind: "project" };

/** バッチ点検の実行オプション（コアの `ai::BatchOptions`）。 */
export interface AiBatchOptions {
  readonly skip_stubs: boolean;
  readonly skip_fresh_summaries: boolean;
}

/** タスクのバッチ適合区分（コアの `ai::BatchTaskEligibility`）。 */
export type AiBatchTaskEligibility =
  | "scene_batch"
  | "project_batch"
  | "not_eligible";

/** 個別バッチジョブの種別（コアの `ai::BatchJobKind`）。 */
export type AiBatchJobKind =
  | {
      readonly kind: "scene";
      readonly scene_id: string;
      readonly file: string;
      readonly scene_title: string;
    }
  | { readonly kind: "project" };

/** バッチジョブ 1 件の完了状態（コアの `ai::BatchItemStatus`）。 */
export type AiBatchItemStatus =
  | { readonly kind: "done" }
  | { readonly kind: "skipped" }
  | {
      readonly kind: "failed";
      readonly code: string;
      readonly message: string;
    };

/** チェックポイントのジョブ 1 件（コアの `ai::BatchItemRecord`）。 */
export interface AiBatchItemRecord {
  readonly key: string;
  readonly task_id: string;
  readonly task_name: string;
  readonly task_output: AiTask["output"];
  readonly scene_id?: string | null;
  readonly file?: string | null;
  readonly scene_title?: string | null;
  readonly scene_hash?: string | null;
  readonly input_digest: string;
  readonly execution_signature: string;
  readonly connection: string;
  readonly model: string;
  readonly role?: AiModelRole | null;
  readonly effort?: AiEffort | null;
  readonly fixed_prefix: boolean;
  readonly status: AiBatchItemStatus;
  readonly findings?: readonly StoredFinding[];
  readonly summary_updated: boolean;
  readonly usage: AiUsage;
  readonly repaired: boolean;
}

/** バッチチェックポイント（コアの `ai::BatchCheckpoint`）。 */
export interface AiBatchCheckpoint {
  readonly schema_version: number;
  readonly batch_id: string;
  readonly revision?: number;
  readonly started_at: string;
  readonly updated_at: string;
  readonly scope: AiBatchScope;
  readonly task_ids: readonly string[];
  readonly options: AiBatchOptions;
  readonly items: Readonly<Record<string, AiBatchItemRecord>>;
  readonly totals: AiUsage;
  readonly stopped?: string | null;
}

/** 事前計画におけるタスク別情報（コアの `ai::BatchTaskPlanInfo`）。 */
export interface AiBatchTaskPlanInfo {
  readonly task_id: string;
  readonly task_name: string;
  readonly task_output: AiTask["output"];
  readonly is_project_job: boolean;
  readonly connection_name: string;
  readonly model: string;
  readonly role: AiModelRole | null;
  readonly effort: AiEffort | null;
  readonly cloud: boolean;
  readonly allowed: boolean;
  readonly confirm_before_send: boolean;
  readonly destination: string;
  readonly execution_signature: string;
  readonly fixed_prefix_eligible: boolean;
  readonly job_count: number;
  readonly run_count: number;
  readonly skip_count: number;
}

/** 事前計画における個別ジョブ（コアの `ai::PlannedBatchJob`）。 */
export interface AiBatchPlannedJob {
  readonly key: string;
  readonly task_id: string;
  readonly task_name: string;
  readonly task_output: AiTask["output"];
  readonly job_kind: AiBatchJobKind;
  readonly scene_hash: string | null;
  readonly input_digest: string;
  readonly execution_signature: string;
  readonly will_run: boolean;
  readonly skip_reason: string | null;
}

/** `ai_batch_plan` の返却形（コアの `ai::BatchPlan`）。 */
export interface AiBatchPlan {
  readonly plan_id: string;
  readonly batch_id?: string;
  readonly scope: AiBatchScope;
  readonly task_ids: readonly string[];
  readonly options: AiBatchOptions;
  readonly resuming_batch_id: string | null;
  readonly expected_checkpoint_revision?: number | null;
  readonly tasks: readonly AiBatchTaskPlanInfo[];
  readonly jobs: readonly AiBatchPlannedJob[];
  readonly total_jobs: number;
  readonly run_jobs: number;
  readonly reused_jobs: number;
  readonly skipped_fresh_jobs: number;
  readonly cloud_confirm_tokens: readonly string[];
}

/** 差分進捗イベントの最新完了項目（コアの `ai::BatchProgressItem`）。 */
export interface AiBatchProgressItem {
  readonly key: string;
  readonly task_id: string;
  readonly task_name: string;
  readonly scene_id: string | null;
  readonly scene_title: string | null;
  readonly status: AiBatchItemStatus;
  readonly finding_count: number;
  readonly summary_updated: boolean;
  readonly fixed_prefix: boolean;
  readonly repaired: boolean;
}

/** バッチ実行の進捗イベント本体（コアの `ai::BatchProgressEvent`）。 */
export interface AiBatchProgressEvent {
  readonly batch_id: string;
  readonly completed: number;
  readonly total: number;
  readonly active_task_id: string | null;
  readonly active_scene_id: string | null;
  readonly totals: AiUsage;
  readonly latest: AiBatchProgressItem | null;
}

/** Tauri `ai-batch-progress` イベントのペイロード。 */
export interface AiBatchProgressPayload {
  readonly session_id: number;
  readonly run: number;
  readonly seq: number;
  readonly event: AiBatchProgressEvent;
}

/** 現行本文へ再解決済みの集約指摘（コアの `ai::ResolvedBatchFinding`）。 */
export interface AiResolvedBatchFinding {
  readonly key: string;
  readonly task_id: string;
  readonly task_name: string;
  readonly scene_id: string | null;
  readonly scene_title: string | null;
  readonly model: string;
  readonly connection: string;
  readonly resolved: ResolvedStoredFinding;
}

/** 実行中一括バッチの種別（点検／多言語翻訳。T6-11、D105）。 */
export type AiBatchKind =
  | { readonly kind: "inspect" }
  | { readonly kind: "translate"; readonly lang: string };

/** 実行中バッチの占有情報。 */
export interface AiBatchActiveRun {
  readonly batch_id: string;
  readonly owner: string;
  readonly run: number;
  readonly kind?: AiBatchKind;
}

/** `ai_batch_load` の返却形。 */
export interface AiBatchLoadResult {
  readonly checkpoint: AiBatchCheckpoint | null;
  readonly findings: readonly AiResolvedBatchFinding[];
  readonly problem: string | null;
  readonly gitignore_warning: string | null;
  readonly active: boolean;
  readonly active_run?: AiBatchActiveRun | null;
}

/** Tauri `ai-batch-changed` イベントのペイロード（ウィンドウ間バッチ状態同期）。 */
export interface AiBatchChangedPayload {
  readonly session_id: number;
  readonly active: boolean;
  readonly batch_id?: string | null;
  readonly kind?: AiBatchKind;
  readonly active_run?: AiBatchActiveRun | null;
}

// ---- Phase 6 Wave 3：AI 多言語翻訳・収録演技メモ（T6-11・T6-12、D105） ----

/** 翻訳・演技メモの対象行種別（コアの `i18n::TranslatableLineKind`）。 */
export type TranslatableLineKind =
  | "say"
  | "narrate"
  | "choice_prompt"
  | "choice_option";

/** 翻訳対象行の状態分類（コアの `i18n::TranslationLineState`）。 */
export type TranslationLineState =
  | "untranslated"
  | "stale"
  | "fresh"
  | "unmeasured"
  | "ambiguous";

/** AI 多言語翻訳の対象抽出モード（コアの `ai::TranslateMode`）。 */
export type TranslateMode =
  | "untranslated_and_stale"
  | "include_unmeasured"
  | "all_lines";

/** `translate_scene` 構造化リクエスト（`route` JSON 経由。コアの `ai::TranslateRequest`）。 */
export interface TranslateRequest {
  readonly kind: "translate_scene";
  readonly lang: string;
  readonly lang_label?: string | null;
  readonly mode?: TranslateMode;
  readonly line_ids?: readonly string[] | null;
  readonly instructions?: string | null;
}

/** 収録演技メモの対象行範囲（コアの `ai::ActingNotesScope`）。 */
export type ActingNotesScope = "dialogue_only" | "dialogue_and_narration";

/** `acting_notes` 構造化リクエスト（`route` JSON 経由。コアの `ai::ActingNotesRequest`）。 */
export interface ActingNotesRequest {
  readonly kind: "acting_notes";
  readonly scope?: ActingNotesScope;
  readonly only_uncommented?: boolean;
  readonly speakers?: readonly string[] | null;
  readonly direction?: string | null;
  readonly line_ids?: readonly string[] | null;
}

/** AI 翻訳提案 1 行分（コアの `ai::TranslationProposalItem`）。 */
export interface TranslationProposalItem {
  readonly line: string;
  readonly text: string;
  readonly note?: string | null;
  readonly source_text: string;
  readonly source_hash: string;
  readonly speaker?: string | null;
  readonly line_kind: TranslatableLineKind;
  readonly baseline_text?: string | null;
  readonly baseline_state: TranslationLineState;
  readonly baseline_origin?: string | null;
  readonly protected_existing: boolean;
  readonly warnings: readonly string[];
}

/** AI 収録演技メモ提案 1 行分（コアの `ai::ActingNoteProposalItem`）。 */
export interface ActingNoteProposalItem {
  readonly line: string;
  readonly emotion?: string | null;
  readonly tempo?: string | null;
  readonly note: string;
  readonly formatted: string;
  readonly source_text: string;
  readonly source_hash: string;
  readonly speaker?: string | null;
  readonly line_kind: TranslatableLineKind;
  readonly existing_text?: string | null;
  readonly existing_kind?: string | null;
  readonly existing_origin?: string | null;
}

/** 履歴・バッチ再表示時の翻訳ライブ照合（コアの `ai::LiveTranslationCheck`）。 */
export interface LiveTranslationCheck {
  readonly line: string;
  readonly live_state: TranslationLineState;
  readonly source_changed: boolean;
  readonly concurrent_edit: boolean;
  readonly live_text: string | null;
  readonly live_origin: string | null;
  readonly protected_existing: boolean;
  readonly adoptable: boolean;
  readonly reason: string | null;
}

/** 履歴再表示時の演技メモライブ照合（コアの `ai::LiveActingNoteCheck`）。 */
export interface LiveActingNoteCheck {
  readonly line: string;
  readonly source_changed: boolean;
  readonly concurrent_edit: boolean;
  readonly live_text: string | null;
  readonly live_kind: string | null;
  readonly live_origin: string | null;
  readonly adoptable: boolean;
  readonly reason: string | null;
}

/** AI 翻訳案の採用リクエスト 1 行分（コアの `workspace::TranslationAdoptItem`）。 */
export interface TranslationAdoptItem {
  readonly line_id: string;
  readonly text: string;
  readonly expected_source_hash: string;
  readonly expected_current_text: string | null;
  readonly expected_origin?: string | null;
  readonly allow_replace_protected: boolean;
  readonly edited_by_user?: boolean;
}

/** AI 翻訳案の採用スキップ理由（コアの `workspace::TranslationAdoptSkip`）。 */
export interface TranslationAdoptSkip {
  readonly line_id: string;
  readonly code: string;
  readonly reason: string;
}

/** AI 翻訳案の一括採用結果（コアの `workspace::TranslationAdoptReport`）。 */
export interface TranslationAdoptReport {
  readonly lang: string;
  readonly file: string;
  readonly applied: readonly string[];
  readonly skipped: readonly TranslationAdoptSkip[];
  readonly change: FileChange | null;
  readonly prior_provenance: readonly PriorFieldProvenance[];
  readonly translation_file: TranslationFile;
  readonly undo_token?: string | null;
}

/** 既存メモがある行への AI 収録演技メモ採用方式（コアの `comments::CommentAdoptMode`）。 */
export type CommentAdoptMode = "skip_if_exists" | "append" | "replace";

/** AI 収録演技メモ案の採用リクエスト 1 行分（コアの `workspace::CommentAdoptItem`）。 */
export interface CommentAdoptItem {
  readonly line_id: string;
  readonly text: string;
  readonly kind: string | null;
  readonly mode: CommentAdoptMode;
  readonly expected_source_hash: string;
  readonly expected_existing_text: string | null;
  readonly expected_existing_kind: string | null;
  readonly edited_by_user?: boolean;
}

/** AI 収録演技メモ案の採用スキップ理由（コアの `workspace::CommentAdoptSkip`）。 */
export interface CommentAdoptSkip {
  readonly line_id: string;
  readonly code: string;
  readonly reason: string;
}

/** AI 収録演技メモ案の一括採用結果（コアの `workspace::CommentAdoptReport`）。 */
export interface CommentAdoptReport {
  readonly file: string;
  readonly applied: readonly string[];
  readonly skipped: readonly CommentAdoptSkip[];
  readonly change: FileChange | null;
  readonly prior_provenance: readonly PriorFieldProvenance[];
  readonly comments_data: CommentsData;
  readonly undo_token?: string | null;
}

/** 一括翻訳バッチの対象範囲（コアの `ai::TranslateBatchScope`）。 */
export type TranslateBatchScope =
  | { readonly kind: "scene"; readonly scene_id: string }
  | { readonly kind: "chapter"; readonly file: string }
  | {
      readonly kind: "route";
      readonly route?: string | null;
      readonly include_common?: boolean;
    }
  | { readonly kind: "project" };

/** 一括翻訳チャンクの実行状態（コアの `ai::TranslateChunkStatus`）。 */
export type TranslateChunkStatus =
  | { readonly kind: "pending" }
  | { readonly kind: "done" }
  | { readonly kind: "partial"; readonly missing_line_ids: readonly string[] }
  | { readonly kind: "skipped" }
  | {
      readonly kind: "failed";
      readonly code: string;
      readonly message: string;
    };

/** 一括翻訳提案 1 行の解決状態（コアの `ai::TranslateProposalResolution`）。 */
export type TranslateProposalResolution = "pending" | "adopted" | "rejected";

/** 一括翻訳チェックポイント内の 1 行提案（コアの `ai::StoredTranslateProposal`）。 */
export interface StoredTranslateProposal {
  readonly item: TranslationProposalItem;
  readonly resolution: TranslateProposalResolution;
}

/** 一括翻訳チャンクジョブ（コアの `ai::TranslateChunkJob`）。 */
export interface TranslateChunkJob {
  readonly key: string;
  readonly scene_id: string;
  readonly scene_title: string;
  readonly file: string;
  readonly chunk_index: number;
  readonly chunk_total: number;
  readonly line_ids: readonly string[];
  readonly line_source_hashes: Readonly<Record<string, string>>;
  readonly input_digest: string;
  readonly status: TranslateChunkStatus;
  readonly model?: string | null;
  readonly role?: AiModelRole | null;
  readonly usage?: AiUsage | null;
  readonly repaired: boolean;
  readonly fixed_prefix: boolean;
  readonly proposals: readonly StoredTranslateProposal[];
}

/** 一括翻訳バッチ全体の状態（コアの `ai::TranslateBatchStatus`）。 */
export type TranslateBatchStatus =
  | "idle"
  | "running"
  | "completed"
  | "cancelled"
  | "stopped";

/** 一括翻訳チェックポイント（`.cache/ai-translate-batch-<lang>.json`）。 */
export interface TranslateBatchCheckpoint {
  readonly schema_version: number;
  readonly revision: number;
  readonly batch_id: string;
  readonly lang: string;
  readonly lang_label?: string | null;
  readonly scope: TranslateBatchScope | null;
  readonly mode: TranslateMode;
  readonly skip_stubs: boolean;
  readonly instructions_hash: string;
  readonly instructions?: string | null;
  readonly created_at: string;
  readonly updated_at: string;
  readonly status: TranslateBatchStatus;
  readonly execution_signature: string;
  readonly jobs: readonly TranslateChunkJob[];
  readonly usage_total: AiUsage;
  readonly stopped_reason?: string | null;
}

/** 一括翻訳の事前計画（コアの `ai::TranslateBatchPlan`）。 */
export interface TranslateBatchPlan {
  readonly batch_id: string;
  readonly lang: string;
  readonly lang_label: string | null;
  readonly scope: TranslateBatchScope;
  readonly mode: TranslateMode;
  readonly skip_stubs: boolean;
  readonly resume: boolean;
  readonly total_chunks: number;
  readonly pending_chunks: number;
  readonly skipped_chunks: number;
  readonly partial_retry_chunks: number;
  readonly total_target_lines: number;
  readonly target_scenes: number;
  readonly execution_signature: string;
  readonly model_label: string;
  readonly destination: string;
  readonly cloud: boolean;
  readonly confirm_before_send: boolean;
  readonly has_existing_pending_proposals: boolean;
  readonly has_yaml_comments: boolean;
  readonly disclosure_categories: readonly string[];
  readonly instructions_changed?: boolean;
  readonly regenerating_done_chunks?: number;
  readonly effective_instructions?: string | null;
  readonly expected_existing_batch_id?: string | null;
  readonly expected_existing_revision?: number | null;
  readonly jobs: readonly TranslateChunkJob[];
}

/** `ai_translate_batch_plan` の返却形。 */
export interface TranslateBatchPlanResponse {
  readonly plan_id: string;
  readonly session_id: number;
  readonly plan: TranslateBatchPlan;
}

/** `ai_translate_batch_load` の返却形。 */
export interface TranslateBatchLoadResult {
  readonly checkpoint: TranslateBatchCheckpoint | null;
  readonly live_checks: Readonly<Record<string, LiveTranslationCheck>>;
  readonly has_unadopted: boolean;
  readonly problem: string | null;
  readonly gitignore_warning: string | null;
  readonly active: boolean;
  readonly active_run: AiBatchActiveRun | null;
  readonly batch_languages: readonly string[];
}

/** `ai_translate_batch_run` の返却形。 */
export interface TranslateBatchRunResult {
  readonly checkpoint: TranslateBatchCheckpoint;
  readonly live_checks: Readonly<Record<string, LiveTranslationCheck>>;
  readonly has_unadopted: boolean;
  readonly stopped: string | null;
}

/** 一括翻訳バッチのリアルタイム進捗（コアの `ai::TranslateBatchProgress`）。 */
export interface TranslateBatchProgress {
  readonly batch_id: string;
  readonly lang: string;
  readonly completed: number;
  readonly total: number;
  readonly done: number;
  readonly partial: number;
  readonly skipped: number;
  readonly failed: number;
  readonly current_scene: string | null;
  readonly current_scene_title: string | null;
  readonly current_chunk: number | null;
  readonly current_chunk_total: number | null;
  readonly usage_total: AiUsage;
  readonly status: TranslateBatchStatus;
  readonly stopped_reason: string | null;
}

/** Tauri `ai-translate-batch-progress` イベントのペイロード。 */
export interface TranslateBatchProgressPayload {
  readonly session_id: number;
  readonly run: number;
  readonly progress: TranslateBatchProgress;
}

/** `ai_translate_batch_mark` の返却形。 */
export interface TranslateBatchMarkResult {
  readonly checkpoint: TranslateBatchCheckpoint | null;
  readonly has_unadopted: boolean;
}

/** `ai_batch_run` の返却形。 */
export interface AiBatchRunResult {
  readonly checkpoint: AiBatchCheckpoint;
  readonly findings: readonly AiResolvedBatchFinding[];
  readonly stopped: string | null;
  readonly history_problem: string | null;
}

/** AI 別ウィンドウからメインウィンドウの指定先へ移動する要求（T5-17）。 */
export type AiWindowNavigate =
  | { readonly kind: "scene"; readonly sceneId: string }
  | {
      readonly kind: "location";
      readonly file: string;
      readonly offset: number;
      /** 行ID（編集でバイト位置がずれても現在本文から再解決する）。 */
      readonly lineId?: string | null;
    }
  | { readonly kind: "entry"; readonly path: string }
  | {
      readonly kind: "plot";
      readonly file: string | null;
      readonly route: string | null;
    }
  | { readonly kind: "concept" }
  | { readonly kind: "flow" };

// ---- Phase 7（T7-02〜T7-06、D106）：既読ゲート・波及コスト・無変化シーン・3 骨格 ----

export type SceneReviewKind =
  | "stub"
  | "reviewed"
  | "partial_unread"
  | "unread_ai";

export interface SceneReviewStatus {
  readonly scene_id: string;
  readonly title: string;
  readonly file: string;
  readonly route: string | null;
  readonly total_chars: number;
  readonly reviewed_chars: number;
  readonly unread_ai_chars: number;
  readonly unread_ai_lines: number;
  readonly reviewed_ai_lines: number;
  readonly has_unassigned_ai_lines: boolean;
  readonly ai_line_ids: readonly string[];
  readonly unread_line_ids: readonly string[];
  readonly kind: SceneReviewKind;
}

export interface UnreadGateStatus {
  readonly blocked: boolean;
  readonly unread_scenes: number;
  readonly unread_chars: number;
  readonly scene_limit: number;
  readonly char_limit: number;
  readonly first_unread_scene: string | null;
  readonly message: string | null;
}

export interface ReviewSummary {
  readonly total_chars: number;
  readonly reviewed_chars: number;
  readonly unread_ai_chars: number;
  readonly unread_ai_lines: number;
  readonly unread_ai_scenes: number;
  readonly unread_line_ids: readonly string[];
  readonly reviewed_line_ids: readonly string[];
  readonly scenes: readonly SceneReviewStatus[];
  readonly gate: UnreadGateStatus;
  readonly problems: readonly string[];
}

export interface MarkSceneReviewedResult {
  readonly updated: number;
  readonly summary: ReviewSummary;
}

export interface ImpactSceneEntry {
  readonly scene_id: string;
  readonly title: string;
  readonly file: string;
  readonly route: string | null;
  readonly chars: number;
  readonly is_stub: boolean;
  readonly depth: number;
  readonly reviewed_chars: number;
  readonly unread_ai_chars: number;
}

export interface SummaryChangeImpact {
  readonly scene_id: string;
  readonly self_chars: number;
  readonly self_is_stub: boolean;
  readonly self_unread_ai_lines: number;
  readonly downstream_total: number;
  readonly downstream_written_scenes: number;
  readonly downstream_stub_scenes: number;
  readonly downstream_written_chars: number;
  readonly downstream_human_reviewed_scenes: number;
  readonly upstream_unconfirmed_scenes: readonly string[];
  readonly downstream_scenes: readonly ImpactSceneEntry[];
}

export interface StaticSceneFinding {
  readonly scene_id: string;
  readonly title: string;
  readonly file: string;
  readonly route: string | null;
  readonly chars: number;
  readonly span: Span;
  readonly message: string;
}

export interface SpotCheckCandidate {
  readonly chapter_file: string;
  readonly scene_id: string;
  readonly title: string;
  readonly route: string | null;
  readonly chars: number;
  readonly unread_ai_lines: number;
}

export interface StaticScenesReport {
  readonly static_scenes: readonly StaticSceneFinding[];
  readonly spot_checks: readonly SpotCheckCandidate[];
}

export interface StorySkeletonsRequest {
  readonly premise: string;
  readonly route_count?: number | null;
  readonly target_chars?: number | null;
  readonly notes?: string | null;
}

export interface SkeletonScenePlan {
  readonly id: string;
  readonly title: string;
  readonly summary: string;
  readonly next: readonly string[];
}

export interface SkeletonRoutePlan {
  readonly name: string;
  readonly synopsis: string;
  readonly scenes: readonly SkeletonScenePlan[];
}

export interface StorySkeletonOption {
  readonly title: string;
  readonly angle: string;
  readonly conflict: string;
  readonly ending_vision: string;
  readonly routes: readonly SkeletonRoutePlan[];
}

export interface PreparedStorySkeletons {
  readonly system: string;
  readonly user: string;
  readonly destination: string;
  readonly execution_signature: string;
  readonly model: string;
  readonly cloud: boolean;
  readonly confirm_before_send: boolean;
  readonly digest: string;
  readonly estimated_input_tokens: number;
  readonly input_limit_tokens: number;
  readonly output_limit_tokens: number;
  readonly problem: string | null;
}

export interface StorySkeletonsResult {
  readonly skeletons: readonly StorySkeletonOption[];
  readonly usage: AiUsage;
  readonly model: string;
  readonly repaired: boolean;
  readonly unread: readonly string[];
}

export interface SkeletonAdoptionPlan {
  readonly scenes: readonly SkeletonScene[];
  readonly synopses: readonly (readonly [string, string])[];
  readonly remapped_ids: readonly (readonly [string, string])[];
  readonly skipped_existing_synopses: readonly string[];
}

export interface AdoptStorySkeletonResult {
  readonly file: string;
  readonly text: string;
  readonly summary: Summary;
  readonly checks: readonly IrDiagnostic[];
  readonly added_scenes: number;
  readonly remapped_ids: readonly (readonly [string, string])[];
  readonly synopses_written: readonly string[];
  readonly skipped_synopses: readonly string[];
  readonly synopsis_errors: readonly string[];
  readonly changes: readonly FileChange[];
  readonly prior_line_provenance: readonly PriorLineProvenance[];
  readonly prior_field_provenance: readonly PriorFieldProvenance[];
}
