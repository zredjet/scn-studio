// 全 AI 指摘カード＆検証診断（段階 1・2）からの 1 クリック修正案生成の純粋ルーティングロジック（T6-06、D103）。
// React・DOM に依存させず、単体テストで対象マトリクス・fail-closed・W702 エンディング抽出を検証する。

import {
  adoptModesForField,
  isFieldCompatibleWithType,
} from "../bible/characterDev.ts";
import { BODY_KEY } from "../bible/origin.ts";
import type {
  AiFinding,
  BranchProposal,
  DiagnosticFixAction,
  DiagnosticFixPlan,
  FieldAdoptItem,
  FieldAdoptMode,
  FieldCandidate,
  FieldDef,
  FieldProposal,
  FieldsWritten,
  FileChange,
  FindingFixHint,
  FindingFixSceneRequest,
  IrDiagnostic,
  JsonValue,
  PriorFieldProvenance,
  PriorLineProvenance,
  SceneChoiceOption,
  SceneSummary,
} from "../core/types.ts";

/** 修正ドロワーで実行できる修正アクション種別。 */
export type FindingFixActionKind =
  | "scene_diff"
  | "plot"
  | "branch"
  | "concept"
  | "append_ending"
  | "entry"
  | "create_entry";

/** 指摘・診断 1 件に対する修正アクションの定義。 */
export interface FindingFixOption {
  readonly id: string;
  readonly kind: FindingFixActionKind;
  readonly label: string;
  readonly primary: boolean;
  readonly source: string;
  readonly message: string;
  readonly code: string | null;
  readonly scene: string | null;
  readonly line: string | null;
  readonly excerpt: string | null;
  readonly strictLineScope: boolean;
  readonly route: string | null;
  /** 固定対象の設定DBエントリパス（`setting_check` のようにユーザーに選ばせるときは null）。 */
  readonly targetEntryPath: string | null;
  readonly fieldKey: string | null;
  readonly refFieldKey: string | null;
  readonly direction: string | null;
  readonly entryType: string | null;
  readonly entryId: string | null;
  readonly suggestedName: string | null;
  readonly endingId: string | null;
  readonly targetSceneId: string | null;
  readonly candidateFromScenes: readonly SceneChoiceOption[];
}

/** 検証画面の一覧・選択で同一スパンの複数 W806 等も一意に区別する診断キー（T6-06、D103）。 */
export function diagnosticKeyOf(d: IrDiagnostic): string {
  return `${d.code}\u0000${d.file}\u0000${d.span[0]}\u0000${d.span[1]}\u0000${d.message}`;
}

/** すべての修正・採用経路で共通の 1 手 Undo 記録（CheckScreen 上部の永続 Undo バナーでも共有。T6-06、D103）。 */
export type PersistentUndoRecord =
  | {
      readonly id: number;
      readonly kind: "story";
      readonly label: string;
      readonly changes: readonly FileChange[];
      readonly priorLineProvenance?: readonly PriorLineProvenance[];
      readonly priorFieldProvenance?: readonly PriorFieldProvenance[];
      readonly resetBranchKey?: string;
    }
  | {
      readonly id: number;
      readonly kind: "bible";
      readonly label: string;
      readonly changes: readonly FileChange[];
      readonly priorFieldProvenance: readonly PriorFieldProvenance[];
      readonly resetField?: {
        readonly run: number | string;
        readonly proposal: FieldProposal;
        readonly beforeText: string;
      };
    }
  | {
      readonly id: number;
      readonly kind: "created_entry";
      readonly label: string;
      readonly path: string;
      readonly expectedText: string;
      readonly priorFieldProvenance: readonly PriorFieldProvenance[];
    };

function emptyOption(
  base: Pick<
    FindingFixOption,
    "id" | "kind" | "label" | "primary" | "source" | "message"
  >,
  extra: Partial<FindingFixOption> = {},
): FindingFixOption {
  return {
    code: null,
    scene: null,
    line: null,
    excerpt: null,
    strictLineScope: false,
    route: null,
    targetEntryPath: null,
    fieldKey: null,
    refFieldKey: null,
    direction: null,
    entryType: null,
    entryId: null,
    suggestedName: null,
    endingId: null,
    targetSceneId: null,
    candidateFromScenes: [],
    ...base,
    ...extra,
  };
}

/**
 * AI 指摘カード 1 件に対する修正アクション一覧を決める（docs/plan/phase6.md 420–427 行のマトリクス）。
 */
