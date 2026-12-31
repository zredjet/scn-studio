# フェーズ5 作業手順：AI 駆動ワークスペースと執筆・可視化・実制作の拡張（Wave 0〜4）

フェーズ5では、AI パネルの広幅化・ワークベンチ化と土台整備（Wave 0）を起点に、AI 共作の完成（Wave 1）、執筆体験・エディタ UX の磨き込み（Wave 2）、長編・分岐の可視化（Wave 3）、実制作・外部連携・別ウィンドウ（Wave 4）を段階的に実装する。

状態：フェーズ5 全 Wave（Wave 0〜4：T5-01〜T5-17、D097〜D101）完了（2026-12-30）。

---

## 共通方針・制約

1. **scn-studio の原則を守る**：テキストを正式なデータとする（重い独自 DB は持たない）、AI は共作者（人が書いた行・値を通知なしに上書きせず提案として出す）、ローカル LLM／クラウド API／外部 CLI（`claude`・`codex`・`agy`）の全対応、定義ファイル（`project.toml`・`ai/*.yaml`）の手編集不要（D093・D094）。
2. **サンプル作品は一切変更しない**：`samples/houkago/` と `samples/amayadori/` には手を付けない。
3. **計画と決定記録の整備**：各 Wave の着手前に詳細仕様と設計判断を整理し、合意後に `docs/decisions.md`（D097 以降）へ記録してから実装に入る。
4. **検証とレビューの運用**：
   - 開発中は変更箇所に絞ったテスト（`cargo test -p scn-core --test integration <対象>`、`cargo clippy -p <対象>`、`pnpm -C app test` 等）のみを実行し、`./scripts/check-all` は各 Wave のコミット前最終ゲートで **1 回だけ** 通す。
   - 各 Wave 完了時に `/tri-review`（Gemini 敵対的サブエージェント＋Codex CLI＋Claude CLI の 3 者並列。外部レビューの品質が低い場合は Gemini のレビューを厚くする）を実施し、有効指摘を全件修正＋回帰テストを追加する。
   - 10〜15 ファイル単位の論理コミットに分割してローカル `main` へ積む（`git push` は指示があるまで行わない）。
5. **デザイン・IME の既存規約**：
   - 画面 CSS はすべて `tokens.css` のトークン経由（`app/test/styles.test.ts` の制約を守る）。
   - 日本語入力（IME）の変換中は解析・補完・ショートカット・画面差し替えを発火させない（`.claude/rules/frontend.md`）。

---

## 全体ロードマップ（Wave 0〜4）

```
Wave 0（土台整備 ＋ AI 画面広幅化）
  T5-01 巨大ファイルの機能別分割 [13]
  T5-02 補完・定義へ移動の scn-core 一本化 [13 / X11]
  T5-03 右パネルのドラッグリサイズ・幅プリセット・Container Queries ＋ AI フォーカスモード [AI-1, AI-2]
  T5-04 「AI」画面（AiScreen）のワークベンチ化 [AI-3]
        │
        ▼
Wave 1（AI 共作の完成）
  T5-05 影響確認（T4-41）の指摘から修正案生成へ直接接続 [2]
  T5-06 深掘り・見直し・影響確認を設定DBの他型へ横展開 [1]
  T5-07 本文エディタ右パネルでの 1 クリック AI 支援 [3]
        │
        ▼
Wave 2（執筆体験・エディタ UX の磨き込み）
  T5-08 テーマ切替（ライト／ダーク／セピア等の紙色モード） [7]
  T5-09 エディタ内ホバー辞書 ＋ 企画書エンディングのフォーム直接編集 [8]
  T5-10 エディタ連動ミニライブステージ [4]
  T5-11 執筆進捗バー ＋ Git 履歴／退避スナップショットの差分比較＆部分復元 [9]
  T5-12 素材画面のサムネイル一覧 ＋ D&D ファイル割り当て [10]
        │
        ▼
Wave 3（長編・分岐の可視化）
  T5-13 俯瞰ダッシュボード（出番マトリクス・伏線タイムライン・変数推移） [5]
  T5-14 キャラクター相関図（@xyflow/react 自動描画・設定DB双方向ジャンプ） [6]
        │
        ▼
Wave 4（実制作・外部連携・別ウィンドウ）
  T5-15 行コメント・多言語翻訳・収録ボイス再生・台本絞り込み [11 / X9, N7]
  T5-16 作品専用 MCP サーバー（scn mcp）＋ scn provenance --record [12 / X5, Y7]
  T5-17 AI パネルの別ウィンドウ切り出し [AI-4]
```

| Wave | ID | 要件番号 | 内容 | 主な対象層 |
| --- | --- | --- | --- | --- |
| Wave 0 | T5-01 | `[13]` | 巨大ファイルの機能別分割 | `scn-core`, `scn-app`, `app` |
| Wave 0 | T5-02 | `[13]` (X11) | 補完・定義へ移動の `scn-core` 一本化 | `scn-core`, `scn-app`, `app` |
| Wave 0 | T5-03 | `AI-1, AI-2` | 右パネルのリサイズ・幅プリセット・広幅レイアウト ＋ AI フォーカスモード | `app` |
| Wave 0 | T5-04 | `AI-3` | 「AI」画面（`AiScreen`）のワークベンチ化 | `app` |
| Wave 1 | T5-05 | `[2]` | 影響確認の指摘カードから修正案生成（`diff` / `field_candidates` / `plot`）へ直接接続 | `scn-core`, `scn-app`, `app` |
| Wave 1 | T5-06 | `[1]` | 深掘り・一括見直し・影響確認を設定DB他型（`relationship`・`foreshadow`・世界観・組織等）へ横展開 | `scn-core`, `scn-cli`, `scn-app`, `app` |
| Wave 1 | T5-07 | `[3]` | 本文エディタ右パネルの 1 クリック AI 支援（口調・設定矛盾・選択言い換え・続き3方向・スタブ下書き） | `scn-core`, `scn-app`, `app` |
| Wave 2 | T5-08 | `[7]` | テーマ切替（ライト／ダーク／セピア等の紙色モード、`tokens.css` 拡張） | `app` |
| Wave 2 | T5-09 | `[8]` | エディタ内ホバー辞書（`navigate::hover`）＋ 企画書エンディングのフォーム直接編集 | `scn-core`, `scn-app`, `app` |
| Wave 2 | T5-10 | `[4]` | エディタ連動ミニライブステージ（右パネル上部でカーソル行の舞台をリアルタイム表示） | `scn-core`, `scn-app`, `app` |
| Wave 2 | T5-11 | `[9]` | 執筆進捗バー（想定文字数に対する全体／ルート／章進捗・スタブ残数）＋ Git 履歴／スナップショット差分比較＆部分復元 | `scn-core`, `scn-app`, `app` |
| Wave 2 | T5-12 | `[10]` | 素材画面のサムネイル一覧（背景・立ち絵差分グリッド）＋ D&D ファイル割り当て | `scn-core`, `scn-app`, `app` |
| Wave 3 | T5-13 | `[5]` | 俯瞰ダッシュボード（章×キャラ出番マトリクス・伏線タイムライン・ルート別変数推移） | `scn-core`, `scn-app`, `app` |
| Wave 3 | T5-14 | `[6]` | キャラクター相関図（`@xyflow/react` 自動描画・設定DB双方向ジャンプ） | `scn-core`, `scn-app`, `app` |
| Wave 4 | T5-15 | `[11]` (X9, N7) | 行IDベース行コメント・多言語翻訳（`i18n/<lang>.yaml`）・収録ボイス再生・台本絞り込み | `scn-core`, `scn-cli`, `scn-app`, `app` |
| Wave 4 | T5-16 | `[12]` (X5, Y7) | 作品専用 MCP サーバー（`scn mcp`）＋ `scn provenance --record` | `scn-core`, `scn-cli` |
| Wave 4 | T5-17 | `AI-4` | AI パネルの別ウィンドウ切り出し（マルチウィンドウ同期） | `scn-app`, `app` |

---

## Wave 0 詳細仕様（土台整備 ＋ AI 画面広幅化）

Wave 0 は今後の Wave 1〜4 を小さな変更単位と快適な AI 駆動レイアウトの上で進めるための基盤整備。まず以下の 4 タスクを順に実装する。

### T5-01 巨大ファイルの機能別分割（`[13]` 前半）

**目的**：読み込み・編集・レビューコストの高い巨大ファイルを責務ごとに分割し、Wave 1 以降の改修を安全かつ高速に行えるようにする。外部 API・振る舞いは一切変えない（純粋リファクタリング）。

**対象と分割構成（実測行数ベース）**

1. **`app/src/App.tsx`（2,560 行 → 1,871 行、関連フックと共有ストアを分離）**
   - `app/src/app/useWorkspaceSession.ts`：作品を開く・作る・最近開いた作品・ファイル監視（`workspace-changed`）・章バッファ／保存／外部変更マージ・閉じる前の未保存確認
   - `app/src/app/usePanelLayout.ts`：ウィンドウ幅監視（`isNarrow`）・右パネル開閉／ドロワー・画面別リサイズ幅・AI フォーカスモード（T5-03 の土台）
   - `app/src/app/useGlobalShortcuts.ts`：グローバルキーボードショートカット（`⌘K`・`⌘P`・`⌘⇧F`・`⌥⌘B`・`⌥⌘A`・`⌘1〜9`・`⌘,`・`⌘O`・`⌘N`・IME 変換中ガード）
   - `app/src/app/EditorWorkspace.tsx`：本文画面（左 `SceneList`・中央 `ModeBar`/`ConflictBar`/`Editor`/`MergePanel`・右 `ContextPanel`）のレンダリング切り出し
   - `app/src/app/useCharacterDevStore.ts`（T5-04 で共有抽出）：設定DB と AI ワークベンチ間で共有するキャラ深掘り状態・採用キュー・Undo・差分
