// 結果カードからの軽量 1 往復リファイン用フォーマッタ・確認キー・予算計算（Phase 6 Wave 1、T6-05、D103）。
// React や DOM に依存させず、全 8 種結果カードの previous 整形とクラウド確認キー分離を単体テストで検証する。

import type {
  ActingNoteProposalItem,
  AiProposal,
  ContinuationCandidate,
  FieldCandidate,
  FindingFixHint,
  IdeaCandidate,
  PlotCandidate,
  TranslationProposalItem,
} from "../core/types.ts";
import { stripAnyTrailingLineId } from "../editor/editorAi.ts";
import { proposalValueText } from "./fields.ts";

/** 複数案を持つ結果カードで「全体」または「1 案」を選べるリファイン対象。 */
export interface RefineTargetOption {
  readonly id: string;
  readonly label: string;
  readonly targetLabel: string | null;
  readonly previous: string;
}

const MIN_PREVIOUS_CHARS = 400;
const MAX_PREVIOUS_CHARS = 6_000;
const MAX_TARGET_LABEL_CHARS = 120;

/**
 * LLM 生成の候補タイトル・見出しから `target_label` を安全化する（改行・制御文字を単一空白へ畳み、120 文字上限に収める）。
 */
export function sanitizeRefineTargetLabel(
  raw: string | null | undefined,
): string | null {
  if (raw == null) return null;
  let collapsed = "";
  let prevSpace = false;
  for (const ch of raw) {
    const cp = ch.codePointAt(0) ?? 0;
    const isCtrl =
      cp <= 0x1f ||
      (cp >= 0x7f && cp <= 0x9f) ||
      ch === "\u2028" ||
      ch === "\u2029";
    if (isCtrl || ch === " " || ch === "\t") {
      if (!prevSpace && collapsed.length > 0) {
        collapsed += " ";
        prevSpace = true;
      }
    } else {
      collapsed += ch;
      prevSpace = false;
    }
  }
  const trimmed = collapsed.trim();
  if (trimmed === "") return null;
  const chars = [...trimmed];
  if (chars.length <= MAX_TARGET_LABEL_CHARS) return trimmed;
  return chars.slice(0, MAX_TARGET_LABEL_CHARS).join("");
}

/**
 * 章全文から対象シーン単体（見出し行〜次の `## ` シーン見出し直前）だけを切り出す（T6-05、D103）。
 * 12,000 文字超の長い章でも `stub_base_scene_text` に他シーンの本文や行IDが混入しないようにする。
 */
export function extractSceneSlice(
  chapterText: string,
  sceneId: string,
): string | null {
  const id = sceneId.trim();
  if (id === "") return null;
  const lines = chapterText.split("\n");
  let startIdx = -1;
  let endIdx = lines.length;
  for (let i = 0; i < lines.length; i += 1) {
    const raw = (lines[i] ?? "").replace(/\r$/, "");
    const trimmed = raw.trim();
    if (!trimmed.startsWith("## ") && !trimmed.startsWith("##\t")) continue;
    if (startIdx >= 0) {
      endIdx = i;
      break;
    }
    const m = /(?:^|[\t ])#([A-Za-z0-9_]+)[\t ]*$/.exec(trimmed);
    if (m?.[1] === id) {
      startIdx = i;
    }
  }
  if (startIdx < 0) return null;
  return lines.slice(startIdx, endIdx).join("\n");
}

/**
 * 接続先の `context_tokens`（および任意の上書き `output_tokens`）から `previous` の推奨文字数上限を見積もる
 * （コアの `TokenBudget::output()` + `max_previous_chars_for_budget` と同期）。
 */
export function estimateMaxRefinePreviousChars(
  contextTokens: number | null | undefined,
  outputTokens?: number | null,
): number {
  if (contextTokens == null || contextTokens <= 0) return MAX_PREVIOUS_CHARS;
  const resolvedOutput =
    outputTokens != null && outputTokens > 0
      ? Math.min(outputTokens, contextTokens)
      : Math.min(Math.floor(contextTokens / 4), 4096);
  const inputLimit = Math.max(0, contextTokens - resolvedOutput);
  return Math.max(
    MIN_PREVIOUS_CHARS,
    Math.min(MAX_PREVIOUS_CHARS, Math.floor(inputLimit / 3)),
  );
}

/**
 * クラウド確認用の合成キー：元リクエスト・前回案・追加指示・選択案ラベル・スタブ基準本文・補足ヒント・接続先の
 * 1 文字変化でも古い確認を即無効化する。
 */
export function refineConfirmKey(params: {
  readonly baseRequestKey: string;
  readonly instruction: string;
  readonly targetLabel: string | null;
  readonly destination: string | null;
  readonly previous?: string;
  readonly stubBaseSceneText?: string | null;
  readonly fixHint?: FindingFixHint | null;
}): string {
  return JSON.stringify([
    params.baseRequestKey,
    params.instruction.trim(),
    params.targetLabel ?? "",
    params.destination ?? "",
    params.previous ?? "",
    params.stubBaseSceneText ?? "",
    params.fixHint ?? null,
  ]);
}

