// 複数モデル並列比較（2〜3 スロット、単一スナップショット・副作用ゼロ・排他採用。T6-09、D104）の純粋ロジック。

import type {
  AiCompareSlotPrepared,
  AiConnectionChoice,
  AiEffortOverride,
  AiModelRole,
  AiRoleStatus,
  AiRunOutcome,
  AiRunTargetOverride,
  AiTask,
  CachedSummary,
  FileChange,
  FindingFixHint,
  RefineRequest,
} from "../core/types.ts";
import type { PersistentUndoRecord } from "./findingFix.ts";
import { ROLE_LABEL, type RunState } from "./model.ts";

/** コンテキスト起動（エディタ・キャラ詳細・プロット表示等）から比較パネルへ渡す凍結依頼。 */
export interface CompareRequest {
  readonly taskId: string;
  readonly taskName?: string;
  readonly scene: string | null;
  readonly route?: string | null;
  readonly refine?: RefineRequest | null;
  readonly fixHint?: FindingFixHint | null;
  readonly label?: string;
}

/** 比較スロットの編集可能な設定。 */
export type CompareSlotConfig =
  | {
      readonly id: string;
      readonly kind: "role";
      readonly role: AiModelRole;
    }
  | {
      readonly id: string;
      readonly kind: "connection";
      readonly connection: string;
      readonly model: string;
      readonly effort: AiEffortOverride;
    };

/** 比較スロット 1 件の実行状態。 */
export interface CompareSlotState {
  readonly slotIndex: number;
  readonly config: CompareSlotConfig;
  readonly run: number | null;
  readonly status: "idle" | "running" | "done" | "failed" | "cancelled";
  readonly prepared: AiCompareSlotPrepared | null;
  readonly stream: RunState | null;
  readonly outcome: AiRunOutcome | null;
  readonly error: string | null;
}

export type CompareUndo =
  | { readonly kind: "persistent"; readonly record: PersistentUndoRecord }
  | {
      readonly kind: "summary";
      readonly label: string;
      readonly scene: string;
      readonly changes: readonly FileChange[];
      readonly priorSummaryCache: CachedSummary | null;
      readonly writtenSummaryCache?: CachedSummary | null;
      readonly storyRestored?: boolean;
    }
  | {
      readonly kind: "production";
      readonly label: string;
      readonly undoToken: string;
      readonly file: string;
      readonly lang?: string | null;
    };

/** 比較結果の排他採用状態マシン（1 スロットのみ採用可、検証済み Undo で解除）。 */
export type CompareAdoptionState =
  | { readonly status: "idle" }
  | { readonly status: "adopting"; readonly slotIndex: number }
  | {
      readonly status: "adopted";
      readonly slotIndex: number;
      readonly label: string;
      readonly undo: CompareUndo | null;
    };

/** 単体比較 UI（AI 実行画面の「モデル比較」タブ）から直接起動できるタスクか（T6-09、D104）。 */
export function isStandaloneCompareTask(task: AiTask): boolean {
  if (task.level === "auto") return false;
  if (task.prompt === null) return false;
  if (
    task.id === "finding_fix_scene" ||
    task.id === "impact_fix_scene" ||
    task.id === "continue_scene"
  ) {
    return false;
  }
  if (task.scope === "selection") return false;
  if (
    task.context.some(
      (c) => c.kind === "target_entry" || c.kind === "impact_scope",
    )
  ) {
    return false;
  }
  if (
    task.output === "impact_findings" ||
    task.output === "continuation_candidates" ||
    task.output === "entry_questions" ||
    task.output === "field_candidates" ||
    task.output === "dialogue" ||
    task.output === "translations" ||
    task.output === "acting_notes"
  ) {
    return false;
  }
  return true;
}

