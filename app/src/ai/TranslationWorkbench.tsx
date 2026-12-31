// AI 多言語翻訳ワークベンチ（T6-11、D105）：
// 1 シーン翻訳（チャンク制御・欠落行再試行・リファイン・並列比較連携・安全採用＆1 手 Undo）と
// 一括翻訳バッチ（シーン全チャンク／章／ルート／作品全体・言語別チェックポイント・途中再開・キャッシュ可視化）を統合提供する。

import {
  type KeyboardEvent,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { isComposingKey } from "../bible/fields.ts";
import {
  createLanguage,
  listI18nLanguages,
  readTranslations,
  restoreProductionFile,
  translationStatus,
} from "../core/api.ts";
import type {
  AiConnectionChoice,
  AiModelRole,
  AiPrepared,
  AiRoleStatus,
  AiTaskInfo,
  FindingFixHint,
  RefineRequest,
  SceneSummary,
  TranslateBatchScope,
  TranslateMode,
  TranslateProposalResolution,
  TranslationStatus,
} from "../core/types.ts";
import { AiMark } from "../shell/AiMark.tsx";
import { batchCacheHitPercent } from "./batch.ts";
import type { CompareRequest } from "./compare.ts";
import {
  AUTO_REPAIR_CONFIRM_NOTE,
  blocker,
  connectionBlocker,
  effortNote,
  estimateText,
  isNormalRun,
  needsCloudConfirm,
  preparedFor,
  progressText,
  type RunResult,
  type RunState,
  routeNames,
  type SkeletonTarget,
  STRUCTURED_NOTE,
  type TaskRunner,
  tokensText,
  trimmedText,
} from "./model.ts";
import { TranslationProposalReview } from "./ProductionProposalList.tsx";
import {
  buildTranslateRequestJson,
  COMMON_LANGUAGE_PRESETS,
  defaultLangLabel,
  extractRefineTargetLineId,
  formatBatchKindRunningMessage,
  groupTranslateBatchProposals,
  isValidLangCode,
  parseTranslateRequestJson,
  sanitizeDestinationLabel,
  TRANSLATE_MODE_LABEL,
  translateBatchScopeLabel,
  translateBatchStats,
} from "./production.ts";
import { RefineBar } from "./RefineBar.tsx";
import { translationsRefineOptions } from "./refineFormat.ts";
import { StreamingPreview } from "./StreamingPreview.tsx";
import type { useAiTranslateBatch } from "./useAiTranslateBatch.ts";

interface Props {
  readonly info: AiTaskInfo;
  readonly scenes: readonly SceneSummary[];
  readonly chapters: readonly string[];
  readonly selectedScene: string | null;
  readonly onSelectScene: (sceneId: string | null) => void;
  readonly requestedLang?: string | null;
  readonly requestedLangSeq?: number;
  readonly dirtyChapters: ReadonlySet<string>;
  readonly sessionId: number | null;
  readonly openSeq: number;
  readonly savedVersion: number;
  readonly notesVersion: number;
  readonly batch: ReturnType<typeof useAiTranslateBatch> | null;
  readonly connections: readonly AiConnectionChoice[];
  readonly roles: readonly AiRoleStatus[];
  readonly activeConnection: string | null;
  readonly onChooseConnection: (
    task: string,
    connection: string | null,
    role?: AiModelRole | null,
  ) => Promise<void>;
  readonly running: RunState | null;
  readonly result: RunResult | undefined;
  readonly onPrepare: (
    task: string,
    scene: string | null,
    route?: string | null,
    refine?: RefineRequest | null,
    fixHint?: FindingFixHint | null,
  ) => Promise<AiPrepared>;
  readonly onRun: (
    info: AiTaskInfo,
    scene: string | null,
    digest: string | null,
    target?: SkeletonTarget,
  ) => void;
  readonly onCancel: () => void;
  readonly onOpenScene: (scene: SceneSummary) => void;
  readonly onProductionMutated?: (info: {
    readonly file: string;
    readonly lang?: string | null;
  }) => void;
  readonly onLaunchCompare?: (request: CompareRequest) => void;
}

interface ProductionUndoBanner {
  readonly label: string;
  readonly undoToken: string;
  readonly file: string;
  readonly lang: string;
  readonly adoptedLineIds?: readonly string[];
  readonly fromBatch?: boolean;
  readonly batchId?: string | null;
  readonly batchRevision?: number | null;
}

export function TranslationWorkbench({
  info,
  scenes,
  chapters,
  selectedScene,
  onSelectScene,
  requestedLang = null,
  requestedLangSeq = 0,
  dirtyChapters,
  sessionId,
  openSeq,
  savedVersion,
  notesVersion,
  batch,
  connections,
  roles,
  activeConnection,
  onChooseConnection,
  running,
  result,
  onPrepare,
  onRun,
  onCancel,
  onOpenScene,
  onProductionMutated,
  onLaunchCompare,
}: Props) {
  const routes = useMemo(() => routeNames(scenes), [scenes]);
  const supportsBatch = info.task.id === "translate_scene" && batch !== null;
  const [subMode, setSubMode] = useState<"single" | "batch">(() =>
    supportsBatch && batch.running ? "batch" : "single",
  );
  const effectiveSubMode = supportsBatch ? subMode : "single";
  const [languages, setLanguages] = useState<readonly string[]>([]);
  const [lang, setLang] = useState<string>(
    () => batch?.runningLang ?? requestedLang ?? batch?.targetLang ?? "en",
  );
  const [langLabel, setLangLabel] = useState<string>(
    () =>
      defaultLangLabel(
        batch?.runningLang ?? requestedLang ?? batch?.targetLang ?? "en",
      ) ?? "",
  );
  const [addingLang, setAddingLang] = useState(false);
  const [newLangInput, setNewLangInput] = useState("");
  const [langError, setLangError] = useState<string | null>(null);
  const [status, setStatus] = useState<TranslationStatus | null>(null);
  const [yamlHasComments, setYamlHasComments] = useState(false);
  const lastHandledLangSeqRef = useRef<number>(requestedLangSeq);

  const [translateMode, setTranslateMode] = useState<TranslateMode>(
    "untranslated_and_stale",
  );
  const [instructions, setInstructions] = useState("");
  const [explicitLineIds, setExplicitLineIds] = useState<
    readonly string[] | null
  >(null);

  // 単発プリフライト状態（要求文字列と対にして古い確認の誤再利用を防ぐ）
  const [prepared, setPrepared] = useState<{
    readonly data: AiPrepared;
    readonly request: string;
  } | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [prepareError, setPrepareError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [noTargetsNotice, setNoTargetsNotice] = useState<string | null>(null);
  const prepareSeqRef = useRef(0);
  const activePrepareReqRef = useRef<string | null>(null);

  // バッチ設定状態
  const [batchScopeKind, setBatchScopeKind] =
    useState<TranslateBatchScope["kind"]>("chapter");
  const [batchChapter, setBatchChapter] = useState<string>(chapters[0] ?? "");
  const [batchRoute, setBatchRoute] = useState<string>("");
  const [batchIncludeCommon, setBatchIncludeCommon] = useState(false);
  const [batchSkipStubs, setBatchSkipStubs] = useState(true);
  const [discardChecked, setDiscardChecked] = useState(false);
  const [regenChecked, setRegenChecked] = useState(false);
  const [confirmClearBatch, setConfirmClearBatch] = useState(false);
  const [batchFilter, setBatchFilter] = useState<
    TranslateProposalResolution | "all"
  >("pending");

  // 採用後の 1 手 Undo & 通知
  const [undo, setUndo] = useState<ProductionUndoBanner | null>(null);
  const [undoBusy, setUndoBusy] = useState(false);
  const [localNotice, setLocalNotice] = useState<string | null>(null);

  const batchRunning = batch?.running === true;
  const batchPlanning = batch?.planning === true;
  const batchRunningLang = batch?.runningLang ?? null;
  const setBatchTargetLang = batch?.setTargetLang;
  const invalidateBatchPlan = batch?.invalidatePlan;

  // 実行中の翻訳バッチがある場合は対象言語を追従する。
  useEffect(() => {
    if (batchRunning && batchRunningLang !== null) {
      setLang(batchRunningLang);
      setLangLabel(defaultLangLabel(batchRunningLang) ?? "");
    }
  }, [batchRunning, batchRunningLang]);

  // 選択中の言語を上位の翻訳バッチコントローラへ同期する。
  useEffect(() => {
    if (
      setBatchTargetLang !== undefined &&
      !batchRunning &&
      isValidLangCode(lang)
    ) {
      setBatchTargetLang(lang);
    }
  }, [setBatchTargetLang, batchRunning, lang]);

  // 外部（LineNotesPanel 等）から対象言語が渡されたら seq ごとに 1 回だけ反映する（同言語の連続送出にも対応）。
  useEffect(() => {
    if (
      requestedLang != null &&
      requestedLang.trim() !== "" &&
      requestedLangSeq !== lastHandledLangSeqRef.current &&
      !batchRunning &&
      !batchPlanning
    ) {
      lastHandledLangSeqRef.current = requestedLangSeq;
      const clean = requestedLang.trim();
      setLang(clean);
      setLangLabel(defaultLangLabel(clean) ?? "");
    }
  }, [requestedLang, requestedLangSeq, batchRunning, batchPlanning]);

  // 作品の既存言語一覧を読む。
  useEffect(() => {
    void openSeq;
    void notesVersion;
    let live = true;
    listI18nLanguages()
      .then((list) => {
        if (!live) return;
        setLanguages(list);
        setLang((cur) => {
          if (cur !== "" && (list.includes(cur) || isValidLangCode(cur))) {
            return cur;
          }
          const next = list[0] ?? "en";
          setLangLabel(defaultLangLabel(next) ?? "");
          return next;
        });
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [openSeq, notesVersion]);

  // 選択言語の進捗と手書き YAML `#` コメント有無を読む。
  useEffect(() => {
    void openSeq;
    void notesVersion;
    void savedVersion;
    if (!isValidLangCode(lang) || !languages.includes(lang)) {
      setStatus(null);
      setYamlHasComments(false);
      return;
    }
    let live = true;
    Promise.all([
      translationStatus(lang).catch(() => null),
      readTranslations(lang).catch(() => null),
    ]).then(([st, trFile]) => {
      if (!live) return;
      setStatus(st);
      setYamlHasComments(trFile?.has_comments === true);
    });
    return () => {
      live = false;
    };
  }, [lang, languages, openSeq, notesVersion, savedVersion]);

  // 章リスト変更時の補完。
  useEffect(() => {
    const first = chapters[0];
    if (first !== undefined && !chapters.includes(batchChapter)) {
      setBatchChapter(first);
    }
  }, [chapters, batchChapter]);

  // 条件変更時に古い事前確認と明示行指定をリセット。
  const effectiveScene = selectedScene ?? scenes[0]?.id ?? null;
  const currentSceneObj = useMemo(
    () => scenes.find((s) => s.id === effectiveScene) ?? null,
    [scenes, effectiveScene],
  );
  const currentSceneDirty =
    currentSceneObj !== null && dirtyChapters.has(currentSceneObj.file);

  const requestJson = useMemo(
    () =>
      buildTranslateRequestJson({
        lang,
        langLabel,
        mode: translateMode,
        lineIds: explicitLineIds,
        instructions,
      }),
    [lang, langLabel, translateMode, explicitLineIds, instructions],
  );

  const currentDest = info.connection?.destination ?? null;
  const currentExecSig = info.connection?.execution_signature ?? null;
  const mustConfirm = needsCloudConfirm(info);

  useEffect(() => {
    void effectiveScene;
    void requestJson;
    void currentDest;
    void currentExecSig;
    void mustConfirm;
    // 欠落行再試行・次チャンク押下で直前に起動した同一 requestJson のプリフライトは潰さない。
    if (
      activePrepareReqRef.current !== null &&
      activePrepareReqRef.current === requestJson
    ) {
      return;
    }
    prepareSeqRef.current += 1;
    activePrepareReqRef.current = null;
    setPrepared(null);
    setPrepareError(null);
    setConfirming(false);
    setPreparing(false);
    setNoTargetsNotice(null);
  }, [effectiveScene, requestJson, currentDest, currentExecSig, mustConfirm]);

  const pendingBatchPlanId = batch?.pendingPlan?.planId;
  useEffect(() => {
    void pendingBatchPlanId;
    setDiscardChecked(false);
    setRegenChecked(false);
  }, [pendingBatchPlanId]);

  // バッチの条件入力が変わったら古い凍結計画・進行中計画を即座に無効化する。
  useEffect(() => {
    void batchScopeKind;
    void effectiveScene;
    void batchChapter;
    void batchRoute;
    void batchIncludeCommon;
    void batchSkipStubs;
    void translateMode;
    void instructions;
    void langLabel;
    invalidateBatchPlan?.();
  }, [
    batchScopeKind,
    effectiveScene,
    batchChapter,
    batchRoute,
    batchIncludeCommon,
    batchSkipStubs,
    translateMode,
    instructions,
    langLabel,
    invalidateBatchPlan,
  ]);

  const activeBatchIdForClear =
    batch?.checkpoint?.lang === lang ? batch.checkpoint.batch_id : null;
  useEffect(() => {
    void lang;
    void activeBatchIdForClear;
    setConfirmClearBatch(false);
  }, [lang, activeBatchIdForClear]);

  // シーンや言語が変わったらチャンク固定行 ID を解除する。
  useEffect(() => {
    void effectiveScene;
    void lang;
    void translateMode;
    setExplicitLineIds(null);
  }, [effectiveScene, lang, translateMode]);

  const handleAddLanguage = async () => {
    const code = newLangInput.trim();
    if (!isValidLangCode(code)) {
      setLangError(
        "言語コードは英数字と - / _ のみ（32文字以内・予約名不可）で指定してください（例：en, zh-CN, ko）",
      );
      return;
    }
    setLangError(null);
    try {
      await createLanguage(code, sessionId);
      const list = await listI18nLanguages();
      setLanguages(list);
      setLang(code);
      setLangLabel(defaultLangLabel(code) ?? "");
      setNewLangInput("");
      setAddingLang(false);
      onProductionMutated?.({ file: `i18n/${code}.yaml`, lang: code });
      setLocalNotice(`i18n/${code}.yaml を作成しました`);
    } catch (err: unknown) {
      setLangError(String(err));
    }
  };

  const onNewLangKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (isComposingKey(e)) return;
    if (e.key === "Enter") {
      e.preventDefault();
      void handleAddLanguage();
    } else if (e.key === "Escape") {
      e.preventDefault();
      setAddingLang(false);
      setNewLangInput("");
      setLangError(null);
    }
  };

  const shown =
    prepared !== null &&
    prepared.request === requestJson &&
    preparedFor(
      prepared.data,
      info.task.id,
      effectiveScene,
      currentDest,
      currentExecSig,
    )
      ? prepared.data
      : null;
  const shownRequest =
    shown !== null ? (prepared?.request ?? requestJson) : null;
  const blocked = blocker(info);
  const thisRunning = isNormalRun(running) && running?.task === info.task.id;
  const langValid = isValidLangCode(lang);
  const canSingleRun =
    blocked === null &&
    running === null &&
    !preparing &&
    effectiveScene !== null &&
    !currentSceneDirty &&
    langValid;

  const triggerSinglePrepare = (overrideLineIds?: readonly string[] | null) => {
    if (effectiveScene === null || !langValid) return;
    const req =
      overrideLineIds !== undefined
        ? buildTranslateRequestJson({
            lang,
            langLabel,
            mode: translateMode,
            lineIds: overrideLineIds,
            instructions,
          })
        : requestJson;
    activePrepareReqRef.current = req;
    const seq = ++prepareSeqRef.current;
    setPreparing(true);
    setPrepareError(null);
    setNoTargetsNotice(null);
    onPrepare(info.task.id, effectiveScene, req)
      .then((p) => {
        if (seq !== prepareSeqRef.current) return;
        if (p.nothing_to_do === true) {
          activePrepareReqRef.current = null;
          setNoTargetsNotice(p.nothing_to_do_reason);
          setConfirming(false);
          setPrepared(null);
        } else {
          setPrepared({ data: p, request: req });
        }
      })
      .catch((err: unknown) => {
        if (seq === prepareSeqRef.current) {
          activePrepareReqRef.current = null;
          setConfirming(false);
          setPrepareError(String(err));
        }
      })
      .finally(() => {
        if (seq === prepareSeqRef.current) setPreparing(false);
      });
  };

  const runSingle = (overrideLineIds?: readonly string[] | null) => {
    if (!canSingleRun || effectiveScene === null) return;
    const req =
      overrideLineIds !== undefined
        ? buildTranslateRequestJson({
            lang,
            langLabel,
            mode: translateMode,
            lineIds: overrideLineIds,
            instructions,
          })
        : requestJson;
    if (overrideLineIds !== undefined) {
      activePrepareReqRef.current = mustConfirm ? req : null;
      setExplicitLineIds(overrideLineIds);
    }
    setLocalNotice(null);
    setNoTargetsNotice(null);
    // クラウド送信前確認が有効なときは、必ず確認枠の「送る」ボタン経由でのみ実行する。
    if (mustConfirm) {
      setConfirming(true);
      if (shown === null || shownRequest !== req) {
        triggerSinglePrepare(overrideLineIds);
      }
      return;
    }
    setConfirming(false);
    onRun(info, effectiveScene, null, {
      route: req,
      file: null,
      newChapter: null,
    });
  };

  // 単発実行の結果（現在の対象言語・シーンと合致するもののみ表示）。
  const parsedResultReq =
    result?.kind === "ok" ? parseTranslateRequestJson(result.request) : null;
  const resultMatchesContext =
    result !== undefined &&
    (result.kind !== "ok" ||
      (result.scene === effectiveScene &&
        (parsedResultReq === null || parsedResultReq.lang === lang)));
  const activeResult = resultMatchesContext ? result : undefined;
  const resultItems =
    activeResult?.kind === "ok" ? (activeResult.translations ?? []) : [];
  const missingIds =
    activeResult?.kind === "ok" ? (activeResult.missingLineIds ?? []) : [];
  const resultMeta =
    activeResult?.kind === "ok" ? (activeResult.productionMeta ?? null) : null;

  const refineOptions = useMemo(
    () => translationsRefineOptions(resultItems),
    [resultItems],
  );
  const refineLineIds = useMemo(
    () => resultItems.map((it) => it.line),
    [resultItems],
  );
  const refineRequestJson = useMemo(
    () =>
      buildTranslateRequestJson({
        lang,
        langLabel,
        mode: translateMode,
        lineIds: refineLineIds.length > 0 ? refineLineIds : explicitLineIds,
        instructions,
      }),
    [
      lang,
      langLabel,
      translateMode,
      refineLineIds,
      explicitLineIds,
      instructions,
    ],
  );

  const refineRouteFor = (refine: RefineRequest | null | undefined): string => {
    const singleLineId = extractRefineTargetLineId(refine?.target_label);
    if (singleLineId !== null) {
      return buildTranslateRequestJson({
        lang,
        langLabel,
        mode: "all_lines",
        lineIds: [singleLineId],
        instructions,
      });
    }
    return refineRequestJson;
  };

  const refineRunner: TaskRunner = {
    info,
    running: thisRunning ? running : null,
    connections,
    roles,
    activeConnection,
    onChooseConnection,
    onPrepare: (taskId, sc, extra) =>
      onPrepare(
        taskId,
        sc,
        refineRouteFor(extra?.refine),
        extra?.refine ?? null,
        extra?.fixHint ?? null,
      ),
    onRun: (taskInfo, sc, digest, extra) =>
      onRun(taskInfo, sc, digest, {
        route: refineRouteFor(extra?.refine),
        file: null,
        newChapter: null,
        refine: extra?.refine ?? null,
        fixHint: extra?.fixHint ?? null,
        writePolicy: "propose",
        origin: extra?.origin,
      }),
    onCancel,
  };

  const handleUndo = async () => {
    if (undo === null || undoBusy) return;
    setUndoBusy(true);
    setLocalNotice(null);
    try {
      await restoreProductionFile({
        undoToken: undo.undoToken,
        expectedSessionId: sessionId,
      });
      if (
        undo.fromBatch &&
        batch !== null &&
        undo.adoptedLineIds !== undefined &&
        undo.adoptedLineIds.length > 0
      ) {
        await batch.markLines(undo.adoptedLineIds, "pending", {
          overrideLang: undo.lang,
          expectedBatchId: undo.batchId ?? null,
        });
      }
      onProductionMutated?.({ file: undo.file, lang: undo.lang });
      setUndo(null);
      setLocalNotice("直前の翻訳採用を取り消しました");
    } catch (err: unknown) {
      setLocalNotice(`取り消しに失敗しました：${String(err)}`);
    } finally {
      setUndoBusy(false);
    }
  };

  const currentBatchScope: TranslateBatchScope = useMemo(() => {
    if (batchScopeKind === "scene") {
      return { kind: "scene", scene_id: effectiveScene ?? "" };
    }
    if (batchScopeKind === "chapter") {
      return { kind: "chapter", file: batchChapter };
    }
    if (batchScopeKind === "route") {
      return {
        kind: "route",
        route: batchRoute === "" ? null : batchRoute,
        include_common: batchRoute !== "" && batchIncludeCommon,
      };
    }
    return { kind: "project" };
  }, [
    batchScopeKind,
    effectiveScene,
    batchChapter,
    batchRoute,
    batchIncludeCommon,
  ]);

  // 表示言語と一致するチェックポイントのみ描画する（言語切替時の旧言語誤操作を防ぐ）。
  const batchCheckpoint =
    batch?.checkpoint?.lang === lang ? batch.checkpoint : null;
  const batchGroups = useMemo(
    () =>
      batchCheckpoint !== null
        ? groupTranslateBatchProposals(batchCheckpoint)
        : [],
    [batchCheckpoint],
  );
  const batchGroupViews = useMemo(
    () =>
      batchGroups
        .map((group) => {
          const filtered =
            batchFilter === "all"
              ? group.proposals
              : group.proposals.filter((p) => p.resolution === batchFilter);
          if (filtered.length === 0) return null;
          const resMap: Record<string, TranslateProposalResolution> = {};
          for (const p of filtered) resMap[p.item.line] = p.resolution;
          return {
            group,
            items: filtered.map((p) => p.item),
            resMap,
          };
        })
        .filter((v): v is NonNullable<typeof v> => v !== null),
    [batchGroups, batchFilter],
  );
  const batchStats = useMemo(
    () =>
      batchCheckpoint !== null ? translateBatchStats(batchCheckpoint) : null,
    [batchCheckpoint],
  );
  const batchScopeReady =
    (batchScopeKind !== "scene" || effectiveScene !== null) &&
    (batchScopeKind !== "chapter" || batchChapter !== "");

  const sceneProgress = useMemo(() => {
    if (status === null || effectiveScene === null) return null;
    return status.scenes.find((s) => s.scene_id === effectiveScene) ?? null;
  }, [status, effectiveScene]);

  return (
    <div className="ai-workbench ai-prod-workbench">
      {/* 共通言語バー＆モード切替 */}
      <section className="ai-prod-header-card" aria-label="翻訳先言語とモード">
        <div
          className="ai-prod-mode-switch"
          role="tablist"
          aria-label="翻訳モード"
        >
          <button
            type="button"
            role="tab"
            className={
              effectiveSubMode === "single"
                ? "btn btn-primary btn-sm"
                : "btn btn-sm"
            }
            aria-selected={effectiveSubMode === "single"}
            onClick={() => setSubMode("single")}
          >
            1 シーン翻訳
          </button>
          {supportsBatch && (
            <button
              type="button"
              role="tab"
              className={
                effectiveSubMode === "batch"
                  ? "btn btn-primary btn-sm"
                  : "btn btn-sm"
              }
              aria-selected={effectiveSubMode === "batch"}
              onClick={() => setSubMode("batch")}
            >
              一括翻訳バッチ
              {batchRunning && "（実行中）"}
            </button>
          )}
          <span className="grow" />
          {status !== null && (
            <span className="t-caption t-2">
              {status.lang}：翻訳済み {status.translated_lines} /{" "}
              {status.total_lines}行
              {(status.stale_lines ?? 0) > 0 && (
                <span className="tag tag-warn">
                  {" "}
                  要再翻訳 {status.stale_lines}行
                </span>
              )}
            </span>
          )}
        </div>

        <div className="ai-prod-controls-row">
          <label className="ai-role-field">
            <span className="t-caption t-2">翻訳先の言語コード</span>
            <div className="ai-prod-lang-row">
              <select
                className="select"
                aria-label="翻訳先の言語"
                value={languages.includes(lang) ? lang : "__custom__"}
                disabled={batchRunning || batchPlanning || running !== null}
                onChange={(e) => {
                  const v = e.target.value;
                  if (v === "__custom__") return;
                  setLang(v);
                  setLangLabel(defaultLangLabel(v) ?? "");
                }}
              >
                {languages.map((code) => (
                  <option key={code} value={code}>
                    {code}
                    {defaultLangLabel(code)
                      ? `（${defaultLangLabel(code)}）`
                      : ""}
                  </option>
                ))}
                {!languages.includes(lang) && (
                  <option value="__custom__">
                    {lang}（未作成：採用時に自動作成）
                  </option>
                )}
              </select>
              <button
                type="button"
                className="btn btn-sm"
                disabled={batchRunning || batchPlanning}
                onClick={() => {
                  setAddingLang((v) => !v);
                  setLangError(null);
                }}
              >
                {addingLang ? "閉じる" : "＋ 言語を追加"}
              </button>
            </div>
          </label>

          <label className="ai-role-field">
            <span className="t-caption t-2">言語名メモ（任意）</span>
            <input
              type="text"
              className="input"
              placeholder="例：English / 簡体字中国語"
              value={langLabel}
              disabled={batchRunning || running !== null}
              onChange={(e) => setLangLabel(e.target.value)}
            />
          </label>

          <label className="ai-role-field">
            <span className="t-caption t-2">対象行の抽出範囲</span>
            <select
              className="select"
              value={translateMode}
              disabled={batchRunning || running !== null}
              onChange={(e) =>
                setTranslateMode(e.target.value as TranslateMode)
              }
            >
              {(
                [
                  "untranslated_and_stale",
                  "include_unmeasured",
                  "all_lines",
                ] as const
              ).map((m) => (
                <option key={m} value={m}>
                  {TRANSLATE_MODE_LABEL[m]}
                </option>
              ))}
            </select>
          </label>
        </div>

        {addingLang && (
          <div className="ai-prod-add-lang">
            <div className="ai-prod-preset-chips">
              {COMMON_LANGUAGE_PRESETS.filter(
                (p) => !languages.includes(p.code),
              ).map((p) => (
                <button
                  key={p.code}
                  type="button"
                  className="btn btn-sm"
                  onClick={() => setNewLangInput(p.code)}
                >
                  {p.code}（{p.label}）
                </button>
              ))}
            </div>
            <div className="notes-add-lang">
              <input
                type="text"
                className="input"
                value={newLangInput}
                placeholder="言語コード（例：en / zh-CN / ko）"
                aria-label="新しい言語コード"
                onChange={(e) => setNewLangInput(e.target.value)}
                onKeyDown={onNewLangKeyDown}
              />
              <button
                type="button"
                className="btn btn-primary btn-sm"
                disabled={newLangInput.trim() === ""}
                onClick={() => void handleAddLanguage()}
              >
                i18n/{newLangInput.trim() || "lang"}.yaml を作成
              </button>
            </div>
            {langError !== null && (
              <p className="notice notice-danger" role="alert">
                {langError}
              </p>
            )}
          </div>
        )}

        <label className="ai-role-field">
          <span className="t-caption t-2">
            翻訳方針メモ（任意・キャラ口調や用語の補足）
          </span>
          <input
            type="text"
            className="input"
            placeholder="例：少し落ち着いた文語調で／敬称（〜さん）は意訳せず残す"
            value={instructions}
            disabled={batchRunning || running !== null}
            onChange={(e) => setInstructions(e.target.value)}
          />
        </label>
      </section>

      {undo !== null && (
        <div className="notice ai-undo-bar">
          <span>{undo.label}</span>
          <button
            type="button"
            className="btn btn-sm"
            disabled={undoBusy}
            onClick={() => void handleUndo()}
          >
            取り消す
          </button>
        </div>
      )}
      {localNotice !== null && <p className="notice">{localNotice}</p>}

      {effectiveSubMode === "single" ? (
        <div className="ai-prod-single">
          <div className="ai-workbench-target">
            <label className="ai-scene-select">
              <span>対象のシーン</span>
              <select
                className="select"
                value={effectiveScene ?? ""}
                disabled={running !== null}
                onChange={(e) =>
                  onSelectScene(e.target.value === "" ? null : e.target.value)
                }
              >
                <option value="">選んでください</option>
                {scenes.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.id} {s.title}
                  </option>
                ))}
              </select>
            </label>
            {sceneProgress !== null && (
              <span className="t-caption t-2">
                {sceneProgress.translated}/{sceneProgress.total}行済
                {(sceneProgress.stale ?? 0) > 0 &&
                  ` · 要再翻訳 ${sceneProgress.stale}行`}
              </span>
            )}
            <span className="grow" />
            <button
              type="button"
              className="btn btn-sm"
              disabled={currentSceneObj === null}
              onClick={() => {
                if (currentSceneObj !== null) onOpenScene(currentSceneObj);
              }}
            >
              本文で開く
            </button>
          </div>

          {currentSceneDirty && currentSceneObj !== null && (
            <p className="notice notice-warn">
              {currentSceneObj.file} に未保存の変更があります。行 ID
              と原文ハッシュを正確に紐づけるため、保存してから翻訳を実行してください。
            </p>
          )}

          <div className="ai-actions">
            {thisRunning ? (
              <button type="button" className="btn btn-sm" onClick={onCancel}>
                取り消す
              </button>
            ) : (
              <>
                <button
                  type="button"
                  className="btn btn-primary"
                  disabled={!canSingleRun}
                  title={blocked ?? undefined}
                  onClick={() => runSingle()}
                >
                  <AiMark locked={connectionBlocker(info) !== null} />
                  {preparing
                    ? "文脈を組み立てています…"
                    : explicitLineIds !== null
                      ? `指定行（${explicitLineIds.length}行）を翻訳`
                      : "このシーンを翻訳提案"}
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  disabled={
                    effectiveScene === null ||
                    !langValid ||
                    currentSceneDirty ||
                    preparing ||
                    running !== null
                  }
                  onClick={() => {
                    setConfirming(false);
                    triggerSinglePrepare();
                  }}
                >
                  送信内容を見る
                </button>
                {onLaunchCompare !== undefined && (
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={
                      effectiveScene === null ||
                      !langValid ||
                      currentSceneDirty ||
                      running !== null
                    }
                    title="同じチャンクを 2〜3 モデルで並列翻訳して比較します"
                    onClick={() => {
                      if (effectiveScene === null) return;
                      onLaunchCompare({
                        taskId: info.task.id,
                        taskName: info.task.name,
                        scene: effectiveScene,
                        route: requestJson,
                        label: `AI翻訳（${lang} · ${effectiveScene}）`,
                      });
                    }}
                  >
                    モデル比較
                  </button>
                )}
                {explicitLineIds !== null && (
                  <button
                    type="button"
                    className="btn btn-link btn-sm"
                    onClick={() => setExplicitLineIds(null)}
                  >
                    チャンク指定を解除
                  </button>
                )}
              </>
            )}
          </div>

          {thisRunning && running !== null && (
            <>
              <p className="t-small t-2">{progressText(running)}</p>
              <StreamingPreview running={running} output={info.task.output} />
            </>
          )}

          {noTargetsNotice !== null && (
            <p className="notice">{noTargetsNotice}</p>
          )}
          {prepareError !== null && (
            <p className="notice notice-warn">{prepareError}</p>
          )}

          {shown !== null && (
            <div className="ai-confirm">
              <p>
                <strong>
                  {confirming
                    ? `クラウド（${shown.connection.name} · ${shown.connection.model}${sanitizeDestinationLabel(shown.connection.destination) !== "" ? ` · ${sanitizeDestinationLabel(shown.connection.destination)}` : ""}）へ翻訳依頼を送ります`
                    : `送信内容（${shown.connection.name} · ${shown.connection.model}）`}
                </strong>
              </p>
              {shown.production_meta != null && (
                <>
                  <p className="t-small t-2">
                    対象行：{shown.production_meta.target_line_ids.length} /{" "}
                    {shown.production_meta.total_eligible_lines} 行
                    {shown.production_meta.remaining_line_ids.length > 0 &&
                      `（残り ${shown.production_meta.remaining_line_ids.length} 行は次のチャンク）`}
                  </p>
                  {shown.production_meta.disclosure_categories.length > 0 && (
                    <p className="t-caption t-2">
                      送信カテゴリ：
                      {shown.production_meta.disclosure_categories.join("・")}
                    </p>
                  )}
                  {shown.production_meta.has_yaml_comments && (
                    <p className="notice notice-warn">
                      i18n/{lang}.yaml に手書きの #
                      コメントがあります。採用して保存すると手書きコメント行は再整形で失われます。
                    </p>
                  )}
                  {shown.production_meta.duplicate_ids_in_scene.length > 0 && (
                    <p className="notice notice-warn">
                      重複する行ID（
                      {shown.production_meta.duplicate_ids_in_scene
                        .map((id) => `^${id}`)
                        .join("、")}
                      ）は誤紐づけ防止のため対象外にしました。
                    </p>
                  )}
                </>
              )}
              <p className="context-faint">{estimateText(shown.assembled)}</p>
              {trimmedText(shown.assembled).map((t) => (
                <p key={t} className="context-faint ai-prepared-note">
                  {t}
                </p>
              ))}
              {effortNote(shown.connection.effort) !== null && (
                <p className="context-faint ai-prepared-note">
                  {effortNote(shown.connection.effort)}
                </p>
              )}
              {shown.connection.structured && (
                <p className="context-faint ai-prepared-note">
                  {STRUCTURED_NOTE}
                </p>
              )}
              <p className="context-faint ai-prepared-note">
                {AUTO_REPAIR_CONFIRM_NOTE}
              </p>
              {shown.assembled.problem !== null && (
                <p className="notice notice-warn">{shown.assembled.problem}</p>
              )}
              <details>
                <summary>指示（system）と依頼（user）</summary>
                <pre className="ai-preview">{shown.assembled.system}</pre>
                <pre className="ai-preview">{shown.assembled.user}</pre>
              </details>
              {confirming && (
                <div className="ai-actions">
                  <button
                    type="button"
                    className="btn btn-primary"
                    disabled={
                      shown.assembled.problem !== null ||
                      running !== null ||
                      blocked !== null
                    }
                    onClick={() => {
                      const confirmedReq = shownRequest ?? requestJson;
                      setConfirming(false);
                      activePrepareReqRef.current = null;
                      onRun(info, effectiveScene, shown.digest, {
                        route: confirmedReq,
                        file: null,
                        newChapter: null,
                      });
                    }}
                  >
                    送る
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => setConfirming(false)}
                  >
                    やめる
                  </button>
                </div>
              )}
            </div>
          )}

          {activeResult?.kind === "failed" && (
            <p className="notice notice-danger" role="alert">
              {activeResult.message}
            </p>
          )}
          {activeResult?.kind === "cancelled" && (
            <p className="notice">翻訳の実行を取り消しました。</p>
          )}
          {activeResult?.kind === "ok" && (
            <section className="ai-prod-results" aria-label="翻訳提案の結果">
              <div className="ai-prod-results-head">
                <span className="t-small t-2">{activeResult.tokens}</span>
                {activeResult.refined === true && (
                  <span className="tag tag-ai">リファイン</span>
                )}
              </div>

              {activeResult.nothingToDo === true && (
                <p className="notice">
                  {activeResult.nothingToDoReason ??
                    "翻訳が必要な対象行はありませんでした。"}
                </p>
              )}

              {activeResult.unread.length > 0 && (
                <div className="notice notice-warn">
                  {activeResult.unread.map((u) => (
                    <p key={u} className="t-caption">
                      {u}
                    </p>
                  ))}
                </div>
              )}

              {missingIds.length > 0 && (
                <div className="notice notice-warn ai-prod-missing-bar">
                  <span>
                    要求した行のうち {missingIds.length} 行（
                    {missingIds
                      .slice(0, 5)
                      .map((id) => `^${id}`)
                      .join("、")}
                    {missingIds.length > 5 ? " ほか" : ""}
                    ）の訳文が応答から欠落しました。
                  </span>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={!canSingleRun}
                    onClick={() => runSingle(missingIds)}
                  >
                    欠落行のみ再試行（{missingIds.length}行）
                  </button>
                </div>
              )}

              {resultMeta != null &&
                resultMeta.remaining_line_ids.length > 0 && (
                  <div className="notice ai-prod-chunk-bar">
                    <span>
                      このシーンにはさらに{" "}
                      {resultMeta.remaining_line_ids.length}{" "}
                      行の対象が残っています（1 回最大 40 行）。
                    </span>
                    <div className="ai-actions">
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={!canSingleRun}
                        onClick={() => {
                          const nextIds =
                            resultMeta.next_chunk_line_ids !== undefined &&
                            resultMeta.next_chunk_line_ids.length > 0
                              ? resultMeta.next_chunk_line_ids
                              : resultMeta.remaining_line_ids;
                          runSingle(nextIds);
                        }}
                      >
                        次のチャンクを翻訳
                      </button>
                      {supportsBatch && (
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => {
                            setBatchScopeKind("scene");
                            setSubMode("batch");
                          }}
                        >
                          このシーンを全チャンク一括翻訳
                        </button>
                      )}
                    </div>
                  </div>
                )}

              {resultItems.length > 0 && (
                <>
                  <RefineBar
                    runner={refineRunner}
                    scene={effectiveScene}
                    baseRequestKey={`${effectiveScene ?? ""}\0${refineRequestJson}`}
                    options={refineOptions}
                    disabledReason={
                      currentSceneDirty
                        ? "未保存の変更を保存してから作り直してください"
                        : null
                    }
                    placeholder="一言足して翻訳を作り直す（例：もう少し口語的に／一人称を I で統一）"
                    refineError={activeResult.refineError ?? null}
                  />
                  <TranslationProposalReview
                    lang={lang}
                    items={resultItems}
                    resetKey={`single-${activeResult.run}-${lang}`}
                    taskId={info.task.id}
                    model={activeResult.model}
                    sessionId={sessionId}
                    hasYamlComments={
                      resultMeta?.has_yaml_comments === true || yamlHasComments
                    }
                    disabled={currentSceneDirty}
                    onNotice={setLocalNotice}
                    onAdopted={(report, appliedIds) => {
                      onProductionMutated?.({ file: report.file, lang });
                      if (report.undo_token != null) {
                        setUndo({
                          label: `${report.file} へ ${appliedIds.length} 行の翻訳を採用しました`,
                          undoToken: report.undo_token,
                          file: report.file,
                          lang,
                          adoptedLineIds: appliedIds,
                          fromBatch: false,
                        });
                      }
                    }}
                  />
                </>
              )}
            </section>
          )}
        </div>
      ) : batch === null ? (
        <p className="notice">
          一括翻訳バッチはこの画面では利用できません。AI
          ワークスペースから開いてください。
        </p>
      ) : (
        <div className="ai-prod-batch">
          {batch.gitignoreWarning !== null && (
            <p className="notice notice-warn">{batch.gitignoreWarning}</p>
          )}
          {batch.activeElsewhere !== null && !batch.running && (
            <p className="notice notice-warn">
              {formatBatchKindRunningMessage(batch.activeElsewhere)}
            </p>
          )}
          {batch.problem !== null && (
            <div className="notice notice-warn ai-history-corrupt">
              <span>{batch.problem}</span>
              <button
                type="button"
                className="btn btn-sm"
                disabled={batch.running || batch.activeElsewhere !== null}
                onClick={() =>
                  void batch.clear({
                    overrideLang: lang,
                    allowDiscardPending: true,
                  })
                }
              >
                チェックポイントを消去して修復
              </button>
            </div>
          )}

          {batch.batchLanguages.length > 0 && (
            <div className="ai-prod-batch-langs">
              <span className="t-caption t-2">保存済み翻訳バッチ：</span>
              {batch.batchLanguages.map((code) => (
                <button
                  key={code}
                  type="button"
                  className={
                    code === lang ? "btn btn-primary btn-sm" : "btn btn-sm"
                  }
                  disabled={batch.running || batch.planning}
                  onClick={() => {
                    setLang(code);
                    setLangLabel(defaultLangLabel(code) ?? "");
                  }}
                >
                  {code}
                </button>
              ))}
            </div>
          )}

          <section className="ai-batch-setup" aria-label="一括翻訳バッチの設定">
            <div className="ai-batch-scope-row">
              <div
                className="ai-batch-scope-tabs"
                role="radiogroup"
                aria-label="一括翻訳の範囲"
              >
                {(
                  [
                    ["scene", "1 シーン全チャンク"],
                    ["chapter", "章単位"],
                    ["route", "ルート単位"],
                    ["project", "作品全体"],
                  ] as const
                ).map(([k, label]) => (
                  <label key={k} className="ai-batch-radio">
                    <input
                      type="radio"
                      name="tr-batch-scope"
                      checked={batchScopeKind === k}
                      disabled={batch.running || batch.planning}
                      onChange={() => setBatchScopeKind(k)}
                    />
                    <span>{label}</span>
                  </label>
                ))}
              </div>

              {batchScopeKind === "scene" && (
                <select
                  className="select"
                  aria-label="対象のシーン"
                  value={effectiveScene ?? ""}
                  disabled={batch.running || batch.planning}
                  onChange={(e) =>
                    onSelectScene(e.target.value === "" ? null : e.target.value)
                  }
                >
                  {scenes.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.id} {s.title}
                    </option>
                  ))}
                </select>
              )}

              {batchScopeKind === "chapter" && (
                <select
                  className="select"
                  aria-label="対象の章"
                  value={batchChapter}
                  disabled={batch.running || batch.planning}
                  onChange={(e) => setBatchChapter(e.target.value)}
                >
                  {chapters.map((ch) => (
                    <option key={ch} value={ch}>
                      {ch}
                    </option>
                  ))}
                </select>
              )}

              {batchScopeKind === "route" && (
                <div className="ai-batch-route-opts">
                  <select
                    className="select"
                    aria-label="対象のルート"
                    value={batchRoute}
                    disabled={batch.running || batch.planning}
                    onChange={(e) => setBatchRoute(e.target.value)}
                  >
                    <option value="">共通ルート（route 未指定）</option>
                    {routes.map((r) => (
                      <option key={r} value={r}>
                        {r}
                      </option>
                    ))}
                  </select>
                  {batchRoute !== "" && (
                    <label className="ai-allow">
                      <input
                        type="checkbox"
                        checked={batchIncludeCommon}
                        disabled={batch.running || batch.planning}
                        onChange={(e) =>
                          setBatchIncludeCommon(e.target.checked)
                        }
                      />
                      <span>共通シーンも含める</span>
                    </label>
                  )}
                </div>
              )}
            </div>

            {batchScopeKind !== "scene" && (
              <label className="ai-allow">
                <input
                  type="checkbox"
                  checked={batchSkipStubs}
                  disabled={batch.running || batch.planning}
                  onChange={(e) => setBatchSkipStubs(e.target.checked)}
                />
                <span>未執筆スタブシーンを除外する</span>
              </label>
            )}

            <p className="t-caption t-3">
              実行中は i18n/{lang}.yaml
              へ自動書き込みせず、固定プレフィックス＋キャッシュ活用で提案を蓄積します。完了後に差分確認して採用します。
            </p>

            <div className="ai-actions">
              {batch.running ? (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={batch.cancel}
                >
                  一括翻訳をキャンセル
                </button>
              ) : (
                <>
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    disabled={
                      !langValid ||
                      batch.planning ||
                      batch.activeElsewhere !== null ||
                      !batchScopeReady
                    }
                    onClick={() =>
                      void batch.planAndMaybeRun({
                        lang,
                        langLabel,
                        scope: currentBatchScope,
                        mode: translateMode,
                        skipStubs: batchSkipStubs,
                        instructions,
                        resume: false,
                      })
                    }
                  >
                    {batch.planning ? "計画を作成中…" : "一括翻訳を実行"}
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={
                      !langValid ||
                      batch.planning ||
                      batch.activeElsewhere !== null ||
                      !batchScopeReady
                    }
                    onClick={() =>
                      void batch.planAndMaybeRun({
                        lang,
                        langLabel,
                        scope: currentBatchScope,
                        mode: translateMode,
                        skipStubs: batchSkipStubs,
                        instructions,
                        resume: false,
                        previewOnly: true,
                      })
                    }
                  >
                    計画を確認
                  </button>
                  {batchCheckpoint !== null &&
                    batchCheckpoint.scope !== null &&
                    (() => {
                      const cp = batchCheckpoint;
                      const cpScope = cp.scope;
                      if (cpScope === null) return null;
                      return (
                        <button
                          type="button"
                          className="btn btn-sm"
                          disabled={
                            batch.planning || batch.activeElsewhere !== null
                          }
                          onClick={() =>
                            void batch.planAndMaybeRun({
                              lang: cp.lang,
                              langLabel: cp.lang_label ?? langLabel,
                              scope: cpScope,
                              mode: cp.mode,
                              skipStubs: cp.skip_stubs,
                              instructions:
                                instructions.trim() === ""
                                  ? (cp.instructions ?? "")
                                  : instructions,
                              resume: true,
                            })
                          }
                        >
                          前回の続きから再開（未完了・欠落行のみ）
                        </button>
                      );
                    })()}
                  {batchCheckpoint !== null &&
                    (confirmClearBatch ? (
                      <>
                        <button
                          type="button"
                          className="btn btn-primary btn-sm"
                          disabled={
                            batch.planning || batch.activeElsewhere !== null
                          }
                          onClick={() => {
                            setConfirmClearBatch(false);
                            void batch.clear({
                              overrideLang: batchCheckpoint.lang,
                              allowDiscardPending: true,
                              expectedBatchId: batchCheckpoint.batch_id,
                              expectedRevision: batchCheckpoint.revision,
                            });
                          }}
                        >
                          未採用案を破棄してクリア
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => setConfirmClearBatch(false)}
                        >
                          やめる
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        className="btn btn-sm"
                        disabled={
                          batch.planning || batch.activeElsewhere !== null
                        }
                        onClick={() => {
                          if (batch.hasUnadopted) {
                            setConfirmClearBatch(true);
                          } else {
                            void batch.clear({
                              overrideLang: batchCheckpoint.lang,
                              allowDiscardPending: false,
                              expectedBatchId: batchCheckpoint.batch_id,
                              expectedRevision: batchCheckpoint.revision,
                            });
                          }
                        }}
                      >
                        チェックポイントをクリア
                      </button>
                    ))}
                </>
              )}
            </div>
          </section>

          {batch.error !== null && (
            <p className="notice notice-warn">{batch.error}</p>
          )}
          {batch.notice !== null && <p className="notice">{batch.notice}</p>}

          {batch.pendingPlan !== null && (
            <div className="ai-confirm">
              <p>
                <strong>
                  一括翻訳の実行計画（{batch.pendingPlan.plan.lang} ·{" "}
                  {translateBatchScopeLabel(batch.pendingPlan.plan.scope)}）
                </strong>
              </p>
              <p className="t-small t-2">
                対象シーン {batch.pendingPlan.plan.target_scenes} 件 · 対象行{" "}
                {batch.pendingPlan.plan.total_target_lines} 行 · 全{" "}
                {batch.pendingPlan.plan.total_chunks} チャンク（新規実行{" "}
                {batch.pendingPlan.plan.pending_chunks} · スキップ{" "}
                {batch.pendingPlan.plan.skipped_chunks}
                {batch.pendingPlan.plan.partial_retry_chunks > 0
                  ? ` · 欠落再試行 ${batch.pendingPlan.plan.partial_retry_chunks}`
                  : ""}
                ）
              </p>
              <p className="t-caption t-2">
                送信先：{batch.pendingPlan.plan.model_label}
                {sanitizeDestinationLabel(
                  batch.pendingPlan.plan.destination,
                ) !== ""
                  ? ` · ${sanitizeDestinationLabel(batch.pendingPlan.plan.destination)}`
                  : ""}
                （{batch.pendingPlan.plan.cloud ? "クラウド" : "ローカル"}）
                {batch.pendingPlan.plan.disclosure_categories.length > 0 &&
                  ` · 送信カテゴリ：${batch.pendingPlan.plan.disclosure_categories.join("・")}`}
              </p>
              {batch.pendingPlan.plan.has_yaml_comments && (
                <p className="notice notice-warn">
                  i18n/{batch.pendingPlan.plan.lang}.yaml に手書きの #
                  コメントがあります。採用時に再整形されます。
                </p>
              )}
              {batch.pendingPlan.plan.confirm_before_send && (
                <p className="notice notice-warn">
                  クラウド送信前確認が有効です。送信先と対象件数を確認してから実行してください。
                </p>
              )}
              {(batch.pendingPlan.plan.instructions_changed === true ||
                (batch.pendingPlan.plan.regenerating_done_chunks ?? 0) > 0) && (
                <label className="notice notice-warn ai-allow">
                  <input
                    type="checkbox"
                    checked={regenChecked}
                    onChange={(e) => setRegenChecked(e.target.checked)}
                  />
                  <span>
                    翻訳方針が前回から変更されたため、完了済み{" "}
                    {batch.pendingPlan.plan.regenerating_done_chunks ?? 0}{" "}
                    チャンクを含めて再生成します（確認して続行する）
                  </span>
                </label>
              )}
              {!batch.pendingPlan.plan.resume &&
                batch.pendingPlan.plan.has_existing_pending_proposals && (
                  <label className="notice notice-warn ai-allow">
                    <input
                      type="checkbox"
                      checked={discardChecked}
                      onChange={(e) => setDiscardChecked(e.target.checked)}
                    />
                    <span>
                      未採用の翻訳提案が残っています。未採用案を破棄して新しい一括翻訳を開始する
                    </span>
                  </label>
                )}
              <div className="ai-actions">
                {batch.pendingPlan.plan.pending_chunks > 0 && (
                  <button
                    type="button"
                    className="btn btn-primary btn-sm"
                    disabled={
                      (!batch.pendingPlan.plan.resume &&
                        batch.pendingPlan.plan.has_existing_pending_proposals &&
                        !discardChecked) ||
                      ((batch.pendingPlan.plan.instructions_changed === true ||
                        (batch.pendingPlan.plan.regenerating_done_chunks ?? 0) >
                          0) &&
                        !regenChecked)
                    }
                    onClick={() => batch.confirmPendingPlan(discardChecked)}
                  >
                    確認して実行（{batch.pendingPlan.plan.pending_chunks}
                    チャンク）
                  </button>
                )}
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={batch.dismissPendingPlan}
                >
                  閉じる
                </button>
              </div>
            </div>
          )}

          {batch.running && batch.progress !== null && (
            <section className="ai-batch-progress" aria-label="一括翻訳の進捗">
              <div className="ai-batch-progress-head">
                <strong>
                  翻訳中：{batch.progress.completed} / {batch.progress.total}{" "}
                  チャンク
                </strong>
                {batch.progress.current_scene && (
                  <span className="t-small t-2">
                    {batch.progress.current_scene}
                    {batch.progress.current_scene_title
                      ? ` ${batch.progress.current_scene_title}`
                      : ""}
                    {batch.progress.current_chunk !== null &&
                    batch.progress.current_chunk_total !== null
                      ? `（${batch.progress.current_chunk}/${batch.progress.current_chunk_total}）`
                      : ""}
                  </span>
                )}
                <span className="grow" />
                {batchCacheHitPercent(batch.progress.usage_total) !== null && (
                  <span className="tag tag-ai">
                    キャッシュ効率{" "}
                    {batchCacheHitPercent(batch.progress.usage_total)}%
                  </span>
                )}
              </div>
              <progress
                className="ai-batch-bar"
                aria-label="一括翻訳の進捗"
                value={batch.progress.completed}
                max={Math.max(1, batch.progress.total)}
              />
              <p className="t-caption t-2">
                {tokensText(batch.progress.usage_total)}
              </p>
            </section>
          )}

          {batchCheckpoint !== null &&
            batchStats !== null &&
            (() => {
              const cp = batchCheckpoint;
              return (
                <section
                  className="ai-batch-summary"
                  aria-label="一括翻訳チェックポイント"
                >
                  <div className="ai-batch-summary-head">
                    <strong>
                      {cp.lang} ·{" "}
                      {cp.scope !== null
                        ? translateBatchScopeLabel(cp.scope)
                        : "一括翻訳"}
                    </strong>
                    <span className="tag">完了 {batchStats.doneChunks}</span>
                    {batchStats.partialChunks > 0 && (
                      <span className="tag tag-warn">
                        一部欠落 {batchStats.partialChunks}
                      </span>
                    )}
                    {batchStats.failedChunks > 0 && (
                      <span className="tag tag-warn">
                        失敗 {batchStats.failedChunks}
                      </span>
                    )}
                    <span className="tag tag-ai">
                      未採用 {batchStats.pendingProposals}行
                    </span>
                    <span className="tag">
                      採用済み {batchStats.adoptedProposals}行
                    </span>
                    {batchCacheHitPercent(cp.usage_total) !== null && (
                      <span className="tag tag-ai">
                        キャッシュ {batchCacheHitPercent(cp.usage_total)}%
                      </span>
                    )}
                  </div>
                  <p className="t-caption t-2">{tokensText(cp.usage_total)}</p>
                  {cp.stopped_reason && (
                    <p className="notice notice-warn">
                      停止理由：{cp.stopped_reason}
                    </p>
                  )}

                  <div className="ai-history-filters">
                    <select
                      className="select"
                      aria-label="提案状態で絞り込み"
                      value={batchFilter}
                      onChange={(e) =>
                        setBatchFilter(
                          e.target.value as TranslateProposalResolution | "all",
                        )
                      }
                    >
                      <option value="pending">未採用のみ</option>
                      <option value="all">すべて表示</option>
                      <option value="adopted">採用済みのみ</option>
                      <option value="rejected">却下済みのみ</option>
                    </select>
                  </div>

                  {batchGroupViews.length === 0 ? (
                    <p className="context-empty">
                      表示できる翻訳提案がありません。
                    </p>
                  ) : (
                    batchGroupViews.map(({ group, items, resMap }) => {
                      const sceneObj =
                        scenes.find((s) => s.id === group.sceneId) ?? null;
                      const sceneDirty = dirtyChapters.has(group.file);
                      return (
                        <details
                          key={group.sceneId}
                          className="ai-prod-scene-group"
                          open
                        >
                          <summary className="ai-prod-scene-summary">
                            <strong>
                              {group.sceneId} {group.sceneTitle}
                            </strong>
                            <span className="t-caption t-3">
                              （{items.length}行 · {group.file}）
                            </span>
                            {sceneObj !== null && (
                              <button
                                type="button"
                                className="btn btn-link btn-sm"
                                onClick={(e) => {
                                  e.preventDefault();
                                  onOpenScene(sceneObj);
                                }}
                              >
                                本文で開く
                              </button>
                            )}
                          </summary>
                          {sceneDirty && (
                            <p className="notice notice-warn">
                              {group.file}{" "}
                              に未保存の変更があります。保存してから採用してください。
                            </p>
                          )}
                          <TranslationProposalReview
                            lang={cp.lang}
                            items={items}
                            resetKey={`batch-${cp.batch_id}-${group.sceneId}-${batchFilter}`}
                            taskId={info.task.id}
                            model={
                              cp.jobs.find(
                                (j) => j.scene_id === group.sceneId && j.model,
                              )?.model ??
                              info.connection?.model ??
                              "ai"
                            }
                            sessionId={sessionId}
                            liveChecks={batch.liveChecks}
                            resolutions={resMap}
                            hasYamlComments={yamlHasComments}
                            disabled={
                              sceneDirty ||
                              batch.running ||
                              batch.activeElsewhere !== null
                            }
                            onNotice={setLocalNotice}
                            onRejectLines={(ids) =>
                              batch.markLines(ids, "rejected", {
                                overrideLang: cp.lang,
                                expectedBatchId: cp.batch_id,
                                expectedRevision: cp.revision,
                              })
                            }
                            onRestoreLines={(ids) =>
                              batch.markLines(ids, "pending", {
                                overrideLang: cp.lang,
                                expectedBatchId: cp.batch_id,
                                expectedRevision: cp.revision,
                              })
                            }
                            onAdopted={async (report, appliedIds) => {
                              await batch.markLines(appliedIds, "adopted", {
                                overrideLang: cp.lang,
                                expectedBatchId: cp.batch_id,
                                expectedRevision: cp.revision,
                              });
                              onProductionMutated?.({
                                file: report.file,
                                lang: cp.lang,
                              });
                              if (report.undo_token != null) {
                                setUndo({
                                  label: `${group.sceneId} の翻訳 ${appliedIds.length} 行を採用しました`,
                                  undoToken: report.undo_token,
                                  file: report.file,
                                  lang: cp.lang,
                                  adoptedLineIds: appliedIds,
                                  fromBatch: true,
                                  batchId: cp.batch_id,
                                  batchRevision: cp.revision,
                                });
                              }
                            }}
                          />
                        </details>
                      );
                    })
                  )}
                </section>
              );
            })()}
        </div>
      )}
    </div>
  );
}
