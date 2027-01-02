// scripts/check-deps.mjs の純粋単体テスト（T8-15・T8-16 / D107）。
// CI の arch-gate ジョブ（Rust ツールチェインなし）でも高速に動くよう、
// cargo を呼ばず合成 metadata JSON とシンボリックリンク経由の isDirectRun 実動作で検証する。

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import {
  checkMetadataDeps,
  FORBIDDEN_TRANSITIVE_DEPS,
} from "../check-deps.mjs";
import { DEFAULT_ROOT } from "../gen-arch-map.mjs";

const ALL_SIX_CRATES = [
  "scn-lang",
  "scn-lsp",
  "scn-workspace",
  "scn-ext",
  "scn-ai",
  "scn-app-core",
];

function makeMetadata(packages, edges) {
  const pkgObjs = packages.map((name) => ({ id: `${name} 0.1.0`, name }));
  const byName = new Map(pkgObjs.map((p) => [p.name, p.id]));
  const nodeMap = new Map(pkgObjs.map((p) => [p.id, { id: p.id, deps: [] }]));
  for (const [from, to, kind = null] of edges) {
    nodeMap.get(byName.get(from)).deps.push({
      name: to.replace(/-/g, "_"),
      pkg: byName.get(to),
      dep_kinds: [{ kind }],
    });
  }
  return {
    workspace_members: pkgObjs
      .filter((p) => p.name.startsWith("scn-"))
      .map((p) => p.id),
    packages: pkgObjs,
    resolve: { nodes: [...nodeMap.values()] },
  };
}

test("FORBIDDEN_TRANSITIVE_DEPS が全 6 クレート（lang/lsp/workspace/ext/ai/app-core）を網羅している（Wave 4 回帰）", () => {
  assert.deepEqual(
    Object.keys(FORBIDDEN_TRANSITIVE_DEPS).sort(),
    [...ALL_SIX_CRATES].sort(),
  );
});

test("正常な 6 クレート DAG（scn-ai の dev-dep scn-ext 含む）が合格する", () => {
  const meta = makeMetadata(
    [
      ...ALL_SIX_CRATES,
      "serde",
      "similar",
      "minijinja",
      "reqwest",
      "keyring",
      "tokio",
      "tower-lsp-server",
    ],
    [
      ["scn-lang", "serde", null],
      ["scn-lsp", "scn-lang", null],
      ["scn-lsp", "tokio", null],
      ["scn-lsp", "tower-lsp-server", null],
      ["scn-workspace", "scn-lang", null],
      ["scn-workspace", "similar", null],
      ["scn-ext", "scn-lang", null],
      ["scn-ext", "scn-workspace", null],
      ["scn-ext", "minijinja", null],
      ["scn-ai", "scn-lang", null],
      ["scn-ai", "scn-workspace", null],
      ["scn-ai", "reqwest", null],
      ["scn-ai", "keyring", null],
      ["scn-app-core", "scn-lang", null],
      ["scn-app-core", "scn-workspace", null],
      ["scn-app-core", "scn-ai", null],
      // dev-dependencies のみ許可される境界
      ["scn-ai", "scn-ext", "dev"],
    ],
  );
  const res = checkMetadataDeps(meta);
  assert.equal(res.ok, true, `想定外の違反: ${JSON.stringify(res.violations)}`);
  assert.equal(res.checked.length, 6);
});

test("scn-lsp から中間クレート経由で reqwest へ推移依存すると違反を検出する", () => {
  const meta = makeMetadata(
    [...ALL_SIX_CRATES, "helper-crate", "reqwest"],
    [
      ["scn-lsp", "scn-lang", null],
      ["scn-lang", "helper-crate", null],
      ["helper-crate", "reqwest", null],
    ],
  );
  const res = checkMetadataDeps(meta);
  assert.equal(res.ok, false);
  assert.ok(
    res.violations.some(
      (v) =>
        v.crateName === "scn-lang" &&
        v.forbiddenDep === "reqwest" &&
        v.chain === "scn-lang -> helper-crate -> reqwest",
    ),
  );
  assert.ok(
    res.violations.some(
      (v) =>
        v.crateName === "scn-lsp" &&
        v.forbiddenDep === "reqwest" &&
        v.chain === "scn-lsp -> scn-lang -> helper-crate -> reqwest",
    ),
  );
});

