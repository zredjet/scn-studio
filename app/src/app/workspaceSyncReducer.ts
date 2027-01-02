// 本番 IME 保留・ドラフト保護・二層リビジョン同期・遅延 AI 応答破棄の純粋状態遷移（T8-10 / D107）。
//
// `Editor.tsx`・`App.tsx`・`useWorkspaceSession.ts`・`AiWindow.tsx`・`useAiCompare.ts` が
// 直接呼び出す本番ロジックを React / Tauri / CodeMirror / Lezer 非依存の純粋関数へ切り出し、
// `app/test-dst/cross-runtime.test.ts` でも同一コードを本物の Rust ハーネスと結合検証する。

import type { OpenedProject, WorkspaceChanged } from "../core/types.ts";
import { matchLineBreaks } from "../editor/lineBreaks.ts";
import {
  applyWorkspaceChanges,
  type Conflict,
  type WorkspaceChangeResult,
  type WorkspaceChangeSnapshot,
  withFile,
} from "./helpers.ts";

/** IME 変換中または外部変更受信時の本文置換要求。 */
export interface PendingReplace {
  readonly file: string;
  readonly text: string;
  readonly expected: string | null;
}

/**
 * 同一ファイルに対する連続置換（例：変換中に届いた `A -> B` と `B -> C`）を 1 件へ結合する。
 * React の状態バッチや `deferredReplace` 上書きで先頭の `expected: A` が失われて誤競合になるのを防ぐ。
 */
export function coalescePendingReplace(
  prev: PendingReplace | null,
  next: PendingReplace,
): PendingReplace {
  if (
    prev !== null &&
    prev.file === next.file &&
    next.expected !== null &&
    prev.text === next.expected
  ) {
    return {
      file: next.file,
      text: next.text,
      expected: prev.expected,
    };
  }
  return next;
}

/** `Editor.tsx::applyReplace` の純粋判定結果。 */
export type ReplaceTransitionDecision =
  | { readonly kind: "ignore_file_mismatch" }
  | { readonly kind: "defer"; readonly pending: PendingReplace }
  | { readonly kind: "skip"; readonly currentDoc: string }
  | { readonly kind: "apply"; readonly nextDoc: string };

/**
 * 外部変更やマージ適用によるエディタ本文置換の可否を判定する（`Editor.tsx::applyReplace` 本番ロジック）。
 * - 変換中（`composing === true`）は絶対に本文を書き換えず `defer` して保留する（日本語 IME 保護）。
 * - 変換確定後の適用直前に `expected` と現在本文を改行正規化比較し、人手編集で食い違っていれば `skip` してドラフトを守る。
 */
export function decideReplaceTransition(input: {
  readonly composing: boolean;
  readonly loadedFile: string | null;
  readonly currentDoc: string;
  readonly lineBreak: string;
  readonly replace: PendingReplace;
}): ReplaceTransitionDecision {
  if (input.loadedFile === null || input.replace.file !== input.loadedFile) {
    return { kind: "ignore_file_mismatch" };
  }
  if (input.composing) {
    return { kind: "defer", pending: input.replace };
  }
  if (
    input.replace.expected !== null &&
    input.currentDoc !==
      matchLineBreaks(input.replace.expected, input.lineBreak)
  ) {
    return { kind: "skip", currentDoc: input.currentDoc };
  }
  return { kind: "apply", nextDoc: input.replace.text };
}

/** IME 変換中は更新をキューへ積み、非変換中なら即時実行する（`App.tsx::whenIdle` 本番ロジック）。 */
export function enqueueOrRunWhenIdle(
  composing: boolean,
  queue: (() => void)[],
  update: () => void,
): void {
  if (composing) queue.push(update);
  else update();
}

/** 変換終了時に保留していた更新を登録順にすべて実行して空にする（`useWorkspaceSession.ts` 本番ロジック）。 */
export function flushAfterComposition(queue: (() => void)[]): void {
  if (queue.length === 0) return;
  const waiting = queue.splice(0, queue.length);
  for (const update of waiting) update();
}

/**
 * 非同期応答やイベントの送信元セッション ID が現在の作品セッションから古くなっているか判定する。
 * 送信元に具体的なセッション ID がある場合、現在作品が別セッションまたは未オープン（null/undefined）なら stale と判定する。
 */
export function isStaleSessionResponse(
  originSessionId: number | null | undefined,
  currentSessionId: number | null | undefined,
): boolean {
  if (originSessionId === null || originSessionId === undefined) return false;
  return originSessionId !== currentSessionId;
}

