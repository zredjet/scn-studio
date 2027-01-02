import type { RefObject } from "react";
import type { PreviewRequest } from "../core/types.ts";
import type { Screen } from "../shell/LeftBar.tsx";
import { type Command, keyForScreen } from "../shell/palette.ts";
import {
  THEME_CHOICES,
  THEME_LABEL,
  type ViewPrefs,
} from "../shell/viewPrefs.ts";
import type { StoryResolution } from "../story/model.ts";

export interface BuildCommandsOptions {
  readonly viewPrefs: ViewPrefs;
  readonly currentFile: string | null;
  readonly buffers: RefObject<Map<string, string>>;
  readonly lastCursor: RefObject<{
    file: string;
    offset: number;
  } | null>;
  readonly selectScreen: (screen: Screen) => void;
  readonly updateViewPrefs: (update: (prev: ViewPrefs) => ViewPrefs) => void;
  readonly setQuickOpen: (open: boolean) => void;
  readonly sendPreview: (make: (seq: number) => PreviewRequest) => void;
  readonly playAtCursor: () => void;
  readonly onRename: (
    file: string,
    offset: number,
    text: string,
  ) => Promise<void>;
  readonly toggleMode: (file: string) => void;
  readonly onDeleteChapter: (file: string) => Promise<void>;
  readonly aiFocus: boolean;
  readonly canAiFocus: boolean;
  readonly toggleAiFocus: () => void;
  readonly onOpenOverview?: () => void;
  readonly onOpenRelations?: () => void;
  readonly onOpenAiWindow?: () => void;
  readonly onSelectStoryResolution?: (next: StoryResolution) => void;
  readonly onOpenCauseReview?: () => void;
}

