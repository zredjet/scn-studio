import {
  type Dispatch,
  type RefObject,
  type SetStateAction,
  useCallback,
  useState,
} from "react";
import type { BibleRequest } from "../bible/BibleScreen.tsx";
import {
  addChapter,
  applyRename,
  confirm,
  deleteChapter,
  parseBuffer,
  renameChapter,
  renamePreview,
  symbolAt,
} from "../core/api.ts";
import { PositionMap } from "../core/position.ts";
import type {
  AssistData,
  IrDiagnostic,
  RenameSymbol,
  SettingsWrittenExtra,
  Summary,
  ViewMode,
} from "../core/types.ts";
import {
  type Conflict,
  type LatestRef,
  type ProjectView,
  type ReplaceTextFn,
  type ShowSummaryFn,
  type WhenIdleFn,
  withFile,
  withoutFiles,
} from "./helpers.ts";

export interface UseRenameAndChaptersOptions {
  readonly buffers: RefObject<Map<string, string>>;
  readonly saved: RefObject<Map<string, string>>;
  readonly mergeBases: RefObject<Map<string, string>>;
  readonly skipBases: RefObject<Map<string, string>>;
  readonly latest: LatestRef;
  readonly replaceText: ReplaceTextFn;
  readonly showSummary: ShowSummaryFn;
  readonly whenIdle: WhenIdleFn;
  readonly closeFile: (file: string) => void;
  readonly selectMode: (file: string, mode: ViewMode) => void;
  readonly requestBible: (make: (seq: number) => BibleRequest) => void;
  readonly onSettingsWritten: (
    result: {
      readonly assist: AssistData;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    } & SettingsWrittenExtra,
  ) => void;
  readonly setProject: Dispatch<SetStateAction<ProjectView | null>>;
  readonly setCurrentFile: Dispatch<SetStateAction<string | null>>;
  readonly setDirty: Dispatch<SetStateAction<ReadonlySet<string>>>;
  readonly setConflicts: Dispatch<
    SetStateAction<ReadonlyMap<string, Conflict>>
  >;
  readonly setSavedVersion: Dispatch<SetStateAction<number>>;
  readonly setSettingsVersion: Dispatch<SetStateAction<number>>;
  readonly setIdeasVersion: Dispatch<SetStateAction<number>>;
  readonly setLayoutVersion: Dispatch<SetStateAction<number>>;
  readonly setError: Dispatch<SetStateAction<string | null>>;
  readonly setNotice: Dispatch<SetStateAction<string | null>>;
}