2. **`app/src-tauri/src/lib.rs`（786 行 → 290 行）および `app/src-tauri/src/ai.rs`（1,385 行 → 4 モジュール）**
   - `app/src-tauri/src/state.rs`：`AppState`・`AutoTarget`・`AutoGuard`・`AiCancel`・`AiRunGuard`・排他チェック（`refuse_during_auto` / `refuse_settings_during_auto`）・`locked` / `open_workspace` / `json_response`
   - `app/src-tauri/src/analyze.rs`：`analyze_summary`・`with_ir`・`with_export_ir`・`with_index`・`export_ir`（64MB スタックスレッド解析）
   - `app/src-tauri/src/prefs.rs`：`recent_projects`・`view_modes` / `set_view_mode`・`dev_settings` / `dev_report`
   - `app/src-tauri/src/ai/`（モジュールディレクトリ化）：
     - `mod.rs`（共有定数・設定ロック・`ai_settings_file`）
     - `connections.rs`（接続状態・端末設定保存・API キー・モデル一覧・接続テスト・CLI 検出）
     - `tasks.rs`（タスク一覧・接続選択・`task_for` リクエスト解釈・`ai_prepare`・`ai_run`・キャンセル）
     - `adopt.rs`（提案ファイル読込・差分採用・項目採用・あらすじ採用・分岐／骨格採用・要約同期）
3. **`crates/scn-core/src/ai/connection.rs`（1,579 行 → 5 モジュール）**（`pub use` で既存の外部パス `scn_core::ai::connection::*` と `scn_core::ai::*` を 100% 維持）
   - `mod.rs`（定数・基本 enum `Provider`/`Effort`/`Via`・公開 re-export）
   - `machine.rs`（`MachineSettings`・`CliOverride`・`Override`・`TaskOverride`・`CloudSettings`・`ai.toml` 読み書き）
   - `resolve.rs`（`Connection`・`builtin_connection_decls`・`effective_decls*`・`resolve*`・ホスト／ループバック判定・プレースホルダモデル検証）
   - `routing.rs`（`ready_connections*`・フォールバック解決・`task_connection*`・`default_connection`）
   - `status.rs`（`ConnectionStatus`・`connection_statuses*`）
4. **`app/src/preferences/PreferencesScreen.tsx`（1,237 行 → 353 行）**
   - `app/src/preferences/ConnectionCard.tsx`（接続先 1 件分の編集カード：API / 外部 CLI 切替、キーチェーン、CLI 確認・接続テスト）
   - `app/src/preferences/ConnectionOverrideFields.tsx`（端末上書き詳細：接続の種類、URL、モデル一覧取得、文脈・出力上限、思考量、構造化出力）
   - `PreferencesScreen.tsx` 本体はページ構成・表示設定・作品設定・キー一覧と状態調停のみ（353 行）

**完了条件**
- [x] 分割後の各モジュールが単一責務になり、公開シンボルと既存挙動に退行がない
- [x] 分割前と同等の Rust / フロント全テストが通る

---

### T5-02 補完・定義へ移動の `scn-core` 一本化（`[13]` 後半・X11）

**目的**：アプリ（TS）とコア／LSP（Rust）の 2 か所に重複していた補完規則と定義解決を `scn-core`（`complete.rs`・`navigate.rs`）へ一本化し、今後の Wave 1〜4（ホバー辞書・翻訳・コメント・新ディレクティブ等）での仕様乖離を根絶する。

**設計**
1. **`crates/scn-core/src/complete.rs` の拡張**
   - `CompleteOptions { allow_create_stub: bool }` を追加（LSP は `false`、アプリは `true`）。
   - `Completion` に `action: CompletionAction`（`Insert` | `CreateStub { scene_id: String }`）と UTF-16 オフセット変換用フィールド（または Tauri 境界で UTF-16 `from`/`to`/`cursor` へ変換）を追加。
   - 行単位で呼べる軽量関数 `complete_line(project, scenes, before, after, opts)` を切り出し、既存の `complete_at` はその薄いラッパーにする。これによりアプリからの補完リクエストは「現在行の `before` / `after`（数十〜数百バイト）」だけを送ればよく、章全文の再転送やプロジェクト再解析を避けて 1〜2ms 程度で応答できる。
   - `scenes` は最新エディタ内の未保存見出しも含められるよう、アプリから現在章のシーン一覧または Workspace 内の最新解析結果を使う。
2. **`crates/scn-core/src/navigate.rs` の拡張**
   - `DefinitionTarget` enum を追加：`Scene { id, file, span }` / `Entry { type_id, id, path, span }` / `Variable { key, file, span }`。
   - 既存の `definition()` は `definition_target()` から `Place` を組み立てる形に統一。
   - アプリで未保存編集中の章でも正確に解決できるよう、必要なら対象ファイルの最新バッファテキストを受け取って解決するヘルパー（`definition_in_buffer`）を用意。
3. **Tauri IPC（`app/src-tauri/src/story.rs`）**
   - `editor_complete(before, after, scenes)`：現在行に対する補完候補（UTF-16 置換範囲・挿入文字列・カーソル位置・`create_stub` 種別）を返す軽量コマンド。
   - `editor_definition(file, text, offset)`：フロント側 `PositionMap.utf16ToByte` で CRLF ズレなく変換した UTF-8 バイト位置を受け取り、`DefinitionTarget` を返す（`Scene` ならエディタ内ジャンプ、`Entry` なら設定DBで該当エントリを開く、`Variable` なら変数画面で該当変数を選択・スクロール）。
4. **フロント側（`app/src/editor/complete.ts`・`navigate.ts`・`Editor.tsx`）**
   - `complete.ts` の重複した全規則（ディレクティブ・引数・キャラ・変数・シーンID・`{se`・`suggestSceneIds`）を削除し、`editor_complete` IPC を呼ぶ薄い非同期 `CompletionSource` へ置き換える（`stubText` の適用と `context.aborted`／IME 変換中ガード・章切替競合ガードを維持）。
   - `navigate.ts` の Lezer 依存ロジックを削除し、`editor_definition` IPC へ統一。F12 / ⌘-クリックで **シーン・キャラ（話者だけでなく `@立ち絵`・`@退場` も）・設定DBエントリ・変数宣言** すべてへジャンプできるようにする。
   - 既存の `app/test/assist.test.ts` はコア側テスト（`crates/scn-core/tests/navigate.rs`）＋アダプタ単体テストへ移行・拡充し、LSP とアプリの規則一致を保証する。

**完了条件**
- [x] `scn-core::complete` / `scn-core::navigate` がアプリと `scn-lsp` の単一ソースになる
- [x] アプリの補完（スタブ作成候補・キャラ括弧展開・命令連続補完・IME 安全）と定義へ移動（シーン・キャラ・エントリ・変数）に自動テストがある
- [x] 補完 IPC が現在行のみ転送する軽量パスであり、変換中に発火しない

---

### T5-03 右パネルのリサイズ・幅プリセット・広幅レイアウト ＋ 「AI フォーカス」モード（AI-1, AI-2）

**目的**：全画面の `.ctx-column` の `300px` 固定幅を解消し、AI 駆動作業で複数案比較・差分確認・影響スキャンをストレスなく行えるようにする。

**設計**
1. **右パネルのドラッグリサイズ ＋ 幅の記憶（AI-1）**
   - 共通コンテキスト・部品 `app/src/shell/PanelLayoutContext.tsx`（`<PanelResizeHandle />`・`<PanelWidthBar />`）と状態管理 `app/src/shell/layout.ts` 拡張を導入。
   - 対象：`CONTEXT_SCREENS` の全画面の `.ctx-column`。
   - **リサイズハンドル**：`.ctx-column` 左端に `6px` 幅の操作バー（視覚的には `1px` 境界線、ホバー／ドラッグ時に `--accent` ハイライト、`role="separator"`・`aria-orientation="vertical"`・キーボード左右矢印 `±24px`、`Home`/`End` で標準／最大にも対応）。
   - **幅の範囲とクランプ**：最小 `300px`、最大は `min(ウィンドウ幅 × 0.65, ウィンドウ幅 - レール幅 - 左一覧幅 - 中央最小幅 340px)`。ウィンドウリサイズ時も安全にクランプし、中央ペインが潰れないようにする。
   - **記憶**：画面ごと（`Record<Screen, number>`）に `localStorage`（`scn-studio.panel-widths`）へ保存。
   - **CSS 変数**：`tokens.css` に `--ctx-width: var(--w-context);` を追加（`styles.test.ts` 準拠）し、`.app .ctx-column` の幅を `var(--ctx-width)` で制御。
2. **ワンクリック幅プリセット ＋ Container Queries による広幅自動レイアウト（AI-1）**
   - 右パネルのヘッダ（`.panel-head` 右端）にコンパクトな幅切替コントロールを配置：
     - **標準**（`320px`）
     - **半々**（作業領域の `50%`）
     - **ワイド**（作業領域の `62%`）
   - `.ctx-column` に `container-type: inline-size; container-name: ctx-panel;` を設定。
   - **`@container ctx-panel (min-width: 520px)` 以降の自動広幅化**：
     - 複数案カード（`CharacterDevPanel` の案出し・`IdeaBrainstorm`・`PlotAiPanel` のカード案）：2 列グリッド（`grid-template-columns: repeat(2, minmax(0, 1fr))`）
     - 変更前後の差分表示（`CharacterOverhaulTab`・`FieldProposals`・`ProposalPanel`・`SyncPanel`）：縦積みから「変更前（左）｜変更後（右）」の 2 カラム比較へ自動切替
     - `CharacterImpactTab` の影響サマリカード（4 列）と指摘カードのアクション配置・逆引きリストの横並び最適化
     - `720px` 以上では項目キー選択チップやフォーム上部コントロールの 2〜3 列配置を適用
   - すべての CSS は `tokens.css` 準拠（直書き色・px フォント・影なし）とし `styles.test.ts` を通す。
3. **「AI フォーカス（主役化）」モード（AI-2）**
   - **対象画面**：AI パネルを持つ 4 画面（企画 `concept`・プロット/フロー `flow`・設定DB `bible`・本文 `text`）。
   - **起動**：各画面の右パネルヘッダにある「AI フォーカス」トグルボタン、コマンドパレット、またはショートカット **`⌥⌘A`（`Alt-Mod-A`）**。
   - **レイアウト動作**：
     - `.app[data-ai-focus="on"]` により、その画面の左一覧（`.list-column`）を自動で折りたたみ、中央の対象ペイン（フォーム／本文／プロット／企画）と右 AI パネルを **`40% : 60%`** の 2 ペインへ切替（リサイズハンドルで比率の微調整も可）。
     - 右パネルが閉じていた場合は自動で開く。
     - 集中モード（`viewPrefs.focus`）とは相互排他または AI フォーカス優先（本文画面で集中モード中に AI フォーカスを押したら右 AI パネルを出した 2 ペインへ移る）。
   - **復帰**：トグルボタン再クリック、`⌥⌘A`、**`Esc`**（IME 変換中・モーダル／オーバーレイ／入力欄内メニューが開いているときはそちらを優先し誤爆しない）、または別画面への遷移で、直前の左一覧と画面ごとのリサイズ幅へきれいに復帰。

