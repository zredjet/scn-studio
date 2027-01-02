// 見た目の直書きのテスト（T4-16、D086）。CSS と CodeMirror のテーマが、色・文字の大きさ・太さ・角丸・影を
// デザイントークン（app/src/styles/tokens.css。値の正は docs/ui/mockups/scn-ui.css）から取っていることを確認する。

import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { scnHighlightStyle } from "@scn-studio/lezer-scn";
import { editorThemeSpec } from "../src/editor/state.ts";
import { writingThemeSpec } from "../src/editor/writing.ts";

/** トークンを定義する tokens.css を除いた、画面の CSS。 */
const CSS_FILES = ["app.css", "components.css", "preview.css"];

type Decl = {
  readonly where: string;
  readonly prop: string;
  readonly value: string;
};

/** CSS の宣言を、規則の選択子と一緒に取り出す（入れ子の @media の中も）。 */
function cssDecls(file: string): Decl[] {
  const text = readFileSync(
    new URL(`../src/styles/${file}`, import.meta.url),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const decls: Decl[] = [];
  for (const [, selector = "", body = ""] of text.matchAll(
    /([^{}]+)\{([^{}]*)\}/g,
  )) {
    const where = `${file} ${selector.trim().split(/\s+/).join(" ")}`;
    for (const part of body.split(";")) {
      const i = part.indexOf(":");
      if (i < 0) continue;
      decls.push({
        where,
        prop: part.slice(0, i).trim(),
        value: part.slice(i + 1).trim(),
      });
    }
  }
  return decls;
}

/** CodeMirror のテーマ（`EditorView.theme` に渡すもの）の宣言を取り出す。名前は CSS の書き方にする。 */
function themeDecls(
  name: string,
  spec: Record<string, Record<string, string>>,
): Decl[] {
  return Object.entries(spec).flatMap(([selector, style]) =>
    Object.entries(style).map(([prop, value]) => ({
      where: `${name} ${selector}`,
      prop: prop.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`),
      value: String(value),
    })),
  );
}

const COLOR_LITERAL =
  /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklch|oklab)\(/i;
/** 色の名前（色を取るプロパティの値だけで探す。`transparent` と `currentColor` は可）。 */
const COLOR_NAME =
  /\b(?:white|black|red|green|blue|gr[ae]y|silver|yellow|orange|purple|pink|navy|teal|maroon|olive|lime|aqua|fuchsia)\b/i;
const COLOR_PROP =
  /color|background|border|outline|fill|stroke|shadow|decoration/;
/** 白の文字（塗ったラベルやボタンの上の文字）だけは直書きを認める（モック v1 も同じ）。 */
const WHITE_TEXT = /^#fff(?:fff)?$/i;

/** トークンを通らない値を探す。決めた例外は通す。 */
function problems(decls: readonly Decl[]): string[] {
  const found: string[] = [];
  for (const { where, prop, value } of decls) {
    if (prop.startsWith("--")) continue;
    const bad = (why: string) =>
      found.push(`${where} { ${prop}: ${value} } — ${why}`);
    if (
      (COLOR_LITERAL.test(value) ||
        (COLOR_PROP.test(prop) && COLOR_NAME.test(value))) &&
      !(prop === "color" && WHITE_TEXT.test(value))
    ) {
      bad("色はトークンで");
    }
    if (
      prop === "font-size" &&
      !/^var\(--fs-[a-z0-9]+\)$|^[\d.]+em$|^inherit$/.test(value)
    ) {
      bad("文字の大きさは --fs-* で（相対の em は可）");
    }
    if (
      prop === "font" &&
      /\d+(?:\.\d+)?px\s*(?:\/|\s)/.test(value.replace(/\/\s*\d+px/, ""))
    ) {
      bad("文字の大きさは --fs-* で");
    }
    if (
      (prop === "font-weight" && !/^(?:400|600|inherit|normal)$/.test(value)) ||
      (prop === "font" && /^(?!400\s|600\s)\d{3}\s/.test(value))
    ) {
      bad("太さは 400 と 600 だけ");
    }
    if (
      prop.match(/^border(?:-[a-z]+)*-radius$/) &&
      !value
        .split(/\s+/)
        .every((v) => /^var\(--r(?:-[a-z]+)?\)$|^0$|^999px$|^[\d.]+%$/.test(v))
    ) {
      bad("角丸は --r-sm / --r / --r-lg（丸は 50% か 999px）");
    }
    if (
      (prop === "box-shadow" && !/^none$|^inset\s/.test(value)) ||
      (prop === "text-shadow" && value !== "none") ||
      (prop === "filter" && /drop-shadow/.test(value))
    ) {
      bad("影は使わない（左の線の inset だけ可）");
    }
  }
  return found;
}

test("画面の CSS は、色・文字の大きさ・太さ・角丸・影をトークンから取る", () => {
  const decls = CSS_FILES.flatMap(cssDecls);
  // 読み取りが壊れて何も検出しなくなったら気づけるように、数を確認する。
  assert.ok(decls.filter((d) => d.prop === "font-size").length > 200);
  assert.deepEqual(problems(decls), []);
});

test("CodeMirror のテーマと構文の色は、トークンから取る", () => {
  const highlight = scnHighlightStyle.specs.map((spec) =>
    Object.fromEntries(Object.entries(spec).filter(([k]) => k !== "tag")),
  );
  const decls = [
    ...themeDecls("editorThemeSpec", editorThemeSpec),
    ...themeDecls("writingThemeSpec", writingThemeSpec),
    ...themeDecls(
      "scnHighlightStyle",
      Object.fromEntries(
        highlight.map((style, i) => [
          String(i),
          style as Record<string, string>,
        ]),
      ),
    ),
  ];
  assert.deepEqual(problems(decls), []);
  // ダーク／セピアモードでキャレットやホバーツールチップが白地・黒字のまま潰れないことを保証する（T5-08）。
  assert.equal(
    editorThemeSpec[".cm-cursor, .cm-dropCursor"].borderLeftColor,
    "var(--ink)",
  );
  assert.equal(editorThemeSpec[".cm-content"].caretColor, "var(--ink)");
  assert.equal(
    editorThemeSpec["&.cm-editor .cm-tooltip"].backgroundColor,
    "var(--panel-bg-2)",
  );
  assert.equal(editorThemeSpec["&.cm-editor .cm-tooltip"].color, "var(--ink)");
});

test("使っているトークンは、すべて tokens.css に定義がある", () => {
  const tokens = readFileSync(
    new URL("../src/styles/tokens.css", import.meta.url),
    "utf8",
  );
  const defined = new Set(
    [...tokens.matchAll(/(--[a-z0-9-]+)\s*:/g)].map((m) => m[1]),
  );
  // 画面が要素ごとに入れる変数（縦書きの字数と行数、入れ子の深さ）は除く。
  const local = new Set(["--v-chars", "--v-lines", "--scn-depth"]);
  const srcDir = new URL("../src/", import.meta.url);
  const scripts = readdirSync(srcDir, { recursive: true })
    .map(String)
    .filter((f) => /\.tsx?$/.test(f))
    .map((f) => readFileSync(new URL(f, srcDir), "utf8"));
  const sources = [
    ...CSS_FILES.map((f) =>
      readFileSync(new URL(`../src/styles/${f}`, import.meta.url), "utf8"),
    ),
    // 構文の色（packages/lezer-scn）。`tag` は JSON にできないので除く。
    JSON.stringify(
      scnHighlightStyle.specs.map((spec) =>
        Object.fromEntries(Object.entries(spec).filter(([k]) => k !== "tag")),
      ),
    ),
    // 画面のコード（テーマの指定と、実行時に読む `tokenColor("--…")` など）。
    ...scripts,
  ];
  const missing = new Set<string>();
  for (const src of sources) {
    for (const [, name = ""] of src.matchAll(
      /(?:var\(|["'`])(--[a-z][a-z0-9-]*)/g,
    )) {
      if (!defined.has(name) && !local.has(name)) missing.add(name);
    }
  }
  assert.deepEqual([...missing], []);
});

