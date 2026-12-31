// AI実行の画面（docs/ui/mockups/07-ai.html、T3-7、D068）の判断：タスクの並べ方、指摘の持ち方、行のマーク、文。

import type {
  ActingNoteProposalItem,
  AiAssembled,
  AiConnectionChoice,
  AiEffort,
  AiEffortOverride,
  AiFinding,
  AiModelRole,
  AiPrepared,
  AiPreparedReady,
  AiProductionPrepareMeta,
  AiProposal,
  AiProposalFile,
  AiProposalView,
  AiRoleStatus,
  AiStreamPhase,
  AiTask,
  AiTaskInfo,
  AutoEvent,
  AutoResult,
  AutoScene,
  AutoStage,
  AutoStageName,
  BranchProposal,
  ContinuationCandidate,
  EntryDraft,
  EntryQuestion,
  FieldCandidate,
  FieldsWritten,
  FindingFixHint,
  FindingRecord,
  IdeaCandidate,
  IdeaSuggestion,
  ImpactFinding,
  PlotAt,
  PlotCandidate,
  PlotDraft,
  PlotWriteResult,
  RefineRequest,
  SceneSummary,
  SkeletonScene,
  SummarizeResult,
  SummaryDrift,
  TranslationProposalItem,
} from "../core/types.ts";

export type { FindingRecord } from "../core/types.ts";

import { locateLine } from "../preview/locate.ts";
import { entriesWrittenText, fieldsWrittenText } from "./fields.ts";

/** 段階の名前（モックの並び：自律、生成、提案、指摘）。 */
export const LEVEL_LABEL: Readonly<Record<AiTask["level"], string>> = {
  auto: "自律",
  generate: "生成",
  propose: "提案",
  review: "指摘",
};

const LEVEL_ORDER: readonly AiTask["level"][] = [
  "auto",
  "generate",
  "propose",
  "review",
];

export const SEVERITY_LABEL: Readonly<Record<AiFinding["severity"], string>> = {
  error: "誤り",
  warning: "警告",
  info: "情報",
};

/** タスクを段階ごとにまとめる（空の段階は出さない。段階の中はファイル名の順のまま）。 */
export function groupTasks(
  tasks: readonly AiTaskInfo[],
): { level: AiTask["level"]; label: string; tasks: AiTaskInfo[] }[] {
  return LEVEL_ORDER.map((level) => ({
    level,
    label: LEVEL_LABEL[level],
    tasks: tasks.filter((t) => t.task.level === level),
  })).filter((g) => g.tasks.length > 0);
}

/** 今のシーンを選んで実行するタスクか（文脈に `scene` か `previous_summaries` がある）。 */
export function needsScene(task: AiTask): boolean {
  return task.context.some(
    (c) => c.kind === "scene" || c.kind === "previous_summaries",
  );
}

/** タスクの定義のせいで実行できない理由（警告バナーで示す）。無ければ null。 */
export function taskBlocker(info: AiTaskInfo): string | null {
  if (info.unsupported !== null) return info.unsupported;
  if (info.task.prompt === null)
    return `${info.task.path} に prompt がありません`;
  return null;
}

/** 接続先のせいで実行できない理由。無ければ null。接続の様子はタイトルバーの AI の様子だけで言葉にするので、
 * ほかの画面ではバナーを出さず、押せないボタンと鍵のマークと、指を乗せたときのこの説明だけで示す（T4-17、U03）。
 */
export function connectionBlocker(info: AiTaskInfo): string | null {
  if (info.connection_problem !== null)
    return `${info.connection_problem}（タイトルバーのAIから）`;
  if (info.connection?.cloud === true && !info.connection.allowed)
    return "クラウドへ送らない設定になっています（タイトルバーのAIから）";
  return null;
}

/** 実行できない理由（タスクの定義のものを先に。無ければ null）。 */
export function blocker(info: AiTaskInfo): string | null {
  return taskBlocker(info) ?? connectionBlocker(info);
}

/** クラウド送信前の毎回確認が必要か（既定は偽＝1クリック実行。環境設定で有効にしたときだけ真。D093）。 */
export function needsCloudConfirm(info: AiTaskInfo): boolean {
  return (
    info.connection?.cloud === true &&
    info.connection.confirm_before_send === true
  );
}

/** 役割プロファイルの名前（T6-07、D104）。 */
export const ROLE_LABEL: Readonly<Record<AiModelRole, string>> = {
  fast: "高速",
  writing: "執筆",
  precise: "精密",
};

/** 役割・比較スロットにおける思考量の上書きラベル（T6-07・T6-09、D104）。 */
export const EFFORT_OVERRIDE_LABEL: Readonly<Record<AiEffortOverride, string>> =
  {
    inherit: "接続先のまま",
    off: "オフ（送らない）",
    low: "低",
    medium: "中",
    high: "高",
  };

/** タスク個別の選択値（接続先または `role:<役割>`）を分解する（T6-07）。 */
export function parseTaskTargetValue(value: string): {
  readonly connection: string | null;
  readonly role: AiModelRole | null;
} {
  if (value === "") return { connection: null, role: null };
  if (value === "role:fast") return { connection: null, role: "fast" };
  if (value === "role:writing") return { connection: null, role: "writing" };
  if (value === "role:precise") return { connection: null, role: "precise" };
  return { connection: value, role: null };
}

/** タスク個別の現在の選択値（`QuickRun`・`AiScreen` 共通。T6-07）。 */
export function formatTaskTargetValue(info: AiTaskInfo): string {
  if (info.role_override !== undefined && info.role_override !== null) {
    return `role:${info.role_override}`;
  }
  return info.override ?? "";
}

/** タスクの一覧に見せる行き先（T4-1、D093、T6-07：役割・個別・一括・自動フォールバックを添える）。 */
export function placeText(info: AiTaskInfo): string {
  if (info.connection === null) return "未設定";
  const place = info.connection.cloud ? "クラウド" : "ローカル";
  if (info.source === "role") {
    const role = info.effective_role ?? info.role_override ?? info.default_role;
    const tag = role !== undefined && role !== null ? ROLE_LABEL[role] : "役割";
    return info.role_override != null
      ? `${place} · 個別(${tag})`
      : `${place} · ${tag}`;
  }
  if (info.source === "machine") {
    if (info.role_override != null) {
      return `${place} · 個別(${ROLE_LABEL[info.role_override]})`;
    }
    return `${place} · 個別`;
  }
  if (info.source === "global") return `${place} · 一括`;
  if (info.source === "fallback") return `${place} · 自動`;
  return place;
}

