// 作品の開閉・ファイル監視（workspace-changed）・本文保存・競合マージ・未保存確認ダイアログのライフサイクル。

import {
  type Dispatch,
  type MutableRefObject,
  type RefObject,
  type SetStateAction,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import {
  applyMerge,
  createProject,
  devSettings,
  guardClose,
  keepMine,
  mergeView,
  onWorkspaceChanged,
  onWorkspaceError,
  openProject,
  parseBuffer,
  pickNewProjectFolder,
  pickProjectFolder,
  recentProjects,
  reloadFile,
  saveFile,
  viewModes,
} from "../core/api.ts";
import type {
  AssistData,
  EditorSettings,
  IrDiagnostic,
  MergeChoice,
  MergeView,
  OpenedProject,
  RecentProject,
  SceneInfo,
  Summary,
  ViewMode,
  WorkspaceChanged,
} from "../core/types.ts";
import type { Analysis, Focus, Replace } from "../editor/Editor.tsx";
import { rememberBase } from "../editor/merge.ts";
import type { Screen } from "../shell/LeftBar.tsx";
import {
  type DraftScreen,
  leaveProjectAsk,
  leaveSourceAsk,
  type UnsavedAsk,
  type UnsavedChoice,
} from "../shell/unsaved.ts";
import {
  analysisFor,
  applyWorkspaceChanges,
  blurActive,
  type Conflict,
  measureIpc,
  type ProjectView,
  SAVE_WAIT_MS,
  withoutConflict,
} from "./helpers.ts";

export interface MergeSession {
  readonly file: string;
  readonly mine: string;
  readonly sent: string | null;
  readonly base: string | null;
  readonly view: MergeView;
}

export interface SaveFailure {
  readonly file: string;
  readonly message: string;
}

export interface WorkspaceLatest {
  project: ProjectView | null;
  currentFile: string | null;
  dirty: ReadonlySet<string>;
  conflicts: ReadonlyMap<string, Conflict>;
  modes: ReadonlyMap<string, ViewMode>;
  currentScene: string | null;
  assist: AssistData | null;
  settingsDrafts: ReadonlySet<string>;
  screen: Screen;
  narrow: boolean;
}

export interface UseWorkspaceSessionOptions {
  readonly latest: MutableRefObject<WorkspaceLatest>;
  readonly buffers: MutableRefObject<Map<string, string>>;
  readonly saved: MutableRefObject<Map<string, string>>;
  readonly mergeBases: MutableRefObject<Map<string, string>>;
  readonly skipBases: MutableRefObject<Map<string, string>>;
  readonly requestSeq: MutableRefObject<number>;
  readonly composing: MutableRefObject<boolean>;
  readonly afterComposition: MutableRefObject<(() => void)[]>;
  readonly parseError: MutableRefObject<string | null>;
  readonly replaceText: (
    file: string,
    text: string,
    expected: string | null,
    base?: string | null,
  ) => void;
  readonly whenIdle: (update: () => void) => void;
  readonly showSummary: (
    summary: Summary,
    checks?: readonly IrDiagnostic[],
  ) => void;
  readonly closeFile: (file: string) => void;
  readonly setProject: Dispatch<SetStateAction<ProjectView | null>>;
  readonly setScreen: Dispatch<SetStateAction<Screen>>;
  readonly setVisited: Dispatch<SetStateAction<ReadonlySet<Screen>>>;
  readonly setCurrentFile: Dispatch<SetStateAction<string | null>>;
  readonly setAnalysis: Dispatch<SetStateAction<Analysis | null>>;
  readonly setFocus: Dispatch<SetStateAction<Focus | null>>;
  readonly setReplace: Dispatch<SetStateAction<Replace | null>>;
  readonly setDirty: Dispatch<SetStateAction<ReadonlySet<string>>>;
  readonly setConflicts: Dispatch<
    SetStateAction<ReadonlyMap<string, Conflict>>
  >;
  readonly setError: Dispatch<SetStateAction<string | null>>;
  readonly setNotice: Dispatch<SetStateAction<string | null>>;
  readonly setAssist: Dispatch<SetStateAction<AssistData | null>>;
  readonly setEditorSettings: Dispatch<SetStateAction<EditorSettings>>;
  readonly setCurrentScene: Dispatch<SetStateAction<string | null>>;
  readonly setScene: Dispatch<SetStateAction<SceneInfo | null>>;
  readonly setSettingsVersion: Dispatch<SetStateAction<number>>;
  readonly setIdeasVersion: Dispatch<SetStateAction<number>>;
  readonly setPlotVersion: Dispatch<SetStateAction<number>>;
  readonly setLayoutVersion: Dispatch<SetStateAction<number>>;
  readonly setNotesVersion: Dispatch<SetStateAction<number>>;
  readonly setSettingsDrafts: Dispatch<SetStateAction<ReadonlySet<string>>>;
  readonly setModes: Dispatch<SetStateAction<ReadonlyMap<string, ViewMode>>>;
  readonly setSavedVersion: Dispatch<SetStateAction<number>>;
  readonly setOpenSeq: Dispatch<SetStateAction<number>>;
  /** 外部で ai/proposals が変わった通知（後から作る aiWork に接続するための ref）。 */
  readonly onProposalsChangedRef: RefObject<() => void>;
  /** 作品を開き直したときに他コントローラの状態を初期化する ref。 */
  readonly onResetProjectViewsRef: RefObject<() => void>;
}

export function useWorkspaceSession({
  latest,
  buffers,
  saved,
  mergeBases,
  skipBases,
  requestSeq,
  composing,
  afterComposition,
  parseError,
  replaceText,
  whenIdle,
  showSummary,
  closeFile,
  setProject,
  setScreen,
  setVisited,
  setCurrentFile,
  setAnalysis,
  setFocus,
  setReplace,
  setDirty,
  setConflicts,
  setError,
  setNotice,
  setAssist,
  setEditorSettings,
  setCurrentScene,
  setScene,
  setSettingsVersion,
  setIdeasVersion,
  setPlotVersion,
  setLayoutVersion,
  setNotesVersion,
  setSettingsDrafts,
  setModes,
  setSavedVersion,
  setOpenSeq,
  onProposalsChangedRef,
  onResetProjectViewsRef,
}: UseWorkspaceSessionOptions) {
  const [recent, setRecent] = useState<RecentProject[]>([]);
  const [saving, setSaving] = useState(0);
  const [saveFailed, setSaveFailed] = useState<SaveFailure | null>(null);
  const [merge, setMerge] = useState<MergeSession | null>(null);
  const [unsavedDialog, setUnsavedDialog] = useState<{
    readonly ask: UnsavedAsk;
    readonly resolve: (choice: UnsavedChoice) => void;
  } | null>(null);
  const [unsavedSaving, setUnsavedSaving] = useState(false);
  const [unsavedError, setUnsavedError] = useState<string | null>(null);
  const [saveRequest, setSaveRequest] = useState(0);
  const [textVersion, setTextVersion] = useState(0);
  const saveWaiters = useRef(new Map<string, (ok: boolean) => void>());

  /** 保存していない変更の確認のダイアログを出し、回答を待つ（T4-20）。 */
  const askUnsaved = useCallback(
    (ask: UnsavedAsk) =>
      new Promise<UnsavedChoice>((resolve) => {
        setUnsavedError(null);
        setUnsavedSaving(false);
        setUnsavedDialog({ ask, resolve });
      }),
    [],
  );

  /** 設定DB・変数・企画の画面から移る前に、ソース表示の未保存変更があれば聞く。 */
  const leaveSettings = useCallback(
    (go: () => void) => {
      const { settingsDrafts: drafts } = latest.current;
      const here = latest.current.screen;
      const draft =
        (here === "bible" && drafts.has("bible")) ||
        (here === "variables" && drafts.has("variables")) ||
        (here === "concept" && drafts.has("concept"));
      if (!draft) {
        go();
        return;
      }
      void askUnsaved(
        leaveSourceAsk(
          here as DraftScreen,
          "ソース表示に保存していない変更があります。破棄して移動しますか？",
        ),
      ).then((choice) => {
        if (choice !== "discard") return;
        // 画面は隠して残すので、その画面を外して作り直し、書きかけを本当に捨てる（T4-13）。
        setVisited((v) => {
          const next = new Set(v);
          next.delete(here);
          return next;
        });
        go();
      });
    },
    [askUnsaved, latest, setVisited],
  );

  const selectScreen = useCallback(
    (next: Screen) => {
      if (next === latest.current.screen) return;
      leaveSettings(() => {
        blurActive();
        setScreen(next);
      });
    },
    [latest, leaveSettings, setScreen],
  );

  const load = useCallback(
    (opened: OpenedProject) => {
      buffers.current = new Map(opened.files.map((f) => [f.path, f.text]));
      saved.current = new Map(opened.files.map((f) => [f.path, f.text]));
      const files = opened.files.map((f) => f.path);
      const first = files[0] ?? null;
      requestSeq.current += 1;
      afterComposition.current = [];
      setOpenSeq((n) => n + 1);
      setFocus(null);
      setReplace(null);
      setDirty(new Set());
      setSaveFailed(null);
      setConflicts(new Map());
      setMerge(null);
      mergeBases.current.clear();
      skipBases.current.clear();
      onResetProjectViewsRef.current();
      setProject({
        sessionId: opened.session_id,
        root: opened.root,
        title: opened.title,
        brackets: opened.brackets,
        summary: opened.summary,
        checks: opened.checks,
        files,
      });
      setCurrentFile(first);
      setAnalysis(
        first === null
          ? null
          : analysisFor(
              opened.summary,
              first,
              buffers.current.get(first) ?? "",
            ),
      );
      setScreen("text");
      setVisited(new Set());
      setError(null);
      setNotice(`${opened.title} を開きました`);
      setAssist(opened.assist);
      setEditorSettings(opened.editor);
      setCurrentScene(null);
      setScene(null);
      setSettingsDrafts(new Set());
      setModes(new Map());
      void viewModes()
        .then((m) => setModes(new Map(Object.entries(m))))
        .catch(() => {});
      void recentProjects().then(setRecent);
    },
    [
      afterComposition,
      buffers,
      mergeBases,
      onResetProjectViewsRef,
      requestSeq,
      saved,
      setAnalysis,
      setAssist,
      setConflicts,
      setCurrentFile,
      setCurrentScene,
      setDirty,
      setEditorSettings,
      setError,
      setFocus,
      setModes,
      setNotice,
      setOpenSeq,
      setProject,
      setReplace,
      setScene,
      setScreen,
      setSettingsDrafts,
      setVisited,
      skipBases,
    ],
  );

  const confirmDiscard = useCallback(async () => {
    const { dirty: files, settingsDrafts: drafts } = latest.current;
    if (files.size === 0 && drafts.size === 0) return true;
    const choice = await askUnsaved(
      leaveProjectAsk(files, drafts as ReadonlySet<DraftScreen>),
    );
    return choice !== "cancel";
  }, [askUnsaved, latest]);

  const open = useCallback(
    async (path: string) => {
      if (!(await confirmDiscard())) return;
      try {
        load(await openProject(path));
      } catch (e) {
        setError(String(e));
      }
    },
    [confirmDiscard, load, setError],
  );

  const openPicker = useCallback(async () => {
    const path = await pickProjectFolder();
    if (path !== null) await open(path);
  }, [open]);

  const create = useCallback(async () => {
    if (!(await confirmDiscard())) return;
    const path = await pickNewProjectFolder();
    if (path === null) return;
    try {
      load(await createProject(path));
    } catch (e) {
      setError(String(e));
    }
  }, [confirmDiscard, load, setError]);

  // 起動時：最近開いたものを読み、開発用の作品フォルダがあれば開く（IMEテストと、受け渡しの時間を測るため）。
  useEffect(() => {
    void recentProjects().then(setRecent);
    devSettings()
      .then(async (dev) => {
        if (dev.project === null) return;
        const opened = await openProject(dev.project);
        load(opened);
        if (dev.measure_ipc) await measureIpc(opened);
      })
      .catch((e: unknown) => setError(`コアに接続できません：${String(e)}`));
  }, [load, setError]);

  // 閉じる前に、保存していない変更があれば聞く。
  useEffect(() => {
    const unlisten = guardClose(confirmDiscard);
    return () => {
      void unlisten.then((f) => f());
    };
  }, [confirmDiscard]);

  // 外部の変更の通知。
  useEffect(() => {
    const onChanged = (event: WorkspaceChanged) => {
      const prevCurrent = latest.current.currentFile;
      const next = applyWorkspaceChanges(
        {
          files: latest.current.project?.files ?? [],
          currentFile: prevCurrent,
          dirty: latest.current.dirty,
          conflicts: latest.current.conflicts,
        },
        event,
        {
          buffers: buffers.current,
          saved: saved.current,
          mergeBases: mergeBases.current,
        },
      );
      for (const r of next.reparse) {
        void parseBuffer(r.file, r.text).catch(() => {});
      }
      for (const r of next.replacements) {
        replaceText(r.file, r.text, r.before);
      }
      if (next.settingsChanged) setSettingsVersion((n) => n + 1);
      if (next.ideasChanged) setIdeasVersion((n) => n + 1);
      if (next.plotChanged) setPlotVersion((n) => n + 1);
      if (next.proposalsChanged) onProposalsChangedRef.current();
      if (next.layoutChanged) setLayoutVersion((n) => n + 1);
      if (next.notesChanged) setNotesVersion((n) => n + 1);
      latest.current.conflicts = next.conflicts;
      latest.current.dirty = next.dirty;
      latest.current.currentFile = next.currentFile;
      if (latest.current.project !== null) {
        latest.current.project = {
          ...latest.current.project,
          title: event.title,
          brackets: event.brackets,
          files: next.files,
        };
      }
      setConflicts(next.conflicts);
      setMerge((m) =>
        m !== null &&
        event.changes.some((c) => "file" in c && c.file === m.file)
          ? null
          : m,
      );
      if (next.closed.size > 0) setDirty(next.dirty);
      if (next.currentFile !== prevCurrent) setCurrentFile(next.currentFile);
      setSavedVersion((n) => n + 1);
      setProject((p) =>
        p === null
          ? null
          : {
              ...p,
              title: event.title,
              brackets: event.brackets,
              files: next.files,
            },
      );
      setAssist(event.assist);
      setEditorSettings(event.editor);
      showSummary(event.summary, event.checks);
      if (next.changed.length > 0)
        setNotice(`外部の変更を取り込みました：${next.changed.join("、")}`);
      if (next.unreadable.length > 0)
        setError(
          `${next.unreadable.join("、")} をUTF-8で読めないので、外部の変更を取り込んでいません`,
        );
    };
    const unlistenChanged = onWorkspaceChanged((event) =>
      whenIdle(() => onChanged(event)),
    );
    const unlistenError = onWorkspaceError((message) =>
      whenIdle(() => setError(message)),
    );
    return () => {
      void unlistenChanged.then((f) => f());
      void unlistenError.then((f) => f());
    };
  }, [
    buffers,
    latest,
    mergeBases,
    onProposalsChangedRef,
    replaceText,
    saved,
    setAssist,
    setConflicts,
    setCurrentFile,
    setDirty,
    setEditorSettings,
    setError,
    setIdeasVersion,
    setLayoutVersion,
    setNotesVersion,
    setNotice,
    setPlotVersion,
    setProject,
    setSavedVersion,
    setSettingsVersion,
    showSummary,
    whenIdle,
  ]);

  const onIdle = useCallback(
    async (file: string, text: string) => {
      if (!buffers.current.has(file)) return;
      buffers.current.set(file, text);
      if (latest.current.conflicts.get(file)?.deleted === true) return;
      const seq = ++requestSeq.current;
      const sceneId = latest.current.currentScene;
      try {
        const result = await parseBuffer(file, text, sceneId);
        if (seq !== requestSeq.current) return;
        showSummary(result.summary);
        whenIdle(() => {
          if (seq !== requestSeq.current) return;
          setTextVersion((n) => n + 1);
          if (result.scene !== null && result.scene.scene === sceneId) {
            setScene(result.scene);
          }
          const failed = parseError.current;
          parseError.current = null;
          if (failed !== null) setError((e) => (e === failed ? null : e));
        });
      } catch (e) {
        if (seq !== requestSeq.current) return;
        whenIdle(() => {
          if (seq !== requestSeq.current) return;
          parseError.current = String(e);
          setError(String(e));
        });
      }
    },
    [
      buffers,
      latest,
      parseError,
      requestSeq,
      setError,
      setScene,
      showSummary,
      whenIdle,
    ],
  );

  const onComposingChange = useCallback(
    (value: boolean) => {
      composing.current = value;
      if (value) return;
      const waiting = afterComposition.current;
      afterComposition.current = [];
      for (const update of waiting) update();
    },
    [afterComposition, composing],
  );

  const onDirty = useCallback(
    (file: string, value: boolean) => {
      if (!buffers.current.has(file)) return;
      setDirty((set) => {
        if (set.has(file) === value) return set;
        const next = new Set(set);
        if (value) next.add(file);
        else next.delete(file);
        return next;
      });
    },
    [buffers, setDirty],
  );

  const keep = useCallback(
    async (
      file: string,
      text: string,
      base: string | null = mergeBases.current.get(file) ?? null,
    ) => {
      const kept = await keepMine(file, text, base);
      if (kept.disk === null) saved.current.delete(file);
      else saved.current.set(file, kept.disk);
      setConflicts((map) => withoutConflict(map, file));
      setSavedVersion((n) => n + 1);
      showSummary(kept.summary, kept.checks);
    },
    [mergeBases, saved, setConflicts, setSavedVersion, showSummary],
  );

  const onSave = useCallback(
    async (file: string, text: string): Promise<string | null> => {
      buffers.current.set(file, text);
      setSaving((n) => n + 1);
      const waiter = saveWaiters.current.get(file);
      let ok = false;
      try {
        if (latest.current.conflicts.has(file)) await keep(file, text);
        const result = await saveFile(
          file,
          text,
          saved.current.get(file) ?? null,
        );
        if (result.kind === "conflict") {
          setConflicts((map) =>
            new Map(map).set(file, { deleted: result.deleted }),
          );
          whenIdle(() =>
            setNotice(
              `${file} は外部で${result.deleted ? "削除" : "変更"}されていたので、保存していません`,
            ),
          );
          return null;
        }
        saved.current.set(file, result.text);
        mergeBases.current.delete(file);
        setSaveFailed((f) => (f?.file === file ? null : f));
        if (buffers.current.get(file) === text)
          buffers.current.set(file, result.text);
        setSavedVersion((n) => n + 1);
        showSummary(result.summary, result.checks);
        whenIdle(() => {
          setNotice(
            result.assigned > 0
              ? `${file} を保存しました（行IDを ${result.assigned} 行に付けました）`
              : `${file} を保存しました`,
          );
          setError(
            result.provenance_problem === null
              ? null
              : `出自の記録（ai/provenance.jsonl）を書けませんでした：${result.provenance_problem}`,
          );
        });
        ok = true;
        return result.text;
      } catch (e) {
        setSaveFailed({
          file,
          message: `${file} を保存できません：${String(e)}`,
        });
        whenIdle(() => setError(String(e)));
        return null;
      } finally {
        setSaving((n) => n - 1);
        if (waiter !== undefined && saveWaiters.current.get(file) === waiter) {
          saveWaiters.current.delete(file);
          waiter(ok);
        }
      }
    },
    [
      buffers,
      keep,
      latest,
      mergeBases,
      saved,
      setConflicts,
      setError,
      setNotice,
      setSavedVersion,
      showSummary,
      whenIdle,
    ],
  );

  const saveAllStory = useCallback(async (): Promise<string | null> => {
    for (const file of [...latest.current.dirty].sort()) {
      const ok =
        file === latest.current.currentFile
          ? await new Promise<boolean>((resolve) => {
              saveWaiters.current.set(file, resolve);
              setSaveRequest((n) => n + 1);
              setTimeout(() => {
                if (saveWaiters.current.get(file) !== resolve) return;
                saveWaiters.current.delete(file);
                resolve(false);
              }, SAVE_WAIT_MS);
            })
          : (await onSave(file, buffers.current.get(file) ?? "")) !== null;
      if (!ok)
        return `${file} を保存できませんでした。キャンセルして、本文の画面で確認してください。`;
    }
    return null;
  }, [buffers, latest, onSave]);

  const chooseUnsaved = useCallback(
    (choice: UnsavedChoice) => {
      const openDlg = unsavedDialog;
      if (openDlg === null) return;
      if (choice !== "save") {
        setUnsavedDialog(null);
        openDlg.resolve(choice);
        return;
      }
      setUnsavedSaving(true);
      setUnsavedError(null);
      void saveAllStory().then((problem) => {
        setUnsavedSaving(false);
        if (problem !== null) {
          setUnsavedError(problem);
          return;
        }
        setUnsavedDialog(null);
        openDlg.resolve("save");
      });
    },
    [unsavedDialog, saveAllStory],
  );

  const onReplaceSkipped = useCallback(
    (file: string, text: string) => {
      const base = skipBases.current.get(file);
      rememberBase(mergeBases.current, file, base);
      buffers.current.set(file, text);
      void parseBuffer(file, text).catch(() => {});
      setConflicts((map) => new Map(map).set(file, { deleted: false }));
    },
    [buffers, mergeBases, setConflicts, skipBases],
  );

  const startMerge = useCallback(
    async (file: string) => {
      try {
        const mine = buffers.current.get(file) ?? "";
        await parseBuffer(file, mine);
        const sent = mergeBases.current.get(file) ?? null;
        const view = await mergeView(file, sent);
        setMerge({
          file,
          mine,
          sent,
          base: sent ?? saved.current.get(file) ?? null,
          view,
        });
      } catch (e) {
        setError(String(e));
      }
    },
    [buffers, mergeBases, saved, setError],
  );

  const finishMerge = useCallback(
    async (choices: readonly MergeChoice[]) => {
      if (merge === null) return;
      const { file, mine, sent, base, view } = merge;
      try {
        const result = await applyMerge(file, sent, choices, view.token);
        mergeBases.current.delete(file);
        buffers.current.set(file, result.text);
        if (result.disk === null) saved.current.delete(file);
        else saved.current.set(file, result.disk);
        if (latest.current.currentFile === file)
          replaceText(file, result.text, mine, base);
        setConflicts((map) => withoutConflict(map, file));
        setSavedVersion((n) => n + 1);
        showSummary(result.summary, result.checks);
        setMerge(null);
        whenIdle(() =>
          setNotice(`${file} をマージしました。保存すると書きます`),
        );
      } catch (e) {
        setMerge(null);
        setError(String(e));
      }
    },
    [
      buffers,
      latest,
      merge,
      mergeBases,
      replaceText,
      saved,
      setConflicts,
      setError,
      setNotice,
      setSavedVersion,
      showSummary,
      whenIdle,
    ],
  );

  const resolveConflict = useCallback(
    async (file: string, reload: boolean) => {
      setMerge((m) => (m?.file === file ? null : m));
      const base = mergeBases.current.get(file) ?? null;
      mergeBases.current.delete(file);
      try {
        if (reload) {
          const result = await reloadFile(file);
          if (result.text === null) {
            closeFile(file);
          } else {
            buffers.current.set(file, result.text);
            saved.current.set(file, result.text);
            if (latest.current.currentFile === file)
              replaceText(file, result.text, null);
            setConflicts((map) => withoutConflict(map, file));
          }
          setSavedVersion((n) => n + 1);
          showSummary(result.summary, result.checks);
        } else {
          await keep(file, buffers.current.get(file) ?? "", base);
        }
      } catch (e) {
        setError(String(e));
      }
    },
    [
      buffers,
      closeFile,
      keep,
      latest,
      mergeBases,
      replaceText,
      saved,
      setConflicts,
      setError,
      setSavedVersion,
      showSummary,
    ],
  );

  const onStoryWritten = useCallback(
    (file: string, text: string) => {
      const before = saved.current.get(file);
      saved.current.set(file, text);
      if (latest.current.dirty.has(file)) {
        rememberBase(mergeBases.current, file, before);
        setConflicts((m) => new Map(m).set(file, { deleted: false }));
        const mine = buffers.current.get(file);
        if (mine !== undefined) void parseBuffer(file, mine).catch(() => {});
      } else {
        buffers.current.set(file, text);
        if (file === latest.current.currentFile && before !== undefined)
          replaceText(file, text, before);
      }
      setSavedVersion((n) => n + 1);
    },
    [
      buffers,
      latest,
      mergeBases,
      replaceText,
      saved,
      setConflicts,
      setSavedVersion,
    ],
  );

  return {
    recent,
    saving,
    saveFailed,
    merge,
    setMerge,
    unsavedDialog,
    unsavedSaving,
    unsavedError,
    saveRequest,
    textVersion,
    askUnsaved,
    leaveSettings,
    selectScreen,
    open,
    openPicker,
    create,
    onIdle,
    onComposingChange,
    onDirty,
    onSave,
    chooseUnsaved,
    onReplaceSkipped,
    startMerge,
    finishMerge,
    resolveConflict,
    onStoryWritten,
  };
}