**完了条件**
- [x] 全画面の `.ctx-column` がドラッグ＆キーボードでリサイズでき、画面ごとに幅を記憶する
- [x] 幅プリセット（標準／半々／ワイド）と Container Queries（520px 以上で 2 列案カード・左右比較差分）が動作する
- [x] 企画・プロット・設定DB・本文の 4 画面で「AI フォーカス（40:60＋左一覧自動折りたたみ）」と `Esc`／再クリック復帰が動作する
- [x] `layout.ts` の幅クランプ・プリセット・AI フォーカス状態遷移テストと `styles.test.ts` が通る

---

### T5-04 「AI」画面（`AiScreen`）のワークベンチ化（AI-3）

**目的**：現在の「AI」画面でキャラ深掘り・見直し・影響確認・プロット AI タスクを選んだときに「設定DB／プロット画面で実行してください」という案内だけの状態（`AiScreen.tsx:565-578`）になっている制約を解消し、広い中央領域で全種類の AI タスクをそのまま実行・比較・採用・Undo できる統合ワークベンチへ進化させる。

**設計**
1. **対象セレクタバー（中央ワークベンチ上部）**
   - 選択中のタスク種別に応じて対象セレクタを動的に表示：
     - **設定DB／キャラ深掘り系**（`character_candidates` / `character_questions` / `character_from_answers` / `character_dialogue` / `character_dialogue_reflect` / `character_overhaul` / `character_impact_scan`）：キャラクター（将来 Wave 1 では任意のエントリ）選択ドロップダウン ＋ 「設定DBで開く →」ジャンプボタン ＋ 対象キャラの現在設定サマリ折りたたみプレビュー
     - **プロット AI 系**（`draft_plot` / `plot_sync` / `plot_alternatives` / `plot_review` / `route_skeleton`）：ルート（列）選択・（`plot_alternatives` では）基準カード選択 ＋ 「プロットで開く →」ジャンプボタン
     - **本文系**（`scene` を要求する指摘・言い換え・分岐案・スタブ下書き・要約）：既存のシーンセレクタ ＋ 「本文で開く →」ジャンプボタン
     - **企画系**（`concept_questions` / `idea_sort` / `idea_brainstorm` / `draft_concept`）：企画書・アイデアメモ件数サマリ ＋ 「企画で開く →」ジャンプボタン
2. **中央領域での直接実行・比較・採用（二重実装しない共有設計）**
   - 中央領域 `.ai-run-main` にも `container-type: inline-size; container-name: ctx-panel;` を付与し、T5-03 の Container Queries（2 列案カード・左右比較差分）をそのまま共有する。
   - **キャラ深掘り系タスク**：`CharacterDevPanel` を「単一サブタブ表示（タスクに連動）または 5 タブ切替」できる共有コンポーネントとして `AiScreen` へ組み込み、状態（`useAiAdapters`・採用・Undo・スナップショット・影響スキャン）を `BibleScreen` と同一ソースで共有する（`AiScreen` で採用した内容や Undo スタックが `BibleScreen` とも整合する）。
   - **プロット AI 系タスク**：`PlotAiPanel` のセクション（あらすじ／カードへの分割／カード案／点検／ネタ出し）を `AiScreen` の中央領域でそのまま実行・採用・差し替えできるように接続する。
   - **本文・企画・設定下書き・自律**：既存の実行・差分採用・フィールド採用・自律パネルも Container Queries で左右比較対応にし、1 画面で全 AI ワークフローが完結するようにする。
3. **右カラム（「実行の設定」）の整理（D097 確定）**
   - 「実行の設定」は常設の右 300px カラムから外し、中央ヘッダ内の折りたたみ詳細へ移して、AI 画面を常に **2 カラム（左タスク一覧 ＋ 最大幅の中央ワークベンチ）** とする。`CONTEXT_SCREENS` からも `ai` を外し、中央ワークベンチを最大限広く使う。

**完了条件**
- [x] `AiScreen` からキャラ深掘り（案出し・問い返し・試し掛け合い・見直し・影響確認）・プロット AI・本文 AI・企画 AI のすべてを対象選択→実行→比較→採用まで完結できる
- [x] `AiScreen` と設定DB／プロット画面で結果・採用・未保存状態・設定再読込が矛盾なく同期する
- [x] `app/test/workbench.test.ts` にワークベンチ対象解決・タスクルーティングのテストがある

---

## Wave 0 設計判断（2026-12-30 合意済み・D097）

以下の 4 点はすべて推奨案で合意し、`docs/decisions.md`（D097）へ記録済み：

1. **「AI フォーカス」モード**：ショートカットは `⌥⌘A`（`Alt-Mod-A`、右パネル開閉 `⌥⌘B` と対）。狭いウィンドウ（1280px 未満）でもドロワーにせず左一覧非表示の 2 ペイン（対象 40% ： AI パネル 60%）へ切り替え、`Esc`（IME 変換中・ダイアログ表示中を除く）／再クリック／画面遷移で復帰。
2. **「AI」画面（`AiScreen`）の右カラム「実行の設定」**：ヘッダ内の折りたたみ詳細へ移し、AI 画面を常に **2 カラム（左タスク一覧 ＋ 最大幅の中央ワークベンチ）** にする。
3. **補完の `scn-core` 一本化（T5-02 / X11）**：補完は現在行のカーソル前後文字列（`before` / `after`）のみを送る軽量 IPC（`editor_complete`）で 1〜2ms 応答と IME 安全性を両立。定義へ移動（`editor_definition`）のみ現在章の最新テキストと `PositionMap` 変換済み UTF-8 バイト位置を送る。
4. **T5-01 巨大ファイル分割の対象範囲**：指定 4 ファイル（`App.tsx`・`lib.rs`・`connection.rs`・`PreferencesScreen.tsx`）に加え、1,385 行に肥大化している `app/src-tauri/src/ai.rs` も同時にモジュール分割する。

---

## Wave 1 詳細仕様（AI 共作の完成：`T5-05`〜`T5-07`・D098）

Wave 0 で整えた広幅右パネル・AI フォーカス・2 カラム統合ワークベンチの上に、設定DB他型への深掘り横展開（T5-06）、影響確認から修正案生成への直接接続（T5-05）、本文エディタ右パネルの 1 クリック AI 支援（T5-07）を実装する。実装は土台となる T5-06 → T5-05 → T5-07 の順に進める。

### T5-06 深掘り・一括見直し・影響確認を設定DB他型へ横展開（`[1]`）

**目的**：キャラクター限定だった深掘り AI（案出し・問い返し・試し掛け合い・一括見直し・影響確認）を、設定DBの全 14 組み込み型（`relationship`・`foreshadow`・`world_rule`・`organization`・`place`・`item`・`term`・`event`・`species`・`ability`・`culture`・`motif`・`generic`）およびユーザー独自型へ横展開する。

**設計**
1. **既存タスク ID 互換＋型動的プロンプト（`crates/scn-core/src/ai/develop.rs`・`templates/ai/character_*.yaml`）**
   - 既存 7 タスク ID（`character_candidates`・`character_questions`・`character_from_answers`・`character_dialogue`・`character_dialogue_reflect`・`character_overhaul`・`character_impact_scan`）を維持し、既存 `ai/*.yaml` 上書き・CLI・テストと 100% 互換を保つ（タスク一覧を肥大化させない）。
   - `develop.rs` / `impact.rs` のリクエスト組み立てで、対象エントリが `character` 型以外のときは型名（`TypeDef.name`）と型の項目定義を明示した対象指示へ自動適応し、`target_entry` の見出しも型名を表示する。
   - 試し掛け合い（`character_dialogue` / `character_dialogue_reflect`）は `character` 型に加え `relationship` 型にも対応する（`relationship` ではエントリ内のキャラ参照項目から関係する 2 キャラを自動解決し、反映案も関係性エントリの編集可能項目から抽出）。それ以外の型では `with_dialogue_request` が対象外を明示拒否し、UI も掛け合いタブを非表示の 4 タブ構成にする。
2. **他型対応の影響範囲スキャン（`crates/scn-core/src/ai/impact.rs`）**
   - `compute_impact_scope` を非キャラ型へ補強：
     - `foreshadow`：`setup`・`payoff` フィールドのシーンIDを登場／関連シーンへ直接取り込み、変更前後の伏線内容と該当シーン・ルートあらすじを紐づける。
     - `relationship`：関係する 2 キャラ（参照項目）の両方または一方が登場するシーン・該当ルートのあらすじ・両キャラのエントリを影響範囲へ取り込む。
     - `place`・`item`・`term`・`organization`・`world_rule`・`event`・`ability`・`culture`・`motif`・独自型：`entry_usage` に加え、エントリ名／別名／`avoid`（用語の避ける表記）／変更前名称による本文言及シーン、関連ルートあらすじ、参照先・被参照エントリを抽出。
3. **型別観点プリセットとフロント統合（`app/src/bible/characterDev.ts`・`BibleScreen.tsx`・`CharacterDevPanel.tsx`・`CharacterWorkbench.tsx`・`useCharacterDevStore.ts`）**
   - 全 14 組み込み型の観点プリセットを定義し、作品の `TypeDef.fields` と積集合を取る（カスタム型や積集合が空の型は「主な設定」「詳細・本文」へ自動分類＋「項目を選ぶ」常時有効）。
   - `BibleScreen.tsx` で全型の右カラムに「逆引き」／「深掘りAI」タブを表示（キャラクター型は従来どおり 5 タブ、`relationship` 型は 2 キャラ掛け合い対応 5 タブ、他型は 4 タブ）。
   - `AiScreen`（`CharacterWorkbench.tsx`）の対象セレクタを型別 `<optgroup>` で全設定DBエントリ選択可能にし、掛け合い系タスク時は `character`・`relationship` 型のみに絞り込む。

**完了条件**
- [x] `character` 以外の全組み込み型（`relationship`・`foreshadow`・`world_rule`・`organization`・`place`・`item`・`term` 等）およびカスタム型で案出し・問い返し・一括見直し・影響確認が実行・採用・退避・一括 Undo できる
- [x] `relationship` 型で関係する 2 キャラ間の試し掛け合いと関係性項目への反映案抽出が動作する
- [x] Rust（`ai_develop.rs`）・フロント（`character_dev.test.ts` / `workbench.test.ts`）に非キャラ型・`relationship` 型の自動テストがある