/**
 * クラウドへ送るタスクの実行条件トークン（`execution_signature` 優先。重ねずに並べる）。
 * 人が確認した条件として同期の実行に渡す（コアが実行時の `execution_signature` と照合する。T4-1・D104）。
 */
export function cloudDestinations(infos: readonly AiTaskInfo[]): string[] {
  return [
    ...new Set(
      infos
        .filter((t) => t.connection?.cloud === true)
        .map(
          (t) =>
            t.connection?.execution_signature ??
            t.connection?.destination ??
            "",
        ),
    ),
  ].sort();
}

/**
 * 自律実行でクラウド送信前確認が必要なタスクごとの確認トークン（`taskId\tdestination`。D093）。
 * 別のタスクが同じクラウド送信先に切り替わったときも必ず再確認を求める。
 */
export function autoCloudConfirmEntries(
  infos: readonly AiTaskInfo[],
): string[] {
  return [
    ...new Set(
      infos
        .filter(needsCloudConfirm)
        .map(
          (t) =>
            `${t.task.id}\t${t.connection?.execution_signature ?? t.connection?.destination ?? ""}`,
        ),
    ),
  ].sort();
}

/** タスクの接続先の選択肢（T4-1）。`value` は接続先の名前で、定義・一括のままは ""。 */
export interface ConnectionOption {
  readonly value: string;
  readonly label: string;
}

function connectionChoiceLabel(c: AiConnectionChoice): string {
  const place =
    c.cloud === null ? "設定に誤り" : c.cloud ? "クラウド" : "ローカル";
  const ready = c.ready === false ? "・未設定" : "";
  return `${c.name}（${place}${ready}）`;
}

/** 全タスク一括の接続先の選択肢（D093・T6-07）。`value` が "" なら役割・タスク定義どおり（未設定は自動切替）。 */
export function globalConnectionOptions(
  connections: readonly AiConnectionChoice[],
  activeConnection: string | null,
  hasActiveRoles = false,
): ConnectionOption[] {
  const options: ConnectionOption[] = [
    {
      value: "",
      label: hasActiveRoles
        ? "役割プロファイル・タスク定義どおり（未設定は自動切替）"
        : "タスク定義どおり（未設定は自動切替）",
    },
    ...connections.map((c) => ({
      value: c.name,
      label: `すべて ${connectionChoiceLabel(c)}`,
    })),
  ];
  if (
    activeConnection !== null &&
    !connections.some((c) => c.name === activeConnection)
  ) {
    options.push({
      value: activeConnection,
      label: `すべて ${activeConnection}（作品に無い）`,
    });
  }
  return options;
}

/** 「一括／役割／定義のまま」、役割プロファイル一覧、接続先一覧。 */
export function connectionOptions(
  info: AiTaskInfo,
  connections: readonly AiConnectionChoice[],
  activeConnection: string | null = null,
  roles: readonly AiRoleStatus[] = [],
): ConnectionOption[] {
  const assignedRoles = roles.filter((r) => r.connection !== null);
  const defaultRoleStatus =
    info.default_role !== undefined
      ? assignedRoles.find((r) => r.role === info.default_role)
      : undefined;
  const defaultLabel =
    activeConnection !== null
      ? `一括設定のまま（${activeConnection}）`
      : defaultRoleStatus !== undefined
        ? `役割のまま（${ROLE_LABEL[defaultRoleStatus.role]}：${defaultRoleStatus.connection}）`
        : `定義のまま（${info.task.model ?? "既定の接続先"}）`;
  const options: ConnectionOption[] = [
    {
      value: "",
      label: defaultLabel,
    },
  ];
  for (const r of assignedRoles) {
    const modelNote =
      r.effective_model !== null ? ` · ${r.effective_model}` : "";
    const prob = r.problem !== null ? "・要確認" : "";
    options.push({
      value: `role:${r.role}`,
      label: `役割：${ROLE_LABEL[r.role]}（${r.connection}${modelNote}${prob}）`,
    });
  }
  if (
    info.role_override !== undefined &&
    info.role_override !== null &&
    !assignedRoles.some((r) => r.role === info.role_override)
  ) {
    options.push({
      value: `role:${info.role_override}`,
      label: `役割：${ROLE_LABEL[info.role_override]}（未割当）`,
    });
  }
  for (const c of connections) {
    options.push({
      value: c.name,
      label: connectionChoiceLabel(c),
    });
  }
  if (
    info.override !== null &&
    !connections.some((c) => c.name === info.override)
  ) {
    options.push({
      value: info.override,
      label: `${info.override}（作品に無い）`,
    });
  }
  return options;
}

/** 新しい実行の指摘を足す。同じタスクと同じ対象の前の指摘は置き換える。 */
export function mergeFindings(
  old: readonly FindingRecord[],
  fresh: readonly FindingRecord[],
  task: string,
  target: string | null,
): FindingRecord[] {
  return [
    ...old.filter((r) => !(r.task === task && r.target === target)),
    ...fresh,
  ];
}

/** 複数タスク・シーンの指摘を一括反映する（対象キーに一致する古い指摘は 0 件でも消去する。T6-10）。 */
export function mergeManyFindings(
  old: readonly FindingRecord[],
  fresh: readonly FindingRecord[],
  replaceKeys: readonly {
    readonly task: string;
    readonly target: string | null;
  }[],
): FindingRecord[] {
  const keySet = new Set(
    replaceKeys.map((k) => `${k.task}\0${k.target ?? ""}`),
  );
  for (const f of fresh) {
    keySet.add(`${f.task}\0${f.target ?? ""}`);
  }
  return [
    ...old.filter((r) => !keySet.has(`${r.task}\0${r.target ?? ""}`)),
    ...fresh,
  ];
}

/** シーンの指摘（文脈パネルの「AIの指摘」）。 */
export function findingsForScene(
  records: readonly FindingRecord[],
  scene: string | null,
): FindingRecord[] {
  if (scene === null) return [];
  return records.filter((r) => r.finding.scene === scene);
}

