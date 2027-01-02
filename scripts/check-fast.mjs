#!/usr/bin/env node
// 変更領域に応じた高速ローカル検証ランナー（T8-01 / D107）。
// - 先頭で <1 秒の構造ゲート（scripts/arch-check.mjs）を必ず走らせる。
// - git status --porcelain=v1 -z -uall / git diff --no-renames --name-only -z で
//   日本語パス・リネーム元先を正確に取得し、scripts/check-map.json に基づき最小検査を実行する。
// - 未知フラグ・不正 --scope は終了コード 2 で拒否し、未分類パス・ルート設定変更は全量へフォールバックする。

import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { parseArgs } from "node:util";
import { matchGlob } from "./arch-check.mjs";
import { DEFAULT_ROOT } from "./gen-arch-map.mjs";
import { cmpAscii, isDirectRun } from "./lib/lex.mjs";

const VALID_SCOPES = new Set(["all", "rust", "fe"]);

/** `git status --porcelain=v1 -z` の生出力から変更された POSIX パス一覧を抽出する。 */
export function parseGitStatusZ(raw) {
  if (!raw) return [];
  const entries = raw.split("\0");
  const files = new Set();
  for (let i = 0; i < entries.length; i += 1) {
    const entry = entries[i];
    if (!entry || entry.length < 4) continue;
    const xy = entry.slice(0, 2);
    const filePath = entry.slice(3).replace(/\\/g, "/");
    if (filePath) files.add(filePath);
    if (xy.includes("R") || xy.includes("C")) {
      const orig = entries[i + 1];
      if (orig) files.add(orig.replace(/\\/g, "/"));
      i += 1;
    }
  }
  return [...files].sort(cmpAscii);
}

/** CLI 引数を厳密パースする（未知フラグ・値欠落・不正 scope は例外）。 */
export function parseCliArgs(argv) {
  const { values, positionals } = parseArgs({
    args: argv,
    strict: true,
    allowPositionals: false,
    options: {
      "dry-run": { type: "boolean", default: false },
      base: { type: "string" },
      scope: { type: "string" },
      root: { type: "string" },
    },
  });
  if (positionals.length > 0) {
    throw new Error(`不要な位置引数があります：${positionals.join(", ")}`);
  }
  if (values.scope !== undefined && !VALID_SCOPES.has(values.scope)) {
    throw new Error(
      `不正な --scope 指定です："${values.scope}"（all / rust / fe のいずれかを指定してください）`,
    );
  }
  if (values.base !== undefined && !values.base.trim()) {
    throw new Error("--base には空でない Git 参照を指定してください");
  }
  return {
    dryRun: Boolean(values["dry-run"]),
    baseRef: values.base ?? null,
    scope: values.scope ?? null,
    rootDir: values.root ? path.resolve(values.root) : DEFAULT_ROOT,
  };
}

