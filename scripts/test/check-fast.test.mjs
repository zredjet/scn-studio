// scripts/check-fast.mjs の自己テスト（T8-01 / D107）。
// Wave 1 /tri-review で見つかった CLI 専用クレートの --lib 回避、不正 --scope 拒否、
// full fallback の frozen install、tauri JSON の Biome 連動、fixtures の scn-app 連動等を検証する。

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { parseCliArgs, parseGitStatusZ, planChecks } from "../check-fast.mjs";
import { DEFAULT_ROOT } from "../gen-arch-map.mjs";

const CHECK_MAP = JSON.parse(
  readFileSync(path.join(DEFAULT_ROOT, "scripts/check-map.json"), "utf8"),
);

test("parseGitStatusZ が日本語パスとリネーム元・先を両方抽出する", () => {
  const raw =
    " M app/src/styles/app.css\0R  docs/古い名前.md\0docs/新しい名前.md\0?? crates/scn-lsp/src/new.rs\0";
  const files = parseGitStatusZ(raw);
  assert.deepEqual(files, [
    "app/src/styles/app.css",
    "crates/scn-lsp/src/new.rs",
    "docs/古い名前.md",
    "docs/新しい名前.md",
  ]);
});

test("parseCliArgs が未知フラグ・不正 --scope・空 --base を確実に拒否する（回帰）", () => {
  assert.deepEqual(parseCliArgs(["--scope", "fe", "--dry-run"]).scope, "fe");
  assert.throws(() => parseCliArgs(["--scope", "frontend"]), /不正な --scope/);
  assert.throws(() => parseCliArgs(["--unknown-flag"]));
  assert.throws(() => parseCliArgs(["--base", "   "]), /空でない/);
  assert.throws(() => parseCliArgs(["extra-arg"]));
});

test("scn-cli 単独変更時は --lib を付けず --bins --tests で実行する（回帰）", () => {
  const plan = planChecks(["crates/scn-cli/src/main.rs"], CHECK_MAP);
  assert.equal(plan.fullFallback, false);
  assert.deepEqual(plan.rustCrates, ["scn-cli"]);
  const testStep = plan.steps.find((s) => s.label.startsWith("Rust テスト"));
  assert.ok(testStep);
  assert.ok(
    !testStep.args.includes("--lib"),
    `scn-cli に --lib が付いてしまった: ${testStep.args}`,
  );
  assert.ok(testStep.args.includes("--bins"));
  assert.ok(testStep.args.includes("--tests"));
});

test("フロントのみの変更では Rust を走らせず、重複文法ビルドも行わない", () => {
  const plan = planChecks(["app/src/styles/app.css"], CHECK_MAP, {
    lezerParserExists: false,
  });
  assert.equal(plan.fullFallback, false);
  assert.deepEqual(plan.rustCrates, []);
  assert.deepEqual(plan.frontendPkgs, ["app"]);
  assert.ok(plan.steps.some((s) => s.label.includes("Biome")));
  assert.ok(!plan.steps.some((s) => s.cmd === "cargo"));
  // app の typecheck 自身が grammar を実行するため、独立した Lezer 文法生成工程は重複しない。
  assert.equal(
    plan.steps.filter((s) => s.label.includes("Lezer 文法生成")).length,
    0,
  );
  const tcIdx = plan.steps.findIndex((s) => s.label === "型検査（app）");
  const testIdx = plan.steps.findIndex((s) => s.label === "テスト（app）");
  assert.ok(tcIdx >= 0 && testIdx > tcIdx);
});

test("app/src-tauri/tauri.conf.json 変更時は Biome と scn-app の双方を実行する（回帰）", () => {
  const plan = planChecks(["app/src-tauri/tauri.conf.json"], CHECK_MAP);
  assert.equal(plan.fullFallback, false);
  assert.deepEqual(plan.rustCrates, ["scn-app"]);
  assert.ok(plan.steps.some((s) => s.label.includes("Biome")));
});

test("crates/scn-core/tests/fixtures 変更時は scn-core・scn-app-core・scn-cli・scn-app を検証する（回帰）", () => {
  const plan = planChecks(
    ["crates/scn-core/tests/fixtures/check/overflow/story/a.scn"],
    CHECK_MAP,
  );
  assert.equal(plan.fullFallback, false);
  assert.deepEqual(plan.rustCrates, [
    "scn-app",
    "scn-app-core",
    "scn-cli",
    "scn-core",
  ]);
});

test("route.rs 変更時は全 Rust クレート（scn-app-core・scn-lsp 含む）と app テストを連動させる（回帰）", () => {
  const plan = planChecks(["crates/scn-core/src/route.rs"], CHECK_MAP);
  assert.equal(plan.fullFallback, false);
  assert.deepEqual(plan.rustCrates, [
    "scn-app",
    "scn-app-core",
    "scn-cli",
    "scn-core",
    "scn-lsp",
  ]);
  assert.deepEqual(plan.frontendPkgs, ["app"]);
});

