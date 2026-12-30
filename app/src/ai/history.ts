// 永続 AI 実行履歴（`.cache/ai-history.json`）の整形・フィルタ・キャッシュ効率計算・再採用可否判定（T6-08、D104）。

import type {
  AiHistoryPayload,
  AiHistoryRecordKind,
  AiHistoryStats,
  AiHistorySummary,
  SceneSummary,
} from "../core/types.ts";

/** 履歴種別の日本語ラベル。 */
export const HISTORY_KIND_LABEL: Readonly<Record<AiHistoryRecordKind, string>> =
  {
    normal: "通常実行",
    refine: "リファイン",
    finding_fix: "指摘修正",
    compare: "並列比較",
    batch: "一括点検",
    auto: "自律",
  };

/** キャッシュヒット率（%）をゼロ除算安全に算出する。入力 0 のときは null。 */
export function cacheHitPercent(
  inputTokens: number,
  cachedInputTokens: number,
): number | null {
  if (inputTokens <= 0 || cachedInputTokens <= 0) return null;
  return Math.min(100, Math.round((cachedInputTokens / inputTokens) * 100));
}

/** 履歴全体の統計サマリ文字列。 */
export function formatHistoryStats(stats: AiHistoryStats): string {
  const hit = cacheHitPercent(stats.input_tokens, stats.cached_input_tokens);
  const cachePart =
    stats.cached_input_tokens > 0
      ? `（キャッシュ ${stats.cached_input_tokens.toLocaleString("ja-JP")}${hit !== null ? ` / ${hit}%` : ""}）`
      : "";
  return `全 ${stats.total_runs.toLocaleString("ja-JP")} 回 · 入力 ${stats.input_tokens.toLocaleString("ja-JP")}${cachePart} · 出力 ${stats.output_tokens.toLocaleString("ja-JP")} トークン`;
}

/** ISO-8601 UTC 時刻をローカル時刻の短い文字列（`MM/DD HH:MM`）へ整形する。 */
export function formatHistoryTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");
  return `${m}/${d} ${hh}:${mm}`;
}

/** 所要時間（ミリ秒）を読みやすい文字列へ整形する。 */
export function formatElapsedMs(ms: number): string {
  if (ms <= 0) return "—";
  if (ms < 1000) return `${ms}ms`;
  return `${(ms / 1000).toFixed(1)}秒`;
}

export interface HistoryFilter {
  readonly kind: AiHistoryRecordKind | "all";
  readonly task: string;
  readonly query: string;
}

/** 履歴一覧のフィルタリング。 */
export function filterHistoryEntries(
  entries: readonly AiHistorySummary[],
  filter: HistoryFilter,
): AiHistorySummary[] {
  const q = filter.query.trim().toLowerCase();
  return entries.filter((e) => {
    if (filter.kind !== "all" && e.kind !== filter.kind) return false;
    if (filter.task !== "all" && e.task_id !== filter.task) return false;
    if (q !== "") {
      const hay =
        `${e.task_name} ${e.task_id} ${e.model} ${e.connection} ${e.target_label ?? ""} ${e.status}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });
}

/** 履歴ペイロードが直接再採用できるかを安全側で判定する（T6-08、D104）。 */
export function describeHistoryReadoptPolicy(
  payload: AiHistoryPayload | null | undefined,
  scenes: readonly SceneSummary[],
  targetScene: string | null,
): {
  readonly canDirectAdopt: boolean;
  readonly copyOnlyReason: string | null;
} {
  if (payload == null) {
    return { canDirectAdopt: false, copyOnlyReason: null };
  }
  switch (payload.kind) {
    case "diff":
      if (
        payload.scope?.kind === "selection" ||
        payload.proposals.some((p) => p.line === "selection")
      ) {
        return {
          canDirectAdopt: false,
          copyOnlyReason:
            "選択範囲の言い換え提案は履歴から直接上書きできません（コピーして本文へ反映してください）",
        };
      }
      return { canDirectAdopt: true, copyOnlyReason: null };
    case "draft": {
      if (targetScene === null) {
        return {
          canDirectAdopt: false,
          copyOnlyReason: "対象シーンが特定できないためコピーのみ利用できます",
        };
      }
      const sc = scenes.find((s) => s.id === targetScene);
      if (sc === undefined) {
        return {
          canDirectAdopt: false,
          copyOnlyReason: `対象シーン（${targetScene}）が見つからないためコピーのみ利用できます`,
        };
      }
      if (!sc.is_stub) {
        return {
          canDirectAdopt: false,
          copyOnlyReason: `シーン ${targetScene} には既に本文があるため上書きできません（コピーして参照してください）`,
        };
      }
      return { canDirectAdopt: true, copyOnlyReason: null };
    }
    case "translations":
      return payload.items.length > 0
        ? { canDirectAdopt: true, copyOnlyReason: null }
        : {
            canDirectAdopt: false,
            copyOnlyReason: "採用できる翻訳案がありません",
          };
    case "acting_notes":
      return payload.items.length > 0
        ? { canDirectAdopt: true, copyOnlyReason: null }
        : {
            canDirectAdopt: false,
            copyOnlyReason: "採用できる演技メモ案がありません",
          };
    case "findings":
    case "summary":
    case "plot":
    case "plot_candidates":
    case "branches":
    case "field_candidates":
    case "idea_candidates":
    case "skeleton":
    case "concept":
    case "entries":
      return { canDirectAdopt: true, copyOnlyReason: null };
    case "continuation_candidates":
    case "dialogue":
    case "entry_questions":
    case "impact_findings":
    case "ideas":
      return { canDirectAdopt: false, copyOnlyReason: null };
    default: {
      const _exhaustive: never = payload;
      void _exhaustive;
      return { canDirectAdopt: false, copyOnlyReason: null };
    }
  }
}
