// T5-11（執筆進捗バー・履歴ハンク部分復元・項目値整形）のユニットテスト。

import assert from "node:assert/strict";
import { test } from "node:test";
import { history, isolateHistory, redo, undo } from "@codemirror/commands";
import { EditorState, Text } from "@codemirror/state";
import { scn } from "@scn-studio/lezer-scn";
import type {
  ChapterTitle,
  LineHunk,
  SceneSummary,
} from "../src/core/types.ts";
import {
  clampCursorOutsideLineId,
  historyRestore,
  lineIdGuard,
} from "../src/editor/lineid.ts";
import {
  applySelectedStoryHunks,
  formatHistoryValue,
} from "../src/history/hunks.ts";
import { computeWritingProgress } from "../src/scenes/progress.ts";

function makeScene(
  partial: Partial<SceneSummary> & { id: string },
): SceneSummary {
  return {
    title: partial.title ?? partial.id,
    file: partial.file ?? "story/chapter01.scn",
    span: partial.span ?? [0, 10],
    meta: partial.meta ?? {
      route: null,
      status: null,
      summary: null,
      tags: [],
      extra: {},
    },
    is_stub: partial.is_stub ?? false,
    chars: partial.chars ?? 0,
    choices: partial.choices ?? 0,
    id: partial.id,
  };
}

test("computeWritingProgress：想定文字数に対する達成率・スタブ残数・ルート別／章別内訳を算出する", () => {
  const scenes: SceneSummary[] = [
    makeScene({
      id: "s010",
      file: "story/chapter01.scn",
      chars: 1500,
      meta: {
        route: "共通",
        status: "done",
        summary: null,
        tags: [],
        extra: {},
      },
    }),
    makeScene({
      id: "s020",
      file: "story/chapter01.scn",
      chars: 500,
      meta: {
        route: "灯",
        status: "ai-draft",
        summary: null,
        tags: [],
        extra: {},
      },
    }),
    makeScene({
      id: "s030",
      file: "story/chapter02.scn",
      chars: 0,
      is_stub: true,
      meta: {
        route: "灯",
        status: "draft",
        summary: null,
        tags: [],
        extra: {},
      },
    }),
  ];
  const chapters: ChapterTitle[] = [
    { file: "story/chapter01.scn", title: "第1章" },
    { file: "story/chapter02.scn", title: "第2章" },
  ];

  const p = computeWritingProgress(scenes, chapters, 4000);
  assert.equal(p.totalChars, 2000);
  assert.equal(p.targetChars, 4000);
  assert.equal(p.percent, 50);
  assert.equal(p.barPercent, 50);
  assert.equal(p.stubCount, 1);
  assert.equal(p.aiDraftCount, 1);
  assert.equal(p.writtenCount, 2);
  assert.equal(p.byRoute.length, 2);
  assert.equal(p.byChapter[0]?.title, "第1章");
  assert.equal(p.byChapter[1]?.stubs, 1);

  // 想定文字数未設定時は percent=null、執筆済みシーン比率をバーに使う。
  const noTarget = computeWritingProgress(scenes, chapters, null);
  assert.equal(noTarget.percent, null);
  assert.equal(noTarget.barPercent, 67);
});

test("applySelectedStoryHunks：選択ハンクのみを部分反映し、現在本文との不一致は fail-closed で拒否する", () => {
  const current = ["## 導入 #s1", "新行A", "共通行", "新行B1", "新行B2"].join(
    "\r\n",
  );
  const hunks: LineHunk[] = [
    {
      id: 0,
      old_start: 1,
      old_count: 1,
      new_start: 1,
      new_count: 1,
      old_lines: ["旧行A"],
      new_lines: ["新行A"],
      context_before: ["## 導入 #s1"],
      context_after: ["共通行"],
    },
    {
      id: 1,
      old_start: 3,
      old_count: 1,
      new_start: 3,
      new_count: 2,
      old_lines: ["旧行B"],
      new_lines: ["新行B1", "新行B2"],
      context_before: ["共通行"],
      context_after: [],
    },
  ];

  // ハンク 1 だけ復元：ハンク 0 の「新行A」はそのまま残る。
  const onlySecond = applySelectedStoryHunks(current, hunks, new Set([1]));
  assert.equal(onlySecond.ok, true);
  if (onlySecond.ok) {
    assert.deepEqual(onlySecond.lines, [
      "## 導入 #s1",
      "新行A",
      "共通行",
      "旧行B",
    ]);
  }

  // 両方復元。
  const both = applySelectedStoryHunks(current, hunks, new Set([0, 1]));
  assert.equal(both.ok, true);
  if (both.ok) {
    assert.deepEqual(both.lines, ["## 導入 #s1", "旧行A", "共通行", "旧行B"]);
  }

  // 本文が既に変わっていれば安全に拒否する。
  const stale = applySelectedStoryHunks(
    "## 導入 #s1\n別行\n共通行\n新行B1\n新行B2",
    hunks,
    new Set([0]),
  );
  assert.equal(stale.ok, false);
});