---

### T5-05 影響確認（T4-41）の指摘カードから修正案生成へ直接接続（`[2]`）

**目的**：影響範囲スキャン（`character_impact_scan`）が出した指摘カードから「修正に進む」手作業を減らし、指摘の対象種別に応じた修正案（シーン行差分 `diff`・他エントリ項目案 `field_candidates`・あらすじ案 `plot`）をカードから 1 クリック生成→比較→採用→Undo まで完結させる。

**設計**
1. **3 ルートの修正案生成（`crates/scn-core`・`app/src-tauri`）**
   - **`scene` 指摘向け**：新規組み込みタスク `impact_fix_scene`（`level: propose`、`output: diff`、`context: [scene, target_entry, characters, terms, style]`）を追加。リクエスト JSON `ImpactFixSceneRequest { entry, diffs, change_summary, finding_target_id, finding_line, finding_message, finding_suggestion }` を受け取り、対象シーンの行IDつき `Proposal` を生成。採用は既存の `adopt_proposals`、Undo は既存の `restore_files` を使う（対象章に未保存編集がある場合は採用前に保存を促す）。
   - **他設定DBエントリ（`character` / `relationship` / `foreshadow` / `entry`）指摘向け**：既存の `character_overhaul`（`output: field_candidates`）に対象エントリ（`finding.target_path`）と、元変更差分＋指摘内容をまとめた修正方針を渡して提案を生成。採用は既存の `adopt_field_proposals`（退避チェック付き）、Undo は `restore_bible_files` をそのまま共有する。
   - **`synopsis` 指摘向け**：既存の `plot_sync`（`level: propose`、`output: plot`）に対象ルートと、元変更差分＋指摘内容をまとめた `direction` を渡して改訂あらすじ案を生成。採用は既存の `adopt_plot_draft`、Undo は `restore_files` を使う。
2. **指摘カード内での比較・採用・Undo UI（`app/src/bible/CharacterImpactTab.tsx`・`useCharacterDevStore.ts`）**
   - 解決済み指摘カード（`!f.unresolved`）に「修正案を作る」ボタンを配置（`unresolved` は対象不確定のため無効＋理由表示）。
   - 実行後、カード直下に展開される修正案パネルで、Container Queries の左右 2 カラム差分（`scene`: 行ごと選択採用、`entry`: 項目選択＋型別モード＋退避、`synopsis`: 前後比較採用）と「元に戻す」を提供。
   - 採用後は本文／設定DB／プロット画面へ即座に同期し、カードに採用済みバッジを表示。

**完了条件**
- [x] `scene`・他エントリ・`synopsis` の 3 種すべての解決済み指摘カードから修正案生成→比較→採用→Undo まで完結する
- [x] `impact_fix_scene` が組み込みタスクとして定義ファイル手編集不要・ローカル／クラウド／CLI 全対応で動く
- [x] Rust（`ai_develop.rs`）・フロント（`character_dev.test.ts`）にリクエスト生成・修正案パース・安全ガードのテストがある

---

### T5-07 本文エディタ右パネルでの 1 クリック AI 支援（`[3]`）

**目的**：本文執筆中に「AI」画面へ行ったり来たりせず、エディタ右パネル（＋AI フォーカス `⌥⌘A`）から 1 クリックで口調・設定矛盾チェック、選択範囲の言い換え、カーソル位置の続き 3 方向数行提案、スタブ下書きを実行・インライン採用できるようにする。

**設計**
1. **新規組み込みタスク `continue_scene`（カーソル位置の続き 3 方向数行提案）**
   - `TaskOutput::ContinuationCandidates`（`continuation_candidates`、`level: propose`）と組み込みタスク `continue_scene`（`context: [scene, style, characters, terms, variables, previous_summaries]`）を `scn-core` に追加。
   - リクエスト JSON `ContinueSceneRequest { before_cursor, after_cursor, cursor_line, direction, count }` を受け取り、未保存編集中のライブ本文を含むカーソル前後文脈から、切り口の異なる 3 方向（既定 3 案、各 3〜6 行の `.scn` テキスト）を閉じた strict JSON Schema（`{ candidates: [{ label, reason, text }] }`）で生成・正規化（行IDの誤混入除去・空案除外）。
2. **選択範囲の言い換え拡張（`rephrase` の選択範囲対応）**
   - 既存の `rephrase`（`output: diff`）および `task_for` を拡張し、`route` に `RephraseRequest { selection_text, selection_lines, direction, before_context, after_context }` が渡された場合は選択範囲に絞って言い換え案を生成する。
   - 保存済みで行IDがある選択行は `Proposal` として前後比較＋採用（またはエディタバッファへのインライン置換で `⌘Z` Undo 対応）。行IDが未付与の未保存行を選択している場合でも、ライブバッファ上の選択範囲を安全に置換できるフォールバック（新規 `output` を増やさず `Proposal` / インライン置換テキストで扱い、ファイル・選択バージョン一致を検証）を備える。
3. **本文エディタ右パネル UI（`app/src/shell/ContextPanel.tsx`・`app/src/editor/EditorAiPanel.tsx`・`EditorWorkspace.tsx`・`Editor.tsx`）**
   - `ContextPanel` 上部に「このシーン」／「AI 支援」の 2 タブを新設（本文画面で AI フォーカス `⌥⌘A` を有効化すると自動で「AI 支援」タブを開く）。
   - 「AI 支援」タブに共通の接続先セレクタと 5 つの 1 クリック支援を配置：
     - **点検**：口調チェック（`tone_check`）・設定矛盾チェック（`setting_check`）→ エディタ行マーク＆指摘カード即反映
     - **選択範囲の言い換え**：現在の選択テキスト（またはカーソル行）のプレビュー＋任意の方向性入力 → インライン前後差分比較＆「本文へ反映」（エディタ置換なので `⌘Z` で即 Undo 可能）
     - **続きの 3 方向提案**（`continue_scene`）：カーソル位置・任意の方向性入力 → 広幅時は 2 列カードで 3 方向（3〜6 行）を比較し、「カーソル位置に挿入」1 クリックでエディタへ挿入（`⌘Z` 即 Undo、ファイル切替時は誤挿入防止）
     - **スタブ下書き**（`draft_stub`）：現在シーンがスタブのとき先頭に強調表示、生成プレビュー→採用（AI下書き＋出自記録）
   - 日本語 IME 変換中は実行・挿入をすべて抑止。

**完了条件**
- [x] 本文エディタ右パネルの「AI 支援」タブから口調チェック・設定矛盾チェック・選択範囲言い換え・続き 3 方向提案・スタブ下書きがすべて 1 クリック実行・採用できる
- [x] 続き挿入と言い換え反映がエディタの未保存状態・`⌘Z` Undo・IME 変換中ガード・章切替安全性と矛盾しない
- [x] `continue_scene` が定義ファイル不要・ローカル／クラウド／CLI 全対応で動き、Rust・フロント双方に自動テストがある

---

## Wave 2 詳細仕様（執筆体験・エディタ UX の磨き込み：`T5-08`〜`T5-12`・D099）

Wave 2 では執筆時の目と手の快適さ・可視性・安全性を高める 5 タスクを順に実装する。

### T5-08 テーマ切替（ライト／セピア／ダーク／OS に合わせる、`[7]`）

**目的**：D085 のライト専用から拡張し、長文執筆向けの紙色（セピア）や夜間作業向けのダークを含めたテーマをアプリ全体（サイドバー・フォーム・エディタ・構文ハイライト・プレビュー別ウィンドウ）で一貫して切り替えられるようにする。

**設計**
1. **`tokens.css` のテーマセット拡張（`app/src/styles/tokens.css`）**
   - `:root`（ライト、既定）に加え、`:root[data-theme="sepia"]`（暖色紙面・低グレア・高可読性インク）と `:root[data-theme="dark"]`（ダーク面・暗背景用トークンとコントラスト調整済み意味色）を定義する。
   - `app/test/styles.test.ts` の「画面 CSS・CodeMirror テーマ・構文ハイライトの色はすべて `tokens.css` 経由」の制約を 100% 維持する（CodeMirror 選択背景やボタン上テキストも各テーマで十分なコントラストを確保する）。
2. **`ViewPrefs`・永続化・ウィンドウ間同期（`app/src/shell/viewPrefs.ts`・`main.tsx`・`App.tsx`・`PreviewWindow.tsx`）**
   - `ThemeChoice = "light" | "sepia" | "dark" | "system"` を `ViewPrefs.theme`（既定 `"light"`）へ追加。
   - `resolveTheme(theme, prefersDark)` と `applyTheme(theme)` で `document.documentElement.dataset.theme` を描き始め（`main.tsx`）から即時反映し、`"system"` 選択時は `matchMedia("(prefers-color-scheme: dark)")` の変化へ自動追従する。
   - `PreviewWindow.tsx` でも `window.addEventListener("storage", ...)` を購読し、メインウィンドウでテーマを切り替えたら開いているプレビュー別ウィンドウへ即座に同期する。
3. **環境設定とコマンドパレット（`SettingsPages.tsx`・`commands.ts`）**
   - 「環境設定 → 文字と表示」に「テーマ」セレクト（ライト／セピア（紙色）／ダーク／OS に合わせる）を追加。
   - コマンドパレット（`⌘K`）に 4 テーマ切替コマンドを追加（全画面から即切替可能）。

**完了条件**
- [x] ライト（既定）・セピア・ダーク・OS に合わせる の 4 択が環境設定とコマンドパレットから切替でき、画面全体・CodeMirror・プレビュー別ウィンドウへ同期する
- [x] `app/test/styles.test.ts` が全通過し、`viewPrefs` のテーマ解析・`system` 解決テストがある

---

### T5-09 エディタ内ホバー辞書 ＋ 企画書エンディングのフォーム直接編集（`[8]`）

**目的**：本文執筆中に画面を切り替えずにキャラの口調・変数の型・用語の意味・シーン要約を確認でき、企画書のエンディング一覧もソース表示へ切り替えずにフォームで直接編集できるようにする。

