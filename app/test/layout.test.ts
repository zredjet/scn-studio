// 骨格のテスト（T4-17、D086）：幅のルールと右パネルの開け閉め（U06）、ステータスバーの内容（U05・U08）。

import assert from "node:assert/strict";
import { test } from "node:test";
import { keyGroups } from "../src/preferences/keys.ts";
import {
  AI_FOCUS_SCREENS,
  activePreset,
  aiFocusDefaultWidth,
  clampContextWidth,
  closeDrawer,
  DEFAULT_CONTEXT_WIDTH,
  exitAiFocus,
  isAiFocusActive,
  isNarrow,
  MIN_CONTEXT_WIDTH,
  maxContextWidth,
  NARROW_WIDTH,
  type PanelState,
  panelMode,
  parseClosedPanels,
  parsePanelWidths,
  presetWidth,
  resized,
  showPanel,
  toggleAiFocus,
  togglePanel,
} from "../src/shell/layout.ts";
import {
  aiRunStatus,
  bibleStatus,
  checkStatus,
  conceptStatus,
  exportStatus,
  flowStatus,
  lineColumn,
  problemsTitle,
  saveLabel,
  saveState,
  saveTitle,
  textStatus,
  variablesStatus,
  verticalStatus,
} from "../src/shell/status.ts";

const open: PanelState = { closed: new Set(), drawer: false };

test("狭いウィンドウの境は 1280（それより狭いと狭いウィンドウ）", () => {
  assert.equal(NARROW_WIDTH, 1280);
  assert.equal(isNarrow(1279), true);
  assert.equal(isNarrow(1280), false);
  assert.equal(isNarrow(1440), false);
  assert.equal(isNarrow(1024), true);
});

test("広いウィンドウ：右パネルは並べて出し、開け閉めを画面ごとに覚える", () => {
  assert.equal(panelMode("text", false, open), "docked");
  const closedText = togglePanel(open, "text", false);
  assert.equal(panelMode("text", false, closedText), "hidden");
  // ほかの画面には効かない。
  assert.equal(panelMode("flow", false, closedText), "docked");
  assert.equal(
    panelMode("text", false, togglePanel(closedText, "text", false)),
    "docked",
  );
  // 右パネルの無い画面（環境設定・2 カラム統合ワークベンチの AI 実行）では、ボタンを押しても何も変えない。
  assert.equal(togglePanel(open, "preferences", false), open);
  assert.equal(togglePanel(open, "ai", false), open);
  assert.equal(panelMode("check", false, open), "docked");
  assert.equal(panelMode("preferences", false, open), "hidden");
  assert.equal(panelMode("ai", false, open), "hidden");
});

test("狭いウィンドウ：閉じて始め、開くと重ねる。重ねた欄は覚えない", () => {
  assert.equal(panelMode("text", true, open), "hidden");
  const drawer = togglePanel(open, "text", true);
  assert.equal(panelMode("text", true, drawer), "drawer");
  // 狭いウィンドウの開け閉めは、広いウィンドウで覚えた「閉じた画面」を変えない。
  assert.deepEqual([...drawer.closed], []);
  assert.equal(panelMode("text", true, closeDrawer(drawer)), "hidden");
  assert.equal(closeDrawer(open), open);
});

test("ウィンドウの幅が変わったとき：狭くなったら重ねた欄を閉じ、広げたら今の画面の右パネルを出す", () => {
  const drawer = togglePanel(open, "flow", true);
  // 広い → 広い、狭い → 狭いは変えない。
  assert.equal(resized(drawer, "flow", true, true), drawer);
  // 広いウィンドウで閉じていた画面も、狭いウィンドウから広げたら出す。ほかの画面の状態は残す。
  const closed: PanelState = {
    closed: new Set(["flow", "bible"]),
    drawer: false,
  };
  const widened = resized(closed, "flow", true, false);
  assert.equal(panelMode("flow", false, widened), "docked");
  assert.equal(panelMode("bible", false, widened), "hidden");
  const narrowed = resized(drawer, "flow", false, true);
  assert.equal(narrowed.drawer, false);
});

test("覚えた「閉じている画面」を読む（右パネルのある画面だけ、壊れていれば無し）", () => {
  assert.deepEqual([...parseClosedPanels(null)], []);
  assert.deepEqual([...parseClosedPanels("not json")], []);
  assert.deepEqual([...parseClosedPanels('{"text":true}')], []);
  assert.deepEqual(
    [...parseClosedPanels('["text","preferences","nope","bible",3]')].sort(),
    ["bible", "text"],
  );
});

test("保存の様子：できなかった・保存中・保存していない・保存済みの順に強い（U08）", () => {
  assert.deepEqual(saveState(0, null, 0), { kind: "saved" });
  assert.deepEqual(saveState(0, null, 2), { kind: "unsaved", files: 2 });
  assert.deepEqual(saveState(1, null, 2), { kind: "saving" });
  assert.deepEqual(saveState(1, "書けません", 2), {
    kind: "failed",
    message: "書けません",
  });
  assert.deepEqual(
    [
      saveState(0, null, 0),
      saveState(1, null, 0),
      saveState(0, null, 1),
      saveState(0, "x", 0),
    ].map(saveLabel),
    ["保存済み", "保存中…", "保存していない変更", "保存できません"],
  );
  assert.match(saveTitle(saveState(0, null, 3)), /3/);
  assert.match(saveTitle(saveState(0, "書けません", 0)), /^書けません/);
  assert.equal(
    problemsTitle({ error: 0, warning: 5, info: 7 }),
    "エラー 0・警告 5・情報 7（押すと検証を開く）",
  );
});

