import assert from "node:assert/strict";
import { test } from "node:test";
import {
  applyWorkspaceChanges,
  type WorkspaceChangeSnapshot,
} from "../src/app/helpers.ts";

test("変換中に積まれた複数の外部変更を続けて反映しても、先の競合と追加ファイルを失わない", () => {
  const buffers = new Map<string, string>([
    ["story/a.scn", "A"],
    ["story/b.scn", "B"],
  ]);
  const saved = new Map<string, string>([
    ["story/a.scn", "A"],
    ["story/b.scn", "B"],
  ]);
  const mergeBases = new Map<string, string>();
  const stores = { buffers, saved, mergeBases };

  const initial: WorkspaceChangeSnapshot = {
    files: ["story/a.scn", "story/b.scn"],
    currentFile: "story/a.scn",
    dirty: new Set(["story/a.scn", "story/b.scn"]),
    conflicts: new Map(),
  };

  // 2つの競合イベントが変換中に連続して積まれ、変換確定時に同期的に順番に処理される想定。
  const first = applyWorkspaceChanges(
    initial,
    { changes: [{ kind: "conflict", file: "story/a.scn", deleted: false }] },
    stores,
  );
  const second = applyWorkspaceChanges(
    {
      files: first.files,
      currentFile: first.currentFile,
      dirty: first.dirty,
      conflicts: first.conflicts,
    },
    { changes: [{ kind: "conflict", file: "story/b.scn", deleted: true }] },
    stores,
  );

  assert.deepEqual(second.conflicts.get("story/a.scn"), { deleted: false });
  assert.deepEqual(second.conflicts.get("story/b.scn"), { deleted: true });

  // 2つの新規ファイル追加イベントも両方残る。
  const third = applyWorkspaceChanges(
    {
      files: second.files,
      currentFile: second.currentFile,
      dirty: second.dirty,
      conflicts: second.conflicts,
    },
    { changes: [{ kind: "added", file: "story/c.scn", text: "C" }] },
    stores,
  );
  const fourth = applyWorkspaceChanges(
    {
      files: third.files,
      currentFile: third.currentFile,
      dirty: third.dirty,
      conflicts: third.conflicts,
    },
    { changes: [{ kind: "added", file: "story/d.scn", text: "D" }] },
    stores,
  );

  assert.deepEqual(fourth.files, [
    "story/a.scn",
    "story/b.scn",
    "story/c.scn",
    "story/d.scn",
  ]);
  assert.equal(buffers.get("story/c.scn"), "C");
  assert.equal(buffers.get("story/d.scn"), "D");
});

test("開いている章が外で削除されると、次の章を currentFile に進める", () => {
  const buffers = new Map<string, string>([
    ["story/01.scn", "one"],
    ["story/02.scn", "two"],
  ]);
  const saved = new Map<string, string>(buffers);
  const mergeBases = new Map<string, string>();

  const next = applyWorkspaceChanges(
    {
      files: ["story/01.scn", "story/02.scn"],
      currentFile: "story/01.scn",
      dirty: new Set(),
      conflicts: new Map(),
    },
    { changes: [{ kind: "removed", file: "story/01.scn" }] },
    { buffers, saved, mergeBases },
  );

  assert.deepEqual(next.files, ["story/02.scn"]);
  assert.equal(next.currentFile, "story/02.scn");
  assert.equal(buffers.has("story/01.scn"), false);
});
