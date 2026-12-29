// AI ワークスペース別ウィンドウ同期ロジック・コマンド登録の単体テスト（T5-17）。

import assert from "node:assert/strict";
import { test } from "node:test";
import {
  buildAiWindowContext,
  describeSyncedContext,
  needsProjectSnapshotReload,
} from "../src/ai/aiWindowSync.ts";
import { buildCommands } from "../src/app/commands.ts";
import type { SceneSummary } from "../src/core/types.ts";

const SCENES: readonly SceneSummary[] = [
  {
    id: "s010",
    title: "放課後の教室",
    file: "story/chapter01.scn",
    span: [0, 100],
    meta: { summary: null, status: null, route: null, tags: [], extra: {} },
    is_stub: false,
    chars: 120,
    choices: 0,
  },
];

test("AI 別ウィンドウのコンテキスト構築と再読込判定・現在地ラベルが正しく動く", () => {
  const ctx1 = buildAiWindowContext({
    projectRoot: "/proj/demo",
    screen: "text",
    currentScene: "s010",
    dirty: new Set(["story/b.scn", "story/a.scn"]),
    openSeq: 1,
    savedVersion: 2,
    settingsVersion: 1,
    ideasVersion: 0,
    plotVersion: 0,
  });
  assert.deepEqual(ctx1.dirtyChapters, ["story/a.scn", "story/b.scn"]);
  assert.equal(describeSyncedContext(ctx1, SCENES), "本文 · s010 放課後の教室");

  // 画面移動やシーン選択変更だけではスナップショット再読込不要。
  const ctxSceneOnly = { ...ctx1, screen: "bible", currentScene: null };
  assert.equal(needsProjectSnapshotReload(ctx1, ctxSceneOnly), false);
  assert.equal(describeSyncedContext(ctxSceneOnly, SCENES), "設定DB");

  // 保存・設定更新・作品切替では再読込が必要。
  assert.equal(
    needsProjectSnapshotReload(ctx1, { ...ctx1, savedVersion: 3 }),
    true,
  );
  assert.equal(
    needsProjectSnapshotReload(ctx1, { ...ctx1, settingsVersion: 2 }),
    true,
  );
  assert.equal(
    needsProjectSnapshotReload(ctx1, { ...ctx1, projectRoot: "/proj/other" }),
    true,
  );
  // 同じ作品フォルダを開き直した（openSeq 変化）場合も再読込が必要。
  assert.equal(needsProjectSnapshotReload(ctx1, { ...ctx1, openSeq: 2 }), true);
  assert.equal(describeSyncedContext(null, SCENES), "メイン画面と未接続");
});

test("コマンドパレットに AI ワークスペース別ウィンドウを開くコマンドが含まれる", () => {
  let opened = false;
  const cmds = buildCommands({
    viewPrefs: {
      focus: false,
      typewriter: false,
      gothic: false,
      zoom: 100,
      theme: "light",
    },
    currentFile: "story/chapter01.scn",
    buffers: { current: new Map() },
    lastCursor: { current: null },
    selectScreen: () => {},
    updateViewPrefs: () => {},
    setQuickOpen: () => {},
    sendPreview: () => {},
    playAtCursor: () => {},
    onRename: async () => {},
    toggleMode: () => {},
    onDeleteChapter: async () => {},
    aiFocus: false,
    canAiFocus: true,
    toggleAiFocus: () => {},
    onOpenAiWindow: () => {
      opened = true;
    },
  });
  const cmd = cmds.find((c) => c.id === "open-ai-window");
  assert.ok(cmd !== undefined);
  cmd.run();
  assert.equal(opened, true);
});
