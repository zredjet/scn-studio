// Phase 6 Wave 3：AI 多言語翻訳（T6-11）・収録演技メモ（T6-12）の純粋ロジック（D105）。
// React・DOM・Tauri に依存させず、リクエスト構築・保護判定・一括採用フィルタ・バッチ集計を単体テストで検証する。

import type {
  ActingNoteProposalItem,
  ActingNotesRequest,
  ActingNotesScope,
  AiBatchActiveRun,
  CommentAdoptItem,
  CommentAdoptMode,
  LiveActingNoteCheck,
  LiveTranslationCheck,
  StoredTranslateProposal,
  TranslatableLineKind,
  TranslateBatchCheckpoint,
  TranslateBatchScope,
  TranslateMode,
  TranslateProposalResolution,
  TranslateRequest,
  TranslationAdoptItem,
  TranslationLineState,
  TranslationProposalItem,
} from "../core/types.ts";

/** よく使われる翻訳先言語プリセット（自由コード入力も可）。 */
export const COMMON_LANGUAGE_PRESETS: readonly {
  readonly code: string;
  readonly label: string;
}[] = [
  { code: "en", label: "English" },
  { code: "zh-CN", label: "簡体字中国語" },
  { code: "zh-TW", label: "繁体字中国語" },
  { code: "ko", label: "韓国語" },
  { code: "fr", label: "フランス語" },
  { code: "es", label: "スペイン語" },
  { code: "de", label: "ドイツ語" },
];

const WINDOWS_RESERVED = new Set([
  "con",
  "prn",
  "aux",
  "nul",
  "com1",
  "com2",
  "com3",
  "com4",
  "com5",
  "com6",
  "com7",
  "com8",
  "com9",
  "lpt1",
  "lpt2",
  "lpt3",
  "lpt4",
  "lpt5",
  "lpt6",
  "lpt7",
  "lpt8",
  "lpt9",
]);

/** 言語コードが安全なファイル名ステムか検証する（コア `i18n::is_valid_lang` と同一規則）。 */
export function isValidLangCode(raw: string): boolean {
  const code = raw.trim();
  if (code.length === 0 || code.length > 32) return false;
  if (!/^[A-Za-z0-9][A-Za-z0-9_-]*$/.test(code)) return false;
  return !WINDOWS_RESERVED.has(code.toLowerCase());
}

/** 言語コードに対する既定の表示ラベル（無ければ null）。 */
export function defaultLangLabel(lang: string): string | null {
  const found = COMMON_LANGUAGE_PRESETS.find(
    (p) => p.code.toLowerCase() === lang.trim().toLowerCase(),
  );
  return found?.label ?? null;
}

export const TRANSLATE_MODE_LABEL: Readonly<Record<TranslateMode, string>> = {
  untranslated_and_stale: "未訳＋原文変更済みのみ（推奨）",
  include_unmeasured: "未訳＋原文変更済み＋未計測の既存訳",
  all_lines: "シーン内の全行（既存訳も再提案）",
};

export const ACTING_NOTES_SCOPE_LABEL: Readonly<
  Record<ActingNotesScope, string>
> = {
  dialogue_only: "台詞行のみ（推奨・収録台本と一致）",
  dialogue_and_narration: "台詞行＋地の文（台本出力は台詞行のみ）",
};

export const LINE_KIND_LABEL: Readonly<Record<TranslatableLineKind, string>> = {
  say: "台詞",
  narrate: "地の文",
  choice_prompt: "選択プロンプト",
  choice_option: "選択肢",
};

export const TRANSLATION_STATE_LABEL: Readonly<
  Record<TranslationLineState, string>
> = {
  untranslated: "未訳",
  stale: "原文変更あり",
  fresh: "翻訳済み（最新）",
  unmeasured: "未計測（既存訳）",
  ambiguous: "重複行ID",
};

export const COMMENT_ADOPT_MODE_LABEL: Readonly<
  Record<CommentAdoptMode, string>
