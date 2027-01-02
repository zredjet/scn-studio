import type { RefObject } from "react";
import { devReport, parseBuffer } from "../core/api.ts";
import type {
  AssistData,
  Bracket,
  EntryDraft,
  FieldsWritten,
  IrDiagnostic,
  OpenedProject,
  Summary,
  ViewMode,
  WorkspaceChanged,
} from "../core/types.ts";
import type { Analysis } from "../editor/Editor.tsx";
import { rememberBase } from "../editor/merge.ts";
import type { Screen } from "../shell/LeftBar.tsx";

export interface ProjectView {
  readonly sessionId?: number;
  readonly diskRevision?: number;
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
  /** 書かなかったものの理由（T4-5）。 */
  readonly notes?: readonly string[];
  /** JSON 自動修復で救済された新規エントリ作成候補（T6-04、D102）。 */
  readonly pendingEntries?: readonly EntryDraft[];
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

export type LatestRef = RefObject<WorkspaceLatest>;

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

export interface WorkspaceChangeSnapshot {
  readonly files: readonly string[];
  readonly currentFile: string | null;
  readonly dirty: ReadonlySet<string>;
  readonly conflicts: ReadonlyMap<string, Conflict>;
}

export interface WorkspaceChangeResult {
  readonly files: readonly string[];
  readonly currentFile: string | null;
  readonly dirty: ReadonlySet<string>;
  readonly conflicts: ReadonlyMap<string, Conflict>;
  readonly closed: ReadonlySet<string>;
  readonly changed: readonly string[];
  readonly unreadable: readonly string[];
  readonly replacements: readonly {
    readonly file: string;
    readonly text: string;
    readonly before: string;
  }[];
  readonly reparse: readonly { readonly file: string; readonly text: string }[];
  readonly settingsChanged: boolean;
  readonly ideasChanged: boolean;
  readonly plotChanged: boolean;
  readonly provenanceChanged: boolean;
  readonly proposalsChanged: boolean;
  readonly layoutChanged: boolean;
  readonly notesChanged: boolean;
}

/**
 * 外部変更（`workspace-changed`）の 1 イベント分を状態へ反映する。
 * IME 変換中に複数イベントが `whenIdle` へ追加されて同期的に連続実行されても、
 * 直前の変更（追加ファイルや競合）が上書きされないよう純粋な遷移として計算する。
 */
export function applyWorkspaceChanges(
  state: WorkspaceChangeSnapshot,
  event: Pick<WorkspaceChanged, "changes">,
  stores: {
    readonly buffers: Map<string, string>;
    readonly saved: Map<string, string>;
    readonly mergeBases: Map<string, string>;
  },
): WorkspaceChangeResult {
  const { currentFile: current, dirty: dirtyNow } = state;
  let files = [...state.files];
  const newConflicts = new Map(state.conflicts);
  const closed = new Set<string>();
  const changed: string[] = [];
  const unreadable: string[] = [];
  const replacements: { file: string; text: string; before: string }[] = [];
  const reparse: { file: string; text: string }[] = [];
  let settingsChanged = false;
  let ideasChanged = false;
  let plotChanged = false;
  let provenanceChanged = false;
  let proposalsChanged = false;
  let layoutChanged = false;
  let notesChanged = false;

  for (const change of event.changes) {
    switch (change.kind) {
      case "reloaded":
      case "added": {
        const before = stores.saved.get(change.file);
        files = withFile(files, change.file);
        stores.saved.set(change.file, change.text);
        if (dirtyNow.has(change.file)) {
          // コアが読み込み直す前に、まだ送っていない編集があった。コアに自分の編集を戻し、選ばせる。
          // コアは読み込み直す前の内容を知らないので、マージの元として覚えておく。
          rememberBase(stores.mergeBases, change.file, before);
          newConflicts.set(change.file, { deleted: false });
          const mine = stores.buffers.get(change.file);
          if (mine !== undefined)
            reparse.push({ file: change.file, text: mine });
        } else {
          stores.buffers.set(change.file, change.text);
          if (change.file === current && before !== undefined)
            replacements.push({
              file: change.file,
              text: change.text,
              before,
            });
        }
        changed.push(change.file);
        break;
      }
      case "removed":
        if (dirtyNow.has(change.file)) {
          // コアが閉じる前に、まだ送っていない編集があった。閉じるか、残して保存で作り直すかを選ばせる。
          stores.saved.delete(change.file);
          newConflicts.set(change.file, { deleted: true });
        } else {
          stores.buffers.delete(change.file);
          stores.saved.delete(change.file);
          files = files.filter((f) => f !== change.file);
          newConflicts.delete(change.file);
          closed.add(change.file);
        }
        changed.push(change.file);
        break;
      case "conflict":
        newConflicts.set(change.file, { deleted: change.deleted });
        changed.push(change.file);
        break;
      case "unreadable":
        unreadable.push(change.file);
        break;
      case "settings":
        changed.push("設定ファイル");
        settingsChanged = true;
        break;
      case "ideas":
        changed.push("アイデアメモ");
        ideasChanged = true;
        break;
      case "plot":
        changed.push("あらすじ");
        plotChanged = true;
        break;
      case "provenance":
        // 出自の記録が外部で変わった：AI の行のマークを取り直す（T3-4）。
        provenanceChanged = true;
        break;
      case "proposals":
        // 外部のAIエージェントの提案が変わった：一覧を読み直す（T3-8）。
        proposalsChanged = true;
        break;
      case "layout":
        layoutChanged = true;
        break;
      case "notes":
        changed.push("メモ・翻訳");
        notesChanged = true;
        break;
    }
  }

  const nextDirty = closed.size > 0 ? withoutFiles(dirtyNow, closed) : dirtyNow;
  const nextCurrentFile =
    current !== null && closed.has(current) ? (files[0] ?? null) : current;

  return {
    files,
    currentFile: nextCurrentFile,
    dirty: nextDirty,
    conflicts: newConflicts,
    closed,
    changed,
    unreadable,
    replacements,
    reparse,
    settingsChanged,
    ideasChanged,
    plotChanged,
    provenanceChanged,
    proposalsChanged,
    layoutChanged,
    notesChanged,
  };
}

/** ステータスバーの通知を出しておく時間（ミリ秒）。 */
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
      const result = await parseBuffer(
        first.path,
        first.text,
        target,
        opened.session_id ?? null,
      );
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