/** 変更ファイル群から実行すべき検査計画を決定する（純粋関数・テスト可能）。 */
export function planChecks(changedFiles, checkMap, opts = {}) {
  if (opts.scope && !VALID_SCOPES.has(opts.scope)) {
    throw new Error(`不正な scope："${opts.scope}"`);
  }
  const binaryOnlyCrates = new Set(checkMap.binary_only_crates || []);
  const fullFallbackPatterns = checkMap.full_fallback_patterns || [];
  const rules = checkMap.rules || [];
  const rustCrates = new Set();
  const frontendPkgs = new Set();
  let needGrammar = false;
  let runBiome = false;
  let checkIpcTypes = false;
  let runDst = false;
  let fullFallback = false;
  const reasons = [];

  if (opts.scope === "all") {
    fullFallback = true;
    reasons.push("明示スコープ --scope all");
  } else if (opts.scope === "rust") {
    for (const c of [
      "scn-lang",
      "scn-workspace",
      "scn-ai",
      "scn-ext",
      "scn-app-core",
      "scn-cli",
      "scn-lsp",
      "scn-app",
    ])
      rustCrates.add(c);
    reasons.push("明示スコープ --scope rust");
  } else if (opts.scope === "fe") {
    for (const p of ["lezer-scn", "vscode-scn", "app"]) frontendPkgs.add(p);
    runBiome = true;
    reasons.push("明示スコープ --scope fe");
  } else {
    for (const file of changedFiles) {
      const norm = file.replace(/\\/g, "/");
      if (fullFallbackPatterns.some((pat) => matchGlob(pat, norm))) {
        fullFallback = true;
        reasons.push(`全量フォールバック対象：${norm}`);
        continue;
      }
      const matched = rules.find((r) =>
        (r.match || []).some((pat) => matchGlob(pat, norm)),
      );
      if (!matched) {
        fullFallback = true;
        reasons.push(`未分類パス（安全側全量フォールバック）：${norm}`);
        continue;
      }
      reasons.push(`${norm} -> [${matched.id}]`);
      for (const c of matched.rust_crates || []) rustCrates.add(c);
      for (const p of matched.frontend_pkgs || []) frontendPkgs.add(p);
      if (matched.need_grammar) needGrammar = true;
      if (matched.run_biome) runBiome = true;
      if (matched.check_ipc_types) checkIpcTypes = true;
      if (matched.run_dst) runDst = true;
    }
  }

  // `app` を検査するが `lezer-scn` は単独実行されない場合、未生成 parser.ts は app の typecheck（`pnpm run grammar` 内包）が生成する。
  // ただし `needGrammar` 明示指定かつ `app` 未選択時のみ単独ビルドする（重複文法生成を回避）。
  const steps = [];
  steps.push({
    label: "構造ラチェットゲート（arch-check）",
    cmd: process.execPath,
    args: ["scripts/arch-check.mjs"],
  });

  if (fullFallback) {
    steps.push(
      {
        label: "スクリプト自己テスト",
        cmd: process.execPath,
        args: ["--test", "scripts/test/*.test.mjs"],
      },
      {
        label: "Rust 書式確認",
        cmd: "cargo",
        args: ["fmt", "--all", "--", "--check"],
      },
      {
        label: "Rust 静的検査（clippy）",
        cmd: "cargo",
        args: [
          "clippy",
          "--workspace",
          "--all-targets",
          "--",
          "-D",
          "warnings",
        ],
      },
      {
        label: "Rust 静的検査（ts-export フィーチャ）",
        cmd: "cargo",
        args: [
          "clippy",
          "-p",
          "scn-lang",
          "-p",
          "scn-workspace",
          "-p",
          "scn-ai",
          "-p",
          "scn-app-core",
          "--features",
          "ts-export",
          "--all-targets",
          "--",
          "-D",
          "warnings",
        ],
      },
      {
        label: "クレート推移依存検査（check-deps）",
        cmd: process.execPath,
        args: ["scripts/check-deps.mjs"],
      },
      {
        label: "Rust テスト（全ワークスペース）",
        cmd: "cargo",
        args: [
          "test",
          "--workspace",
          "--lib",
          "--bins",
          "--tests",
          "--no-fail-fast",
        ],
      },
      {
        label: "pnpm 依存整合確認（lockfile 不変）",
        cmd: "pnpm",
        args: ["install", "--frozen-lockfile"],
      },
      {
        label: "IPC 生成型＆契約フィクスチャ整合",
        cmd: process.execPath,
        args: ["scripts/gen-ipc-types.mjs", "--check"],
      },
      { label: "フロント Biome 検査", cmd: "pnpm", args: ["run", "lint"] },
      { label: "フロント型検査", cmd: "pnpm", args: ["run", "typecheck"] },
      { label: "フロントテスト", cmd: "pnpm", args: ["run", "test"] },
      {
        label: "越境検証：scn_dst_harness ビルド",
        cmd: "cargo",
        args: ["build", "-p", "scn-app-core", "--bin", "scn_dst_harness"],
      },
      {
        label: "越境検証：Rust↔TS インターリーブ（test:dst）",
        cmd: "pnpm",
        args: ["-C", "app", "run", "test:dst"],
      },
    );
    return {
      fullFallback: true,
      reasons,
      steps,
      rustCrates: [...rustCrates],
      frontendPkgs: [...frontendPkgs],
    };
  }

  const sortedRust = [...rustCrates].sort(cmpAscii);
  const sortedFe = [...frontendPkgs].sort(cmpAscii);

  if (sortedRust.length > 0) {
    steps.push({
      label: "Rust 書式確認",
      cmd: "cargo",
      args: ["fmt", "--all", "--", "--check"],
    });
    const pkgArgs = sortedRust.flatMap((c) => ["-p", c]);
    steps.push({
      label: `Rust clippy（${sortedRust.join(", ")}）`,
      cmd: "cargo",
      args: ["clippy", ...pkgArgs, "--all-targets", "--", "-D", "warnings"],
    });
    steps.push({
      label: "クレート推移依存検査（check-deps）",
      cmd: process.execPath,
      args: ["scripts/check-deps.mjs"],
    });
    // バイナリ専用クレート（例：scn-cli）だけのときに `--lib` を渡すと Cargo がエラーになるため分岐する。
    const allBinaryOnly = sortedRust.every((c) => binaryOnlyCrates.has(c));
    const targetFlags = allBinaryOnly
      ? ["--bins", "--tests"]
      : ["--lib", "--bins", "--tests"];
    steps.push({
      label: `Rust テスト（${sortedRust.join(", ")}）`,
      cmd: "cargo",
      args: ["test", ...pkgArgs, ...targetFlags, "--no-fail-fast"],
    });
    const tsExportCrates = [
      "scn-lang",
      "scn-workspace",
      "scn-ai",
      "scn-app-core",
    ].filter((c) => sortedRust.includes(c));
    if (tsExportCrates.length > 0) {
      const tsExportArgs = tsExportCrates.flatMap((c) => ["-p", c]);
      steps.push({
        label: `Rust 静的検査（ts-export フィーチャ：${tsExportCrates.join(", ")}）`,
        cmd: "cargo",
        args: [
          "clippy",
          ...tsExportArgs,
          "--features",
          "ts-export",
          "--all-targets",
          "--",
          "-D",
          "warnings",
        ],
      });
    }
    if (sortedRust.includes("scn-app-core")) {
      checkIpcTypes = true;
      runDst = true;
    }
  }

  if (checkIpcTypes) {
    steps.push({
      label: "IPC 生成型＆契約フィクスチャ整合",
      cmd: process.execPath,
      args: ["scripts/gen-ipc-types.mjs", "--check"],
    });
  }

  if (runBiome) {
    steps.push({
      label: "フロント Biome 検査",
      cmd: "pnpm",
      args: ["run", "lint"],
    });
  }

  // パッケージ順序：lezer-scn -> vscode-scn -> app（app の typecheck 自身が grammar を自動生成するため重複実行を避ける）。
  const feOrder = ["lezer-scn", "vscode-scn", "app"].filter((p) =>
    sortedFe.includes(p),
  );
  if (
    needGrammar &&
    !feOrder.includes("lezer-scn") &&
    !feOrder.includes("app")
  ) {
    steps.push({
      label: "Lezer 文法生成（packages/lezer-scn）",
      cmd: "pnpm",
      args: ["-C", "packages/lezer-scn", "build"],
    });
  }
  const pkgDirMap = {
    "lezer-scn": "packages/lezer-scn",
    "vscode-scn": "packages/vscode-scn",
    app: "app",
  };
  for (const pkg of feOrder) {
    const dir = pkgDirMap[pkg];
    if (!dir) continue;
    // typecheck が先に走るため、app の場合はその中で grammar 生成も完了してから test が走る。
    steps.push({
      label: `型検査（${pkg}）`,
      cmd: "pnpm",
      args: ["-C", dir, "run", "typecheck"],
    });
    steps.push({
      label: `テスト（${pkg}）`,
      cmd: "pnpm",
      args: ["-C", dir, "run", "test"],
    });
  }

  if (runDst) {
    steps.push(
      {
        label: "越境検証：scn_dst_harness ビルド",
        cmd: "cargo",
        args: ["build", "-p", "scn-app-core", "--bin", "scn_dst_harness"],
      },
      {
        label: "越境検証：Rust↔TS インターリーブ（test:dst）",
        cmd: "pnpm",
        args: ["-C", "app", "run", "test:dst"],
      },
    );
  }

  return {
    fullFallback: false,
    reasons,
    steps,
    rustCrates: sortedRust,
    frontendPkgs: feOrder,
  };
}

