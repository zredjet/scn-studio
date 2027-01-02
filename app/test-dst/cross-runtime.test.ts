// 本物の Rust（scn_dst_harness）× 本物の TS 本番状態遷移（Win A / Win B / IME 保留 / 版飛び再同期）
// 越境インターリーブ検証スイート（T8-10 / D107）。
//
// - CI の `frontend` ジョブ（Rust なし）に影響させないため `app/test/` の外に配置し、`pnpm -C app run test:dst` で実行する。
// - ハーネスバイナリ不在時はスキップせず即失敗する（サイレント緑化禁止）。
// - Windows の `.exe` 解決・親管理一時ディレクトリ清掃・stdin 終了・タイムアウト付きプロセス回収を明示実装する。

import assert from "node:assert/strict";
import { type ChildProcessWithoutNullStreams, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";
import { afterEach, describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import type { Conflict } from "../src/app/helpers.ts";
import {
  classifyAiWindowWorkspaceEvent,
  coalescePendingReplace,
  decideReplaceTransition,
  enqueueOrRunWhenIdle,
  evaluateAiWindowSnapshot,
  flushAfterComposition,
  isStaleSessionResponse,
  type PendingReplace,
  reconcileSnapshotCleanFiles,
  reduceMainWindowWorkspaceEvent,
  shouldAcceptCompareSlotOutcome,
} from "../src/app/workspaceSyncReducer.ts";
import type { Change } from "../src/core/types.ts";
import { rememberBase } from "../src/editor/merge.ts";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "..", "..");
const CH1 = "story/01_intro.scn";
const CH2 = "story/02_next.scn";
const RPC_TIMEOUT_MS = 10_000;
const STDERR_CAP = 16 * 1024;

const PROJ_A_CH1_PREFIX =
  "# 第一章\n\n## 開始 #opening\n最初の人間行。 ^hu01\n";
const PROJ_A_CH2_PREFIX = "# 第二章\n\n## 次章 #next\n次章の人間行。 ^hu02\n";
const PROJ_B_CH1_PREFIX =
  "# 作品B\n\n## 開始 #opening\n作品Bの人間行。 ^hb01\n";

function resolveHarnessBinary(): string {
  const override = process.env.SCN_DST_HARNESS_BIN;
  if (override && override.trim().length > 0) {
    if (!fs.existsSync(override)) {
      throw new Error(
        `SCN_DST_HARNESS_BIN が指すバイナリが存在しません: ${override}`,
      );
    }
    return override;
  }
  const exe =
    process.platform === "win32" ? "scn_dst_harness.exe" : "scn_dst_harness";
  const debugBin = path.join(REPO_ROOT, "target", "debug", exe);
  if (fs.existsSync(debugBin)) return debugBin;
  throw new Error(
    `scn_dst_harness バイナリが見つかりません（${debugBin}）。先に \`cargo build -p scn-app-core --bin scn_dst_harness\` を実行してください。`,
  );
}

interface HarnessEnvelope {
  readonly id: number | null;
  readonly ok: boolean;
  readonly data?: Record<string, unknown>;
  readonly error?: string;
}

class RustHarnessClient {
  private readonly child: ChildProcessWithoutNullStreams;
  private readonly rl: readline.Interface;
  private readonly tempDir: string;
  private readonly pending = new Map<
    number,
    {
      resolve: (env: HarnessEnvelope) => void;
      reject: (err: Error) => void;
      timer: NodeJS.Timeout;
    }
  >();
  private reqId = 0;
  private closed = false;
  private stderrBuf = "";

  constructor(binPath: string) {
    this.tempDir = fs.mkdtempSync(path.join(os.tmpdir(), "scn-dst-test-"));
    this.child = spawn(binPath, [], {
      cwd: REPO_ROOT,
      env: { ...process.env, SCN_DST_TEMP_DIR: this.tempDir },
      stdio: ["pipe", "pipe", "pipe"],
      windowsHide: true,
    });
    this.child.stderr.on("data", (chunk: Buffer) => {
      if (this.stderrBuf.length < STDERR_CAP) {
        this.stderrBuf = (this.stderrBuf + chunk.toString("utf8")).slice(
          0,
          STDERR_CAP,
        );
      }
    });
    this.child.on("error", (err) => {
      this.closed = true;
      this.failAll(
        new Error(`scn_dst_harness 起動・通信エラー: ${String(err)}`),
      );
    });
    this.child.stdin.on("error", (err) => {
      this.closed = true;
      this.failAll(new Error(`scn_dst_harness stdin エラー: ${String(err)}`));
    });
    this.rl = readline.createInterface({
      input: this.child.stdout,
      crlfDelay: Number.POSITIVE_INFINITY,
    });
    this.rl.on("line", (line) => {
      const trimmed = line.trim();
      if (!trimmed) return;
      let parsed: HarnessEnvelope;
      try {
        parsed = JSON.parse(trimmed) as HarnessEnvelope;
      } catch (err) {
        this.failAll(
          new Error(`ハーネス JSON 応答が壊れています: ${String(err)}`),
        );
        return;
      }
      if (parsed.id === null) {
        if (!parsed.ok) {
          this.failAll(
            new Error(
              `ハーネスプロトコルエラー: ${parsed.error ?? "unknown error"}`,
            ),
          );
        }
        return;
      }
      const waiter = this.pending.get(parsed.id);
      if (waiter !== undefined) {
        clearTimeout(waiter.timer);
        this.pending.delete(parsed.id);
        waiter.resolve(parsed);
      }
    });
    this.child.on("close", (code, signal) => {
      this.closed = true;
      this.failAll(
        new Error(
          `scn_dst_harness が予期せず終了しました (code=${String(code)}, signal=${String(signal)}): ${this.stderrBuf}`,
        ),
      );
    });
  }

  private failAll(err: Error): void {
    for (const [id, waiter] of this.pending.entries()) {
      clearTimeout(waiter.timer);
      this.pending.delete(id);
      waiter.reject(err);
    }
  }

  async callRaw(
    action: string,
    params: Record<string, unknown> = {},
  ): Promise<HarnessEnvelope> {
    if (this.closed) {
      throw new Error("終了済み scn_dst_harness に呼び出しました");
    }
    const id = ++this.reqId;
    const line = `${JSON.stringify({ id, action, params })}\n`;
    return await new Promise<HarnessEnvelope>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(
          new Error(
            `scn_dst_harness 応答タイムアウト (${RPC_TIMEOUT_MS}ms): action=${action}`,
          ),
        );
      }, RPC_TIMEOUT_MS);
      this.pending.set(id, { resolve, reject, timer });
      this.child.stdin.write(line, "utf8", (err) => {
        if (err) {
          clearTimeout(timer);
          this.pending.delete(id);
          reject(err);
        }
      });
    });
  }

  async call(
    action: string,
    params: Record<string, unknown> = {},
  ): Promise<Record<string, unknown>> {
    const env = await this.callRaw(action, params);
    if (!env.ok || env.data === undefined) {
      throw new Error(
        `harness error on ${action}: ${env.error ?? "unknown error"}`,
      );
    }
    return env.data;
  }

  async close(): Promise<void> {
    try {
      this.closed = true;
      this.rl.close();
      this.failAll(new Error("harness closed"));
      if (this.child.exitCode === null && this.child.signalCode === null) {
        await new Promise<void>((resolve) => {
          const forceKill = setTimeout(() => {
            try {
              this.child.kill("SIGKILL");
            } catch {
              // ignore
            }
            resolve();
          }, 2000);
          forceKill.unref();
          this.child.once("close", () => {
            clearTimeout(forceKill);
            resolve();
          });
          try {
            this.child.stdin.end();
          } catch {
            try {
              this.child.kill("SIGTERM");
            } catch {
              // ignore
            }
          }
        });
      }
    } finally {
      fs.rmSync(this.tempDir, { recursive: true, force: true });
    }
  }
}