/** `workspace-changed` イベントのセッション・単調 `disk_revision` 判定結果。 */
export type WorkspaceSyncDecision =
  | { readonly kind: "ignore_stale_session" }
  | { readonly kind: "ignore_stale_revision" }
  | {
      readonly kind: "apply";
      readonly nextDiskRevision: number | null;
      /** `disk_revision` が 2 以上飛んだ（途中イベント欠落や他ウィンドウ書込）ため再同期推奨。 */
      readonly needsResync: boolean;
    };

/**
 * `workspace-changed` イベントのセッション一致・単調増加 `disk_revision`・版飛びを判定する。
 *
 * `lastEventDiskRevision` は `workspace-changed` 通知専用の水線とし、`save_file` や
 * `currentProjectSnapshot` の版とは混ぜない（ローカル保存応答が先行して別章の外部変更通知を誤破棄しないため）。
 */
export function evaluateWorkspaceChangedEvent(
  currentSessionId: number | null | undefined,
  lastEventDiskRevision: number | null | undefined,
  event: Pick<WorkspaceChanged, "session_id" | "disk_revision">,
): WorkspaceSyncDecision {
  if (isStaleSessionResponse(event.session_id, currentSessionId)) {
    return { kind: "ignore_stale_session" };
  }
  const incomingRev = event.disk_revision;
  if (
    incomingRev !== undefined &&
    lastEventDiskRevision !== null &&
    lastEventDiskRevision !== undefined
  ) {
    if (incomingRev <= lastEventDiskRevision) {
      return { kind: "ignore_stale_revision" };
    }
    return {
      kind: "apply",
      nextDiskRevision: incomingRev,
      needsResync: incomingRev > lastEventDiskRevision + 1,
    };
  }
  return {
    kind: "apply",
    nextDiskRevision: incomingRev ?? lastEventDiskRevision ?? null,
    needsResync: false,
  };
}

/** メインウィンドウ（Win A）向けの `workspace-changed` 統合純粋遷移。 */
export type MainWindowWorkspaceEventOutcome =
  | { readonly kind: "ignore_stale_session" }
  | { readonly kind: "ignore_stale_revision" }
  | {
      readonly kind: "applied";
      readonly nextDiskRevision: number | null;
      readonly needsResync: boolean;
      readonly result: WorkspaceChangeResult;
    };

export function reduceMainWindowWorkspaceEvent(
  params: {
    readonly currentSessionId: number | null | undefined;
    readonly lastEventDiskRevision: number | null | undefined;
    readonly snapshot: WorkspaceChangeSnapshot;
  },
  event: Pick<WorkspaceChanged, "session_id" | "disk_revision" | "changes">,
  stores: {
    readonly buffers: Map<string, string>;
    readonly saved: Map<string, string>;
    readonly mergeBases: Map<string, string>;
  },
): MainWindowWorkspaceEventOutcome {
  const decision = evaluateWorkspaceChangedEvent(
    params.currentSessionId,
    params.lastEventDiskRevision,
    event,
  );
  if (decision.kind !== "apply") {
    return decision;
  }
  const result = applyWorkspaceChanges(params.snapshot, event, stores);
  return {
    kind: "applied",
    nextDiskRevision: decision.nextDiskRevision,
    needsResync: decision.needsResync,
    result,
  };
}

/** 版飛び（`needsResync`）検知時にスナップショットでクリーン章だけ安全に再同期する純粋遷移。 */
export interface SnapshotReconcileResult {
  readonly files: readonly string[];
  readonly replacements: readonly {
    readonly file: string;
    readonly text: string;
    readonly before: string;
  }[];
  readonly conflicts: ReadonlyMap<string, Conflict>;
}

export function reconcileSnapshotCleanFiles(
  state: {
    readonly currentFile: string | null;
    readonly files: readonly string[];
    readonly dirty: ReadonlySet<string>;
    readonly conflicts: ReadonlyMap<string, Conflict>;
  },
  snap: Pick<OpenedProject, "files">,
  stores: {
    readonly buffers: Map<string, string>;
    readonly saved: Map<string, string>;
  },
): SnapshotReconcileResult {
  let files = [...state.files];
  const replacements: { file: string; text: string; before: string }[] = [];
  const nextConflicts = new Map(state.conflicts);

  for (const f of snap.files) {
    files = withFile(files, f.path);
    const diskText = f.disk ?? f.text;
    const prevSaved = stores.saved.get(f.path);
    // dirty または競合中の章はユーザー編集中ドラフトを絶対に上書きしない
    if (state.dirty.has(f.path) || nextConflicts.has(f.path)) {
      if (prevSaved !== undefined && prevSaved !== diskText) {
        stores.saved.set(f.path, diskText);
        nextConflicts.set(f.path, { deleted: false });
      }
      continue;
    }
    const prevBuf = stores.buffers.get(f.path);
    stores.saved.set(f.path, diskText);
    stores.buffers.set(f.path, f.text);
    if (
      f.path === state.currentFile &&
      prevBuf !== undefined &&
      prevBuf !== f.text
    ) {
      replacements.push({ file: f.path, text: f.text, before: prevBuf });
    }
  }
  return { files, replacements, conflicts: nextConflicts };
}