export function optionsForAiFinding(params: {
  readonly task: string;
  readonly finding: AiFinding;
  readonly sceneSummary?: SceneSummary | null;
  readonly route?: string | null;
}): {
  readonly options: readonly FindingFixOption[];
  readonly blockedReason: string | null;
} {
  const { task, finding, sceneSummary = null, route = null } = params;
  // 未解決の指摘（本文に存在しない行ID・シーンID）は必ず fail-closed で抑止する。
  if (finding.unresolved) {
    return {
      options: [],
      blockedReason:
        "指摘された行またはシーンが本文に見つからないため、修正案を作れません。",
    };
  }

  // concept_questions（企画書とメモへの問い返し）：企画書の追記案（propose_only）へ接続。
  if (
    task === "concept_questions" &&
    finding.line === null &&
    finding.scene === null
  ) {
    return {
      options: [
        emptyOption({
          id: "concept",
          kind: "concept",
          label: "企画書の追記案を出す",
          primary: true,
          source: task,
          message: finding.message,
        }),
      ],
      blockedReason: null,
    };
  }

  // plot_review：主アクション「あらすじ改訂案を出す（plot_sync）」、非スタブ/行あり時は副アクション「シーン本文を直す」。
  // 指摘に特定シーンがあるときは選択列よりシーン所属のルートを優先し、共通/別ルート誤認を防ぐ。
  if (task === "plot_review") {
    const resolvedRoute = sceneSummary?.meta.route ?? route ?? null;
    const options: FindingFixOption[] = [
      emptyOption(
        {
          id: "plot",
          kind: "plot",
          label: "あらすじ改訂案を出す",
          primary: true,
          source: task,
          message: finding.message,
        },
        {
          route: resolvedRoute,
          scene: finding.scene,
        },
      ),
    ];
    if (
      finding.scene !== null &&
      (finding.line !== null || sceneSummary?.is_stub === false)
    ) {
      options.push(
        emptyOption(
          {
            id: "scene_diff",
            kind: "scene_diff",
            label: "シーン本文を直す",
            primary: false,
            source: task,
            message: finding.message,
          },
          {
            scene: finding.scene,
            line: finding.line,
            route: resolvedRoute,
          },
        ),
      );
    }
    return { options, blockedReason: null };
  }

  // thin_branches：分岐案（branch_ideas）＋本文差分（finding_fix_scene）。
  if (task === "thin_branches" && finding.scene !== null) {
    return {
      options: [
        emptyOption(
          {
            id: "branch",
            kind: "branch",
            label: "分岐案を出す",
            primary: true,
            source: task,
            message: finding.message,
          },
          {
            scene: finding.scene,
            route: route ?? sceneSummary?.meta.route ?? null,
          },
        ),
        emptyOption(
          {
            id: "scene_diff",
            kind: "scene_diff",
            label: "修正案を出す（本文差分）",
            primary: false,
            source: task,
            message: finding.message,
          },
          {
            scene: finding.scene,
            line: finding.line,
            route: route ?? sceneSummary?.meta.route ?? null,
          },
        ),
      ],
      blockedReason: null,
    };
  }

  // その他（tone_check / setting_check / wording_check / カスタム findings）：シーンがあれば本文差分。
  if (finding.scene !== null) {
    const options: FindingFixOption[] = [
      emptyOption(
        {
          id: "scene_diff",
          kind: "scene_diff",
          label: "修正案を出す（本文差分）",
          primary: true,
          source: task,
          message: finding.message,
        },
        {
          scene: finding.scene,
          line: finding.line,
          route: route ?? sceneSummary?.meta.route ?? null,
        },
      ),
    ];
    if (task === "setting_check") {
      options.push(
        emptyOption(
          {
            id: "entry",
            kind: "entry",
            label: "設定DBを直す…",
            primary: false,
            source: task,
            message: finding.message,
          },
          {
            scene: finding.scene,
            direction: `設定矛盾の指摘を解消するよう整合を取る：${finding.message}`,
          },
        ),
      );
    }
    return { options, blockedReason: null };
  }

  return { options: [], blockedReason: null };
}

/**
 * コアの `resolve_diagnostic_fix` の結果を `FindingFixDrawer` 用のアクション一覧と W406 確定的クイックフィックスへ変換する。
 */
