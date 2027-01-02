#!/usr/bin/env node
// Cargo 推移依存木（`cargo metadata --format-version 1`）によるクレート境界検証（T8-13〜T8-16 / D107）。
//
// - `scn-lang`・`scn-lsp`（通常・ビルド依存）：重い外部クレート（reqwest / keyring / url / minijinja /
//   toml_edit / similar / ts-rs / tauri / clap 等）および上位ワークスペースクレートの混入を機械検証する。
// - `scn-workspace`（通常・ビルド依存）：scn-ai / scn-ext / scn-lsp / 上位クレート・reqwest / keyring / url /
//   minijinja / ts-rs / tokio / tauri / clap / tower-lsp-server 禁止。
// - `scn-ext`（通常・ビルド依存）：scn-ai / scn-lsp / 上位クレート・reqwest / keyring / url / ts-rs / tokio /
//   tauri / clap / tower-lsp-server 禁止（scn-ai と完全並列 DAG）。
// - `scn-ai`（通常・ビルド依存）：scn-ext / scn-lsp / 上位クレート・minijinja / ts-rs / tauri / clap /
//   tower-lsp-server 禁止（scn-ext は dev-dependencies のみ可）。
// - `scn-app-core`（通常・ビルド依存）：Tauri 非依存および scn-ext 非依存（check-map 前提）を強制。

import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { isDirectRun } from "./lib/lex.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "..");

/** クレート別の通常・ビルド依存（dev-dependencies 除く）で禁止する推移依存パッケージ名。 */
export const FORBIDDEN_TRANSITIVE_DEPS = {
  "scn-lang": [
    "reqwest",
    "keyring",
    "url",
    "minijinja",
    "toml_edit",
    "similar",
    "ts-rs",
    "tokio",
    "tauri",
    "tower-lsp-server",
    "clap",
    "scn-workspace",
    "scn-ai",
    "scn-ext",
    "scn-lsp",
    "scn-app-core",
    "scn-cli",
    "scn-app",
  ],
  "scn-lsp": [
    "reqwest",
    "keyring",
    "url",
    "minijinja",
    "toml_edit",
    "similar",
    "ts-rs",
    "tauri",
    "clap",
    "scn-workspace",
    "scn-ai",
    "scn-ext",
    "scn-app-core",
    "scn-cli",
    "scn-app",
  ],
  "scn-workspace": [
    "reqwest",
    "keyring",
    "url",
    "minijinja",
    "ts-rs",
    "tokio",
    "tauri",
    "tower-lsp-server",
    "clap",
    "scn-ai",
    "scn-ext",
    "scn-lsp",
    "scn-app-core",
    "scn-cli",
    "scn-app",
  ],
  "scn-ext": [
    "reqwest",
    "keyring",
    "url",
    "ts-rs",
    "tokio",
    "tauri",
    "tower-lsp-server",
    "clap",
    "scn-ai",
    "scn-lsp",
    "scn-app-core",
    "scn-cli",
    "scn-app",
  ],
  "scn-ai": [
    "minijinja",
    "ts-rs",
    "tauri",
    "tower-lsp-server",
    "clap",
    "scn-ext",
    "scn-lsp",
    "scn-app-core",
    "scn-cli",
    "scn-app",
  ],
  "scn-app-core": [
    "tauri",
    "tauri-build",
    "tauri-plugin-dialog",
    "notify",
    "minijinja",
    "ts-rs",
    "clap",
    "tower-lsp-server",
    "scn-ext",
    "scn-lsp",
    "scn-cli",
    "scn-app",
  ],
};

/**
 * `cargo metadata --format-version 1` の JSON から、対象クレートの通常・ビルド推移依存（`dev` 除外）を
 * 列挙し、禁止パッケージへの最短経路と欠損エラーを返す。
 */
export function checkMetadataDeps(
  metadata,
  rules = FORBIDDEN_TRANSITIVE_DEPS,
  opts = {},
) {
  const requireAll = opts.requireAll ?? true;
  const pkgById = new Map();
  const pkgByName = new Map();
  const workspaceSet = new Set(metadata?.workspace_members ?? []);
  for (const pkg of metadata?.packages ?? []) {
    pkgById.set(pkg.id, pkg);
    if (workspaceSet.has(pkg.id)) {
      pkgByName.set(pkg.name, pkg);
    }
  }
  const nodeById = new Map();
  for (const node of metadata?.resolve?.nodes ?? []) {
    nodeById.set(node.id, node);
  }

  const violations = [];
  const checked = [];

  if (nodeById.size === 0) {
    violations.push({
      crateName: "(metadata)",
      forbiddenDep: "(missing-resolve)",
      chain: "cargo metadata に resolve.nodes が含まれていません",
    });
    return { ok: false, checked, violations };
  }

  for (const [crateName, forbidden] of Object.entries(rules)) {
    const rootPkg = pkgByName.get(crateName);
    if (!rootPkg) {
      if (requireAll) {
        violations.push({
          crateName,
          forbiddenDep: "(missing-crate)",
          chain: `必須検査対象クレート ${crateName} がワークスペースに存在しません`,
        });
      }
      continue;
    }
    if (!nodeById.has(rootPkg.id)) {
      violations.push({
        crateName,
        forbiddenDep: "(missing-resolve-node)",
        chain: `${crateName} の依存解決ノードが resolve.nodes に存在しません`,
      });
      continue;
    }
    checked.push(crateName);

    const forbiddenSet = new Set(forbidden);
    // BFS で通常・ビルド依存（kind === null || kind === "build"）のみ辿る（dev-dependencies は除外）
    const visited = new Map([[rootPkg.id, [crateName]]]);
    const queue = [rootPkg.id];
    while (queue.length > 0) {
      const curId = queue.shift();
      const curPath = visited.get(curId);
      const node = nodeById.get(curId);
      if (!node) continue;
      for (const dep of node.deps ?? []) {
        const kinds = dep.dep_kinds ?? [];
        const isNonDev =
          kinds.length === 0 ||
          kinds.some((k) => k.kind === null || k.kind === "build");
        if (!isNonDev) continue;
        const depPkg = pkgById.get(dep.pkg);
        const depName = depPkg ? depPkg.name : dep.name;
        const nextPath = [...curPath, depName];
        if (forbiddenSet.has(depName)) {
          violations.push({
            crateName,
            forbiddenDep: depName,
            chain: nextPath.join(" -> "),
          });
        }
        if (!visited.has(dep.pkg)) {
          visited.set(dep.pkg, nextPath);
          queue.push(dep.pkg);
        }
      }
    }
  }

  return { ok: violations.length === 0, checked, violations };
}

export function runCheckDeps(rootDir = REPO_ROOT) {
  const raw = execFileSync("cargo", ["metadata", "--format-version", "1"], {
    cwd: rootDir,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  const metadata = JSON.parse(raw);
  return checkMetadataDeps(metadata);
}

if (isDirectRun(import.meta.url)) {
  const res = runCheckDeps(REPO_ROOT);
  if (!res.ok) {
    console.error("クレート推移依存検査に失敗しました（禁止依存を検出）：");
    for (const v of res.violations) {
      console.error(
        `  [NG] ${v.crateName} が ${v.forbiddenDep} に依存: ${v.chain}`,
      );
    }
    process.exit(1);
  }
  console.log(
    `クレート推移依存 OK（検査対象: ${res.checked.join(", ")}・禁止依存 0 件）`,
  );
}
