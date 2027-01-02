#!/usr/bin/env node
// 1秒未満・純粋静的な「逃げられない構造ラチェットゲート」（T8-02 / D107）。
// - cargo を呼ばず Node 24 標準 API のみで動作し、macOS / Windows 両対応。
// - 1 パス字句スキャナ（scripts/lib/lex.mjs）でコメント・文字列・JSX・#[cfg(test)] を正確に分離。
// - 常時ゼロ不変条件（raw_invoke_outside_api / check_map_uncovered_cross_refs / arch_map_stale）は
//   arch-ratchet.toml の書き換えでも緩和できない固定上限 0 として強制する。

import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import {
  DEFAULT_ROOT,
  extractTauriCommands,
  generateArchMap,
  walkFiles,
} from "./gen-arch-map.mjs";
import {
  findMatchingDelimiter,
  isDirectRun,
  maskRust,
  maskTs,
  stripCfgTestItems,
} from "./lib/lex.mjs";

/** arch-ratchet.toml での引き上げを一切許さない常時ゼロ不変条件。 */
const IMMUTABLE_ZERO_KEYS = new Set([
  "raw_invoke_outside_api",
  "check_map_uncovered_cross_refs",
  "arch_map_stale",
  "unauthorized_lang_internal_refs",
]);

/** 簡易 TOML パース（`[limits]` 配下の `key = int` のみ読む。外部依存ゼロ）。 */
export function parseRatchetToml(text) {
  const limits = {};
  let section = "";
  for (const line of text.split(/\r?\n/)) {
    const clean = line.replace(/#.*$/, "").trim();
    if (!clean) continue;
    const sec = clean.match(/^\[([^\]]+)\]$/);
    if (sec) {
      section = sec[1].trim();
      continue;
    }
    if (section === "limits") {
      const kv = clean.match(/^([a-z0-9_]+)\s*=\s*(\d+)$/);
      if (kv) {
        limits[kv[1]] = Number.parseInt(kv[2], 10);
      }
    }
  }
  return limits;
}

/** 簡易 glob マッチャー（`**`, `*`, `?` 対応。POSIX パス前提）。 */
export function matchGlob(pattern, target) {
  const normPattern = pattern.replace(/\\/g, "/");
  const normTarget = target.replace(/\\/g, "/");
  let re = "^";
  for (let i = 0; i < normPattern.length; i += 1) {
    const ch = normPattern[i];
    if (ch === "*" && normPattern[i + 1] === "*") {
      if (normPattern[i + 2] === "/") {
        re += "(?:.*/)?";
        i += 2;
      } else {
        re += ".*";
        i += 1;
      }
    } else if (ch === "*") {
      re += "[^/]*";
    } else if (ch === "?") {
      re += "[^/]";
    } else if ("\\^$+?.()|[]{}".includes(ch)) {
      re += `\\${ch}`;
    } else {
      re += ch;
    }
  }
  re += "$";
  return new RegExp(re).test(normTarget);
}

/**
 * 1. `app/src/core/api.ts` 以外での生 Tauri `invoke` 利用数。
 * - `import type { InvokeArgs } from "@tauri-apps/api/core"` のような型専用 import は許可。
 * - 値 import、動的 `import("@tauri-apps/api/core")`、`__TAURI_INTERNALS__`、
 *   ネスト／複数行ジェネリクスを含む `invoke<...>(...)` をすべて検出する。
 */