test("ステータスバーの左：本文（表示モード・シーンと字数・章の字数・経路）", () => {
  const items = textStatus({
    mode: "writing",
    scene: { id: "s012", title: "放課後の屋上", chars: "161字" },
    file: "story/chapter01.scn",
    fileChars: "451字",
    route: "共通のみ 249字・約1分",
  });
  assert.deepEqual(
    items.map((i) => [i.text, i.strong === true, i.hideNarrow === true]),
    [
      ["執筆表示", true, false],
      ["s012 放課後の屋上 · 161字", false, false],
      ["story/chapter01.scn · 451字", false, true],
      ["共通のみ 249字・約1分", false, true],
    ],
  );
  const empty = textStatus({
    mode: null,
    scene: null,
    file: null,
    fileChars: null,
    route: null,
  });
  assert.deepEqual(
    empty.map((i) => i.text),
    ["本文", "ファイル未選択"],
  );
  assert.equal(
    textStatus({
      ...{
        mode: "source",
        scene: null,
        file: null,
        fileChars: null,
        route: null,
      },
    })[0]?.text,
    "ソース表示",
  );
});

test("行と列は1から数え、列は文字で数える（サロゲートペアを1字に）", () => {
  const text = "一行目\n😀あい\n";
  assert.deepEqual(lineColumn(text, 0), { line: 1, column: 1 });
  assert.deepEqual(lineColumn(text, 4), { line: 2, column: 1 });
  // 😀 は UTF-16 で2つ。その後ろは3列目ではなく2列目。
  assert.deepEqual(lineColumn(text, 6), { line: 2, column: 2 });
  assert.deepEqual(lineColumn(text, 999), { line: 3, column: 1 });
});

test("ステータスバーの左：画面ごとの内容（U05）", () => {
  const texts = (items: readonly { text: string }[]) =>
    items.map((i) => i.text);
  assert.deepEqual(
    texts(
      conceptStatus({
        ideas: [
          { status: "採用" },
          { status: "未整理" },
          { status: "採用" },
          { status: "保留" },
          { status: "未整理" },
        ],
        order: ["未整理", "採用", "保留", "没"],
        endings: 4,
        missingEndings: 1,
      }),
    ),
    [
      "企画",
      "メモ 5（未整理 2・採用 2・保留 1）",
      "エンディング 4（本文に無い 1）",
    ],
  );
  assert.deepEqual(
    texts(
      conceptStatus({
        ideas: null,
        order: [],
        endings: null,
        missingEndings: 0,
      }),
    ),
    ["企画"],
  );
  assert.deepEqual(
    texts(
      flowStatus({
        level: "scene",
        scenes: 13,
        stubs: 5,
        aiDrafts: 2,
        selected: null,
      }),
    ),
    [
      "フロー",
      "シーン表示",
      "13シーン（スタブ 5・AI下書き 2）",
      "選んでいない",
    ],
  );
  assert.deepEqual(
    texts(
      bibleStatus({
        type: { name: "キャラクター", entries: 4 },
        types: 3,
        entries: 6,
        broken: 0,
      }),
    ),
    ["設定", "キャラクター 4", "3型・6エントリ", "参照切れ 0"],
  );
  assert.deepEqual(
    texts(variablesStatus({ count: 6, writtenNotRead: 1, unused: 1 })),
    ["変数", "6", "書いて読まない 1", "使っていない 1"],
  );
  assert.deepEqual(
    texts(
      checkStatus({
        stage2: "done",
        counts: { error: 0, warning: 5, info: 7 },
      }),
    ),
    ["検証", "段階2 済み", "12件（警告 5・情報 7）"],
  );
  assert.deepEqual(
    texts(
      checkStatus({
        stage2: "none",
        counts: { error: 0, warning: 0, info: 0 },
      }),
    ),
    ["検証", "段階2 まだ", "0件"],
  );
  assert.deepEqual(
    texts(aiRunStatus({ running: 1, pending: 0, history: 14 })),
    ["AI実行", "実行中 1", "取り込み待ち 0", "履歴 14"],
  );
  assert.deepEqual(texts(exportStatus(null)), [
    "出力",
    "まだ書き出していません",
  ]);
  assert.deepEqual(texts(exportStatus("21:02 · 収録の台本")), [
    "出力",
    "最後の書き出し 21:02 · 収録の台本",
  ]);
  assert.deepEqual(
    texts(
      verticalStatus({
        route: "共通",
        page: 1,
        pages: 2,
        perLine: 40,
        perPage: 16,
      }),
    ),
    ["プレビュー", "縦書き · 共通", "1 / 2ページ", "40字×16行"],
  );
  // 経路が無い・まだ読んでいない（ページが無い）とき。
  assert.deepEqual(
    texts(
      verticalStatus({
        route: null,
        page: 1,
        pages: 0,
        perLine: 30,
        perPage: 10,
      }),
    ),
    ["プレビュー", "縦書き", "30字×10行"],
  );
});