test("例外を見落とさない（直書きの色・px の文字・影は見つける）", () => {
  const decls: Decl[] = [
    { where: "x", prop: "background", value: "#f7f8fa" },
    { where: "x", prop: "font-size", value: "12.5px" },
    { where: "x", prop: "box-shadow", value: "0 12px 32px var(--scrim)" },
    { where: "x", prop: "font-weight", value: "700" },
    { where: "x", prop: "border-radius", value: "12px" },
    { where: "x", prop: "font", value: "600 14px/20px var(--font-ui)" },
    { where: "x", prop: "font", value: "700 var(--fs-base)/1 var(--font-ui)" },
    { where: "x", prop: "text-shadow", value: "0 1px 2px var(--scrim)" },
    {
      where: "x",
      prop: "filter",
      value: "drop-shadow(0 1px 2px var(--scrim))",
    },
    { where: "x", prop: "border-color", value: "red" },
  ];
  assert.equal(problems(decls).length, decls.length);
  const allowed: Decl[] = [
    { where: "x", prop: "color", value: "#ffffff" },
    { where: "x", prop: "box-shadow", value: "inset 3px 0 0 var(--ai-line)" },
    { where: "x", prop: "border-radius", value: "40% 40% 0 0" },
    {
      where: "x",
      prop: "font",
      value: "600 var(--fs-display)/30px var(--font-text)",
    },
    { where: "x", prop: "font-size", value: "0.85em" },
  ];
  assert.deepEqual(problems(allowed), []);
});