function measureRawInvokeOutsideApi(rootDir) {
  const files = walkFiles(rootDir, "app/src", [".ts", ".tsx"]);
  const hits = [];
  for (const rel of files) {
    if (rel === "app/src/core/api.ts") continue;
    const raw = readFileSync(path.join(rootDir, rel), "utf8");
    const isTsx = rel.endsWith(".tsx");
    // 文字列は残しコメントだけ除去（import 先文字列を読むため）。
    const noComments = maskTs(raw, { maskStrings: false, isTsx });
    // 文字列もマスクした版（invoke() 呼び出しや __TAURI_INTERNALS__ を文字列誤爆なしに検出）。
    const codeOnly = maskTs(raw, { maskStrings: true, isTsx });

    let fileHits = 0;

    // (a) 値 import: `import ... from "@tauri-apps/api/core"`（`import type` のみ除外）
    for (const m of noComments.matchAll(
      /\bimport\s+(?!type\b)([\s\S]*?)\bfrom\s*["']@tauri-apps\/api\/core["']/g,
    )) {
      const clause = m[1];
      // `{ type Foo, type Bar }` のように全指定子が type-only の場合だけ除外。
      const braced = clause.match(/^\{([\s\S]*)\}$/);
      if (braced) {
        const specs = braced[1]
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean);
        if (specs.length > 0 && specs.every((s) => /^type\s+/.test(s))) {
          continue;
        }
      }
      fileHits += 1;
    }

    // (b) 動的 import("@tauri-apps/api/core")
    fileHits += [
      ...noComments.matchAll(
        /\bimport\s*\(\s*["']@tauri-apps\/api\/core["']\s*\)/g,
      ),
    ].length;

    // (c) `__TAURI_INTERNALS__` の直接参照
    fileHits += [...codeOnly.matchAll(/\b__TAURI_INTERNALS__\b/g)].length;

    // (d) 直接 `invoke(` / `invoke<...>( `（ネスト・複数行ジェネリクス対応）
    for (const m of codeOnly.matchAll(/(?<![.\w$])invoke\b/g)) {
      let pos = m.index + m[0].length;
      while (pos < codeOnly.length && /\s/.test(codeOnly[pos])) pos += 1;
      if (codeOnly[pos] === "<") {
        const closeAngle = findMatchingDelimiter(codeOnly, pos, "<", ">");
        if (closeAngle < 0) continue;
        pos = closeAngle + 1;
        while (pos < codeOnly.length && /\s/.test(codeOnly[pos])) pos += 1;
      }
      if (codeOnly[pos] === "(") {
        fileHits += 1;
      }
    }

    if (fileHits > 0) {
      hits.push({ file: rel, count: fileHits });
    }
  }
  return {
    value: hits.reduce((acc, h) => acc + h.count, 0),
    details: hits.map((h) => `${h.file} (${h.count})`),
  };
}

/**
 * 2. `workspace` から `ai` 実行層への参照数。
 * `crate::ai::`, `use crate::ai;`, `use crate::{..., ai}`, `super::ai`, `scn_ai`, 短縮 `ai::` をすべて検出。
 */
function measureWorkspaceToAiRefs(rootDir) {
  const candidateFiles = walkFiles(rootDir, "crates/scn-workspace/src", [
    ".rs",
  ]);
  let count = 0;
  const details = [];
  for (const rel of candidateFiles) {
    const src = stripCfgTestItems(
      readFileSync(path.join(rootDir, rel), "utf8"),
      {
        maskStrings: true,
      },
    );
    const hits = [
      // crate::ai / super::ai / super::super::ai（:: の有無を問わず `use crate::ai;` も捕捉）
      ...src.matchAll(/\b(?:crate|super(?:\s*::\s*super)*)\s*::\s*ai\b/g),
      // use crate::{..., ai, ...} グループインポート内の ai
      ...src.matchAll(
        /\buse\s+(?:crate|super(?:\s*::\s*super)*)\s*::\s*\{[^}]*\bai\b[^}]*\}/g,
      ),
      // 独立クレート名 scn_ai
      ...src.matchAll(/\bscn_ai\b/g),
      // 短縮された `ai::`（直前が `::` でないもの。二重計上を防止）
      ...src.matchAll(/(?<!::\s*)(?<!::)\bai\s*::/g),
    ];
    if (hits.length > 0) {
      count += hits.length;
      details.push(`${rel} (${hits.length})`);
    }
  }
  return { value: count, details };
}

/**
 * 3. `impl Workspace` 全体（全ファイル横断・修飾パス・ローカル別名 `use ... Workspace as Ws`・
 * `where` 句・ジェネリクス・`pub const/async/unsafe fn`・属性同行 `#[inline] pub fn` 対応）の公開メソッド総数。
 * `workspace/mod.rs` の正当な子モジュール（`mod <name>;` 宣言由来、外部 `#[path]` 除く）の `pub(super)` のみ
 * モジュール内部限定として除外する。
 */