**設計**
1. **未保存バッファ対応ホバー辞書（`crates/scn-core/src/navigate.rs`・`app/src-tauri/src/story.rs`）**
   - `navigate.rs` に構造化型 `HoverInfo { kind, title, subtitle, facts, summary, span }` と `hover_info_in_source(project, ir, source, offset)` を追加（既存の LSP 用 `hover()` も同じ規則でキャラの `first_person` / `speech` と非キャラ設定DBエントリ概要に対応）。
   - 対応対象：
     - **キャラクター**（話者・`@立ち絵`・`@退場`）：名前・ID・呼び名・一人称（`first_person`）・口調（`speech`）
     - **変数**（`@設定`・条件式）：キー・型・初期値・範囲・スコープ・説明（未宣言時は明示）
     - **シーン**（ジャンプ・選択肢行き先・`@呼出`・見出し）：題名・ID・ルート・状態・ファイル・`summary`
     - **その他設定DBエントリ**（用語・場所・組織・アイテム・伏線・世界観の決まり等）：名前・型名・呼び名・`avoid`（用語の避ける表記）・主要説明／本文冒頭
   - Tauri IPC `editor_hover(file, text, offset)` を追加（UTF-8 バイト位置、`PositionMap.utf16ToByte` で CRLF 安全変換）。
2. **CodeMirror `hoverTooltip` 統合（`app/src/editor/hover.ts`・`Editor.tsx`・`app/src/styles/app.css`）**
   - `@codemirror/view` の `hoverTooltip` を導入（ホバー遅延 ~350ms、**IME 変換中 `view.composing` 中は一切発火しない**、章切替／非同期競合・ドキュメント変化時は古い応答を破棄）。
   - ツールチップ内に種別バッジ・見出し・要点・説明と、クリック可能な「定義を開く（F12）」導線を表示（トークン準拠スタイル）。
3. **企画書エンディングのフォーム直接編集（`crates/scn-core/src/workspace.rs`・`app/src/concept/ConceptScreen.tsx`・`app/src/concept/endings.ts`）**
   - `ConceptScreen.tsx` のエンディング欄を直接編集可能にする：
     - 各行で `id`（英数字と `_`、重複検証）・`name`（表示名）・`intent`（到達イメージ）を編集し、上下並べ替え（↑↓）・削除・新規追加（＋ エンディングを足す）が可能。
     - `unplanned`（本文の `@エンディング` にあるが企画書に未登録の ID）横に「企画書へ追加」ボタンを置き、1 クリックで取り込める。
     - 既存の `setEntryField(CONCEPT_FILE, "endings", ...)` ＋ `seen` 衝突検知とコアのブロックリスト書式 `- { id: …, name: …, intent: … }` を使い、`concept.md` を最小差分で更新する（IME 変換中の Enter 誤確定を抑止）。

**完了条件**
- [x] エディタでキャラ・変数・用語等の設定DBエントリ・シーンIDにホバーすると辞書ツールチップが表示され、IME 変換中は表示されない
- [x] 企画画面フォームからエンディングの追加・編集・並べ替え・削除・未計画エンディング取り込みができ、ソース表示なしで `concept.md` へ安全に反映される
- [x] コア（`navigate.rs`）・フロント（`hover` / `endings`）に自動テストがある

---

### T5-10 エディタ連動ミニライブステージ（`[4]`）

**目的**：本文を書きながら右パネル上部で現在カーソル行の背景・立ち絵・メッセージ枠をリアルタイム確認でき、演出の抜け漏れや立ち絵配置の感覚を執筆と同時に掴めるようにする。

**設計**
1. **ライブ本文からの軽量ステージ状態算出（`app/src/editor/miniStage.ts`・`crates/scn-core/src/route.rs` / `app/src-tauri/src/story.rs`）**
   - 現在シーンの見出し行からカーソル行までのライブ `.scn` テキスト（未保存編集含む）を走査し、`@背景`・`@立ち絵`・`@退場`・`@BGM`・`@効果`・台詞（話者名・括弧・ルビ・インライン制御）・地の文・`@選択` 選択肢を即座に抽出して `MiniStageState` を組み立てる（デバウンス ~120ms、IME 変換中は更新停止）。
   - シーン冒頭で `@背景` や `@立ち絵` が書かれていない場合でも前シーンからの引き継ぎを確認できるよう、「前シーンから引き継ぐ」トグル（既定オン）を設け、現在シーン先頭までの入口舞台状態（背景・立ち絵・BGM）をバックグラウンドで `scene_entry_stage` IPC（`route_to` の最短経路をシーン単位で計算・キャッシュ）から補完する。未接続スタブや到達不能シーンでも現在シーン内の演出・本文だけで破綻なく表示する。
2. **コンパクト舞台コンポーネント（`app/src/editor/MiniStage.tsx`・`app/src/shell/ContextPanel.tsx`）**
   - `ContextPanel`「このシーン」タブの最上部に折りたたみ可能な「ミニステージ」節（開閉状態と引き継ぎトグルを `localStorage` 記憶）を追加。
   - 16:9 縮小枠に背景画像（または仮素材矩形）・立ち絵（左／中／右、仮素材人影対応）・簡易メッセージウィンドウ（話者名・本文／選択肢プレビュー）・BGM バッジを描画し、「F5 でここから再生」ボタンでフルプレビューへ即接続する。

**完了条件**
- [x] エディタのカーソル移動や未保存テキスト入力に連動して、右パネル上部のミニステージで背景・立ち絵・話者・本文／選択肢がリアルタイム更新される（IME 変換中は停止）
- [x] 折りたたみ開閉と前シーン引き継ぎ補完が動作し、未接続・スタブ・素材未配置でも仮素材で安全に表示される
- [x] `app/test/mini_stage.test.ts` にライブ本文走査（背景・立ち絵・退場・台詞・地の文・選択肢・コメント・IME／境界）のテストがある

---

### T5-11 執筆進捗バー ＋ Git 履歴／退避スナップショットとの差分比較＆部分復元（`[9]`）

**目的**：長編執筆の全体・ルート別・章別の進捗とスタブ残数を常時把握できるようにし、さらに Git コミット履歴および設定DB退避スナップショットと現在内容を左右比較して安全に部分復元できるようにする。

**設計**
1. **執筆進捗バー（`app/src/scenes/progress.ts`・`SceneList.tsx`・`PlotView.tsx`）**
   - 企画書 `concept.md` の `volume.chars`（想定文字数）を `Summary`（または `project_progress`）経由で参照し、全体文字数・進捗率（%）・スタブ残数（`is_stub`）・AI 下書き数・ルート別内訳・章別内訳を算出。
   - 本文画面の左一覧ヘッダ直下にコンパクトな進捗バー（クリックでルート別／章別内訳を展開）を配置し、プロット表示のヘッダにも全体進捗・スタブ残数サマリを表示する（`volume.chars` 未設定時は文字数とスタブ残数のみ表示し目標設定を企画画面へ案内）。
2. **Git 履歴取得・差分・退避スナップショット復元基盤（`crates/scn-core/src/gitops.rs`・`crates/scn-core/src/history.rs`・`app/src-tauri/src/story.rs`）**
   - `gitops.rs` に安全な読み取りコマンドを追加：
     - `file_history(root, rel_path, limit)`：`git log -n <limit> --format=... -- <rel_path>`（`--` 分離・相対パス検証・パストラバーサル／シンボリックリンク脱出拒否）
     - `file_at_commit(root, rev, rel_path)`：コミットハッシュ（hex 検証）＋ `git show <rev>:<rel_path>`（改行や非 UTF-8 を安全処理）
   - `history.rs` に設定DB退避スナップショット一覧の抽出（`ideas/*.md` のうちタグ「設定スナップショット」かつ対象パス・エントリに紐づくメモからスナップショット本文をパース）と、設定DBの項目単位差分（`EntryFieldDiff`）および本文の行ハンク差分（`LineHunk`：LCS ベースのコンテキストつき変更ブロック）を追加。
   - Tauri IPC：`file_history(path, limit)`・`history_entry_diff(path, source)`（Git コミットまたはスナップショット ID → 項目単位の前後差分）・`restore_entry_fields_from_history(path, items, seen)`（既存の衝突検知＋人手出自での項目部分復元）・`history_story_diff(path, rev, current_text)`（現在エディタ本文とのハンク差分）。
3. **履歴比較＆部分復元 UI（`app/src/history/HistoryModal.tsx`・`EditorWorkspace.tsx`・`BibleScreen.tsx`）**
   - **本文画面**：作業領域ヘッダに「履歴」ボタンを追加。モーダルで過去コミットを選び、変更ハンクごとに「過去（左）｜現在（右）」を並べてチェック選択 →「選んだ箇所を本文へ反映」（CodeMirror トランザクション経由でエディタバッファへ適用するため `⌘Z` で即 Undo 可能、未保存変更と安全に共存）。
   - **設定DB画面**：対象エントリのヘッダに「履歴・退避」ボタンを追加。Git コミットと `ideas/` 退避スナップショットを一覧から選び、異なる項目ごとに左右比較＆チェック選択 →「選んだ項目を復元」（`seen` 衝突検証つき、ファイル復元＋設定再読込）。非 Git 作品では退避スナップショットのみ表示し、Git 未初期化を案内する。

**完了条件**
- [x] 本文画面とプロット画面で想定文字数に対する全体／ルート／章進捗とスタブ残数が表示される
- [x] 本文の Git 履歴からハンク単位の左右比較＆エディタへの部分復元（`⌘Z` Undo 対応）ができる
- [x] 設定DBの Git 履歴および `ideas/` 退避スナップショットから項目単位の左右比較＆チェック選択復元ができる
- [x] `gitops` / `history` の Rust テスト（引数注入防止・パストラバーサル拒否・ハンク生成・スナップショット解析）とフロントテストがある

---

### T5-12 素材画面のサムネイル一覧 ＋ D&D ファイル割り当て（`[10]`）

**目的**：素材カタログ画面で背景・立ち絵差分を視覚的なサムネイル一覧で確認でき、OS の Finder / エクスプローラーから画像・音声ファイルを直接ドラッグ＆ドロップして安全に割り当てられるようにする。

**設計**
1. **サムネイル一覧・立ち絵グリッド表示（`app/src/assets/AssetsScreen.tsx`・`app/src/assets/model.ts`・`app/src/styles/app.css`）**
   - 素材画面のツールバーに「一覧」／「サムネイル」表示切替を追加（背景・立ち絵・すべて・BGM・SE に対応）。
   - 背景タブのサムネイル表示は 16:9 縮小カード（実ファイルは `assetUrl` で `loading="lazy"` 表示、仮素材／未登録はプレースホルダ矩形＋状態ラベル）。
   - 立ち絵の「キャラ×差分」マトリクスでも各マスに縮小立ち絵サムネイル（または仮素材ラベル）を表示し、カード／マスをクリックで詳細選択・編集。