function parseHexRgb(hex: string): [number, number, number] {
  const raw = hex.replace(/^#/, "");
  const full =
    raw.length === 3
      ? `${raw[0]}${raw[0]}${raw[1]}${raw[1]}${raw[2]}${raw[2]}`
      : raw;
  return [
    Number.parseInt(full.slice(0, 2), 16),
    Number.parseInt(full.slice(2, 4), 16),
    Number.parseInt(full.slice(4, 6), 16),
  ];
}

function relativeLuminance(hex: string): number {
  const [r, g, b] = parseHexRgb(hex);
  const lin = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function contrastRatio(a: string, b: string): number {
  const la = relativeLuminance(a);
  const lb = relativeLuminance(b);
  const [hi, lo] = la >= lb ? [la, lb] : [lb, la];
  return (hi + 0.05) / (lo + 0.05);
}

function themeTokenMap(selector: string): Map<string, string> {
  const tokens = readFileSync(
    new URL("../src/styles/tokens.css", import.meta.url),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const map = new Map<string, string>();
  for (const [, sel = "", body = ""] of tokens.matchAll(
    /([^{}]+)\{([^{}]*)\}/g,
  )) {
    if (sel.trim() !== selector) continue;
    for (const part of body.split(";")) {
      const i = part.indexOf(":");
      if (i < 0) continue;
      const k = part.slice(0, i).trim();
      const v = part.slice(i + 1).trim();
      if (k.startsWith("--")) map.set(k, v);
    }
  }
  return map;
}

test("俯瞰・相関図のトークンが全テーマ（ライト／セピア／ダーク）で WCAG コントラスト基準を満たす", () => {
  const selectors = [
    ":root",
    ':root[data-theme="sepia"]',
    ':root[data-theme="dark"]',
  ];
  for (const sel of selectors) {
    const map = themeTokenMap(sel);
    const ink = map.get("--ink") ?? "";
    const canvas = map.get("--panel-bg-2") ?? "";
    assert.ok(ink.startsWith("#") && canvas.startsWith("#"), sel);

    // ヒートマップ全段階（1〜4）上の文字（--ink）は 4.5:1 以上。
    for (const heat of ["--heat-1", "--heat-2", "--heat-3", "--heat-4"]) {
      const bg = map.get(heat) ?? "";
      const ratio = contrastRatio(ink, bg);
      assert.ok(
        ratio >= 4.5,
        `${sel} ${heat} (${bg}) 上の --ink (${ink}) は ${ratio.toFixed(2)}:1 (< 4.5)`,
      );
    }

    // 相関図エッジ線色（--text-2 / --ai / --text-3 / --accent）とチャート系列（--chart-1..6）は地に対して 3:1 以上。
    for (const fgKey of [
      "--text-2",
      "--ai",
      "--text-3",
      "--accent",
      "--chart-1",
      "--chart-2",
      "--chart-3",
      "--chart-4",
      "--chart-5",
      "--chart-6",
    ]) {
      const fg = map.get(fgKey) ?? "";
      const ratio = contrastRatio(fg, canvas);
      assert.ok(
        ratio >= 3.0,
        `${sel} ${fgKey} (${fg}) on --panel-bg-2 (${canvas}) は ${ratio.toFixed(2)}:1 (< 3.0)`,
      );
    }

    // 既読・未読AI状態トークンと選択中原因行メタ文字（T7-01・D106）は各テーマで 4.5:1 以上の文字コントラストを満たす。
    for (const [fgKey, bgKey] of [
      ["--reviewed-ink", "--reviewed-tint"],
      ["--unread-ai-ink", "--unread-ai-tint"],
      ["--text-2", "--accent-weak"],
    ] as const) {
      const fg = map.get(fgKey) ?? "";
      const bg = map.get(bgKey) ?? "";
      assert.ok(fg.startsWith("#") && bg.startsWith("#"), `${sel} ${fgKey}`);
      const ratio = contrastRatio(fg, bg);
      assert.ok(
        ratio >= 4.5,
        `${sel} ${fgKey} (${fg}) on ${bgKey} (${bg}) は ${ratio.toFixed(2)}:1 (< 4.5)`,
      );
    }
  }
});