export function optionsForDiagnosticPlan(
  diag: IrDiagnostic,
  plan: DiagnosticFixPlan,
): {
  readonly options: readonly FindingFixOption[];
  readonly w406Action: Extract<
    DiagnosticFixAction,
    { readonly kind: "quickfix_w406" }
  > | null;
  readonly blockedReason: string | null;
} {
  const options: FindingFixOption[] = [];
  let w406Action: Extract<
    DiagnosticFixAction,
    { readonly kind: "quickfix_w406" }
  > | null = null;
  const source = `check:${diag.code}`;

  plan.actions.forEach((act, idx) => {
    const primary = options.length === 0;
    switch (act.kind) {
      case "quickfix_w406":
        w406Action = act;
        break;
      case "scene_diff":
        options.push(
          emptyOption(
            {
              id: `scene-${idx}`,
              kind: "scene_diff",
              label: act.label,
              primary,
              source,
              message: diag.message,
            },
            {
              code: diag.code,
              scene: act.scene,
              line: act.line,
              excerpt: act.excerpt,
              strictLineScope: act.strict_line_scope,
            },
          ),
        );
        break;
      case "entry_overhaul":
        options.push(
          emptyOption(
            {
              id: `entry-${idx}`,
              kind: "entry",
              label: act.label,
              primary,
              source,
              message: diag.message,
            },
            {
              code: diag.code,
              targetEntryPath: act.entry_path,
              fieldKey: act.field_key,
              refFieldKey: act.ref_field_key,
              direction: act.direction,
            },
          ),
        );
        break;
      case "create_missing_entry":
        options.push(
          emptyOption(
            {
              id: `create-${idx}`,
              kind: "create_entry",
              label: act.label,
              primary,
              source,
              message: diag.message,
            },
            {
              code: diag.code,
              entryType: act.entry_type,
              entryId: act.entry_id,
              suggestedName: act.suggested_name,
            },
          ),
        );
        break;
      case "append_concept_ending":
        options.push(
          emptyOption(
            {
              id: `ending-${idx}`,
              kind: "append_ending",
              label: act.label,
              primary,
              source,
              message: diag.message,
            },
            {
              code: diag.code,
              endingId: act.ending_id,
              scene: act.source_scene,
            },
          ),
        );
        break;
      case "branch_fix":
        options.push(
          emptyOption(
            {
              id: `branch-${idx}`,
              kind: "branch",
              label: act.label,
              primary,
              source,
              message: diag.message,
            },
            {
              code: diag.code,
              scene: act.from_scene,
              targetSceneId: act.target_scene,
              candidateFromScenes: act.candidate_from_scenes,
            },
          ),
        );
        break;
    }
  });

  return {
    options,
    w406Action,
    blockedReason: plan.blocked_reason,
  };
}

/** `finding_fix_scene` 用の構造化リクエスト JSON と `FindingFixHint` を組み立てる。 */
export function buildFindingFixRequest(
  option: FindingFixOption,
  extra?: {
    readonly selectedEntryPath?: string | null;
    readonly selectedFromScene?: string | null;
  },
): {
  readonly route: string | null;
  readonly scene: string | null;
  readonly fixHint: FindingFixHint | null;
} {
  const baseHint: FindingFixHint = {
    source: option.source,
    code: option.code,
    message: option.message,
    hint: option.direction,
  };

  switch (option.kind) {
    case "scene_diff": {
      const req: FindingFixSceneRequest = {
        kind: "finding_fix_scene",
        source: option.source,
        scene: option.scene ?? "",
        line: option.line,
        excerpt: option.excerpt,
        code: option.code,
        message: option.message,
        hint: option.direction,
        strict_line_scope: option.strictLineScope,
      };
      return {
        route: JSON.stringify(req),
        scene: option.scene,
        fixHint:
          option.source === "plot_review" || option.source === "thin_branches"
            ? baseHint
            : null,
      };
    }
    case "plot":
      return {
        route: JSON.stringify({
          route: option.route,
          direction: `指摘「${option.message}」を解消するようあらすじを改訂する`,
        }),
        scene: null,
        fixHint: baseHint,
      };
    case "branch": {
      const fromScene = extra?.selectedFromScene ?? option.scene;
      return {
        route: null,
        scene: fromScene,
        fixHint: {
          ...baseHint,
          target_scene_id: option.targetSceneId,
        },
      };
    }
    case "concept":
      return {
        route: null,
        scene: null,
        fixHint: baseHint,
      };
    case "append_ending":
      return {
        route: null,
        scene: null,
        fixHint: {
          ...baseHint,
          target_ending_id: option.endingId,
        },
      };
    case "entry": {
      const entryPath =
        extra?.selectedEntryPath ?? option.targetEntryPath ?? "";
      const keys = option.fieldKey !== null ? [option.fieldKey] : [];
      const direction =
        option.direction?.trim() ||
        `指摘「${option.message}」を解消するよう設定DBを整える`;
      return {
        route: JSON.stringify({
          kind: "overhaul",
          entry: entryPath,
          direction,
          keys,
          keep_keys: [],
        }),
        scene: null,
        fixHint: {
          ...baseHint,
          ref_field_key: option.refFieldKey,
        },
      };
    }
    case "create_entry":
      return {
        route: null,
        scene: null,
        fixHint: {
          ...baseHint,
          target_entry_type: option.entryType,
          target_entry_id: option.entryId,
          target_entry_name: option.suggestedName,
        },
      };
  }
}

