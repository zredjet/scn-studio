import type { MutableRefObject } from "react";
import { devReport, parseBuffer } from "../core/api.ts";
import type {
  AssistData,
  Bracket,
  FieldsWritten,
  IrDiagnostic,
  OpenedProject,
  Summary,
  ViewMode,
} from "../core/types.ts";
import type { Analysis } from "../editor/Editor.tsx";
import type { Screen } from "../shell/LeftBar.tsx";

export interface ProjectView {
  readonly root: string;
  readonly title: string;
  readonly brackets: readonly Bracket[];
  readonly summary: Summary;
  /** 検証の段階1の診断。 */
  readonly checks: readonly IrDiagnostic[];
  /** 本文のファイル（`story/` の下の `*.scn`。下のフォルダも）。 */
  readonly files: readonly string[];
}

export interface Conflict {
  readonly deleted: boolean;
}

/** 書き込んだ結果の文と、書けたか（T3-9・T3-10）。 */
export interface Written {
  readonly text: string;
  readonly ok: boolean;
  /** 企画書・設定の下書きを書いた結果（T4-4・T4-5）。 */
  readonly fields?: readonly FieldsWritten[];
  readonly created?: readonly string[];
  /** 書かなかったもののわけ（T4-5）。 */
  readonly notes?: readonly string[];
}

export interface WorkspaceLatest {
  project: ProjectView | null;
  currentFile: string | null;
  dirty: ReadonlySet<string>;
  conflicts: ReadonlyMap<string, Conflict>;
  modes: ReadonlyMap<string, ViewMode>;
  currentScene: string | null;
  assist: AssistData | null;
  settingsDrafts: ReadonlySet<string>;
  screen: Screen;
  narrow: boolean;
}

export type LatestRef = MutableRefObject<WorkspaceLatest>;

export type ReplaceTextFn = (
  file: string,
  text: string,
  expected: string | null,
  base?: string | null,
) => void;

export type ShowSummaryFn = (
  summary: Summary,
  checks?: readonly IrDiagnostic[],
) => void;

export type WhenIdleFn = (update: () => void) => void;

export function analysisFor(
  summary: Summary,
  file: string,
  text: string,
): Analysis {
  return {
    file,
    text,
    diagnostics: summary.diagnostics.filter((d) => d.file === file),
  };
}

export function withFile(files: readonly string[], file: string): string[] {
  return files.includes(file) ? [...files] : [...files, file].sort();
}

export function withoutFiles(
  set: ReadonlySet<string>,
  files: ReadonlySet<string>,
): ReadonlySet<string> {
  if (![...files].some((f) => set.has(f))) return set;
  return new Set([...set].filter((f) => !files.has(f)));
}

export function withoutConflict(
  map: ReadonlyMap<string, Conflict>,
  file: string,
): ReadonlyMap<string, Conflict> {
  if (!map.has(file)) return map;
  const next = new Map(map);
  next.delete(file);
  return next;
}

/** ステータスバーの知らせを出しておく時間（ミリ秒）。 */
export const NOTICE_MS = 8000;

/**
 * 画面を移る前に、フォーカスを外す。入れかけの欄は離れたときに書くので、キーで切り替えるとき（⌘数字、F5）も
 * 先に書かせる（T4-12・T4-14）。
 */
export function blurActive(): void {
  if (document.activeElement instanceof HTMLElement) {
    document.activeElement.blur();
  }
}

/** 保存の確認の「保存する」で、エディタの保存を待つ長さ（ミリ秒。変換中なら変換が終わるまで待つ）。 */
export const SAVE_WAIT_MS = 15000;

/** 受け渡しの時間を測ったか。 */
let measured = false;

/**
 * 開発用：入力が止まったときと同じ受け渡し（parse_buffer）を何回か行い、かかった時間をターミナルに書く
 * （環境変数 `SCN_MEASURE_IPC` のとき。D045）。
 */
export async function measureIpc(opened: OpenedProject): Promise<void> {
  // 開発時の React は効果を2回走らせるので、測るのは1回だけにする（同時に測ると、解析を待ち合って遅く出る）。
  if (measured) return;
  measured = true;
  const first = opened.files[0];
  if (first === undefined) return;
  const lines = opened.files.reduce((n, f) => n + f.text.split("\n").length, 0);
  // 今のシーンの情報も返すとき（T1-8、D047。索引も作る）と、返さないときの両方を測る。
  const scene =
    opened.summary.scenes.find((s) => s.file === first.path)?.id ?? null;
  for (const target of [null, scene]) {
    const times: number[] = [];
    let size = 0;
    for (let i = 0; i < 10; i++) {
      const start = performance.now();
      const result = await parseBuffer(first.path, first.text, target);
      times.push(performance.now() - start);
      if (i === 0) size = JSON.stringify(result).length;
    }
    times.sort((a, b) => a - b);
    await devReport(
      `受け渡しの時間（parse_buffer、今のシーン ${target ?? "なし"}、${opened.files.length}ファイル、${lines}行、JSON 約${size}文字）：` +
        `中央値 ${times[5]?.toFixed(1)}ミリ秒、最小 ${times[0]?.toFixed(1)}、最大 ${times[9]?.toFixed(1)}`,
    );
  }
}
