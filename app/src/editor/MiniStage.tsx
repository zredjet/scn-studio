// エディタ連動ミニライブステージ（T5-10、D099）：本文右パネル「このシーン」タブ上部に配置する
// 折りたたみ可能な 16:9 ライブプレビュー枠。現在シーンのライブ本文を即座に走査し、任意で前シーンからの
// 背景・立ち絵・BGM 引き継ぎを非同期補完する（IME 変換中は更新を保留する）。

import { useEffect, useMemo, useRef, useState } from "react";
import { assetUrl, miniStageAssets, sceneEntryStage } from "../core/api.ts";
import type { Bracket, EntryStage, MiniStageAssets } from "../core/types.ts";
import { assetState, placeholderColors } from "../preview/placeholder.ts";
import {
  computeMiniStage,
  type MiniPosition,
  type MiniStageCharacter,
  type MiniStageSnapshot,
} from "./miniStage.ts";

const OPEN_STORAGE_KEY = "scn-studio.mini-stage.open";
const INHERIT_STORAGE_KEY = "scn-studio.mini-stage.inherit";
const DEBOUNCE_MS = 120;
const POSITIONS: readonly MiniPosition[] = ["left", "center", "right"];

function readFlag(key: string, fallback: boolean): boolean {
  try {
    const raw = localStorage.getItem(key);
    if (raw === "true") return true;
    if (raw === "false") return false;
    return fallback;
  } catch {
    return fallback;
  }
}

function writeFlag(key: string, value: boolean): void {
  try {
    localStorage.setItem(key, value ? "true" : "false");
  } catch {
    // 保存できなくても表示は続ける。
  }
}

interface Props {
  readonly visible: boolean;
  readonly openSeq: number;
  readonly settingsVersion: number;
  readonly savedVersion?: number;
  readonly currentFile: string | null;
  readonly sceneId: string | null;
  readonly text: string;
  readonly cursorUtf16: number;
  readonly composing: boolean;
  readonly brackets: readonly Bracket[];
  readonly characters: readonly MiniStageCharacter[];
  readonly onPlayHere?: () => void;
}

