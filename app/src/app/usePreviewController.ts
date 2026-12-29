import {
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import {
  focusThisWindow,
  onPreviewLine as listenPreviewLine,
  onShowInEditor as listenShowInEditor,
  onPreviewWindowClosed,
  openPreviewWindow,
  previewData,
  sendTextChanged,
} from "../core/api.ts";
import type { PreviewData } from "../core/ir.ts";
import { PositionMap } from "../core/position.ts";
import type { PreviewRequest } from "../core/types.ts";
import type { Analysis, Focus } from "../editor/Editor.tsx";
import { locateLine } from "../preview/locate.ts";
import type { PreviewLine } from "../preview/PreviewScreen.tsx";
import type { Screen } from "../shell/LeftBar.tsx";
import {
  analysisFor,
  blurActive,
  type LatestRef,
  type ProjectView,
} from "./helpers.ts";

export interface UsePreviewControllerOptions {
  readonly project: ProjectView | null;
  readonly screen: Screen;
  readonly currentFile: string | null;
  readonly currentScene: string | null;
  readonly flowScene: string | null;
  readonly buffers: MutableRefObject<Map<string, string>>;
  readonly lastCursor: MutableRefObject<{
    file: string;
    offset: number;
  } | null>;
  readonly latest: LatestRef;
  readonly leaveSettings: (go: () => void) => void;
  readonly setScreen: Dispatch<SetStateAction<Screen>>;
  readonly setCurrentFile: Dispatch<SetStateAction<string | null>>;
  readonly setAnalysis: Dispatch<SetStateAction<Analysis | null>>;
  readonly setFocus: Dispatch<SetStateAction<Focus | null>>;
  readonly setError: Dispatch<SetStateAction<string | null>>;
}

/** 簡易ADVプレビューと別ウィンドウ同期・F5 再生（T1-11・T2-4）。 */
export function usePreviewController(opts: UsePreviewControllerOptions) {
  const {
    project,
    screen,
    currentFile,
    currentScene,
    flowScene,
    buffers,
    lastCursor,
    latest,
    leaveSettings,
    setScreen,
    setCurrentFile,
    setAnalysis,
    setFocus,
    setError,
  } = opts;
  /** 簡易ADVプレビューのデータ（プレビューの画面を開いている間だけ持つ）。 */
  const [preview, setPreview] = useState<PreviewData | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  /** プレビューの画面へ渡す再生の頼み（T2-4：「ここから再生」、フローの「このシーンから」）。 */
  const [previewRequest, setPreviewRequest] = useState<PreviewRequest | null>(
    null,
  );
  /** プレビューを別ウィンドウで開いているか。 */
  const [previewWindow, setPreviewWindow] = useState(false);
  const requestSeq = useRef(0);
  /** プレビュー中の行（エディタに印を付ける位置）。 */
  const [previewMarker, setPreviewMarker] = useState<{
    readonly file: string;
    readonly offset: number;
  } | null>(null);

  const previewMarkerRef = useRef(previewMarker);
  previewMarkerRef.current = previewMarker;
  const previewWindowRef = useRef(previewWindow);
  previewWindowRef.current = previewWindow;

  const resetPreview = useCallback(() => {
    setPreview(null);
    setPreviewError(null);
    setPreviewMarker(null);
  }, []);

  /** 本文の画面で、あるファイルの、プレビュー中の行（行IDで探し、無ければバイト位置）へ移る。 */
  const showPreviewLine = useCallback(
    (line: PreviewLine) => {
      const text = buffers.current.get(line.file);
      if (text === undefined) return;
      const offset = locateLine(text, line.lineId, line.span[0]);
      setScreen("text");
      setCurrentFile(line.file);
      const p = latest.current.project;
      if (p !== null && line.file !== latest.current.currentFile)
        setAnalysis(analysisFor(p.summary, line.file, text));
      if (offset !== null)
        setFocus((f) => ({ offset, seq: (f?.seq ?? 0) + 1 }));
    },
    [buffers, latest, setAnalysis, setCurrentFile, setFocus, setScreen],
  );

  /**
   * 「エディタへ戻る」：本文の画面へ戻る。プレビュー中の行の印があれば、その行のファイルを開く（カーソルは
   * 動かさない。印の行へはエディタがスクロールする）。
   */
  const closePreview = useCallback(() => {
    const marker = previewMarkerRef.current;
    if (marker !== null && marker.file !== latest.current.currentFile) {
      const text = buffers.current.get(marker.file);
      const p = latest.current.project;
      if (text !== undefined && p !== null) {
        setCurrentFile(marker.file);
        setAnalysis(analysisFor(p.summary, marker.file, text));
      }
    }
    setScreen("text");
  }, [buffers, latest, setAnalysis, setCurrentFile, setScreen]);

  /** エディタに、プレビュー中の行の印を付ける（null で消す）。 */
  const onPreviewLine = useCallback(
    (line: PreviewLine | null) => {
      if (line === null) {
        setPreviewMarker(null);
        return;
      }
      const text = buffers.current.get(line.file);
      const offset =
        text === undefined ? null : locateLine(text, line.lineId, line.span[0]);
      setPreviewMarker(offset === null ? null : { file: line.file, offset });
    },
    [buffers],
  );

  /** 再生の頼みを、別ウィンドウ（開いていれば）か、メインウィンドウのプレビューの画面に渡す（T2-4）。 */
  const sendPreview = useCallback(
    (make: (seq: number) => PreviewRequest) => {
      requestSeq.current += 1;
      const request = make(requestSeq.current);
      if (previewWindowRef.current) {
        openPreviewWindow(request).catch((e: unknown) => setError(String(e)));
        return;
      }
      setPreviewRequest(request);
      leaveSettings(() => {
        blurActive();
        setScreen("preview");
      });
    },
    [leaveSettings, setError, setScreen],
  );

  /** ある行（エディタの位置）から再生するための頼み（バイト位置にする。最短経路はプレビューが求める）。 */
  const atRequest = useCallback(
    (file: string, offset: number) =>
      (seq: number): PreviewRequest => {
        const text = buffers.current.get(file) ?? "";
        return {
          seq,
          kind: "at",
          file,
          offset: new PositionMap(text).utf16ToByte(offset),
        };
      },
    [buffers],
  );

  /** ここから再生（F5、タイトルバー）：カーソルの行から、開始シーンからの最短経路で。 */
  const playHere = useCallback(
    (file: string, offset: number) => sendPreview(atRequest(file, offset)),
    [atRequest, sendPreview],
  );

  /** 「▶ ここから」：最後のカーソルの行から。カーソルが無ければ、そのファイルの最初のシーンの頭から。 */
  const playAtCursor = useCallback(() => {
    const file = latest.current.currentFile;
    if (file === null) return;
    const cursor = lastCursor.current;
    if (cursor !== null && cursor.file === file) {
      playHere(cursor.file, cursor.offset);
      return;
    }
    const first = latest.current.project?.summary.scenes.find(
      (scene) => scene.file === file,
    );
    if (first === undefined) {
      playHere(file, 0);
      return;
    }
    sendPreview((seq) => ({ seq, kind: "scene", scene: first.id }));
  }, [lastCursor, latest, playHere, sendPreview]);

  /** プレビューを別ウィンドウで開く。プレビュー中の行（「エディタと同期」の印）があれば、その行から。 */
  const openWindow = useCallback(() => {
    const marker = previewMarkerRef.current;
    requestSeq.current += 1;
    const seq = requestSeq.current;
    const request: PreviewRequest =
      marker === null
        ? { seq, kind: "start" }
        : atRequest(marker.file, marker.offset)(seq);
    openPreviewWindow(request)
      .then(() => {
        setPreviewWindow(true);
        setScreen("text");
      })
      .catch((e: unknown) => setError(String(e)));
  }, [atRequest, setError, setScreen]);

  // F5 は「ここから再生」（エディタの外でも。WebView がページを読み込み直さないよう、いつも止める）。
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "F5") return;
      // エディタの中で押されたら、エディタが受けている（変換中は再生しない）。
      const handled = event.defaultPrevented;
      event.preventDefault();
      if (handled || event.isComposing || event.keyCode === 229) return;
      // どの画面でも、エディタの今のカーソル（無ければ今の章の初め）から再生する（T4-14、U10）。
      if (latest.current.screen !== "preview") playAtCursor();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [latest, playAtCursor]);

  // 別ウィンドウから：プレビュー中の行の印、エディタで見せる、閉じた。
  useEffect(() => {
    const subs = [
      listenPreviewLine((line) => onPreviewLine(line)),
      listenShowInEditor((line) => {
        void focusThisWindow();
        // 本体の窓がソース表示に保存していない変更を持っていれば、捨ててよいかを聞いてから移る（T4-12、U2）。
        leaveSettings(() => showPreviewLine(line));
      }),
      onPreviewWindowClosed(() => {
        setPreviewWindow(false);
        setPreviewMarker(null);
      }),
    ];
    return () => {
      for (const sub of subs) void sub.then((f) => f());
    };
  }, [onPreviewLine, showPreviewLine, leaveSettings]);

  // 別ウィンドウへ：本文が変わった（プレビューのデータを取り直す）。
  const summaryForWindow = previewWindow ? project?.summary : undefined;
  useEffect(() => {
    if (summaryForWindow === undefined) return;
    sendTextChanged().catch(() => {});
  }, [summaryForWindow]);

  // プレビューの画面を離れたら、データを捨てる（次に開いたとき、古いデータで始めない）。
  useEffect(() => {
    if (screen === "preview") return;
    setPreview(null);
    setPreviewError(null);
  }, [screen]);

  // プレビューのデータを取る（プレビューの画面を開いたとき、本文が変わったとき。少し待ってから）。
  const previewSummary = screen === "preview" ? project?.summary : undefined;
  useEffect(() => {
    if (previewSummary === undefined) return;
    // 返事が来る前に画面を離れたり、取り直したりしたら、その返事は使わない。
    let cancelled = false;
    const timer = setTimeout(() => {
      previewData()
        .then((d) => {
          if (cancelled) return;
          setPreview(d);
          setPreviewError(null);
        })
        .catch((e: unknown) => {
          if (!cancelled) setPreviewError(String(e));
        });
    }, 300);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [previewSummary]);

  /** 「このシーンから」のシーン（フローは選んだシーン、ほかは本文のカーソルのシーン）。 */
  const playScene = screen === "flow" ? flowScene : currentScene;
  const sceneToPlay =
    playScene === null
      ? null
      : {
          scene: playScene,
          run: () =>
            sendPreview((seq) => ({ seq, kind: "scene", scene: playScene })),
        };
  /** 再生：本文ではカーソルの位置から、フローでは選んだシーンから、ほかの画面では最初から（U02）。 */
  const playStart = () => sendPreview((seq) => ({ seq, kind: "start" }));
  const play =
    project === null
      ? null
      : screen === "text" && currentFile !== null
        ? { title: "カーソルの位置から再生", run: playAtCursor }
        : screen === "flow" && flowScene !== null
          ? {
              title: `選んだシーン（${flowScene}）から再生`,
              run: () =>
                sendPreview((seq) => ({
                  seq,
                  kind: "scene",
                  scene: flowScene,
                })),
            }
          : { title: "最初から再生", run: playStart };

  return {
    preview,
    previewError,
    previewRequest,
    previewMarker,
    resetPreview,
    showPreviewLine,
    closePreview,
    onPreviewLine,
    sendPreview,
    playHere,
    playAtCursor,
    openWindow,
    sceneToPlay,
    playStart,
    play,
  };
}
