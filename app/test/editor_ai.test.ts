import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { EditorState, Text } from "@codemirror/state";
import { scn } from "@scn-studio/lezer-scn";
import { historyStatus, type RunResult } from "../src/ai/model.ts";
import {
  applyLineIdInlinePatch,
  buildContinuationInsert,
  buildContinueSceneRequest,
  buildRephraseSelectionRequest,
  buildReplaceRangePatch,
  detectMixedLineIds,
  extractLineIds,
  inlineLineKind,
  isRephraseSelectionRequest,
  parseRephraseSelectionRequest,
  stripLineIdFromLine,
} from "../src/editor/editorAi.ts";
import { lineIdGuard } from "../src/editor/lineid.ts";

describe("editor right-panel 1-click AI assist (T5-07)", () => {
  it("extracts and strips trailing line IDs accurately", () => {
    const sample = [
      "灯「おはよ、湊」 ^a1b3",
      "湊「眠いんだよ」 ^a1b4",
      "まだ保存していない行",
      "灯「もう一度」 ^a1b3",
      "短い行 ^ab",
    ].join("\n");
    assert.deepEqual(extractLineIds(sample), ["a1b3", "a1b4"]);
    assert.equal(
      stripLineIdFromLine("灯「おはよ、湊」 ^a1b3"),
      "灯「おはよ、湊」",
    );
    assert.equal(
      stripLineIdFromLine("まだ保存していない行"),
      "まだ保存していない行",
    );
  });

  it("detects mixed saved/unsaved content lines while ignoring directives and blank lines", () => {
    assert.equal(
      detectMixedLineIds("灯「おはよ」 ^a1b3\n\n@背景 屋上\n湊「眠い」 ^a1b4"),
      false,
    );
    assert.equal(detectMixedLineIds("灯「おはよ」 ^a1b3\n未保存の台詞"), true);
    assert.equal(detectMixedLineIds("未保存の行1\n未保存の行2"), false);
  });

  it("builds and parses rephrase selection and continue scene requests", () => {
    const rep = buildRephraseSelectionRequest({
      selection: "灯「おはよ」 ^a1b3\n湊「うす」 ^a1b4",
      direction: " 感情を強く ",
    });
    assert.equal(isRephraseSelectionRequest(rep), true);
    assert.equal(isRephraseSelectionRequest(null), false);
    assert.equal(isRephraseSelectionRequest('{"kind":"other"}'), false);
    assert.deepEqual(parseRephraseSelectionRequest(rep), {
      selection: "灯「おはよ」 ^a1b3\n湊「うす」 ^a1b4",
      lineIds: ["a1b3", "a1b4"],
    });
    assert.deepEqual(JSON.parse(rep), {
      kind: "rephrase_selection",
      selection: "灯「おはよ」 ^a1b3\n湊「うす」 ^a1b4",
      line_ids: ["a1b3", "a1b4"],
      direction: "感情を強く",
    });

    const cont = buildContinueSceneRequest({
      beforeCursor: "灯「おはよ」",
      afterCursor: "  ",
      direction: "余韻を残す",
      count: 3,
    });
    assert.deepEqual(JSON.parse(cont), {
      before_cursor: "灯「おはよ」",
      after_cursor: null,
      direction: "余韻を残す",
      count: 3,
    });
  });

  it("applies line-ID inline patches preserving indent and suffix, checking before, and placing cursor before ^id", () => {
    const doc = [
      "## 朝 #s010",
      "  灯「おはよ、湊」 ^a1b3",
      "湊「眠いな」 ^a1b4",
    ].join("\n");

    const patch = applyLineIdInlinePatch(
      doc,
      "^a1b3",
      "灯「おはよう、湊！」 ^a1b3",
      "灯「おはよ、湊」",
    );
    assert.ok(patch !== null);
    const updated =
      doc.slice(0, patch.from) + patch.insert + doc.slice(patch.to);
    assert.equal(
      updated,
      [
        "## 朝 #s010",
        "  灯「おはよう、湊！」 ^a1b3",
        "湊「眠いな」 ^a1b4",
      ].join("\n"),
    );
    // カーソルは隠し行ID（` ^a1b3`）の直前に置かれる。
    assert.equal(
      updated.slice(patch.cursorPos, patch.cursorPos + " ^a1b3".length),
      " ^a1b3",
    );

    // 元の行が変わっている（before 不一致）・空の before・行種別変更・改行・見出し・空案・不在・重複は拒否する（fail-closed、D103）。
    assert.equal(
      applyLineIdInlinePatch(doc, "a1b3", "灯「変更」", "すでに古い本文"),
      null,
    );
    assert.equal(applyLineIdInlinePatch(doc, "a1b3", "灯「変更」", null), null);
    assert.equal(
      applyLineIdInlinePatch(doc, "a1b3", "灯「変更」", "   "),
      null,
    );
    assert.equal(
      applyLineIdInlinePatch(
        doc,
        "a1b3",
        "- 選択肢に勝手に変えてしまう -> s010",
        "灯「おはよ、湊」",
      ),
      null,
    );
    assert.equal(
      applyLineIdInlinePatch(doc, "a1b3", "@背景 屋上", "灯「おはよ、湊」"),
      null,
    );
    assert.equal(
      applyLineIdInlinePatch(doc, "a1b3", "## 見出し #x", "灯「おはよ、湊」"),
      null,
    );
    assert.equal(
      applyLineIdInlinePatch(doc, "a1b3", "1行目\n2行目", "灯「おはよ、湊」"),
      null,
    );
    assert.equal(
      applyLineIdInlinePatch(doc, "a1b3", "   ", "灯「おはよ、湊」"),
      null,
    );
    assert.equal(
      applyLineIdInlinePatch(doc, "zzzz", "置換", "灯「おはよ、湊」"),
      null,
    );
    const dupDoc = "灯「A」 ^a1b3\n灯「B」 ^a1b3";
    assert.equal(
      applyLineIdInlinePatch(dupDoc, "a1b3", "灯「C」", "灯「A」"),
      null,
    );
  });

  it("handles CRLF CodeMirror EditorState cleanly for continuation inserts and multiline replace_range without corrupting line IDs", () => {
    const crlfSource =
      "## 朝 #s010\r\n灯「おはよ」 ^a1b3\r\n　まだ保存していない地の文。\r\n";
    let state = EditorState.create({
      doc: crlfSource,
      extensions: [
        scn(),
        EditorState.lineSeparator.of("\r\n"),
        lineIdGuard("writing"),
      ],
    });

    // 1. 行途中（`灯「おは` の直後）にカーソルがあっても、必ず行末へ丸めて CRLF 複数行を正しく挿入する。
    const midLinePos = state.doc.line(2).from + 4;
    const contPatch1 = buildContinuationInsert(
      state.doc.toString(),
      midLinePos,
      "湊「早いな」 ^ZZ99\n灯「うん」",
    );
    assert.ok(contPatch1 !== null);
    const contText1 = Text.of(contPatch1.lines);
    const tr1 = state.update({
      changes: { from: contPatch1.from, to: contPatch1.to, insert: contText1 },
      selection: { anchor: contPatch1.from + contText1.length },
    });
    state = tr1.state;
    const serialized1 = state.doc.sliceString(0, undefined, "\r\n");
    assert.equal(
      serialized1,
      "## 朝 #s010\r\n灯「おはよ」 ^a1b3\r\n湊「早いな」\r\n灯「うん」\r\n　まだ保存していない地の文。\r\n",
    );
    assert.equal(
      state.doc.line(2).text,
      "灯「おはよ」 ^a1b3",
      "line ID on line 2 must not be displaced",
    );

    // 2. 続けて 2 案目を挿入しても逆順にならず直後へ入る。
    const contPatch2 = buildContinuationInsert(
      state.doc.toString(),
      state.selection.main.head,
      "風が窓を揺らした。",
    );
    assert.ok(contPatch2 !== null);
    const contText2 = Text.of(contPatch2.lines);
    state = state.update({
      changes: { from: contPatch2.from, to: contPatch2.to, insert: contText2 },
      selection: { anchor: contPatch2.from + contText2.length },
    }).state;
    assert.equal(state.doc.line(5).text, "風が窓を揺らした。");

    // 3. 未保存行の replace_range は全角字下げを保ち、末尾行ID誤混入を除去し、CRLF を壊さない。
    const unsavedLine = state.doc.line(6);
    const repPatch = buildReplaceRangePatch(
      state.doc.toString(),
      unsavedLine.from,
      unsavedLine.to,
      unsavedLine.text,
      "朝の光が差し込んだ。 ^a1b3\nチャイムが遠くで鳴った。",
    );
    assert.ok(repPatch !== null);
    const repText = Text.of(repPatch.lines);
    state = state.update({
      changes: { from: repPatch.from, to: repPatch.to, insert: repText },
      selection: { anchor: repPatch.from + repText.length },
    }).state;
    assert.equal(state.doc.line(6).text, "　朝の光が差し込んだ。");
    assert.equal(state.doc.line(7).text, "チャイムが遠くで鳴った。");
    const serializedFinal = state.doc.sliceString(0, undefined, "\r\n");
    // 裸の LF が混入していないこと。
    assert.equal(serializedFinal.replace(/\r\n/g, "").includes("\n"), false);

    // 4. 行IDを含む範囲への replace_range や構造破壊行（## / ---）は拒否する。
    const savedLine = state.doc.line(2);
    assert.equal(
      buildReplaceRangePatch(
        state.doc.toString(),
        savedLine.from,
        savedLine.to,
        savedLine.text,
        "置換",
      ),
      null,
    );
    assert.equal(
      buildContinuationInsert(
        state.doc.toString(),
        state.selection.main.head,
        "## 勝手な見出し #bad\n本文",
      ),
      null,
    );
  });

  it("builds continuation inserts cleanly for empty cursor lines", () => {
    const doc = "灯「おはよ」\n\n湊「眠い」";
    const atEmpty = buildContinuationInsert(
      doc,
      "灯「おはよ」\n".length,
      "風が窓を揺らした。",
    );
    assert.ok(atEmpty !== null);
    assert.deepEqual(atEmpty.lines, ["風が窓を揺らした。"]);
    assert.equal(
      doc.slice(0, atEmpty.from) +
        atEmpty.lines.join("\n") +
        doc.slice(atEmpty.to),
      "灯「おはよ」\n風が窓を揺らした。\n湊「眠い」",
    );
    assert.equal(buildContinuationInsert(doc, 0, "  \n  "), null);
  });

  it("reports historyStatus cleanly for continuation_candidates", () => {
    const baseOk: Extract<RunResult, { readonly kind: "ok" }> = {
      kind: "ok",
      run: 1,
      scene: "s010",
      summary: null,
      summaryProblem: null,
      proposals: [],
      written: null,
      wroteOk: true,
      model: "m",
      branches: [],
      skeleton: [],
      ideas: [],
      ideaCandidates: [],
      fields: [],
      created: [],
      notes: [],
      continuationCandidates: [],
      unread: [],
      tokens: "50",
    };
    assert.equal(
      historyStatus(baseOk, 0, "continuation_candidates"),
      "続きの案なし",
    );
    assert.equal(
      historyStatus(
        { ...baseOk, unread: ["壊れたJSON"] },
        0,
        "continuation_candidates",
      ),
      "続きの案を読めません",
    );
    assert.equal(
      historyStatus(
        {
          ...baseOk,
          continuationCandidates: [
            { label: "感情を深める", reason: null, text: "灯「……」" },
            { label: "展開を動かす", reason: "次へ", text: "湊「行こう」" },
          ],
        },
        0,
        "continuation_candidates",
      ),
      "続きの案 2件",
    );
  });

  it("matches Rust proposal.rs line_kind rules for inline line-ID patches (T6-06)", () => {
    assert.equal(inlineLineKind("// メモ"), "comment");
    assert.equal(inlineLineKind("## 見出し #s001"), "heading");
    assert.equal(inlineLineKind("-> s002"), "jump");
    assert.equal(inlineLineKind("@背景 屋上"), "directive");
    assert.equal(inlineLineKind("- 選択肢 -> s002"), "option");
    assert.equal(inlineLineKind("---"), "meta");
    assert.equal(inlineLineKind("灯「おはよう」"), "text");
    assert.equal(inlineLineKind("　「おはよう」と呟いた。"), "text");

    const doc = [
      "## 朝 #s010",
      "　窓の外で鳥が鳴いた。 ^a1b3",
      "灯「おはよう」 ^a1b4",
      "- 返事をする -> s011 ^a1b5",
    ].join("\n");

    // 地の文を「…」終わりの表現へ書き換えても text→text なので受理される
    const okNarration = applyLineIdInlinePatch(
      doc,
      "a1b3",
      "　誰かが小さく「おはよう」と言った",
      "　窓の外で鳥が鳴いた。",
    );
    assert.ok(okNarration !== null);
    assert.equal(
      okNarration.insert,
      "　誰かが小さく「おはよう」と言った ^a1b3",
    );

    // テキスト行をコメント・命令・選択肢・ジャンプへ変える案は拒否される
    for (const bad of [
      "// コメント化",
      "@背景 教室",
      "-> s011",
      "- 選択肢化 -> s011",
      "---",
    ]) {
      assert.equal(
        applyLineIdInlinePatch(doc, "a1b4", bad, "灯「おはよう」"),
        null,
      );
    }

    // expectedBefore 欠落・空文字・不一致は拒否される
    assert.equal(applyLineIdInlinePatch(doc, "a1b4", "灯「おはよ」"), null);
    assert.equal(
      applyLineIdInlinePatch(doc, "a1b4", "灯「おはよ」", "  "),
      null,
    );
    assert.equal(
      applyLineIdInlinePatch(doc, "a1b4", "灯「おはよ」", "灯「こんばんは」"),
      null,
    );

    // 選択肢同士は受理、選択肢→テキストは拒否
    assert.ok(
      applyLineIdInlinePatch(
        doc,
        "a1b5",
        "- 元気に返事をする -> s011",
        "- 返事をする -> s011",
      ) !== null,
    );
    assert.equal(
      applyLineIdInlinePatch(
        doc,
        "a1b5",
        "返事をした。",
        "- 返事をする -> s011",
      ),
      null,
    );
  });
});
