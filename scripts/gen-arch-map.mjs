#!/usr/bin/env node
// コードベースから構造的に安定したアーキテクチャ地図（docs/generated/arch-map.md）を自動生成する（T8-03 / D107）。
// 行数や動的ラチェット残高のように通常コミットで毎回揺れる数値は含めず、
// クレート依存・Tauri コマンド一覧とガード状況・構造ゲート項目だけをコードポイント順で安定出力する。

import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  cmpAscii,
  findMatchingDelimiter,
  isDirectRun,
  stripCfgTestItems,
} from "./lib/lex.mjs";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const DEFAULT_ROOT = path.resolve(__dirname, "..");

/** 再帰的にファイルを集める（POSIX 相対パス、コードポイント順でソート済み）。 */
export function walkFiles(rootDir, relDir, exts) {
  const start = path.join(rootDir, relDir);
  if (!existsSync(start)) return [];
  const results = [];
  const skipDirs = new Set([
    "node_modules",
    "target",
    "dist",
    "out",
    ".git",
    ".vscode-test",
    "snapshots",
  ]);
  const visit = (absDir, relPrefix) => {
    const entries = readdirSync(absDir, { withFileTypes: true }).sort((a, b) =>
      cmpAscii(a.name, b.name),
    );
    for (const entry of entries) {
      if (entry.isDirectory()) {
        if (!skipDirs.has(entry.name)) {
          visit(path.join(absDir, entry.name), `${relPrefix}/${entry.name}`);
        }
      } else if (entry.isFile()) {
        if (!exts || exts.some((ext) => entry.name.endsWith(ext))) {
          results.push(`${relPrefix}/${entry.name}`);
        }
      }
    }
  };
  visit(start, relDir.replace(/\\/g, "/"));
  return results;
}

const HEAVY_DEPS = new Set([
  "reqwest",
  "keyring",
  "minijinja",
  "toml_edit",
  "similar",
  "url",
  "tauri",
  "tower-lsp-server",
  "tokio",
  "ts-rs",
]);

/**
 * Cargo.toml から `[dependencies]`・`[dependencies.<name>]`・`[target.*.dependencies]`・
 * `[target.*.dependencies.<name>]` のワークスペース内依存と主要外部依存を漏れなく抽出する。
 */
export function parseCargoDependencies(tomlText) {
  const workspaceDeps = new Set();
  const heavyDeps = new Set();

  // セクション単位に分割する（コメント除去）。
  const lines = tomlText.split(/\r?\n/);
  let currentHeader = "";
  let currentBody = [];
  const sections = [];

  const flush = () => {
    if (currentHeader) {
      sections.push({ header: currentHeader, body: currentBody.join("\n") });
    }
    currentBody = [];
  };

  for (const rawLine of lines) {
    const line = rawLine.replace(/#.*$/, "").trim();
    if (!line) continue;
    const h = line.match(/^\[([^\]]+)\]$/);
    if (h) {
      flush();
      currentHeader = h[1].trim();
    } else {
      currentBody.push(line);
    }
  }
  flush();

  const recordDep = (depName, bodyText) => {
    const pkgOverride = bodyText.match(/\bpackage\s*=\s*"([^"]+)"/);
    const effectiveName = pkgOverride ? pkgOverride[1] : depName;
    if (/\bpath\s*=/.test(bodyText)) {
      workspaceDeps.add(effectiveName);
    } else if (HEAVY_DEPS.has(effectiveName)) {
      const optional = /\boptional\s*=\s*true\b/.test(bodyText);
      heavyDeps.add(optional ? `${effectiveName} (optional)` : effectiveName);
    }
  };

  for (const { header, body } of sections) {
    // dev-dependencies / build-dependencies は除外する。
    if (/(?:^|\.)(?:dev|build)-dependencies(?:\.|$)/.test(header)) continue;

    // 1. `[dependencies.<name>]` または `[target.<cfg>.dependencies.<name>]`
    const subMatch = header.match(
      /^(?:target\.[^.]+\.)?dependencies\.([A-Za-z0-9_-]+)$/,
    );
    if (subMatch) {
      recordDep(subMatch[1], body);
      continue;
    }

    // 2. `[dependencies]` または `[target.<cfg>.dependencies]`
    const isDepsTable =
      header === "dependencies" || /^target\..+\.dependencies$/.test(header);
    if (!isDepsTable) continue;

    // 複数行インラインテーブル `{ ... }` に対応するため `{` / `}` バランスでエントリ結合。
    let buf = "";
    let braceDepth = 0;
    for (const line of body.split("\n")) {
      buf = buf ? `${buf} ${line}` : line;
      for (const ch of line) {
        if (ch === "{") braceDepth += 1;
        else if (ch === "}") braceDepth -= 1;
      }
      if (braceDepth <= 0) {
        const kv = buf.match(/^([A-Za-z0-9_-]+)\s*=\s*([\s\S]+)$/);
        if (kv) recordDep(kv[1], kv[2]);
        buf = "";
        braceDepth = 0;
      }
    }
    if (buf) {
      const kv = buf.match(/^([A-Za-z0-9_-]+)\s*=\s*([\s\S]+)$/);
      if (kv) recordDep(kv[1], kv[2]);
    }
  }

  return {
    workspaceDeps: [...workspaceDeps].sort(cmpAscii),
    heavyDeps: [...heavyDeps].sort(cmpAscii),
  };
}