interface OpenedData {
  readonly session_id: number;
  readonly disk_revision: number;
  readonly buffer_revision: number;
  readonly root: string;
  readonly title: string;
  readonly files: readonly {
    readonly path: string;
    readonly text: string;
    readonly disk: string | null;
    readonly dirty: boolean;
    readonly conflict?: boolean;
  }[];
}

interface WorkspaceChangedPayload {
  readonly session_id: number;
  readonly disk_revision: number;
  readonly buffer_revision: number;
  readonly title: string;
  readonly changes: readonly Change[];
}

/** メインウィンドウ（Win A）の実 TS 状態レプリカ（本番 reducer / Editor 置換規則を直接呼び出す）。 */
class MainWindowSim {
  sessionId: number | null = null;
  /** `workspace-changed` 通知専用の水線（`save_file` では進めない本番挙動に一致）。 */
  lastEventDiskRevision: number | null = null;
  /** スナップショット／保存応答を含む表示上のディスク版。 */
  diskRevision: number | null = null;
  files: string[] = [];
  currentFile: string | null = null;
  editorDoc = "";
  composing = false;
  pendingReplace: PendingReplace | null = null;
  readonly afterComposition: (() => void)[] = [];
  readonly buffers = new Map<string, string>();
  readonly saved = new Map<string, string>();
  readonly mergeBases = new Map<string, string>();
  readonly skipBases = new Map<string, string>();
  dirty = new Set<string>();
  conflicts = new Map<string, Conflict>();
  readonly queuedReparse: {
    file: string;
    text: string;
    sessionId: number | null;
  }[] = [];
  resyncCount = 0;
  pendingResync = false;
  deferCount = 0;
  skipCount = 0;

  load(opened: OpenedData): void {
    this.sessionId = opened.session_id;
    this.lastEventDiskRevision = opened.disk_revision;
    this.diskRevision = opened.disk_revision;
    this.files = opened.files.map((f) => f.path);
    this.currentFile = this.files[0] ?? null;
    this.buffers.clear();
    this.saved.clear();
    this.mergeBases.clear();
    this.skipBases.clear();
    this.dirty = new Set();
    this.conflicts = new Map();
    this.pendingReplace = null;
    this.afterComposition.length = 0;
    this.queuedReparse.length = 0;
    this.pendingResync = false;
    for (const f of opened.files) {
      this.buffers.set(f.path, f.text);
      this.saved.set(f.path, f.disk ?? f.text);
      if (f.dirty) this.dirty.add(f.path);
    }
    this.editorDoc =
      this.currentFile !== null
        ? (this.buffers.get(this.currentFile) ?? "")
        : "";
  }

  /** ユーザーがエディタで入力（IME 変換中でも変換外でも）。 */
  userType(text: string): void {
    assert.ok(this.currentFile !== null);
    this.editorDoc = text;
    this.buffers.set(this.currentFile, text);
    if (text !== this.saved.get(this.currentFile)) {
      this.dirty.add(this.currentFile);
    } else {
      this.dirty.delete(this.currentFile);
    }
  }

  startComposition(): void {
    this.composing = true;
  }

  endComposition(committedText?: string): void {
    if (committedText !== undefined) {
      this.userType(committedText);
    }
    this.composing = false;
    flushAfterComposition(this.afterComposition);
    if (this.pendingReplace !== null) {
      const pending = this.pendingReplace;
      this.pendingReplace = null;
      this.applyReplace(pending);
    }
  }

  applyReplace(r: PendingReplace): void {
    const decision = decideReplaceTransition({
      composing: this.composing,
      loadedFile: this.currentFile,
      currentDoc: this.editorDoc,
      lineBreak: "\n",
      replace: r,
    });
    if (decision.kind === "ignore_file_mismatch") return;
    if (decision.kind === "defer") {
      this.deferCount += 1;
      this.pendingReplace = coalescePendingReplace(
        this.pendingReplace,
        decision.pending,
      );
      return;
    }
    if (decision.kind === "skip") {
      this.skipCount += 1;
      const base = this.skipBases.get(r.file);
      rememberBase(this.mergeBases, r.file, base);
      this.buffers.set(r.file, decision.currentDoc);
      this.conflicts.set(r.file, { deleted: false });
      this.queuedReparse.push({
        file: r.file,
        text: decision.currentDoc,
        sessionId: this.sessionId,
      });
      return;
    }
    this.editorDoc = decision.nextDoc;
    this.buffers.set(r.file, decision.nextDoc);
    if (decision.nextDoc === this.saved.get(r.file)) {
      this.dirty.delete(r.file);
    }
  }