export function MiniStage({
  visible,
  openSeq,
  settingsVersion,
  savedVersion = 0,
  currentFile,
  sceneId,
  text,
  cursorUtf16,
  composing,
  brackets,
  characters,
  onPlayHere,
}: Props) {
  const [open, setOpen] = useState<boolean>(() =>
    readFlag(OPEN_STORAGE_KEY, true),
  );
  const [inherit, setInherit] = useState<boolean>(() =>
    readFlag(INHERIT_STORAGE_KEY, true),
  );
  const [assetsData, setAssetsData] = useState<MiniStageAssets | null>(null);
  const [entryStage, setEntryStage] = useState<EntryStage | null>(null);
  const [snapshot, setSnapshot] = useState<MiniStageSnapshot>(() => ({
    background: null,
    sprites: {},
    bgm: null,
    fx: null,
    message: null,
    inherited: false,
  }));

  // 作品切替時は折りたたみ中でも前作品の素材・引き継ぎ舞台・スナップショットを必ず消去する。
  useEffect(() => {
    void openSeq;
    setAssetsData(null);
    setEntryStage(null);
    setSnapshot({
      background: null,
      sprites: {},
      bgm: null,
      fx: null,
      message: null,
      inherited: false,
    });
  }, [openSeq]);

  // プロジェクト切替・設定変更時に素材カタログだけ軽量取得する。
  useEffect(() => {
    void openSeq;
    void settingsVersion;
    if (!open) return;
    let live = true;
    miniStageAssets()
      .then((data) => {
        if (live) setAssetsData(data);
      })
      .catch(() => {
        if (live) setAssetsData(null);
      });
    return () => {
      live = false;
    };
  }, [open, openSeq, settingsVersion]);

  // 「前シーンから引き継ぐ」がオンのときだけ、現在シーンの入口舞台状態を非同期取得する。
  const entryReqRef = useRef(0);
  useEffect(() => {
    void openSeq;
    void settingsVersion;
    void savedVersion;
    entryReqRef.current += 1;
    const req = entryReqRef.current;
    if (!open || !visible || !inherit || sceneId === null) {
      setEntryStage(null);
      return () => {
        entryReqRef.current += 1;
      };
    }
    sceneEntryStage(sceneId)
      .then((stage) => {
        if (entryReqRef.current === req) setEntryStage(stage);
      })
      .catch(() => {
        if (entryReqRef.current === req) setEntryStage(null);
      });
    return () => {
      entryReqRef.current += 1;
    };
  }, [open, visible, inherit, sceneId, openSeq, settingsVersion, savedVersion]);

  // カーソル位置とライブ本文からミニステージ状態をデバウンス算出する（IME 変換中は更新停止）。
  useEffect(() => {
    if (!open || !visible || composing || currentFile === null) return;
    const timer = setTimeout(() => {
      setSnapshot(
        computeMiniStage({
          text,
          cursorUtf16,
          brackets: assetsData?.brackets ?? brackets,
          characters,
          entryStage: inherit ? entryStage : null,
        }),
      );
    }, DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [
    open,
    visible,
    composing,
    currentFile,
    text,
    cursorUtf16,
    assetsData,
    brackets,
    characters,
    inherit,
    entryStage,
  ]);

  const charNameOf = useMemo(() => {
    const map = new Map<string, string>();
    for (const c of characters) map.set(c.id, c.name);
    for (const c of assetsData?.characters ?? []) map.set(c.id, c.name);
    return (id: string) => map.get(id) ?? id;
  }, [characters, assetsData]);

  const bgState =
    snapshot.background === null
      ? null
      : assetState(assetsData?.assets.backgrounds, snapshot.background);
  const bgPlaceholder =
    snapshot.background !== null && bgState?.kind !== "file"
      ? placeholderColors(snapshot.background)
      : null;

  const ratio =
    assetsData !== null && assetsData.screen.height > 0
      ? `${assetsData.screen.width} / ${assetsData.screen.height}`
      : "16 / 9";

  return (
    <section
      className="section mini-stage-section"
      aria-label="ミニライブステージ"
    >
      <div className="mini-stage-head">
        <button
          type="button"
          className="mini-stage-toggle"
          aria-expanded={open}
          onClick={() => {
            setOpen((prev) => {
              const next = !prev;
              writeFlag(OPEN_STORAGE_KEY, next);
              return next;
            });
          }}
        >
          <span aria-hidden="true">{open ? "▾" : "▸"}</span>
          <span className="h-label">ミニステージ</span>
        </button>
        <div className="mini-stage-tools">
          {open && (
            <label
              className="mini-stage-inherit"
              title="開始シーンからの最短経路で前シーンの背景・立ち絵・BGM を引き継ぐ"
            >
              <input
                type="checkbox"
                checked={inherit}
                onChange={(e) => {
                  const next = e.target.checked;
                  setInherit(next);
                  writeFlag(INHERIT_STORAGE_KEY, next);
                }}
              />
              引き継ぐ
            </label>
          )}
          {onPlayHere !== undefined && currentFile !== null && (
            <button
              type="button"
              className="btn btn-link btn-sm"
              disabled={composing}
              title="カーソル位置からフルプレビューで再生（F5）"
              onClick={onPlayHere}
            >
              再生 (F5)
            </button>
          )}
        </div>
      </div>

      {open && (
        <div className="mini-stage-frame" style={{ aspectRatio: ratio }}>
          {snapshot.background !== null && bgState?.kind === "file" ? (
            <img
              className="mini-stage-bg"
              src={assetUrl(bgState.path)}
              alt={`背景：${snapshot.background}`}
            />
          ) : bgPlaceholder !== null ? (
            <div
              className="mini-stage-bg-ph"
              style={{
                background: `linear-gradient(135deg, ${bgPlaceholder[0]}, ${bgPlaceholder[1]})`,
              }}
            >
              <span className="mini-stage-tag">
                {snapshot.background}
                {bgState?.kind === "unregistered" ? "（未登録）" : ""}
              </span>
            </div>
          ) : (
            <div className="mini-stage-bg-empty" />
          )}

          {(snapshot.bgm !== null || snapshot.fx !== null) && (
            <div className="mini-stage-badges">
              {snapshot.bgm !== null && (
                <span className="mini-stage-tag">♪ {snapshot.bgm}</span>
              )}
              {snapshot.fx !== null && (
                <span className="mini-stage-tag">✦ {snapshot.fx}</span>
              )}
            </div>
          )}

          <div className="mini-stage-sprites">
            {POSITIONS.map((pos) => {
              const slot = snapshot.sprites[pos];
              if (slot === undefined) return null;
              const exprTable = assetsData?.assets.expressions[slot.character];
              const state = assetState(exprTable, slot.expression);
              const label = `${charNameOf(slot.character)}/${slot.expression}`;
              return (
                <div
                  key={pos}
                  className={`mini-stage-sprite is-${pos}`}
                  title={label}
                >
                  {state.kind === "file" ? (
                    <img
                      className="mini-stage-sprite-img"
                      src={assetUrl(state.path)}
                      alt={label}
                    />
                  ) : (
                    <div className="mini-stage-sprite-ph">
                      <span
                        className="mini-stage-silhouette"
                        aria-hidden="true"
                      />
                      <span className="mini-stage-sprite-label">{label}</span>
                    </div>
                  )}
                </div>
              );
            })}
          </div>

          {snapshot.message !== null && (
            <div
              className={
                snapshot.message.thought
                  ? "mini-stage-msg is-thought"
                  : "mini-stage-msg"
              }
            >
              {snapshot.message.speaker !== null && (
                <span className="mini-stage-speaker">
                  {snapshot.message.speaker}
                </span>
              )}
              {snapshot.message.kind === "choice" ? (
                <div className="mini-stage-choices">
                  {snapshot.message.text !== "" && (
                    <p className="mini-stage-msg-text">
                      {snapshot.message.text}
                    </p>
                  )}
                  {(snapshot.message.choices ?? [])
                    .slice(0, 3)
                    .map((c, idx, arr) => {
                      const dup = arr
                        .slice(0, idx)
                        .filter((prev) => prev === c).length;
                      return (
                        <span
                          key={dup === 0 ? c : `${c}#${dup}`}
                          className="mini-stage-choice"
                        >
                          {c}
                        </span>
                      );
                    })}
                </div>
              ) : (
                <p className="mini-stage-msg-text">{snapshot.message.text}</p>
              )}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
