// 本文エディタ右パネル「メモ・翻訳」タブ（T5-15、D101）：
// カーソル行の行ID（^xxxx）に紐づく行コメント（notes/comments.yaml）、多言語翻訳（i18n/<lang>.yaml）、
// および収録済みボイスのプレビュー再生をまとめて扱う。

import {
  type KeyboardEvent,
  type RefObject,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { isComposingKey } from "../bible/fields.ts";
import { type FieldOrigin, fieldKey, originMark } from "../bible/origin.ts";
import {
  assetUrl,
  createLanguage,
  listI18nLanguages,
  readComments,
  readTranslations,
  resolveVoice,
  setComment,
  setTranslation,
  translationStatus,
} from "../core/api.ts";
import type {
  AssistData,
  Bracket,
  CommentsData,
  LineComment,
  SceneSummary,
  TranslationFile,
  TranslationStatus,
} from "../core/types.ts";
import { IS_MAC, keyLabel } from "../shell/palette.ts";
import {
  collectSceneComments,
  commentSummaryText,
  parseCursorLineInfo,
  translationPercent,
} from "./production.ts";

const COMMENT_KINDS = ["メモ", "演出", "収録", ""] as const;

export interface CommentDraftEntry {
  readonly text: string;
  readonly kind: string;
  readonly baseText: string | null;
  readonly baseKind: string | null;
}

export interface TranslationDraftEntry {
  readonly text: string;
  readonly baseText: string | null;
}

export interface LineNotesPanelProps {
  readonly visible?: boolean;
  readonly sessionId?: number | null;
  readonly openSeq: number;
  readonly notesVersion: number;
  readonly savedVersion: number;
  readonly currentFile: string | null;
  readonly currentSceneSummary: SceneSummary | null;
  readonly text: string;
  readonly cursorUtf16: number;
  readonly brackets: readonly Bracket[];
  readonly characters: AssistData["characters"];
  readonly commentsData: CommentsData;
  readonly aiFieldMap?: ReadonlyMap<string, FieldOrigin>;
  readonly onCommentsUpdated: (next: CommentsData) => void;
  readonly onNotesMutated?: () => void;
  readonly onOpenAiProduction?: (req: {
    readonly task: "translate_scene" | "acting_notes";
    readonly scene: string | null;
    readonly lang?: string | null;
  }) => void;
  readonly onGoTo: (file: string, byteOffset: number) => void;
  /** タブ切替・カーソル移動・IME 入力中も未保存下書きを保持するための外部マップ（openSeq で初期化）。 */
  readonly commentDraftsRef?: RefObject<Map<string, CommentDraftEntry>>;
  readonly translationDraftsRef?: RefObject<Map<string, TranslationDraftEntry>>;
  /** 画面離脱時にメインから音声停止を呼ぶための ref。 */
  readonly stopVoiceRef?: RefObject<(() => void) | null>;
}

export function LineNotesPanel({
  visible = true,
  sessionId = null,
  openSeq,
  notesVersion,
  savedVersion,
  currentFile,
  currentSceneSummary,
  text,
  cursorUtf16,
  brackets,
  characters,
  commentsData,
  aiFieldMap,
  onCommentsUpdated,
  onNotesMutated,
  onOpenAiProduction,
  onGoTo,
  commentDraftsRef,
  translationDraftsRef,
  stopVoiceRef,
}: LineNotesPanelProps) {
  const localCommentDraftsRef = useRef<Map<string, CommentDraftEntry>>(
    new Map(),
  );
  const localTranslationDraftsRef = useRef<Map<string, TranslationDraftEntry>>(
    new Map(),
  );
  const commentDrafts = commentDraftsRef ?? localCommentDraftsRef;
  const translationDrafts = translationDraftsRef ?? localTranslationDraftsRef;
  // ref ベースの下書き Map 更新を確実に再描画へ反映するための世代カウンタ（最新取り込み後の競合バナー消去保証）。
  const [, setDraftVersion] = useState(0);
  const bumpDraftVersion = () => setDraftVersion((v) => v + 1);
  const openSeqRef = useRef(openSeq);
  openSeqRef.current = openSeq;

  const lineInfo = useMemo(
    () => parseCursorLineInfo(text, cursorUtf16, brackets, characters),
    [text, cursorUtf16, brackets, characters],
  );
  const lineId = lineInfo?.lineId ?? null;
  const speakerId = lineInfo?.speakerId ?? null;
  const commentDraftKey = lineId !== null ? `${openSeq}:${lineId}` : null;

  // ---- 行コメント編集状態 ----
  const existingComment: LineComment | null =
    lineId !== null ? (commentsData.comments[lineId] ?? null) : null;
  const [commentKind, setCommentKind] = useState<string>(
    existingComment?.kind ?? "メモ",
  );
  const [commentDraft, setCommentDraft] = useState<string>(
    existingComment?.text ?? "",
  );
  const [commentBusy, setCommentBusy] = useState(false);
  const [commentError, setCommentError] = useState<string | null>(null);
  const [commentNotice, setCommentNotice] = useState<string | null>(null);
  const commentSaveSeqRef = useRef(0);

  useEffect(() => {
    const savedDraft =
      commentDraftKey !== null
        ? commentDrafts.current.get(commentDraftKey)
        : undefined;
    if (savedDraft !== undefined) {
      setCommentKind(savedDraft.kind);
      setCommentDraft(savedDraft.text);
    } else {
      setCommentKind(existingComment?.kind ?? "メモ");
      setCommentDraft(existingComment?.text ?? "");
    }
  }, [
    commentDraftKey,
    commentDrafts,
    existingComment?.kind,
    existingComment?.text,
  ]);

  useEffect(() => {
    void openSeq;
    void lineId;
    setCommentError(null);
    setCommentNotice(null);
  }, [openSeq, lineId]);

  const updateCommentDraft = (nextText: string, nextKind: string) => {
    setCommentDraft(nextText);
    setCommentKind(nextKind);
    if (commentDraftKey !== null) {
      const prev = commentDrafts.current.get(commentDraftKey);
      const baseText =
        prev !== undefined ? prev.baseText : (existingComment?.text ?? null);
      const baseKind =
        prev !== undefined ? prev.baseKind : (existingComment?.kind ?? null);
      const diskText = existingComment?.text ?? "";
      const diskKind = existingComment?.kind ?? "メモ";
      const hasConflict =
        prev !== undefined &&
        (prev.baseText !== (existingComment?.text ?? null) ||
          prev.baseKind !== (existingComment?.kind ?? null));
      if (!hasConflict && nextText === diskText && nextKind === diskKind) {
        commentDrafts.current.delete(commentDraftKey);
      } else {
        commentDrafts.current.set(commentDraftKey, {
          text: nextText,
          kind: nextKind,
          baseText,
          baseKind,
        });
      }
    }
  };

  const activeCommentDraft =
    commentDraftKey !== null
      ? commentDrafts.current.get(commentDraftKey)
      : undefined;
  const commentDiskText = existingComment?.text ?? null;
  const commentDiskKind = existingComment?.kind ?? null;
  const commentConflict =
    activeCommentDraft !== undefined &&
    (activeCommentDraft.baseText !== commentDiskText ||
      activeCommentDraft.baseKind !== commentDiskKind);
  const commentOrigin =
    lineId !== null && aiFieldMap !== undefined
      ? originMark(aiFieldMap.get(fieldKey("notes/comments.yaml", lineId)))
      : null;

  const sceneComments = useMemo(
    () =>
      collectSceneComments(text, currentSceneSummary, commentsData.comments),
    [text, currentSceneSummary, commentsData.comments],
  );

  // ---- 収録済みボイス解決・再生 ----
  const [voicePath, setVoicePath] = useState<string | null>(null);
  const [voicePlaying, setVoicePlaying] = useState(false);
  const voiceAudioRef = useRef<HTMLAudioElement | null>(null);
  const voiceSeqRef = useRef(0);

  const stopVoice = useCallback(() => {
    if (voiceAudioRef.current !== null) {
      voiceAudioRef.current.pause();
      voiceAudioRef.current = null;
    }
    setVoicePlaying(false);
  }, []);

  useEffect(() => {
    if (stopVoiceRef === undefined) return;
    stopVoiceRef.current = stopVoice;
    return () => {
      if (stopVoiceRef.current === stopVoice) stopVoiceRef.current = null;
    };
  }, [stopVoice, stopVoiceRef]);

  useEffect(() => {
    if (!visible) stopVoice();
  }, [visible, stopVoice]);

  useEffect(() => {
    void openSeq;
    void notesVersion;
    void savedVersion;
    stopVoice();
    setVoicePath(null);
    const seq = ++voiceSeqRef.current;
    const capturedOpenSeq = openSeq;
    if (lineId === null || speakerId === null) {
      return;
    }
    resolveVoice(speakerId, lineId)
      .then((found) => {
        if (
          seq === voiceSeqRef.current &&
          openSeqRef.current === capturedOpenSeq
        ) {
          setVoicePath(found);
        }
      })
      .catch(() => {
        if (
          seq === voiceSeqRef.current &&
          openSeqRef.current === capturedOpenSeq
        ) {
          setVoicePath(null);
        }
      });
  }, [lineId, speakerId, openSeq, notesVersion, savedVersion, stopVoice]);

  useEffect(() => {
    return () => {
      if (voiceAudioRef.current !== null) {
        voiceAudioRef.current.pause();
        voiceAudioRef.current = null;
      }
    };
  }, []);

  const toggleVoice = () => {
    if (voicePlaying) {
      stopVoice();
      return;
    }
    if (voicePath === null) return;
    stopVoice();
    const audio = new Audio(assetUrl(voicePath));
    voiceAudioRef.current = audio;
    const done = () => {
      if (voiceAudioRef.current === audio) {
        voiceAudioRef.current = null;
        setVoicePlaying(false);
      }
    };
    audio.addEventListener("ended", done);
    audio.addEventListener("error", done);
    setVoicePlaying(true);
    void audio.play().catch(done);
  };

  // ---- 多言語翻訳状態 ----
  const [languages, setLanguages] = useState<readonly string[]>([]);
  const [selectedLang, setSelectedLang] = useState<string>("");
  const [addingLang, setAddingLang] = useState(false);
  const [newLangInput, setNewLangInput] = useState("");
  const [translationFile, setTranslationFile] =
    useState<TranslationFile | null>(null);
  const [status, setStatus] = useState<TranslationStatus | null>(null);
  const [translationDraft, setTranslationDraft] = useState("");
  const [translationBusy, setTranslationBusy] = useState(false);
  const [translationError, setTranslationError] = useState<string | null>(null);
  const [translationNotice, setTranslationNotice] = useState<string | null>(
    null,
  );
  const langSeqRef = useRef(0);
  const trSeqRef = useRef(0);
  const trSaveSeqRef = useRef(0);

  // 言語一覧を読み込む。
  useEffect(() => {
    void openSeq;
    void notesVersion;
    const seq = ++langSeqRef.current;
    const capturedOpenSeq = openSeq;
    listI18nLanguages()
      .then((list) => {
        if (
          seq !== langSeqRef.current ||
          openSeqRef.current !== capturedOpenSeq
        ) {
          return;
        }
        setLanguages(list);
        setSelectedLang((cur) => {
          if (cur !== "" && list.includes(cur)) return cur;
          return list[0] ?? "";
        });
      })
      .catch((e: unknown) => {
        if (
          seq === langSeqRef.current &&
          openSeqRef.current === capturedOpenSeq
        ) {
          setTranslationError(String(e));
        }
      });
  }, [openSeq, notesVersion]);

  // 選択中の言語ファイルと進捗を読む。
  useEffect(() => {
    void openSeq;
    void notesVersion;
    void savedVersion;
    if (selectedLang === "") {
      setTranslationFile(null);
      setStatus(null);
      return;
    }
    const seq = ++trSeqRef.current;
    const capturedOpenSeq = openSeq;
    const capturedLang = selectedLang;
    Promise.all([
      readTranslations(capturedLang),
      translationStatus(capturedLang),
    ])
      .then(([file, st]) => {
        if (
          seq !== trSeqRef.current ||
          openSeqRef.current !== capturedOpenSeq
        ) {
          return;
        }
        setTranslationFile(file);
        setStatus(st);
        setTranslationError(null);
      })
      .catch((e: unknown) => {
        if (
          seq === trSeqRef.current &&
          openSeqRef.current === capturedOpenSeq
        ) {
          setTranslationError(String(e));
        }
      });
  }, [selectedLang, openSeq, notesVersion, savedVersion]);

  const translationReady =
    translationFile !== null && translationFile.lang === selectedLang;
  const translationDiskText: string | null =
    lineId !== null &&
    translationReady &&
    Object.hasOwn(translationFile.entries, lineId)
      ? (translationFile.entries[lineId] ?? null)
      : null;
  const existingTranslation = translationDiskText ?? "";
  const translationDraftKey =
    lineId !== null && selectedLang !== ""
      ? `${openSeq}:${selectedLang}:${lineId}`
      : null;

  useEffect(() => {
    if (!translationReady) return;
    const savedDraft =
      translationDraftKey !== null
        ? translationDrafts.current.get(translationDraftKey)
        : undefined;
    setTranslationDraft(
      savedDraft !== undefined ? savedDraft.text : existingTranslation,
    );
  }, [
    translationReady,
    translationDraftKey,
    translationDrafts,
    existingTranslation,
  ]);

  useEffect(() => {
    void openSeq;
    void lineId;
    void selectedLang;
    setTranslationError(null);
    setTranslationNotice(null);
  }, [openSeq, lineId, selectedLang]);

  const updateTranslationDraft = (nextText: string) => {
    setTranslationDraft(nextText);
    if (translationDraftKey !== null) {
      const prev = translationDrafts.current.get(translationDraftKey);
      const baseText = prev !== undefined ? prev.baseText : translationDiskText;
      const hasConflict =
        prev !== undefined && prev.baseText !== translationDiskText;
      if (!hasConflict && nextText === existingTranslation) {
        translationDrafts.current.delete(translationDraftKey);
      } else {
        translationDrafts.current.set(translationDraftKey, {
          text: nextText,
          baseText,
        });
      }
    }
  };

  const activeTranslationDraft =
    translationDraftKey !== null
      ? translationDrafts.current.get(translationDraftKey)
      : undefined;
  const translationConflict =
    translationReady &&
    activeTranslationDraft !== undefined &&
    activeTranslationDraft.baseText !== translationDiskText;
  const translationOrigin =
    lineId !== null && selectedLang !== "" && aiFieldMap !== undefined
      ? originMark(
          aiFieldMap.get(fieldKey(`i18n/${selectedLang}.yaml`, lineId)),
        )
      : null;
  const currentLineStale =
    lineId !== null &&
    status !== null &&
    status.lang === selectedLang &&
    (status.stale_ids?.includes(lineId) ?? false);

  const saveComment = async (nextText: string, forceOverwrite = false) => {
    if (lineId === null || commentBusy || commentsData.problem !== null) return;
    const capturedOpenSeq = openSeqRef.current;
    const capturedLineId = lineId;
    const capturedDraftKey = commentDraftKey;
    const draftAtSave =
      capturedDraftKey !== null
        ? commentDrafts.current.get(capturedDraftKey)
        : undefined;
    const expectedText = forceOverwrite
      ? commentDiskText
      : draftAtSave !== undefined
        ? draftAtSave.baseText
        : commentDiskText;
    const expectedKind = forceOverwrite
      ? commentDiskKind
      : draftAtSave !== undefined
        ? draftAtSave.baseKind
        : commentDiskKind;
    const seq = ++commentSaveSeqRef.current;
    setCommentBusy(true);
    setCommentError(null);
    setCommentNotice(null);
    try {
      const updated = await setComment(
        capturedLineId,
        nextText,
        commentKind === "" ? null : commentKind,
        {
          expectedSessionId: sessionId,
          checkExpected: true,
          expectedCurrentText: expectedText,
          expectedCurrentKind: expectedKind,
        },
      );
      if (
        openSeqRef.current !== capturedOpenSeq ||
        seq !== commentSaveSeqRef.current
      ) {
        return;
      }
      if (capturedDraftKey !== null) {
        commentDrafts.current.delete(capturedDraftKey);
        bumpDraftVersion();
      }
      onCommentsUpdated(updated);
      onNotesMutated?.();
      setCommentNotice(
        nextText.trim() === ""
          ? "行メモを削除しました"
          : "行メモを保存しました",
      );
    } catch (e: unknown) {
      if (
        openSeqRef.current === capturedOpenSeq &&
        seq === commentSaveSeqRef.current
      ) {
        setCommentError(String(e));
        // 競合等で保存が拒否された直後に最新のディスク内容を読み込み、競合バナーと解決ボタンを即表示する。
        void readComments()
          .then((fresh) => {
            if (openSeqRef.current === capturedOpenSeq) {
              onCommentsUpdated(fresh);
            }
          })
          .catch(() => {});
      }
    } finally {
      if (seq === commentSaveSeqRef.current) {
        setCommentBusy(false);
      }
    }
  };

  const handleAddLanguage = async () => {
    const code = newLangInput.trim();
    if (code === "" || translationBusy) return;
    const capturedOpenSeq = openSeqRef.current;
    const seq = ++trSaveSeqRef.current;
    setTranslationBusy(true);
    setTranslationError(null);
    try {
      const created = await createLanguage(code, sessionId);
      const list = await listI18nLanguages();
      if (
        openSeqRef.current !== capturedOpenSeq ||
        seq !== trSaveSeqRef.current
      ) {
        return;
      }
      setLanguages(list);
      setSelectedLang(created.lang);
      setTranslationFile(created);
      setNewLangInput("");
      setAddingLang(false);
      onNotesMutated?.();
      setTranslationNotice(`i18n/${created.lang}.yaml を作成しました`);
    } catch (e: unknown) {
      if (
        openSeqRef.current === capturedOpenSeq &&
        seq === trSaveSeqRef.current
      ) {
        setTranslationError(String(e));
      }
    } finally {
      if (seq === trSaveSeqRef.current) {
        setTranslationBusy(false);
      }
    }
  };

  const saveTranslation = async (nextText: string, forceOverwrite = false) => {
    if (
      lineId === null ||
      selectedLang === "" ||
      translationBusy ||
      !translationReady ||
      translationFile.problem !== null
    ) {
      return;
    }
    const capturedOpenSeq = openSeqRef.current;
    const capturedLang = selectedLang;
    const capturedLineId = lineId;
    const capturedDraftKey = translationDraftKey;
    const draftAtSave =
      capturedDraftKey !== null
        ? translationDrafts.current.get(capturedDraftKey)
        : undefined;
    const expectedText = forceOverwrite
      ? translationDiskText
      : draftAtSave !== undefined
        ? draftAtSave.baseText
        : translationDiskText;
    const seq = ++trSaveSeqRef.current;
    setTranslationBusy(true);
    setTranslationError(null);
    setTranslationNotice(null);
    try {
      const updated = await setTranslation(
        capturedLang,
        capturedLineId,
        nextText,
        {
          expectedSessionId: sessionId,
          checkExpected: true,
          expectedCurrentText: expectedText,
        },
      );
      if (
        openSeqRef.current !== capturedOpenSeq ||
        seq !== trSaveSeqRef.current
      ) {
        return;
      }
      if (capturedDraftKey !== null) {
        translationDrafts.current.delete(capturedDraftKey);
        bumpDraftVersion();
      }
      setTranslationFile(updated);
      onNotesMutated?.();
      setTranslationNotice(
        nextText.trim() === ""
          ? "訳文を削除しました"
          : updated.dirty_chapter === true
            ? "訳文を保存しました（未保存の変更がある章のため、原文ハッシュ未計測として記録しました）"
            : "訳文を保存しました",
      );
      // 進捗サマリ再取得は保存成功と分離し、集計失敗で保存失敗と誤認させない。
      try {
        const nextStatus = await translationStatus(capturedLang);
        if (
          openSeqRef.current === capturedOpenSeq &&
          seq === trSaveSeqRef.current
        ) {
          setStatus(nextStatus);
        }
      } catch {
        // 次回リロード時に再取得される。
      }
    } catch (e: unknown) {
      if (
        openSeqRef.current === capturedOpenSeq &&
        seq === trSaveSeqRef.current
      ) {
        setTranslationError(String(e));
        // 競合等で保存が拒否された直後に最新のディスク訳文を読み込み、競合バナーと解決ボタンを即表示する。
        void readTranslations(capturedLang)
          .then((fresh) => {
            if (
              openSeqRef.current === capturedOpenSeq &&
              fresh.lang === capturedLang
            ) {
              setTranslationFile(fresh);
            }
          })
          .catch(() => {});
      }
    } finally {
      if (seq === trSaveSeqRef.current) {
        setTranslationBusy(false);
      }
    }
  };

  const onCommentKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (isComposingKey(event)) return;
    if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
      event.preventDefault();
      if (commentBusy || commentsData.problem !== null) return;
      void saveComment(commentDraft);
    }
  };

  const onTranslationKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (isComposingKey(event)) return;
    if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
      event.preventDefault();
      if (
        translationBusy ||
        !translationReady ||
        translationFile.problem !== null
      ) {
        return;
      }
      void saveTranslation(translationDraft);
    }
  };

  const saveShortcut = keyLabel("Mod-Enter", IS_MAC);

  const onNewLangKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (isComposingKey(event)) return;
    if (event.key === "Enter") {
      event.preventDefault();
      void handleAddLanguage();
    } else if (event.key === "Escape") {
      event.preventDefault();
      setAddingLang(false);
      setNewLangInput("");
    }
  };

  const percent =
    status !== null
      ? translationPercent(status.translated_lines, status.total_lines)
      : 0;

  return (
    <div className="notes-panel">
      <section className="section" aria-label="カーソル行">
        <h3 className="h-label">カーソル行</h3>
        {lineInfo === null ? (
          <p className="empty">
            本文を開くと、行ごとのメモと翻訳を編集できます。
          </p>
        ) : (
          <div className="card notes-line-card">
            <div className="notes-line-head">
              <span className="mono t-caption">
                {lineInfo.lineNumber}行
                {lineId !== null ? ` · ^${lineId}` : " · 行IDなし"}
              </span>
              {lineInfo.speakerName !== null && (
                <span className="tag">{lineInfo.speakerName}</span>
              )}
            </div>
            <p className="t-small notes-line-snippet">
              {lineInfo.lineText || "（空行）"}
            </p>
            {lineId === null && (
              <p className="t-caption t-3">
                保存すると行ID（^xxxx）が付き、行メモ・翻訳・収録ボイスを紐づけられます。
              </p>
            )}
            {voicePath !== null && (
              <div className="notes-voice-row">
                <button
                  type="button"
                  className="btn btn-sm"
                  aria-pressed={voicePlaying}
                  onClick={toggleVoice}
                >
                  {voicePlaying ? "■ ボイス停止" : "▶ 収録ボイスを再生"}
                </button>
                <span className="mono t-caption t-3">
                  {speakerId}_{lineId}
                </span>
              </div>
            )}
          </div>
        )}
      </section>

      <section className="section" aria-label="行メモ">
        <div className="notes-section-head">
          <h3 className="h-label">行メモ（notes/comments.yaml）</h3>
          {onOpenAiProduction !== undefined && (
            <button
              type="button"
              className="btn btn-sm"
              disabled={currentSceneSummary === null}
              onClick={() =>
                onOpenAiProduction({
                  task: "acting_notes",
                  scene: currentSceneSummary?.id ?? null,
                })
              }
            >
              AIで演技メモを提案
            </button>
          )}
        </div>
        {commentsData.problem !== null && (
          <p className="notice notice-danger" role="alert">
            {commentsData.problem}
          </p>
        )}
        {lineId !== null ? (
          <div className="notes-editor-block">
            <div className="notes-kind-row">
              <label className="notes-inline-label">
                <span className="notes-inline-label-text">種別</span>
                <select
                  className="select"
                  value={commentKind}
                  disabled={commentBusy || commentsData.problem !== null}
                  onChange={(e) =>
                    updateCommentDraft(commentDraft, e.target.value)
                  }
                >
                  {COMMENT_KINDS.map((k) => (
                    <option key={k === "" ? "_none" : k} value={k}>
                      {k === "" ? "指定なし" : k}
                    </option>
                  ))}
                  {commentKind !== "" &&
                    !COMMENT_KINDS.includes(
                      commentKind as (typeof COMMENT_KINDS)[number],
                    ) && <option value={commentKind}>{commentKind}</option>}
                </select>
              </label>
              {commentOrigin !== null && (
                <span
                  className={commentOrigin.className}
                  title={commentOrigin.title}
                >
                  {commentOrigin.text}
                </span>
              )}
            </div>
            {commentConflict && (
              <div className="notice notice-warn notes-conflict-box">
                <p className="t-caption">
                  編集中にディスクの行メモが更新されました（最新：
                  {existingComment?.text ?? "（削除）"}）。
                </p>
                <div className="notes-actions">
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={commentBusy}
                    onClick={() => {
                      if (commentDraftKey !== null) {
                        commentDrafts.current.delete(commentDraftKey);
                        bumpDraftVersion();
                      }
                      setCommentKind(existingComment?.kind ?? "メモ");
                      setCommentDraft(existingComment?.text ?? "");
                      setCommentError(null);
                    }}
                  >
                    最新を取り込む
                  </button>
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    disabled={commentBusy}
                    onClick={() => void saveComment(commentDraft, true)}
                  >
                    自分の下書きで上書き保存
                  </button>
                </div>
              </div>
            )}
            <textarea
              className="notes-textarea"
              rows={3}
              value={commentDraft}
              disabled={commentBusy || commentsData.problem !== null}
              placeholder="演出意図・収録のニュアンス・校正メモ…"
              onChange={(e) => updateCommentDraft(e.target.value, commentKind)}
              onKeyDown={onCommentKeyDown}
            />
            <div className="notes-actions">
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={commentBusy || commentsData.problem !== null}
                onClick={() => void saveComment(commentDraft)}
              >
                保存
              </button>
              {existingComment !== null && (
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={commentBusy || commentsData.problem !== null}
                  onClick={() => void saveComment("")}
                >
                  削除
                </button>
              )}
              <span className="t-caption t-3">{saveShortcut} で保存</span>
            </div>
            {commentNotice !== null && (
              <p className="t-caption t-2" role="status">
                {commentNotice}
              </p>
            )}
            {commentError !== null && (
              <p className="notice notice-danger" role="alert">
                {commentError}
              </p>
            )}
          </div>
        ) : (
          <p className="empty">行IDのある行にカーソルを置くと編集できます。</p>
        )}

        {sceneComments.length > 0 && currentFile !== null && (
          <div className="notes-list-wrap">
            <p className="t-caption t-3">
              この{currentSceneSummary === null ? "ファイル" : "シーン"}
              の行メモ（{sceneComments.length}件）
            </p>
            <ul className="notes-comment-list">
              {sceneComments.map((item) => (
                <li key={item.lineId}>
                  <button
                    type="button"
                    className={
                      item.lineId === lineId
                        ? "lrow notes-comment-row is-selected"
                        : "lrow notes-comment-row"
                    }
                    onClick={() => onGoTo(currentFile, item.byteOffset)}
                  >
                    <span className="mono t-caption t-3">
                      {item.lineNumber}行 · ^{item.lineId}
                    </span>
                    <span className="t-small">
                      {commentSummaryText(item.comment)}
                    </span>
                    {item.snippet !== "" && (
                      <span className="t-caption t-3">{item.snippet}</span>
                    )}
                  </button>
                </li>
              ))}
            </ul>
          </div>
        )}
      </section>

      <section className="section" aria-label="多言語翻訳">
        <div className="notes-section-head">
          <h3 className="h-label">多言語翻訳（i18n/）</h3>
          <div className="notes-head-actions">
            {onOpenAiProduction !== undefined && (
              <button
                type="button"
                className="btn btn-sm"
                disabled={currentSceneSummary === null}
                onClick={() =>
                  onOpenAiProduction({
                    task: "translate_scene",
                    scene: currentSceneSummary?.id ?? null,
                    lang: selectedLang !== "" ? selectedLang : null,
                  })
                }
              >
                AIで翻訳
              </button>
            )}
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => setAddingLang((v) => !v)}
            >
              {addingLang ? "閉じる" : "＋ 言語を追加"}
            </button>
          </div>
        </div>

        {addingLang && (
          <div className="notes-add-lang">
            <input
              type="text"
              className="input"
              value={newLangInput}
              disabled={translationBusy}
              placeholder="例：en / zh-CN / ko"
              aria-label="追加する言語コード"
              onChange={(e) => setNewLangInput(e.target.value)}
              onKeyDown={onNewLangKeyDown}
            />
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={translationBusy || newLangInput.trim() === ""}
              onClick={() => void handleAddLanguage()}
            >
              作成
            </button>
          </div>
        )}

        {languages.length === 0 ? (
          <p className="empty">
            翻訳ファイルがありません。「＋ 言語を追加」で{" "}
            <span className="mono">i18n/en.yaml</span> などを作成できます。
          </p>
        ) : (
          <div className="notes-editor-block">
            <label className="notes-inline-label">
              <span className="notes-inline-label-text">言語</span>
              <select
                className="select"
                value={selectedLang}
                disabled={translationBusy}
                onChange={(e) => setSelectedLang(e.target.value)}
              >
                {languages.map((lang) => (
                  <option key={lang} value={lang}>
                    {lang}
                  </option>
                ))}
              </select>
            </label>

            {translationReady && translationFile.problem != null && (
              <p className="notice notice-danger" role="alert">
                {translationFile.problem}
              </p>
            )}

            {status !== null && status.lang === selectedLang && (
              <div className="notes-progress">
                <div className="notes-progress-head t-caption">
                  <span>
                    翻訳済み {status.translated_lines} / {status.total_lines}
                    行（
                    {percent}%）
                  </span>
                  {(status.stale_lines ?? 0) > 0 && (
                    <span className="tag tag-warn">
                      要再翻訳 {status.stale_lines}件
                    </span>
                  )}
                  {status.orphan_ids.length > 0 && (
                    <span className="tag tag-warn">
                      孤立ID {status.orphan_ids.length}件
                    </span>
                  )}
                </div>
                <div className="notes-progress-track" aria-hidden="true">
                  <div
                    className="notes-progress-fill"
                    style={{ width: `${percent}%` }}
                  />
                </div>
              </div>
            )}

            {lineId !== null ? (
              <>
                {(translationOrigin !== null || currentLineStale) && (
                  <div className="notes-meta-badges">
                    {translationOrigin !== null && (
                      <span
                        className={translationOrigin.className}
                        title={translationOrigin.title}
                      >
                        {translationOrigin.text}
                      </span>
                    )}
                    {currentLineStale && (
                      <span className="tag tag-warn">
                        原文が変更されています（要再翻訳）
                      </span>
                    )}
                  </div>
                )}
                {translationConflict && (
                  <div className="notice notice-warn notes-conflict-box">
                    <p className="t-caption">
                      編集中にディスクの訳文が更新されました（最新：
                      {translationDiskText ?? "（削除）"}）。
                    </p>
                    <div className="notes-actions">
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={translationBusy}
                        onClick={() => {
                          if (translationDraftKey !== null) {
                            translationDrafts.current.delete(
                              translationDraftKey,
                            );
                            bumpDraftVersion();
                          }
                          setTranslationDraft(existingTranslation);
                          setTranslationError(null);
                        }}
                      >
                        最新を取り込む
                      </button>
                      <button
                        type="button"
                        className="btn btn-primary btn-sm"
                        disabled={translationBusy}
                        onClick={() =>
                          void saveTranslation(translationDraft, true)
                        }
                      >
                        自分の下書きで上書き保存
                      </button>
                    </div>
                  </div>
                )}
                <textarea
                  className="notes-textarea"
                  rows={3}
                  value={translationReady ? translationDraft : ""}
                  disabled={
                    translationBusy ||
                    !translationReady ||
                    translationFile.problem != null
                  }
                  placeholder={
                    translationReady
                      ? `${selectedLang} の訳文を入力…`
                      : `${selectedLang} を読み込んでいます…`
                  }
                  onChange={(e) => updateTranslationDraft(e.target.value)}
                  onKeyDown={onTranslationKeyDown}
                />
                <div className="notes-actions">
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    disabled={
                      translationBusy ||
                      !translationReady ||
                      translationFile.problem != null
                    }
                    onClick={() => void saveTranslation(translationDraft)}
                  >
                    訳文を保存
                  </button>
                  {existingTranslation !== "" && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={
                        translationBusy ||
                        !translationReady ||
                        translationFile.problem != null
                      }
                      onClick={() => void saveTranslation("")}
                    >
                      クリア
                    </button>
                  )}
                  <span className="t-caption t-3">{saveShortcut} で保存</span>
                </div>
              </>
            ) : (
              <p className="empty">
                行IDのある行にカーソルを置くと、訳文を編集できます。
              </p>
            )}

            {translationNotice !== null && (
              <p className="t-caption t-2" role="status">
                {translationNotice}
              </p>
            )}
            {translationError !== null && (
              <p className="notice notice-danger" role="alert">
                {translationError}
              </p>
            )}
          </div>
        )}
      </section>
    </div>
  );
}