  /** `workspace-changed` イベントを受信（本番 `useWorkspaceSession.ts` と同一経路）。 */
  receiveWorkspaceChanged(event: WorkspaceChangedPayload): void {
    enqueueOrRunWhenIdle(this.composing, this.afterComposition, () => {
      const outcome = reduceMainWindowWorkspaceEvent(
        {
          currentSessionId: this.sessionId,
          lastEventDiskRevision: this.lastEventDiskRevision,
          snapshot: {
            files: this.files,
            currentFile: this.currentFile,
            dirty: this.dirty,
            conflicts: this.conflicts,
          },
        },
        event,
        {
          buffers: this.buffers,
          saved: this.saved,
          mergeBases: this.mergeBases,
        },
      );
      if (outcome.kind !== "applied") return;
      this.lastEventDiskRevision = outcome.nextDiskRevision;
      if (outcome.nextDiskRevision !== null) {
        this.diskRevision = Math.max(
          this.diskRevision ?? 0,
          outcome.nextDiskRevision,
        );
      }
      if (outcome.needsResync) {
        this.resyncCount += 1;
        this.pendingResync = true;
      }
      const next = outcome.result;
      this.files = [...next.files];
      this.currentFile = next.currentFile;
      this.dirty = new Set(next.dirty);
      this.conflicts = new Map(next.conflicts);
      for (const rep of next.reparse) {
        this.queuedReparse.push({
          file: rep.file,
          text: rep.text,
          sessionId: this.sessionId,
        });
      }
      for (const r of next.replacements) {
        this.skipBases.set(r.file, r.before);
        this.applyReplace({ file: r.file, text: r.text, expected: r.before });
      }
    });
  }

  /** `needsResync` 検知後のクリーン章スナップショット再同期（本番 `reconcileSnapshotCleanFiles` 使用）。 */
  reconcileSnapshot(snap: OpenedData): void {
    if (isStaleSessionResponse(snap.session_id, this.sessionId)) return;
    this.pendingResync = false;
    this.diskRevision = Math.max(this.diskRevision ?? 0, snap.disk_revision);
    const reconciled = reconcileSnapshotCleanFiles(
      {
        currentFile: this.currentFile,
        files: this.files,
        dirty: this.dirty,
        conflicts: this.conflicts,
      },
      {
        files: snap.files.map((f) => ({
          path: f.path,
          text: f.text,
          disk: f.disk,
          dirty: f.dirty,
        })),
      },
      { buffers: this.buffers, saved: this.saved },
    );
    this.files = [...reconciled.files];
    this.conflicts = new Map(reconciled.conflicts);
    for (const r of reconciled.replacements) {
      this.skipBases.set(r.file, r.before);
      this.applyReplace({ file: r.file, text: r.text, expected: r.before });
    }
  }

  /** 保存応答の適用（セッション不一致なら破棄。通知水線 `lastEventDiskRevision` は進めない）。 */
  applySaveResponse(
    originSessionId: number,
    file: string,
    sentText: string,
    resp: {
      readonly result: {
        readonly kind: "saved" | "conflict";
        readonly text?: string;
        readonly deleted?: boolean;
      };
      readonly disk_revision: number;
    },
  ): boolean {
    if (isStaleSessionResponse(originSessionId, this.sessionId)) return false;
    if (resp.result.kind === "conflict") {
      this.conflicts.set(file, { deleted: Boolean(resp.result.deleted) });
      return false;
    }
    const savedText = resp.result.text ?? sentText;
    this.saved.set(file, savedText);
    this.mergeBases.delete(file);
    this.diskRevision = Math.max(this.diskRevision ?? 0, resp.disk_revision);
    if (this.buffers.get(file) === sentText) {
      this.buffers.set(file, savedText);
      if (this.currentFile === file) this.editorDoc = savedText;
      this.dirty.delete(file);
    }
    return true;
  }
}

/** AI 別ウィンドウ（Win B）の実 TS 状態レプリカ（`AiWindow.tsx` / `useAiCompare.ts` 本番ロジック使用）。 */
class AiWindowSim {
  sessionId: number | null = null;
  wsEventDiskRevision: number | null = null;
  snapshotDiskRevision: number | null = null;
  readonly buffers = new Map<string, string>();
  readonly saved = new Map<string, string>();
  dirty = new Set<string>();
  compareGen = 0;
  compareResults: string[] = [];
  pendingSnapshotReload = false;
  proposalsBumps = 0;

  applySnapshot(snap: OpenedData | null): void {
    if (snap === null) {
      const hadProject = this.sessionId !== null;
      this.pendingSnapshotReload = false;
      this.sessionId = null;
      this.wsEventDiskRevision = null;
      this.snapshotDiskRevision = null;
      this.buffers.clear();
      this.saved.clear();
      this.dirty = new Set();
      if (hadProject) {
        this.compareGen += 1;
        this.compareResults = [];
      }
      return;
    }
    const decision = evaluateAiWindowSnapshot({
      currentSessionId: this.sessionId,
      lastSnapshotDiskRevision: this.snapshotDiskRevision,
      lastEventDiskRevision: this.wsEventDiskRevision,
      snapshot: {
        session_id: snap.session_id,
        disk_revision: snap.disk_revision,
      },
    });
    if (decision.kind === "ignore_stale_snapshot") return;

    const switched =
      this.sessionId !== null && this.sessionId !== snap.session_id;
    const isInitial = this.sessionId === null;
    this.sessionId = snap.session_id;
    this.snapshotDiskRevision = decision.nextSnapshotDiskRevision;
    if (switched || isInitial) {
      this.wsEventDiskRevision = snap.disk_revision;
    }
    this.pendingSnapshotReload = decision.needsFollowupReload;
    this.buffers.clear();
    this.saved.clear();
    this.dirty = new Set();
    for (const f of snap.files) {
      this.buffers.set(f.path, f.text);
      this.saved.set(f.path, f.disk ?? f.text);
      if (f.dirty) this.dirty.add(f.path);
    }
    if (switched) {
      this.compareGen += 1;
      this.compareResults = [];
    }
  }