function measureWorkspacePubMethods(rootDir) {
  const files = walkFiles(rootDir, "crates/scn-workspace/src", [".rs"]);

  // `workspace/mod.rs` が宣言している正当な子モジュールファイル一覧を実コードから抽出する。
  const workspaceModPath = "crates/scn-workspace/src/workspace/mod.rs";
  const validWorkspaceChildren = new Set();
  if (existsSync(path.join(rootDir, workspaceModPath))) {
    const modSrc = stripCfgTestItems(
      readFileSync(path.join(rootDir, workspaceModPath), "utf8"),
      { maskStrings: false },
    );
    for (const mm of modSrc.matchAll(/\bmod\s+([A-Za-z_]\w*)\s*;/g)) {
      const name = mm[1];
      validWorkspaceChildren.add(
        `crates/scn-workspace/src/workspace/${name}.rs`,
      );
      validWorkspaceChildren.add(
        `crates/scn-workspace/src/workspace/${name}/mod.rs`,
      );
    }
  }
  // `workspace/mod.rs` 以外のファイルから `#[path = "..."]` でマウントされたファイルは子モジュール扱いしない。
  const externallyMounted = new Set();
  for (const rel of files) {
    if (rel === workspaceModPath) continue;
    const rawNoComments = maskRust(
      readFileSync(path.join(rootDir, rel), "utf8"),
      { maskStrings: false },
    );
    for (const pm of rawNoComments.matchAll(
      /#\s*\[\s*path\s*=\s*(?:r#*"([^"]+)"#*|"([^"]+)")\s*\]/g,
    )) {
      const lit = (pm[1] || pm[2]).replace(/\\/g, "/");
      const resolved = path
        .relative(
          rootDir,
          path.resolve(path.dirname(path.join(rootDir, rel)), lit),
        )
        .replace(/\\/g, "/");
      externallyMounted.add(resolved);
    }
  }

  let total = 0;
  const details = [];
  for (const rel of files) {
    const src = stripCfgTestItems(
      readFileSync(path.join(rootDir, rel), "utf8"),
      {
        maskStrings: true,
      },
    );
    // ローカル型別名（`use ...::Workspace as Ws;` / `type Ws = ...Workspace;`）を収集して回避を防ぐ。
    const wsNames = new Set(["Workspace"]);
    for (const am of src.matchAll(/\bWorkspace\s+as\s+([A-Za-z_]\w*)\b/g)) {
      wsNames.add(am[1]);
    }
    for (const tm of src.matchAll(
      /\btype\s+([A-Za-z_]\w*)\s*=\s*(?:[A-Za-z_]\w*\s*::\s*)*Workspace\b/g,
    )) {
      wsNames.add(tm[1]);
    }
    const nameGroup = [...wsNames].join("|");
    // `impl Workspace {`, `impl crate::workspace::Workspace {`, `impl<> Ws where ... {` を捕捉（トレイト実装 `impl Foo for Workspace` は除外）。
    const implRe = new RegExp(
      `\\bimpl(?:\\s*<[^>]*>)?\\s+(?:[A-Za-z_]\\w*\\s*::\\s*)*(?:${nameGroup})(?:\\s*<[^>]*>)?(?:\\s+where\\b[^{]*)?\\s*\\{`,
      "g",
    );
    let fileCount = 0;
    for (const m of src.matchAll(implRe)) {
      const openBrace = m.index + m[0].length - 1;
      const closeBrace = findMatchingDelimiter(src, openBrace, "{", "}");
      if (closeBrace < 0) continue;
      const block = src.slice(openBrace + 1, closeBrace);
      // トップレベル深さ 0 に現れる `pub ... fn` のみを数える（ネストしたローカル fn を除外しつつ `#[inline] pub const fn` を捕捉）。
      let depth = 0;
      let i = 0;
      while (i < block.length) {
        const ch = block[i];
        if (ch === "{") {
          depth += 1;
          i += 1;
          continue;
        }
        if (ch === "}") {
          depth -= 1;
          i += 1;
          continue;
        }
        if (
          depth === 0 &&
          ch === "p" &&
          (i === 0 || !/[A-Za-z0-9_]/.test(block[i - 1]))
        ) {
          const slice = block.slice(i);
          const fnMatch = slice.match(
            /^pub(?:\s*\(([^)]*)\))?\s+(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+)?fn\s+\w+/,
          );
          if (fnMatch) {
            const vis = (fnMatch[1] ?? "").trim();
            const isWorkspaceChild =
              validWorkspaceChildren.has(rel) && !externallyMounted.has(rel);
            const isInternalOnly =
              vis === "self" || (vis === "super" && isWorkspaceChild);
            if (!isInternalOnly) {
              fileCount += 1;
            }
            i += fnMatch[0].length;
            continue;
          }
        }
        i += 1;
      }
    }
    if (fileCount > 0) {
      total += fileCount;
      details.push(`${rel} (${fileCount})`);
    }
  }
  return { value: total, details };
}

/**
 * 4. `app/src-tauri/src` 内の全ロック取得（`locked(`・`.lock(`・`.try_lock(`、変数名非依存・改行許容）。
 * `state.rs` のヘルパ関数定義 `fn locked<T>` 内の 1 箇所のみ除外する。
 */