/** AI 別ウィンドウ（Win B）向けの `workspace-changed` 分類＆版飛び再同期判定（`AiWindow.tsx` 本番ロジック）。 */
export type AiWindowWorkspaceEventOutcome =
  | { readonly kind: "ignore_stale_session" }
  | { readonly kind: "ignore_stale_revision" }
  | {
      readonly kind: "apply";
      readonly nextEventDiskRevision: number | null;
      readonly needsSnapshotReload: boolean;
      readonly bumpSettings: boolean;
      readonly bumpPlot: boolean;
      readonly bumpSaved: boolean;
      readonly bumpProposals: boolean;
      readonly bumpNotes: boolean;
    };

export function classifyAiWindowWorkspaceEvent(
  currentSessionId: number | null | undefined,
  lastEventDiskRevision: number | null | undefined,
  event: Pick<WorkspaceChanged, "session_id" | "disk_revision" | "changes">,
): AiWindowWorkspaceEventOutcome {
  const decision = evaluateWorkspaceChangedEvent(
    currentSessionId,
    lastEventDiskRevision,
    event,
  );
  if (decision.kind !== "apply") {
    return decision;
  }
  let needsSnapshotReload = decision.needsResync;
  let bumpSettings = false;
  let bumpPlot = false;
  let bumpSaved = false;
  let bumpProposals = false;
  let bumpNotes = false;
  for (const ch of event.changes) {
    switch (ch.kind) {
      case "reloaded":
      case "added":
      case "removed":
      case "conflict":
      case "unreadable":
        needsSnapshotReload = true;
        bumpSaved = true;
        break;
      case "settings":
        needsSnapshotReload = true;
        bumpSettings = true;
        break;
      case "plot":
        bumpPlot = true;
        break;
      case "ideas":
        bumpSettings = true;
        break;
      case "provenance":
        bumpSaved = true;
        break;
      case "proposals":
        bumpProposals = true;
        break;
      case "notes":
        bumpNotes = true;
        break;
      case "layout":
        break;
    }
  }
  return {
    kind: "apply",
    nextEventDiskRevision: decision.nextDiskRevision,
    needsSnapshotReload,
    bumpSettings,
    bumpPlot,
    bumpSaved,
    bumpProposals,
    bumpNotes,
  };
}

/** AI 別ウィンドウ（Win B）におけるスナップショット適用可否判定（通知水線とは独立管理する）。 */
export type AiSnapshotDecision =
  | { readonly kind: "ignore_stale_snapshot" }
  | {
      readonly kind: "apply";
      readonly nextSnapshotDiskRevision: number | null;
      /** スナップショットより新しい `workspace-changed` が既に届いていれば追従再取得を要求する。 */
      readonly needsFollowupReload: boolean;
    };

export function evaluateAiWindowSnapshot(params: {
  readonly currentSessionId: number | null;
  readonly lastSnapshotDiskRevision: number | null;
  readonly lastEventDiskRevision: number | null;
  readonly snapshot: Pick<OpenedProject, "session_id" | "disk_revision">;
}): AiSnapshotDecision {
  const snapSid = params.snapshot.session_id;
  const snapRev = params.snapshot.disk_revision ?? null;
  const sameSession =
    params.currentSessionId !== null &&
    snapSid !== undefined &&
    snapSid === params.currentSessionId;
  if (
    sameSession &&
    snapRev !== null &&
    params.lastSnapshotDiskRevision !== null &&
    snapRev < params.lastSnapshotDiskRevision
  ) {
    return { kind: "ignore_stale_snapshot" };
  }
  const needsFollowupReload =
    sameSession &&
    snapRev !== null &&
    params.lastEventDiskRevision !== null &&
    snapRev < params.lastEventDiskRevision;
  return {
    kind: "apply",
    nextSnapshotDiskRevision: snapRev,
    needsFollowupReload,
  };
}

/**
 * 並列比較スロットの遅延 AI 応答を受理すべきか判定する（`useAiCompare.ts` 本番ロジック）。
 * 世代不一致・明示キャンセル・作品セッション切替（未オープン含む）のいずれかに該当すれば応答を破棄する。
 */
export function shouldAcceptCompareSlotOutcome(params: {
  readonly gen: number;
  readonly currentGen: number;
  readonly originSessionId: number | null;
  readonly currentSessionId: number | null;
  readonly cancelled: boolean;
}): boolean {
  if (params.cancelled) return false;
  if (params.gen !== params.currentGen) return false;
  if (isStaleSessionResponse(params.originSessionId, params.currentSessionId)) {
    return false;
  }
  return true;
}