function collectChangedFiles(rootDir, baseRef) {
  const files = new Set();
  const status = spawnSync("git", ["status", "--porcelain=v1", "-z", "-uall"], {
    cwd: rootDir,
    encoding: "utf8",
  });
  if (status.status !== 0) {
    throw new Error(
      `git status に失敗しました：${status.stderr || status.error?.message}`,
    );
  }
  for (const f of parseGitStatusZ(status.stdout)) files.add(f);

  if (baseRef) {
    // `--no-renames` によりコミット済みリネームの移動元・移動先の両パスを漏れなく取得する。
    const diff = spawnSync(
      "git",
      ["diff", "--no-renames", "--name-only", "-z", `${baseRef}...HEAD`],
      {
        cwd: rootDir,
        encoding: "utf8",
      },
    );
    if (diff.status !== 0) {
      throw new Error(
        `git diff (${baseRef}...HEAD) に失敗しました：${diff.stderr}`,
      );
    }
    for (const f of (diff.stdout || "").split("\0")) {
      if (f) files.add(f.replace(/\\/g, "/"));
    }
  }
  return [...files].sort(cmpAscii);
}

function runCommand(cmd, args, cwd) {
  // Windows の pnpm は .cmd ラッパーのため ComSpec (cmd.exe) 経由で DEP0190 警告なしに実行する。
  if (process.platform === "win32" && cmd === "pnpm") {
    const comspec = process.env.ComSpec || "cmd.exe";
    const res = spawnSync(comspec, ["/d", "/s", "/c", "pnpm.cmd", ...args], {
      cwd,
      stdio: "inherit",
    });
    if (res.error) throw res.error;
    return res.status ?? 1;
  }
  const res = spawnSync(cmd, args, { cwd, stdio: "inherit" });
  if (res.error) throw res.error;
  return res.status ?? 1;
}