/**
 * W504 等で分岐案を採用する前の適合検証：期待する接続元・接続先・スタブ無し制約を満たさない案を除外する（T6-06、D103）。
 */
export function validateBranchProposalForFix(
  proposal: BranchProposal,
  option: FindingFixOption,
  effectiveFromScene: string | null,
): string | null {
  if (effectiveFromScene !== null && proposal.from !== effectiveFromScene) {
    return `分岐元（${proposal.from}）が選んだ接続元シーン（${effectiveFromScene}）と一致しないため採用しませんでした`;
  }
  if (option.targetSceneId !== null) {
    if (proposal.target !== option.targetSceneId) {
      return `行き先（${proposal.target}）が対象シーン（${option.targetSceneId}）と一致しないため採用しませんでした`;
    }
    if (proposal.stubs.length > 0) {
      return "到達不能シーンの接続案に余計な新規スタブが含まれているため採用しませんでした";
    }
  }
  return null;
}

/**
 * 修正ドロワーでの設定DB項目候補を型適合チェック＋採用モード解決する（1 箇所で計算して表示と送信を完全一致させる）。
 * 指摘・診断修正では壊れた参照を残さないよう `"replace"` を優先する。
 */
export function resolveEntryOverhaulCandidate(
  candidate: FieldCandidate,
  fieldMap: ReadonlyMap<string, FieldDef>,
  entryValues: Readonly<Record<string, JsonValue>>,
): {
  readonly items: readonly FieldAdoptItem[];
  readonly skippedKeys: readonly string[];
} {
  const items: FieldAdoptItem[] = [];
  const skippedKeys: string[] = [];
  for (const f of candidate.fields) {
    if (!isFieldCompatibleWithType(f.key, f.value, fieldMap)) {
      skippedKeys.push(f.key);
      continue;
    }
    const def = fieldMap.get(f.key);
    const currentVal =
      f.key === BODY_KEY ? entryValues[BODY_KEY] : entryValues[f.key];
    const modes = adoptModesForField(f.key, def, currentVal, f.value);
    const mode: FieldAdoptMode = modes.includes("replace")
      ? "replace"
      : (modes[0] ?? "replace");
    items.push({ key: f.key, value: f.value, mode });
  }
  return { items, skippedKeys };
}

/**
 * `draft_concept` の確認プレビューから、W702 対象 `endingId` の 1 件分（`{ id, name, intent }`）だけを安全抽出する。
 * 既存の `endings` 配列要素を破壊しないよう、専用 `append_concept_ending` へ渡すための抽出ヘルパー。
 * 明示的に異なる `id` を持つ要素への誤フォールバックは行わない。
 */
export function extractProposedEnding(
  fields: readonly FieldsWritten[],
  endingId: string,
): {
  readonly id: string;
  readonly name: string;
  readonly intent: string;
  readonly seen: string;
} | null {
  for (const fw of fields) {
    const prop = fw.proposals.find((p) => p.key === "endings");
    if (prop === undefined) continue;
    const val = prop.proposed;
    if (!Array.isArray(val)) continue;
    const matched = val.find(
      (item): item is Record<string, unknown> =>
        typeof item === "object" &&
        item !== null &&
        !Array.isArray(item) &&
        String((item as Record<string, unknown>).id ?? "").trim() === endingId,
    );
    const singleFallback =
      matched === undefined &&
      val.length === 1 &&
      typeof val[0] === "object" &&
      val[0] !== null &&
      !Array.isArray(val[0]) &&
      String((val[0] as Record<string, unknown>).id ?? "").trim() === ""
        ? (val[0] as Record<string, unknown>)
        : undefined;
    const candidate = matched ?? singleFallback;
    if (candidate !== undefined) {
      const name = String(candidate.name ?? "").trim() || endingId;
      const intent = String(candidate.intent ?? "").trim();
      return { id: endingId, name, intent, seen: fw.text };
    }
  }
  return null;
}
