// Rust 実シリアライズ JSON フィクスチャ（app/test/fixtures/ipc-contract.{json,ts}）と
// ts-rs 生成 TypeScript 型（app/src/core/generated/index.ts）の契約テスト（T8-06 / D107）。
//
// `fixtures/ipc-contract.ts` は Rust の serde_json 実出力リテラルを `satisfies IpcContractFixture` で
// `tsc --noEmit` 時に構造検証しており、さらに本テストで JSON ファイルとの完全一致と実行時不変条件を検証する。

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import type {
  AiHistoryDetailDto,
  StorySkeletonsRequest,
} from "../src/core/generated/index.ts";
import type {
  DevSettings,
  MarkSceneReviewedResult,
  StaticScenesReport,
} from "../src/core/types.ts";
import {
  IPC_CONTRACT_FIXTURE,
  type IpcContractFixture,
} from "./fixtures/ipc-contract.ts";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const fixtureJsonPath = path.join(__dirname, "fixtures", "ipc-contract.json");
const fixtureFromJson: unknown = JSON.parse(
  fs.readFileSync(fixtureJsonPath, "utf8"),
);
const fixture: IpcContractFixture = IPC_CONTRACT_FIXTURE;

function assertSafeNumbers(value: unknown, pathLabel: string): void {
  if (typeof value === "number") {
    assert.ok(
      Number.isSafeInteger(value),
      `${pathLabel} must be a JS safe integer (< 2^53), got ${value}`,
    );
    return;
  }
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i += 1) {
      assertSafeNumbers(value[i], `${pathLabel}[${i}]`);
    }
    return;
  }
  if (value !== null && typeof value === "object") {
    for (const [k, v] of Object.entries(value)) {
      assertSafeNumbers(v, `${pathLabel}.${k}`);
    }
  }
}

describe("IPC DTO 契約（Rust serde_json 実出力 × ts-rs 生成型）", () => {
  it("型検証済み TS フィクスチャと生 JSON フィクスチャが完全一致する", () => {
    assert.deepEqual(fixtureFromJson, fixture);
  });

  it("すべての数値フィールドが JS 安全整数範囲内であり bigint を要求しない", () => {
    assertSafeNumbers(fixture, "fixture");
    assert.equal(Number.MAX_SAFE_INTEGER, 9_007_199_254_740_991);
    assert.equal(Number.isSafeInteger(Number.MAX_SAFE_INTEGER), true);
    assert.equal(Number.isSafeInteger(Number.MAX_SAFE_INTEGER + 1), false);
  });

  it("CommitMetaDto / SessionMetaDto / WorkspaceChangedEventDto の単調版メタ形状が一致する", () => {
    assert.equal(fixture.commit_meta.session_id, 1);
    assert.equal(fixture.commit_meta.disk_revision, 2);
    assert.equal(fixture.commit_meta.buffer_revision, 3);
    assert.deepEqual(fixture.commit_meta.changed_files, ["story/01_intro.scn"]);

    assert.equal(fixture.session_meta.session_id, 1);
    assert.equal(fixture.session_meta.root, "/tmp/project");

    assert.equal(fixture.workspace_changed_event.session_id, 1);
    assert.equal(fixture.workspace_changed_event.disk_revision, 2);
    assert.equal(fixture.workspace_changed_event.title, "作品");
    assert.ok(Array.isArray(fixture.workspace_changed_event.checks));
  });

  it("MarkSceneReviewedDto（null・enum kind・ReviewSummary）と types.ts 再エクスポートが一致する", () => {
    const res: MarkSceneReviewedResult = fixture.mark_scene_reviewed;
    assert.equal(res.updated, 2);
    assert.equal(res.summary.scenes.length, 1);
    assert.equal(res.summary.scenes[0]?.kind, "partial_unread");
    assert.equal(res.summary.scenes[0]?.route, null);
    assert.equal(res.summary.gate.blocked, false);
    assert.equal(res.summary.gate.message, null);
  });

  it("StaticScenesReportDto の Span タプル [start, end] と抜き取り確認候補が一致する", () => {
    const report: StaticScenesReport = fixture.static_scenes_report;
    assert.equal(report.static_scenes.length, 1);
    assert.deepEqual(report.static_scenes[0]?.span, [10, 42]);
    assert.equal(report.spot_checks[0]?.route, null);
  });

  it("3 骨格系 DTO（Request / Prepared / Result / AdoptionPlan）と SummaryChangeImpact の形状が一致する", () => {
    const req: StorySkeletonsRequest = fixture.story_skeletons_request;
    assert.equal(req.premise, "テスト前提");
    assert.equal(req.route_count, null);
    assert.equal(req.target_chars, 50_000);
    assert.equal(req.notes, null);

    // 省略フィールド付きリクエストも TS 型として受け入れられる
    const minimalReq: StorySkeletonsRequest = { premise: "最小" };
    assert.equal(minimalReq.premise, "最小");

    assert.equal(fixture.prepared_story_skeletons.problem, null);
    assert.equal(fixture.prepared_story_skeletons.estimated_input_tokens, 100);

    assert.equal(fixture.story_skeletons_result.usage.input_tokens, 120);
    assert.equal(fixture.story_skeletons_result.usage.cached_input_tokens, 20);
    assert.equal(fixture.story_skeletons_result.skeletons[0]?.title, "案1");

    assert.deepEqual(fixture.skeleton_adoption_plan.remapped_ids, [
      ["old", "s1"],
    ]);
    assert.equal(fixture.summary_change_impact.downstream_total, 1);
  });

  it("DevSettingsDto / HistoryDeleteDto / AiHistoryDetailDto の契約と null 許容が一致する", () => {
    const dev: DevSettings = fixture.dev_settings;
    assert.equal(dev.project, null);
    assert.equal(dev.measure_ipc, false);
    assert.equal(fixture.history_delete.removed, true);

    const detail: AiHistoryDetailDto = fixture.ai_history_detail;
    assert.deepEqual(detail.record, { id: "h1", task_id: "review" });
    assert.deepEqual(detail.resolved_findings, []);
    assert.equal(detail.live_translations, null);
    assert.equal(detail.live_acting_notes, null);
  });
});
