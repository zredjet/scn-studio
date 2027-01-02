// 本文のエディタ（CodeMirror 6）。
//
// 日本語入力の規約（.claude/rules/frontend.md）：
// - 変換中は、解析の依頼をしない。入力が止まって200ミリ秒たち、変換中でなければ依頼する。
// - 変換中は、解析の結果（診断の下線）を反映しない。変換が終わってから反映する。
// - 変換中は、本文を置き換えない（保存で付いた行ID、外部の変更の読み込み直し）。変換が終わってから置き換える。
// - 変換中は、保存しない。保存のキーが押されていれば、変換が終わってから保存する。
// - 補完ウィンドウ、括弧の補い、正規化は、変換を確定した後にだけ動かす（complete.ts、typing.ts）。変換が始まったら
//   補完ウィンドウを閉じる。basicSetup は使わず、拡張を1つずつ選ぶ。
// 状態の作り方（本文を通知なしに変えないこと）は state.ts にある。
//
// 保存は1つずつ行う。保存を待つ間の編集は消さず、保存で付いた行IDをその後の本文に入れる（replace.ts の
// savedChanges）。保存を待つ間にもう一度保存のキーが押されたら、終わってからもう一度保存する。
//
// 表示は、執筆表示とソース表示を切り替える（D046）。切り替えても本文は変わらない（飾りと行番号が変わるだけ）。
//
// 定義へ移る（F12、Mod-クリック。navigate.ts）、クイックオープン（Mod-P）、カーソルのあるシーンの通知
// （文脈パネルとステータスバー）も、ここからアプリへ通知する（D047）。ここから再生（F5。T2-4）は、変換中は
// 通知しない。

import { closeCompletion } from "@codemirror/autocomplete";
import { isolateHistory } from "@codemirror/commands";
import { setDiagnostics } from "@codemirror/lint";
import {
  getSearchQuery,
  openSearchPanel,
  searchPanelOpen,
  setSearchQuery,
} from "@codemirror/search";
import {
  ChangeSet,
  Compartment,
  type Extension,
  Prec,
  Text,
} from "@codemirror/state";
import { closeHoverTooltips, EditorView, keymap } from "@codemirror/view";
import { scn } from "@scn-studio/lezer-scn";
import { type MutableRefObject, useEffect, useRef } from "react";
import {
  coalescePendingReplace,
  decideReplaceTransition,
} from "../app/workspaceSyncReducer.ts";
import { PositionMap } from "../core/position.ts";
import type {
  AssistData,
  Bracket,
  EditorSettings,
  IrDiagnostic,
  LineComment,
} from "../core/types.ts";
import { IS_MAC } from "../shell/palette.ts";
import { lineCommentMarks, lineComments } from "./comments.ts";
import { type AssistEnv, assistEnv, completion } from "./complete.ts";
import {
  applyLineIdInlinePatch,
  buildContinuationInsert,
  buildReplaceRangePatch,
} from "./editorAi.ts";
import { aiFindingLines, aiFindingMarks } from "./findings.ts";
import {
  type FindContext,
  type FindRanges,
  findContext,
  reopenFindPanel,
  setFindRanges,
} from "./findPanel.ts";
import { hoverDictionary } from "./hover.ts";
import { clampCursorOutsideLineId, historyRestore } from "./lineid.ts";
import { previewLine, setPreviewLine } from "./marker.ts";
import { type Definition, definitionAt } from "./navigate.ts";
import type { FindSpec } from "./projectSearch.ts";
import { aiLineMarks, aiLines, unreadAiLines } from "./provenance.ts";
import { replacement, savedChanges } from "./replace.ts";
import {
  createState,
  type Hooks,
  isComposing,
  lineBreakOf,
  matchLineBreaks,
  modeExtension,
  programmatic,
  toEditorDiagnostics,
  type ViewMode,
} from "./state.ts";
import { typewriterScroll } from "./typewriter.ts";
import { runAfterCommit, type TypingOptions, typingAssist } from "./typing.ts";
import { refreshWriting, sceneTitles } from "./writing.ts";

/** カーソルが止まってから、カーソルのある位置を通知するまでの時間（ミリ秒）。 */
const CURSOR_DELAY_MS = 150;

/** 入力が止まってから解析を依頼するまでの時間（ミリ秒）。 */
export const ANALYZE_DELAY_MS = 200;

/** あるファイルの、ある本文に対する診断。 */
export interface Analysis {
  readonly file: string;
  /** 解析した本文。エディタの本文と違えば（古ければ）反映しない。 */
  readonly text: string;
  readonly diagnostics: readonly IrDiagnostic[];
}

export interface Focus {
  /** エディタの位置（position.ts の PositionMap で求める）。 */
  readonly offset: number;
  /** 同じ位置へもう一度移るときのための通し番号。 */
  readonly seq: number;
  /** カーソルだけを動かし、エディタにフォーカスを入れない（ほかの画面で選んだシーン。T4-34）。 */
  readonly quiet?: boolean;
}

/** エディタの選択範囲・カーソル前後文脈スナップショット（T5-07 右パネル AI 支援用）。 */
export interface EditorSelectionSnapshot {
  readonly file: string;
  readonly from: number;
  readonly to: number;
  readonly head: number;
  readonly hasSelection: boolean;
  /** 選択範囲の本文（未選択時はカーソル行の本文）。 */
  readonly selectedText: string;
  readonly rangeFrom: number;
  readonly rangeTo: number;
  /** カーソル行の行末オフセット（続き挿入の基準）。 */
  readonly lineEnd: number;
  readonly lineNumber: number;
  /** カーソル直前までの本文抜粋。 */
  readonly beforeCursor: string;
  /** カーソル直後の本文抜粋。 */
  readonly afterCursor: string;
}

/** エディタへのインライン編集（言い換え反映・続き挿入・履歴部分復元。通常の `⌘Z` Undo 履歴に追加する。T5-07・T5-11）。 */
export interface EditorInlineEdit {
  readonly file: string;
  readonly seq: number;
  readonly openSeq: number;
  readonly mode:
    | "replace_range"
    | "replace_line_id"
    | "insert_continuation"
    | "replace_document";
  readonly from: number;
  readonly to: number;
  readonly expected: string | null;
  readonly lineId?: string | null;
  readonly expectedBefore?: string | null;
  readonly appliedKey?: string;
  readonly insert: string;
  readonly lines?: readonly string[];
}

