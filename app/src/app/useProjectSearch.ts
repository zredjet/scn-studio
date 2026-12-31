import {
  type Dispatch,
  type RefObject,
  type SetStateAction,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { storySearchRanges } from "../core/api.ts";
import type { SearchRanges, ViewMode } from "../core/types.ts";
import type { Analysis } from "../editor/Editor.tsx";
import { type FindSpec, findAll } from "../editor/projectSearch.ts";
import { sceneRange } from "../scenes/list.ts";
import { type PanelState, showPanel } from "../shell/layout.ts";
import type { ProjectView } from "./helpers.ts";

export interface UseProjectSearchOptions {
  readonly project: ProjectView | null;
  readonly currentFile: string | null;
  readonly currentScene: string | null;
  readonly analysis: Analysis | null;
  readonly modes: ReadonlyMap<string, ViewMode>;
  readonly narrow: boolean;
  readonly buffers: RefObject<Map<string, string>>;
  readonly setPanels: Dispatch<SetStateAction<PanelState>>;
}

/** すべての章の検索・本文範囲・シーン内検索（T4-22）の状態と計算。 */
export function useProjectSearch(opts: UseProjectSearchOptions) {
  const {
    project,
    currentFile,
    currentScene,
    analysis,
    modes,
    narrow,
    buffers,
    setPanels,
  } = opts;
  /** 検索の「本文だけ」のバイト範囲と、そのときの本文（T4-22）。 */
  const [searchRanges, setSearchRanges] = useState<{
    readonly ranges: Readonly<Record<string, SearchRanges>>;
    readonly sources: ReadonlyMap<string, string>;
  } | null>(null);
  /** 検索の範囲を使っているか（「本文だけ」か「すべての章」を開いている間だけ取り直す）。 */
  const rangesWanted = useRef(false);
  /** 範囲の読み込みの世代番号（プロジェクト切替や検索終了後に届いた古い応答を捨てる）。 */
  const rangesSeq = useRef(0);
  /** すべての章の検索の条件（右パネルに結果を出す。null なら出さない）。 */
  const [findAllSpec, setFindAllSpec] = useState<FindSpec | null>(null);

  const resetSearch = useCallback(() => {
    rangesSeq.current += 1;
    setSearchRanges(null);
    rangesWanted.current = false;
    setFindAllSpec(null);
  }, []);

  /** 本文の範囲と、そのときの本文を読む（バイト位置を同じ本文で UTF-16 に直すため）。 */
  const loadRanges = useCallback(() => {
    const seq = ++rangesSeq.current;
    const sources = new Map(buffers.current);
    return storySearchRanges().then((ranges) => ({ seq, ranges, sources }));
  }, [buffers]);

  /** 検索の範囲が要る（検索の欄で「本文だけ」か「すべての章」を選んだ。T4-22）。 */
  const needRanges = useCallback(() => {
    if (rangesWanted.current) return;
    rangesWanted.current = true;
    void loadRanges()
      .then((r) => {
        if (r.seq === rangesSeq.current && rangesWanted.current) {
          setSearchRanges({ ranges: r.ranges, sources: r.sources });
        }
      })
      .catch(() => {});
  }, [loadRanges]);

  /** 検索の欄を閉じた：すべての章の結果を消し、範囲を読むのをやめる。 */
  const onFindClosed = useCallback(() => {
    rangesSeq.current += 1;
    setFindAllSpec(null);
    rangesWanted.current = false;
  }, []);

  const onFindAll = useCallback((spec: FindSpec | null) => {
    setFindAllSpec((now) =>
      JSON.stringify(now) === JSON.stringify(spec) ? now : spec,
    );
  }, []);

  // すべての章を探し始めたら、結果を見せる右パネルを出す（閉じていても、狭いウィンドウでも）。
  const findingAll = findAllSpec !== null;
  useEffect(() => {
    if (findingAll) setPanels((p) => showPanel(p, "text", narrow));
  }, [findingAll, narrow, setPanels]);

  // 本文が変わって解析し直したら、本文の範囲を読み直す（使っているときだけ）。
  const analyzedSummary = project?.summary;
  useEffect(() => {
    if (analyzedSummary === undefined || !rangesWanted.current) return;
    let live = true;
    void loadRanges()
      .then((r) => {
        if (live && r.seq === rangesSeq.current && rangesWanted.current) {
          setSearchRanges({ ranges: r.ranges, sources: r.sources });
        }
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [analyzedSummary, loadRanges]);

  /**
   * すべての章の一致（右パネルの「検索の結果」）。保存していない本文も探す。執筆表示では、隠れた行IDの中の一致を
   * 除く（この章の検索の欄の件数とそろえる。表示は今の章のもの）。
   */
  const projectFiles = project?.files;
  const writingView =
    currentFile !== null && (modes.get(currentFile) ?? "writing") === "writing";
  const found = useMemo(() => {
    void analyzedSummary; // 本文が変わったら探し直す。
    if (findAllSpec === null || projectFiles === undefined) return null;
    return findAll(
      projectFiles.map((file) => ({
        file,
        text: buffers.current.get(file) ?? "",
      })),
      findAllSpec,
      new Map(Object.entries(searchRanges?.ranges ?? {})),
      writingView,
    );
  }, [
    findAllSpec,
    projectFiles,
    searchRanges,
    analyzedSummary,
    writingView,
    buffers,
  ]);

  // 検索の欄に渡す、この章の本文の範囲と今のシーン（T4-22）。
  const findScene =
    currentScene === null || project === null
      ? null
      : sceneRange(project.summary.scenes, currentScene);
  const findSceneStart =
    findScene !== null && findScene.file === currentFile
      ? findScene.start
      : null;
  const findSceneEnd =
    findScene !== null && findScene.file === currentFile ? findScene.end : null;
  const findBodyRanges =
    currentFile === null ? undefined : searchRanges?.ranges[currentFile]?.text;
  const findBodySource =
    currentFile === null ? undefined : searchRanges?.sources.get(currentFile);
  // シーンの範囲は、要約を作った本文（要約と一緒に見せた診断の本文。送った後、結果が届くまでの buffers ではない）で
  // 求めたもの。
  const findSceneSource =
    analysis !== null && analysis.file === currentFile
      ? analysis.text
      : undefined;
  const editorFind = useMemo(
    () => ({
      body:
        findBodyRanges === undefined || findBodySource === undefined
          ? null
          : { ranges: findBodyRanges, source: findBodySource },
      scene:
        findSceneStart === null ||
        findSceneEnd === null ||
        findSceneSource === undefined
          ? null
          : {
              start: findSceneStart,
              end: findSceneEnd,
              source: findSceneSource,
            },
      onFindAll,
      onNeedRanges: needRanges,
      onClosed: onFindClosed,
    }),
    [
      findBodyRanges,
      findBodySource,
      findSceneStart,
      findSceneEnd,
      findSceneSource,
      onFindAll,
      needRanges,
      onFindClosed,
    ],
  );

  return {
    found,
    editorFind,
    setFindAllSpec,
    resetSearch,
  };
}