test("scn-ext と scn-ai の相互通常/build 依存を検出し、層越境（tokio/tauri/clap/scn-app-core/scn-lsp）も拒否する（Wave 4 回帰）", () => {
  const meta = makeMetadata(
    [...ALL_SIX_CRATES, "tokio", "tauri", "clap", "tower-lsp-server"],
    [
      ["scn-lang", "tokio", null],
      ["scn-workspace", "tower-lsp-server", null],
      ["scn-ext", "scn-ai", null],
      ["scn-ext", "scn-lsp", null],
      ["scn-ai", "scn-ext", "build"],
      ["scn-ai", "tauri", null],
      ["scn-app-core", "tauri", null],
      ["scn-app-core", "scn-ext", null],
    ],
  );
  const res = checkMetadataDeps(meta);
  assert.equal(res.ok, false);
  const pairs = new Set(
    res.violations.map((v) => `${v.crateName}->${v.forbiddenDep}`),
  );
  for (const expected of [
    "scn-lang->tokio",
    "scn-workspace->tower-lsp-server",
    "scn-ext->scn-ai",
    "scn-ext->scn-lsp",
    "scn-ai->scn-ext",
    "scn-ai->tauri",
    "scn-app-core->tauri",
    "scn-app-core->scn-ext",
  ]) {
    assert.ok(pairs.has(expected), `未検出: ${expected}`);
  }
});

test("ts-rs が全 6 クレートの既定通常依存に漏れると漏れなく違反を検出する（Wave 4 回帰）", () => {
  const meta = makeMetadata(
    [...ALL_SIX_CRATES, "ts-rs"],
    [
      ["scn-lang", "ts-rs", null],
      ["scn-lsp", "ts-rs", null],
      ["scn-workspace", "ts-rs", null],
      ["scn-ext", "ts-rs", null],
      ["scn-ai", "ts-rs", null],
      ["scn-app-core", "ts-rs", null],
    ],
  );
  const res = checkMetadataDeps(meta);
  assert.equal(res.ok, false);
  for (const crateName of ALL_SIX_CRATES) {
    assert.ok(
      res.violations.some(
        (v) => v.crateName === crateName && v.forbiddenDep === "ts-rs",
      ),
      `${crateName} の ts-rs 混入が検出されなかった`,
    );
  }
});

test("必須クレート改名・欠損または resolve.nodes 欠落で黙って成功しない（Wave 4 回帰）", () => {
  // scn-ext を別名 scn-export へ改名した metadata
  const renamed = makeMetadata(
    [
      "scn-lang",
      "scn-lsp",
      "scn-workspace",
      "scn-export",
      "scn-ai",
      "scn-app-core",
    ],
    [],
  );
  const res1 = checkMetadataDeps(renamed);
  assert.equal(res1.ok, false);
  assert.ok(
    res1.violations.some(
      (v) => v.crateName === "scn-ext" && v.forbiddenDep === "(missing-crate)",
    ),
  );

  // resolve.nodes 欠落
  const emptyResolve = {
    workspace_members: [],
    packages: [],
    resolve: { nodes: [] },
  };
  const res2 = checkMetadataDeps(emptyResolve);
  assert.equal(res2.ok, false);
  assert.ok(
    res2.violations.some((v) => v.forbiddenDep === "(missing-resolve)"),
  );
});

test("check-deps.mjs が isDirectRun を使いシンボリックリンク経由起動でも黙殺されない（Wave 4 回帰）", () => {
  const src = readFileSync(
    path.join(DEFAULT_ROOT, "scripts/check-deps.mjs"),
    "utf8",
  );
  assert.ok(
    src.includes("isDirectRun(import.meta.url)"),
    "check-deps.mjs は isDirectRun(import.meta.url) を使うこと",
  );

  // 実シンボリックリンク経由で isDirectRun が true になることをサブプロセスで確認する（Windows 権限不足時はスキップ）。
  const dir = mkdtempSync(path.join(os.tmpdir(), "scn-directrun-test-"));
  try {
    const lexUrl = path
      .join(DEFAULT_ROOT, "scripts/lib/lex.mjs")
      .replace(/\\/g, "/");
    const realScript = path.join(dir, "real.mjs");
    const linkScript = path.join(dir, "link.mjs");
    writeFileSync(
      realScript,
      `import { isDirectRun } from ${JSON.stringify(new URL(`file://${lexUrl.startsWith("/") ? "" : "/"}${lexUrl}`).href)};\nconsole.log(isDirectRun(import.meta.url) ? "DIRECT_OK" : "DIRECT_NG");\n`,
    );
    try {
      symlinkSync(realScript, linkScript);
    } catch {
      return;
    }
    const run = spawnSync(process.execPath, [linkScript], { encoding: "utf8" });
    assert.equal(run.status, 0);
    assert.equal(run.stdout.trim(), "DIRECT_OK");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