/** 1. 設定DB項目候補（`field_candidates`）：全体または 1 案。 */
export function fieldCandidatesRefineOptions(
  candidates: readonly FieldCandidate[],
): RefineTargetOption[] {
  if (candidates.length === 0) return [];
  const renderOne = (c: FieldCandidate, idx: number): string => {
    const head =
      c.label.trim() !== "" ? `案${idx + 1}：${c.label}` : `案${idx + 1}`;
    const fields = c.fields
      .map((f) => `- ${f.key}: ${proposalValueText(f.value)}`)
      .join("\n");
    const reason =
      c.reason !== null && c.reason.trim() !== "" ? `\n理由：${c.reason}` : "";
    return `${head}\n${fields}${reason}`;
  };
  const all = candidates.map(renderOne).join("\n\n");
  const options: RefineTargetOption[] = [
    {
      id: "all",
      label: "すべての案をベースに",
      targetLabel: null,
      previous: all,
    },
  ];
  if (candidates.length > 1) {
    candidates.forEach((c, i) => {
      const safeTitle = sanitizeRefineTargetLabel(c.label);
      const label =
        safeTitle !== null ? `案${i + 1}（${safeTitle}）` : `案${i + 1}`;
      const targetLabel = sanitizeRefineTargetLabel(label);
      options.push({
        id: `item-${i}`,
        label: `${targetLabel ?? `案${i + 1}`}だけをベースに`,
        targetLabel,
        previous: renderOne(c, i),
      });
    });
  }
  return options;
}

/** 2. カーソル位置の続き候補（`continuation_candidates`）：全体または 1 案。 */
export function continuationRefineOptions(
  candidates: readonly ContinuationCandidate[],
): RefineTargetOption[] {
  if (candidates.length === 0) return [];
  const renderOne = (c: ContinuationCandidate, idx: number): string => {
    const head =
      c.label.trim() !== "" ? `案${idx + 1}：${c.label}` : `案${idx + 1}`;
    const reason =
      c.reason !== null && c.reason.trim() !== "" ? `（${c.reason}）` : "";
    return `${head}${reason}\n${c.text.trim()}`;
  };
  const all = candidates.map(renderOne).join("\n\n");
  const options: RefineTargetOption[] = [
    {
      id: "all",
      label: "すべての案をベースに",
      targetLabel: null,
      previous: all,
    },
  ];
  if (candidates.length > 1) {
    candidates.forEach((c, i) => {
      const safeTitle = sanitizeRefineTargetLabel(c.label);
      const label =
        safeTitle !== null ? `案${i + 1}（${safeTitle}）` : `案${i + 1}`;
      const targetLabel = sanitizeRefineTargetLabel(label);
      options.push({
        id: `item-${i}`,
        label: `${targetLabel ?? `案${i + 1}`}だけをベースに`,
        targetLabel,
        previous: renderOne(c, i),
      });
    });
  }
  return options;
}

/** 3. 試し掛け合い（`dialogue`）。 */
export function dialogueRefineOptions(
  dialogue: string | null | undefined,
): RefineTargetOption[] {
  if (dialogue == null || dialogue.trim() === "") return [];
  return [
    {
      id: "all",
      label: "掛け合い全体をベースに",
      targetLabel: null,
      previous: dialogue.trim(),
    },
  ];
}

/** 4. 言い換え・本文差分（`diff`）。 */
export function proposalsRefineOptions(
  proposals: readonly AiProposal[],
): RefineTargetOption[] {
  if (proposals.length === 0) return [];
  const formatted = proposals
    .map((p) => {
      const head = p.line === "selection" ? "選択範囲" : `^${p.line}`;
      const before = p.before !== null ? `変更前：${p.before}\n` : "";
      const reason =
        p.reason !== null && p.reason.trim() !== ""
          ? `\n理由：${p.reason}`
          : "";
      return `[${head}]\n${before}変更案：${p.after}${reason}`;
    })
    .join("\n\n");
  return [
    {
      id: "all",
      label: "この修正案をベースに",
      targetLabel: null,
      previous: formatted,
    },
  ];
}

/** 5. あらすじ（`plot`：フロントマターを含まない純粋な本文 `plotBody` のみ）。 */
export function plotRefineOptions(
  plotBody: string | null | undefined,
): RefineTargetOption[] {
  if (plotBody == null || plotBody.trim() === "") return [];
  return [
    {
      id: "all",
      label: "このあらすじをベースに",
      targetLabel: null,
      previous: plotBody.trim(),
    },
  ];
}

/** 6. カード案（`plot_candidates`）：全体または 1 案。 */
export function plotCandidatesRefineOptions(
  candidates: readonly PlotCandidate[],
): RefineTargetOption[] {
  if (candidates.length === 0) return [];
  const renderOne = (c: PlotCandidate, idx: number): string =>
    `案${idx + 1}：${c.title}\n要約：${c.summary}${c.reason.trim() !== "" ? `\n理由：${c.reason}` : ""}`;
  const all = candidates.map(renderOne).join("\n\n");
  const options: RefineTargetOption[] = [
    {
      id: "all",
      label: "すべてのカード案をベースに",
      targetLabel: null,
      previous: all,
    },
  ];
  if (candidates.length > 1) {
    candidates.forEach((c, i) => {
      const safeTitle = sanitizeRefineTargetLabel(c.title);
      const label =
        safeTitle !== null ? `案${i + 1}（${safeTitle}）` : `案${i + 1}`;
      const targetLabel = sanitizeRefineTargetLabel(label);
      options.push({
        id: `item-${i}`,
        label: `${targetLabel ?? `案${i + 1}`}だけをベースに`,
        targetLabel,
        previous: renderOne(c, i),
      });
    });
  }
  return options;
}