> = {
  skip_if_exists: "既存メモを保護（スキップ）",
  append: "既存メモの末尾に追記",
  replace: "新しいメモで上書き",
};

/** `translate_scene` 向け `route` JSON を正規構築する。 */
export function buildTranslateRequestJson(params: {
  readonly lang: string;
  readonly langLabel?: string | null;
  readonly mode?: TranslateMode;
  readonly lineIds?: readonly string[] | null;
  readonly instructions?: string | null;
}): string {
  const langLabel = params.langLabel?.trim() || undefined;
  const instructions = params.instructions?.trim() || undefined;
  const lineIds =
    params.lineIds != null && params.lineIds.length > 0
      ? [...params.lineIds]
      : undefined;
  const req: TranslateRequest = {
    kind: "translate_scene",
    lang: params.lang.trim(),
    ...(langLabel !== undefined ? { lang_label: langLabel } : {}),
    mode: params.mode ?? "untranslated_and_stale",
    ...(lineIds !== undefined ? { line_ids: lineIds } : {}),
    ...(instructions !== undefined ? { instructions } : {}),
  };
  return JSON.stringify(req);
}

/** `route` JSON から `TranslateRequest` を安全に読み出す。 */
export function parseTranslateRequestJson(
  raw: string | null | undefined,
): TranslateRequest | null {
  if (raw == null || raw.trim() === "") return null;
  try {
    const val = JSON.parse(raw) as Partial<TranslateRequest>;
    if (
      val.kind === "translate_scene" &&
      typeof val.lang === "string" &&
      val.lang.trim() !== ""
    ) {
      return {
        kind: "translate_scene",
        lang: val.lang.trim(),
        lang_label: val.lang_label ?? null,
        mode: val.mode ?? "untranslated_and_stale",
        line_ids: val.line_ids ?? null,
        instructions: val.instructions ?? null,
      };
    }
  } catch {
    return null;
  }
  return null;
}

/** `acting_notes` 向け `route` JSON を正規構築する。 */
export function buildActingNotesRequestJson(params: {
  readonly scope?: ActingNotesScope;
  readonly onlyUncommented?: boolean;
  readonly speakers?: readonly string[] | null;
  readonly direction?: string | null;
  readonly lineIds?: readonly string[] | null;
}): string {
  const direction = params.direction?.trim() || undefined;
  const speakers =
    params.speakers != null && params.speakers.length > 0
      ? [...params.speakers]
      : undefined;
  const lineIds =
    params.lineIds != null && params.lineIds.length > 0
      ? [...params.lineIds]
      : undefined;
  const req: ActingNotesRequest = {
    kind: "acting_notes",
    scope: params.scope ?? "dialogue_only",
    only_uncommented: params.onlyUncommented ?? true,
    ...(speakers !== undefined ? { speakers } : {}),
    ...(direction !== undefined ? { direction } : {}),
    ...(lineIds !== undefined ? { line_ids: lineIds } : {}),
  };
  return JSON.stringify(req);
}

/** `route` JSON から `ActingNotesRequest` を安全に読み出す。 */
export function parseActingNotesRequestJson(
  raw: string | null | undefined,
): ActingNotesRequest | null {
  if (raw == null || raw.trim() === "") return null;
  try {
    const val = JSON.parse(raw) as Partial<ActingNotesRequest>;
    if (val.kind === "acting_notes") {
      return {
        kind: "acting_notes",
        scope: val.scope ?? "dialogue_only",
        only_uncommented: val.only_uncommented ?? true,
        speakers: val.speakers ?? null,
        direction: val.direction ?? null,
        line_ids: val.line_ids ?? null,
      };
    }
  } catch {
    return null;
  }
  return null;
}

function extractInterpolations(text: string): string[] {
  const out: string[] = [];
  const re = /\{=[^}]+\}/g;
  for (const m of text.matchAll(re)) {
    out.push(m[0]);
  }
  return out;
}