/** 本文の置き換え（外部の変更の読み込み直し）。 */
export interface Replace {
  readonly file: string;
  readonly text: string;
  /**
   * エディタの本文がこれのときだけ置き換える（通知が届いてから置き換えるまでに編集していれば、置き換えずに
   * `onReplaceSkipped` を呼ぶ）。null ならいつも置き換える。
   */
  readonly expected: string | null;
  /** 同じ内容でもう一度置き換えるときのための通し番号。 */
  readonly seq: number;
}

/** 待っている保存。 */
interface Saving {
  readonly file: string;
  /** 保存を依頼した本文。 */
  readonly base: string;
  /** 保存を依頼してからの編集。 */
  since: ChangeSet;
  /** 保存を待つ間に別のファイルへ切り替えたときの、そのファイルの最後の本文と改行。 */
  detached: { readonly doc: Text; readonly lineBreak: string } | null;
  /** 保存を待つ間に、本文が読み込み直された。付いた行IDは入れない。 */
  skip: boolean;
  /** 書いた本文。まだ届いていなければ undefined、保存できなければ null。 */
  result: string | null | undefined;
}

interface Props {
  readonly file: string;
  /** そのファイルを開いたときの本文（保存していない編集を含む）。 */
  readonly text: string;
  /** ディスクの内容。これと違えば、保存していない変更がある（改行の種類はエディタにそろえて比べる）。 */
  readonly savedText: string;
  readonly brackets: readonly Bracket[];
  /** 表示（執筆表示かソース表示か）。 */
  readonly viewMode: ViewMode;
  /** シーンIDと題名（執筆表示で、ジャンプに題名を添える。補完のシーンIDの候補）。 */
  readonly titles: ReadonlyMap<string, string>;
  /** 補完の材料（D047）。開いていなければ null。 */
  readonly assist: AssistData | null;
  /** 入力補助の設定（`project.toml` の `[editor]`）。 */
  readonly editorSettings: EditorSettings;
  readonly analysis: Analysis | null;
  readonly focus: Focus | null;
  readonly replace: Replace | null;
  /** 入力が止まり、変換中でないときに呼ぶ。本文を保存せずに解析を依頼する。 */
  readonly onIdle: (file: string, text: string) => void;
  /** 変換が始まった（true）、終わった（false）。 */
  readonly onComposingChange: (composing: boolean) => void;
  /** 保存していない変更があるか（人が編集したら、すぐに true を通知する）。 */
  readonly onDirty: (file: string, dirty: boolean) => void;
  /** 保存する（変換中は呼ばない）。書いた本文を返す。保存できなければ null。 */
  readonly onSave: (file: string, text: string) => Promise<string | null>;
  /** 読み込み直しの通知が届いてから置き換えるまでに編集していたので、置き換えなかった。 */
  readonly onReplaceSkipped: (file: string, text: string) => void;
  /** 表示の切り替えのキーが押された。 */
  readonly onToggleView: (file: string) => void;
  /** カーソルが止まった（エディタの位置）。変換中は通知しない。 */
  readonly onCursor: (file: string, offset: number) => void;
  /** 選択範囲・カーソル前後文脈の通知（T5-07 右パネル AI 支援用。変換中は通知しない）。 */
  readonly onSelection?: (snapshot: EditorSelectionSnapshot | null) => void;
  /** 作品セッションの通し番号（作品切替後の古いインライン編集再生を防ぐ）。 */
  readonly openSeq?: number;
  /** 右パネル AI 支援からのインライン編集（言い換え反映・続き挿入。T5-07）。 */
  readonly inlineEdit?: EditorInlineEdit | null;
  /** 現在のライブ本文（CRLF 保持）を同期取得するリーダー（履歴比較用。T5-11）。 */
  readonly docReaderRef?: MutableRefObject<(() => string | null) | null>;
  /** 履歴部分復元を同期実行し、成功／失敗をモーダルへ即返すハンドル（T5-11）。 */
  readonly applyDocumentRef?: MutableRefObject<
    | ((
        file: string,
        expected: string,
        lines: readonly string[],
      ) =>
        | { readonly ok: true }
        | { readonly ok: false; readonly message: string })
    | null
  >;
  /** ミニステージの「再生 (F5)」から現在のライブカーソル位置＋IME ガード付きで再生を呼ぶハンドル（T5-10）。 */
  readonly playHereLiveRef?: MutableRefObject<(() => void) | null>;
  readonly onInlineEditResult?: (
    seq: number,
    ok: boolean,
    message: string,
    appliedKey?: string,
  ) => void;
  /** 定義へ移る（F12、Mod-クリック）。 */
  readonly onDefinition: (definition: Definition) => void;
  /** クイックオープンのキー（Mod-P）が押された。 */
  readonly onQuickOpen: () => void;
  /** ここから再生のキー（F5）が押された（エディタの位置）。 */
  readonly onPlayHere?: (file: string, offset: number) => void;
  /** 名前の変更のキー（F2）が押された（エディタの位置と、今の本文。T2-8）。 */
  readonly onRename?: (file: string, offset: number, text: string) => void;
  /** タイプライタースクロール（カーソルの行を縦の中央に置く。T2-8）。 */
  readonly typewriter?: boolean;
  /** AIが書いた行（行IDから、今の出自 `ai`・`ai-edited`。T3-4）。マークを付ける。 */
  readonly aiLines?: ReadonlyMap<string, string>;
  /** 未読のAI生成行IDの集合（T7-05・D106）。null なら既読・未読を区別しない。 */
  readonly unreadAiLines?: ReadonlySet<string> | null;
  /** AIの指摘のある行（行IDから、指摘の文。T3-7）。マークを付ける。 */
  readonly aiFindings?: ReadonlyMap<string, string>;
  /** 行コメントのある行（行IDからコメント。T5-15）。マークを付ける。 */
  readonly commentLines?: ReadonlyMap<string, LineComment>;
  /** プレビュー中の行（「エディタと同期」。T1-11）。ほかのファイルならマークを付けない。 */
  readonly previewLine?: {
    readonly file: string;
    readonly offset: number;
  } | null;
  /** 検索と置換の欄を開く依頼（ヘッダーバーの検索のボタン。増えたら開く。T4-18）。 */
  readonly openSearch?: number;
  /** 保存を依頼する（変わったら今のファイルを保存する。保存の確認の「保存する」。T4-20）。 */
  readonly saveRequest?: number;
  /** このエディタが画面に表示されているか（非表示中に戻ってきた古い定義移動応答を抑止する）。 */
  readonly visible?: boolean;
  /**
   * 検索の欄の「本文だけ」と「このシーン」と「すべての章」（T4-22）。範囲はこの章のバイト位置で、ここでエディタの
   * 位置にする。
   */
  readonly find?: {
    /** この章の本文の範囲と、範囲を作ったときの本文（エディタの本文が同じときだけ入れる）。読んでいなければ null。 */
    readonly body: {
      readonly ranges: readonly (readonly [number, number])[];
      readonly source: string;
    } | null;
    /** 今のシーンの範囲と、範囲を求めたときの本文。 */
    readonly scene: {
      readonly start: number;
      readonly end: number;
      readonly source: string;
    } | null;
    readonly onFindAll: (spec: FindSpec | null) => void;
    readonly onNeedRanges: () => void;
    readonly onClosed: () => void;
  };
}