/** 7. アイデア候補（`idea_candidates`）：全体または 1 案。 */
export function ideaCandidatesRefineOptions(
  candidates: readonly IdeaCandidate[],
): RefineTargetOption[] {
  if (candidates.length === 0) return [];
  const renderOne = (c: IdeaCandidate, idx: number): string => {
    const title =
      c.title.trim() !== "" ? `案${idx + 1}：${c.title}\n` : `案${idx + 1}：\n`;
    const tags = c.tags.length > 0 ? `\nタグ：${c.tags.join("・")}` : "";
    return `${title}${c.body.trim()}${tags}`;
  };
  const all = candidates.map(renderOne).join("\n\n");
  const options: RefineTargetOption[] = [
    {
      id: "all",
      label: "すべてのアイデア案をベースに",
      targetLabel: null,
      previous: all,
    },
  ];
  if (candidates.length > 1) {
    candidates.forEach((c, i) => {
      const safeTitle = sanitizeRefineTargetLabel(c.title);
      const label =
        safeTitle !== null ? `案${i + 1}（${safeTitle}）` : `案${i + 1}`;
      const targetLabel = sanitizeRefineTargetLabel(label);
      options.push({
        id: `item-${i}`,
        label: `${targetLabel ?? `案${i + 1}`}だけをベースに`,
        targetLabel,
        previous: renderOne(c, i),
      });
    });
  }
  return options;
}

/** 8. スタブ下書き（`draft`：行IDを必ず除いた純粋本文のみ）。 */
export function draftLinesRefineOptions(
  lines: readonly string[] | undefined,
): RefineTargetOption[] {
  if (lines === undefined || lines.length === 0) return [];
  const clean = lines
    .map((l) => stripAnyTrailingLineId(l))
    .join("\n")
    .trim();
  if (clean === "") return [];
  return [
    {
      id: "all",
      label: "この下書きをベースに",
      targetLabel: null,
      previous: clean,
    },
  ];
}

/** 9. AI 多言語翻訳（`translations`）：チャンク全体または 1 行（T6-11、D105）。 */
export function translationsRefineOptions(
  items: readonly TranslationProposalItem[],
): RefineTargetOption[] {
  if (items.length === 0) return [];
  const renderOne = (item: TranslationProposalItem): string => {
    const sp = item.speaker ? `（${item.speaker}）` : "";
    const note =
      item.note != null && item.note.trim() !== ""
        ? `\nメモ：${item.note}`
        : "";
    return `[^${item.line}${sp}]\n原文：${item.source_text}\n訳文：${item.text}${note}`;
  };
  const all = items.map(renderOne).join("\n\n");
  const options: RefineTargetOption[] = [
    {
      id: "all",
      label: `この翻訳案すべて（${items.length}行）をベースに`,
      targetLabel: null,
      previous: all,
    },
  ];
  if (items.length > 1) {
    for (const item of items) {
      const sp = item.speaker ? `${item.speaker} ` : "";
      const targetLabel = sanitizeRefineTargetLabel(`^${item.line}`);
      options.push({
        id: `line-${item.line}`,
        label: `^${item.line}（${sp}${item.source_text.slice(0, 18)}）だけをベースに`,
        targetLabel,
        previous: renderOne(item),
      });
    }
  }
  return options;
}

/** 10. AI 収録演技メモ（`acting_notes`）：チャンク全体または 1 行（T6-12、D105）。 */
export function actingNotesRefineOptions(
  items: readonly ActingNoteProposalItem[],
): RefineTargetOption[] {
  if (items.length === 0) return [];
  const renderOne = (item: ActingNoteProposalItem): string => {
    const sp = item.speaker ? `（${item.speaker}）` : "";
    return `[^${item.line}${sp}]\n台詞：${item.source_text}\n演技メモ：${item.formatted}`;
  };
  const all = items.map(renderOne).join("\n\n");
  const options: RefineTargetOption[] = [
    {
      id: "all",
      label: `この演技メモ案すべて（${items.length}件）をベースに`,
      targetLabel: null,
      previous: all,
    },
  ];
  if (items.length > 1) {
    for (const item of items) {
      const sp = item.speaker ? `${item.speaker} ` : "";
      const targetLabel = sanitizeRefineTargetLabel(`^${item.line}`);
      options.push({
        id: `line-${item.line}`,
        label: `^${item.line}（${sp}${item.source_text.slice(0, 18)}）だけをベースに`,
        targetLabel,
        previous: renderOne(item),
      });
    }
  }
  return options;
}
