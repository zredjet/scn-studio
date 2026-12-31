# <img src="app/src-tauri/icons/128x128@2x.png" width="48" height="48" alt="" align="top"> scn-studio（仮称）

[![CI](https://github.com/zredjet/scn-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/zredjet/scn-studio/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

分岐する物語（ADV・ビジュアルノベル）のための執筆ツール。シナリオを独自のテキスト形式 `.scn` で書き、設定DB・フロー図・俯瞰ダッシュボード・プレビュー・検証・書き出し・AI の支援を、同じテキストから導く。Tauri 製のデスクトップアプリ（Windows・macOS）と、同じコアを使うコマンド `scn`・言語サーバー・作品専用 MCP サーバー・VS Code 拡張からなる。

> **English summary** — scn-studio is a desktop writing tool for branching visual-novel (ADV) scenarios. You write in a plain-text format (`.scn`), and the app derives everything else from that text: a flow graph, an overview dashboard (character-appearance matrix, foreshadowing timeline, variable trajectories), a character/setting database with relationship graph, an ADV-style and vertical-text preview, validation, and exports to Ren'Py, TyranoScript, Utage, EPUB, and voice-recording scripts. Optional AI assistance works across local LLMs (OpenAI-compatible), cloud APIs (OpenAI-compatible / Anthropic), and logged-in CLIs (Claude Code / Codex / AGY) with role-based model profiles, prompt caching, parallel model comparison, batch inspection, AI multilingual translation, and voice-acting notes—without overwriting human-written lines. It also ships with a CLI (`scn`), LSP (`scn lsp`), project-scoped MCP server (`scn mcp`), and VS Code extension. The UI and documentation are in Japanese.

![本文の画面（執筆表示）。左に執筆進捗とシーン一覧、中央に本文、右にカーソル連動のミニステージ・登場キャラ・変数・素材、さらに「メモ・翻訳」「AI 支援」タブを備える](docs/images/editor.jpg)

> [!NOTE]
> 開発中（バージョン 0.1.0。名前は仮）。[Releases](https://github.com/zredjet/scn-studio/releases) に ZIP を置いている（インストーラと署名は無し）。Windows はCIで検査しているが、アプリと日本語入力の実機での確認はまだ済んでいない。

## 特長

- **テキストを正式なデータとする**：フロー図・一覧・プレビューは、すべて `.scn` などのテキストから導く。重い独自データベースは持たず（要約や AI 実行履歴などの派生キャッシュのみ `.cache/` に分離）、Git・外部のエディタ・grep・AI エージェントがそのまま使える。
- **壊れたまま書ける**：1行の誤りで残りの解析を止めない。未定義の参照や未作成の素材は警告にとどめる。
- **行IDで追える**：台詞や地の文の行末に付く行ID（`^k3f9`）は、編集・移動で変わらない。ボイスの収録台本、演出・収録メモ（`notes/comments.yaml`）、多言語翻訳（`i18n/<lang>.yaml`）、収録済みボイスの紐づけ、AI が書いた行の出自記録がすべて行IDで行を指す。
- **演出は意味の名前で書く**：`@背景 屋上/夕方` のように書き、ファイルのパスやゲームエンジンの命令は書き出すときに決める。同じ原稿から複数のエンジンへ書き出せる。
- **書く画面**：記号を隠して読みやすくする「執筆表示」とテキストそのままの「ソース表示」、補完、ホバー辞書（キャラ・変数・用語・シーン要約）、検索と置換、名前の変更（F2）、定義へ移動（F12）、集中モード、テーマ切替（ライト／セピア／ダーク）、執筆進捗バー、Git 履歴のハンク単位部分復元、右パネルのドラッグリサイズ＆AI フォーカス（⌥⌘A）、カーソル連動ミニステージ、行メモ・翻訳・収録ボイス試聴パネル、日本語入力に配慮したエディタ（CodeMirror 6）。
- **構造を見る**：ルート・章・シーンのフロー図、ルート別のプロット表示（あらすじ `plot/` 連動）、長編向けの **俯瞰ダッシュボード**（章×キャラの出番マトリクス・伏線タイムライン・ルート別変数推移）。図やプロットからスタブや分岐を足すと、本文に書き足される。
- **設定DBと素材**：キャラクター・関係・場所・伏線などを型付きのフォームで管理し、本文での登場箇所を逆引きできる。**キャラクター相関図**、Git 履歴／退避スナップショットからの項目別部分復元、変数の宣言と読み書き一覧、素材カタログ（サムネイル一覧・ドラッグ＆ドロップ割り当て）もある。
- **検証**：段階1（行き止まり、到達できないシーン、メッセージウィンドウのはみ出し、変数の読み書き、企画書エンディング、伏線）と段階2（選択肢の組み合わせを自動巡回して選べない選択肢や着かないエンディング・表記ゆれを探す）。診断カードから **1 クリックで AI 修正案** を作れる。
- **プレビュー**：簡易の ADV 表示（変数・ジャンプ・選択肢・ログ・収録済みボイス自動再生・エディタ同期・別ウィンドウ対応）と、縦書きの通読。カーソル位置から再生（F5）できる。
- **書き出し**：収録の台本（CSV・Excel 形式。再収録候補・キャラ絞り込み・キャラ別ファイル分割・行メモの備考欄反映つき）、素材の発注リスト、通読用のテキスト（多言語翻訳の適用対応）、Ren'Py、ティラノスクリプト、宴、EPUB、縦書きPDF用の印刷用HTML、AI 出自一覧（CSV）。テンプレートや外部コマンドで自分の形式も足せる。
- **AI は共作者**：ローカル LLM（LM Studio・Ollama・llama.cpp 等の OpenAI 互換）、クラウド API（OpenAI 互換・Anthropic）、ログイン済み外部 CLI（Claude Code・Codex・AGY）の全 5 系統に対応。定義ファイルを書き換えずに、アプリ上の操作だけで組み込み **31 タスク** を使える。統合ワークベンチ・別ウィンドウ同期・エディタ右パネル 1 クリック支援に加え、役割別モデルプロファイル（高速／執筆／精密）、Prompt Caching ＆キャッシュヒット表示、構造化出力＋JSON 自動修復、ストリーミング途中表示＋結果カードからの軽量リファイン、全指摘＆検証診断からの 1 クリック修正案生成、実行履歴永続化、複数モデル並列比較、章／ルート／全体の一括バッチ点検、さらにキャラ設定・用語集つきの **AI 多言語翻訳**（単発・一括バッチ）と **収録演技メモ提案** を備える。人が書いた行や確定済みの人間訳・メモは通知なしに上書きせず提案として出し、出自を記録する。使わなくてもすべての機能が使える。
- **コマンド・エディタ・外部エージェント連携**：`scn` コマンド（検証・整形・書き出し・構造一覧・出自記録）、言語サーバー（`scn lsp`）、VS Code 拡張、作品専用 **MCP サーバー（`scn mcp`）**。

## 画面

| フロー図 | 俯瞰ダッシュボード |
| --- | --- |
| ![フロー図。共通ルートから灯ルートと紬ルートへ分かれ、プロット表示や俯瞰ダッシュボードへ切り替えられる](docs/images/flow.jpg) | ![俯瞰ダッシュボード。章×キャラの出番マトリクス・伏線タイムライン・ルート別変数推移を一望する](docs/images/overview.jpg) |
| **設定DB** | **AI ワークベンチ** |
| ![設定DB。キャラクター「灯」のフォームと逆引き、相関図切替や深掘りAIタブ](docs/images/bible.jpg) | ![AI ワークベンチ。全31種の組み込みタスク、モデル並列比較、一括バッチ点検、実行履歴、多言語翻訳・収録演技メモ提案を統合](docs/images/ai.jpg) |
| **プレビュー（ADV）** | **プレビュー（縦書き）** |
| ![ADV形式のプレビュー。右に変数とジャンプとログ](docs/images/preview.jpg) | ![縦書きの通読。経路を選び、選んだ選択肢を注記する](docs/images/vertical.jpg) |

検証の画面（問題の一覧と、右パネルの該当行抜粋・AI 修正アクション）：

![検証の画面。種類ごとの問題一覧と、選んだ警告の該当行・修正方法・AI による修正案生成](docs/images/check.jpg)

画面はサンプル作品「放課後の灯」（[`samples/houkago/`](samples/houkago/)）。

## `.scn` の例

```text
# 第1章 放課後

## 昼休みの教室 #s011
---
summary: 紬が灯の様子を気にしている。主人公は放課後の屋上に呼び出される
status: writing
route: 共通
---
@背景 教室/昼
@立ち絵 紬 真顔 右

紬「湊くん。灯ちゃん、最近なにか言ってた？」 ^a1c1
湊「なにかって？」 ^a1c2
　五限の予鈴が鳴った。机の中に、二つ折りのメモが入っていた。 ^a1c4

@選択 屋上へ行くか ^a1c6
- すぐに行く ^a1c7
  @設定 灯.好感度 += 2
- 少し迷ってから行く ^a1c8
  @設定 灯.好感度 += 1
@end

-> s012
```

- `#` は章、`##` はシーン（`#s011` がシーンID）。`---` の間はシーンのメタ情報。
- `@` で始まる行は演出や制御（背景、立ち絵、選択肢、変数の設定、条件分岐など）。`-> s012` はジャンプ。
- `名前「…」` は台詞（名前は設定DBのキャラクターで確認する）。全角空白で始まる行などは地の文。
- 行末の `^a1c1` は行ID。保存したときにツールが付ける（自分で書かなくてよい）。

文法のすべては [`docs/spec/scn-format-v0.md`](docs/spec/scn-format-v0.md)、作品フォルダの構成は [`docs/spec/project-files.md`](docs/spec/project-files.md) にある。

## 動作環境

- macOS と Windows（Linux は対象外）。開発と確認は主に macOS で行っている。
- 書体は同梱しない。OS に入っている明朝体とゴシック体を使う。

## ダウンロード

[Releases](https://github.com/zredjet/scn-studio/releases) から、OS に合った ZIP を落として展開する。インストーラは無い。

| OS | アプリ | コマンド `scn` |
| --- | --- | --- |
| macOS（Apple Silicon） | `scn-studio_<バージョン>_macos_arm64.zip` | `scn_<バージョン>_macos_arm64.zip` |
| Windows（x64） | `scn-studio_<バージョン>_windows_x64.zip` | `scn_<バージョン>_windows_x64.zip` |
| Windows（ARM64） | `scn-studio_<バージョン>_windows_arm64.zip` | `scn_<バージョン>_windows_arm64.zip` |

VS Code 拡張は `scn-studio-vscode_<バージョン>.vsix`。署名していないので、初めて開くときに OS が警告する。

- **macOS**：開くと「開いていません」と出るので閉じ、「システム設定 → プライバシーとセキュリティ」の「このまま開く」を押す（開けなければ `xattr -dr com.apple.quarantine /Applications/scn-studio.app`）。
- **Windows**：「Windows によって PC が保護されました」と出たら、「詳細情報」→「実行」。Windows 10 では WebView2 ランタイムが要ることがある。

詳しい手順は、各リリースの説明にある。Intel の Mac 用のビルドは無い（ソースから作る）。Linux は対象外。

## ソースから動かす

### 要るもの

- [Rust](https://rustup.rs/)（rustup で入れる。バージョンは `rust-toolchain.toml` で固定していて、初めてビルドするときに自動で入る）
- [Node.js](https://nodejs.org/) 24 と pnpm 12（`package.json` の `packageManager` のバージョン。`corepack enable` で入る）
- Tauri の OS ごとの前提（macOS は Xcode の Command Line Tools、Windows は Microsoft C++ Build Tools と WebView2）。[Tauri の案内](https://v2.tauri.app/start/prerequisites/)を参照

### アプリ

```bash
pnpm install
```

```bash
pnpm -C app tauri dev
```

開発用のビルドは、起動するとサンプル作品 `samples/houkago` を開く。別の作品フォルダを開くには、環境変数 `SCN_DEV_PROJECT` にパスを入れて起動するか、アプリの「作品フォルダを開く」（⌘O・Ctrl+O）を使う。

配布用のビルド（署名なし）は次のコマンドで作る。できたものは `target/release/bundle/` に置かれる。

```bash
pnpm -C app tauri build
```

使い方は [アプリの使い方](docs/guide/app.md) にある。

### コマンド `scn` と MCP サーバー

```bash
cargo install --locked --path crates/scn-cli
```

```bash
scn new my-story --title "作品名"
```

```bash
scn check my-story --stage 2
```

```bash
scn export renpy my-story
```

```bash
scn mcp my-story --read-only
```

`scn new` は作品フォルダのひな形（`project.toml`、スタブの章、設定DBの型、AI エージェント向けの `CLAUDE.md`、形式の説明 `FORMAT.md` など）を作る。`scn mcp` は外部 AI エージェント向けに逆引き・影響範囲スキャン・段階2検証・設定DBの安全更新・行ID付与・出自記録を構造化ツールとして提供する。コマンドの一覧と使い方は [`docs/guide/scn.md`](docs/guide/scn.md) にある。

### VS Code 拡張

ハイライトと言語サーバー（診断・補完・定義へ移動・名前の変更）を使う拡張。作成方法とインストール方法は [`packages/vscode-scn/README.md`](packages/vscode-scn/README.md) にある（マーケットプレイスには出していない）。

## AI を使う

AI は使わなくてもよい。使うときは、アプリの「環境設定 → AIの接続」で接続先（モデル・API キー、またはログイン済み外部 CLI）を設定するだけで使い始められる。組み込みの `local`（ローカルの OpenAI 互換）と `cloud`（Claude / Anthropic）と全 31 種の組み込みタスクは最初から用意されており、`project.toml` や `ai/*.yaml` を書き換える必要はない。

- **全 5 系統に対応**：API キー経由（OpenAI 互換・Anthropic）に加え、ログイン済みの外部 CLI（**Claude Code**・**Codex**・**AGY**）をどの接続先からでも選べる。キーは OS のキーチェーンに置き、作品フォルダには書かない。
- **役割別モデルプロファイルと柔軟な切替**：環境設定で **高速／執筆／精密** の 3 役割に任意の接続先・モデル・思考量を割り当ててタスク種別ごとに自動振り分けできるほか、タイトルバー・環境設定・AI ワークベンチ・各画面ボタン横から一括／個別に上書きできる（未設定時は使える接続先へ自動フォールバック）。
- **キャッシュ・構造化出力・自動修復**：連続実行や一括バッチ向けの固定プレフィックス構成と Prompt Caching（Anthropic `cache_control`・OpenAI `prompt_cache_key`・全系統キャッシュヒット数表示）、全系統の構造化出力（未対応サーバー向け安全フォールバックつき）、および JSON パース失敗時の 1 回自動修復リトライを備える。
- **共作ワークフロー**：リアルタイムのストリーミング途中表示、結果カードからの「一言足して作り直す（軽量リファイン）」、全 AI 指摘カード＆検証診断（段階 1・2）からの 1 クリック修正案生成、2〜3 モデルの並列比較、作品フォルダの `.cache/ai-history.json` への実行履歴永続化と再採用、章・ルート・作品全体の一括バッチ点検、AI ワークスペース別ウィンドウ同期に対応する。
- **実制作 AI**：登場キャラの一人称・口調・関係性・用語集を文脈に載せた **AI 多言語翻訳**（`i18n/<lang>.yaml`、原文ハッシュ `source_hash` による未訳／変更行のみ提案・人間訳保護・1 シーン＆一括バッチ）と、**収録演技メモの AI 提案**（`notes/comments.yaml`、既存演出メモ保護の 3 採用モード・台本出力連動）を備える。
- クラウド送信も既定で有効（1 クリック実行、使う側の責任）。必要なら環境設定で接続先ごとに送信を無効化したり、送信前の毎回確認を有効にしたりできる。
- チームで共通の接続先を共有したい場合だけ、`project.toml` に `[ai.<名前>]` を書ける（キーは書かない）。

```toml
[ai.local]                          # ローカルの LLM（OpenAI 互換。LM Studio・Ollama・llama.cpp など）
base_url = "http://localhost:1234/v1"
model = "qwen3-8b"

[ai.cloud]                          # Claude（Messages API）
provider = "anthropic"
model = "claude-sonnet-5-5"
```

- AI のタスク（口調・設定矛盾・表記ゆれ・分岐の薄さ・プロット点検、言い換え、続き 3 方向、スタブ下書き、章・ルートの自律生成、全型の設定DB深掘り・試し掛け合い・一括見直し・影響確認＆修正、あらすじ・カード案、アイデアネタ出し、多言語翻訳、収録演技メモなど）は、作品フォルダに `ai/*.yaml` を置いてカスタマイズしたり新しいタスクを足したりもできる。

詳しくは [アプリの使い方の「AI」](docs/guide/app.md#ai) と、[`docs/spec/project-files.md`](docs/spec/project-files.md) の2節・9節・17節にある。

## ドキュメント

| 文書 | 内容 |
| --- | --- |
| [`docs/guide/app.md`](docs/guide/app.md) | アプリの使い方（画面ごとの操作、AI、キーの一覧） |
| [`docs/guide/scn.md`](docs/guide/scn.md) | `scn` コマンド・MCP サーバーの使い方（`scn new` が作品フォルダに `SCN.md` として置く） |
| [`docs/spec/scn-format-v0.md`](docs/spec/scn-format-v0.md) | `.scn` の文法と意味、診断コード |
| [`docs/spec/project-files.md`](docs/spec/project-files.md) | 作品フォルダの規約（`project.toml`、変数、素材、設定DB、企画書、AI、出力プロファイル、実制作ファイル） |
| [`docs/design.md`](docs/design.md) | 設計検討書（全体設計） |
| [`docs/decisions.md`](docs/decisions.md) | 決定の記録（なぜそうしたか） |
| [`docs/glossary.md`](docs/glossary.md) | 用語集（日本語とコード上の名前） |
| [`docs/ui/`](docs/ui/) | 画面の構成、デザイントークン、画面の見本 |
| [`docs/plan/`](docs/plan/)・[`docs/progress.md`](docs/progress.md) | フェーズごとの計画と進捗の記録 |
| [`docs/review-for-human.md`](docs/review-for-human.md) | 人の判断と確認を待っていること |
| [`samples/houkago/`](samples/houkago/)・[`samples/amayadori/`](samples/amayadori/) | サンプル作品（テストの入力も兼ねる） |

## 開発

- まとめての検査：`scripts/check-all`（macOS）か `scripts\check-all.ps1`（Windows）。Rust の書式・clippy・テストと、フロントの Biome・型検査・テストを走らせる。GitHub Actions でも、macOS と Windows で同じものを走らせている。
- このリポジトリは [Claude Code](https://claude.com/claude-code) で開発している。作業の規約は [`CLAUDE.md`](CLAUDE.md) と `.claude/` にある。
- 開発への参加のしかたとリポジトリの構成は [`CONTRIBUTING.md`](CONTRIBUTING.md) にある。

## ライセンス

[MIT](LICENSE)。サンプル作品と画面の見本も含む。