/** ワークスペース Cargo.toml からメンバ一覧と依存を抽出する。 */
function parseWorkspaceCrates(rootDir) {
  const rootCargoPath = path.join(rootDir, "Cargo.toml");
  if (!existsSync(rootCargoPath)) return [];
  const rootCargo = readFileSync(rootCargoPath, "utf8");
  const membersMatch = rootCargo.match(/members\s*=\s*\[([\s\S]*?)\]/);
  if (!membersMatch) return [];
  const members = [...membersMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);

  const crates = [];
  for (const member of members) {
    const cargoPath = path.join(rootDir, member, "Cargo.toml");
    if (!existsSync(cargoPath)) continue;
    const text = readFileSync(cargoPath, "utf8");
    const nameMatch = text.match(/^\s*name\s*=\s*"([^"]+)"/m);
    const descMatch = text.match(/^\s*description\s*=\s*"([^"]+)"/m);
    const name = nameMatch ? nameMatch[1] : member;
    const description = descMatch ? descMatch[1] : "";
    const { workspaceDeps, heavyDeps } = parseCargoDependencies(text);
    crates.push({ member, name, description, workspaceDeps, heavyDeps });
  }
  return crates;
}

/**
 * `#[tauri::command]` 一覧とガード種別・戻り値種別・非同期種別を厳密抽出する。
 * 属性を認識したのに関数ヘッダを解析できない場合は沈黙せず例外を送出する（バイパス防止）。
 */