/** コマンドパレット（Mod-K / Mod-Shift-P）に並べる操作一覧を組み立てる。 */
export function buildCommands(opts: BuildCommandsOptions): Command[] {
  const {
    viewPrefs,
    currentFile,
    buffers,
    lastCursor,
    selectScreen,
    updateViewPrefs,
    setQuickOpen,
    sendPreview,
    playAtCursor,
    onRename,
    toggleMode,
    onDeleteChapter,
    aiFocus,
    canAiFocus,
    toggleAiFocus,
    onOpenOverview,
    onOpenRelations,
    onOpenAiWindow,
    onSelectStoryResolution,
    onOpenCauseReview,
  } = opts;
  const go = (target: Screen, label: string, keywords: string): Command => ({
    id: `screen-${target}`,
    label: `画面：${label}`,
    keywords,
    keys: keyForScreen(target) ?? undefined,
    target,
    run: () => selectScreen(target),
  });
  const toggle = (
    id: string,
    label: string,
    key: "focus" | "typewriter" | "gothic",
    keywords: string,
    keys?: string,
  ): Command => ({
    id,
    label: `${label}（${viewPrefs[key] ? "やめる" : "始める"}）`,
    keywords,
    keys,
    screens: ["text"],
    run: () => updateViewPrefs((p) => ({ ...p, [key]: !p[key] })),
  });
  const list: Command[] = [
    go("concept", "企画", "concept ideas"),
    go("text", "本文", "text editor"),
    go("flow", "フロー", "flow graph"),
    ...(onOpenOverview !== undefined
      ? [
          {
            id: "screen-overview",
            label: "画面：俯瞰ダッシュボード",
            keywords:
              "overview dashboard matrix foreshadow variables 俯瞰 マトリクス 伏線 変数推移",
            run: onOpenOverview,
          } satisfies Command,
        ]
      : []),
    go("bible", "設定", "bible"),
    ...(onOpenRelations !== undefined
      ? [
          {
            id: "screen-relations",
            label: "画面：キャラクター相関図",
            keywords:
              "relations relationship graph character 相関図 関係 キャラクター",
            run: onOpenRelations,
          } satisfies Command,
        ]
      : []),
    go("assets", "素材", "assets"),
    go("variables", "変数", "variables"),
    go("check", "検証", "check problems"),
    go("ai", "AI実行", "ai run tasks"),
    go("export", "出力", "export"),
    go("preferences", "環境設定", "preferences settings connection"),
    {
      id: "quick-open",
      label: "シーンを開く",
      keywords: "quick open scene",
      keys: "Mod-P",
      run: () => setQuickOpen(true),
    },
    {
      id: "play",
      label: "再生",
      keywords: "play preview",
      run: () => sendPreview((seq) => ({ seq, kind: "start" })),
    },
    ...(canAiFocus
      ? [
          {
            id: "ai-focus",
            label: aiFocus
              ? "AI フォーカスをやめる"
              : "AI フォーカス（右パネルを主役にする）",
            keywords: "ai focus wide panel ワイド フォーカス",
            keys: "Alt-Mod-A",
            screens: ["concept", "flow", "bible", "text"],
            run: toggleAiFocus,
          } satisfies Command,
        ]
      : []),
    ...(onOpenAiWindow !== undefined
      ? [
          {
            id: "open-ai-window",
            label: "AI ワークスペースを別ウィンドウで開く",
            keywords: "ai window detach 別ウィンドウ ワークスペース ウィンドウ",
            run: onOpenAiWindow,
          } satisfies Command,
        ]
      : []),
    ...(onOpenCauseReview !== undefined
      ? [
          {
            id: "ai-cause-review",
            label: "AI：原因別レビューを開く",
            keywords:
              "ai cause review setting amendment 原因別 レビュー 設定改憲 抜き取り",
            run: onOpenCauseReview,
          } satisfies Command,
        ]
      : []),
    ...(onSelectStoryResolution !== undefined
      ? [
          {
            id: "story-resolution-whole",
            label: "本文解像度：全編（全体仮稿・3骨格）",
            keywords: "whole draft outline skeleton 全編 仮稿 骨格 解像度",
            keys: "Alt-Mod-1",
            run: () => onSelectStoryResolution("whole"),
          } satisfies Command,
          {
            id: "story-resolution-chapter",
            label: "本文解像度：章（プロット・波及・下書き委任）",
            keywords: "chapter plot impact stub 章 波及 スタブ 解像度",
            keys: "Alt-Mod-2",
            run: () => onSelectStoryResolution("chapter"),
          } satisfies Command,
          {
            id: "story-resolution-scene",
            label: "本文解像度：シーン（本文エディタ）",
            keywords: "scene editor prose シーン 本文 エディタ 解像度",
            keys: "Alt-Mod-3",
            run: () => onSelectStoryResolution("scene"),
          } satisfies Command,
        ]
      : []),
  ];
  // 表示の切り替え（本文の画面で、書く操作の後に並べる）。
  const view: Command[] = [
    toggle("focus", "集中モード", "focus", "focus zen", "Mod-Shift-F"),
    toggle(
      "typewriter",
      "タイプライタースクロール",
      "typewriter",
      "typewriter scroll",
    ),
    {
      id: "font",
      label: viewPrefs.gothic
        ? "本文の書体：明朝にする"
        : "本文の書体：ゴシックにする",
      keywords: "font mincho gothic 明朝 ゴシック",
      screens: ["text"],
      run: () => updateViewPrefs((p) => ({ ...p, gothic: !p.gothic })),
    },
    ...THEME_CHOICES.map(
      (choice): Command => ({
        id: `theme-${choice}`,
        label: `テーマ：${THEME_LABEL[choice]}${viewPrefs.theme === choice ? "（現在）" : ""}`,
        keywords: `theme color ${choice} テーマ 色 ライト セピア ダーク 紙色`,
        run: () => updateViewPrefs((p) => ({ ...p, theme: choice })),
      }),
    ),
  ];
  const file = currentFile;
  if (file === null) return [...list, ...view];
  return [
    ...list,
    {
      id: "play-here",
      label: "ここから再生",
      keywords: "play here",
      keys: "F5",
      screens: ["text"],
      run: () => playAtCursor(),
    },
    {
      id: "rename",
      label: "名前を変える（カーソル位置）",
      keywords: "rename F2",
      keys: "F2",
      screens: ["text"],
      run: () => {
        const cursor = lastCursor.current;
        const text = buffers.current.get(file);
        if (text === undefined) return;
        void onRename(
          file,
          cursor !== null && cursor.file === file ? cursor.offset : 0,
          text,
        );
      },
    },
    {
      id: "toggle-view",
      label: "執筆表示とソース表示を切り替える",
      keywords: "view writing source",
      screens: ["text"],
      run: () => toggleMode(file),
    },
    ...view,
    {
      id: "delete-chapter",
      label: `章を削除（${file}）`,
      keywords: "delete chapter",
      screens: ["text"],
      run: () => void onDeleteChapter(file),
    },
  ];
}