function findStageInlineCommand(text: string): string | null {
  const m = /\{p\}|\{(?:w|se|speed)\s+[^}]+\}/u.exec(text);
  return m !== null ? m[0] : null;
}

/**
 * 編集後を含む訳文ドラフトをコア `i18n::validate_translation_text` と同一基準でリアルタイム検証する。
 * プレースホルダ `{=...}` の過不足・演出命令混入・ルビ／傍点記号を検知する。
 */
export function validateTranslationDraft(
  sourceText: string,
  draftText: string,
): string[] {
  const warnings: string[] = [];
  const expectedCounts = new Map<string, number>();
  for (const tok of extractInterpolations(sourceText)) {
    expectedCounts.set(tok, (expectedCounts.get(tok) ?? 0) + 1);
  }
  const foundCounts = new Map<string, number>();
  for (const tok of extractInterpolations(draftText)) {
    foundCounts.set(tok, (foundCounts.get(tok) ?? 0) + 1);
  }
  for (const [tok, expectedN] of expectedCounts) {
    const actualN = foundCounts.get(tok) ?? 0;
    if (actualN < expectedN) {
      warnings.push(`埋め込み式 ${tok} が訳文に不足しています`);
    } else if (actualN > expectedN) {
      warnings.push(`埋め込み式 ${tok} が訳文で原文より多く出現しています`);
    }
  }
  for (const tok of foundCounts.keys()) {
    if (!expectedCounts.has(tok)) {
      warnings.push(`原文にない埋め込み式 ${tok} が訳文に含まれています`);
    }
  }
  const cmd = findStageInlineCommand(draftText);
  if (cmd !== null) {
    warnings.push(
      `演出命令 ${cmd} が訳文に混入しています（通読書き出し時にそのまま表示されます）`,
    );
  }
  if (draftText.includes("《") || draftText.includes("》")) {
    warnings.push(
      "ルビ／傍点記号（《》）が訳文に含まれています（通読書き出し時にエスケープされます）",
    );
  }
  return warnings;
}