function main() {
  let parsed;
  try {
    parsed = parseCliArgs(process.argv.slice(2));
  } catch (err) {
    console.error(`引数エラー：${err.message}`);
    process.exit(2);
  }

  const { dryRun, baseRef, scope, rootDir } = parsed;
  const checkMap = JSON.parse(
    readFileSync(path.join(rootDir, "scripts/check-map.json"), "utf8"),
  );
  const changedFiles = scope ? [] : collectChangedFiles(rootDir, baseRef);
  const lezerParserExists = existsSync(
    path.join(rootDir, "packages/lezer-scn/src/parser.ts"),
  );

  const plan = planChecks(changedFiles, checkMap, { scope, lezerParserExists });

  console.log("=== check-fast 実行計画 ===");
  if (changedFiles.length === 0 && !scope) {
    console.log(
      "変更ファイルなし（構造ゲートのみ確認します。全量確認は scripts/check-all を使ってください）",
    );
  } else {
    for (const r of plan.reasons.slice(0, 20)) {
      console.log(`  - ${r}`);
    }
    if (plan.reasons.length > 20) {
      console.log(`  ... 他 ${plan.reasons.length - 20} 件`);
    }
  }
  console.log(`選択工程（${plan.steps.length} 件）：`);
  for (const s of plan.steps) {
    console.log(`  * ${s.label}: ${path.basename(s.cmd)} ${s.args.join(" ")}`);
  }

  if (dryRun) {
    console.log("--dry-run のため実行せず終了します。");
    return;
  }

  const totalStart = performance.now();
  for (const step of plan.steps) {
    console.log(`\n==> ${step.label}`);
    const t0 = performance.now();
    const code = runCommand(step.cmd, step.args, rootDir);
    const sec = ((performance.now() - t0) / 1000).toFixed(2);
    if (code !== 0) {
      console.error(
        `失敗しました：${step.label}（終了コード ${code}・${sec}s）`,
      );
      process.exit(code);
    }
    console.log(`    完了（${sec}s）`);
  }
  const totalSec = ((performance.now() - totalStart) / 1000).toFixed(2);
  console.log(`\ncheck-fast に成功しました（合計 ${totalSec}s）。`);
}

if (isDirectRun(import.meta.url)) {
  main();
}