/** AIが書いた行が無いとき（毎回新しい Map を作らないため）。 */
const NO_AI_LINES: ReadonlyMap<string, string> = new Map();
/** 行コメントが無いとき。 */
const NO_COMMENT_LINES: ReadonlyMap<string, LineComment> = new Map();

export function Editor({
  file,
  text,
  savedText,
  brackets,
  viewMode,
  titles,
  assist,
  editorSettings,
  analysis,
  focus,
  replace,
  onIdle,
  onComposingChange,
  onDirty,
  onSave,
  onReplaceSkipped,
  onToggleView,
  onCursor,
  onSelection,
  openSeq = 0,
  inlineEdit = null,
  docReaderRef,
  applyDocumentRef,
  playHereLiveRef,
  onInlineEditResult,
  onDefinition,
  onQuickOpen,
  onPlayHere,
  onRename,
  typewriter = false,
  aiLines: aiLineMap = NO_AI_LINES,
  unreadAiLines: unreadAiLineSet = null,
  aiFindings: aiFindingMap = NO_AI_LINES,
  commentLines: commentLineMap = NO_COMMENT_LINES,
  previewLine: preview = null,
  openSearch = 0,
  saveRequest = 0,
  visible = true,
  find,
}: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  useEffect(() => {
    if (docReaderRef === undefined) return;
    docReaderRef.current = () => view.current?.state.sliceDoc() ?? null;
    return () => {
      docReaderRef.current = null;
    };
  }, [docReaderRef]);
  useEffect(() => {
    if (applyDocumentRef === undefined) return;
    applyDocumentRef.current = (targetFile, expected, lines) => {
      const v = view.current;
      const current = loaded.current;
      if (v === null || current === null || current.file !== targetFile) {
        return {
          ok: false,
          message: "別の章が開かれているため履歴を反映できませんでした。",
        };
      }
      if (isComposing(v)) {
        return {
          ok: false,
          message:
            "日本語入力の変換中は本文へ反映できません。確定してからもう一度押してください。",
        };
      }
      if (v.state.sliceDoc() !== expected) {
        return {
          ok: false,
          message:
            "本文が変更されていたため履歴を反映できませんでした。履歴を開き直してください。",
        };
      }
      const safeLines = lines.length === 0 ? [""] : lines;
      const insertText = Text.of(safeLines);
      const rawAnchor = Math.min(
        v.state.selection.main.head,
        insertText.length,
      );
      const anchor =
        props.current.viewMode === "writing"
          ? clampCursorOutsideLineId(insertText, rawAnchor)
          : rawAnchor;
      v.dispatch({
        changes: { from: 0, to: v.state.doc.length, insert: insertText },
        selection: { anchor },
        annotations: [historyRestore.of(true), isolateHistory.of("full")],
      });
      v.focus();
      return { ok: true };
    };
    return () => {
      applyDocumentRef.current = null;
    };
  }, [applyDocumentRef]);
  useEffect(() => {
    if (playHereLiveRef === undefined) return;
    playHereLiveRef.current = () => {
      const v = view.current;
      const current = loaded.current;
      if (v === null || current === null || isComposing(v)) return;
      props.current.onPlayHere?.(current.file, v.state.selection.main.head);
    };
    return () => {
      playHereLiveRef.current = null;
    };
  }, [playHereLiveRef]);
  const language = useRef(new Compartment());
  const mode = useRef(new Compartment());
  const titleSet = useRef(new Compartment());
  const assistSet = useRef(new Compartment());
  const typewriterSet = useRef(new Compartment());
  const aiLineSet = useRef(new Compartment());
  const unreadAiSet = useRef(new Compartment());
  const aiFindingSet = useRef(new Compartment());
  const commentLineSet = useRef(new Compartment());
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const cursorTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** 変換で入った範囲（変換中の編集に合わせてずらす。始まりは前へ、終わりは後ろへ広げる）。 */
  const composed = useRef<{ from: number; to: number } | null>(null);
  /** 変換が終わって、確定の後の入力補助を待っている範囲。 */
  const committed = useRef<{ from: number; to: number } | null>(null);
  /** 変換中に届いて、まだ反映していない診断。 */
  const deferred = useRef<Analysis | null>(null);
  /** 変換中に届いて、まだ適用していない置き換え。 */
  const deferredReplace = useRef<Replace | null>(null);
  /** エディタに今入っている本文のファイルと、最後に解析へ送った（または読み込んだ）本文。 */
  const loaded = useRef<{ file: string; sent: string } | null>(null);
  /** 保存していない変更があると通知したか。 */
  const dirtyReported = useRef(false);
  const saving = useRef<Saving | null>(null);
  /** 保存を待つ間に、もう一度保存のキーが押された。 */
  const saveAgain = useRef(false);
  /** 変換中に保存のキーが押された。 */
  const saveAfterComposition = useRef(false);
  // 効果やコールバックの中では、作り直さずに最新の値を読む。
  const props = useRef({
    file,
    text,
    savedText,
    brackets,
    viewMode,
    titles,
    assist,
    editorSettings,
    onIdle,
    onComposingChange,
    onDirty,
    onSave,
    onReplaceSkipped,
    onToggleView,
    onCursor,
    onSelection,
    openSeq,
    onInlineEditResult,
    onDefinition,
    onQuickOpen,
    onPlayHere,
    onRename,
    typewriter,
    aiLineMap,
    unreadAiLineSet,
    aiFindingMap,
    commentLineMap,
    visible,
    find,
  });
  props.current = {
    file,
    text,
    savedText,
    brackets,
    viewMode,
    titles,
    assist,
    editorSettings,
    onIdle,
    onComposingChange,
    onDirty,
    onSave,
    onReplaceSkipped,
    onToggleView,
    onCursor,
    onSelection,
    openSeq,
    onInlineEditResult,
    onDefinition,
    onQuickOpen,
    onPlayHere,
    onRename,
    typewriter,
    aiLineMap,
    unreadAiLineSet,
    aiFindingMap,
    commentLineMap,
    visible,
    find,
  };

  /** 検索の欄が App へ通知する先（いつも最新の props を呼ぶ。T4-22）。 */
  const findContextValue: FindContext = {
    onFindAll: (spec) => props.current.find?.onFindAll(spec),
    onNeedRanges: () => props.current.find?.onNeedRanges(),
    onClosed: () => props.current.find?.onClosed(),
  };

  /**
   * 検索の欄の範囲（本文と今のシーン）の入れ替え。範囲を作ったときの本文とエディタの本文が同じときだけ、エディタの
   * 位置にして入れる（違えば、入れてある範囲を編集に合わせてずらしたまま使う）。変換中は、終わってから入れる。
   */
  const pendingFind = useRef(false);
  const applyFind = () => {
    const v = view.current;
    if (v === null) return;
    if (isComposing(v)) {
      pendingFind.current = true;
      return;
    }
    pendingFind.current = false;
    const f = props.current.find;
    const doc = v.state.sliceDoc();
    // 範囲を作った本文がエディタの本文と同じとき（改行の種類だけ違うものも。診断と同じ）だけ、その本文で変換する
    // （PositionMap はどの改行も1つの位置に数える）。
    const mapFor = (source: string): PositionMap | null =>
      source === doc || matchLineBreaks(source, v.state.lineBreak) === doc
        ? new PositionMap(source)
        : null;
    const at = (map: PositionMap, byte: number) =>
      map.byteToUtf16(Math.min(byte, map.byteLength));
    const update: { -readonly [K in keyof FindRanges]?: FindRanges[K] } = {};
    if (f?.body == null) update.body = null;
    else {
      const map = mapFor(f.body.source);
      if (map !== null)
        update.body = f.body.ranges.map(
          ([a, b]) => [at(map, a), at(map, b)] as const,
        );
    }
    if (f?.scene == null) update.scene = null;
    else {
      const map = mapFor(f.scene.source);
      if (map !== null)
        update.scene = [at(map, f.scene.start), at(map, f.scene.end)];
    }
    if (Object.keys(update).length > 0)
      v.dispatch({ effects: setFindRanges.of(update) });
  };

  /** 補完に要るもの。 */
  const assistEnvOf = (): AssistEnv => ({
    data: props.current.assist,
    file: props.current.file,
    scenes: [...props.current.titles].map(([id, title]) => ({ id, title })),
    brackets: props.current.brackets,
  });
  const typingOptions = (): TypingOptions => ({
    brackets: props.current.brackets,
    editor: props.current.editorSettings,
  });

  /** カーソルが止まったら、その位置と選択スナップショットを通知する。変換中は通知しない。 */
  const scheduleCursor = () => {
    if (cursorTimer.current !== null) clearTimeout(cursorTimer.current);
    cursorTimer.current = setTimeout(() => {
      cursorTimer.current = null;
      const v = view.current;
      const current = loaded.current;
      if (v === null || current === null || isComposing(v)) return;
      const sel = v.state.selection.main;
      props.current.onCursor(current.file, sel.head);
      if (props.current.onSelection !== undefined) {
        const doc = v.state.doc;
        const headLine = doc.lineAt(sel.head);
        const hasSelection = sel.from !== sel.to;
        const rangeFrom = hasSelection ? sel.from : headLine.from;
        let rangeTo = hasSelection ? sel.to : headLine.to;
        // 執筆表示では clampSelection が末尾の隠し行ID（` ^xxxx`）の手前で選択終端を止める。
        // 終端行の残りが末尾の行IDだけなら行末まで含め、行IDの取りこぼし・二重付与を防ぐ。
        if (hasSelection) {
          const rawEndLine = doc.lineAt(sel.to);
          const endLine =
            sel.to > sel.from && sel.to === rawEndLine.from
              ? doc.line(rawEndLine.number - 1)
              : rawEndLine;
          if (sel.to <= endLine.to) {
            const trailing = endLine.text.slice(sel.to - endLine.from);
            if (/^[\t ]+\^[a-z0-9]{4,12}[\t ]*$/.test(trailing)) {
              rangeTo = endLine.to;
            }
          }
        }
        const beforeStart = Math.max(0, headLine.to - 1400);
        const afterEnd = Math.min(doc.length, headLine.to + 500);
        props.current.onSelection({
          file: current.file,
          from: sel.from,
          to: sel.to,
          head: sel.head,
          hasSelection,
          selectedText: doc.sliceString(rangeFrom, rangeTo),
          rangeFrom,
          rangeTo,
          lineEnd: headLine.to,
          lineNumber: headLine.number,
          beforeCursor: doc.sliceString(beforeStart, headLine.to),
          afterCursor: doc.sliceString(headLine.to, afterEnd),
        });
      }
    }, CURSOR_DELAY_MS);
  };

  /** 定義へ移る（非同期 IPC の古い応答を捨てるための通し番号）。 */
  const defSeq = useRef(0);
  // 画面を離れたら進行中の定義移動リクエストを無効化し、ホバー辞書を閉じる。
  // 全編／章ビューからシーン表示へ戻ったときは、display: none 中の計測ずれを直すため requestMeasure() を呼ぶ。
  const prevVisibleRef = useRef(visible);
  useEffect(() => {
    const wasVisible = prevVisibleRef.current;
    prevVisibleRef.current = visible;
    if (!visible) {
      defSeq.current += 1;
      view.current?.dispatch({ effects: closeHoverTooltips });
    } else if (!wasVisible) {
      const v = view.current;
      if (v !== null) {
        v.requestMeasure();
        if (focus !== null) {
          const offset = Math.min(focus.offset, v.state.doc.length);
          v.dispatch({
            effects: EditorView.scrollIntoView(offset, {
              y: "start",
              yMargin: 24,
            }),
          });
        }
      }
    }
  }, [visible, focus]);

  /** 定義へ移る（変換中は動かさない。T5-02 で scn-lang::navigate へ一本化）。 */
  const goToDefinition = (v: EditorView, pos: number): boolean => {
    const current = loaded.current;
    if (current === null || isComposing(v) || !props.current.visible)
      return false;
    const seq = ++defSeq.current;
    const filePath = current.file;
    const textNow = v.state.sliceDoc();
    void definitionAt(filePath, textNow, pos).then((found) => {
      if (
        found === null ||
        seq !== defSeq.current ||
        !props.current.visible ||
        loaded.current?.file !== filePath
      )
        return;
      const curView = view.current;
      if (
        curView === null ||
        isComposing(curView) ||
        curView.state.sliceDoc() !== textNow
      )
        return;
      props.current.onDefinition(found);
    });
    return true;
  };

  /** エディタが足す拡張（入力補助、補完、定義へ移る操作、カーソルの通知）。 */
  const extras = (): Extension => [
    previewLine(),
    aiLineSet.current.of(aiLines.of(props.current.aiLineMap)),
    unreadAiSet.current.of(unreadAiLines.of(props.current.unreadAiLineSet)),
    aiLineMarks(),
    aiFindingSet.current.of(aiFindingLines.of(props.current.aiFindingMap)),
    aiFindingMarks(),
    commentLineSet.current.of(lineComments.of(props.current.commentLineMap)),
    lineCommentMarks(),
    typewriterSet.current.of(
      props.current.typewriter === true ? typewriterScroll() : [],
    ),
    assistSet.current.of(assistEnv.of(assistEnvOf())),
    findContext.of(findContextValue),
    completion(),
    hoverDictionary({
      getFile: () => loaded.current?.file ?? null,
      isVisible: () => props.current.visible,
      onOpenDefinition: (v, pos) => {
        goToDefinition(v, pos);
      },
    }),
    typingAssist(typingOptions),
    Prec.high(
      keymap.of([
        {
          key: "F12",
          run: (v) => goToDefinition(v, v.state.selection.main.head),
        },
        {
          key: "Mod-p",
          preventDefault: true,
          run: () => {
            props.current.onQuickOpen();
            return true;
          },
        },
        {
          key: "F2",
          preventDefault: true,
          run: (v) => {
            const current = loaded.current;
            if (current === null || isComposing(v)) return true;
            // 本文は改行をそのまま（CRLF も）渡す（`doc.toString()` は `\n` でつなぐ）。
            props.current.onRename?.(
              current.file,
              v.state.selection.main.head,
              v.state.sliceDoc(),
            );
            return true;
          },
        },
        {
          key: "F5",
          preventDefault: true,
          run: (v) => {
            const current = loaded.current;
            if (current === null || isComposing(v)) return true;
            props.current.onPlayHere?.(
              current.file,
              v.state.selection.main.head,
            );
            return true;
          },
        },
      ]),
    ),
    EditorView.domEventHandlers({
      mousedown: (event, v) => {
        if (event.button !== 0) return false;
        // macOS は ⌘+クリックだけ（Ctrl+クリックのコンテキストメニューを奪わない）。他 OS は Ctrl+クリック。
        const modClick = IS_MAC
          ? event.metaKey && !event.ctrlKey
          : event.ctrlKey && !event.metaKey;
        if (!modClick || event.altKey || event.shiftKey) return false;
        if (isComposing(v) || !props.current.visible) return false;
        // 執筆表示のジャンプのラベル（シーンIDのマークがある）。
        const target = event.target as HTMLElement | null;
        const ref =
          target?.closest<HTMLElement>("[data-scene-ref]")?.dataset.sceneRef;
        if (ref !== undefined) {
          defSeq.current += 1;
          props.current.onDefinition({ kind: "scene_ref", id: ref });
          event.preventDefault();
          return true;
        }
        const pos = v.posAtCoords({ x: event.clientX, y: event.clientY });
        if (pos === null) return false;
        // 地の文など定義の無い場所のクリックを握りつぶさないよう、既定のカーソル移動は止めずに問い合わせる。
        void goToDefinition(v, pos);
        return false;
      },
    }),
    EditorView.updateListener.of((update) => {
      if (update.selectionSet || update.docChanged) {
        defSeq.current += 1;
        scheduleCursor();
      }
    }),
  ];

  /** 今の設定で、エディタの状態を作る。 */
  const makeState = (doc: string) =>
    createState(
      doc,
      props.current.brackets,
      language.current,
      stableHooks.current,
      {
        mode: props.current.viewMode,
        modeCompartment: mode.current,
        titles: props.current.titles,
        titlesCompartment: titleSet.current,
        extra: extras(),
      },
    );

  /** 保存していない変更があるかを、本文とディスクの内容を比べて通知する。 */
  const reportDirty = () => {
    const v = view.current;
    const current = loaded.current;
    if (v === null || current === null) return;
    const doc = v.state.sliceDoc();
    const disk = props.current.savedText;
    const dirty =
      doc !== disk && doc !== matchLineBreaks(disk, v.state.lineBreak);
    dirtyReported.current = dirty;
    props.current.onDirty(current.file, dirty);
  };

  /** 診断を反映する。変換中なら、変換が終わるまで待つ。本文が変わっていれば、古いので捨てる。 */
  const apply = (result: Analysis) => {
    const v = view.current;
    if (v === null || result.file !== loaded.current?.file) return;
    if (isComposing(v)) {
      deferred.current = result;
      return;
    }
    deferred.current = null;
    // 改行の種類をそろえて読み込んだ本文でも、エディタの位置は同じ（改行はどれも1つに数える）。
    const doc = v.state.sliceDoc();
    if (
      doc !== result.text &&
      doc !== matchLineBreaks(result.text, v.state.lineBreak)
    ) {
      return;
    }
    v.dispatch(
      setDiagnostics(
        v.state,
        toEditorDiagnostics(result.text, result.diagnostics),
      ),
    );
  };

  /** 本文を置き換える（読み込み直し）。変換中なら、変換が終わるまで待つ。 */
  const applyReplace = (r: Replace) => {
    const v = view.current;
    const current = loaded.current;
    if (v === null || current === null) return;
    const before = v.state.sliceDoc();
    const lineBreak = v.state.lineBreak;
    const decision = decideReplaceTransition({
      composing: isComposing(v),
      loadedFile: current.file,
      currentDoc: before,
      lineBreak,
      replace: r,
    });
    if (decision.kind === "ignore_file_mismatch") return;
    if (decision.kind === "defer") {
      const coalesced = coalescePendingReplace(deferredReplace.current, r);
      deferredReplace.current = { ...r, ...coalesced };
      return;
    }
    deferredReplace.current = null;
    if (decision.kind === "skip") {
      props.current.onReplaceSkipped(current.file, decision.currentDoc);
      return;
    }
    const s = saving.current;
    if (s !== null && s.file === current.file) s.skip = true;
    const incoming = /[\r\n]/.test(r.text) ? lineBreakOf(r.text) : lineBreak;
    if (incoming === lineBreak) {
      const change = replacement(before, matchLineBreaks(r.text, lineBreak));
      if (change !== null) {
        v.dispatch({ changes: change, annotations: programmatic.of(true) });
      }
    } else {
      // 改行の種類が変わった。エディタは1種類しか持てないので、状態を作り直す。
      v.setState(makeState(r.text));
    }
    current.sent = v.state.sliceDoc();
    reportDirty();
  };

  /** 今の本文を、解析へ送る。 */
  const send = () => {
    const v = view.current;
    const current = loaded.current;
    if (v === null || current === null) return;
    const doc = v.state.sliceDoc();
    current.sent = doc;
    props.current.onIdle(current.file, doc);
    reportDirty();
  };

  /** 入力が止まってから、解析を依頼する。変換中なら依頼せず、変換が終わるのを待つ。 */
  const schedule = () => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      timer.current = null;
      const v = view.current;
      if (v === null || isComposing(v)) return;
      send();
    }, ANALYZE_DELAY_MS);
  };

  /** 保存を始める。変換中なら変換が終わってから、保存を待っているなら終わってから、もう一度呼ぶ。 */
  const startSave = () => {
    const v = view.current;
    const current = loaded.current;
    if (v === null || current === null) return;
    if (isComposing(v)) {
      saveAfterComposition.current = true;
      return;
    }
    if (saving.current !== null) {
      saveAgain.current = true;
      return;
    }
    const base = v.state.sliceDoc();
    const s: Saving = {
      file: current.file,
      base,
      since: ChangeSet.empty(v.state.doc.length),
      detached: null,
      skip: false,
      result: undefined,
    };
    saving.current = s;
    current.sent = base;
    void props.current.onSave(current.file, base).then((result) => {
      s.result = result;
      finishSave();
    });
  };

  /** 保存の結果を受け取り、付いた行IDを今の本文に入れる。変換中なら、変換が終わるまで待つ。 */
  const finishSave = () => {
    const s = saving.current;
    if (s === null || s.result === undefined) return;
    const v = view.current;
    if (s.detached === null && !s.skip && s.result !== null && v !== null) {
      if (isComposing(v)) return;
      const changes = savedChanges(s.base, s.result, s.since, v.state.doc);
      saving.current = null;
      if (changes.length > 0) {
        v.dispatch({ changes, annotations: programmatic.of(true) });
      }
      const current = loaded.current;
      if (current !== null && v.state.sliceDoc() === s.result) {
        current.sent = s.result;
      }
      reportDirty();
    } else {
      saving.current = null;
      if (s.detached !== null && !s.skip && s.result !== null) {
        // 保存を待つ間に別のファイルへ切り替えた。そのファイルの最後の本文に入れ、解析へ送る（コアの本文も直す）。
        const { doc, lineBreak } = s.detached;
        const changes = savedChanges(s.base, s.result, s.since, doc);
        const merged = ChangeSet.of(changes, doc.length)
          .apply(doc)
          .sliceString(0, undefined, lineBreak);
        props.current.onIdle(s.file, merged);
        props.current.onDirty(s.file, merged !== s.result);
      }
    }
    if (saveAgain.current) {
      saveAgain.current = false;
      startSave();
    }
  };

  const hooks = useRef<Hooks>({
    changed: () => {},
    save: () => {},
    compositionStarted: () => {},
    compositionEnded: () => {},
    toggleView: () => {},
  });
  hooks.current = {
    changed: (byUser, changes) => {
      for (const range of [composed, committed]) {
        const r = range.current;
        if (r !== null) {
          range.current = {
            from: changes.mapPos(r.from, -1),
            to: changes.mapPos(r.to, 1),
          };
        }
      }
      const s = saving.current;
      if (s !== null && s.detached === null && !s.skip) {
        s.since = s.since.compose(changes);
      }
      schedule();
      const current = loaded.current;
      if (byUser && current !== null && !dirtyReported.current) {
        dirtyReported.current = true;
        props.current.onDirty(current.file, true);
      }
    },
    save: () => startSave(),
    compositionStarted: () => {
      defSeq.current += 1;
      if (cursorTimer.current !== null) {
        clearTimeout(cursorTimer.current);
        cursorTimer.current = null;
      }
      props.current.onSelection?.(null);
      const v = view.current;
      if (v !== null) {
        // 変換中は補完ウィンドウ・ホバー辞書を出さない（.claude/rules/frontend.md）。
        closeCompletion(v);
        v.dispatch({ effects: closeHoverTooltips });
        const from = v.state.selection.main.from;
        composed.current = { from, to: from };
      }
      props.current.onComposingChange(true);
    },
    compositionEnded: () => {
      props.current.onComposingChange(false);
      // 確定した範囲を、ここで取り出す（すぐ次の変換が始まっても混ざらないように）。
      committed.current = composed.current;
      composed.current = null;
      // 変換中に止めていた解析の依頼、診断の反映、本文の置き換え、保存を、変換が終わってから行う。
      schedule();
      scheduleCursor();
      setTimeout(() => {
        // 変換中に見送った執筆表示の飾りを作り直す。
        view.current?.dispatch({ effects: refreshWriting.of(null) });
        // 確定した文字の後の入力補助（括弧の補い、正規化）と、補完ウィンドウ。確定した文字だけを対象にし、
        // カーソルが確定した文字の後ろに無ければ（確定と同時に別の場所をクリックしたなど）動かさない。
        const v = view.current;
        const range = committed.current;
        committed.current = null;
        if (v !== null && range !== null && range.from < range.to) {
          const sel = v.state.selection.main;
          if (sel.empty && sel.head === range.to) {
            runAfterCommit(v, range.from, range.to, typingOptions());
          }
        }
        const pending = deferred.current;
        if (pending !== null) apply(pending);
        // 変換中に見送った検索の範囲を入れる。
        if (pendingFind.current) applyFind();
        const waiting = deferredReplace.current;
        if (waiting !== null) applyReplace(waiting);
        finishSave();
        if (saveAfterComposition.current) {
          saveAfterComposition.current = false;
          startSave();
        }
      }, 0);
    },
    toggleView: () => {
      const current = loaded.current;
      if (current !== null) props.current.onToggleView(current.file);
    },
  };
  // 状態に渡すのは、いつも最新の hooks.current を呼ぶ関数。
  const stableHooks = useRef<Hooks>({
    changed: (byUser, changes) => hooks.current.changed(byUser, changes),
    save: () => hooks.current.save(),
    compositionStarted: () => hooks.current.compositionStarted(),
    compositionEnded: () => hooks.current.compositionEnded(),
    toggleView: () => hooks.current.toggleView(),
  });

  // エディタを作る。本文は下のファイルの効果で入れる。
  useEffect(() => {
    if (host.current === null) return;
    const v = new EditorView({ parent: host.current });
    view.current = v;
    return () => {
      if (timer.current !== null) clearTimeout(timer.current);
      if (cursorTimer.current !== null) clearTimeout(cursorTimer.current);
      v.destroy();
      view.current = null;
      loaded.current = null;
    };
  }, []);

  // ファイルを切り替えたら、本文を入れ替える。まだ送っていない編集があれば、先に送る。
  const makeStateRef = useRef(makeState);
  makeStateRef.current = makeState;
  const sendRef = useRef(send);
  sendRef.current = send;
  const reportRef = useRef(reportDirty);
  reportRef.current = reportDirty;
  useEffect(() => {
    const v = view.current;
    if (v === null || loaded.current?.file === file) return;
    defSeq.current += 1;
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
    if (loaded.current !== null && v.state.sliceDoc() !== loaded.current.sent) {
      sendRef.current();
    }
    const s = saving.current;
    if (s !== null && s.detached === null && s.file === loaded.current?.file) {
      s.detached = { doc: v.state.doc, lineBreak: v.state.lineBreak };
    }
    deferred.current = null;
    deferredReplace.current = null;
    saveAfterComposition.current = false;
    // 検索の欄を開いていれば、切り替えた章でも同じ問い合わせで開き直す（すべての章の結果から移ったときなど。T4-22）。
    const searching = searchPanelOpen(v.state);
    const searchQuery = getSearchQuery(v.state);
    v.setState(makeStateRef.current(props.current.text));
    if (searching) {
      v.dispatch({ effects: setSearchQuery.of(searchQuery) });
      reopenFindPanel(v);
    }
    loaded.current = { file, sent: v.state.sliceDoc() };
    // 保存を待つ間に、そのファイルへ戻ってきた。本文が離れたときのままなら、続けて編集を追う。
    if (s !== null && s.detached !== null && s.file === file) {
      if (v.state.doc.eq(s.detached.doc)) s.detached = null;
      else s.skip = true;
    }
    reportRef.current();
  }, [file]);

  // ディスクの内容が変わったら（保存、読み込み直し）、保存していない変更があるかを再度通知する。
  useEffect(() => {
    if (savedText !== undefined) reportRef.current();
  }, [savedText]);

  // 表示を切り替える。本文は変わらない。
  useEffect(() => {
    view.current?.dispatch({
      effects: mode.current.reconfigure(modeExtension(viewMode)),
    });
  }, [viewMode]);

  // シーンの題名が変わったら、入れ替える。
  useEffect(() => {
    view.current?.dispatch({
      effects: titleSet.current.reconfigure(sceneTitles.of(titles)),
    });
  }, [titles]);

  // 検索の欄の本文の範囲と今のシーンを入れ替える（T4-22。章を切り替えた後にも。ファイルの効果より後に置く）。
  const findBody = find?.body ?? null;
  const findSceneStart = find?.scene?.start ?? null;
  const findSceneEnd = find?.scene?.end ?? null;
  const findSceneSource = find?.scene?.source ?? null;
  const applyFindRef = useRef(applyFind);
  applyFindRef.current = applyFind;
  useEffect(() => {
    void file;
    void findBody;
    void findSceneStart;
    void findSceneEnd;
    void findSceneSource;
    applyFindRef.current();
  }, [file, findBody, findSceneStart, findSceneEnd, findSceneSource]);

  // AIが書いた行のマークを入れ替える。
  useEffect(() => {
    view.current?.dispatch({
      effects: aiLineSet.current.reconfigure(aiLines.of(aiLineMap)),
    });
  }, [aiLineMap]);

  // 未読AI行の集合を入れ替える（T7-05）。
  useEffect(() => {
    view.current?.dispatch({
      effects: unreadAiSet.current.reconfigure(
        unreadAiLines.of(unreadAiLineSet),
      ),
    });
  }, [unreadAiLineSet]);

  // AIの指摘の行のマークを入れ替える。
  useEffect(() => {
    view.current?.dispatch({
      effects: aiFindingSet.current.reconfigure(
        aiFindingLines.of(aiFindingMap),
      ),
    });
  }, [aiFindingMap]);

  // 行コメントの行のマークを入れ替える（T5-15）。
  useEffect(() => {
    view.current?.dispatch({
      effects: commentLineSet.current.reconfigure(
        lineComments.of(commentLineMap),
      ),
    });
  }, [commentLineMap]);

  // タイプライタースクロールの切り替え。
  useEffect(() => {
    view.current?.dispatch({
      effects: typewriterSet.current.reconfigure(
        typewriter ? typewriterScroll() : [],
      ),
    });
  }, [typewriter]);

  // 補完の材料が変わったら、入れ替える。
  const assistEnvRef = useRef(assistEnvOf);
  assistEnvRef.current = assistEnvOf;
  useEffect(() => {
    void file;
    void assist;
    void titles;
    void brackets;
    view.current?.dispatch({
      effects: assistSet.current.reconfigure(
        assistEnv.of(assistEnvRef.current()),
      ),
    });
  }, [file, assist, titles, brackets]);

  // 括弧の設定が変わったら、言語を入れ替える。
  useEffect(() => {
    view.current?.dispatch({
      effects: language.current.reconfigure(scn({ brackets })),
    });
  }, [brackets]);

  const applyRef = useRef(apply);
  applyRef.current = apply;
  useEffect(() => {
    if (analysis !== null) applyRef.current(analysis);
  }, [analysis]);

  const replaceRef = useRef(applyReplace);
  replaceRef.current = applyReplace;
  useEffect(() => {
    if (replace !== null) replaceRef.current(replace);
  }, [replace]);

  // T5-07：右パネル AI 支援からのインライン編集（通常トランザクションで適用し ⌘Z Undo 可能にする）。
  // マウント時の古い inlineEdit（作品切替等）は再生しない。
  const inlineSeen = useRef(inlineEdit?.seq ?? 0);
  useEffect(() => {
    if (inlineEdit === null || inlineEdit.seq === inlineSeen.current) return;
    inlineSeen.current = inlineEdit.seq;
    const v = view.current;
    const current = loaded.current;
    const report = props.current.onInlineEditResult;
    const key = inlineEdit.appliedKey;
    if (inlineEdit.openSeq !== (props.current.openSeq ?? 0)) {
      return;
    }
    if (v === null || current === null || current.file !== inlineEdit.file) {
      report?.(
        inlineEdit.seq,
        false,
        "別の章が開かれているため反映できませんでした。",
        key,
      );
      return;
    }
    if (isComposing(v)) {
      report?.(
        inlineEdit.seq,
        false,
        "日本語入力の変換中は本文へ反映できません。確定してからもう一度押してください。",
        key,
      );
      return;
    }
    const docText = v.state.doc.toString();
    if (inlineEdit.mode === "replace_line_id") {
      const patch =
        inlineEdit.lineId != null
          ? applyLineIdInlinePatch(
              docText,
              inlineEdit.lineId,
              inlineEdit.insert,
              inlineEdit.expectedBefore,
            )
          : null;
      if (patch === null) {
        report?.(
          inlineEdit.seq,
          false,
          `対象の行（^${inlineEdit.lineId ?? ""}）が変わっているか見つからないため反映できませんでした。`,
          key,
        );
        return;
      }
      v.dispatch({
        changes: { from: patch.from, to: patch.to, insert: patch.insert },
        // 執筆表示でも隠し行ID（` ^xxxx`）の手前にカーソルを置く。
        selection: { anchor: patch.cursorPos },
        effects: EditorView.scrollIntoView(patch.from, { y: "center" }),
      });
      v.focus();
      report?.(
        inlineEdit.seq,
        true,
        "本文へ反映しました（⌘Z で元に戻せます）",
        key,
      );
      return;
    }
    if (inlineEdit.mode === "replace_range") {
      const patch = buildReplaceRangePatch(
        docText,
        inlineEdit.from,
        inlineEdit.to,
        inlineEdit.expected,
        inlineEdit.insert,
      );
      if (patch === null) {
        report?.(
          inlineEdit.seq,
          false,
          "選択範囲の本文が変更されているか、反映できない形式のため反映できませんでした。",
          key,
        );
        return;
      }
      // CRLF ファイル（lineSeparator="\r\n"）でも複数行を正しく改行分割するため Text.of を渡す。
      const insertText = Text.of(patch.lines);
      v.dispatch({
        changes: { from: patch.from, to: patch.to, insert: insertText },
        selection: { anchor: patch.from + insertText.length },
        effects: EditorView.scrollIntoView(patch.from, { y: "center" }),
      });
      v.focus();
      report?.(
        inlineEdit.seq,
        true,
        "選択範囲を言い換えました（⌘Z で元に戻せます）",
        key,
      );
      return;
    }
    // 続き挿入・履歴部分復元。
    if (inlineEdit.mode === "replace_document") {
      const liveText = v.state.sliceDoc();
      if (inlineEdit.expected !== null && liveText !== inlineEdit.expected) {
        report?.(
          inlineEdit.seq,
          false,
          "本文が変更されていたため履歴を反映できませんでした。履歴を開き直してください。",
          key,
        );
        return;
      }
      const rawLines = inlineEdit.lines ?? inlineEdit.insert.split("\n");
      const safeLines = rawLines.length === 0 ? [""] : rawLines;
      const insertText = Text.of(safeLines);
      const rawAnchor = Math.min(
        v.state.selection.main.head,
        insertText.length,
      );
      const anchor =
        props.current.viewMode === "writing"
          ? clampCursorOutsideLineId(insertText, rawAnchor)
          : rawAnchor;
      v.dispatch({
        changes: { from: 0, to: v.state.doc.length, insert: insertText },
        selection: { anchor },
        annotations: [historyRestore.of(true), isolateHistory.of("full")],
      });
      v.focus();
      report?.(
        inlineEdit.seq,
        true,
        "選んだ履歴を本文へ反映しました（⌘Z で元に戻せます）",
        key,
      );
      return;
    }
    // 続き挿入は常に現在のライブカーソル行末へ差し込み、行や行IDの途中を割らない。
    const liveHead = v.state.selection.main.head;
    const patch = buildContinuationInsert(docText, liveHead, inlineEdit.insert);
    if (patch === null) {
      report?.(
        inlineEdit.seq,
        false,
        "挿入できる本文が空か、見出し・メタ情報が含まれているため挿入できませんでした。",
        key,
      );
      return;
    }
    const insertText = Text.of(patch.lines);
    const endPos = patch.from + insertText.length;
    v.dispatch({
      changes: { from: patch.from, to: patch.to, insert: insertText },
      selection: { anchor: endPos },
      effects: EditorView.scrollIntoView(endPos, { y: "center" }),
    });
    v.focus();
    report?.(
      inlineEdit.seq,
      true,
      "カーソル位置へ挿入しました（⌘Z で元に戻せます）",
      key,
    );
  }, [inlineEdit]);

  useEffect(() => {
    const v = view.current;
    if (v === null || focus === null) return;
    const offset = Math.min(focus.offset, v.state.doc.length);
    v.dispatch({
      selection: { anchor: offset },
      effects: EditorView.scrollIntoView(offset, { y: "start", yMargin: 24 }),
    });
    if (focus.quiet !== true) v.focus();
  }, [focus]);

  // 検索と置換の欄を開く（⌘F と同じ）。作り直したとき（作品を開き直したときなど）は、前の依頼では開かない。
  // 保存を依頼された（変換中なら変換が終わってから。`startSave` が待つ）。
  const saveSeen = useRef(saveRequest);
  useEffect(() => {
    if (saveRequest === saveSeen.current) return;
    saveSeen.current = saveRequest;
    hooks.current.save();
  }, [saveRequest]);

  const searchSeen = useRef(openSearch);
  useEffect(() => {
    const v = view.current;
    if (v === null || openSearch === searchSeen.current) return;
    searchSeen.current = openSearch;
    openSearchPanel(v);
  }, [openSearch]);

  // プレビュー中の行にマークを付ける（カーソルもフォーカスも動かさない）。
  const previewAt = preview?.file === file ? preview.offset : null;
  useEffect(() => {
    // ファイルを替えると状態を作り直すので、マークも付け直す。
    void file;
    const v = view.current;
    if (v === null) return;
    v.dispatch({
      effects:
        previewAt === null
          ? setPreviewLine.of(null)
          : [
              setPreviewLine.of(previewAt),
              EditorView.scrollIntoView(
                Math.min(previewAt, v.state.doc.length),
                {
                  y: "center",
                },
              ),
            ],
    });
  }, [previewAt, file]);

  return <div className="editor" ref={host} />;
}