test("右パネルを出す（出力の画面でカードを選んだとき）", () => {
  const closed: PanelState = { closed: new Set(["export"]), drawer: false };
  assert.equal(
    panelMode("export", false, showPanel(closed, "export", false)),
    "docked",
  );
  assert.equal(
    panelMode("export", true, showPanel(open, "export", true)),
    "drawer",
  );
  assert.equal(showPanel(open, "export", false), open);
  assert.equal(showPanel(open, "preferences", false), open);
});

test("右パネルの幅の上限・クランプ・プリセット（T5-03）", () => {
  // 1440px の bible（一覧 248px あり）：usable=1128、上限=min(936, 788)=788。
  assert.equal(maxContextWidth(1440, "bible", false), 788);
  assert.equal(clampContextWidth(100, 1440, "bible", false), MIN_CONTEXT_WIDTH);
  assert.equal(clampContextWidth(1200, 1440, "bible", false), 788);
  assert.equal(
    clampContextWidth(Number.NaN, 1440, "bible", false),
    DEFAULT_CONTEXT_WIDTH,
  );
  assert.equal(
    presetWidth("standard", 1440, "bible", false),
    DEFAULT_CONTEXT_WIDTH,
  );
  assert.equal(presetWidth("half", 1440, "bible", false), 564);
  assert.equal(presetWidth("wide", 1440, "bible", false), 699);

  // プリセット近傍の判定。
  assert.equal(activePreset(300, 1440, "bible", false), "standard");
  assert.equal(activePreset(560, 1440, "bible", false), "half");
  assert.equal(activePreset(700, 1440, "bible", false), "wide");
  assert.equal(activePreset(430, 1440, "bible", false), null);

  // AI フォーカス時は左一覧が消えるので、対象 40% : AI 60% になる（狭いウィンドウでも有効）。
  assert.equal(aiFocusDefaultWidth(1440, "bible"), 826);
  assert.equal(aiFocusDefaultWidth(1024, "bible"), 576);
});

test("AI フォーカスモードの遷移（D097）：4画面のみ有効、狭いウィンドウでも2ペイン、右パネル閉じで同時解除", () => {
  assert.deepEqual([...AI_FOCUS_SCREENS].sort(), [
    "bible",
    "concept",
    "flow",
    "text",
  ]);
  // 対象外画面では無視される。
  assert.equal(toggleAiFocus(open, "variables"), open);
  assert.equal(toggleAiFocus(open, "preferences"), open);

  // 対象画面では、狭いウィンドウ・閉じた状態からでも docked（2 ペイン）に入る。
  const closedBible: PanelState = {
    closed: new Set(["bible"]),
    drawer: true,
  };
  const focused = toggleAiFocus(closedBible, "bible");
  assert.equal(isAiFocusActive("bible", focused), true);
  assert.equal(focused.drawer, false);
  assert.equal(panelMode("bible", false, focused), "docked");
  assert.equal(panelMode("bible", true, focused), "docked");
  // ウィンドウリサイズ中も AI フォーカスは維持する。
  assert.equal(resized(focused, "bible", false, true), focused);
  // 終了すると元の開閉状態に戻る。
  const exited = exitAiFocus(focused);
  assert.equal(isAiFocusActive("bible", exited), false);
  assert.equal(panelMode("bible", false, exited), "hidden");
  // AI フォーカス中に右パネルを閉じる（⌥⌘B）と AI フォーカスも解除して閉じる。
  const closedFromFocus = togglePanel(
    toggleAiFocus(open, "bible"),
    "bible",
    false,
  );
  assert.equal(isAiFocusActive("bible", closedFromFocus), false);
  assert.equal(panelMode("bible", false, closedFromFocus), "hidden");
  const narrowClosedFromFocus = togglePanel(
    toggleAiFocus(open, "bible"),
    "bible",
    true,
  );
  assert.equal(isAiFocusActive("bible", narrowClosedFromFocus), false);
  assert.equal(panelMode("bible", true, narrowClosedFromFocus), "hidden");
});

test("画面ごとの右パネル幅の永続化パース：不正値・範囲外・非対象画面を除外する", () => {
  assert.deepEqual(parsePanelWidths(null), {});
  assert.deepEqual(parsePanelWidths("bad"), {});
  assert.deepEqual(parsePanelWidths("[300]"), {});
  assert.deepEqual(
    parsePanelWidths(
      JSON.stringify({
        bible: 540.4,
        text: 299,
        flow: 9999,
        preferences: 500,
        unknown: 420,
        concept: "wide",
      }),
    ),
    { bible: 540 },
  );
});

test("環境設定のキー一覧に AI フォーカス（Alt-Mod-A）が含まれる", () => {
  const all = keyGroups().flatMap((g) => g.rows);
  assert.ok(all.some((r) => r.keys === "Alt-Mod-A"));
});
