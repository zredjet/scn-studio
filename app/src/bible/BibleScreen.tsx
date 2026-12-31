// 設定DBの画面（docs/ui/mockups/04-bible.html、T1-10、D049）：型の一覧、エントリの一覧と検索、
// 型から作るフォームとソース表示、逆引き。
//
// - フォームで直した値は、コアがエントリのファイルの、そのキーの値だけを差し替えて書く（ほかの行と本文は
//   変えない）。差し替えられない書き方なら、書かずにソース表示で直すよう通知する。
// - 書くのは入力が決まったとき（項目ごとの自動保存）。書き込みは1つずつ順に行い、それぞれ、その時点で
//   画面が知っているファイルの内容を添える（外部で変わっていれば、コアが重ねるか、書かずに通知する）。
// - エントリを新しく作る（「＋」）。未登録の話者の登録（T1-8）もここへ渡される。
// - 型定義の編集（項目を足す・直す・並べ替える・消す）と、型を作る（「＋ 型」。T2-10、D061）。型は、空の型、
//   型のテンプレート、今ある型の複製から作れる（項目ごとコピーする。T4-9、D082）。
// - 立ち絵の差分は素材カタログから。「＋ 差分を追加」はカタログに仮素材の差分を足す（T3-6。コアの
//   `add_catalog_entries`）。AIに渡す内容は逆引きの欄に出す（T3-6）。

