// 本番 IME 保留・二層リビジョン同期・遅延 AI 応答破棄の純粋状態遷移テスト（T8-10 / D107）。
// CI の `frontend` ジョブ（Rust 非依存）でも毎回自動検証される。

import assert from "node:assert/strict";
import { describe, it } from "node:test";
import type { Conflict } from "../src/app/helpers.ts";
import {
  classifyAiWindowWorkspaceEvent,
  coalescePendingReplace,
  decideReplaceTransition,
  enqueueOrRunWhenIdle,
  evaluateAiWindowSnapshot,
  evaluateWorkspaceChangedEvent,
  flushAfterComposition,
  isStaleSessionResponse,
  reconcileSnapshotCleanFiles,
  reduceMainWindowWorkspaceEvent,
  shouldAcceptCompareSlotOutcome,
} from "../src/app/workspaceSyncReducer.ts";

describe("workspaceSyncReducer（本番 IME・同期・遅延応答破棄ロジック）", () => {
  it("IME 変換中は本文置換を defer し、確定時に期待本文と食い違えば skip して人手ドラフトを守る", () => {
    const deferred = decideReplaceTransition({
      composing: true,
      loadedFile: "story/01_intro.scn",
      currentDoc: "元の本文\n",
      lineBreak: "\n",
      replace: {
        file: "story/01_intro.scn",
        text: "外部更新\n",
        expected: "元の本文\n",
      },
    });
    assert.equal(deferred.kind, "defer");

    // 変換確定でユーザーが「元の本文＋入力」に変えていた場合は無断上書きをスキップ
    const skipped = decideReplaceTransition({
      composing: false,
      loadedFile: "story/01_intro.scn",
      currentDoc: "元の本文＋日本語入力\n",
      lineBreak: "\n",
      replace: {
        file: "story/01_intro.scn",
        text: "外部更新\n",
        expected: "元の本文\n",
      },
    });
    assert.deepEqual(skipped, {
      kind: "skip",
      currentDoc: "元の本文＋日本語入力\n",
    });

    // CRLF 環境でも改行正規化一致すれば正常に apply する
    const applied = decideReplaceTransition({
      composing: false,
      loadedFile: "story/01_intro.scn",
      currentDoc: "元の本文\r\n",
      lineBreak: "\r\n",
      replace: {
        file: "story/01_intro.scn",
        text: "外部更新\n",
        expected: "元の本文\n",
      },
    });
    assert.deepEqual(applied, { kind: "apply", nextDoc: "外部更新\n" });
  });

  it("coalescePendingReplace は同一ファイルの連続置換 A->B と B->C を expected: A で 1 件に結合する", () => {
    const first = {
      file: "story/01_intro.scn",
      text: "B\n",
      expected: "A\n",
    };
    const second = {
      file: "story/01_intro.scn",
      text: "C\n",
      expected: "B\n",
    };
    assert.deepEqual(coalescePendingReplace(first, second), {
      file: "story/01_intro.scn",
      text: "C\n",
      expected: "A\n",
    });

    // 3 連続（A->B->C->D）でも先頭の expected: A を保持する
    const merged2 = coalescePendingReplace(first, second);
    assert.deepEqual(
      coalescePendingReplace(merged2, {
        file: "story/01_intro.scn",
        text: "D\n",
        expected: "C\n",
      }),
      { file: "story/01_intro.scn", text: "D\n", expected: "A\n" },
    );

    // 別ファイル・連鎖不整合・expected: null の場合は無断結合しない
    assert.deepEqual(
      coalescePendingReplace(first, {
        file: "story/02_next.scn",
        text: "C\n",
        expected: "B\n",
      }),
      { file: "story/02_next.scn", text: "C\n", expected: "B\n" },
    );
    assert.deepEqual(
      coalescePendingReplace(first, {
        file: "story/01_intro.scn",
        text: "C\n",
        expected: "X\n",
      }),
      { file: "story/01_intro.scn", text: "C\n", expected: "X\n" },
    );
    assert.deepEqual(
      coalescePendingReplace(first, {
        file: "story/01_intro.scn",
        text: "C\n",
        expected: null,
      }),
      { file: "story/01_intro.scn", text: "C\n", expected: null },
    );
  });

  it("whenIdle / flushAfterComposition は変換中に順序を保って保留し、確定時に 1 度だけ実行する", () => {
    const queue: (() => void)[] = [];
    const log: string[] = [];

    enqueueOrRunWhenIdle(false, queue, () => log.push("immediate"));
    enqueueOrRunWhenIdle(true, queue, () => log.push("deferred-1"));
    enqueueOrRunWhenIdle(true, queue, () => log.push("deferred-2"));
    assert.deepEqual(log, ["immediate"]);
    assert.equal(queue.length, 2);

    flushAfterComposition(queue);
    assert.deepEqual(log, ["immediate", "deferred-1", "deferred-2"]);
    assert.equal(queue.length, 0);

    // 2 回目 flush は no-op
    flushAfterComposition(queue);
    assert.deepEqual(log, ["immediate", "deferred-1", "deferred-2"]);
  });

  it("evaluateWorkspaceChangedEvent は旧セッション・未オープン・逆順リビジョンを破棄し、版飛びで needsResync を立てる", () => {
    assert.deepEqual(
      evaluateWorkspaceChangedEvent(null, null, {
        session_id: 1,
        disk_revision: 1,
      }),
      { kind: "ignore_stale_session" },
    );
    assert.deepEqual(
      evaluateWorkspaceChangedEvent(2, 1, { session_id: 1, disk_revision: 5 }),
      { kind: "ignore_stale_session" },
    );
    assert.deepEqual(
      evaluateWorkspaceChangedEvent(2, 3, { session_id: 2, disk_revision: 2 }),
      { kind: "ignore_stale_revision" },
    );
    assert.deepEqual(
      evaluateWorkspaceChangedEvent(2, 3, { session_id: 2, disk_revision: 3 }),
      { kind: "ignore_stale_revision" },
    );
    assert.deepEqual(
      evaluateWorkspaceChangedEvent(2, 3, { session_id: 2, disk_revision: 4 }),
      { kind: "apply", nextDiskRevision: 4, needsResync: false },
    );
    assert.deepEqual(
      evaluateWorkspaceChangedEvent(2, 3, { session_id: 2, disk_revision: 6 }),
      { kind: "apply", nextDiskRevision: 6, needsResync: true },
    );
  });

  it("reduceMainWindowWorkspaceEvent と reconcileSnapshotCleanFiles が Win A のドラフトを守りつつ版飛び章を回収する", () => {
    const buffers = new Map([
      ["story/01_intro.scn", "未保存編集"],
      ["story/02_next.scn", "第2章v1"],
    ]);
    const saved = new Map([
      ["story/01_intro.scn", "元の本文"],
      ["story/02_next.scn", "第2章v1"],
    ]);
    const mergeBases = new Map<string, string>();
    const snapshot = {
      files: ["story/01_intro.scn", "story/02_next.scn"],
      currentFile: "story/01_intro.scn",
      dirty: new Set(["story/01_intro.scn"]),
      conflicts: new Map<string, Conflict>(),
    };

    // 旧セッションは副作用ゼロで破棄
    const ignored = reduceMainWindowWorkspaceEvent(
      { currentSessionId: 2, lastEventDiskRevision: 1, snapshot },
      {
        session_id: 1,
        disk_revision: 2,
        changes: [
          { kind: "reloaded", file: "story/01_intro.scn", text: "旧作品" },
        ],
      },
      { buffers, saved, mergeBases },
    );
    assert.equal(ignored.kind, "ignore_stale_session");
    assert.equal(buffers.get("story/01_intro.scn"), "未保存編集");

    // 現行セッションの外部変更は未保存ドラフトを守りつつ conflict＋reparse を生成
    const applied = reduceMainWindowWorkspaceEvent(
      { currentSessionId: 2, lastEventDiskRevision: 1, snapshot },
      {
        session_id: 2,
        disk_revision: 2,
        changes: [
          { kind: "reloaded", file: "story/01_intro.scn", text: "外部更新" },
        ],
      },
      { buffers, saved, mergeBases },
    );
    assert.equal(applied.kind, "applied");
    if (applied.kind === "applied") {
      assert.equal(applied.nextDiskRevision, 2);
      assert.equal(applied.needsResync, false);
      assert.equal(buffers.get("story/01_intro.scn"), "未保存編集");
      assert.equal(saved.get("story/01_intro.scn"), "外部更新");
      assert.equal(mergeBases.get("story/01_intro.scn"), "元の本文");
      assert.equal(applied.result.conflicts.has("story/01_intro.scn"), true);
      assert.deepEqual(applied.result.reparse, [
        { file: "story/01_intro.scn", text: "未保存編集" },
      ]);
    }

    // 版飛び再同期（reconcileSnapshotCleanFiles）：clean な第2章を更新しつつ、dirty な第1章は上書きしない
    const reconciled = reconcileSnapshotCleanFiles(
      {
        currentFile: "story/02_next.scn",
        files: ["story/01_intro.scn", "story/02_next.scn"],
        dirty: new Set(["story/01_intro.scn"]),
        conflicts: new Map([["story/01_intro.scn", { deleted: false }]]),
      },
      {
        files: [
          {
            path: "story/01_intro.scn",
            text: "外部さらに更新",
            disk: "外部さらに更新",
            dirty: false,
          },
          {
            path: "story/02_next.scn",
            text: "第2章v2",
            disk: "第2章v2",
            dirty: false,
          },
        ],
      },
      { buffers, saved },
    );
    assert.equal(buffers.get("story/01_intro.scn"), "未保存編集");
    assert.equal(saved.get("story/01_intro.scn"), "外部さらに更新");
    assert.equal(buffers.get("story/02_next.scn"), "第2章v2");
    assert.deepEqual(reconciled.replacements, [
      { file: "story/02_next.scn", text: "第2章v2", before: "第2章v1" },
    ]);
  });

  it("classifyAiWindowWorkspaceEvent と evaluateAiWindowSnapshot は通知水線とスナップショット水線を分離管理する", () => {
    // AI 別ウィンドウ（Win B）：notes 変更のみでも disk_revision が飛べば needsSnapshotReload = true
    const aiGap = classifyAiWindowWorkspaceEvent(2, 1, {
      session_id: 2,
      disk_revision: 4,
      changes: [{ kind: "notes" }],
    });
    assert.equal(aiGap.kind, "apply");
    if (aiGap.kind === "apply") {
      assert.equal(aiGap.needsSnapshotReload, true);
      assert.equal(aiGap.bumpNotes, true);
      assert.equal(aiGap.nextEventDiskRevision, 4);
    }

    // 古いスナップショット（rev 2）が rev 4 のスナップショット適用後に遅れて返ったら破棄
    assert.deepEqual(
      evaluateAiWindowSnapshot({
        currentSessionId: 2,
        lastSnapshotDiskRevision: 4,
        lastEventDiskRevision: 4,
        snapshot: { session_id: 2, disk_revision: 2 },
      }),
      { kind: "ignore_stale_snapshot" },
    );

    // スナップショット（rev 2）適用時点で既に rev 4 のイベントが届いていれば追従再取得を要求
    assert.deepEqual(
      evaluateAiWindowSnapshot({
        currentSessionId: 2,
        lastSnapshotDiskRevision: 1,
        lastEventDiskRevision: 4,
        snapshot: { session_id: 2, disk_revision: 2 },
      }),
      {
        kind: "apply",
        nextSnapshotDiskRevision: 2,
        needsFollowupReload: true,
      },
    );

    // スナップショット（rev 2）が先に適用されても通知水線が 1 のままなら rev 2 の proposals 通知は握り潰されない
    const proposalsEv = classifyAiWindowWorkspaceEvent(2, 1, {
      session_id: 2,
      disk_revision: 2,
      changes: [{ kind: "proposals" }],
    });
    assert.equal(proposalsEv.kind, "apply");
    if (proposalsEv.kind === "apply") {
      assert.equal(proposalsEv.bumpProposals, true);
      assert.equal(proposalsEv.nextEventDiskRevision, 2);
    }
  });

  it("isStaleSessionResponse と shouldAcceptCompareSlotOutcome が切替・クローズ後の遅延 AI 応答を確実に破棄する", () => {
    assert.equal(isStaleSessionResponse(1, 2), true);
    assert.equal(isStaleSessionResponse(1, null), true);
    assert.equal(isStaleSessionResponse(1, undefined), true);
    assert.equal(isStaleSessionResponse(2, 2), false);
    assert.equal(isStaleSessionResponse(null, 2), false);
    assert.equal(isStaleSessionResponse(null, null), false);

    assert.equal(
      shouldAcceptCompareSlotOutcome({
        gen: 3,
        currentGen: 3,
        originSessionId: 2,
        currentSessionId: 2,
        cancelled: false,
      }),
      true,
    );
    assert.equal(
      shouldAcceptCompareSlotOutcome({
        gen: 3,
        currentGen: 3,
        originSessionId: 1,
        currentSessionId: 2,
        cancelled: false,
      }),
      false,
    );
    assert.equal(
      shouldAcceptCompareSlotOutcome({
        gen: 3,
        currentGen: 3,
        originSessionId: 2,
        currentSessionId: null,
        cancelled: false,
      }),
      false,
    );
    assert.equal(
      shouldAcceptCompareSlotOutcome({
        gen: 2,
        currentGen: 3,
        originSessionId: 2,
        currentSessionId: 2,
        cancelled: false,
      }),
      false,
    );
    assert.equal(
      shouldAcceptCompareSlotOutcome({
        gen: 3,
        currentGen: 3,
        originSessionId: 2,
        currentSessionId: 2,
        cancelled: true,
      }),
      false,
    );
  });
});