/** 行IDから、その行の指摘の文（エディタの行のマーク）。 */
export function findingLines(
  records: readonly FindingRecord[],
): ReadonlyMap<string, string> {
  const lines = new Map<string, string[]>();
  for (const r of records) {
    const id = r.finding.line;
    if (id === null || r.finding.unresolved) continue;
    const list = lines.get(id) ?? [];
    list.push(`${r.taskName}：${r.finding.message}`);
    lines.set(id, list);
  }
  return new Map([...lines].map(([id, list]) => [id, list.join("\n")]));
}

/** 見積もりと上限の文。 */
export function estimateText(a: AiAssembled): string {
  return `見積もり ${a.tokens.toLocaleString("ja-JP")} / 上限 ${a.limit.toLocaleString("ja-JP")} トークン（コンテキスト長 ${a.context_tokens.toLocaleString("ja-JP")}、出力トークンの上限 ${a.output_tokens.toLocaleString("ja-JP")}）`;
}

/** 削った節の文。 */
export function trimmedText(a: AiAssembled): string[] {
  return a.trimmed.map(
    (t) =>
      `${t.how === "shortened" ? "短くした" : "削った"}：${t.title}（${t.tokens.toLocaleString("ja-JP")}）`,
  );
}

/** 実行時の自動書き込み方針（T6-05・T6-06、D103）：リファインや修正起点では強制的に `"propose"`（自動書込ゼロ）。 */
export type WritePolicy = "auto" | "propose";

/** AI 実行の発生元（通常実行と指摘・診断修正ドロワーの結果を完全分離する。T6-06、D103）。 */
export type RunOrigin =
  | { readonly kind: "normal" }
  | { readonly kind: "finding_fix"; readonly findingKey: string }
  | { readonly kind: "diagnostic_fix"; readonly diagnosticKey: string };

/** 通常実行（指摘・診断修正ドロワー由来でない実行）か判定する。 */
export function isNormalRun(state: RunState | null | undefined): boolean {
  return state != null && (state.origin?.kind ?? "normal") === "normal";
}

/** 確認プレビュー（意図的 propose_only）と JSON 自動修復救済（repaired）の表示分離（T6-05、D103）。 */
export type PreviewMode = "propose_only" | "repaired";

/** スタブ下書き初回書き込み時の不変スナップショット（連鎖リファイン v1→v2→v3 で安全置換する。T6-05、D103）。 */
export interface StubDraftSnapshot {
  readonly sessionId: number | null;
  readonly file: string;
  readonly scene: string;
  /** 初回書き込み前のスタブ状態の章本文（不変。`replace_ai_draft` へ渡す）。 */
  readonly stubBeforeText: string;
  /** 初回書き込み前の対象シーン単体のスタブ本文（`RefineRequest.stub_base_scene_text` 用。他シーン行ID混入・12K超過を防止）。 */
  readonly stubBeforeSceneText: string;
  /** 直近の書き込み／置換後の章本文（次の置換でディスク一致確認に使う）。 */
  readonly afterWriteText: string;
  /** 直近の下書き本文（行IDなし）。 */
  readonly generatedBody: readonly string[];
  /** 直近の書き込み／置換で付与された行ID一覧。 */
  readonly writtenIds: readonly string[];
}

/** 実行・事前確認に渡す直交オプション（`refine` / `fixHint` / `writePolicy` / `origin`）。 */
export interface TaskRunExtra {
  readonly refine?: RefineRequest | null;
  readonly fixHint?: FindingFixHint | null;
  readonly writePolicy?: WritePolicy;
  readonly origin?: RunOrigin;
}

/** 走っている実行（ストリーミング途中表示・思考・自動修復遷移を含む。T6-05、D103）。 */
export interface RunState {
  readonly run: number;
  readonly task: string;
  readonly scene: string | null;
  /** 出力種別（ストリーミング枠の高さ判定に使用）。 */
  readonly output?: AiTask["output"];
  /** 発生元（通常 vs 指摘・診断修正ドロワー）。 */
  readonly origin?: RunOrigin;
  /** 現在の試行番号（1 = 初回、2 = JSON 自動修復）。 */
  readonly attempt?: number;
  /** 現在のストリームフェーズ。 */
  readonly phase?: AiStreamPhase;
  /** 届いた文字の数（思考内容も含む）。 */
  readonly chars: number;
  /** 思考中（推論モデルの思考内容が届いている。T4-2）。 */
  readonly thinking: boolean;
  /** 受信済みの非思考テキスト（最大 64 KiB、完了で確定カードへ置換）。 */
  readonly previewText?: string;
  /** プレビュー表示が 64 KiB 上限で切り詰められているか。 */
  readonly previewTruncated?: boolean;
  /** 最後に受理した `seq` 番号。 */
  readonly lastSeq?: number;
}

/** 送信内容に構造化出力を付けるときの通知（T4-2、D094）。 */
export const STRUCTURED_NOTE =
  "構造化出力：返す形（JSON Schema）を指定して送ります（環境設定でオフにできます）";

/** クラウド送信前確認時に添える JSON 自動修復リトライの明示（T6-04、D102）。 */
export const AUTO_REPAIR_CONFIRM_NOTE =
  "応答の JSON が崩れた場合のみ、同じ接続先へ 1 回だけ整形リトライを行います";

/** 送信内容に思考量を付けるときの通知（T4-28）。付けなければ null。 */
export function effortNote(effort: AiEffort | null): string | null {
  if (effort === null) return null;
  const label = { low: "低", medium: "中", high: "高" }[effort];
  return `思考量：${label}（${effort}）を付けて送ります（環境設定の接続先で変えられます）`;
}

/** 実行中の進み具合の文（T4-2・T6-05：思考・JSON 自動修復・通常受信を区別）。 */
export function progressText(state: RunState): string {
  const chars = state.chars.toLocaleString("ja-JP");
  if (state.phase === "repairing") {
    return `JSON 形式を整えています… · 受け取った文字 ${chars}`;
  }
  return state.thinking || state.phase === "thinking"
    ? `思考中です · 受け取った文字 ${chars}`
    : `受け取った文字 ${chars}`;
}

