// scripts/check-deps.mjs の純粋単体テスト（T8-15 / D107）。
// CI の arch-gate ジョブ（Rust ツールチェインなし）でも高速に動くよう、
// cargo を呼ばず合成 metadata JSON で推移依存・dev 依存除外・禁止違反検出を検証する。

import assert from "node:assert/strict";
import { test } from "node:test";
import {
  checkMetadataDeps,
  FORBIDDEN_TRANSITIVE_DEPS,
} from "../check-deps.mjs";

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

test("FORBIDDEN_TRANSITIVE_DEPS が 5 クレート（lang/lsp/workspace/ext/ai）を網羅している", () => {
  assert.deepEqual(Object.keys(FORBIDDEN_TRANSITIVE_DEPS).sort(), [
    "scn-ai",
    "scn-ext",
    "scn-lang",
    "scn-lsp",
    "scn-workspace",
  ]);
});

test("正常な 4 クレート DAG（scn-ai の dev-dep scn-ext 含む）が合格する", () => {
  const meta = makeMetadata(
    [
      "scn-lang",
      "scn-lsp",
      "scn-workspace",
      "scn-ext",
      "scn-ai",
      "serde",
      "similar",
      "minijinja",
      "reqwest",
      "keyring",
    ],
    [
      ["scn-lang", "serde", null],
      ["scn-lsp", "scn-lang", null],
      ["scn-workspace", "scn-lang", null],
      ["scn-workspace", "similar", null],
      ["scn-ext", "scn-lang", null],
      ["scn-ext", "scn-workspace", null],
      ["scn-ext", "minijinja", null],
      ["scn-ai", "scn-lang", null],
      ["scn-ai", "scn-workspace", null],
      ["scn-ai", "reqwest", null],
      ["scn-ai", "keyring", null],
      // dev-dependencies のみ許可される境界
      ["scn-ai", "scn-ext", "dev"],
    ],
  );
  const res = checkMetadataDeps(meta);
  assert.equal(res.ok, true, `想定外の違反: ${JSON.stringify(res.violations)}`);
  assert.equal(res.checked.length, 5);
});

test("scn-lsp から中間クレート経由で reqwest へ推移依存すると違反を検出する", () => {
  const meta = makeMetadata(
    ["scn-lang", "scn-lsp", "helper-crate", "reqwest"],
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

test("scn-ext が scn-ai へ通常依存したり、scn-ai が scn-ext へ通常/build 依存すると違反を検出する", () => {
  const meta = makeMetadata(
    ["scn-lang", "scn-workspace", "scn-ext", "scn-ai"],
    [
      ["scn-ext", "scn-ai", null],
      ["scn-ai", "scn-ext", "build"],
    ],
  );
  const res = checkMetadataDeps(meta);
  assert.equal(res.ok, false);
  assert.ok(
    res.violations.some(
      (v) => v.crateName === "scn-ext" && v.forbiddenDep === "scn-ai",
    ),
  );
  assert.ok(
    res.violations.some(
      (v) => v.crateName === "scn-ai" && v.forbiddenDep === "scn-ext",
    ),
  );
});

test("ts-rs が scn-lang / scn-workspace / scn-ai / scn-ext の既定通常依存に漏れると違反を検出する", () => {
  const meta = makeMetadata(
    ["scn-lang", "scn-workspace", "ts-rs"],
    [
      ["scn-workspace", "scn-lang", null],
      ["scn-lang", "ts-rs", null],
    ],
  );
  const res = checkMetadataDeps(meta);
  assert.equal(res.ok, false);
  assert.ok(
    res.violations.some(
      (v) => v.crateName === "scn-lang" && v.forbiddenDep === "ts-rs",
    ),
  );
  assert.ok(
    res.violations.some(
      (v) => v.crateName === "scn-workspace" && v.forbiddenDep === "ts-rs",
    ),
  );
});