  receiveWorkspaceChanged(event: WorkspaceChangedPayload): void {
    const decision = classifyAiWindowWorkspaceEvent(
      this.sessionId,
      this.wsEventDiskRevision,
      event,
    );
    if (decision.kind !== "apply") return;
    this.wsEventDiskRevision = decision.nextEventDiskRevision;
    if (decision.bumpProposals) this.proposalsBumps += 1;
    if (decision.needsSnapshotReload) {
      this.pendingSnapshotReload = true;
    }
  }

  receiveCompareSlotOutcome(
    originGen: number,
    originSessionId: number,
    cancelled: boolean,
    label: string,
  ): boolean {
    if (
      !shouldAcceptCompareSlotOutcome({
        gen: originGen,
        currentGen: this.compareGen,
        originSessionId,
        currentSessionId: this.sessionId,
        cancelled,
      })
    ) {
      return false;
    }
    this.compareResults.push(label);
    return true;
  }
}

/** 決定論的 PRNG（xorshift32）で仮想 IPC スケジュールを再現可能に生成する。 */
function makeRng(seed: number): () => number {
  let state = seed >>> 0 || 1;
  return () => {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    return (state >>> 0) / 0x100000000;
  };
}

const activeClients: RustHarnessClient[] = [];

async function startHarness(): Promise<RustHarnessClient> {
  const client = new RustHarnessClient(resolveHarnessBinary());
  activeClients.push(client);
  return client;
}

afterEach(async () => {
  while (activeClients.length > 0) {
    const client = activeClients.pop();
    if (client !== undefined) await client.close();
  }
});