/** 実行の結果（タスクごとに最後のもの）。 */
export type RunResult =
  | {
      readonly kind: "ok";
      readonly run: number;
      readonly scene: string | null;
      readonly summary: string | null;
      readonly summaryProblem: string | null;
      /** 提案（`output: diff`。T3-8）と、出自に記録するモデル。 */
      readonly proposals: readonly AiProposal[];
      readonly model: string;
      /** 生成の下書き・ルートの骨格を書き込んだ結果の文（T3-9・T3-10。生成でなければ null）。 */
      readonly written: string | null;
      /** 書き込めたか（`written` があるとき）。 */
      readonly wroteOk: boolean;
      /** ルートの骨格（書き直すときに使う。T3-10）。 */
      readonly skeleton: readonly SkeletonScene[];
      /** 提案ノード（`output: proposals`。T3-10）。 */
      readonly branches: readonly BranchProposal[];
      /** アイデアメモの分類案（`output: ideas`。T3-10）。 */
      readonly ideas: readonly IdeaSuggestion[];
      /** アイデアの候補（`output: idea_candidates`。T4-29）。 */
      readonly ideaCandidates: readonly IdeaCandidate[];
      /** 企画書・設定の下書きを書いた結果（`output: concept`・`entries`。T4-4・T4-5。ファイルごとの書いた項目と
       * 案、案を見せたときの内容）。 */
      readonly fields: readonly FieldsWritten[];
      /** 設定の下書きで作ったエントリ（T4-5）。 */
      readonly created: readonly string[];
      /** 書かなかったものの理由（設定の下書き。T4-5）。 */
      readonly notes: readonly string[];
      /** 生成の下書き本文（行IDなし。スタブ下書きリファイン・確認プレビュー用。T6-05、D103）。 */
      readonly draftLines?: readonly string[];
      /** あらすじの純粋な生成本文（フロントマター無し。`PlotDraft::Written` 含むリファイン用。T6-05、D103）。 */
      readonly plotBody?: string | null;
      /** プレビュー表示モード（意図的な確認プレビューか自動修復救済か。T6-05、D103）。 */
      readonly previewMode?: PreviewMode;
      /** 軽量 1 往復リファイン由来の結果か（T6-05）。 */
      readonly refined?: boolean;
      /** リファイン実行が失敗または取り消されたときに直前の有効案を保持したまま示す通知（T6-05）。 */
      readonly refineError?: string | null;
      /** あらすじの下書き（`output: plot`。書いたか案か。T4-37）。 */
      readonly plotDraft?: PlotDraft | null;
      /** カード案（`output: plot_candidates`。T4-38）。 */
      readonly plotCandidates?: readonly PlotCandidate[];
      /** 設定DBエントリの項目候補（`output: field_candidates`。T4-39、D095）。 */
      readonly fieldCandidates?: readonly FieldCandidate[];
      /** 設定DBエントリへの問い返し質問（`output: entry_questions`。T4-39、D095）。 */
      readonly entryQuestions?: readonly EntryQuestion[];
      /** 試し掛け合いの本文（`output: dialogue`。T4-39、D095）。 */
      readonly dialogue?: string | null;
      /** 影響範囲スキャンの指摘（`output: impact_findings`。T4-41、D096）。 */
      readonly impactFindings?: readonly ImpactFinding[];
      /** カーソル位置の続き複数方向提案（`output: continuation_candidates`。T5-07、D098）。 */
      readonly continuationCandidates?: readonly ContinuationCandidate[];
      /** AI 多言語翻訳提案（`output: translations`。T6-11、D105）。 */
      readonly translations?: readonly TranslationProposalItem[];
      /** 翻訳要求行のうち応答から欠落した行 ID（T6-11）。 */
      readonly missingLineIds?: readonly string[];
      /** AI 収録演技メモ提案（`output: acting_notes`。T6-12、D105）。 */
      readonly actingNotes?: readonly ActingNoteProposalItem[];
      /** 対象行 0 件でトークン消費ゼロで終了したか（T6-11・T6-12）。 */
      readonly nothingToDo?: boolean;
      readonly nothingToDoReason?: string | null;
      /** 実制作タスクのチャンク残数・開示カテゴリ（T6-11・T6-12）。 */
      readonly productionMeta?: AiProductionPrepareMeta | null;
      /**
       * 依頼した対象（実行の `route` の引数。あらすじは JSON、骨格はルートの名前）と、書かずに候補として持ったか
       * （プロット表示。結果を依頼した列にだけ見せる。T4-37）。
       */
      readonly request?: string | null;
      readonly preview?: boolean;
      readonly sessionKey?: string;
      /** JSON 自動修復で救済された新規エントリ作成候補（人の確認後に作成。T6-04、D102）。 */
      readonly pendingEntries?: readonly EntryDraft[];
      /** JSON 自動修復リトライで結果を採用したか（T6-04、D102）。 */
      readonly repaired?: boolean;
      readonly unread: readonly string[];
      readonly tokens: string;
    }
  | {
      readonly kind: "failed";
      readonly run: number;
      readonly scene: string | null;
      readonly message: string;
      /** 依頼した対象（`ok` と同じ。ネタ出しの結果をどちらの画面に見せるかに使う。T4-38）。 */
      readonly request?: string | null;
      readonly sessionKey?: string;
    }
  | {
      readonly kind: "cancelled";
      readonly run: number;
      readonly scene: string | null;
      readonly sessionKey?: string;
    };

/** 実行の履歴（この画面を開いている間だけ）。 */
export interface HistoryEntry {
  readonly run: number;
  readonly taskName: string;
  /** 始めた時刻（`11:42`）。 */
  readonly at: string;
  readonly status: string;
}