/** スロット設定をバックエンド `RunTargetOverride` へ変換する（モデル上書き時は接続先の `via`/`provider` を必ず紐づける）。 */
export function toRunTargetOverride(
  config: CompareSlotConfig,
  connections: readonly AiConnectionChoice[] = [],
): AiRunTargetOverride {
  if (config.kind === "role") {
    return { kind: "role", role: config.role };
  }
  const cleanModel = config.model.trim();
  if (cleanModel === "") {
    return {
      kind: "connection",
      connection: config.connection,
      model: null,
      effort: config.effort,
    };
  }
  const conn = connections.find((c) => c.name === config.connection);
  const expectedVia = conn?.via ?? "api";
  const expectedProvider =
    expectedVia === "api" ? (conn?.provider ?? "openai-compatible") : null;
  return {
    kind: "connection",
    connection: config.connection,
    model: cleanModel,
    expected_via: expectedVia,
    expected_provider: expectedProvider,
    effort: config.effort,
  };
}

/** スロット設定の人間向けラベル。 */
export function compareSlotTitle(
  config: CompareSlotConfig,
  index: number,
): string {
  const prefix = `スロット ${index + 1}`;
  if (config.kind === "role") {
    return `${prefix}：役割 ${ROLE_LABEL[config.role]}`;
  }
  const model = config.model.trim();
  return model !== ""
    ? `${prefix}：${config.connection} · ${model}`
    : `${prefix}：${config.connection}`;
}

/** 初期 2 スロットの既定構成を作る（設定済みの役割または接続先から重複を減らして選ぶ）。 */
export function defaultCompareSlots(
  roles: readonly AiRoleStatus[],
  connections: readonly AiConnectionChoice[],
): CompareSlotConfig[] {
  const assignedRoles = roles.filter((r) => r.connection !== null);
  const firstRole = assignedRoles[0];
  const secondRole = assignedRoles[1];
  if (firstRole !== undefined && secondRole !== undefined) {
    return [
      {
        id: "slot-1",
        kind: "role",
        role: firstRole.role,
      },
      {
        id: "slot-2",
        kind: "role",
        role: secondRole.role,
      },
    ];
  }
  if (firstRole !== undefined) {
    const otherConn =
      connections.find((c) => c.name !== firstRole.connection) ??
      connections[0];
    return [
      {
        id: "slot-1",
        kind: "role",
        role: firstRole.role,
      },
      {
        id: "slot-2",
        kind: "connection",
        connection: otherConn?.name ?? "local",
        model: "",
        effort: "inherit",
      },
    ];
  }
  const first = connections[0]?.name ?? "local";
  const second = connections[1]?.name ?? connections[0]?.name ?? "cloud";
  return [
    {
      id: "slot-1",
      kind: "connection",
      connection: first,
      model: "",
      effort: "inherit",
    },
    {
      id: "slot-2",
      kind: "connection",
      connection: second,
      model: "",
      effort: "inherit",
    },
  ];
}

/**
 * 指定スロットを採用開始できるか（排他採用状態マシン）。
 * `allowSameSlotRepeat` が true のとき（企画書／設定DB／候補群など複数項目を順次採用する場合）は、
 * 既に採用済みの同一スロット内でのみ追加採用を許可し、他スロットは引き続きロックする。
 */
export function canAdoptCompareSlot(
  adoption: CompareAdoptionState,
  slotIndex: number,
  slotStatus: CompareSlotState["status"],
  allowSameSlotRepeat = false,
): boolean {
  if (slotStatus !== "done") return false;
  if (adoption.status === "idle") return true;
  if (
    allowSameSlotRepeat &&
    adoption.status === "adopted" &&
    adoption.slotIndex === slotIndex
  ) {
    return true;
  }
  return false;
}

/** 比較スロットの指摘応答が読取不能（findings 0 件かつ unread あり）か。 */
export function compareSlotHasUnreadableFindings(
  outcome: AiRunOutcome,
  output: AiTask["output"] | undefined,
): boolean {
  return (
    output === "findings" &&
    outcome.findings.length === 0 &&
    outcome.unread.length > 0
  );
}

/** 複数スロットの中にクラウド送信前確認が必要なスロットがあるか。 */
export function compareNeedsCloudConfirm(
  slots: readonly AiCompareSlotPrepared[],
): boolean {
  return slots.some(
    (s) =>
      s.ready &&
      s.connection?.cloud === true &&
      s.connection.confirm_before_send,
  );
}