2. **Tauri ネイティブ D&D 割り当て＋安全な外部ファイルコピー（`crates/scn-core/src/assets.rs`・`crates/scn-core/src/workspace.rs`・`app/src-tauri/src/settings.rs`・`app/src/assets/AssetsScreen.tsx`）**
   - `assets.rs` / `workspace.rs` に `import_and_assign_asset_file(item, source_path)` を追加：
      - 許可拡張子のみ受け入れ（背景・立ち絵：ラスター画像 `png`/`jpg`/`jpeg`/`webp`/`gif`/`avif`、BGM・SE：`ogg`/`mp3`/`wav`/`m4a`/`flac`/`opus`；大文字小文字無視。SVG・ディレクトリ・シンボリックリンク・256 MiB 超は拒否）。
     - `source_path` がすでに `<project>/assets/` 配下にある正規ファイルならコピーせず既存の `assign_asset_file` でそのまま割り当て。
     - `assets/` 外からドロップされた通常ファイルは、種別に応じた格納先（背景：`assets/bg/`、立ち絵：`assets/chara/<キャラID>/`、BGM：`assets/bgm/`、SE：`assets/se/`）へ安全にコピー（ファイル名サニタイズ、同名ファイルがすでに存在し内容が異なる場合は `<stem>-2.<ext>` のように非破壊で連番リネームして上書きを防止）してから `catalog.yaml` へ割り当てる（未登録の意味名ならカタログ追加も同時に行う）。
   - フロント側では Tauri v2 の `getCurrentWebview().onDragDropEvent(...)` を購読し、ドロップ座標（`elementFromPoint`、DPR 考慮）上の `[data-asset-drop-key]` 要素（行・サムネイルカード・立ち絵マトリクスのマス・詳細パネルの割り当て領域）をハイライトして 1 回のドロップで割り当て完結（複数ファイルドロップ時は先頭 1 件または該当対象への一括対応を安全に案内）。

**完了条件**
- [x] 素材画面で背景・立ち絵差分をサムネイルグリッド表示でき、一覧表示と切り替えられる
- [x] Finder / エクスプローラーからの D&D で `assets/` 内ファイルは直接割り当て、`assets/` 外ファイルは種別フォルダへ安全コピー（非破壊リネーム・拡張子検証・脱出拒否）のうえ `catalog.yaml` へ割り当てられる
- [x] コア（`assets` / `workspace`）の外部コピー・衝突回避・拡張子／脱出拒否テストとフロントのモデルテストがある

---

## Wave 2 設計判断（2026-12-30 合意済み・D099）

以下の 4 点はすべて推奨案で合意し、`docs/decisions.md`（D099）へ記録済み：

1. **テーマ切替の選択肢（T5-08）**：ライト（既定）／セピア（紙色）／ダーク／OS に合わせる の 4 択をアプリ全体・CodeMirror・プレビュー別ウィンドウへ適用。
2. **ミニライブステージの算出方式（T5-10）**：現在シーン先頭からカーソル行までのライブ本文（未保存編集含む）を即時走査して描画し、シーン冒頭で省略された背景／立ち絵等は「前シーンから引き継ぐ」設定（既定オン）で `route_to` 最短経路の入口状態を非同期補完する。
3. **履歴比較＆部分復元の導線（T5-11）**：専用大画面は作らず、本文画面ヘッダ「履歴」（Git ハンク比較＆エディタ部分反映、`⌘Z` Undo）と設定DB画面ヘッダ「履歴・退避」（Git 履歴＋`ideas/` 退避スナップショットの項目比較＆選択復元）をモーダルで開く。
4. **素材画面への作品外ファイル D&D（T5-12）**：`assets/` 内ファイルはそのまま割り当て、`assets/` 外ファイルは種別フォルダ（`assets/bg/`・`assets/chara/<キャラID>/`・`assets/bgm/`・`assets/se/`）へ安全に非破壊コピー（拡張子検証・連番衝突回避・脱出拒否）してから `catalog.yaml` へ割り当てる。

---

## Wave 3 詳細仕様（長編・分岐の可視化：`T5-13`〜`T5-14`・D100）

Wave 3 では長編・多分岐作品の構造と人間関係を一望できる 2 つの可視化（俯瞰ダッシュボード・キャラクター相関図）を実装する。どちらもテキスト正本の原則に従い独自 DB は持たず、`scn-core` の解析・索引・実行器から都度導出する。

### T5-13 俯瞰ダッシュボード（出番マトリクス・伏線タイムライン・ルート別変数推移、`[5]`）

**目的**：長編作品で偏りがちなキャラクターの出番・台詞配分、伏線の仕込みと回収の距離・抜け漏れ、ルートやエンディングごとの好感度・主要変数の推移を 1 画面で俯瞰し、問題を見つけた箇所からそのまま本文や設定DBへジャンプできるようにする。

**設計**
1. **コア導出モジュール（`crates/scn-core/src/overview.rs`・`route.rs` 拡張・Tauri `project_overview`）**
   - `build_overview(project, ir, index) -> ProjectOverview`（同期純粋関数、Tauri 側は `#[tauri::command(async)]` でロック解放後に実行）：
     - **章×キャラの出番・台詞数マトリクス（`AppearanceMatrix`）**：
       - 登録済みキャラクター（設定DB順）＋未登録話者（本文に現れた順に別区分）を行、章ファイル（`story/` 配下順、章タイトル付き）を列として集計。
       - 各セルに台詞数（`speaker`）・立ち絵登場数（`show`）・登場シーン一覧（ID・題名・ルート・ファイル・台詞数）を格納。ルート絞り込み用のシーン別内訳も保持。
     - **伏線の仕込み→回収タイムライン（`ForeshadowTimeline`）**：
       - 全シーンの通し順（章順・ファイル内順）を横軸とし、`foreshadow` 型エントリの `setup`（`list<ref<scene>>`）・`payoff`（`ref<scene>`）・`hint`・`truth`・`related`（関わる人物）を集計。
       - 状態区分：`resolved`（仕込み・回収とも実在し順序も正常）、`unpaid`（仕込みあり・回収未設定または存在しないシーン）、`no_setup`（回収あり・仕込みなし）、`out_of_order`（最小の仕込み位置より前に回収が置かれている）、`empty`（仕込み・回収とも未設定）。さらに `playthrough` の未仕込み回収検知（W704 と同条件）フラグも付与。
     - **ルート別の好感度・主要変数推移（`VariableTracks`）**：
       - `route.rs` の `Observer` に `@設定` のシーン・スパン通知フック（`assigned_at`）を追加。
       - `Searcher` 実行器（状態上限 20,000・ステップ上限 100,000・再帰深さ 64 で安全に打ち切り）で、開始シーンから各エンディングおよび各ルートの代表到達シーン（ルート内最終到達シーン）への最短到達経路を探索・リプレイし、経路上のシーン列と全 `@設定` の変化履歴（シーン ID・題名・ファイル・スパン・変数キー・変更前後の値）＋最終値を算出。
       - 宣言済み変数メタ情報（型・初期値・`range`・`desc`）と併せて返す。
2. **UI 統合（フロー画面 3 択切替：`グラフ｜プロット｜俯瞰`、`app/src/overview/`・`app/src/graph/SceneGraph.tsx`）**
   - 左バー（9 画面・`⌘1〜⌘9`）は増やさず、`FlowView = "graph" | "plot" | "overview"` とし、フロー画面のヘッダーバーから 1 クリック（およびコマンドパレット `⌘K`）で開ける。
   - 中央領域に 3 セクション切替タブまたはスクロール見出し（**出番マトリクス**／**伏線タイムライン**／**変数推移**）を配置：
     - **出番マトリクス**：ルートフィルタ・0 出番キャラ非表示トグル・ヒートマップ色（`tokens.css` 準拠のアクセント透過段階）。セル選択で右パネルに該当章の登場シーン一覧と本文ジャンプ・キャラ設定ジャンプを表示。
     - **伏線タイムライン**：状態フィルタ（すべて／要確認／未回収／回収済）＋キャラ絞り込み。各行に仕込みピン（●）→回収ピン（◆）と接続線を表示し、ピンクリックで該当シーンへ、行タイトルで設定DBへジャンプ。
     - **変数推移**：経路（エンディング／ルート）セレクタ＋数値変数（`int`）チェックボックス。外部チャートライブラリは足さず **`tokens.css` 準拠のインライン SVG 折れ線／ステップグラフ**（ホバー＆クリックで該当シーンの `@設定` 行へジャンプ）と、`bool`/`enum`/`string` を含む全変数の変化ステップ表・到達値一覧を表示。

**完了条件**
- [x] 章×キャラ出番マトリクス・伏線タイムライン・ルート別変数推移が `scn-core::overview` で純粋導出され、状態上限超過や循環・未到達シーンでも安全に結果を返す
- [x] フロー画面の「グラフ｜プロット｜俯瞰」およびコマンドパレットから開け、セル／ピン／変化点から該当シーン本文・設定DBへジャンプできる
- [x] ライト／セピア／ダーク全テーマで `styles.test.ts` を通過し、Rust・フロント双方に自動テストがある

---

### T5-14 キャラクター相関図（`@xyflow/react` 自動描画・設定DB双方向ジャンプ、`[6]`）

**目的**：設定DBの `relationship` エントリやキャラ間の参照・共演関係から人間関係をビジュアルに俯瞰し、図上のノード／エッジ操作と設定DBのテキスト編集を双方向にシームレス連携させる。

**設計**
1. **コア導出＆配置永続化（`crates/scn-core/src/relations.rs`・`layout.rs` 拡張・Tauri `relation_graph`）**
   - `layout.rs`：`LAYOUT_LEVELS` に `"relation"` を追加し、`Layout` に `pub relation: BTreeMap<String, Point>` を追加する。後方互換を保つため、古い `layout.json`（`"relation"` なし）は空マップとして安全に読み込み、`layout_text` では `relation` が空でないときのみ `"relation"` キーを出力（または既存キー順の後ろへ一貫出力し既存フォーマット互換を維持）。
   - `relations.rs`：`build_relation_graph(project, index, root) -> RelationGraph`：
     - **ノード（`RelationNode`）**：設定DBのキャラクター全件（`id`・`path`・`name`・`role`/肩書き等の短い補助文・代表立ち絵の実ファイル絶対パス［`assets::asset_file_in_root` で安全検証済］・登場シーン数・台詞数・関係数）。
     - **エッジ（`RelationEdge`）**：
       - `kind: "relationship"`（実線）：`relationship` 型（または `from`/`to` に `ref<character>` を持つ関係エントリ）から `from` → `to`、`entry_id`・`entry_path`・`entry_name`・`relation_kind`（`kind` 値）・`from_view`・`to_view`・`start`・`change`・`secret`・`scenes` を抽出。
       - `kind: "reference"`（点線・既定オン）：キャラクター自身の `ref<character>` / `list<ref<character>>` 参照項目から抽出（`relationship` エントリと区別し、項目ラベルを保持）。
       - `kind: "co_appearance"`（点線・既定オフのトグル）：同一シーンで共に話者または `@立ち絵` として登場したキャラペアの共演シーン数と代表シーン一覧を集計。
     - `relationship` 型の有無・型 ID（`relationship_type_exists`）と標準 `kind` 選択肢一覧を併せて返す。