/** クラウド送信確認用に `destination` 文字列から認証情報やクエリ文字列を除いた安全な表示文字列を作る。 */
export function sanitizeDestinationLabel(
  destination: string | null | undefined,
): string {
  if (destination == null) return "";
  const trimmed = destination.trim();
  if (trimmed === "") return "";
  return trimmed.replace(/https?:\/\/[^\s)）」]+/g, (raw) => {
    try {
      const u = new URL(raw);
      u.username = "";
      u.password = "";
      u.search = "";
      u.hash = "";
      return u.toString().replace(/\/$/, "");
    } catch {
      return raw.replace(/\/\/[^/@\s]+@/, "//").split(/[?#]/)[0] ?? raw;
    }
  });
}

/** リファイン対象ラベル（`^L001` 等）が単一行を指している場合に行 ID を返す。 */
export function extractRefineTargetLineId(
  targetLabel: string | null | undefined,
): string | null {
  if (targetLabel == null) return null;
  const m = /^\^([A-Za-z0-9_-]+)$/.exec(targetLabel.trim());
  return m?.[1] ?? null;
}

/** 単一行リファイン後の翻訳案を元のチャンク配列へ安全マージする（応答空時は元配列を維持）。 */
export function mergeRefinedTranslations(
  prev: readonly TranslationProposalItem[],
  next: readonly TranslationProposalItem[],
): TranslationProposalItem[] {
  if (next.length === 0) return [...prev];
  const byLine = new Map(next.map((item) => [item.line, item]));
  const seen = new Set<string>();
  const merged: TranslationProposalItem[] = [];
  for (const item of prev) {
    const replacement = byLine.get(item.line);
    if (replacement !== undefined) {
      merged.push(replacement);
      seen.add(item.line);
    } else {
      merged.push(item);
    }
  }
  for (const item of next) {
    if (!seen.has(item.line)) merged.push(item);
  }
  return merged;
}

/** 単一行リファイン後の演技メモ案を元のチャンク配列へ安全マージする（応答空時は元配列を維持）。 */
export function mergeRefinedActingNotes(
  prev: readonly ActingNoteProposalItem[],
  next: readonly ActingNoteProposalItem[],
): ActingNoteProposalItem[] {
  if (next.length === 0) return [...prev];
  const byLine = new Map(next.map((item) => [item.line, item]));
  const seen = new Set<string>();
  const merged: ActingNoteProposalItem[] = [];
  for (const item of prev) {
    const replacement = byLine.get(item.line);
    if (replacement !== undefined) {
      merged.push(replacement);
      seen.add(item.line);
    } else {
      merged.push(item);
    }
  }
  for (const item of next) {
    if (!seen.has(item.line)) merged.push(item);
  }
  return merged;
}

/**
 * 翻訳提案が「保護対象を一切上書きしない安全な自動選択／一括採用」の対象か判定する（T6-11、D105）。
 * - 未訳（`untranslated`）または AI 生成旧訳（`stale` かつ `origin === "ai"`）のみ許可。
 * - 人間訳・`ai-edited`・未計測・最新訳（`protected_existing`）・採用済／却下済・ライブ不適合・検証警告あり（編集後含む）は除外。
 */
export function isSafeAutoAdoptTranslation(
  item: TranslationProposalItem,
  liveCheck?: LiveTranslationCheck | null,
  options?: {
    readonly resolution?: TranslateProposalResolution;
    readonly draftText?: string;
  },
): boolean {
  if (options?.resolution === "adopted" || options?.resolution === "rejected") {
    return false;
  }
  const effectiveText = (options?.draftText ?? item.text).trim();
  if (effectiveText === "") return false;
  if (
    options?.draftText !== undefined &&
    options.draftText.trim() !== item.text.trim()
  ) {
    if (validateTranslationDraft(item.source_text, effectiveText).length > 0) {
      return false;
    }
  } else if (
    item.warnings.length > 0 ||
    validateTranslationDraft(item.source_text, effectiveText).length > 0
  ) {
    return false;
  }
  if (liveCheck != null) {
    if (!liveCheck.adoptable || liveCheck.protected_existing) return false;
    return (
      liveCheck.live_state === "untranslated" ||
      (liveCheck.live_state === "stale" && liveCheck.live_origin === "ai")
    );
  }
  if (item.protected_existing) return false;
  return (
    item.baseline_state === "untranslated" ||
    (item.baseline_state === "stale" && item.baseline_origin === "ai")
  );
}

/** 翻訳提案の初期選択行 ID 集合（保護行・警告行・採用済／却下済・ライブ不適合行は既定未選択）。 */
export function defaultSelectedTranslationLines(
  items: readonly TranslationProposalItem[],
  liveChecks?: Readonly<Record<string, LiveTranslationCheck>>,
  resolutions?: Readonly<Record<string, TranslateProposalResolution>>,
  editedTexts?: ReadonlyMap<string, string>,
): Set<string> {
  const out = new Set<string>();
  for (const item of items) {
    const check = liveChecks?.[item.line] ?? null;
    if (
      isSafeAutoAdoptTranslation(item, check, {
        resolution: resolutions?.[item.line],
        draftText: editedTexts?.get(item.line),
      })
    ) {
      out.add(item.line);
    }
  }
  return out;
}

/** 翻訳採用リクエストを不変ベースライン（`source_hash`・`baseline_text`・`baseline_origin`）のまま構築する。 */
export function buildTranslationAdoptItems(params: {
  readonly items: readonly TranslationProposalItem[];
  readonly selectedLines: ReadonlySet<string>;
  readonly editedTexts?: ReadonlyMap<string, string>;
  readonly allowReplaceLines?: ReadonlySet<string>;
  readonly safeOnly?: boolean;
  readonly liveChecks?: Readonly<Record<string, LiveTranslationCheck>>;
  readonly resolutions?: Readonly<Record<string, TranslateProposalResolution>>;
}): TranslationAdoptItem[] {
  const out: TranslationAdoptItem[] = [];
  for (const item of params.items) {
    const res = params.resolutions?.[item.line];
    if (res === "adopted") continue;
    const live = params.liveChecks?.[item.line] ?? null;
    const rawDraft = params.editedTexts?.get(item.line);
    if (params.safeOnly === true) {
      if (
        !isSafeAutoAdoptTranslation(item, live, {
          resolution: res,
          draftText: rawDraft,
        })
      ) {
        continue;
      }
    } else {
      if (!params.selectedLines.has(item.line)) continue;
      if (live !== null && !live.adoptable) continue;
    }
    const text = (rawDraft ?? item.text).trim();
    if (text === "") continue;
    const isProtected = live?.protected_existing ?? item.protected_existing;
    const allowReplace =
      params.safeOnly === true
        ? false
        : isProtected
          ? (params.allowReplaceLines?.has(item.line) ?? false)
          : false;
    if (isProtected && !allowReplace) continue;
    out.push({
      line_id: item.line,
      text,
      expected_source_hash: item.source_hash,
      expected_current_text: item.baseline_text ?? null,
      expected_origin: item.baseline_origin ?? null,
      allow_replace_protected: allowReplace,
      edited_by_user: text !== item.text.trim(),
    });
  }
  return out;
}

/** 演技メモ提案の初期選択行 ID 集合（既存メモがある行・ライブ不適合行は既定未選択）。 */
export function defaultSelectedActingNoteLines(
  items: readonly ActingNoteProposalItem[],
  liveChecks?: Readonly<Record<string, LiveActingNoteCheck>>,
): Set<string> {
  const out = new Set<string>();
  for (const item of items) {
    const live = liveChecks?.[item.line] ?? null;
    if (live !== null && !live.adoptable) continue;
    const hasExisting =
      (live?.live_text ?? item.existing_text ?? "").trim() !== "";
    if (!hasExisting) {
      out.add(item.line);
    }
  }
  return out;
}

/** 演技メモ採用リクエストを不変ベースライン（`source_hash`・`existing_text`・`existing_kind`）のまま構築する。 */
export function buildCommentAdoptItems(params: {
  readonly items: readonly ActingNoteProposalItem[];
  readonly selectedLines: ReadonlySet<string>;
  readonly editedTexts?: ReadonlyMap<string, string>;
  readonly modeByLine?: ReadonlyMap<string, CommentAdoptMode>;
  readonly liveChecks?: Readonly<Record<string, LiveActingNoteCheck>>;
}): CommentAdoptItem[] {
  const out: CommentAdoptItem[] = [];
  for (const item of params.items) {
    if (!params.selectedLines.has(item.line)) continue;
    const live = params.liveChecks?.[item.line] ?? null;
    if (live !== null && !live.adoptable) continue;
    const text = (params.editedTexts?.get(item.line) ?? item.formatted).trim();
    if (text === "") continue;
    const hasExisting = (item.existing_text ?? "").trim() !== "";
    const mode: CommentAdoptMode = hasExisting
      ? (params.modeByLine?.get(item.line) ?? "append")
      : "skip_if_exists";
    out.push({
      line_id: item.line,
      text,
      kind: "収録",
      mode,
      expected_source_hash: item.source_hash,
      expected_existing_text: item.existing_text ?? null,
      expected_existing_kind: item.existing_kind ?? null,
      edited_by_user: text !== item.formatted.trim(),
    });
  }
  return out;
}

/** 一括翻訳バッチスコープの日本語ラベル。 */
export function translateBatchScopeLabel(scope: TranslateBatchScope): string {
  switch (scope.kind) {
    case "scene":
      return `シーン：${scope.scene_id}`;
    case "chapter":
      return `章：${scope.file}`;
    case "route":
      if (scope.route == null || scope.route === "") {
        return "共通ルート（route 未指定）";
      }
      return scope.include_common
        ? `ルート：${scope.route}（共通含む）`
        : `ルート：${scope.route}`;
    case "project":
      return "作品全体";
  }
}

/** 一括翻訳チェックポイントのチャンク・提案件数サマリ。 */
export function translateBatchStats(cp: TranslateBatchCheckpoint): {
  readonly totalChunks: number;
  readonly doneChunks: number;
  readonly partialChunks: number;
  readonly skippedChunks: number;
  readonly failedChunks: number;
  readonly pendingChunks: number;
  readonly pendingProposals: number;
  readonly adoptedProposals: number;
  readonly rejectedProposals: number;
} {
  let doneChunks = 0;
  let partialChunks = 0;
  let skippedChunks = 0;
  let failedChunks = 0;
  let pendingChunks = 0;
  let pendingProposals = 0;
  let adoptedProposals = 0;
  let rejectedProposals = 0;
  for (const job of cp.jobs) {
    switch (job.status.kind) {
      case "done":
        doneChunks += 1;
        break;
      case "partial":
        partialChunks += 1;
        break;
      case "skipped":
        skippedChunks += 1;
        break;
      case "failed":
        failedChunks += 1;
        break;
      case "pending":
        pendingChunks += 1;
        break;
    }
    for (const p of job.proposals) {
      if (p.resolution === "pending") pendingProposals += 1;
      else if (p.resolution === "adopted") adoptedProposals += 1;
      else rejectedProposals += 1;
    }
  }
  return {
    totalChunks: cp.jobs.length,
    doneChunks,
    partialChunks,
    skippedChunks,
    failedChunks,
    pendingChunks,
    pendingProposals,
    adoptedProposals,
    rejectedProposals,
  };
}

/** チェックポイントからシーン単位にグルーピングした翻訳提案列を取り出す。 */
export function groupTranslateBatchProposals(cp: TranslateBatchCheckpoint): {
  readonly sceneId: string;
  readonly sceneTitle: string;
  readonly file: string;
  readonly proposals: readonly StoredTranslateProposal[];
}[] {
  const order: string[] = [];
  const map = new Map<
    string,
    {
      readonly sceneId: string;
      readonly sceneTitle: string;
      readonly file: string;
      readonly proposals: StoredTranslateProposal[];
    }
  >();
  for (const job of cp.jobs) {
    if (job.proposals.length === 0) continue;
    let group = map.get(job.scene_id);
    if (group === undefined) {
      group = {
        sceneId: job.scene_id,
        sceneTitle: job.scene_title,
        file: job.file,
        proposals: [],
      };
      map.set(job.scene_id, group);
      order.push(job.scene_id);
    }
    group.proposals.push(...job.proposals);
  }
  return order
    .map((id) => map.get(id))
    .filter((g): g is NonNullable<typeof g> => g !== undefined);
}

/** 実行中バッチ（点検 or 翻訳）の占有メッセージを種別どおりに整形する（T6-11、D105）。 */
export function formatBatchKindRunningMessage(
  activeRun: AiBatchActiveRun | null | undefined,
): string | null {
  if (activeRun == null) return null;
  if (activeRun.kind?.kind === "translate") {
    return `一括翻訳（${activeRun.kind.lang}）が実行中です（完了するまで新しいバッチ処理や消去はできません）。`;
  }
  return "別ウィンドウまたは別画面で一括バッチ点検を実行中です（完了するまで新しいバッチ処理や消去はできません）。";
}

/** 既存訳の出自ラベル（日本語表示用）。 */
export function translationOriginLabel(
  origin: string | null | undefined,
): string {
  if (origin === "ai") return "AI生成";
  if (origin === "ai-edited") return "AI・人手編集";
  if (origin === "human") return "人手";
  return "人手（未記録）";
}