/** 実行の結果の、履歴の文。 */
export function historyStatus(
  result: RunResult,
  findings: number,
  output: AiTask["output"],
): string {
  switch (result.kind) {
    case "ok":
      if (output === "summary")
        return result.summary === null
          ? "要約を読めません"
          : "要約を作りました";
      if (output === "diff")
        return result.proposals.length === 0
          ? "提案なし"
          : `提案 ${result.proposals.length}件`;
      if (output === "proposals")
        return result.branches.length === 0
          ? "分岐案なし"
          : `分岐案 ${result.branches.length}件`;
      if (output === "ideas")
        return result.ideas.length === 0
          ? "分類案なし"
          : `分類案 ${result.ideas.length}件`;
      if (output === "idea_candidates")
        return result.ideaCandidates.length === 0
          ? "候補なし"
          : `候補 ${result.ideaCandidates.length}件`;
      if (output === "plot_candidates") {
        const n = result.plotCandidates?.length ?? 0;
        return n === 0 ? "カード案なし" : `カード案 ${n}件`;
      }
      if (output === "field_candidates") {
        const n = result.fieldCandidates?.length ?? 0;
        return n === 0 ? "設定の案なし" : `設定の案 ${n}件`;
      }
      if (output === "entry_questions") {
        const n = result.entryQuestions?.length ?? 0;
        return n === 0 ? "質問なし" : `質問 ${n}件`;
      }
      if (output === "dialogue") {
        return result.dialogue === null || result.dialogue === undefined
          ? "掛け合いを読めません"
          : "掛け合いを生成しました";
      }
      if (output === "impact_findings") {
        const n = result.impactFindings?.length ?? 0;
        if (n === 0) {
          return result.unread.length > 0
            ? "影響の指摘を読めません"
            : "影響の矛盾なし";
        }
        return `影響の指摘 ${n}件`;
      }
      if (output === "continuation_candidates") {
        const n = result.continuationCandidates?.length ?? 0;
        if (n === 0) {
          return result.unread.length > 0
            ? "続きの案を読めません"
            : "続きの案なし";
        }
        return `続きの案 ${n}件`;
      }
      if (output === "plot") {
        // あらすじ（T4-37）：書いたか、案か、読めないか。
        const draft = result.plotDraft ?? null;
        if (draft === null) return "あらすじを読めません";
        return draft.kind === "written"
          ? "あらすじを書きました"
          : "あらすじの案";
      }
      if (output === "concept" || output === "entries") {
        // 企画書・設定の下書き（T4-4・T4-5）：作ったエントリ、書いた項目、案の数。
        const pendingCount = result.pendingEntries?.length ?? 0;
        const p = result.fields.reduce((n, f) => n + f.proposals.length, 0);
        if (
          result.repaired === true &&
          !result.wroteOk &&
          (p > 0 || pendingCount > 0)
        ) {
          return `自動修復案（確認待ち ${p + pendingCount}件）`;
        }
        if (
          result.fields.length === 0 &&
          result.created.length === 0 &&
          pendingCount === 0
        )
          return result.wroteOk ? "書く項目なし" : "書き込めませんでした";
        const w = result.fields.reduce((n, f) => n + f.written.length, 0);
        const made =
          result.created.length > 0 ? `${result.created.length}件作り、` : "";
        return w === 0 && p === 0 && pendingCount === 0
          ? "書く項目なし"
          : `${made}${w}項目を書き、案 ${p + pendingCount}件`;
      }
      if (output === "translations") {
        if (result.nothingToDo === true) return "対象行なし";
        const n = result.translations?.length ?? 0;
        const missing = result.missingLineIds?.length ?? 0;
        if (n === 0) {
          return result.unread.length > 0 ? "翻訳案を読めません" : "翻訳案なし";
        }
        return missing > 0
          ? `翻訳案 ${n}行（欠落 ${missing}行）`
          : `翻訳案 ${n}行`;
      }
      if (output === "acting_notes") {
        if (result.nothingToDo === true) return "対象行なし";
        const n = result.actingNotes?.length ?? 0;
        if (n === 0) {
          return result.unread.length > 0
            ? "演技メモ案を読めません"
            : "演技メモ案なし";
        }
        return `演技メモ案 ${n}件`;
      }
      if (output === "draft")
        return result.written === null
          ? "書き込みなし"
          : result.wroteOk
            ? "書き込みました"
            : "書き込めませんでした";
      if (findings === 0 && result.unread.length > 0) return "指摘を読めません";
      return findings === 0 ? "指摘なし" : `指摘 ${findings}件`;
    case "failed":
      return "失敗";
    case "cancelled":
      return "取り消し";
  }
}

/** JSON 自動修復リトライの対象となる JSON 出力タスクか（T6-04、D102）。 */
export function supportsJsonRepair(output: AiTask["output"]): boolean {
  return (
    output !== "summary" &&
    output !== "proposals" &&
    output !== "draft" &&
    output !== "plot" &&
    output !== "dialogue"
  );
}

/** JSON 自動修復で救済された `concept`/`entries` の自動書き込みを見送り人の確認へ回すべきか（T6-04、D102）。 */
export function shouldDeferRepairedAutoWrite(
  output: AiTask["output"],
  repaired: boolean | undefined,
): boolean {
  return repaired === true && (output === "concept" || output === "entries");
}

/** 自律実行の課金相当トークン進捗（`budget <= 0` 防御・`aria-valuenow` の上限クランプ付き。T6-02、D102）。 */
export function autoBudgetProgress(
  tokens: number,
  cachedTokens: number,
  budget: number | null,
): {
  readonly billable: number;
  readonly valueNow: number;
  readonly percent: number;
} | null {
  if (budget === null || budget <= 0) return null;
  const billable = Math.max(0, tokens - Math.max(0, cachedTokens));
  const valueNow = Math.min(budget, billable);
  const percent = Math.min(100, Math.max(0, (billable / budget) * 100));
  return { billable, valueNow, percent };
}

/** 実行の結果のトークン数の文（キャッシュヒット・作成内数付き。T6-02、D102）。 */
export function tokensText(usage: {
  readonly input_tokens: number;
  readonly output_tokens: number;
  readonly cached_input_tokens?: number;
  readonly cache_creation_input_tokens?: number;
  readonly estimated: boolean;
}): string {
  const cached = usage.cached_input_tokens ?? 0;
  const created = usage.cache_creation_input_tokens ?? 0;
  let cacheNote = "";
  if (usage.input_tokens > 0) {
    if (cached > 0 && created > 0) {
      const pct = Math.min(
        100,
        Math.round((cached / usage.input_tokens) * 100),
      );
      cacheNote = `（キャッシュ ${cached.toLocaleString("ja-JP")} / ${pct}%・作成 ${created.toLocaleString("ja-JP")}）`;
    } else if (cached > 0) {
      const pct = Math.min(
        100,
        Math.round((cached / usage.input_tokens) * 100),
      );
      cacheNote = `（キャッシュ ${cached.toLocaleString("ja-JP")} / ${pct}%）`;
    } else if (created > 0) {
      cacheNote = `（キャッシュ作成 ${created.toLocaleString("ja-JP")}）`;
    }
  }
  return `入力 ${usage.input_tokens.toLocaleString("ja-JP")}${cacheNote}・出力 ${usage.output_tokens.toLocaleString("ja-JP")} トークン${usage.estimated ? "（文字数からの見積もり）" : ""}`;
}

