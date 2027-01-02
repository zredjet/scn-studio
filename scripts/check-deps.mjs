#!/usr/bin/env node
// Cargo 推移依存木（`cargo metadata --format-version 1`）によるクレート境界検証（T8-13〜T8-15 / D107）。
//
// - `scn-lang`・`scn-lsp`（通常依存）：重い外部クレート（reqwest / keyring / url / minijinja / toml_edit / similar / ts-rs）
//   および上位ワークスペースクレート（scn-workspace / scn-ai / scn-ext）が 1 つも混入していないことを機械検証する。
// - `scn-workspace`（存在時・通常依存）：scn-ai / scn-ext / reqwest / keyring / url / minijinja / ts-rs 禁止。
// - `scn-ext`（存在時・通常依存）：scn-ai / reqwest / keyring / url / ts-rs 禁止（scn-ai と完全並列 DAG）。
// - `scn-ai`（存在時・通常依存）：scn-ext / minijinja / ts-rs 禁止（dev-dependencies のみ可）。

import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "..");

/** クレート別の通常依存（normal + build、dev-dependencies 除く）で禁止する推移依存パッケージ名。 */
export const FORBIDDEN_TRANSITIVE_DEPS = {
  "scn-lang": [
    "reqwest",
    "keyring",
    "url",
    "minijinja",
    "toml_edit",
    "similar",
    "ts-rs",
    "scn-workspace",
    "scn-ai",
    "scn-ext",
  ],
  "scn-lsp": [
    "reqwest",
    "keyring",
    "url",
    "minijinja",
    "toml_edit",
    "similar",
    "ts-rs",
    "scn-workspace",
    "scn-ai",
    "scn-ext",
  ],
  "scn-workspace": [
    "reqwest",
    "keyring",
    "url",
    "minijinja",
    "ts-rs",
    "scn-ai",
    "scn-ext",
  ],
  "scn-ext": ["reqwest", "keyring", "url", "ts-rs", "scn-ai"],
  "scn-ai": ["minijinja", "ts-rs", "scn-ext"],
};

/**
 * `cargo metadata --format-version 1` の JSON から、対象クレートの通常推移依存（`dev` 除外）を列挙し、
 * 禁止パッケージへの最短経路を返す。
 */
export function checkMetadataDeps(metadata, rules = FORBIDDEN_TRANSITIVE_DEPS) {
  const pkgById = new Map();
  const pkgByName = new Map();
  for (const pkg of metadata.packages ?? []) {
    pkgById.set(pkg.id, pkg);
    if ((metadata.workspace_members ?? []).includes(pkg.id)) {
      pkgByName.set(pkg.name, pkg);
    }
  }
  const nodeById = new Map();
  for (const node of metadata.resolve?.nodes ?? []) {
    nodeById.set(node.id, node);
  }

  const violations = [];
  const checked = [];

  for (const [crateName, forbidden] of Object.entries(rules)) {
    const rootPkg = pkgByName.get(crateName);
    if (!rootPkg) continue;
    checked.push(crateName);

    const forbiddenSet = new Set(forbidden);
    // BFS で通常依存（kind === null || kind === "build"）のみ辿る（dev-dependencies は除外）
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

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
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