export function extractTauriCommands(rootDir) {
  const files = walkFiles(rootDir, "app/src-tauri/src", [".rs"]);
  const commands = [];
  for (const rel of files) {
    const raw = readFileSync(path.join(rootDir, rel), "utf8");
    // コメント・文字列・テストモジュールを 1 パスで除去済みのソースを解析する。
    const src = stripCfgTestItems(raw, { maskStrings: true });
    const attrRe = /#\s*\[\s*tauri\s*::\s*command(?:\s*\(([^)]*)\))?\s*\]/g;
    for (const match of src.matchAll(attrRe)) {
      const attrArgs = match[1] || "";
      let pos = match.index + match[0].length;

      // 後続する他属性 `#[...]` と空白をスキップする。
      while (pos < src.length) {
        while (pos < src.length && /\s/.test(src[pos])) pos += 1;
        if (src[pos] === "#" && src[pos + 1] === "[") {
          const closeBracket = findMatchingDelimiter(src, pos + 1, "[", "]");
          if (closeBracket < 0) break;
          pos = closeBracket + 1;
          continue;
        }
        break;
      }

      const tail = src.slice(pos);
      const fnStartMatch = tail.match(
        /^(?:pub(?:\s*\([^)]*\))?\s+)?(async\s+)?fn\s+(\w+)\s*/,
      );
      if (!fnStartMatch) {
        throw new Error(
          `${rel}: #[tauri::command] の直後に解析可能な fn 宣言が見つかりません`,
        );
      }
      const hasAsyncFn = Boolean(fnStartMatch[1]);
      const hasAttrAsync = /\basync\b/.test(attrArgs);
      const fnName = fnStartMatch[2];
      let cursor = pos + fnStartMatch[0].length;

      // ジェネリクス `<...>` があれば対応する `>` までスキップ。
      if (src[cursor] === "<") {
        let gDepth = 0;
        while (cursor < src.length) {
          if (src[cursor] === "<") gDepth += 1;
          else if (src[cursor] === ">") {
            gDepth -= 1;
            if (gDepth === 0) {
              cursor += 1;
              break;
            }
          }
          cursor += 1;
        }
        while (cursor < src.length && /\s/.test(src[cursor])) cursor += 1;
      }

      if (src[cursor] !== "(") {
        throw new Error(
          `${rel}: #[tauri::command] ${fnName} の引数リスト '(' が見つかりません`,
        );
      }
      const closeParen = findMatchingDelimiter(src, cursor, "(", ")");
      if (closeParen < 0) {
        throw new Error(
          `${rel}: #[tauri::command] ${fnName} の引数リスト ')' が閉じていません`,
        );
      }
      const params = src.slice(cursor + 1, closeParen);

      // 戻り値と `where` 句を飛ばして本体 `{` を探す。
      const afterParen = src.slice(closeParen + 1);
      const braceRel = afterParen.indexOf("{");
      if (braceRel < 0) {
        throw new Error(
          `${rel}: #[tauri::command] ${fnName} の関数本体 '{' が見つかりません`,
        );
      }
      const sigRest = afterParen.slice(0, braceRel);
      const retPart = sigRest.split(/\bwhere\b/)[0] || "";
      const retMatch = retPart.match(/->\s*([\s\S]+)/);
      const retRaw = (retMatch ? retMatch[1] : "()")
        .replace(/\s+/g, " ")
        .trim();

      const bodyOpen = closeParen + 1 + braceRel;
      const bodyClose = findMatchingDelimiter(src, bodyOpen, "{", "}");
      if (bodyClose < 0) {
        throw new Error(
          `${rel}: #[tauri::command] ${fnName} の関数本体 '}' が閉じていません`,
        );
      }
      const body = src.slice(bodyOpen + 1, bodyClose);

      const hasSessionParam = /\bexpected_session_id\b/.test(params);
      const hasAutoGuard =
        /\brefuse_(?:settings_|notes_)?during_(?:branch_)?auto\s*\(/.test(
          body,
        ) ||
        /\bacquire_batch_guard\s*\(/.test(body) ||
        /\bEditScope\s*::/.test(body);
      const hasBatchGuard =
        /\brefuse_during_batch\s*\(/.test(body) ||
        /\bacquire_batch_guard\s*\(/.test(body);
      const returnsResponse = /\bResponse\b/.test(retRaw);
      const asyncKind = hasAsyncFn ? "async" : hasAttrAsync ? "pool" : "-";

      commands.push({
        file: rel.replace(/^app\/src-tauri\/src\//, ""),
        name: fnName,
        asyncKind,
        isAsync: hasAsyncFn || hasAttrAsync,
        hasSessionParam,
        hasAutoGuard,
        hasBatchGuard,
        returnsResponse,
        retKind: returnsResponse
          ? "Response"
          : /\bValue\b/.test(retRaw)
            ? "Value"
            : "Typed",
      });
    }
  }
  commands.sort((a, b) => cmpAscii(a.file, b.file) || cmpAscii(a.name, b.name));
  return commands;
}

/** `arch-ratchet.toml` の項目名と説明を読み出す（数値上限は載せず構造方針のみ）。 */
function parseRatchetKeys(rootDir) {
  const p = path.join(rootDir, "arch-ratchet.toml");
  if (!existsSync(p)) return [];
  const text = readFileSync(p, "utf8");
  const items = [];
  let pendingComments = [];
  let inLimits = false;
  for (const line of text.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (trimmed.startsWith("[")) {
      inLimits = trimmed === "[limits]";
      pendingComments = [];
      continue;
    }
    if (!inLimits) continue;
    if (trimmed.startsWith("#")) {
      pendingComments.push(trimmed.replace(/^#\s*/, ""));
    } else if (trimmed === "") {
      pendingComments = [];
    } else {
      const kv = trimmed.match(/^([a-z0-9_]+)\s*=/);
      if (kv) {
        items.push({
          key: kv[1],
          note: pendingComments.join(" "),
        });
        pendingComments = [];
      }
    }
  }
  return items;
}

/** 決定論的な `docs/generated/arch-map.md` の内容を生成する（常に LF 改行）。 */
export function generateArchMap(rootDir = DEFAULT_ROOT) {
  const crates = parseWorkspaceCrates(rootDir);
  const commands = extractTauriCommands(rootDir);
  const ratchets = parseRatchetKeys(rootDir);

  const lines = [];
  lines.push(
    "<!-- AUTO-GENERATED by scripts/gen-arch-map.mjs — DO NOT EDIT MANUALLY -->",
  );
  lines.push("# アーキテクチャ・ライブ地図（自動生成）");
  lines.push("");
  lines.push(
    "このファイルは `node scripts/gen-arch-map.mjs` によりコードから決定論的に生成されます。通常コミットで不要な競合が起きないよう、行数や動的な残高は含めず、構造変更時のみ変わる情報（クレート依存・Tauri コマンド契約・構造ゲート項目）だけを記録します。現在の実測値と観察警告を見るには `node scripts/arch-check.mjs --report` を実行してください。",
  );
  lines.push("");

  // 1. Cargo ワークスペース構成
  lines.push("## 1. Cargo ワークスペース構成と依存境界");
  lines.push("");
  lines.push("| クレート | パス | ワークスペース内依存 | 主要な外部依存 |");
  lines.push("| --- | --- | --- | --- |");
  for (const c of crates) {
    const wsDeps =
      c.workspaceDeps.length > 0
        ? c.workspaceDeps.map((d) => `\`${d}\``).join(", ")
        : "なし";
    const hDeps =
      c.heavyDeps.length > 0
        ? c.heavyDeps.map((d) => `\`${d}\``).join(", ")
        : "なし";
    lines.push(`| \`${c.name}\` | \`${c.member}\` | ${wsDeps} | ${hDeps} |`);
  }
  lines.push("");

  // 2. Tauri コマンド一覧とガード状況（ファイル別サマリ＋詳細）
  lines.push("## 2. Tauri コマンド一覧とガード状況");
  lines.push("");
  const byFile = new Map();
  for (const cmd of commands) {
    if (!byFile.has(cmd.file)) byFile.set(cmd.file, []);
    byFile.get(cmd.file).push(cmd);
  }
  lines.push(
    "| ファイル | コマンド数 | `expected_session_id` | 自律/バッチ拒否 | `Response` 返却 | `Value` 返却 | 型付き返却 |",
  );
  lines.push("| --- | ---: | ---: | ---: | ---: | ---: | ---: |");
  for (const [file, list] of byFile.entries()) {
    const sess = list.filter((c) => c.hasSessionParam).length;
    const guard = list.filter((c) => c.hasAutoGuard || c.hasBatchGuard).length;
    const resp = list.filter((c) => c.retKind === "Response").length;
    const val = list.filter((c) => c.retKind === "Value").length;
    const typed = list.filter((c) => c.retKind === "Typed").length;
    lines.push(
      `| \`${file}\` | ${list.length} | ${sess} | ${guard} | ${resp} | ${val} | ${typed} |`,
    );
  }
  lines.push("");

  lines.push("<details>");
  lines.push(
    `<summary>全 ${commands.length} コマンド詳細（ファイル順）</summary>`,
  );
  lines.push("");
  lines.push(
    "| ファイル | コマンド | 実行 | session | auto/batch 拒否 | 戻り値 |",
  );
  lines.push("| --- | --- | :---: | :---: | :---: | --- |");
  for (const c of commands) {
    const guards = [
      c.hasAutoGuard ? "auto" : "",
      c.hasBatchGuard ? "batch" : "",
    ]
      .filter(Boolean)
      .join("+");
    lines.push(
      `| \`${c.file}\` | \`${c.name}\` | ${c.asyncKind} | ${c.hasSessionParam ? "yes" : "-"} | ${guards || "-"} | \`${c.retKind}\` |`,
    );
  }
  lines.push("");
  lines.push("</details>");
  lines.push("");

  // 3. 構造ゲート項目
  lines.push("## 3. 構造ラチェットゲート項目（`arch-ratchet.toml`）");
  lines.push("");
  lines.push("| 指標キー | 意味・目的 |");
  lines.push("| --- | --- |");
  for (const r of ratchets) {
    lines.push(`| \`${r.key}\` | ${r.note || "-"} |`);
  }
  lines.push("");

  return `${lines.join("\n")}\n`;
}

function main() {
  const args = process.argv.slice(2);
  const checkMode = args.includes("--check");
  const rootIdx = args.indexOf("--root");
  const rootDir =
    rootIdx >= 0 && args[rootIdx + 1]
      ? path.resolve(args[rootIdx + 1])
      : DEFAULT_ROOT;

  const outRel = "docs/generated/arch-map.md";
  const outPath = path.join(rootDir, outRel);
  const generated = generateArchMap(rootDir);

  if (checkMode) {
    if (!existsSync(outPath)) {
      console.error(
        `失敗：${outRel} が存在しません。\`node scripts/gen-arch-map.mjs\` を実行してください。`,
      );
      process.exit(1);
    }
    const existing = readFileSync(outPath, "utf8").replace(/\r\n/g, "\n");
    if (existing !== generated) {
      console.error(
        `失敗：${outRel} が最新ではありません。\`node scripts/gen-arch-map.mjs\` を実行して更新してください。`,
      );
      process.exit(1);
    }
    console.log(`OK：${outRel} は最新です。`);
    return;
  }

  mkdirSync(path.dirname(outPath), { recursive: true });
  writeFileSync(outPath, generated, "utf8");
  console.log(`更新しました：${outRel}`);
}

if (isDirectRun(import.meta.url)) {
  main();
}
