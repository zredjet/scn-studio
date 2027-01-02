// scripts/gen-ipc-types.mjs の引数検証自己テスト（T8-06 / Wave 2 /tri-review 回帰）。

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { test } from "node:test";
import { DEFAULT_ROOT } from "../gen-arch-map.mjs";
import { parseCliArgs } from "../gen-ipc-types.mjs";

test("parseCliArgs は引数なしと --check のみ許可し未知フラグを拒否する（回帰）", () => {
  assert.deepEqual(parseCliArgs([]), { check: false });
  assert.deepEqual(parseCliArgs(["--check"]), { check: true });
  assert.throws(() => parseCliArgs(["--chek"]), /未知の引数/);
  assert.throws(() => parseCliArgs(["--unknown"]), /未知の引数/);
  assert.throws(() => parseCliArgs(["extra"]), /未知の引数/);
});

test("CLI に未知フラグを渡すと終了コード 2 で即終了する（回帰）", () => {
  const res = spawnSync(
    process.execPath,
    [path.join(DEFAULT_ROOT, "scripts/gen-ipc-types.mjs"), "--chek"],
    { cwd: DEFAULT_ROOT, encoding: "utf8" },
  );
  assert.equal(res.status, 2);
  assert.match(res.stderr, /引数エラー/);
});