/** 名前の変更（F2）と章の追加・名前変更・削除（T2-8）。 */
export function useRenameAndChapters(opts: UseRenameAndChaptersOptions) {
  const {
    buffers,
    saved,
    mergeBases,
    skipBases,
    latest,
    replaceText,
    showSummary,
    whenIdle,
    closeFile,
    selectMode,
    requestBible,
    onSettingsWritten,
    setProject,
    setCurrentFile,
    setDirty,
    setConflicts,
    setSavedVersion,
    setSettingsVersion,
    setIdeasVersion,
    setLayoutVersion,
    setError,
    setNotice,
  } = opts;
  /** 名前の変更（F2、T2-8）。開いているときだけ持つ。 */
  const [renaming, setRenaming] = useState<RenameSymbol | null>(null);

  const onAddChapter = useCallback(
    async (name: string): Promise<string | null> => {
      try {
        const result = await addChapter(name);
        buffers.current.set(result.file, "");
        saved.current.set(result.file, "");
        setProject((p) =>
          p === null ? null : { ...p, files: withFile(p.files, result.file) },
        );
        showSummary(result.summary, result.checks);
        setCurrentFile(result.file);
        return null;
      } catch (e) {
        return String(e);
      }
    },
    [buffers, saved, setCurrentFile, setProject, showSummary],
  );

  /** F2：カーソル位置の名前を変える画面を開く。先に今の本文をコアへ送る（T2-8）。 */
  const onRename = useCallback(
    async (file: string, offset: number, text: string) => {
      const sessionId = latest.current.project?.sessionId ?? null;
      try {
        buffers.current.set(file, text);
        await parseBuffer(file, text, null, sessionId);
        if (
          sessionId !== null &&
          latest.current.project?.sessionId !== sessionId
        ) {
          return;
        }
        const symbol = await symbolAt(
          file,
          new PositionMap(text).utf16ToByte(offset),
        );
        if (
          sessionId !== null &&
          latest.current.project?.sessionId !== sessionId
        ) {
          return;
        }
        if (symbol === null) {
          whenIdle(() => {
            if (
              sessionId !== null &&
              latest.current.project?.sessionId !== sessionId
            ) {
              return;
            }
            setNotice(
              "ここには名前を変えられるものがありません（シーンID、話者、立ち絵のキャラクター、変数の上で F2）",
            );
          });
          return;
        }
        setRenaming(symbol);
      } catch (e) {
        if (
          sessionId !== null &&
          latest.current.project?.sessionId !== sessionId
        ) {
          return;
        }
        setError(String(e));
      }
    },
    [buffers, latest, setError, setNotice, whenIdle],
  );

  /** 名前を変える。変わった本文はエディタに入れ、設定の画面は読み直す。できなければ誤りの文。 */
  const doRename = useCallback(
    async (next: string): Promise<string | null> => {
      const symbol = renaming;
      if (symbol === null) return null;
      const sessionId = latest.current.project?.sessionId ?? null;
      try {
        // 外部の変更と競合している章（選ぶ前）を書き換えると、まだ選んでいない外部の変更が消えるので拒否する。
        const preview = await renamePreview(symbol.target, next);
        const blocked = preview.story.filter((f) =>
          latest.current.conflicts.has(f),
        );
        if (blocked.length > 0)
          return `${blocked.join("、")} は外部の変更と競合しています。選んでから名前を変えてください`;
        const result = await applyRename(symbol.target, next, sessionId);
        if (
          sessionId !== null &&
          latest.current.project?.sessionId !== sessionId
        ) {
          return null;
        }
        const written = new Set(result.edit.story.map((c) => c.file));
        setDirty((set) => withoutFiles(set, written));
        for (const change of result.edit.story) {
          const before = buffers.current.get(change.file);
          saved.current.set(change.file, change.text);
          buffers.current.set(change.file, change.text);
          mergeBases.current.delete(change.file);
          if (
            change.file === latest.current.currentFile &&
            before !== undefined
          )
            replaceText(change.file, change.text, before, before);
        }
        setSavedVersion((n) => n + 1);
        setSettingsVersion((n) => n + 1);
        setIdeasVersion((n) => n + 1);
        setLayoutVersion((n) => n + 1);
        onSettingsWritten(result);
        // エントリのIDを変えたら、設定DBの画面は新しいパスのエントリを開く。
        const target = symbol.target;
        if (target.kind === "entry_id" && latest.current.screen === "bible") {
          const path = `bible/entries/${target.type_id}/${next}.md`;
          requestBible((seq) => ({ kind: "entry", path, seq }));
        }
        if (result.edit.problem !== null) {
          setError(
            `名前の変更の途中で書けませんでした（書いたもの：本文 ${result.edit.story.length}ファイル、設定 ${result.edit.settings.length}ファイル）：${result.edit.problem}`,
          );
          return null;
        }
        whenIdle(() =>
          setNotice(
            `名前を変えました（本文 ${result.edit.story_edits}か所、設定 ${result.edit.settings.length}ファイル）`,
          ),
        );
        return null;
      } catch (e) {
        return String(e);
      }
    },
    [
      buffers,
      latest,
      mergeBases,
      onSettingsWritten,
      renaming,
      replaceText,
      requestBible,
      saved,
      setDirty,
      setError,
      setIdeasVersion,
      setLayoutVersion,
      setNotice,
      setSavedVersion,
      setSettingsVersion,
      whenIdle,
    ],
  );

  /** 章のファイル名を変える（T2-8）。保存していない変更と、エディタの状態は持ち越す。 */
  const onRenameChapter = useCallback(
    async (file: string, name: string): Promise<string | null> => {
      const sessionId = latest.current.project?.sessionId ?? null;
      try {
        const result = await renameChapter(file, name, sessionId);
        if (
          sessionId !== null &&
          latest.current.project?.sessionId !== sessionId
        ) {
          return null;
        }
        const to = result.file;
        for (const map of [
          buffers.current,
          saved.current,
          mergeBases.current,
          skipBases.current,
        ]) {
          const value = map.get(file);
          map.delete(file);
          if (value !== undefined) map.set(to, value);
        }
        setDirty((set) => {
          if (!set.has(file)) return set;
          const next = new Set(set);
          next.delete(file);
          next.add(to);
          return next;
        });
        setConflicts((map) => {
          const value = map.get(file);
          if (value === undefined) return map;
          const next = new Map(map);
          next.delete(file);
          next.set(to, value);
          return next;
        });
        const mode = latest.current.modes.get(file);
        if (mode !== undefined) selectMode(to, mode);
        setProject((p) =>
          p === null
            ? null
            : {
                ...p,
                files: withFile(
                  p.files.filter((f) => f !== file),
                  to,
                ),
              },
        );
        setLayoutVersion((n) => n + 1);
        if (latest.current.currentFile === file) {
          // 表示に必要なデータは、新しいファイル名で作る（`showSummary` は今のファイル名で作るため）。
          latest.current.currentFile = to;
          setCurrentFile(to);
        }
        showSummary(result.summary, result.checks);
        return null;
      } catch (e) {
        return String(e);
      }
    },
    [
      buffers,
      latest,
      mergeBases,
      saved,
      selectMode,
      setConflicts,
      setCurrentFile,
      setDirty,
      setLayoutVersion,
      setProject,
      showSummary,
      skipBases,
    ],
  );

  /** 章を消す（確認してから。T2-8）。 */
  const onDeleteChapter = useCallback(
    async (file: string) => {
      const scenes =
        latest.current.project?.summary.scenes.filter((s) => s.file === file)
          .length ?? 0;
      const sessionId = latest.current.project?.sessionId ?? null;
      const ok = await confirm(
        `${file} を削除しますか？（シーン ${scenes}個${latest.current.dirty.has(file) ? "、保存していない変更あり" : ""}）。元に戻すには Git などを使います。`,
        "章を削除",
      );
      if (!ok) return;
      if (
        sessionId !== null &&
        latest.current.project?.sessionId !== sessionId
      ) {
        return;
      }
      try {
        const result = await deleteChapter(file, sessionId);
        if (
          sessionId !== null &&
          latest.current.project?.sessionId !== sessionId
        ) {
          return;
        }
        closeFile(file);
        showSummary(result.summary, result.checks);
        whenIdle(() => {
          if (
            sessionId !== null &&
            latest.current.project?.sessionId !== sessionId
          ) {
            return;
          }
          setNotice(`${file} を削除しました`);
        });
      } catch (e) {
        if (
          sessionId !== null &&
          latest.current.project?.sessionId !== sessionId
        ) {
          return;
        }
        setError(String(e));
      }
    },
    [closeFile, latest, setError, setNotice, showSummary, whenIdle],
  );

  return {
    renaming,
    setRenaming,
    onAddChapter,
    onRename,
    doRename,
    onRenameChapter,
    onDeleteChapter,
  };
}