describe("Rust↔TS 越境インターリーブ検証（本物 scn_dst_harness × 本番 TS reducer）", () => {
  it("list_actions メタ契約スキーマが全アクションを返し、初期不変条件が成立する", async () => {
    const rust = await startHarness();
    const schema = (await rust.call("list_actions")) as {
      version: number;
      actions: { name: string }[];
    };
    assert.equal(schema.version, 1);
    const names = new Set(schema.actions.map((a) => a.name));
    for (const required of [
      "open_project",
      "parse_buffer",
      "save_file",
      "external_disk_write",
      "begin_long_read",
      "commit_with_ticket",
      "ai_window_write_draft",
      "acquire_auto",
      "acquire_batch",
      "create_plan",
      "consume_plan",
      "register_production_undo",
      "run_production_undo",
      "check_invariants",
    ]) {
      assert.ok(
        names.has(required),
        `list_actions に ${required} がありません`,
      );
    }
    const inv = (await rust.call("check_invariants")) as { ok: boolean };
    assert.equal(inv.ok, true);
  });

  it("IME 変換中の外部変更は変換確定まで whenIdle で保留され、人手確定があればドラフト保護＋競合遷移する", async () => {
    const rust = await startHarness();
    const winA = new MainWindowSim();
    const winB = new AiWindowSim();

    const opened = (await rust.call("open_project", {
      project: "a",
      reset: true,
    })) as unknown as OpenedData;
    winA.load(opened);
    winB.applySnapshot(opened);
    const originalDoc = winA.editorDoc;

    // 1. Win A が日本語 IME 変換を開始（まだ確定前なので dirty=false、Rust も clean）
    winA.startComposition();

    // 2. 変換中に外部ツールが story/01_intro.scn を書き換え、Rust が Reloaded を発行
    const extText = `${PROJ_A_CH1_PREFIX}外部ツール追記。\n`;
    const extResp = (await rust.call("external_disk_write", {
      file: CH1,
      text: extText,
      notify_session_id: opened.session_id,
    })) as { workspace_changed: WorkspaceChangedPayload | null };
    assert.ok(extResp.workspace_changed !== null);

    // 3. Win A が変換中にイベント受信 → afterComposition に保留され編集中テキストは無傷
    winA.receiveWorkspaceChanged(extResp.workspace_changed);
    assert.equal(winA.editorDoc, originalDoc);
    assert.equal(winA.afterComposition.length, 1);

    // 4. ユーザーが日本語 IME を確定して本文を変更（dirty=true）→ flush で `applyWorkspaceChanges` が
    //    人手ドラフトを優先して conflict＋reparse に遷移させ、外部変更の無断上書きを防ぐ
    const userCommitted = `${PROJ_A_CH1_PREFIX}日本語変換で確定した文。\n`;
    winA.endComposition(userCommitted);
    assert.equal(winA.editorDoc, userCommitted);
    assert.equal(winA.conflicts.has(CH1), true);
    assert.equal(winA.saved.get(CH1), extText);
    assert.equal(winA.mergeBases.get(CH1), originalDoc);
    assert.ok(
      winA.queuedReparse.some(
        (r) => r.file === CH1 && r.text === userCommitted,
      ),
    );

    // 5. queuedReparse を Rust へ配送すると Rust 側でも人手ドラフトが保持され、
    //    Win B からの古い本文 AI 書き込みは拒否される
    for (const r of winA.queuedReparse.splice(0)) {
      await rust.call("parse_buffer", {
        file: r.file,
        text: r.text,
        expected_session_id: r.sessionId,
      });
    }
    const aiWrite = await rust.callRaw("ai_window_write_draft", {
      file: CH1,
      scene: "stub1",
      body: ["AI下書き。"],
      text: originalDoc,
      disk: originalDoc,
      expected_session_id: opened.session_id,
      owner: "ai",
    });
    assert.equal(aiWrite.ok, false);

    // 6. Rust 側不変条件はすべて成立
    const inv = (await rust.call("check_invariants")) as {
      ok: boolean;
      violations: string[];
    };
    assert.deepEqual(inv, { ok: true, violations: [] });
  });

  it("IME 変換中の直接置換要求は defer され、連続置換 A->B->C は coalesce されて誤競合なく適用／確定時は skip される", async () => {
    const rust = await startHarness();
    const winA = new MainWindowSim();
    const opened = (await rust.call("open_project", {
      project: "a",
      reset: true,
    })) as unknown as OpenedData;
    winA.load(opened);
    const docA = winA.editorDoc;
    const docB = `${PROJ_A_CH1_PREFIX}外部v2。\n`;
    const docC = `${PROJ_A_CH1_PREFIX}外部v3。\n`;

    // Case 1: 変換中に A->B と B->C が連続で defer され、変換キャンセル（無変化終了）なら C が skip=0 で適用される
    winA.startComposition();
    winA.skipBases.set(CH1, docA);
    winA.applyReplace({ file: CH1, text: docB, expected: docA });
    winA.applyReplace({ file: CH1, text: docC, expected: docB });
    assert.equal(winA.deferCount, 2);
    assert.equal(winA.editorDoc, docA);
    winA.endComposition();
    assert.equal(winA.editorDoc, docC);
    assert.equal(winA.skipCount, 0);
    assert.equal(winA.conflicts.size, 0);

    // Case 2: 変換中に defer された後、ユーザーが確定編集したら skip されてユーザー本文が残る
    const docD = `${PROJ_A_CH1_PREFIX}外部v4。\n`;
    const userEdit = `${PROJ_A_CH1_PREFIX}確定した人手入力。\n`;
    winA.startComposition();
    winA.skipBases.set(CH1, docC);
    winA.applyReplace({ file: CH1, text: docD, expected: docC });
    assert.equal(winA.deferCount, 3);
    winA.endComposition(userEdit);
    assert.equal(winA.editorDoc, userEdit);
    assert.equal(winA.skipCount, 1);
    assert.equal(winA.conflicts.has(CH1), true);
    assert.equal(winA.mergeBases.get(CH1), docC);
  });

  it("IME 変換中に本文が変わらず確定した場合は、保留されていた外部変更が安全に反映され Win A/B と Rust が一致する", async () => {
    const rust = await startHarness();
    const winA = new MainWindowSim();
    const winB = new AiWindowSim();

    const opened = (await rust.call("open_project", {
      project: "a",
      reset: true,
    })) as unknown as OpenedData;
    winA.load(opened);
    winB.applySnapshot(opened);

    winA.startComposition();
    const extText = `${PROJ_A_CH1_PREFIX}外部変更をそのまま取り込む。\n`;
    const extResp = (await rust.call("external_disk_write", {
      file: CH1,
      text: extText,
      notify_session_id: opened.session_id,
    })) as { workspace_changed: WorkspaceChangedPayload };
    winA.receiveWorkspaceChanged(extResp.workspace_changed);
    winB.receiveWorkspaceChanged(extResp.workspace_changed);

    // 変換キャンセル（テキスト無変化で終了）
    winA.endComposition();
    assert.equal(winA.editorDoc, extText);
    assert.equal(winA.conflicts.size, 0);
    assert.equal(winA.dirty.size, 0);

    // Win B は snapshot 再取得で完全一致
    assert.equal(winB.pendingSnapshotReload, true);
    const snap = (await rust.call("snapshot")) as { project: OpenedData };
    winB.applySnapshot(snap.project);
    assert.equal(winB.buffers.get(CH1), extText);
    assert.equal(
      winB.snapshotDiskRevision,
      extResp.workspace_changed.disk_revision,
    );
  });

  it("2 章跨ぎの順不同 workspace-changed と版飛びで Win A がスナップショット再同期し、旧版を破棄して両章が Rust と一致する", async () => {
    const rust = await startHarness();
    const winA = new MainWindowSim();
    const winB = new AiWindowSim();

    const opened = (await rust.call("open_project", {
      project: "a",
      reset: true,
    })) as unknown as OpenedData;
    winA.load(opened);
    winB.applySnapshot(opened);

    // CH1 外部変更（disk_revision = 2）と CH2 外部変更（disk_revision = 3）
    const ch1v2 = `${PROJ_A_CH1_PREFIX}第1章の外部変更。\n`;
    const ev2 = (
      (await rust.call("external_disk_write", {
        file: CH1,
        text: ch1v2,
        notify_session_id: opened.session_id,
      })) as { workspace_changed: WorkspaceChangedPayload }
    ).workspace_changed;
    assert.equal(ev2.disk_revision, 2);

    const ch2v3 = `${PROJ_A_CH2_PREFIX}第2章の外部変更。\n`;
    const ev3 = (
      (await rust.call("external_disk_write", {
        file: CH2,
        text: ch2v3,
        notify_session_id: opened.session_id,
      })) as { workspace_changed: WorkspaceChangedPayload }
    ).workspace_changed;
    assert.equal(ev3.disk_revision, 3);

    // 仮想 IPC で到着順を逆転（CH2 の ev3 が先に届き、CH1 の ev2 が遅れて届く）
    winA.receiveWorkspaceChanged(ev3);
    assert.equal(winA.resyncCount, 1);
    assert.equal(winA.pendingResync, true);
    assert.equal(winA.buffers.get(CH2), ch2v3);

    // needsResync に従ってスナップショット再同期を実行 → 抜けていた CH1 も最新へ追いつく！
    const snapA = (await rust.call("snapshot")) as { project: OpenedData };
    winA.reconcileSnapshot(snapA.project);
    assert.equal(winA.buffers.get(CH1), ch1v2);
    assert.equal(winA.editorDoc, ch1v2);
    assert.equal(winA.buffers.get(CH2), ch2v3);

    // 遅れて届いた ev2 は ignore_stale_revision で破棄され、巻き戻らない
    winA.receiveWorkspaceChanged(ev2);
    assert.equal(winA.buffers.get(CH1), ch1v2);
    assert.equal(winA.buffers.get(CH2), ch2v3);
    assert.equal(winA.lastEventDiskRevision, 3);

    // Win B：スナップショット適用が先でも通知水線を汚染せず、同一 rev の proposals 通知を取りこぼさない
    winB.applySnapshot(snapA.project);
    assert.equal(winB.snapshotDiskRevision, 3);
    assert.equal(winB.wsEventDiskRevision, 1);
    winB.receiveWorkspaceChanged({
      ...ev3,
      changes: [{ kind: "proposals" }],
    });
    assert.equal(winB.proposalsBumps, 1);
    assert.equal(winB.pendingSnapshotReload, true);

    // 古い rev 1 のスナップショットが遅延到着しても rev 3 の Win B を巻き戻さない
    winB.applySnapshot(opened);
    assert.equal(winB.snapshotDiskRevision, 3);
    assert.equal(winB.buffers.get(CH1), ch1v2);
    assert.equal(winB.buffers.get(CH2), ch2v3);
  });

  it("作品 A→B 切替・クローズ直後の遅延 parse_buffer・workspace-changed・並列比較 AI 応答が作品 B を一切汚染しない", async () => {
    const rust = await startHarness();
    const winA = new MainWindowSim();
    const winB = new AiWindowSim();

    const projA = (await rust.call("open_project", {
      project: "a",
      reset: true,
    })) as unknown as OpenedData;
    winA.load(projA);
    winB.applySnapshot(projA);

    // 作品 A で比較プランと 2 段階 LongTicket を作成
    const cmpGenAtA = winB.compareGen;
    const planA = (await rust.call("create_plan", {
      kind: "compare",
      owner: "ai",
      expected_session_id: projA.session_id,
    })) as { plan_id: string };
    const ticketA = (await rust.call("begin_long_read", {
      expected_session_id: projA.session_id,
      scope: "notes",
    })) as { ticket_id: string };

    // 作品 B へ切替（session_id が進む）
    const projB = (await rust.call("open_project", {
      project: "b",
      reset: true,
    })) as unknown as OpenedData;
    assert.ok(projB.session_id > projA.session_id);
    winA.load(projB);
    winB.applySnapshot(projB);
    const docBInitial = winA.editorDoc;

    // 作品 A 宛の遅延 IPC 群をすべて配送する：
    const staleParse = await rust.callRaw("parse_buffer", {
      file: CH1,
      text: "作品Aの遅延バッファ汚染",
      expected_session_id: projA.session_id,
    });
    assert.equal(staleParse.ok, false);

    const staleCommit = await rust.callRaw("commit_with_ticket", {
      ticket_id: ticketA.ticket_id,
      scope: "notes",
      guard: "both",
    });
    assert.equal(staleCommit.ok, false);

    const stalePlan = await rust.callRaw("consume_plan", {
      kind: "compare",
      plan_id: planA.plan_id,
      owner: "ai",
      slot_index: 0,
    });
    assert.equal(stalePlan.ok, false);

    const staleEvent: WorkspaceChangedPayload = {
      session_id: projA.session_id,
      disk_revision: 99,
      buffer_revision: 99,
      title: "作品A",
      changes: [{ kind: "reloaded", file: CH1, text: "作品Aの古い本文" }],
    };
    winA.receiveWorkspaceChanged(staleEvent);
    winB.receiveWorkspaceChanged(staleEvent);
    assert.equal(winA.editorDoc, docBInitial);
    assert.equal(winB.pendingSnapshotReload, false);

    const accepted = winB.receiveCompareSlotOutcome(
      cmpGenAtA,
      projA.session_id,
      false,
      "作品Aの遅延比較結果",
    );
    assert.equal(accepted, false);
    assert.deepEqual(winB.compareResults, []);

    // Win B で作品を閉じた（applySnapshot(null)）後も旧セッションの比較結果・通知を拒否
    const genAtB = winB.compareGen;
    winB.applySnapshot(null);
    assert.ok(winB.compareGen > genAtB);
    assert.equal(
      winB.receiveCompareSlotOutcome(
        genAtB,
        projB.session_id,
        false,
        "クローズ後遅延結果",
      ),
      false,
    );

    // Rust の作品 B 本文は無傷
    const snap = (await rust.call("snapshot")) as { project: OpenedData };
    assert.equal(snap.project.session_id, projB.session_id);
    assert.equal(snap.project.files[0]?.text, docBInitial);
  });

  it("正常系行 ID 自動採番・AI 下書き書込・ABA Undo・自律実行排他・本物 adopt_comments 単回 Undo がすべて成立する", async () => {
    const rust = await startHarness();
    const winA = new MainWindowSim();
    const opened = (await rust.call("open_project", {
      project: "a",
      reset: true,
    })) as unknown as OpenedData;
    winA.load(opened);

    // 1. 状態 A で LongTicket を発行
    const ticket = (await rust.call("begin_long_read", {
      expected_session_id: opened.session_id,
      scope: "notes",
    })) as { ticket_id: string; disk_revision: number };
    assert.equal(ticket.disk_revision, 1);

    // 2. Win A が編集＆保存（未採番行＋新行に実際に正の行 ID が自動採番されることを検証）
    const textB = `${opened.files[0]?.text ?? ""}保存する新行。\n`;
    winA.userType(textB);
    const saved = (await rust.call("save_file", {
      file: CH1,
      text: textB,
      disk: winA.saved.get(CH1),
      expected_session_id: opened.session_id,
    })) as {
      result: {
        kind: "saved";
        text: string;
        assigned: number;
        change: { path: string; before: string | null; after: string | null };
      };
      disk_revision: number;
    };
    assert.equal(saved.result.kind, "saved");
    assert.equal(saved.disk_revision, 2);
    assert.ok(
      saved.result.assigned >= 2,
      `未採番行への行 ID 自動採番が行われなかった: assigned=${saved.result.assigned}`,
    );
    assert.ok(saved.result.text.includes("^hu01"));
    winA.applySaveResponse(opened.session_id, CH1, textB, saved);

    // 3. Undo で状態 A に戻しても disk_revision は 3 へ単調増加し、状態 A の古い ticket は拒否される
    const restored = (await rust.call("restore_files", {
      changes: [saved.result.change],
      expected_session_id: opened.session_id,
    })) as { disk_revision: number };
    assert.equal(restored.disk_revision, 3);
    const staleCommit = await rust.callRaw("commit_with_ticket", {
      ticket_id: ticket.ticket_id,
      scope: "notes",
      guard: "disk",
    });
    assert.equal(staleCommit.ok, false);

    // 4. clean な状態での AI 別ウィンドウからの #stub1 下書き書込が正常成功する
    const snapAfterUndo = (await rust.call("snapshot")) as {
      project: OpenedData;
    };
    winA.load(snapAfterUndo.project);
    const cleanText = snapAfterUndo.project.files[0]?.text ?? "";
    const aiDraft = (await rust.call("ai_window_write_draft", {
      file: CH1,
      scene: "stub1",
      body: ["AIが書いた下書き本文。"],
      text: cleanText,
      disk: cleanText,
      expected_session_id: opened.session_id,
      owner: "ai",
    })) as { result: { kind: string; text?: string; ids?: string[] } };
    assert.equal(aiDraft.result.kind, "saved");
    assert.ok((aiDraft.result.ids?.length ?? 0) >= 1);
    assert.ok(aiDraft.result.text?.includes("AIが書いた下書き本文。"));

    // 5. 自律実行リース取得中は CH1 保存を拒否し、CH2 保存は許可し、バッチ同時取得を拒否
    const snapPostDraft = (await rust.call("snapshot")) as {
      project: OpenedData;
    };
    winA.load(snapPostDraft.project);
    const auto = (await rust.call("acquire_auto", {
      expected_session_id: opened.session_id,
      file: CH1,
      branch: false,
      settings: false,
    })) as { lease_id: string };
    const blockedSave = await rust.callRaw("save_file", {
      file: CH1,
      text: winA.editorDoc,
      disk: winA.saved.get(CH1),
      expected_session_id: opened.session_id,
    });
    assert.equal(blockedSave.ok, false);
    const blockedBatch = await rust.callRaw("acquire_batch", {
      kind: "inspect",
    });
    assert.equal(blockedBatch.ok, false);
    const allowedCh2 = await rust.callRaw("save_file", {
      file: CH2,
      text: winA.buffers.get(CH2) ?? "",
      disk: winA.saved.get(CH2),
      expected_session_id: opened.session_id,
    });
    assert.equal(allowedCh2.ok, true);
    await rust.call("release_auto", { lease_id: auto.lease_id });

    // 6. 本物 adopt_comments＋単回実制作 Undo トークンは 1 回成功（comments.yaml 消去復元）し、2 回目は拒否
    const undoReg = (await rust.call("register_production_undo", {
      expected_session_id: opened.session_id,
      line_id: "hu01",
      text: "演技メモ",
    })) as { undo_token: string; applied: string[] };
    assert.ok(undoReg.applied.includes("hu01"));
    const firstUndo = (await rust.call("run_production_undo", {
      expected_session_id: opened.session_id,
      undo_token: undoReg.undo_token,
    })) as { restored: boolean; comments_exists: boolean };
    assert.equal(firstUndo.restored, true);
    assert.equal(firstUndo.comments_exists, false);
    const secondUndo = await rust.callRaw("run_production_undo", {
      expected_session_id: opened.session_id,
      undo_token: undoReg.undo_token,
    });
    assert.equal(secondUndo.ok, false);
  });

  it("決定論シード仮想 IPC ファズ（25 シード × 16 ステップ = 400 実越境遷移＋終端収束検証）で不変条件違反 0 件", async () => {
    const rust = await startHarness();
    const winA = new MainWindowSim();
    const winB = new AiWindowSim();

    for (let seed = 1; seed <= 25; seed += 1) {
      const rng = makeRng(seed * 9973 + 17);
      let currentProject: "a" | "b" = "a";
      const opened = (await rust.call("open_project", {
        project: currentProject,
        reset: true,
        reset_leases: true,
      })) as unknown as OpenedData;
      winA.load(opened);
      winB.applySnapshot(opened);

      const inFlightEvents: WorkspaceChangedPayload[] = [];
      let staleSessionId: number | null = null;
      let activeAutoLease: string | null = null;

      const prefixFor = (proj: "a" | "b") =>
        proj === "b" ? PROJ_B_CH1_PREFIX : PROJ_A_CH1_PREFIX;
      const humanIdFor = (proj: "a" | "b") =>
        proj === "b" ? "^hb01" : "^hu01";

      const flushQueuedReparse = async () => {
        for (const r of winA.queuedReparse.splice(0)) {
          const env = await rust.callRaw("parse_buffer", {
            file: r.file,
            text: r.text,
            expected_session_id: r.sessionId,
          });
          if (r.sessionId === winA.sessionId) {
            assert.equal(
              env.ok,
              true,
              `seed=${seed}: queuedReparse が現行セッションで失敗: ${env.error}`,
            );
          }
        }
      };

      const deliverEvent = async (ev: WorkspaceChangedPayload) => {
        winA.receiveWorkspaceChanged(ev);
        if (!winA.composing) {
          await flushQueuedReparse();
          if (winA.pendingResync) {
            const snap = (await rust.call("snapshot")) as {
              project: OpenedData | null;
            };
            if (snap.project !== null) winA.reconcileSnapshot(snap.project);
            await flushQueuedReparse();
          }
        }
        winB.receiveWorkspaceChanged(ev);
        if (winB.pendingSnapshotReload) {
          const snap = (await rust.call("snapshot")) as {
            project: OpenedData | null;
          };
          winB.applySnapshot(snap.project);
        }
      };

      for (let step = 0; step < 16; step += 1) {
        const roll = rng();
        const curSid = winA.sessionId;
        assert.ok(curSid !== null);

        if (roll < 0.16) {
          // Win A 入力（IME 開始/終了を混ぜる）
          if (!winA.composing && rng() < 0.5) winA.startComposition();
          const line = `シード${seed}ステップ${step}の人間行。`;
          winA.userType(`${prefixFor(currentProject)}${line}\n`);
          if (!winA.composing) {
            const env = await rust.callRaw("parse_buffer", {
              file: CH1,
              text: winA.editorDoc,
              expected_session_id: curSid,
            });
            assert.equal(
              env.ok,
              true,
              `seed=${seed} step=${step}: parse_buffer が失敗: ${env.error}`,
            );
          }
        } else if (roll < 0.28) {
          // IME 確定
          if (winA.composing) {
            winA.endComposition();
            await flushQueuedReparse();
            if (winA.pendingResync) {
              const snap = (await rust.call("snapshot")) as {
                project: OpenedData | null;
              };
              if (snap.project !== null) winA.reconcileSnapshot(snap.project);
              await flushQueuedReparse();
            }
          }
        } else if (roll < 0.44) {
          // 保存試行（変換中は送らない本番規約を遵守）
          if (!winA.composing) {
            const textToSave = winA.editorDoc;
            const env = await rust.callRaw("save_file", {
              file: CH1,
              text: textToSave,
              disk: winA.saved.get(CH1) ?? null,
              expected_session_id: curSid,
            });
            if (activeAutoLease !== null) {
              assert.equal(
                env.ok,
                false,
                `seed=${seed} step=${step}: 自律中保存が許可された`,
              );
            } else {
              assert.equal(
                env.ok,
                true,
                `seed=${seed} step=${step}: 非自律中保存が予期せずエラー: ${env.error}`,
              );
              assert.ok(env.data !== undefined);
              winA.applySaveResponse(
                curSid,
                CH1,
                textToSave,
                env.data as {
                  result: {
                    kind: "saved" | "conflict";
                    text?: string;
                    deleted?: boolean;
                  };
                  disk_revision: number;
                },
              );
            }
          }
        } else if (roll < 0.6) {
          // 外部ディスク変更 → イベントを仮想 IPC キューへ積む（遅延・順不同配送）
          const ext = `${prefixFor(currentProject)}外部変更s${seed}-${step}。\n`;
          const env = await rust.call("external_disk_write", {
            file: CH1,
            text: ext,
            notify_session_id: curSid,
          });
          if (env.workspace_changed != null) {
            inFlightEvents.push(
              env.workspace_changed as WorkspaceChangedPayload,
            );
          }
        } else if (roll < 0.74 && inFlightEvents.length > 0) {
          // 仮想 IPC キューからランダム順（遅延・逆順再現）で Win A / Win B へ配送
          const idx = Math.floor(rng() * inFlightEvents.length);
          const ev = inFlightEvents.splice(idx, 1)[0];
          if (ev !== undefined) {
            await deliverEvent(ev);
          }
        } else if (roll < 0.84) {
          // 自律リースの取得／解放
          if (activeAutoLease === null) {
            const env = await rust.call("acquire_auto", {
              expected_session_id: curSid,
              file: CH1,
              branch: false,
              settings: false,
            });
            assert.equal(typeof env.lease_id, "string");
            activeAutoLease = env.lease_id as string;
          } else {
            await rust.call("release_auto", { lease_id: activeAutoLease });
            activeAutoLease = null;
          }
        } else if (roll < 0.92) {
          // 作品 A <-> B 切替＋遅延旧セッション要求の拒否検証
          if (activeAutoLease !== null) {
            await rust.call("release_auto", { lease_id: activeAutoLease });
            activeAutoLease = null;
          }
          staleSessionId = curSid;
          currentProject = currentProject === "a" ? "b" : "a";
          const nextOpened = (await rust.call("open_project", {
            project: currentProject,
            reset: true,
          })) as unknown as OpenedData;
          winA.load(nextOpened);
          winB.applySnapshot(nextOpened);
        } else if (staleSessionId !== null) {
          // 旧セッションからの遅延 parse_buffer が常に拒否されることを検証
          const staleEnv = await rust.callRaw("parse_buffer", {
            file: CH1,
            text: "旧セッション遅延汚染",
            expected_session_id: staleSessionId,
          });
          assert.equal(
            staleEnv.ok,
            false,
            `seed=${seed} step=${step}: 旧セッション parse_buffer が通ってしまった`,
          );
        }

        // 各ステップ終了時の共通不変条件
        const expectedHumanId = humanIdFor(currentProject);
        assert.ok(
          winA.editorDoc.includes(expectedHumanId),
          `seed=${seed} step=${step}: Win A の既存人間行 ID ${expectedHumanId} が消失した`,
        );
        const inv = (await rust.call("check_invariants")) as {
          ok: boolean;
          violations: string[];
        };
        assert.deepEqual(
          inv,
          { ok: true, violations: [] },
          `seed=${seed} step=${step}: Rust 不変条件違反`,
        );
      }

      // シード終端ドレイン：IME 終了・未配送イベント完全配送・再解析反映後に
      // Win A ↔ Win B ↔ Rust スナップショットの三者収束を検証する
      if (activeAutoLease !== null) {
        await rust.call("release_auto", { lease_id: activeAutoLease });
        activeAutoLease = null;
      }
      if (winA.composing) {
        winA.endComposition();
      }
      await flushQueuedReparse();
      while (inFlightEvents.length > 0) {
        const ev = inFlightEvents.shift();
        if (ev !== undefined) await deliverEvent(ev);
      }
      // 編集中だった未保存ドラフトが IME 中に留まっていた場合も確定済みとして Rust へ反映
      if (winA.dirty.has(CH1)) {
        await rust.call("parse_buffer", {
          file: CH1,
          text: winA.editorDoc,
          expected_session_id: winA.sessionId,
        });
      }
      const finalSnap = (await rust.call("snapshot")) as {
        project: OpenedData;
      };
      winA.reconcileSnapshot(finalSnap.project);
      winB.applySnapshot(finalSnap.project);

      assert.equal(winA.sessionId, finalSnap.project.session_id);
      assert.equal(winB.sessionId, finalSnap.project.session_id);
      const rustCh1 = finalSnap.project.files.find((f) => f.path === CH1);
      assert.ok(rustCh1 !== undefined);
      assert.equal(
        winA.editorDoc,
        rustCh1.text,
        `seed=${seed}: 終端収束後に Win A 本文と Rust 本文が不一致`,
      );
      assert.equal(
        winB.buffers.get(CH1),
        rustCh1.text,
        `seed=${seed}: 終端収束後に Win B 本文と Rust 本文が不一致`,
      );
      const finalInv = (await rust.call("check_invariants")) as {
        ok: boolean;
        violations: string[];
      };
      assert.deepEqual(finalInv, { ok: true, violations: [] });
    }
  });
});