import {
  type KeyboardEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { CharacterDevStore } from "../app/useCharacterDevStore.ts";
import {
  addCatalogEntries,
  createEntry,
  createType,
  entryUsage,
  readBible,
  restoreEntryFieldsFromHistory,
  setEntryBody,
  setEntryField,
  typeTemplates,
  writeEntrySource,
} from "../core/api.ts";
import type {
  AssistData,
  BibleData,
  BibleWritten,
  EntryEdit,
  EntryFile,
  EntryRef,
  EntryUsage,
  FieldAdoptItem,
  FieldDiffItem,
  IrDiagnostic,
  SceneSummary,
  SettingsWrittenExtra,
  Summary,
  TypeTemplate,
} from "../core/types.ts";
import { HistoryModal } from "../history/HistoryModal.tsx";
import { RelationGraphView } from "../relations/RelationGraphView.tsx";
import { Icon } from "../shell/icons.tsx";
import {
  PanelResizeHandle,
  PanelWidthBar,
} from "../shell/PanelLayoutContext.tsx";
import { useScreenStatus } from "../shell/StatusBar.tsx";
import { bibleStatus } from "../shell/status.ts";
import { AiDraftResult, AiDraftRun, type BibleAi } from "./AiDraftPanel.tsx";
import {
  type CharacterDevAi,
  type CharacterDevDraft,
  CharacterDevPanel,
  type CharacterDevTab,
  type PartnerCharacter,
} from "./CharacterDevPanel.tsx";
import { EMPTY_DIFFS, EMPTY_UNDO } from "./characterDev.ts";
import {
  FieldInput,
  fieldClass,
  OriginBadge,
  type RefCandidate,
} from "./FieldInput.tsx";
import {
  bodyOfText,
  diagnosticsByKey,
  entryName,
  expressionNameProblem,
  type FieldChange,
  fileLabel,
  formFields,
  initialOf,
  matchesQuery,
  normalizeNewlines,
  typeOfPath,
} from "./fields.ts";
import {
  BODY_KEY,
  type FieldOrigin,
  fieldKey,
  isAiDraftEntry,
} from "./origin.ts";
import { SourceView } from "./SourceView.tsx";
import { TypeEditor } from "./TypeEditor.tsx";
import {
  refillTypeForm,
  typeSourceDefaults,
  typeSourceOf,
  typeSourceText,
} from "./typeform.ts";
import { UsagePanel } from "./UsagePanel.tsx";
import { useSourceGuard } from "./useSourceGuard.ts";

/** ほかの画面からの依頼（エントリを開く、キャラクターを開く、新しいエントリを作る、相関図を開く）。 */
export type BibleRequest =
  | { readonly kind: "entry"; readonly path: string; readonly seq: number }
  | { readonly kind: "character"; readonly id: string; readonly seq: number }
  | {
      readonly kind: "new";
      readonly typeId: string | null;
      readonly name: string;
      readonly seq: number;
    }
  | { readonly kind: "relations"; readonly seq: number };

interface Props {
  readonly projectRoot: string;
  readonly visible: boolean;
  readonly summary: Summary;
  readonly scenes: readonly SceneSummary[];
  /** すべての診断（段階0と段階1）。 */
  readonly diagnostics: readonly IrDiagnostic[];
  /** 設定ファイルが外部で変わった回数（読み直す）。 */
  readonly settingsVersion: number;
  /** 本文が保存された回数（相関図の共演・登場数更新用。T5-14）。 */
  readonly savedVersion: number;
  /** `layout.json` が外部で変わった回数（相関図の配置を読み直す。T5-14）。 */
  readonly layoutVersion?: number;
  readonly request: BibleRequest | null;
  /** 設定DB画面の表示切替（一覧／相関図）を App へ通知する（パネル幅・AIフォーカス制御用）。 */
  readonly onModeChange?: (mode: "list" | "relations") => void;
  /** 書いた後：補完の材料、表示に必要なデータ、検証の段階1の診断を画面に渡す。 */
  readonly onWritten: (
    result: {
      readonly assist: AssistData;
      readonly summary: Summary;
      readonly checks: readonly IrDiagnostic[];
    } & SettingsWrittenExtra,
  ) => void;
  /** 本文のその位置へ移る。 */
  readonly onOpenLocation: (file: string, offset: number) => void;
  /** 保存していないソース表示の変更があるか（閉じる前の確認）。 */
  readonly onUnsaved: (unsaved: boolean) => void;
  /** 依頼を処理した（App が依頼を消す。画面を開き直したときに繰り返さない）。 */
  readonly onRequestHandled: () => void;
  /** エントリのIDを変える（名前の変更の画面を開く。T2-8）。 */
  readonly onRenameEntry?: (typeId: string, id: string, name: string) => void;
  /** AI が書いた項目（ファイルとキー → 出自。T4-3）。 */
  readonly aiFields: ReadonlyMap<string, FieldOrigin>;
  /** 設定の下書き（T4-5）。 */
  readonly ai: BibleAi;
  /** キャラクター深掘りAI（T4-39〜T4-41、D095・D096）。 */
  readonly characterDev: CharacterDevAi;
  /** 作品単位のキャラ深掘りAI共有ストア（AiScreen と Undo・下書き・基準・差分を共有。T5-04）。 */
  readonly characterDevStore: CharacterDevStore;
  /** プロット表示（あらすじ）を開く（影響スキャンのあらすじ指摘から移動。T4-41）。 */
  readonly onOpenPlot?: (target?: {
    readonly file: string | null;
    readonly route: string | null;
  }) => void;
}

type Status =
  | { readonly kind: "idle" }
  | { readonly kind: "saving" }
  | { readonly kind: "saved" }
  | { readonly kind: "error"; readonly message: string };

/** 添え書き（モックの「台詞の話者判定に使われます」など）。キャラクターの型のときだけ。 */
const CHARACTER_HINTS: Readonly<Record<string, string>> = {
  name: "台詞の話者判定に使われます",
  aliases: "台詞の話者判定に使われます",
};

export function BibleScreen({
  projectRoot,
  visible,
  summary,
  scenes,
  diagnostics,
  settingsVersion,
  savedVersion,
  layoutVersion = 0,
  request,
  onModeChange,
  onWritten,
  onOpenLocation,
  onUnsaved,
  onRequestHandled,
  onRenameEntry,
  aiFields,
  ai,
  characterDev,
  characterDevStore,
  onOpenPlot,
}: Props) {
  const [data, setData] = useState<BibleData | null>(null);
  const [typeId, setTypeId] = useState<string | null>(null);
  const [path, setPath] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  /** 設定DB画面の表示切替：一覧・フォームか、キャラクター相関図（T5-14、D100）。 */
  const [screenMode, setScreenMode] = useState<"list" | "relations">("list");
  useEffect(() => {
    onModeChange?.(screenMode);
  }, [screenMode, onModeChange]);
  const [view, setView] = useState<"form" | "source">("form");
  const [historyFile, setHistoryFile] = useState<{
    readonly path: string;
    readonly title: string;
  } | null>(null);
  /** キャラクター表示時の右カラムのタブ（逆引き／キャラ深掘りAI。T4-39、D095）。 */
  const [rightTab, setRightTab] = useState<"usage" | "ai">("usage");
  /** キャラ深掘りAIのサブタブ。 */
  const [charDevTab, setCharDevTab] = useState<CharacterDevTab>("candidates");
  const [charDevFocusSeq, setCharDevFocusSeq] = useState(0);
  const readSeqRef = useRef(0);
  /** 作品切替によるアンマウント後にキュー済み書き込みが他作品へ漏れないよう監視する。 */
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  /** ソース表示に未保存の変更があるか（ある間は AI 案の採用を止めて衝突を防ぐ）。 */
  const [sourceDirty, setSourceDirty] = useState(false);
  const rightTabRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  const [usage, setUsage] = useState<EntryUsage | null>(null);
  const [creating, setCreating] = useState<{
    id: string;
    name: string;
    error: string | null;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** 型定義を直している（中央に型の編集を出す）。 */
  const [editingType, setEditingType] = useState(false);
  /**
   * 型を作る欄。`source` は元にするものの選択肢の値（`empty`・`template:<ID>`・`type:<ID>`）、`filled` は元を
   * 選んだときに入れた名前とID（人が書き換えていなければ、元を選び直したときに入れ替える）。
   */
  const [newType, setNewType] = useState<{
    id: string;
    name: string;
    source: string;
    filled: { readonly name: string; readonly id: string };
    error: string | null;
  } | null>(null);
  /** 型のテンプレート集（T4-9）。 */
  const [templates, setTemplates] = useState<readonly TypeTemplate[]>([]);
  /** 立ち絵の差分を足す欄（キャラクターのエントリのIDと、入れている名前）。 */
  const [newExpression, setNewExpression] = useState<{
    character: string;
    name: string;
    error: string | null;
  } | null>(null);
  /** 書き込みを1つずつ順に行う。 */
  const queue = useRef<Promise<void>>(Promise.resolve());
  /** 最新の設定DBの内容（書いた結果は、描き直しを待たずにここへ入れる。続けて書くときに使う）。 */
  const latest = useRef(data);
  latest.current = data;
  /** ソース表示の保存していない変更を捨ててよいかを聞いてから、移る。 */
  const { onSourceUnsaved, guard } = useSourceGuard(
    onUnsaved,
    "ソース表示に保存していない変更があります。破棄して移動しますか？",
    "bible",
  );
  const handleSourceUnsaved = useCallback(
    (dirty: boolean) => {
      setSourceDirty(dirty);
      onSourceUnsaved(dirty);
    },
    [onSourceUnsaved],
  );
  const onRightTabKeyDown = (
    event: KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => {
    const order: readonly ("usage" | "ai")[] = ["usage", "ai"];
    let next = index;
    if (event.key === "ArrowRight") next = (index + 1) % order.length;
    else if (event.key === "ArrowLeft")
      next = (index - 1 + order.length) % order.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = order.length - 1;
    else return;
    event.preventDefault();
    const target = order[next];
    if (target !== undefined) {
      setRightTab(target);
      rightTabRefs.current[next]?.focus();
    }
  };

  useEffect(() => {
    typeTemplates()
      .then(setTemplates)
      .catch(() => setTemplates([]));
  }, []);

  // 読む（開いたとき、設定が外や他画面で変わったとき）。世代番号で古い応答を捨てる。
  const syncFromBible = characterDevStore.syncFromBible;
  useEffect(() => {
    void settingsVersion;
    const seq = ++readSeqRef.current;
    readBible()
      .then((d) => {
        if (seq !== readSeqRef.current) return;
        latest.current = d;
        setData(d);
        setError(null);
        syncFromBible(d);
      })
      .catch((e: unknown) => {
        if (seq === readSeqRef.current) setError(String(e));
      });
  }, [settingsVersion, syncFromBible]);

  // 型の一覧：型の定義と、型の定義の無いフォルダ（W804）。キャラクターの型は、定義もフォルダも無くても
  // 出す（未登録の話者を登録できるように）。
  const types = useMemo(() => {
    if (data === null) return [];
    const list = data.types.map((t) => ({
      id: t.id,
      name: t.name,
      defined: true,
    }));
    for (const id of [
      ...data.files.map((f) => typeOfPath(f.path)),
      data.character_type,
    ]) {
      if (!list.some((t) => t.id === id)) {
        list.push({ id, name: id, defined: false });
      }
    }
    return list;
  }, [data]);
  const typeNames = useMemo(
    () => new Map(types.map((t) => [t.id, t.name])),
    [types],
  );
  /** 型の項目の名前（キー → 名前。AI の下書きの案に出す。T4-5）。 */
  const fieldLabels = useMemo(() => {
    const labels: Record<string, string> = { name: "名前" };
    for (const t of data?.types ?? [])
      for (const f of t.fields) labels[f.key] ??= f.label;
    return labels;
  }, [data]);

  // 選んでいる型が無ければ、キャラクターの型（無ければ最初の型）を選ぶ。
  const currentType =
    types.find((t) => t.id === typeId) ??
    types.find((t) => t.id === data?.character_type) ??
    types[0] ??
    null;
  const files = useMemo(
    () =>
      (data?.files ?? []).filter(
        (f) => currentType !== null && typeOfPath(f.path) === currentType.id,
      ),
    [data, currentType],
  );
  const shown = files.filter((f) => matchesQuery(f, query));
  const file =
    data?.files.find(
      (f) => f.path === path && typeOfPath(f.path) === currentType?.id,
    ) ??
    files[0] ??
    null;
  const entry = file?.entry ?? null;
  const entryType = data?.types.find((t) => t.id === entry?.type_id);
  const otherCharacters = useMemo<readonly PartnerCharacter[]>(() => {
    if (data === null || entry === null) return [];
    const charType = data.character_type;
    return data.files
      .filter(
        (f) =>
          f.entry !== null &&
          f.entry.type_id === charType &&
          f.entry.path !== entry.path,
      )
      .map((f) => ({
        path: f.path,
        id: f.entry?.id ?? "",
        name: f.entry !== null ? entryName(f.entry) : f.path,
      }));
  }, [data, entry]);

  // ほかの画面からの依頼（設定DBを読み終えてから、1回だけ）。
  const handled = useRef<number | null>(null);
  useEffect(() => {
    if (request === null || data === null || handled.current === request.seq)
      return;
    handled.current = request.seq;
    onRequestHandled();
    if (request.kind === "relations") {
      guard(() => setScreenMode("relations"));
    } else if (request.kind === "entry") {
      setScreenMode("list");
      setTypeId(typeOfPath(request.path));
      setPath(request.path);
      setQuery("");
    } else if (request.kind === "character") {
      const found = data.files.find(
        (f) =>
          f.entry !== null &&
          f.entry.type_id === data.character_type &&
          f.entry.id === request.id,
      );
      setScreenMode("list");
      setTypeId(data.character_type);
      if (found !== undefined) setPath(found.path);
      setQuery("");
    } else {
      setScreenMode("list");
      setTypeId(request.typeId ?? data.character_type);
      setCreating({ id: "", name: request.name, error: null });
    }
  }, [request, data, onRequestHandled, guard]);

  // 逆引きを取り直す（エントリを選んだとき、設定や本文が変わったとき）。
  const entryPath = entry?.path ?? null;
  const entryText = file?.text ?? null;
  const activeFilePath = file?.path ?? null;
  // 別エントリへ切り替わったら開いている履歴モーダルを自動的に閉じる。
  useEffect(() => {
    void activeFilePath;
    setHistoryFile(null);
  }, [activeFilePath]);
  useEffect(() => {
    void scenes;
    void data;
    if (entryPath === null) {
      setUsage(null);
      return;
    }
    let live = true;
    entryUsage(entryPath)
      .then((u) => {
        if (live) setUsage(u);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [entryPath, data, scenes]);

  /** 立ち絵の差分を素材カタログに足す（仮素材。T3-6）。 */
  const addExpression = (character: string, name: string) => {
    const existing = latest.current?.expressions[character] ?? [];
    const problem = expressionNameProblem(name, existing);
    if (problem !== null) {
      setNewExpression({ character, name, error: problem });
      return;
    }
    setStatus({ kind: "saving" });
    addCatalogEntries([{ kind: "expression", character, name: name.trim() }])
      .then(async (result) => {
        onWritten(result);
        if (result.edit.kind === "unsupported") {
          setStatus({ kind: "error", message: result.edit.message });
          return;
        }
        const next = await readBible();
        latest.current = next;
        setData(next);
        setNewExpression(null);
        setStatus({ kind: "saved" });
      })
      .catch((e: unknown) => setStatus({ kind: "error", message: String(e) }));
  };

  /** 書いた結果を画面に入れる。 */
  const applied = useCallback(
    (result: BibleWritten): EntryEdit => {
      readSeqRef.current += 1;
      latest.current = result.bible;
      setData(result.bible);
      syncFromBible(result.bible);
      onWritten(result);
      const edit = result.edit;
      if (edit.kind === "conflict") {
        setStatus({
          kind: "error",
          message:
            "外部で同じ箇所が変わっていたので、書いていません。今の内容を読み込みました。もう一度直してください",
        });
      } else if (edit.kind === "unsupported") {
        setStatus({ kind: "error", message: edit.message });
      } else {
        setStatus({ kind: "saved" });
      }
      return edit;
    },
    [onWritten, syncFromBible],
  );

  /** 手編集や外部保存の後に古い採用差分・ドライランを無効化する。 */
  const clearTransientDiffs = characterDevStore.clearTransientDiffs;

  /** 書き込みを順に行う。`write` は書く時点で呼ぶ（null を返せば書かない）。 */
  const enqueue = useCallback(
    (write: () => Promise<BibleWritten> | null) =>
      new Promise<EntryEdit | null>((resolve) => {
        queue.current = queue.current.then(async () => {
          if (!mountedRef.current) {
            resolve(null);
            return;
          }
          try {
            const pending = write();
            if (pending === null) {
              resolve(null);
              return;
            }
            setStatus({ kind: "saving" });
            const written = await pending;
            if (!mountedRef.current) {
              resolve(null);
              return;
            }
            resolve(applied(written));
          } catch (e) {
            if (mountedRef.current) {
              setStatus({ kind: "error", message: String(e) });
            }
            resolve(null);
          }
        });
      }),
    [applied],
  );

  /** 書く時点のファイル（最新の内容）。読めなければ通知して null。 */
  const latestFile = (target: string): EntryFile | null => {
    const found = latest.current?.files.find((f) => f.path === target);
    if (found === undefined || found.text === null) {
      setStatus({ kind: "error", message: "ファイルを読めません" });
      return null;
    }
    return found;
  };

  const commitField = (
    key: string,
    change: FieldChange,
  ): Promise<EntryEdit | null> => {
    if (entry === null) return Promise.resolve(null);
    const target = entry.path;
    return enqueue(() => {
      const current = latestFile(target);
      if (current === null || current.text === null) return null;
      if (change.kind === "set") {
        return setEntryField(
          target,
          key,
          change.value,
          change.seen ?? current.text,
        );
      }
      const next = change.update(current.entry?.fields[key]);
      if (!next.ok) {
        setStatus({ kind: "error", message: next.error });
        return null;
      }
      return setEntryField(target, key, next.value, current.text);
    }).then((edit) => {
      if (edit?.kind === "saved") clearTransientDiffs(target);
      return edit;
    });
  };

  const commitBody = (
    body: string,
    seen: string,
  ): Promise<EntryEdit | null> => {
    if (entry === null) return Promise.resolve(null);
    if (normalizeNewlines(body) === normalizeNewlines(entry.body)) {
      return Promise.resolve(null);
    }
    const target = entry.path;
    return enqueue(() => setEntryBody(target, body, seen)).then((edit) => {
      if (edit?.kind === "saved") clearTransientDiffs(target);
      return edit;
    });
  };

  /** キャラ深掘りAIの案を採用する（単一・一括、置き換え・追記・リスト追加。退避・Undo・差分も同一キューで直列化。T4-39〜T4-41）。 */
  const adoptBlockedReason =
    view === "source" && sourceDirty
      ? "ソース表示に未保存の変更があります。保存するかフォーム表示へ戻してから採用します"
      : null;

  const adoptCharacterBatch = (
    items: readonly FieldAdoptItem[],
    task: string,
    model: string,
    undoLabel: string,
    options?: {
      readonly snapshotReason?: string | null;
      readonly overhaulSlotKeys?: readonly string[];
      readonly decisionKeys?: readonly string[];
    },
  ) => {
    if (entry === null || file === null) {
      return Promise.resolve({
        error: "エントリが選ばれていません",
        changedCount: 0,
        snapshotFile: null,
        snapshotProblem: null,
      });
    }
    if (adoptBlockedReason !== null) {
      return Promise.resolve({
        error: adoptBlockedReason,
        changedCount: 0,
        snapshotFile: null,
        snapshotProblem: null,
      });
    }
    const seen = file.text;
    if (seen === null) {
      return Promise.resolve({
        error: "ファイルを読めません",
        changedCount: 0,
        snapshotFile: null,
        snapshotProblem: null,
      });
    }
    return characterDevStore.adoptBatch({
      entryPath: entry.path,
      seen,
      items,
      taskId: task,
      model,
      undoLabel,
      snapshotReason: options?.snapshotReason,
      overhaulSlotKeys: options?.overhaulSlotKeys,
      decisionKeys: options?.decisionKeys,
      beforeEnqueue: () => queue.current,
      onApplied: (nextBible) => {
        if (!mountedRef.current) return;
        readSeqRef.current += 1;
        latest.current = nextBible;
        setData(nextBible);
        setStatus({ kind: "saved" });
      },
    });
  };

  const adoptCharacterItems = (
    items: readonly FieldAdoptItem[],
    task: string,
    model: string,
    decisionKeys?: readonly string[],
  ): Promise<string | null> =>
    adoptCharacterBatch(
      items,
      task,
      model,
      `AI案を採用（${items.length}項目）`,
      {
        decisionKeys,
      },
    ).then((r) => r.error);

  const undoCharacterChanges = () => {
    if (entry === null) {
      return Promise.resolve({
        error: "エントリが選ばれていません",
        provenanceProblem: null,
      });
    }
    if (adoptBlockedReason !== null) {
      return Promise.resolve({
        error: adoptBlockedReason,
        provenanceProblem: null,
      });
    }
    return characterDevStore.undoChanges({
      entryPath: entry.path,
      beforeEnqueue: () => queue.current,
      onApplied: (nextBible) => {
        if (!mountedRef.current) return;
        readSeqRef.current += 1;
        latest.current = nextBible;
        setData(nextBible);
        setStatus({ kind: "saved" });
      },
    });
  };

  const snapshotCharacter = (reason: string | null) => {
    if (entry === null) {
      return Promise.resolve({
        file: null,
        error: "エントリが選ばれていません",
        problem: null,
      });
    }
    if (adoptBlockedReason !== null) {
      return Promise.resolve({
        file: null,
        error: adoptBlockedReason,
        problem: null,
      });
    }
    return characterDevStore.snapshot({
      entryPath: entry.path,
      reason,
      beforeEnqueue: () => queue.current,
    });
  };

  /** 見直しタブから影響確認タブへ移る（下書き未初期化でも確実に `dry_run` / `recent` をセットしフォーカスを移す）。 */
  const openImpactTab = (
    fallbackDraft: CharacterDevDraft,
    dryRun?: {
      readonly diffs: readonly FieldDiffItem[];
      readonly label: string;
    },
  ) => {
    if (entry !== null) {
      characterDevStore.setDryRun(entry.path, fallbackDraft, dryRun);
    }
    setCharDevTab("impact");
    setCharDevFocusSeq((n) => n + 1);
  };

  /** 影響スキャンの設定DBエントリ指摘をクリックしたときに、実在確認のうえでそのエントリを開く。 */
  const openEntryByPath = (targetPath: string): boolean => {
    const exists = data?.files.some((f) => f.path === targetPath) ?? false;
    if (!exists) return false;
    guard(() => {
      setTypeId(typeOfPath(targetPath));
      setPath(targetPath);
      setQuery("");
      setEditingType(false);
    });
    return true;
  };

  const candidates = useCallback(
    (target: string): RefCandidate[] => {
      if (target === "scene") {
        return scenes.map((s) => ({ id: s.id, name: `${s.id} ${s.title}` }));
      }
      return (data?.files ?? []).flatMap((f) =>
        f.entry !== null && f.entry.type_id === target
          ? [{ id: f.entry.id, name: entryName(f.entry) }]
          : [],
      );
    },
    [data, scenes],
  );

  /** エントリを開く（ソース表示の保存していない変更があれば聞く）。 */
  const openPath = (target: string) =>
    guard(() => {
      setTypeId(typeOfPath(target));
      setPath(target);
      setQuery("");
    });

  const openRef = (target: string, id: string) => {
    if (target === "scene") {
      // 本文の画面へ移る前の確認は、App が行う（ここで聞くと2回になる）。
      const s = scenes.find((x) => x.id === id);
      if (s !== undefined) onOpenLocation(s.file, s.span[0]);
      return;
    }
    const found = data?.files.find(
      (f) =>
        f.entry !== null && f.entry.type_id === target && f.entry.id === id,
    );
    if (found !== undefined) openPath(found.path);
  };

  const openUsageRef = (r: EntryRef) => {
    if (r.kind === "scene") openRef("scene", r.id);
    else if (r.path !== null) openPath(r.path);
  };

  const makeType = async () => {
    if (newType === null) return;
    try {
      const id = newType.id.trim();
      applied(
        await createType(id, newType.name.trim(), typeSourceOf(newType.source)),
      );
      setNewType(null);
      setTypeId(id);
      setPath(null);
      setQuery("");
      setCreating(null);
      setEditingType(true);
    } catch (e) {
      setNewType((t) => (t === null ? null : { ...t, error: String(e) }));
    }
  };

  const create = async () => {
    if (creating === null || currentType === null) return;
    try {
      const result = await createEntry(
        currentType.id,
        creating.id.trim(),
        creating.name.trim(),
      );
      applied(result);
      if (result.edit.kind === "created") setPath(result.edit.path);
      setCreating(null);
      setQuery("");
      setView("form");
    } catch (e) {
      setCreating((c) => (c === null ? null : { ...c, error: String(e) }));
    }
  };

  const fileDiagnostics = diagnostics.filter((d) => d.file === file?.path);
  const byKey = diagnosticsByKey(entry, fileDiagnostics);
  const brokenRefs = diagnostics.filter((d) => d.code === "W806").length;
  const entryCount = data?.files.filter((f) => f.entry !== null).length ?? 0;
  useScreenStatus(
    "bible",
    bibleStatus({
      type:
        currentType === null
          ? null
          : { name: currentType.name, entries: files.length },
      types: data?.types.length ?? 0,
      entries: entryCount,
      broken: brokenRefs,
      mode: screenMode,
    }),
  );

  if (data === null) {
    return (
      <div className="bible-screen-body">
        <p className="placeholder">{error ?? "設定DBを読んでいます…"}</p>
      </div>
    );
  }

  const isCharacter = entry !== null && entry.type_id === data.character_type;
  const form = entry === null ? null : formFields(entryType, entry);
  const definedType = data.types.find((t) => t.id === currentType?.id);

  if (screenMode === "relations") {
    return (
      <div className="bible-screen-body">
        <RelationGraphView
          projectRoot={projectRoot}
          visible={visible}
          settingsVersion={settingsVersion}
          savedVersion={savedVersion}
          layoutVersion={layoutVersion}
          summary={summary}
          scenes={scenes}
          onSwitchToList={() => setScreenMode("list")}
          onOpenEntry={(targetPath) => {
            setScreenMode("list");
            setView("form");
            setTypeId(typeOfPath(targetPath));
            setPath(targetPath);
            setQuery("");
            setEditingType(false);
          }}
          onOpenScene={(scene) => onOpenLocation(scene.file, scene.span[0])}
          onWritten={(written) => applied(written)}
        />
      </div>
    );
  }

  return (
    <div className="bible-screen-body">
      <nav className="bible-list list-column" aria-label="設定の型とエントリ">
        <div className="bible-mode-bar">
          <fieldset className="mode-switch" aria-label="設定DBの表示">
            <button type="button" aria-pressed={true} onClick={() => {}}>
              一覧・フォーム
            </button>
            <button
              type="button"
              aria-pressed={false}
              title="キャラクター相関図を開く"
              onClick={() => guard(() => setScreenMode("relations"))}
            >
              相関図
            </button>
          </fieldset>
        </div>
        <div className="panel-head">
          <h2 className="h-label">設定の型</h2>
          <button
            type="button"
            className="btn btn-icon"
            aria-label="型を作る"
            title="型を作る"
            aria-expanded={newType !== null}
            onClick={() =>
              setNewType(
                newType === null
                  ? {
                      id: "",
                      name: "",
                      source: "empty",
                      filled: { name: "", id: "" },
                      error: null,
                    }
                  : null,
              )
            }
          >
            ＋
          </button>
        </div>
        {newType !== null && (
          <form
            className="bible-create"
            onSubmit={(event) => {
              event.preventDefault();
              guard(() => void makeType());
            }}
          >
            <label>
              元にするもの
              <select
                value={newType.source}
                onChange={(event) => {
                  const source = event.target.value;
                  // 使われている型ID：定義のある型（コアが拒否するのと同じ。定義の無いフォルダの型IDは使える）。
                  const next = typeSourceDefaults(
                    typeSourceOf(source),
                    templates,
                    data.types,
                    data.types.map((t) => t.id),
                  );
                  setNewType({
                    ...newType,
                    ...refillTypeForm(newType, newType.filled, next),
                    source,
                    filled: next,
                    error: null,
                  });
                }}
              >
                <option value="empty">空の型</option>
                {templates.length > 0 && (
                  <optgroup label="テンプレート">
                    {templates.map((t) => (
                      <option key={t.id} value={`template:${t.id}`}>
                        {t.name}
                      </option>
                    ))}
                  </optgroup>
                )}
                {data.types.length > 0 && (
                  <optgroup label="今ある型を複製">
                    {data.types.map((t) => (
                      <option key={t.id} value={`type:${t.id}`}>
                        {t.name}
                      </option>
                    ))}
                  </optgroup>
                )}
              </select>
            </label>
            {(() => {
              const text = typeSourceText(
                typeSourceOf(newType.source),
                templates,
                data.types,
              );
              return text === null ? null : (
                <p className="context-faint bible-type-source">{text}</p>
              );
            })()}
            <label>
              名前
              <input
                // biome-ignore lint/a11y/noAutofocus: 作るときは名前から入れる
                autoFocus
                value={newType.name}
                onChange={(event) =>
                  setNewType({ ...newType, name: event.target.value })
                }
                required
              />
            </label>
            <label>
              ID（英数字と _）
              <input
                value={newType.id}
                pattern="[A-Za-z0-9_]+"
                onChange={(event) =>
                  setNewType({ ...newType, id: event.target.value })
                }
                required
              />
            </label>
            <div className="bible-create-buttons">
              <button type="submit" className="btn btn-primary">
                作る
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setNewType(null)}
              >
                やめる
              </button>
            </div>
            {newType.error !== null && (
              <span className="bible-field-error" role="alert">
                {newType.error}
              </span>
            )}
          </form>
        )}
        <div className="bible-type-list">
          {types.map((t) => (
            <button
              key={t.id}
              type="button"
              className="bible-type-item"
              aria-pressed={t.id === currentType?.id}
              onClick={() =>
                guard(() => {
                  setTypeId(t.id);
                  setPath(null);
                  setQuery("");
                  setCreating(null);
                  setEditingType(false);
                })
              }
            >
              <span>{t.defined ? t.name : `${t.id}（型の定義なし）`}</span>
              <span className="bible-count">
                {data.files.filter((f) => typeOfPath(f.path) === t.id).length}
              </span>
            </button>
          ))}
        </div>
        <div className="panel-head bible-entries-head">
          <h2 className="h-label">{currentType?.name ?? "エントリ"}</h2>
          <button
            type="button"
            className="btn btn-icon"
            title="エントリを作る"
            aria-label="エントリを作る"
            disabled={
              definedType === undefined &&
              currentType?.id !== data.character_type
            }
            onClick={() =>
              guard(() => {
                setView("form");
                setCreating({ id: "", name: "", error: null });
              })
            }
          >
            ＋
          </button>
        </div>
        <label className="search bible-list-search">
          <Icon name="search" size={14} />
          <input
            type="search"
            aria-label="名前・呼び名で絞り込む"
            placeholder="名前・呼び名で絞り込む"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
        {creating !== null && (
          <form
            className="bible-create"
            onSubmit={(event) => {
              event.preventDefault();
              guard(() => void create());
            }}
          >
            <span className="bible-create-title">
              {currentType?.name ?? ""}を作る
            </span>
            <label>
              名前
              <input
                value={creating.name}
                onChange={(event) =>
                  setCreating({ ...creating, name: event.target.value })
                }
                required
              />
            </label>
            <label>
              ID（英数字と _）
              <input
                // biome-ignore lint/a11y/noAutofocus: 作るときはIDから入れる
                autoFocus
                value={creating.id}
                pattern="[A-Za-z0-9_]+"
                onChange={(event) =>
                  setCreating({ ...creating, id: event.target.value })
                }
                required
              />
            </label>
            <div className="bible-create-buttons">
              <button type="submit" className="btn btn-primary">
                作る
              </button>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => setCreating(null)}
              >
                やめる
              </button>
            </div>
            {creating.error !== null && (
              <span className="bible-field-error" role="alert">
                {creating.error}
              </span>
            )}
          </form>
        )}
        <ul className="bible-entry-list">
          {shown.map((f) => {
            const label = fileLabel(f);
            return (
              <li key={f.path}>
                <button
                  type="button"
                  className="bible-entry-item"
                  aria-pressed={f.path === file?.path}
                  onClick={() => {
                    if (f.path !== file?.path || editingType)
                      guard(() => {
                        setPath(f.path);
                        setEditingType(false);
                      });
                  }}
                >
                  <span className="bible-initial">{initialOf(label)}</span>
                  <span className="bible-entry-text">
                    <span className="bible-entry-name">{label}</span>
                    <span className="bible-entry-sub">
                      {f.entry === null ? "読めないエントリ" : f.entry.id}
                    </span>
                  </span>
                </button>
              </li>
            );
          })}
          {shown.length === 0 && (
            <li className="empty bible-list-empty">
              {files.length === 0
                ? "エントリがありません。「＋」で作れます。"
                : "見つかりません。"}
            </li>
          )}
        </ul>
        <div className="bible-list-foot">
          {definedType !== undefined && (
            <button
              type="button"
              className="btn btn-link btn-sm"
              aria-pressed={editingType}
              title={`bible/types/${definedType.id}.yaml${definedType.builtin !== null ? "（組み込み）" : ""}`}
              onClick={() => guard(() => setEditingType(!editingType))}
            >
              {editingType
                ? "型の項目を閉じる"
                : `${definedType.name}の型の項目を直す`}
            </button>
          )}
          <section className="bible-ai" aria-label="AIで下書き">
            <h2 className="bible-small-heading">AIで下書き</h2>
            <span className="context-faint">
              未登録の話者、企画書の主要キャラ、参照先の無い参照のエントリを作り、空いている項目を書きます
            </span>
            <AiDraftRun ai={ai} target={null} />
          </section>
        </div>
      </nav>

      <main className="bible-main" aria-label="エントリの内容">
        {editingType && definedType !== undefined ? (
          <TypeEditor
            key={definedType.id}
            type={definedType}
            types={data.types}
            onWritten={applied}
            onClose={() => setEditingType(false)}
          />
        ) : file === null ? (
          <>
            <p className="placeholder">エントリを選んでください。</p>
            <AiDraftResult ai={ai} labels={fieldLabels} />
          </>
        ) : (
          <>
            <header className="bible-head">
              <span className="bible-initial large">
                {initialOf(fileLabel(file))}
              </span>
              <div className="bible-head-text">
                <h1>
                  {fileLabel(file)}
                  {entry !== null && isAiDraftEntry(entry.fields) && (
                    <span
                      className="tag tag-ai ai-draft-entry"
                      title="AI が作ったエントリです（フロントマターの status: ai-draft を消すか変えれば、確認したことになります）"
                    >
                      AI下書き
                    </span>
                  )}
                </h1>
                <span className="bible-path">
                  {file.path}
                  {entry !== null && onRenameEntry !== undefined && (
                    <button
                      type="button"
                      className="btn btn-link"
                      onClick={() =>
                        onRenameEntry(entry.type_id, entry.id, fileLabel(file))
                      }
                    >
                      IDを変える
                    </button>
                  )}
                </span>
              </div>
              <span className="flow-spacer" />
              <span className={`bible-status ${status.kind}`} role="status">
                {status.kind === "saving"
                  ? "保存中…"
                  : status.kind === "saved"
                    ? "保存済み"
                    : status.kind === "error"
                      ? status.message
                      : ""}
              </span>
              {entry !== null && (
                <button
                  type="button"
                  className="btn btn-sm"
                  title="Git 履歴や退避スナップショットと項目比較・部分復元"
                  onClick={() =>
                    guard(() => {
                      setView("form");
                      setHistoryFile({
                        path: file.path,
                        title: fileLabel(file),
                      });
                    })
                  }
                >
                  履歴・退避
                </button>
              )}
              <fieldset className="mode-switch" aria-label="表示モード">
                <button
                  type="button"
                  aria-pressed={view === "form" && entry !== null}
                  disabled={entry === null}
                  onClick={() => guard(() => setView("form"))}
                >
                  フォーム
                </button>
                <button
                  type="button"
                  aria-pressed={view === "source" || entry === null}
                  onClick={() => setView("source")}
                >
                  ソース
                </button>
              </fieldset>
            </header>
            {entry !== null && (
              <div className="bible-ai-bar">
                <AiDraftRun ai={ai} target={entry.path} />
              </div>
            )}
            <AiDraftResult ai={ai} labels={fieldLabels} />
            {(byKey.get("") ?? []).length > 0 && (
              <ul className="bible-file-problems">
                {(byKey.get("") ?? []).map((d) => (
                  <li key={`${d.code}-${d.span[0]}`} className={d.severity}>
                    {d.code} {d.message}
                  </li>
                ))}
              </ul>
            )}
            {file.text === null ? (
              <p className="placeholder">
                このファイルはUTF-8で読めないので、ここでは直せません。
              </p>
            ) : view === "source" || entry === null || form === null ? (
              <SourceView
                key={file.path}
                label={file.path}
                text={file.text}
                onUnsaved={handleSourceUnsaved}
                onSave={(text, seen) =>
                  enqueue(() => writeEntrySource(file.path, text, seen)).then(
                    (edit) => {
                      if (edit?.kind === "saved")
                        clearTransientDiffs(file.path);
                      return edit;
                    },
                  )
                }
              />
            ) : (
              <div className="bible-form-scroll">
                <form
                  className="bible-form"
                  onSubmit={(event) => event.preventDefault()}
                >
                  {form.fields.map((field) => (
                    <FieldInput
                      key={`${entry.path}:${field.key}`}
                      field={field}
                      value={entry.fields[field.key]}
                      typeNames={typeNames}
                      candidates={candidates}
                      problems={byKey.get(field.key) ?? []}
                      hint={
                        isCharacter ? CHARACTER_HINTS[field.key] : undefined
                      }
                      fileText={file.text ?? ""}
                      onCommit={(value) => commitField(field.key, value)}
                      onOpenRef={openRef}
                      origin={aiFields.get(fieldKey(entry.path, field.key))}
                    />
                  ))}
                  {form.extra.length > 0 && (
                    <div className="bible-field span-2">
                      <span className="bible-label">
                        型に無い項目
                        <span className="bible-label-note">
                          読むだけ（ソース表示で直す）
                        </span>
                      </span>
                      <dl className="bible-extra">
                        {form.extra.map((key) => (
                          <div key={key}>
                            <dt>{key}</dt>
                            <dd>{JSON.stringify(entry.fields[key])}</dd>
                          </div>
                        ))}
                      </dl>
                    </div>
                  )}
                  {isCharacter && (
                    <div className="bible-section span-2">
                      <h2 className="h2 bible-section-head">
                        立ち絵の差分
                        <span className="bible-label-note">
                          素材カタログの {entry.id} と同じもの
                        </span>
                      </h2>
                      {(data.expressions[entry.id] ?? []).length === 0 ? (
                        <span className="empty">
                          素材カタログに差分がありません
                        </span>
                      ) : (
                        <div className="bible-chips readonly">
                          {(data.expressions[entry.id] ?? []).map((e) => {
                            const placeholder = (
                              data.placeholders[entry.id] ?? []
                            ).includes(e);
                            return (
                              <span
                                key={e}
                                className={
                                  placeholder
                                    ? "bible-chip provisional"
                                    : "bible-chip"
                                }
                                title={
                                  placeholder
                                    ? "仮素材（ファイルがまだありません）"
                                    : undefined
                                }
                              >
                                {e}
                                {placeholder && (
                                  <span className="bible-chip-mark">仮</span>
                                )}
                              </span>
                            );
                          })}
                        </div>
                      )}
                      {newExpression?.character === entry.id ? (
                        <div className="bible-expression-add">
                          <input
                            type="text"
                            aria-label="新しい差分の名前"
                            value={newExpression.name}
                            placeholder="照れ"
                            onChange={(e) =>
                              setNewExpression({
                                character: entry.id,
                                name: e.target.value,
                                error: null,
                              })
                            }
                          />
                          <button
                            type="button"
                            className="btn btn-sm"
                            disabled={status.kind === "saving"}
                            onClick={() =>
                              addExpression(entry.id, newExpression.name)
                            }
                          >
                            カタログに足す
                          </button>
                          <button
                            type="button"
                            className="btn btn-sm"
                            onClick={() => setNewExpression(null)}
                          >
                            やめる
                          </button>
                          {newExpression.error !== null && (
                            <span className="bible-field-error" role="alert">
                              {newExpression.error}
                            </span>
                          )}
                        </div>
                      ) : (
                        <button
                          type="button"
                          className="bible-add-expression"
                          title="素材カタログに、このキャラクターの立ち絵の差分を仮素材として足します"
                          onClick={() =>
                            setNewExpression({
                              character: entry.id,
                              name: "",
                              error: null,
                            })
                          }
                        >
                          ＋ 差分を追加
                        </button>
                      )}
                    </div>
                  )}
                  {isCharacter && (
                    <div className="bible-section span-2">
                      <h2 className="h2 bible-section-head">
                        紐づく変数
                        <span className="bible-label-note">
                          名前空間が {entry.id} の変数
                        </span>
                      </h2>
                      {(usage?.variables ?? []).length === 0 ? (
                        <span className="empty">ありません</span>
                      ) : (
                        <div className="table-wrap">
                          <table className="table">
                            <thead>
                              <tr>
                                <th>名前</th>
                                <th>型</th>
                                <th>初期値</th>
                                <th>スコープ</th>
                                <th className="num">書き</th>
                                <th className="num">読み</th>
                              </tr>
                            </thead>
                            <tbody>
                              {(usage?.variables ?? []).map((v) => (
                                <tr key={v.key}>
                                  <td className="mono">
                                    {entryName(entry)}
                                    {v.key.slice(entry.id.length)}
                                  </td>
                                  <td>
                                    {v.type ?? "宣言なし"}
                                    {v.range === null
                                      ? ""
                                      : ` ${v.range[0]}〜${v.range[1]}`}
                                  </td>
                                  <td className="mono">{v.default ?? "—"}</td>
                                  <td>{v.scope ?? "—"}</td>
                                  <td className="num">{v.writes.length}</td>
                                  <td className="num">{v.reads.length}</td>
                                </tr>
                              ))}
                            </tbody>
                          </table>
                        </div>
                      )}
                    </div>
                  )}
                  <BodyField
                    key={`${entry.path}:body`}
                    body={entry.body}
                    fileText={file.text ?? ""}
                    onCommit={commitBody}
                    origin={aiFields.get(fieldKey(entry.path, BODY_KEY))}
                  />
                </form>
              </div>
            )}
          </>
        )}
      </main>

      {entry !== null ? (
        <>
          <PanelResizeHandle />
          <aside
            className="bible-usage ctx-column"
            aria-label={
              rightTab === "ai"
                ? isCharacter
                  ? "キャラ深掘りAI"
                  : "深掘りAI"
                : "逆引き"
            }
          >
            <PanelWidthBar />
            <div
              className="bible-right-tabs"
              role="tablist"
              aria-label="右パネルの表示切替"
            >
              <button
                ref={(el) => {
                  rightTabRefs.current[0] = el;
                }}
                id="bible-right-tab-usage"
                type="button"
                role="tab"
                className="bible-right-tab"
                aria-selected={rightTab === "usage"}
                aria-controls="bible-right-panel-usage"
                tabIndex={rightTab === "usage" ? 0 : -1}
                onClick={() => setRightTab("usage")}
                onKeyDown={(e) => onRightTabKeyDown(e, 0)}
              >
                逆引き
              </button>
              <button
                ref={(el) => {
                  rightTabRefs.current[1] = el;
                }}
                id="bible-right-tab-ai"
                type="button"
                role="tab"
                className="bible-right-tab"
                aria-selected={rightTab === "ai"}
                aria-controls="bible-right-panel-ai"
                tabIndex={rightTab === "ai" ? 0 : -1}
                onClick={() => setRightTab("ai")}
                onKeyDown={(e) => onRightTabKeyDown(e, 1)}
              >
                {isCharacter ? "キャラ深掘りAI" : "深掘りAI"}
              </button>
            </div>
            {rightTab === "usage" ? (
              <div
                id="bible-right-panel-usage"
                role="tabpanel"
                aria-labelledby="bible-right-tab-usage"
              >
                <UsagePanel
                  embedded
                  usage={usage}
                  typeNames={typeNames}
                  onOpenLocation={onOpenLocation}
                  onOpenRef={openUsageRef}
                />
              </div>
            ) : (
              <div
                id="bible-right-panel-ai"
                role="tabpanel"
                aria-labelledby="bible-right-tab-ai"
              >
                <CharacterDevPanel
                  entry={entry}
                  entryText={entryText}
                  characterName={entryName(entry)}
                  characterType={data.character_type}
                  typeName={entryType?.name ?? entry.type_id}
                  fields={entryType?.fields ?? []}
                  fieldLabels={{
                    ...fieldLabels,
                    ...Object.fromEntries(
                      (entryType?.fields ?? []).map(
                        (f) => [f.key, f.label] as const,
                      ),
                    ),
                  }}
                  otherCharacters={otherCharacters}
                  scenes={scenes}
                  settingsVersion={settingsVersion}
                  ai={characterDev}
                  tab={charDevTab}
                  focusTabSeq={charDevFocusSeq}
                  onTabChange={setCharDevTab}
                  draftsByEntry={characterDevStore.draftsByEntry}
                  onPatchDraft={characterDevStore.patchDraft}
                  adoptBlockedReason={adoptBlockedReason}
                  baselineText={
                    characterDevStore.baselineByEntry[entry.path] ?? null
                  }
                  undoStack={
                    characterDevStore.undoByEntry[entry.path] ?? EMPTY_UNDO
                  }
                  lastAdoptDiffs={
                    characterDevStore.lastDiffByEntry[entry.path]?.postText ===
                    entryText
                      ? (characterDevStore.lastDiffByEntry[entry.path]?.diffs ??
                        EMPTY_DIFFS)
                      : EMPTY_DIFFS
                  }
                  dryRun={characterDevStore.dryRunByEntry[entry.path] ?? null}
                  mutating={characterDevStore.mutating}
                  overhaulUnchecked={characterDevStore.overhaulUnchecked}
                  onToggleOverhaulUnchecked={
                    characterDevStore.toggleOverhaulUnchecked
                  }
                  overhaulModes={characterDevStore.overhaulModes}
                  onSetOverhaulMode={characterDevStore.setOverhaulMode}
                  onAdopt={adoptCharacterItems}
                  onAdoptBatch={adoptCharacterBatch}
                  onUndo={undoCharacterChanges}
                  onSnapshot={snapshotCharacter}
                  onOpenImpact={openImpactTab}
                  onOpenLocation={onOpenLocation}
                  onOpenEntryPath={openEntryByPath}
                  onOpenPlot={onOpenPlot}
                />
              </div>
            )}
          </aside>
        </>
      ) : (
        <UsagePanel
          usage={entry === null ? null : usage}
          typeNames={typeNames}
          onOpenLocation={onOpenLocation}
          onOpenRef={openUsageRef}
        />
      )}
      {historyFile !== null &&
        file !== null &&
        historyFile.path === file.path && (
          <HistoryModal
            kind="entry"
            file={historyFile.path}
            title={historyFile.title}
            onRestoreEntry={(targetPath, items, seen) =>
              enqueue(() =>
                restoreEntryFieldsFromHistory(targetPath, items, seen),
              ).then((edit) => {
                if (edit !== null && edit.kind === "saved") {
                  clearTransientDiffs(targetPath);
                }
                return edit;
              })
            }
            onClose={() => setHistoryFile(null)}
          />
        )}
    </div>
  );
}

/**
 * 本文（Markdown）。フォーカスが外れたときに、変わっていれば書く。打ち始めたときのファイルの内容を添える
 * （打っている間に外部で本文が変わっていれば、コアが書かずに通知する）。打っていない間は、下書きと元の内容を
 * 今のものに合わせる。
 */
export function BodyField({
  body,
  fileText,
  onCommit,
  id = "field-body",
  label = "本文（Markdown）",
  rows = 5,
  origin = null,
}: {
  readonly body: string;
  readonly fileText: string;
  readonly onCommit: (body: string, seen: string) => Promise<EntryEdit | null>;
  /** 入力欄のID（企画の画面のように、1つの画面に2つ置くとき）。 */
  readonly id?: string;
  readonly label?: string;
  readonly rows?: number;
  /** 本文の出自（AI が書いた・人が直した。T4-3）。 */
  readonly origin?: FieldOrigin | null;
}) {
  const [draft, setDraft] = useState(normalizeNewlines(body));
  const touched = useRef(false);
  const typed = useRef(0);
  const seen = useRef(fileText);
  const current = useRef(body);
  current.current = body;
  useEffect(() => {
    if (touched.current) return;
    seen.current = fileText;
    setDraft(normalizeNewlines(body));
  }, [body, fileText]);
  const commit = () => {
    if (!touched.current) return;
    touched.current = false;
    const stamp = typed.current;
    const sent = draft;
    void onCommit(draft, seen.current).then((edit) => {
      if (edit === null || edit.kind === "created") return;
      if (edit.kind === "saved") {
        // 外部の本文の変更とマージして書いた（書いた本文が送った下書きと違う）のに、書いている間に打っていたら、
        // 下書きはマージ前のまま。元を前のままにして、次に書くときに、もう一度マージさせる（外部の変更を通知なしに
        // 戻さない。T2-7、D058）。
        const merged =
          normalizeNewlines(bodyOfText(edit.text)) !== normalizeNewlines(sent);
        if (!(merged && typed.current !== stamp)) seen.current = edit.text;
        return;
      }
      if (typed.current !== stamp) return;
      if (edit.kind === "unsupported") {
        touched.current = true;
        return;
      }
      // 衝突：今の本文を出す。
      seen.current = edit.text;
      setDraft(normalizeNewlines(current.current));
    });
  };
  return (
    <div className={fieldClass(origin)}>
      <label className="bible-label" htmlFor={id}>
        {label}
        <span className="bible-label-note">フロントマターの後ろ</span>
        <OriginBadge origin={origin} />
      </label>
      <textarea
        id={id}
        className="bible-body"
        rows={rows}
        value={draft}
        onChange={(event) => {
          touched.current = true;
          typed.current += 1;
          setDraft(event.target.value);
        }}
        onBlur={commit}
      />
    </div>
  );
}