test("crates/scn-app-core 変更時は scn-app-core・scn-app・ts-export clippy・gen-ipc-types --check・app テストを連動させる", () => {
  const plan = planChecks(["crates/scn-app-core/src/dto.rs"], CHECK_MAP);
  assert.equal(plan.fullFallback, false);
  assert.deepEqual(plan.rustCrates, ["scn-app", "scn-app-core"]);
  assert.deepEqual(plan.frontendPkgs, ["app"]);
  assert.ok(
    plan.steps.some((s) => s.cmd === "cargo" && s.args.includes("ts-export")),
  );
  assert.ok(
    plan.steps.some((s) => s.args.includes("scripts/gen-ipc-types.mjs")),
  );
});

test("--scope rust は scn-app-core・ts-export clippy・gen-ipc-types --check を含む（回帰）", () => {
  const plan = planChecks([], CHECK_MAP, { scope: "rust" });
  assert.equal(plan.fullFallback, false);
  assert.ok(plan.rustCrates.includes("scn-app-core"));
  assert.ok(
    plan.steps.some((s) => s.cmd === "cargo" && s.args.includes("ts-export")),
  );
  assert.ok(
    plan.steps.some((s) => s.args.includes("scripts/gen-ipc-types.mjs")),
  );
});

test("app/test-dst や本番 IME/同期関連ファイル変更時は scn_dst_harness ビルドと test:dst を連動させる（Wave 3 回帰）", () => {
  for (const file of [
    "app/test-dst/cross-runtime.test.ts",
    "app/src/app/workspaceSyncReducer.ts",
    "app/src/app/helpers.ts",
    "app/src/editor/lineBreaks.ts",
    "app/src/editor/merge.ts",
    "app/src/editor/Editor.tsx",
    "app/src/app/useWorkspaceSession.ts",
    "app/src/ai/AiWindow.tsx",
    "app/src/ai/useAiCompare.ts",
    "app/src/App.tsx",
  ]) {
    const plan = planChecks([file], CHECK_MAP);
    assert.equal(plan.fullFallback, false);
    assert.ok(
      plan.steps.some(
        (s) => s.cmd === "cargo" && s.args.includes("scn_dst_harness"),
      ),
      `${file} で scn_dst_harness ビルドが選択されなかった`,
    );
    assert.ok(
      plan.steps.some((s) => s.cmd === "pnpm" && s.args.includes("test:dst")),
      `${file} で test:dst が選択されなかった`,
    );
  }
});

test("app/src/core/generated や ipc-contract フィクスチャ編集時は gen-ipc-types --check を走らせる（回帰）", () => {
  for (const file of [
    "app/src/core/generated/Span.ts",
    "app/test/fixtures/ipc-contract.json",
    "app/test/fixtures/ipc-contract.ts",
  ]) {
    const plan = planChecks([file], CHECK_MAP);
    assert.equal(plan.fullFallback, false);
    assert.ok(
      plan.steps.some((s) => s.args.includes("scripts/gen-ipc-types.mjs")),
      `${file} で gen-ipc-types --check が選択されなかった`,
    );
  }
});

test("docs/spec/scn-format-v0.md 変更時は Rust と app テストの双方を連動させる", () => {
  const plan = planChecks(["docs/spec/scn-format-v0.md"], CHECK_MAP);
  assert.equal(plan.fullFallback, false);
  assert.ok(plan.rustCrates.includes("scn-core"));
  assert.ok(plan.rustCrates.includes("scn-cli"));
  assert.ok(plan.frontendPkgs.includes("app"));
});

test("packages/lezer-scn 変更時は lezer-scn -> vscode-scn -> app の順で検証する", () => {
  const plan = planChecks(["packages/lezer-scn/src/tokens.ts"], CHECK_MAP);
  assert.equal(plan.fullFallback, false);
  assert.deepEqual(plan.frontendPkgs, ["lezer-scn", "vscode-scn", "app"]);
});

test("全量フォールバックは pnpm install --frozen-lockfile を含み check-all と一致する（回帰）", () => {
  for (const file of [
    "samples/houkago/story/chapter01.scn",
    "Cargo.toml",
    "pnpm-lock.yaml",
    "rust-toolchain.toml",
    "app/tsconfig.json",
    "unknown-root-file.txt",
  ]) {
    const plan = planChecks([file], CHECK_MAP);
    assert.equal(
      plan.fullFallback,
      true,
      `${file} で全量フォールバックされなかった`,
    );
    assert.ok(
      plan.steps.some(
        (s) => s.cmd === "pnpm" && s.args.includes("--frozen-lockfile"),
      ),
      `${file} の全量フォールバックに --frozen-lockfile が欠落`,
    );
  }
});