/**
 * 指摘の行へ移る位置（エディタの位置）。行IDで今の本文の中を探し（実行の後に本文が変わっても付いていく）、
 * 無ければ実行したときのバイト位置に戻る。どちらも無ければ null。
 */
export function findingOffset(text: string, finding: AiFinding): number | null {
  if (finding.line === null && finding.span === null) return null;
  return locateLine(
    text,
    finding.unresolved ? null : finding.line,
    finding.span?.[0] ?? -1,
  );
}

/** 見た送信内容が、今のタスク・対象のシーン・接続先・実行条件（思考量等）のものか（違えば古いので使わない）。 */
export function preparedFor(
  prepared: AiPrepared | null,
  task: string,
  scene: string | null,
  destination?: string | null,
  executionSignature?: string | null,
): prepared is AiPreparedReady {
  if (
    prepared === null ||
    prepared.nothing_to_do === true ||
    prepared.assembled === null ||
    prepared.connection === null ||
    prepared.assembled.task !== task ||
    prepared.assembled.scene !== scene
  ) {
    return false;
  }
  if (destination !== undefined) {
    if (
      destination === null ||
      prepared.connection.destination !== destination
    ) {
      return false;
    }
  }
  if (
    executionSignature !== undefined &&
    prepared.connection.execution_signature !== undefined
  ) {
    return (
      executionSignature !== null &&
      prepared.connection.execution_signature === executionSignature
    );
  }
  return true;
}

/** 提案のまとまり（実行の結果か、`ai/proposals/` のファイル。T3-8）。 */
export interface ProposalSet {
  /** `run-12`・`file:ai/proposals/x.md`。 */
  readonly id: string;
  readonly label: string;
  /** 採用した行の出自の記録に書くタスクとモデル。 */
  readonly task: string;
  readonly model: string;
  readonly proposals: readonly AiProposal[];
}