test("applySelectedStoryHunks：空復元でも非空配列を返し、新規の行ID重複は fail-closed で拒否する", () => {
  // 全削除の復元でも Text.of([]) 例外を避けるため [""] を返す。
  const toEmpty = applySelectedStoryHunks(
    "行1",
    [
      {
        id: 0,
        old_start: 0,
        old_count: 0,
        new_start: 0,
        new_count: 1,
        old_lines: [],
        new_lines: ["行1"],
        context_before: [],
        context_after: [],
      },
    ],
    new Set([0]),
  );
  assert.equal(toEmpty.ok, true);
  if (toEmpty.ok) {
    assert.deepEqual(toEmpty.lines, [""]);
    assert.equal(Text.of(toEmpty.lines).toString(), "");
  }

  // 移動した行の片側ハンクだけ復元して ^a1b2 が2箇所に重複するケースを拒否する。
  const dup = applySelectedStoryHunks(
    "## 導入 #s1\n別行\n移動先 ^a1b2",
    [
      {
        id: 0,
        old_start: 1,
        old_count: 1,
        new_start: 1,
        new_count: 1,
        old_lines: ["移動元 ^a1b2"],
        new_lines: ["別行"],
        context_before: ["## 導入 #s1"],
        context_after: ["移動先 ^a1b2"],
      },
    ],
    new Set([0]),
  );
  assert.equal(dup.ok, false);
  if (!dup.ok) {
    assert.ok(dup.message.includes("^a1b2"), dup.message);
  }
});

test("historyRestore＋lineIdGuard(writing)：1行見出し復元・CRLF・カーソル保護・Undo/Redo を壊さない", () => {
  let state = EditorState.create({
    doc: "灯「今の台詞」 ^a1b2",
    extensions: [
      EditorState.lineSeparator.of("\r\n"),
      scn(),
      history(),
      lineIdGuard("writing"),
    ],
  });

  // 1行の台詞（^a1b2付き）を過去の見出し1行へ復元しても、lineIdGuard が ^a1b2 を見出しへ再付与しない。
  const restored = Text.of(["## 元の見出し #s010"]);
  state = state.update({
    changes: { from: 0, to: state.doc.length, insert: restored },
    selection: {
      anchor: clampCursorOutsideLineId(
        restored,
        Math.min(state.selection.main.head, restored.length),
      ),
    },
    annotations: [historyRestore.of(true), isolateHistory.of("full")],
  }).state;
  assert.equal(state.sliceDoc(), "## 元の見出し #s010");

  // 複数行 CRLF 復元＋隠し行IDの手前へカーソルを丸めること。
  const multi = Text.of(["## 元の見出し #s010", "灯「昔」 ^c3d4"]);
  const clamped = clampCursorOutsideLineId(multi, multi.length);
  assert.equal(multi.sliceString(0, clamped), "## 元の見出し #s010\n灯「昔」");
  state = state.update({
    changes: { from: 0, to: state.doc.length, insert: multi },
    selection: { anchor: clamped },
    annotations: [historyRestore.of(true), isolateHistory.of("full")],
  }).state;
  assert.equal(state.sliceDoc(), "## 元の見出し #s010\r\n灯「昔」 ^c3d4");

  // 通常の Undo / Redo で戻せること。
  const runCmd = (
    cmd: (target: {
      state: EditorState;
      dispatch: (tr: ReturnType<EditorState["update"]>) => void;
    }) => boolean,
  ) => {
    cmd({
      state,
      dispatch: (tr) => {
        state = tr.state;
      },
    });
  };
  runCmd(undo);
  assert.equal(state.sliceDoc(), "## 元の見出し #s010");
  runCmd(redo);
  assert.equal(state.sliceDoc(), "## 元の見出し #s010\r\n灯「昔」 ^c3d4");
});

test("formatHistoryValue：未設定と明示的 null・配列・空文字・文字列を分かりやすく整形する", () => {
  assert.equal(formatHistoryValue(null, false), "（未設定）");
  assert.equal(formatHistoryValue(null, true), "null（空）");
  assert.equal(formatHistoryValue(""), "（空）");
  assert.equal(formatHistoryValue([]), "（空リスト）");
  assert.equal(formatHistoryValue(["灯", "あかり"]), "灯 / あかり");
  assert.equal(formatHistoryValue(42), "42");
});
