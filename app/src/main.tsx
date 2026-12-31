import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@xyflow/react/dist/style.css";
import "./styles/tokens.css";
import "./styles/components.css";
import "./styles/app.css";
import "./styles/preview.css";
import { App } from "./App.tsx";
import { AiWindow } from "./ai/AiWindow.tsx";
import { isAiWindow, isPreviewWindow, setUiZoom } from "./core/api.ts";
import { PreviewWindow } from "./preview/PreviewWindow.tsx";
import { applyTheme, loadViewPrefs } from "./shell/viewPrefs.ts";

// テーマ（T5-08）と画面の倍率（T4-30）は、描き始める前に保存した値に合わせる。
const initialView = loadViewPrefs();
applyTheme(initialView.theme);
void setUiZoom(initialView.zoom).catch(() => {
  // 合わせられなくても、100% で使える（メインウィンドウは App が誤りを出す）。
});

const root = document.getElementById("root");
if (root !== null) {
  createRoot(root).render(
    <StrictMode>
      {/* プレビュー（T2-4）と AI ワークスペース（T5-17）の別ウィンドウは専用画面だけを出す。 */}
      {isPreviewWindow() ? (
        <PreviewWindow />
      ) : isAiWindow() ? (
        <AiWindow />
      ) : (
        <App />
      )}
    </StrictMode>,
  );
}
