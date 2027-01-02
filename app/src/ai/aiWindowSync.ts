// AI ワークスペース別ウィンドウ（T5-17、D101）の同期・表示補助（純粋関数）。

import type { AiWindowContext, SceneSummary } from "../core/types.ts";

const SCREEN_NAMES: Readonly<Record<string, string>> = {
  concept: "企画",
  text: "本文",
  flow: "フロー・プロット",
  bible: "設定DB",
  assets: "素材",
  variables: "変数",
  check: "検証",
  ai: "AI実行",
  export: "出力",
  preferences: "環境設定",
};

/** メインウィンドウの現在状態から同期用コンテキストを組み立てる。 */
export function buildAiWindowContext(params: {
  readonly projectRoot: string | null;
  readonly screen: string;
  readonly currentScene: string | null;
  readonly dirty: ReadonlySet<string>;
  readonly dirtySettings?: ReadonlySet<string>;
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
}): AiWindowContext {
  return {
    projectRoot: params.projectRoot,
    screen: params.screen,
    currentScene: params.currentScene,
    dirtyChapters: [...params.dirty].sort(),
    ...(params.dirtySettings !== undefined
      ? { dirtySettings: [...params.dirtySettings].sort() }
      : {}),
    openSeq: params.openSeq,
    savedVersion: params.savedVersion,
    settingsVersion: params.settingsVersion,
    ideasVersion: params.ideasVersion,
    plotVersion: params.plotVersion,
    ...(params.notesVersion !== undefined
      ? { notesVersion: params.notesVersion }
      : {}),
    ...(params.requestedSeq !== undefined
      ? {
          requestedTask: params.requestedTask ?? null,
          requestedScene: params.requestedScene ?? null,
          requestedFile: params.requestedFile ?? null,
          requestedLang: params.requestedLang ?? null,
          requestedSeq: params.requestedSeq,
        }
      : {}),
  };
}

/** 作品スナップショット（IR・ファイル・設定等）を取り直す必要がある変化か判定する。 */
export function needsProjectSnapshotReload(
  prev: AiWindowContext | null,
  next: AiWindowContext,
): boolean {
  if (prev === null) return true;
  return (
    prev.projectRoot !== next.projectRoot ||
    prev.openSeq !== next.openSeq ||
    prev.savedVersion !== next.savedVersion ||
    prev.settingsVersion !== next.settingsVersion ||
    prev.ideasVersion !== next.ideasVersion ||
    prev.plotVersion !== next.plotVersion
  );
}

/** 別ウィンドウ上部バーに表示する「メインウィンドウの現在地」ラベル。 */
export function describeSyncedContext(
  ctx: AiWindowContext | null,
  scenes: readonly SceneSummary[],
): string {
  if (ctx === null || ctx.projectRoot === null) return "メイン画面と未接続";
  const screenLabel = SCREEN_NAMES[ctx.screen] ?? ctx.screen;
  if (ctx.currentScene !== null) {
    const found = scenes.find((s) => s.id === ctx.currentScene);
    if (found !== undefined) {
      return `${screenLabel} · ${found.id} ${found.title}`;
    }
    return `${screenLabel} · ${ctx.currentScene}`;
  }
  return screenLabel;
}