function measureTauriDirectStateLocks(rootDir) {
  const files = walkFiles(rootDir, "app/src-tauri/src", [".rs"]);
  let total = 0;
  const details = [];
  for (const rel of files) {
    const src = stripCfgTestItems(
      readFileSync(path.join(rootDir, rel), "utf8"),
      {
        maskStrings: true,
      },
    );
    // `pub(crate) fn locked<...>(...) { ... }` 定義そのものを 1 回だけ取り除いて数える。
    const withoutHelperDef = src.replace(
      /\bfn\s+locked\s*<[\s\S]*?\{[\s\S]*?\}/,
      (m) => " ".repeat(m.length),
    );
    const lockedCalls = [
      ...withoutHelperDef.matchAll(/(?<![.\w])locked\s*\(/g),
    ];
    const methodLocks = [
      ...withoutHelperDef.matchAll(/\.\s*(?:try_)?lock\s*\(/g),
    ];
    const count = lockedCalls.length + methodLocks.length;
    if (count > 0) {
      total += count;
      details.push(`${rel} (${count})`);
    }
  }
  return { value: total, details };
}

/**
 * 5. `app/src-tauri/src` 全体から `struct AppState` を探索し、
 * `Mutex<` / `std::sync::Mutex<` / `Arc<Mutex<` / `RwLock<` フィールド数を計測する。
 */
function measureAppStateRawMutexes(rootDir) {
  const files = walkFiles(rootDir, "app/src-tauri/src", [".rs"]);
  const fields = [];
  for (const rel of files) {
    const src = stripCfgTestItems(
      readFileSync(path.join(rootDir, rel), "utf8"),
      {
        maskStrings: true,
      },
    );
    const m = src.match(/\bstruct\s+AppState\b[^{]*\{/);
    if (!m) continue;
    const openBrace = m.index + m[0].length - 1;
    const closeBrace = findMatchingDelimiter(src, openBrace, "{", "}");
    if (closeBrace < 0) continue;
    const body = src.slice(openBrace + 1, closeBrace);
    // カンマ区切りのフィールド定義を波括弧/山括弧深さ 0 で分割する。
    let depth = 0;
    let cur = "";
    const parts = [];
    for (const ch of body) {
      if (ch === "<" || ch === "(" || ch === "[" || ch === "{") depth += 1;
      else if (ch === ">" || ch === ")" || ch === "]" || ch === "}") depth -= 1;
      if (ch === "," && depth === 0) {
        parts.push(cur);
        cur = "";
      } else {
        cur += ch;
      }
    }
    if (cur.trim()) parts.push(cur);
    for (const part of parts) {
      const fMatch = part.match(/\b(\w+)\s*:\s*([\s\S]+)$/);
      if (!fMatch) continue;
      if (/(?:^|::|<|\s)(?:Mutex|RwLock)\s*</.test(fMatch[2])) {
        fields.push(fMatch[1]);
      }
    }
  }
  return { value: fields.length, details: fields };
}

/** 6. `app/src-tauri/src` 内の `json!(...)` / `json!{...}` / `json![...]` 箇所数（テスト・文字列・コメント除く）。 */
function measureTauriRawJsonMacros(rootDir) {
  const files = walkFiles(rootDir, "app/src-tauri/src", [".rs"]);
  let total = 0;
  const details = [];
  for (const rel of files) {
    const src = stripCfgTestItems(
      readFileSync(path.join(rootDir, rel), "utf8"),
      {
        maskStrings: true,
      },
    );
    const hits = [...src.matchAll(/\bjson!\s*[([{]/g)];
    if (hits.length > 0) {
      total += hits.length;
      details.push(`${rel} (${hits.length})`);
    }
  }
  return { value: total, details };
}

/** 7. `#[tauri::command]` のうち `Response` を返すコマンド数。 */
function measureTauriRawResponseCommands(rootDir) {
  const cmds = extractTauriCommands(rootDir).filter((c) => c.returnsResponse);
  return {
    value: cmds.length,
    details: cmds.slice(0, 10).map((c) => `${c.file}:${c.name}`),
  };
}

/**
 * 8. Rust（`include_str!`・`include_bytes!`・`CARGO_MANIFEST_DIR`＋`.join("../...")`）および
 * TS テスト（`new URL`・`readFileSync`）のクロスディレクトリ参照が `scripts/check-map.json` に網羅されているか。
 */
function measureCheckMapUncoveredCrossRefs(rootDir) {
  const mapPath = path.join(rootDir, "scripts/check-map.json");
  if (!existsSync(mapPath)) {
    return { value: 1, details: ["scripts/check-map.json が存在しません"] };
  }
  const cfg = JSON.parse(readFileSync(mapPath, "utf8"));
  const allFallback = cfg.full_fallback_patterns || [];
  const rules = cfg.rules || [];

  const routeTarget = (relPath) => {
    const norm = relPath.replace(/\\/g, "/");
    if (allFallback.some((pat) => matchGlob(pat, norm))) {
      return { full: true, rust: new Set(), fe: new Set() };
    }
    const rust = new Set();
    const fe = new Set();
    for (const r of rules) {
      if ((r.match || []).some((pat) => matchGlob(pat, norm))) {
        for (const c of r.rust_crates || []) rust.add(c);
        for (const p of r.frontend_pkgs || []) fe.add(p);
        break;
      }
    }
    return { full: false, rust, fe };
  };

  const uncovered = [];

  const rustFiles = [
    ...walkFiles(rootDir, "crates", [".rs"]),
    ...walkFiles(rootDir, "app/src-tauri/src", [".rs"]),
  ];
  for (const rel of rustFiles) {
    // 文字列は残しつつコメントのみマスクする。
    const src = maskRust(readFileSync(path.join(rootDir, rel), "utf8"), {
      maskStrings: false,
    });
    const crateDir = rel.startsWith("crates/")
      ? rel.split("/").slice(0, 2).join("/")
      : "app/src-tauri";
    const crateName = rel.startsWith("crates/") ? rel.split("/")[1] : "scn-app";

    // (a) include_str! / include_bytes!（通常文字列・生文字列 r#"..."# 対応）
    const incRe =
      /\binclude_(?:str|bytes)!\s*\(\s*(?:r#*"([^"]+)"#*|"([^"]+)")\s*\)/g;
    for (const m of src.matchAll(incRe)) {
      const lit = (m[1] || m[2]).replace(/\\/g, "/");
      const targetAbs = path.resolve(
        path.dirname(path.join(rootDir, rel)),
        lit,
      );
      const targetRel = path.relative(rootDir, targetAbs).replace(/\\/g, "/");
      if (targetRel.startsWith("..") || targetRel.startsWith(`${crateDir}/`))
        continue;
      const routed = routeTarget(targetRel);
      if (!routed.full && !routed.rust.has(crateName)) {
        uncovered.push(
          `${rel} -> ${targetRel}（check-map で ${crateName} が対象外）`,
        );
      }
    }

    // (b) CARGO_MANIFEST_DIR 基準の連鎖 `.join("...")` 参照（`.join("../..").join("samples/...")` 等も解決）
    let usesRepoRoot = false;
    const manifestRe = /CARGO_MANIFEST_DIR"\s*\)/g;
    for (const m of src.matchAll(manifestRe)) {
      let cursor = m.index + m[0].length;
      const segs = [];
      // 直後に続く `.join("...")` 連鎖を最大 4 段まで読み取る。
      for (let step = 0; step < 4; step += 1) {
        const tail = src.slice(cursor, cursor + 120);
        const jm = tail.match(
          /^(?:\s*\))?\s*\.join\s*\(\s*(?:r#*"([^"]+)"#*|"([^"]+)")\s*\)/,
        );
        if (!jm) break;
        segs.push((jm[1] || jm[2]).replace(/\\/g, "/"));
        cursor += jm[0].length;
      }
      if (segs.length === 0 || !segs.some((s) => s.includes(".."))) {
        // ローカル変数へ `CARGO_MANIFEST_DIR` を束縛して後から `.join("../..")` する形式にも対応する。
        usesRepoRoot = true;
        continue;
      }
      const targetAbs = path.resolve(path.join(rootDir, crateDir), ...segs);
      let targetRel = path.relative(rootDir, targetAbs).replace(/\\/g, "/");
      if (!targetRel) {
        // `PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")` がリポジトリルート自体を返すヘルパ。
        usesRepoRoot = true;
        continue;
      }
      if (targetRel.startsWith("..") || targetRel.startsWith(`${crateDir}/`)) {
        continue;
      }
      if (!path.extname(targetRel)) targetRel = `${targetRel}/_sample.scn`;
      const routed = routeTarget(targetRel);
      if (!routed.full && !routed.rust.has(crateName)) {
        uncovered.push(
          `${rel} -> ${targetRel}（check-map で ${crateName} が対象外）`,
        );
      }
    }

    // (b2) `CARGO_MANIFEST_DIR` でルートを解決するファイル内の `.join("crates/...")` / `.join("docs/...")` / `.join("samples/...")`
    if (usesRepoRoot) {
      const rootJoinRe =
        /\.join\s*\(\s*(?:r#*"((?:crates|docs|samples|packages|app)\/[^"]+)"#*|"((?:crates|docs|samples|packages|app)\/[^"]+)")\s*\)/g;
      for (const m of src.matchAll(rootJoinRe)) {
        let targetRel = (m[1] || m[2]).replace(/\\/g, "/").replace(/\/+$/, "");
        if (!targetRel || targetRel.startsWith(`${crateDir}/`)) continue;
        if (!path.extname(targetRel)) targetRel = `${targetRel}/_sample.scn`;
        const routed = routeTarget(targetRel);
        if (!routed.full && !routed.rust.has(crateName)) {
          uncovered.push(
            `${rel} -> ${targetRel}（check-map で ${crateName} が対象外）`,
          );
        }
      }
    }

    // (c) `#[path = "..."]` による他クレート・他ディレクトリのモジュール直接取り込み
    const pathAttrRe = /#\s*\[\s*path\s*=\s*(?:r#*"([^"]+)"#*|"([^"]+)")\s*\]/g;
    for (const m of src.matchAll(pathAttrRe)) {
      const lit = (m[1] || m[2]).replace(/\\/g, "/");
      const targetAbs = path.resolve(
        path.dirname(path.join(rootDir, rel)),
        lit,
      );
      const targetRel = path.relative(rootDir, targetAbs).replace(/\\/g, "/");
      if (
        !targetRel ||
        targetRel.startsWith("..") ||
        targetRel.startsWith(`${crateDir}/`)
      ) {
        continue;
      }
      const routed = routeTarget(targetRel);
      if (!routed.full && !routed.rust.has(crateName)) {
        uncovered.push(
          `${rel} -> ${targetRel}（check-map で ${crateName} が対象外）`,
        );
      }
    }
  }

  // TS テストのクロス参照（`new URL(...)` / `readFileSync(...)` 呼び出しに限定して誤爆を防ぐ）
  const tsTestFiles = [
    ...walkFiles(rootDir, "app/test", [".ts"]),
    ...walkFiles(rootDir, "packages", [".ts"]).filter((f) =>
      f.includes("/test/"),
    ),
  ];
  for (const rel of tsTestFiles) {
    const src = maskTs(readFileSync(path.join(rootDir, rel), "utf8"), {
      maskStrings: false,
      isTsx: false,
    });
    const pkgName = rel.startsWith("app/") ? "app" : rel.split("/")[1];
    const pkgRoot = rel.startsWith("app/") ? "app" : `packages/${pkgName}`;

    // スナップショット読込関数内の文字列およびテンプレート接頭辞（例：`"preview__..."` や `` `route__${name}` ``）を実コードから抽出する。
    const snapPrefixes = [
      ...src.matchAll(/["'`]([a-z0-9_]+__)(?:[a-z0-9_]*["'`]|\$\{)/g),
    ].map((x) => x[1]);

    const refRe =
      /(?:new\s+URL|readFileSync)\s*\(\s*["'`](\.\.\/[^"'`${}]+)(?:["'`]|\$\{)/g;
    for (const m of src.matchAll(refRe)) {
      const rawTarget = m[1].replace(/\\/g, "/");
      const baseDir = m[0].startsWith("new")
        ? path.dirname(path.join(rootDir, rel))
        : path.join(rootDir, pkgRoot);
      const targetAbs = path.resolve(baseDir, rawTarget);
      const baseRel = path.relative(rootDir, targetAbs).replace(/\\/g, "/");
      if (baseRel.startsWith("..") || baseRel.startsWith(`${pkgRoot}/`))
        continue;

      const targetsToCheck = [];
      if (m[0].endsWith("${") && baseRel.includes("snapshots")) {
        if (snapPrefixes.length > 0) {
          for (const pref of new Set(snapPrefixes)) {
            targetsToCheck.push(
              `${baseRel}/${pref}sample.snap`.replace(/\/+/g, "/"),
            );
          }
        } else {
          targetsToCheck.push(
            `${baseRel}/__unknown__.snap`.replace(/\/+/g, "/"),
          );
        }
      } else if (rawTarget.endsWith("/")) {
        targetsToCheck.push(`${baseRel}/_sample.scn`.replace(/\/+/g, "/"));
      } else {
        targetsToCheck.push(baseRel);
      }

      for (const targetRel of targetsToCheck) {
        const routed = routeTarget(targetRel);
        if (!routed.full && !routed.fe.has(pkgName)) {
          uncovered.push(
            `${rel} -> ${targetRel}（check-map で ${pkgName} が対象外）`,
          );
        }
      }
    }
  }

  return { value: uncovered.length, details: uncovered };
}

/** 9. ライブ地図（docs/generated/arch-map.md）の鮮度一致。 */
function measureArchMapStale(rootDir) {
  const mapPath = path.join(rootDir, "docs/generated/arch-map.md");
  if (!existsSync(mapPath)) {
    return { value: 1, details: ["docs/generated/arch-map.md が未生成"] };
  }
  const expected = generateArchMap(rootDir);
  const actual = readFileSync(mapPath, "utf8").replace(/\r\n/g, "\n");
  if (expected !== actual) {
    return {
      value: 1,
      details: [
        "docs/generated/arch-map.md が最新と不一致（`node scripts/gen-arch-map.mjs` を実行）",
      ],
    };
  }
  return { value: 0, details: [] };
}

/**
 * 10. 許可外クレートからの `scn_lang::internal` / `scn_lang::line` / `scn_lang::sema` 直接参照数（T8-12 / D107）。
 * 姉妹コアクレート（`scn-workspace`・`scn-ai`・`scn-ext`）以外からの利用を常時ゼロで禁止する。
 */
const ALLOWED_LANG_INTERNAL_CRATES = new Set([
  "scn-lang",
  "scn-workspace",
  "scn-ai",
  "scn-ext",
]);

function measureUnauthorizedLangInternalRefs(rootDir) {
  const rustFiles = [
    ...walkFiles(rootDir, "crates", [".rs"]).filter((f) => f.includes("/src/")),
    ...walkFiles(rootDir, "app/src-tauri/src", [".rs"]),
  ];
  let total = 0;
  const details = [];
  for (const rel of rustFiles) {
    const crateName = rel.startsWith("crates/") ? rel.split("/")[1] : "scn-app";
    if (ALLOWED_LANG_INTERNAL_CRATES.has(crateName)) continue;
    const src = stripCfgTestItems(
      readFileSync(path.join(rootDir, rel), "utf8"),
      { maskStrings: true },
    );
    const hits = [
      ...src.matchAll(/\bscn_lang\s*::\s*(?:internal|line|sema)\b/g),
      ...src.matchAll(
        /\buse\s+scn_lang\s*::\s*\{[^}]*\b(?:internal|line|sema)\b[^}]*\}/g,
      ),
    ];
    if (hits.length > 0) {
      total += hits.length;
      details.push(`${rel} (${hits.length})`);
    }
  }
  return { value: total, details };
}

/** 観察警告（ハード失敗させない）：巨大ファイル行数と関数単位 useState 過多。 */
function collectObservations(rootDir) {
  const warnings = [];
  const codeFiles = [
    ...walkFiles(rootDir, "crates", [".rs"]).filter(
      (f) => !f.includes("/tests/"),
    ),
    ...walkFiles(rootDir, "app/src-tauri/src", [".rs"]),
    ...walkFiles(rootDir, "app/src", [".ts", ".tsx", ".css"]),
  ];
  for (const rel of codeFiles) {
    const text = readFileSync(path.join(rootDir, rel), "utf8");
    const lineCount = text.split(/\r?\n/).length;
    if (lineCount > 1500) {
      warnings.push(`巨大ファイル観察：${rel}（${lineCount} 行）`);
    }
    if (rel.endsWith(".ts") || rel.endsWith(".tsx")) {
      const masked = maskTs(text, {
        maskStrings: true,
        isTsx: rel.endsWith(".tsx"),
      });
      // コンポーネント／カスタムフック単位で useState を集計（ネスト・複数行ジェネリクス対応）。
      const fnRe =
        /\b(?:export\s+)?function\s+([A-Za-z_]\w*)\s*(?:<[^>]*>)?\s*\(/g;
      for (const fm of masked.matchAll(fnRe)) {
        const name = fm[1];
        const parenClose = findMatchingDelimiter(
          masked,
          fm.index + fm[0].length - 1,
          "(",
          ")",
        );
        if (parenClose < 0) continue;
        const braceOpen = masked.indexOf("{", parenClose);
        if (braceOpen < 0) continue;
        const braceClose = findMatchingDelimiter(masked, braceOpen, "{", "}");
        if (braceClose < 0) continue;
        const fnBody = masked.slice(braceOpen + 1, braceClose);
        const states = [...fnBody.matchAll(/\buseState\s*(?:<|\()/g)].length;
        if (states > 15) {
          warnings.push(`useState 過多観察：${rel}#${name}（${states} 個）`);
        }
      }
    }
  }
  return warnings;
}

/** PR のベース比較時（`--base-ratchet <git-ref>`）に上限引き上げを検出する。 */
export function checkRatchetNoIncrease(currentLimits, baseLimits) {
  const errors = [];
  for (const [key, baseVal] of Object.entries(baseLimits)) {
    const curVal = currentLimits[key];
    if (typeof curVal !== "number") {
      errors.push(
        `arch-ratchet.toml から既存キー \`${key}\` が削除されています`,
      );
    } else if (curVal > baseVal) {
      errors.push(
        `arch-ratchet.toml の上限引き上げ禁止：\`${key}\` ${baseVal} -> ${curVal}`,
      );
    }
  }
  return errors;
}

export function runArchCheck(rootDir = DEFAULT_ROOT, opts = {}) {
  const ratchetPath = path.join(rootDir, "arch-ratchet.toml");
  if (!existsSync(ratchetPath)) {
    return {
      ok: false,
      errors: ["arch-ratchet.toml が見つかりません"],
      notices: [],
      metrics: {},
      limits: {},
      observations: [],
    };
  }
  const limits = parseRatchetToml(readFileSync(ratchetPath, "utf8"));

  const metrics = {
    raw_invoke_outside_api: measureRawInvokeOutsideApi(rootDir),
    workspace_to_ai_refs: measureWorkspaceToAiRefs(rootDir),
    workspace_pub_methods: measureWorkspacePubMethods(rootDir),
    tauri_direct_state_locks: measureTauriDirectStateLocks(rootDir),
    tauri_appstate_raw_mutexes: measureAppStateRawMutexes(rootDir),
    tauri_raw_json_macros: measureTauriRawJsonMacros(rootDir),
    tauri_raw_response_commands: measureTauriRawResponseCommands(rootDir),
    check_map_uncovered_cross_refs: measureCheckMapUncoveredCrossRefs(rootDir),
    arch_map_stale: opts.skipArchMap
      ? { value: 0, details: [] }
      : measureArchMapStale(rootDir),
    unauthorized_lang_internal_refs:
      measureUnauthorizedLangInternalRefs(rootDir),
  };

  const errors = [];
  const notices = [];
  for (const [key, m] of Object.entries(metrics)) {
    if (!(key in limits)) {
      errors.push(
        `arch-ratchet.toml に必須キー \`${key}\` が定義されていません（現在値=${m.value}）`,
      );
      continue;
    }
    const effectiveLimit = IMMUTABLE_ZERO_KEYS.has(key) ? 0 : limits[key];
    if (IMMUTABLE_ZERO_KEYS.has(key) && limits[key] !== 0) {
      errors.push(
        `常時ゼロ不変条件 \`${key}\` の上限は 0 固定です（arch-ratchet.toml に ${limits[key]} が書かれています）`,
      );
    }
    if (m.value > effectiveLimit) {
      const detailText =
        m.details.length > 0 ? ` [${m.details.slice(0, 6).join(", ")}]` : "";
      errors.push(
        `構造ラチェット違反：\`${key}\` 現在値=${m.value} > 上限=${effectiveLimit}${detailText}`,
      );
    } else if (m.value < effectiveLimit) {
      notices.push(
        `ラチェット引き下げ可能：\`${key}\` 現在値=${m.value} < 上限=${effectiveLimit}（arch-ratchet.toml を ${m.value} へ引き下げてください）`,
      );
    }
  }

  if (opts.baseRatchetRef) {
    const show = spawnSync(
      "git",
      ["show", `${opts.baseRatchetRef}:arch-ratchet.toml`],
      {
        cwd: rootDir,
        encoding: "utf8",
      },
    );
    if (show.status !== 0 || !show.stdout) {
      errors.push(
        `--base-ratchet "${opts.baseRatchetRef}" からベース arch-ratchet.toml を読み込めませんでした（${(show.stderr || "").trim() || `exit ${show.status}`}）`,
      );
    } else {
      const baseLimits = parseRatchetToml(show.stdout);
      if (Object.keys(baseLimits).length === 0) {
        errors.push(
          `--base-ratchet "${opts.baseRatchetRef}" の arch-ratchet.toml に有効な [limits] がありません`,
        );
      } else {
        errors.push(...checkRatchetNoIncrease(limits, baseLimits));
      }
    }
  }

  const observations = opts.report ? collectObservations(rootDir) : [];
  return {
    ok: errors.length === 0,
    errors,
    notices,
    metrics,
    limits,
    observations,
  };
}

function main() {
  const args = process.argv.slice(2);
  const report = args.includes("--report");
  const rootIdx = args.indexOf("--root");
  const rootDir =
    rootIdx >= 0 && args[rootIdx + 1]
      ? path.resolve(args[rootIdx + 1])
      : DEFAULT_ROOT;
  const baseIdx = args.indexOf("--base-ratchet");
  const baseRatchetRef =
    baseIdx >= 0 && args[baseIdx + 1] ? args[baseIdx + 1] : null;

  const t0 = performance.now();
  const res = runArchCheck(rootDir, { report, baseRatchetRef });
  const elapsedMs = Math.round(performance.now() - t0);

  if (report) {
    console.log("=== 構造ラチェット実測レポート ===");
    for (const [key, m] of Object.entries(res.metrics)) {
      const limit = res.limits[key];
      const headroom = typeof limit === "number" ? limit - m.value : "?";
      const status =
        typeof limit === "number" && m.value <= limit ? "OK" : "NG";
      console.log(
        `  [${status}] ${key.padEnd(32)} 現在=${String(m.value).padStart(4)} / 上限=${String(limit).padStart(4)}（余白=${headroom}）`,
      );
    }
    if (res.observations.length > 0) {
      console.log(
        `\n=== 観察警告（ビルド非阻害：${res.observations.length} 件）===`,
      );
      for (const w of res.observations) {
        console.log(`  - ${w}`);
      }
    }
  }

  for (const n of res.notices) {
    console.warn(`NOTICE: ${n}`);
  }

  if (!res.ok) {
    for (const e of res.errors) {
      console.error(`ERROR: ${e}`);
    }
    console.error(`構造ゲートに失敗しました（${elapsedMs}ms）。`);
    process.exit(1);
  }
  console.log(
    `構造ゲート OK（全 ${Object.keys(res.metrics).length} 指標合格・${elapsedMs}ms）`,
  );
}

if (isDirectRun(import.meta.url)) {
  main();
}