/** 提案の内容から作る鍵（ファイルが外部で書き換わったら、別のまとまりとして再照合し、却下も忘れる）。 */
export function proposalsKey(proposals: readonly AiProposal[]): string {
  let hash = 0x811c9dc5;
  for (const ch of JSON.stringify(proposals)) {
    hash ^= ch.codePointAt(0) ?? 0;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash.toString(16);
}

/** `ai/proposals/` のファイルの提案のまとまり。タスクとモデルが書かれていなければ、外部のものとして記録する。 */
export function fileProposalSet(file: AiProposalFile): ProposalSet {
  return {
    id: `file:${file.path}:${proposalsKey(file.proposals)}`,
    label: file.path.replace(/^ai\/proposals\//, ""),
    task: file.task ?? "external:proposals",
    model: file.model ?? "unknown",
    proposals: file.proposals,
  };
}

/** 提案の様子の文。 */
export function proposalStatusText(view: AiProposalView): string {
  switch (view.status.kind) {
    case "ready":
      return "採用できます";
    case "same":
      return "採用済み（今の文と同じ）";
    case "blocked":
      return view.status.reason;
  }
}

/** 採用できる提案（却下したものを除く）の、並びの番号。 */
export function adoptableIndexes(
  views: readonly AiProposalView[],
  rejected: ReadonlySet<number>,
): number[] {
  return views.flatMap((v, i) =>
    v.status.kind === "ready" && !rejected.has(i) ? [i] : [],
  );
}

/** 採用する提案を、章のファイルごとにまとめる（ファイルの分からない提案は除く）。 */
export function proposalsByFile(
  views: readonly AiProposalView[],
): Map<string, AiProposal[]> {
  const out = new Map<string, AiProposal[]>();
  for (const v of views) {
    if (v.file === null) continue;
    const list = out.get(v.file) ?? [];
    list.push(v.proposal);
    out.set(v.file, list);
  }
  return out;
}

/** 自律の段階の名前（T3-9）。 */
export const STEP_LABEL: Readonly<Record<string, string>> = {
  beats: "展開メモ",
  draft: "本文",
  check: "点検",
  fix: "直し",
  write: "書き込み",
};

/** 走っている自律の実行（進み具合の通知から作る）。 */
export interface AutoRun {
  readonly run: number;
  readonly task: string;
  readonly file: string;
  /** 下書きにするシーン（本文の順）。 */
  readonly planned: readonly string[];
  /** 今の段。 */
  readonly current: {
    readonly scene: string;
    readonly step: string;
    readonly iteration: number;
  } | null;
  /** 終わったシーン。 */
  readonly done: readonly AutoScene[];
  readonly tokens: number;
  readonly cachedTokens?: number;
  readonly budget: number | null;
  /** 今の企画と設定の段階と、終わった段（T4-6）。 */
  readonly stage: AutoStageName | null;
  readonly stagesDone: readonly AutoStage[];
}

/** 企画と設定の段階の名前（T4-6）。 */
export const STAGE_LABEL: Readonly<Record<AutoStageName, string>> = {
  concept: "企画書の空欄を埋める",
  entries: "不足している設定を作る",
  entries_after: "章の後に設定を作る",
};

/** 段階の結果の文（T4-6）：作ったエントリと書いた項目（名前つき）、案、検証。 */
export function autoStageText(stage: AutoStage): string {
  if (stage.status !== "written")
    return (
      stage.message ?? (stage.status === "failed" ? "失敗" : "行いませんでした")
    );
  const body =
    stage.stage === "concept"
      ? stage.files.map((f) => fieldsWrittenText(f)).join("。")
      : entriesWrittenText({
          created: stage.created,
          files: stage.files,
          notes: stage.notes,
          provenance_problem: null,
        });
  const checked =
    stage.issues.length === 0
      ? "検証 問題なし"
      : `検証 ${stage.issues.length}件`;
  return `${body === "" ? "書くものはありませんでした" : body}（${checked}）`;
}

/** 進み具合の通知を適用する。 */
export function applyAutoEvent(run: AutoRun, event: AutoEvent): AutoRun {
  switch (event.kind) {
    case "planned":
      return { ...run, planned: event.scenes };
    case "step":
      return {
        ...run,
        current: {
          scene: event.scene,
          step: event.step,
          iteration: event.iteration,
        },
      };
    case "scene_done":
      return { ...run, current: null, done: [...run.done, event.scene] };
    case "tokens":
      return { ...run, tokens: event.used, cachedTokens: event.cached ?? 0 };
    case "stage":
      return { ...run, stage: event.stage };
    case "stage_done":
      return {
        ...run,
        stage: null,
        stagesDone: [...run.stagesDone, event.stage],
      };
  }
}

/** 自律をブランチで実行した後の文。 */
export function autoBranchText(
  branch: NonNullable<AutoResult["branch"]>,
): string {
  const { name, base, committed, kept, problem } = branch;
  if (committed === null)
    return `ブランチ ${name} に書きました。${problem ?? "コミットできませんでした"}`;
  if (!committed && !kept)
    return `何も書き込まなかったので、空のブランチ ${name} を消して ${base} に戻りました。${problem ?? ""}`;
  if (problem !== null)
    return committed
      ? `ブランチ ${name} にコミットしました。${problem}`
      : problem;
  return committed
    ? `ブランチ ${name} に書いてコミットし、${base} に戻りました。下の「AIのブランチ」で差分を見て取り込みます。`
    : `ブランチ ${name} に変更はありませんでした。${base} に戻りました。`;
}

/** シーンの様子の文（自律の進み具合の表）。 */
export function autoSceneText(run: AutoRun, scene: string): string {
  const done = run.done.find((d) => d.scene === scene);
  if (done !== undefined) {
    if (done.status === "written") {
      if (done.message !== null) {
        return done.issues.length === 0
          ? `書き込みました（${done.message}）`
          : `書き込みました（${done.message}・点検 ${done.issues.length}件）`;
      }
      return done.issues.length === 0
        ? done.iterations === 0
          ? "書き込みました（点検 問題なし）"
          : `書き込みました（${done.iterations}回直して 問題なし）`
        : `書き込みました（点検が ${done.issues.length}件残っています）`;
    }
    return (
      done.message ??
      (done.status === "failed" ? "失敗" : "書き込みませんでした")
    );
  }
  if (run.current?.scene === scene) {
    const step = STEP_LABEL[run.current.step] ?? run.current.step;
    return run.current.iteration > 0
      ? `${step}中（${run.current.iteration}回目）`
      : `${step}中`;
  }
  return "待機";
}

// ---- プロットとフローへの AI 支援（T3-10） ----

/** ほかの画面（フロー図、企画の画面）から1つのタスクを実行するためのもの。 */
export interface TaskRunner {
  /** タスク（無ければ null。`ai/<名前>.yaml` が無い）。 */
  readonly info: AiTaskInfo | null;
  readonly running: RunState | null;
  readonly onPrepare: (
    task: string,
    scene: string | null,
    extra?: TaskRunExtra,
  ) => Promise<AiPrepared>;
  readonly onRun: (
    info: AiTaskInfo,
    scene: string | null,
    digest: string | null,
    extra?: TaskRunExtra,
  ) => void;
  readonly onCancel: () => void;
  /** この場でタスクの接続先・役割を切り替えられるようにする材料（D093・T6-07）。 */
  readonly connections?: readonly AiConnectionChoice[];
  readonly roles?: readonly AiRoleStatus[];
  readonly activeConnection?: string | null;
  readonly onChooseConnection?: (
    task: string,
    connection: string | null,
    role?: AiModelRole | null,
  ) => Promise<void>;
}

/** ルートの骨格を作るタスク（生成の段階で本文に書き、今のシーンを文脈に入れない）か。 */
export function isSkeleton(task: AiTask): boolean {
  return (
    task.level === "generate" &&
    task.output === "draft" &&
    !task.context.some((c) => c.kind === "scene")
  );
}

/** 使うタスク：`id` のタスク、無ければ `fits` に合う最初のタスク。 */
export function findTask(
  tasks: readonly AiTaskInfo[] | null,
  id: string,
  fits: (task: AiTask) => boolean,
): AiTaskInfo | null {
  if (tasks === null) return null;
  return (
    tasks.find((t) => t.task.id === id) ??
    tasks.find((t) => fits(t.task)) ??
    null
  );
}

/** 提案ノードと分類案の見分け（回または名前空間と順番）。 */
export function resultKey(run: number | string, index: number): string {
  return `${run}-${index}`;
}

/** 提案ノードの記号（A、B、C…）。 */
export function proposalLetter(index: number): string {
  return String.fromCharCode(65 + (index % 26));
}

/** 提案ノードの行き先の文（`s013a に合流`、`新規 · 紬と会う`）。 */
export function branchTargetText(
  p: BranchProposal,
  scenes: readonly SceneSummary[],
): string {
  const stub = p.stubs.find((s) => s.id === p.target);
  if (stub !== undefined) return `新規 ${stub.id} · ${stub.title}`;
  const scene = scenes.find((s) => s.id === p.target);
  return scene === undefined
    ? `${p.target}（無いシーン）`
    : `${p.target}「${scene.title}」に合流`;
}

/** AI が書いた結果の文（提案ノードの採用、ルートの骨格）。 */
export function plotWrittenText(result: PlotWriteResult, what: string): string {
  switch (result.kind) {
    case "refused":
      return `書きませんでした：${result.reason}`;
    case "conflict":
      return result.deleted
        ? "章が外部で消されていたので、書きませんでした"
        : "章が外部で変わっていたので、書きませんでした。取り込んでからもう一度";
    case "saved": {
      const checks =
        result.verification.length === 0
          ? "検証：問題なし"
          : `検証：${result.verification.length}件（${result.verification.join("／")}）`;
      const problem =
        result.provenance_problem === null
          ? ""
          : `。出自を記録できませんでした：${result.provenance_problem}`;
      return `${what}（${result.file}）。${checks}${problem}`;
    }
  }
}

/** 分類案を適用したタグ（今のタグの後ろに、無いものだけを足す）。 */
export function mergedTags(
  current: readonly string[],
  suggested: readonly string[],
): string[] {
  const out = [...current];
  for (const t of suggested) if (!out.includes(t)) out.push(t);
  return out;
}

/** ルートの名前の候補（シーンのメタ情報の route。本文の順）。 */
export function routeNames(scenes: readonly SceneSummary[]): string[] {
  const out: string[] = [];
  for (const s of scenes) {
    const r = s.meta.route;
    if (r !== null && r !== "" && !out.includes(r)) out.push(r);
  }
  return out;
}

/** ルートの骨格を書く先（T3-10）：対象のルートと、書く章（今ある章か、新しい章の名前）。 */
export interface SkeletonTarget {
  readonly route: string | null;
  readonly file: string | null;
  readonly newChapter: string | null;
  /** 書かずに候補として見せる（プロット表示のあらすじをカードに分割する。T4-37）。 */
  readonly preview?: boolean;
  /** 軽量リファイン依頼（T6-05）。 */
  readonly refine?: RefineRequest | null;
  /** 指摘・診断修正の補足引数（T6-06）。 */
  readonly fixHint?: FindingFixHint | null;
  /** 実行時の自動書き込み方針（T6-05・T6-06）。 */
  readonly writePolicy?: WritePolicy;
  /** 実行の発生元（結果スロットの分離用。T6-06）。 */
  readonly origin?: RunOrigin;
}

/** 章の要約をまとめて作り直している回（T3-10）。 */
export interface SummarizeRun {
  readonly run: number;
  readonly file: string;
  readonly scene: string | null;
  readonly done: number;
  readonly total: number;
}

/** 同期のずれの見分け（シーンと案）。 */
export function driftKey(d: SummaryDrift): string {
  return `${d.scene}\n${d.proposed}`;
}

/** AI実行の画面の、プロットとフローへの支援（T3-10）。 */
export interface PlotAi {
  readonly chapters: readonly string[];
  readonly branchHidden: ReadonlySet<string>;
  /** 提案ノードを採用する（`task` は出自に記録するタスク）。結果の文を返す。 */
  readonly onAdoptBranch: (
    proposal: BranchProposal,
    key: string,
    model: string,
    task: string,
  ) => Promise<string>;
  readonly onRejectBranch: (key: string) => void;
  readonly drift: readonly SummaryDrift[] | null;
  /** 章ごとの、要約を作り直すシーンの数。 */
  readonly driftPending: Readonly<Record<string, number>>;
  readonly driftError: string | null;
  readonly driftHidden: ReadonlySet<string>;
  readonly onRejectDrift: (key: string) => void;
  readonly onAdoptDrift: (drift: SummaryDrift) => Promise<string | null>;
  readonly summarizeRun: SummarizeRun | null;
  readonly summarizeResult: SummarizeResult | null;
  readonly summarizeError: string | null;
  readonly onSummarize: (
    task: string,
    file: string,
    confirmedCloud: readonly string[],
  ) => void;
  readonly onCancelSummarize: () => void;
}

/** ネタ出しの数の欄（1〜10。読めなければ既定の5。T4-29）。 */
export function ideaCount(text: string): number {
  const plain = text
    .trim()
    .replace(/[０-９]/g, (d) => String.fromCharCode(d.charCodeAt(0) - 0xfee0));
  const n = Number(plain);
  if (!/^\d+$/.test(plain) || !Number.isSafeInteger(n) || n < 1) return 5;
  return Math.min(n, 10);
}

/**
 * ネタ出しの依頼を、実行の引数（`route`）にする（T4-29）。プロット表示から依頼するときは対象のルート（T4-38。
 * ルートの無い列は空の文字で、ルートを限らない）も入れる（結果をどちらの画面に見せるかのマークにもなる）。
 */
export function ideaRequestArg(
  direction: string,
  count: number,
  route?: string | null,
): string {
  return JSON.stringify(
    route === undefined
      ? { direction: direction.trim(), count }
      : { direction: direction.trim(), count, route: route ?? "" },
  );
}

/**
 * ネタ出しの依頼の対象のルート（`ideaRequestArg` の逆。T4-38）：プロット表示から依頼したものは列のルート（ルートの
 * 無い列は null）、企画の画面から依頼したもの（ルートを書いていない）は undefined。
 */
export function ideaRequestRoute(
  arg: string | null | undefined,
): string | null | undefined {
  if (arg === null || arg === undefined) return undefined;
  try {
    const parsed = JSON.parse(arg) as { route?: unknown };
    if (typeof parsed.route !== "string") return undefined;
    return parsed.route === "" ? null : parsed.route;
  } catch {
    return undefined;
  }
}

/**
 * あらすじのタスク（T4-37）の依頼：対象のルート（null はルートの無いシーンの列）と方向性（実行の `route` の引数に
 * JSON で渡す。コアの `ai::PlotRequest`）。
 */
export function plotRequestArg(
  route: string | null,
  direction: string,
): string {
  return JSON.stringify({ route, direction: direction.trim() });
}

/**
 * カード案（T4-38）の依頼：対象のルート、案を出す位置（そのカードの差し替え・直前・直後）、数、方向性（コアの
 * `ai::PlotRequest`）。
 */
export function plotCandidatesArg(
  route: string | null,
  at: PlotAt,
  count: number,
  direction: string,
): string {
  return JSON.stringify({ route, direction: direction.trim(), at, count });
}

/** カード案の依頼の位置（`plotCandidatesArg` の逆。無ければ null）。 */
export function plotRequestAt(arg: string | null | undefined): PlotAt | null {
  if (arg === null || arg === undefined) return null;
  try {
    const parsed = JSON.parse(arg) as { at?: unknown };
    const at = parsed.at as { kind?: unknown; scene?: unknown } | undefined;
    if (
      at === undefined ||
      at === null ||
      typeof at.scene !== "string" ||
      (at.kind !== "replace" && at.kind !== "before" && at.kind !== "after")
    )
      return null;
    return { kind: at.kind, scene: at.scene };
  } catch {
    return null;
  }
}

/** あらすじの依頼のルート（`plotRequestArg` の逆。JSON でなければ、ルートの名前そのもの）。 */
export function plotRequestRoute(arg: string | null): string | null {
  if (arg === null) return null;
  try {
    const parsed = JSON.parse(arg) as { route?: unknown };
    return typeof parsed.route === "string" ? parsed.route : null;
  } catch {
    return arg;
  }
}
