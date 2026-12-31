// 表示設定のテスト（T4-30・T5-08）：覚えた文字の読み方、画面の倍率、テーマの解決。

import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DEFAULT_THEME,
  DEFAULT_ZOOM,
  parseViewPrefs,
  resolveTheme,
  THEME_CHOICES,
  themeOf,
  ZOOM_CHOICES,
  zoomOf,
} from "../src/shell/viewPrefs.ts";

test("倍率の選択肢は 70%〜130% で、既定は 100%", () => {
  assert.deepEqual(ZOOM_CHOICES, [70, 80, 90, 100, 110, 120, 130]);
  assert.equal(DEFAULT_ZOOM, 100);
});

test("倍率：選択肢はそのまま、間はいちばん近いもの、外は端、数でなければ既定", () => {
  for (const z of ZOOM_CHOICES) assert.equal(zoomOf(z), z);
  assert.equal(zoomOf(112), 110);
  assert.equal(zoomOf(118), 120);
  assert.equal(zoomOf(50), 70);
  assert.equal(zoomOf(300), 130);
  assert.equal(zoomOf("120"), DEFAULT_ZOOM);
  assert.equal(zoomOf(Number.NaN), DEFAULT_ZOOM);
  assert.equal(zoomOf(undefined), DEFAULT_ZOOM);
});

test("テーマ：4 択と system の OS 追従解決、不正値はライトへ", () => {
  assert.deepEqual(THEME_CHOICES, ["light", "sepia", "dark", "system"]);
  assert.equal(DEFAULT_THEME, "light");
  for (const t of THEME_CHOICES) assert.equal(themeOf(t), t);
  assert.equal(themeOf("midnight"), "light");
  assert.equal(themeOf(123), "light");
  assert.equal(themeOf(null), "light");
  assert.equal(resolveTheme("light", true), "light");
  assert.equal(resolveTheme("sepia", true), "sepia");
  assert.equal(resolveTheme("dark", false), "dark");
  assert.equal(resolveTheme("system", false), "light");
  assert.equal(resolveTheme("system", true), "dark");
});

test("覚えた文字：前のバージョン（倍率やテーマが無い）は既定、壊れていれば既定", () => {
  assert.deepEqual(
    parseViewPrefs('{"focus":true,"typewriter":false,"gothic":true}'),
    {
      focus: true,
      typewriter: false,
      gothic: true,
      zoom: 100,
      theme: "light",
    },
  );
  assert.deepEqual(
    parseViewPrefs(
      '{"focus":false,"typewriter":true,"gothic":false,"zoom":120,"theme":"sepia"}',
    ),
    {
      focus: false,
      typewriter: true,
      gothic: false,
      zoom: 120,
      theme: "sepia",
    },
  );
  assert.deepEqual(parseViewPrefs('{"theme":"unknown","zoom":90}'), {
    focus: false,
    typewriter: false,
    gothic: false,
    zoom: 90,
    theme: "light",
  });
  const none = {
    focus: false,
    typewriter: false,
    gothic: false,
    zoom: 100,
    theme: "light" as const,
  };
  assert.deepEqual(parseViewPrefs(null), none);
  assert.deepEqual(parseViewPrefs("{"), none);
  assert.deepEqual(parseViewPrefs("null"), none);
  assert.deepEqual(parseViewPrefs("[1]"), none);
});