2. **UI 統合（設定DB画面 2 択切替：`一覧・フォーム｜相関図`、`app/src/relations/`・`app/src/bible/BibleScreen.tsx`）**
   - 設定DB画面のヘッダーバーに「一覧・フォーム」／「相関図」切替を配置（コマンドパレット `⌘K` からも直接開ける）。
   - `@xyflow/react` による相関図キャンバス（ライト／セピア／ダーク全テーマ対応・`data-theme` 監視で矢印マーカー色追従）：
     - 同一ペア間の複数・双方向エッジはベジェ曲率オフセットで重なりを回避。
     - ツールバー：関係の種類（`kind`）フィルタ・参照エッジ（点線）切替・共演エッジ（点線）切替・名前検索ハイライト・「＋ 関係を追加」・「自動整列」（円形／接続次数順クラスタ配置で `layout.json` の `relation` を更新）・拡大率コントロール。
     - **双方向ジャンプ＆編集**：
       - ノードクリックで右パネルにキャラ概要・関係一覧・登場シーン一覧・「設定DBで開く」を表示（ノードダブルクリックで即フォーム表示へ切替）。
       - エッジクリックで右パネルに関係詳細（`kind`・`from_view`・`to_view`・`start`・`change`・`secret`・`scenes`）・「設定DBで開く」（`relationship` エントリを開く）・関連シーン本文ジャンプを表示。
       - ノード間ドラッグ接続（`onConnect`）または「＋ 関係を追加」で新規関係作成ダイアログを開き、既存 `createType`（`relationship` 型が無い場合のみ標準テンプレートから作成確認）＋ `createEntry` ＋ `setEntryField`（`from`・`to`・`kind`・`from_view`・`to_view`）で `bible/entries/relationship/` へ安全に書き込み、即座に相関図と設定DBへ反映する。

**完了条件**
- [x] `scn-core::relations` が `relationship` エントリ・キャラ間参照・同一シーン共演を正確に抽出し、`layout.json` の `relation` キーで手動配置を後方互換保存できる
- [x] 設定DB画面の「相関図」表示で `@xyflow/react` 描画・絞り込み・ドラッグ配置保存・自動整列・設定DB双方向ジャンプ・新規関係作成が動作する
- [x] Rust（`relations.rs` / `layout.rs`）・フロント（`relations` モデル・`styles.test.ts`）に自動テストがある

---

## Wave 3 設計判断（2026-12-30 合意済み・D100）

以下の 4 点はすべて推奨案で合意し、`docs/decisions.md`（D100）へ記録済み：

1. **俯瞰ダッシュボードと相関図の画面配置**：左ナビバー（9 画面・`⌘1〜⌘9`）を増やさず、フロー画面の表示切替を **`グラフ｜プロット｜俯瞰`** の 3 択に、設定DB画面の表示切替を **`一覧・フォーム｜相関図`** の 2 択に拡張する（コマンドパレット `⌘K` からも直接起動可能）。
2. **相関図ノード位置の永続化**：既存の `layout.json` に後方互換の任意キー **`relation`** を追加し、フロー図と同じ仕組み（整数座標・ソート済みキー・壊れたファイルの上書き防止）で保存する。
3. **ルート別変数推移グラフの算出と描画方式**：コアの `route`/`playthrough` 実行器を流用して状態上限つきで最短到達経路上の `@設定` 履歴を算出し、UI は外部チャートライブラリを追加せず **`tokens.css` 準拠のインライン SVG ＋ 変化一覧表** で描画する。
4. **相関図エッジの既定範囲**：既定で **`relationship` エントリ（実線）＋ キャラ間の `ref<character>` 参照（点線）** を表示し、ツールバーから **同一シーン共演数（点線）** の重ね表示および関係種別（`kind`）絞り込みを切り替えられるようにする。

---

## Wave 4 詳細仕様（実制作・外部連携・別ウィンドウ：`T5-15`〜`T5-17`・D101）

Wave 4 では収録・ローカライズの実制作機能（T5-15）、外部 AI エージェント連携の MCP サーバーと設定項目出自記録 CLI（T5-16）、および AI ワークベンチの別ウィンドウ切り出し（T5-17）を実装し、フェーズ5（Wave 0〜4）を完結させる。

### T5-15 実制作機能：行コメント・多言語翻訳・収録ボイス再生・台本絞り込み（`[11]` / X9・N7）

**目的**：行ID（`^xxxx`）の永続性を活かし、`.scn` 本体を汚さずに演出・収録メモや多言語翻訳をテキスト正本で管理し、収録済みボイス音声の試聴再生と現場向け台本絞り込み・キャラ別分割出力までを一貫して行えるようにする。

**設計**
1. **行IDベース行コメント（`crates/scn-core/src/comments.rs`、`notes/comments.yaml`）**
   - 置き場所：`notes/comments.yaml`（YAML マップ：行ID → `{ text, kind?, updated_at? }`。`kind` は任意の短い分類、例：`演出`・`収録`・`メモ`）。存在しない場合は空として扱う。
   - コア API：`read_comments(root)`・`write_comment(root, line_id, text, kind)`（空文字指定時はその行IDのエントリを削除）・`remove_comment(root, line_id)`。書き込み時は必ずパス境界検証（`ensure_inside_root`）・ソート済みキー・アトミック書き換え（`write_source`）を行い、壊れた YAML がある場合は通知なしに上書きせずエラーを返す。
   - UI：本文エディタの行マーク（コメント有無の視覚表示）＋右パネル「このシーン」内の「行メモ・翻訳・ボイス」セクション（カーソル行または選択行の行IDに対してコメント閲覧・編集・削除。行ID未付与の未保存行では「保存して行IDを付けてからメモを追加」と案内）。
2. **多言語翻訳（`crates/scn-core/src/i18n.rs`、`i18n/<lang>.yaml`）**
   - 置き場所：`i18n/<lang>.yaml`（`<lang>` は `^[A-Za-z0-9][A-Za-z0-9_-]{0,31}$` に厳密検証、例：`en`・`zh-CN`・`ko`）。フラットな YAML マップ（行ID → 訳文文字列。`text` と `source_hash?` あるいはシンプルに `line_id: "訳文"` の文字列マップ。可読性・手編集のしやすさを最優先し、文字列値に加えて将来の `{ text, source_hash }` 形式も読み込み互換とする）。
   - コア API：`list_languages(root)`・`read_translations(root, lang)`・`set_translation(root, lang, line_id, text)`・`translation_status(project, ir, root, lang)`（対象行総数・翻訳済み件数・未翻訳件数・本文に無い孤立行ID件数・シーン別進捗）。
   - 通読テキスト出力への連動：`scn export text --lang <lang>`（および `plaintext::render_route_with_translations`）で、訳文のある台詞・地の文を訳文へ差し替えた通読テキストを出力可能にする。
   - UI：エディタ右パネルの「行メモ・翻訳・ボイス」セクションで言語の選択／新規追加・進捗率表示・カーソル行の原文と訳文の並置編集を提供する。
3. **収録済みボイス解決＆プレビュー再生（`crates/scn-core/src/voice.rs`・`preview.rs`）**
   - 解決規則（`resolve_voice_file(root, project, speaker_id, line_id)`）：
     1. `assets/catalog.yaml` に `voice` セクション（または明示登録）があればそちらを優先し `assets::asset_file_in_root` で安全検証。
     2. 既定の規約パス：`assets/voice/<speaker_id>_<line_id>.{wav,ogg,mp3,m4a,flac}`、続いて `assets/voice/<speaker_id>/<speaker_id>_<line_id>.{wav,ogg,mp3,m4a,flac}` を順に探索し、すべて `assets/` 配下の通常ファイル（シンボリックリンク脱出拒否・音声拡張子検証）であることを保証して絶対パスを返す。
   - `preview::PreviewAssets` に `voices: BTreeMap<String, String>`（`"<speaker_id>_<line_id>" -> 実ファイル絶対パス`）を追加し、ADV プレビューで台詞表示時に収録済みボイスが存在すれば自動再生・停止（既存の音量・ミュート設定に追従）できるようにする。
   - エディタ右パネル（カーソル行が台詞のとき）および出力画面「収録の台本」のプレビュー行に、ボイスファイルが実在するとき「▶ 試聴」再生ボタンを表示する。
4. **台本書き出しのキャラ別・再収録候補絞り込み＆分割出力（`crates/scn-core/src/script.rs`・`scn-cli`・`ExportScreen.tsx`）**
   - `ScriptRow` に `speaker_id: String`（正規話者ID、既存 `character` 表示名と併用）と `retake_kind: Option<RetakeKind>`（`Changed` / `Added`）を追加（既存の CSV/XLSX 7 列レイアウトとスナップショットは 100% 維持）。
   - `ScriptFilter { characters: Vec<String>, retakes_only: bool, with_comments: bool }` と `apply_script_filter(sheet, filter, comments)` を追加：
     - `characters` が非空なら話者 ID または表示名一致行のみに絞り込む（大文字小文字／前後空白・未登録話者にも配慮）。
     - `retakes_only` が `true` なら再収録候補（`Changed`）および基準後追加（`Added`）の行のみに絞り込む（基準ファイルが無い場合は明示エラー／案内）。
     - `with_comments` が `true` なら `notes/comments.yaml` の該当行メモを備考列へ追記する。
   - 分割出力：`write_script_split_by_character(root, sheet, format)` でキャラごとのファイル（`export/script_<安全なキャラID>.csv` または `.xlsx`）を一括出力。
   - CLI：`scn export script [project] [--character <ID|名前>]... [--retakes-only] [--split-by-character] [--with-comments]`。
   - アプリ「出力 → 収録の台本」右パネル：キャラクター複数選択チェック・再収録候補のみチェック・行コメントを備考へ含めるチェック・キャラごとに別ファイル出力チェック・各行のボイス試聴ボタン。

**完了条件**
- [x] `notes/comments.yaml`・`i18n/<lang>.yaml` の読み書きとパス境界・壊れYAML保護が `scn-core` に実装され、テストがある
- [x] 収録済みボイス解決と ADV プレビュー・エディタ右パネル・台本プレビューでの試聴再生が動作する
- [x] 台本書き出しのキャラ絞り込み・再収録候補のみ・行コメント反映・キャラ別分割出力が CLI とアプリ双方で動作し、既存 CSV/XLSX スナップショット互換を維持する

---

### T5-16 作品専用 MCP サーバー（`scn mcp`）＋ `scn provenance --record`（`[12]` / X5・Y7）

**目的**：Claude Code・Codex CLI・AGY CLI 等の外部 AI エージェントが、`scn-core` の逆引き・影響範囲スキャン・段階2検証・設定DB安全更新・行ID付与・出自記録を構造化ツールとして直接呼び出せるようにする。

**設計**
1. **作品専用 MCP サーバー（`crates/scn-core/src/mcp.rs`・`scn-cli` の `scn mcp [project] [--read-only]`）**
   - 外部の重い MCP クレートを追加せず、stdio 上の改行区切り JSON-RPC 2.0（および `Content-Length` フレーミング両対応または MCP stdio 標準の newline-delimited JSON）で MCP プロトコル（`2025-03-26` / `2024-11-05` 互換）を自己完結実装する。
   - 対応メソッド：`initialize`・`notifications/initialized`・`ping`・`tools/list`・`tools/call`・`resources/list`・`resources/read`。
   - **公開ツール（全 13 本）**：
     - 読み取り系（9 本）：
       1. `project_summary`：作品名・章・シーン・キャラ・変数・診断件数サマリ
       2. `check`：`stage: 1 | 2`（段階1診断、または段階2自動巡回＋表記検査＋エンディング到達条件）
       3. `entry_usage`：設定DBエントリ（`path`）の逆引き（登場シーン・台詞数・参照・紐づく変数）
       4. `entry_impact_scope`：設定DBエントリの影響範囲スキャン（登場・言及シーン・あらすじ・関連エントリ・変数）
       5. `project_overview`：俯瞰ダッシュボード（出番マトリクス・伏線タイムライン・ルート別変数推移）
       6. `relation_graph`：キャラクター相関図データ
       7. `list_entries`：設定DBの型一覧とエントリ一覧（任意の `type_id` 絞り込み）
       8. `read_entry`：指定設定DBエントリ（`path`）の構造化項目・本文・生テキスト
       9. `search_story`：本文横断検索（文字列クエリ・`body_only` 選択）
     - 安全更新系（4 本、`--read-only` 起動時は明示エラーで拒否）：
       10. `set_entry_field`：既存 `Workspace::set_entry_field` を通じた設定DB項目の安全更新（`seen` 競合検査・YAML 健全性確認・任意の出自記録つき）
       11. `create_entry`：既存 `Workspace::create_entry` を通じた設定DBエントリ新規作成
       12. `assign_line_ids`：`scn fmt` と同じ行ID付与（任意の `provenance_task` / `provenance_model` 指定で出自同時記録）
       13. `record_provenance`：指定ファイル・項目（または行ID）の出自を `ai/provenance.jsonl` へ追記
   - リソース（`resources/list`・`resources/read`）：`scn://project/summary`・`scn://project/concept`・`scn://project/style`・`scn://project/variables` 等を読み取り専用で公開。
   - すべてのツール呼び出しは最新ディスク状態から安全に読み込み（パス脱出・壊れた設定の保護あり）、書き込み後は即座に検証結果を返す。
2. **外部エージェント向け項目出自記録 CLI（`scn provenance --record`、Y7）**
   - `scn provenance [project] --record <FILE> --key <KEY>... --origin <ai|ai-edited|human> --task <TASK> --model <MODEL>` を追加（`#body` 指定でフロントマター後ろの本文も記録可、`--key` は複数指定可）。
   - `FILE` は作品フォルダ内の正規相対パス（`concept.md` または `bible/entries/<型>/<ID>.md`）であることを検証し、`provenance::append_provenance` で安全に追記する。
   - `docs/guide/scn.md` に `scn mcp` と `scn provenance --record`（および `scn export script` / `scn export text` の新オプション）を漏れなく追記し、`guide_covers_every_command_and_option` テストと `scn format-doc`（`SCN.md` 生成）を最新化する（※ `templates/CLAUDE.md` は `samples/houkago/CLAUDE.template.md` 整合テストがあるため変更しない）。

**完了条件**
- [x] `scn mcp` が stdio 上で MCP ハンドシェイク・ツール一覧・読み取り／安全更新ツール・`--read-only` 拒否・リソース読み取りを正しく処理し、自動結合テストがある
- [x] `scn provenance --record` で設定DB／企画書項目の出自を安全に追記でき、`scn provenance` の一覧・CSV・JSON へ反映される
- [x] `docs/guide/scn.md` が全新規コマンド・オプションを網羅し `guide_covers_every_command_and_option` が通る

---

### T5-17 AI パネルの別ウィンドウ切り出し（`AI-4`）

**目的**：マルチモニターや広い画面で、本文・設定DB・プロットをメインウィンドウに表示したまま、独立ウィンドウの 2 カラム AI ワークベンチを並べて快適に共作できるようにする。

**設計**
1. **Tauri マルチウィンドウ管理（`app/src-tauri/src/{state,export,lib}.rs`）**
   - `state.rs` に `pub const AI_WINDOW: &str = "ai";` と `ai_context: Mutex<Option<Value>>`（メイン画面の最新コンテキスト：現在画面・作品ルート・シーンID・設定DBエントリパス・ルート名・バージョン番号等）を追加。
   - `lib.rs` の `.on_window_event` で `AI_WINDOW` 破棄時にメインウィンドウへ `ai-window-closed` を通知、メインウィンドウ破棄時は既存の `exit(0)` で全別ウィンドウごと終了。
   - 新規 Tauri コマンド：
     - `open_ai_window(context)`：すでに `ai` ウィンドウがあればフォーカス＋`ai-context-sync` イベント送信、無ければ `WebviewWindowBuilder::new(&app, AI_WINDOW, ...)` で独立ウィンドウ（`1040×760`、最小 `720×520`、タイトル「AI ワークスペース — scn-studio」）を作成。
     - `take_ai_context()`：別ウィンドウ起動時に預けた最新コンテキストを取得。
     - `sync_ai_context(context)`：メインウィンドウから別ウィンドウへ現在対象（シーン・エントリ・ルート・更新バージョン）を同期。
     - `notify_ai_window_mutation(event)`：別ウィンドウ側で設定DB・本文・アイデア・あらすじ・出自を更新したときにメインウィンドウへ `ai-window-mutated` を送り、メイン側が即座に再読込・画面反映する（また「本文で開く」「設定DBで開く」「プロットで開く」のナビゲーション要求 `ai-window-navigate` もメインウィンドウへ送ってフォーカスさせる）。
2. **フロントエンド（`app/src/ai/AiWindow.tsx`・`main.tsx`・`App.tsx`・`PanelLayoutContext.tsx`）**
   - `main.tsx`：`isPreviewWindow()` と同様に `isAiWindow()`（ウィンドウラベル `"ai"`）で `<AiWindow />` を描画。
   - `AiWindow.tsx`：既存の `useAiConnections`・`useAiWorkflow`・`useAiAdapters`・`useCharacterDevStore`・`AiScreen` をそのまま再利用し、上部にスリムな同期バー（作品タイトル・「メイン画面に連動」トグル［既定オン］・現在の追従対象表示・「メインへ戻す（閉じる）」ボタン）を配置。テーマ切替も `storage` イベントで即時追従。
   - 起動導線：右パネルヘッダ（`<PanelWidthBar />`）および `AiScreen` ヘッダに「別ウィンドウで開く」ボタンを追加し、コマンドパレット `⌘K` にも「AI ワークスペースを別ウィンドウで開く」を追加。作品切替・作品を閉じたときは別ウィンドウも同期更新（作品なし時は待機表示へ切替）。

**完了条件**
- [x] 右パネルヘッダ・AI 画面・`⌘K` から独立した AI ワークベンチウィンドウを開閉でき、テーマ変更にも追従する
- [x] メインウィンドウのシーン／エントリ／ルート選択が別ウィンドウへ連動し、別ウィンドウでの AI 採用・Undo・設定変更・ナビゲーションがメインウィンドウへ安全に同期される
- [x] 同期ペイロード変換・対象連動ロジック・ウィンドウ状態管理のユニットテストと `styles.test.ts` が通る

---

## Wave 4 設計判断（2026-12-30 合意済み・D101）

以下の 4 点はすべて推奨案で合意し、`docs/decisions.md`（D101）へ記録済み：

1. **行コメント・多言語翻訳・収録ボイスの配置規約（T5-15）**：`.scn` 本体は汚さず、行コメントは `notes/comments.yaml`、多言語翻訳は `i18n/<lang>.yaml`、収録済みボイスは `assets/catalog.yaml` 明示登録または `assets/voice/<キャラID>_<行ID>.*`（サブフォルダ含む）を自動解決する。
2. **台本書き出しの絞り込み・分割出力（T5-15）**：キャラ複数選択・再収録候補のみ・行コメント備考反映・キャラ別ファイル分割出力（`export/script_<キャラID>.csv/.xlsx`）を `scn-core`・CLI・アプリ出力画面のすべてで提供する。
3. **作品専用 MCP サーバーと項目出自記録 CLI（T5-16）**：外部の重い MCP クレートを追加せず stdio JSON-RPC 2.0 MCP を自己完結実装し、読み取り系 9 ツール＋安全更新系 4 ツール（`--read-only` で読み取り専用化可）を公開する。`scn provenance --record` で設定DB・企画書項目の出自を追記できるようにし、`docs/guide/scn.md`（`SCN.md`）へ反映する。
4. **AI パネルの別ウィンドウ切り出し（T5-17）**：`PREVIEW_WINDOW` と同じマルチウィンドウ機構で独立ウィンドウ `ai`（`AiWindow.tsx`）を開き、2 カラム統合 AI ワークベンチをメイン画面の選択対象と双方向同期させる。
