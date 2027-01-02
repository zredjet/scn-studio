# フェーズ8 作業計画：開発生産性・テスト速度・保守性の構造刷新（おすすめ1〜3 全対応）

フェーズ8では、`/tri-idea`（3者発散＋匿名壁打ち）、リポジトリ実測（188非マージコミットの共変更分析、`scripts/check-all` 工程別計測、`crates/scn-core`・`app/src-tauri` の依存／ロック解析）、および**計画段階 `/tri-review`（Gemini・Codex・Claude 3者並列）の全指摘反映**に基づき、長期開発で蓄積した技術負債を機能開発を止めず安全に解消・再発防止する構造へ刷新する（D107）。

---

## 現状の計測ベースライン（2027-01-02 実測・計画レビュー補正済み）

| 項目 | 実測値 | 主な問題 |
|---|---|---|
| `scripts/check-all` 相当（初回差分ビルド込み） | **69.69 秒** | Rust テスト計 66.07 秒（94.8%）：`scn-core` 31.18 秒（実行 23.29 秒）、`scn-cli` 14.81 秒、`scn-lsp` 13.58 秒（実行 2.66 秒：500ms 待機ループ）、`scn-app` 6.50 秒。フロント計は **2.56 秒**（lint 0.34 秒・typecheck 0.91 秒・test 1.31 秒） |
| 変更局所性（直近 40 コミット） | **Rust のみ 45% / FE のみ 35% / 両方 5% / 文書 15%** | 80% のコミットが片側のみの変更なのに、毎回全量直列検査・CI 単一ジョブを実行 |
| コア内共変更（直近 40 コミット） | コア変更 11 件中 **`ai/` ↔ `workspace.rs` 共変更 7 件**、`ai/` 単独 2 件 | AI 採用・書き込みが `workspace.rs`（8,632 行・`impl Workspace` 98 メソッド）へ集中 |
| Tauri IPC 層（`app/src-tauri/src`、19 ファイル） | **188 コマンド**、13 `Mutex`（移管対象 12＋`watcher` 1）、`locked(&state.*)` 等ロック取得 233 箇所、`refuse_*during_auto` 3 種計 61 呼出＋`refuse_during_batch` 5 呼出、`expected_session_id` 対応 56 本／未対応 132 本、`json!()` 174 箇所、`Result<Response` 154 コマンド、**テスト 7 件** | 規約・ロック順・ガードの手書き徹底に依存し、レビュー毎に境界・並行バグが頻発 |
| フロントエンド境界とテスト | `types.ts` 3,896 行・`api.ts` 2,788 行が手書き同期。`app/test/` は純粋 `.ts` 単体テストのみ（React/IPC/複数ウィンドウ結合テスト 0 件） | Rust↔TS 契約ズレ・複数ウィンドウ同期・IME/ドラフト保護の結合検証が空白 |
| クレート依存と文書鮮度 | `scn-core` 単一 78,553 行（`ai/` 30,544 行）。`scn-lsp` は `Workspace` の 9 メソッドのみ使用なのに `reqwest`/`keyring`/`minijinja`/AI/エクスポータ全体を引き込む。`CLAUDE.md`（30KB）はフェーズ 4 表記のまま陳腐化 | コア 1 行変更で全クレート再リンク。AI エージェント向け文脈も肥大・陳腐化 |

---

## 全体ロードマップ（Wave 1〜4）

各 Wave の終わりに `/tri-review`（3者並列敵対的レビュー）→ 有効指摘の修正＋回帰テスト追加 → `./scripts/check-all` 全通過 → 10〜15 ファイル単位の論理コミットを行う。

---

### Wave 1（T8-01〜T8-03）：検査高速化・CI 並列化・逃げられない構造ゲート・自動生成ライブ地図

後続 Wave の開発速度と安全網を最初に引き上げる。

#### T8-01：変更領域選択型の高速検査（`scripts/check-fast` / `scripts/check-fast.ps1`）＆ CI 並列ジョブ化
- **機械可読ルーティング表（`scripts/check-map.json`）と `scripts/check-fast.mjs`（Node 24 標準のみ・依存ゼロ）**を新設する。
  - `git status --porcelain=v1 -z`（日本語パス・リネームを正確に読解）＋ `git diff --name-only -z`（`--base <ref>` / `--dry-run` 対応）から変更領域を判定し、最小限の検査だけを実行する。Windows での `pnpm` 起動は `process.platform === "win32"` 時に `pnpm.cmd`（または `cmd.exe /c` / `shell: true` 相当の安全起動）を明示対応する。
  - **異言語・文書埋め込み・生成文法の安全ルール（実コードの全 `include_str!` / テスト読込経路を網羅）**：
    - `crates/*/src/route.rs`・`preview.rs`・`snapshots/preview__*`・`snapshots/route__*` → Rust テスト ＋ `pnpm -C app run grammar`（未生成時）＋ `pnpm -C app test`。
    - `packages/lezer-scn/**` → `pnpm -C packages/lezer-scn build` ＋ `lezer-scn` / `vscode-scn` / `app` の型検査・テスト。
    - `app/**` のテスト実行前は `packages/lezer-scn/src/parser.ts` が未存在なら自動で `pnpm -C app run grammar` を先に実行する（新規チェックアウトでも `assist.test.ts` 等が失敗しない）。
    - `docs/spec/scn-format-v0.md` → Rust（言語コア・`scn-cli`）＋ `pnpm -C app test`（`scaffold.rs` の `include_str!` ＆ `checkscreen.test.ts` が直接読込）。
    - `docs/spec/project-files.md`・`docs/guide/scn.md` → Rust（言語/ワークスペースコア・`scn-cli`。`scaffold.rs` と `scn-cli/src/main.rs` が `include_str!`）。
    - `crates/*/tests/fixtures/**` → 当該クレート ＋ `scn-cli`（`scn-cli/tests/cli.rs` が直接参照）。
    - `samples/**`・ルート設定（`Cargo.toml` / `Cargo.lock` / `rust-toolchain.toml` / `package.json` / `pnpm-lock.yaml` / `pnpm-workspace.yaml` / `biome.json` / `**/tsconfig.json` / `scripts/*` / `arch-ratchet.toml`）・判定不能パス → **自動で全量検査へフォールバック**（選択した検査一覧と判定理由を毎回表示）。
  - `scripts/check-fast`（macOS bash）と `scripts/check-fast.ps1`（Windows PowerShell 5.1・BOM 付き UTF-8）をラッパーとして用意する。`scripts/check-all` / `scripts/check-all.ps1` には各工程の所要時間ログ出力と `node --test scripts/test/*.test.mjs` を追加する（全量検査の厳格さは一切緩めない）。
- **CI 並列化（`.github/workflows/ci.yml`）**：
  - macOS / Windows 両 OS の完全検証と PowerShell 5.1 スクリプト検証を維持しつつ並列化する：
    1. `arch-gate (ubuntu-latest, windows-latest)`：`node scripts/arch-check.mjs` ＋ `node --test scripts/test/*.test.mjs` ＋（Windows のみ）PowerShell 5.1 による `scripts/check-all.ps1`・`scripts/check-fast.ps1` の構文パース検証および `check-fast.ps1 -DryRun` 実行検証（10〜20 秒でフェイルファスト）。
    2. `frontend (macos-latest, windows-latest)`：`pnpm install --frozen-lockfile` → `pnpm run lint` → `pnpm run typecheck` → `pnpm run test`（純粋 TS テストのみ。Wave 3 の越境 DST はここに入れず別スクリプトへ分離）。
    3. `rust (macos-latest, windows-latest)`：`cargo fmt --all -- --check` → `cargo clippy --workspace --all-targets -- -D warnings` → `cargo test --workspace --lib --bins --tests --no-fail-fast`（＋Wave 2 以降は `scripts/gen-ipc-types.mjs --check`、Wave 3 以降は `cargo build -p scn-app-core --bin scn_dst_harness` ＋ `pnpm -C app run test:dst`、Wave 4 以降は `lsp_forbidden_deps` 推移依存検査）。
- **LSP テストの決定論的同期化（`crates/scn-lsp/tests/lsp.rs`）**：
  - 壁時計 30ms ドレインには頼らない（Windows CI 高負荷でフレークするため）。`scn-lsp` の通知ハンドラは `self.publish().await` 完了後に返却される性質を利用し、`Session::start` で初回診断を必ず消費したうえで、`diagnostics(file)` は対象ファイルへの最新通知を受信した直後に `tokio::task::yield_now().await`＋ノンブロッキング `try_recv()` ループで既にキュー済みの後続診断を即回収する（初回受信待ちのセーフティネット上限は 2 秒維持）。

#### T8-02：1 秒未満・純粋静的な「逃げられない構造ラチェットゲート」（`scripts/arch-check.mjs` ＋ `arch-ratchet.toml`）
- `scripts/check-all` / `scripts/check-all.ps1` / `scripts/check-fast` の**最先頭（コンパイル前・Node のみ・1 秒未満・`cargo` 呼び出し禁止）**に `node scripts/arch-check.mjs` を組み込む。
- **ハード失敗（増加禁止ラチェット：`arch-ratchet.toml`）は分割で逃げられない構造指標だけに限定する**：
  1. `raw_invoke_outside_api`：`app/src/core/api.ts` 以外での `invoke(` 呼び出し数（上限 0）
  2. `workspace_to_ai_refs`：`workspace` から `ai` 実行層への参照数（Wave 4 で 0 へ引き下げ）
  3. `workspace_pub_methods`：`impl Workspace` 全体（全ファイル横断集計で分割回避不可）の `pub` / `pub(crate)` メソッド総数（**実測 98** を上限とし増加禁止）
  4. `tauri_direct_state_locks`：`app/src-tauri/src` 内での `locked(&state.*)`・`locked(&self.state.*)`・`state.<field>.lock()`・`self.state.<field>.lock()` の合計箇所数（テストモジュール内を除く全実運用ロック 200+ 箇所を漏れなく計測。Wave 2 のスライス移行ごとに引き下げ）
  5. `tauri_appstate_raw_mutexes`：`AppState` 構造体内の生 `Mutex<` フィールド数（現在 13［移管対象 12＋`watcher` 1］。Wave 2 完了時に `watcher` のみ 1 へ引き下げ）
  6. `tauri_raw_json_macros`：`app/src-tauri/src` 内の `json!(` 箇所数（現在 174 から Wave 2 の DTO 移行で引き下げ）
  7. `tauri_raw_response_commands`：`#[tauri::command]` のうち `Response`（`tauri::ipc::Response`・import 済み `Response`・複数行シグネチャ含む）を返すコマンド数（実測ベースラインから段階引き下げ）
  8. `check_map_covers_cross_refs`：`include_str!("../...docs/...")` および TS テスト内の `../../docs/`・`../../crates/` 相対参照がすべて `scripts/check-map.json` のルールに網羅されていることの静的検査
  9. `arch_map_fresh`：構造的に安定したライブ地図（`docs/generated/arch-map.md`）の差分ゼロ一致検証（LF 統一で Windows CRLF 誤爆防止）
- **観察警告のみ（ビルドを止めない）**：巨大ファイル行数（> 1,500 行）、1 コンポーネント/フック内の `useState` 個数（> 15）。
- **Rust 実行が必要な鮮度／推移依存検査は `arch-check.mjs` に入れず別工程へ分離**：
  - Wave 2 の `scripts/gen-ipc-types.mjs --check`（`cargo test -p scn-app-core --test ts_export` 使用）→ `rust` ジョブ／`check-all` の Rust テスト直後。
  - Wave 4 の `lsp_forbidden_deps`（`cargo metadata --format-version 1` による `scn-lsp` 推移依存木での `reqwest`/`keyring`/`url`/`minijinja`/`toml_edit`/`similar` 0 件検証）→ `scripts/check-deps.mjs` として `rust` ジョブ／`check-all` で実行。
- **自己テスト**：`scripts/test/arch-check.test.mjs`・`scripts/test/check-fast.test.mjs`（`node --test`）で、違反注入・`locked(&state.*)` 検出・日本語パス／リネーム・全量フォールバックを検証する。

#### T8-03：`CLAUDE.md` スリム化・最新化 ＆ 安定した自動生成ライブ地図（`scripts/gen-arch-map.mjs` → `docs/generated/arch-map.md`）
- `scripts/gen-arch-map.mjs` が `docs/generated/arch-map.md` にコミットする内容は**構造変更時のみ変わる安定情報に限定**し、通常コミットでの不要な差分・マージ競合を防ぐ：
  - Cargo ワークスペース構成とクレート間依存表
  - Tauri コマンド一覧とガード状況（`expected_session_id` / `refuse_*during_auto` / 戻り値種別）
  - `arch-ratchet.toml` の構造ゲート項目一覧（動的な行数や現在残高はコミットせず、`node scripts/arch-check.mjs --report` の標準出力および CI サマリへ出力）
- `CLAUDE.md` を刷新する：
  - 陳腐化していた「現在はフェーズ 4 完了」表記を最新（フェーズ 7 完了・フェーズ 8 進行中）へ更新し、重複・肥大化したコマンド詳細や過去履歴を `docs/guide/scn.md`・`docs/generated/arch-map.md` 参照へ整理して、**不変の設計原則・止まって確認する場面・必須コマンド入口（`check-fast` / `check-all`）・作業規律**に凝縮する。

---

### Wave 2（T8-04〜T8-07）：`scn-app-core` 構築・`Mutex` スライス単位移行・単一コミット経路・`ts-rs` IPC 型自動生成

毎フェーズ 20〜40 件噴出する境界・並行・セッション・Undo/CAS・契約ズレ系バグを構造的に封じる。

#### T8-04：`crates/scn-app-core` 創設と `Arc<AppCore>`・二層版管理・非同期／64MB 対応実行基盤
- Cargo ワークスペースに `crates/scn-app-core` を追加する（**`tauri` 依存ゼロ**。`scn-core` と同じパニック禁止 `deny(clippy::...)` を適用）。`AppState` は `core: Arc<AppCore>` と `watcher: Mutex<Option<RecommendedWatcher>>` のみを持つ構造へ最終的に収束させる。
- **二層の単調増加リビジョン（`WorkspaceRevisions`）**：
  - `disk_revision: u64`：作品を開いた時点で 1。ディスク保存・設定DB/変数/型/企画/メモ/素材書込・外部変更取込・AI 採用書込・**全 6 種の Undo／復元コマンド**（`restore_files`, `restore_bible_files`, `restore_production_file`, `undo_created_entry`, `restore_entry_fields_from_history`, `restore_scene_summary_cache`）で必ず +1 進む（Undo でも巻き戻さないため ABA 競合を防止）。
  - `buffer_revision: u64`：`parse_buffer` / `set_buffer` で**実際にバッファ本文が変化したときのみ** +1 進む（同一本文の再解析では進めない）。
  - **保存後再解析失敗の整合保証**：ディスク永続化（`ws.save` 等）が成功した時点で即座に `disk_revision` と `CommitReceipt` を確定し、その後の `analyze_summary` 等の表示用再解析は失敗しても版確定・通知を取り消さない分離構造にする。
  - **AI 採用との整合**：単一ファイル／単一行の選択採用（提案の複数件逐次採用等）は対象ファイル／行内容の照合を主とし、`disk_revision` は作品全体の同期・Undo トークン・作品全体対象操作の CAS に用いる（1 件採用しただけで同じ回の残り提案が全拒否される事故を防ぐ）。
- **実コードの全実行パターン（同期・`async fn`＋`spawn_blocking`・64MB `with_ir`・自律反復書込・監視スレッド）に対応する入口群**：
  1. `read_session<R>(&self, expected_session_id: Option<u64>, f: impl FnOnce(&Workspace, SessionMeta) -> Result<R, String>) -> Result<R, String>`（`&Workspace` のみ公開）
  2. `edit_session<R>(&self, req: EditRequest, f: impl FnOnce(&mut Workspace, &mut LineIdGenerator) -> Result<EditOutcome<R>, String>) -> Result<CommitReceipt<R>, String>`
     - `EditRequest` に `session_id: SessionCheck`（`Required(u64)`／移行中限定 `Optional(Option<u64>)`）と `EditScope`（`Story { file }` / `AllStory` / `Settings { path }` / `Notes` / `System`）を持ち、現行の操作別排他規約（`auto` の章別拒否・`settings: true` のみ設定拒否・`branch: true` のみノート拒否・`batch` は通常保存を拒否しない）を 1 箇所で正確に強制しテストで固定する。
  3. **2 段階チケット API（`async fn`・`spawn_blocking`・64MB `with_ir`・Wave 3 DST インターリーブのすべてに対応）**：
     - `begin_long_read<S: Send + 'static>(&self, req: LongReadRequest, snapshot: impl FnOnce(&Workspace, SessionMeta) -> Result<S, String>) -> Result<(LongTicket, S), String>`
     - 呼び出し側はロック外（`spawn_blocking(...).await` や 64MB `thread::scope` 内の `with_ir`）で計算し、必要なら **64MB スレッド内のまま**（`Ir` を Windows 1MB スレッドへ返さず安全に drop するため）`commit_with_ticket(ticket, scope, commit_fn)` を呼ぶ。`commit_with_ticket` は `session_id`・排他・（指定時は）`disk_revision`／`buffer_revision` を再検証してから原子的に反映し `CommitReceipt` を返す。
     - 同期単発の長時間操作向けには、上記 2 段階を束ねた便宜関数 `long_session` も提供する。
  4. `edit_under_auto_lease(&self, lease: &AutoLease, ...)`：自律実行（`AppAutoHost`）の反復書き込み専用入口（自身の `AutoLease` を提示することで他者からの書き込みは拒否しつつ自身の逐次コミットを許可）。
  5. `apply_external_changes(&self, watched_session_id: u64, paths: &[PathBuf])`：ファイル監視スレッド専用入口（旧セッションの監視通知を入口で自動破棄し、`disk_revision` を進めて `(session_id, disk_revision, changes)` を返す）。
  6. `switch_workspace(&self, ws: Workspace) -> SwitchedWorkspace`：作品を開く処理・初期解析はロック外で行い、**旧 `watcher` を先に停止したうえで** `switch_workspace` がロック内で `(workspace, session_id+1, revisions=1, generator)` を原子的に差し替え、全進行中 AI キャンセル・全準備済みプラン＆実制作 Undo トークン一括破棄を完結させた後に、新 `session_id` を捕捉した新 `watcher` を起動する。
- **基本編集コマンドへの `expected_session_id` 伝播**：`parse_buffer`・`save_file`・`reload_file`・`keep_mine`（およびフロント `api.ts`／`useWorkspaceSession.ts`）に操作開始時セッション ID の引き渡しを追加し、作品 A→B 切替直後の遅延 `parse_buffer` による異作品バッファ汚染を根絶する。

#### T8-05：`AppState` の 12 `Mutex` をスライス単位で `scn-app-core` へ完全置換移行（Slice D 先行・新旧併存ゼロ）
「`switch_workspace` の土台を先に置く」ため **Slice D から着手**し、各スライス完了時に `AppState` から旧生フィールドを物理削除＋`arch-ratchet.toml` を引き下げる：
1. **Slice D（中核ワークスペース＆セッション＆採番・最優先）**：`workspace` ＋ `workspace_session` ＋ `generator` ＋ 新設 `disk_revision`/`buffer_revision`
   - `AppState` から 3 フィールドを消し、`app/src-tauri/src` 全 19 ファイルのアクセスを `state.core` 経由へ完全移行。旧 `watcher` 先行停止＋`workspace-changed` への `session_id`/`disk_revision` 付与もここで実装。
2. **Slice A（実行排他スライス）**：`auto` ＋ `batch`
   - 手動ロック順規約（`auto` → `batch`）を `scn-app-core` 内の単一ロック `ExecutionGate` と RAII リース（`AutoLease` / `BatchLease`）に統合。全 61 箇所の `refuse_*during_auto` と 5 箇所の `refuse_during_batch` を完全移行し、`AppState` から 2 `Mutex` を物理削除。
3. **Slice B（準備プラン＆単回 Undo トークンスライス）**：`batch_plans` ＋ `translate_batch_plans` ＋ `compare_snapshots` ＋ `production_undo_tokens`
   - **既存不変条件を厳密維持**：準備プラン／比較スナップショット 3 種は **上限 8 件**（`clear_all_prepared` でクリア）、`production_undo_tokens` は **上限 16 件**（AI 設定変更時の `clear_all_prepared` では保持し、`switch_workspace` の `clear_production_undo_tokens` でのみ破棄）を `scn-app-core::PreparedStore` へ移管し、`AppState` から 4 `Mutex` を物理削除。
4. **Slice C（実行制御＆別ウィンドウ連携スライス）**：`ai_cancel` ＋ `ai_settings_lock` ＋ `ai_context` ＋ `preview_request`
   - `scn-app-core::RuntimeControl` へ移管し、`switch_workspace` / `on_window_closed` のクリーンアップを統合、`AppState` から 4 `Mutex` を物理削除（`AppState` の生 `Mutex` は `watcher` 1 個のみへ収束）。
- **Tauri 非起動の集中単体テスト（`crates/scn-app-core/tests/`）**：期限切れセッション拒否、`parse_buffer` 遅延旧セッション拒否、`auto`/`batch` 排他表の全パターン検証、ABA Undo の `disk_revision` 単調増加、保存成功後・再解析失敗時の版確定、`begin_long_read`→競合→`commit_with_ticket` 拒否、`PreparedStore` の 8/16 上限と `clear_all_prepared` 非破棄不変条件を 30 件以上追加する。

#### T8-06：Rust を正とする IPC DTO 型自動生成（`ts-rs` v12）＋ 実 JSON 契約テスト
- **Orphan Rule と `scn-lsp` 軽量化の両立**：
  - `ts-rs = { version = "12", features = ["serde-json-impl"] }` をワークスペース依存に追加する。
  - `scn-core`（Wave 4 後の `scn-lang` / `scn-workspace` / `scn-ai`）側には **optional feature `ts-export`（既定 OFF）** としてのみ導入し、`scn-lsp`・`scn-cli`・通常リリースビルドへ `ts-rs` プロシージャマクロを一切混入させない。
  - `crates/scn-app-core`（テスト／型生成ターゲットで `ts-export` 有効化）に境界 DTO モジュール `src/dto/` を定義する（`CommitReceiptDto`, `SessionMetaDto`, `ReviewSummaryDto`, `StaticScenesReportDto`, `StorySkeletonAdoptPreviewDto`, `ProductionUndoDto`, `TranslationStatusDto`, `BatchPlanDto`, `ComparePreparedDto`, `HistoryListDto` 等）。
- **JS/TS 厳格整合（4 つの地雷対策）**：
  1. `u64` / `usize` 等の整数フィールドは `#[ts(type = "number")]`（または `ts_rs::Config::with_large_int("number")`）で統一し、`2^53` 安全整数範囲を契約テストで検証する。
  2. `scripts/gen-ipc-types.mjs` は一時ディレクトリへ `cargo test -p scn-app-core --features ts-export --test ts_export` で書き出した後、①相対 import へ `.ts` 拡張子付与、②`import type`（`verbatimModuleSyntax` 準拠）統一、③バレル `app/src/core/generated/index.ts` 生成、④`pnpm exec biome check --write` で整形、の順に処理し、`--check` モードで既存 `app/src/core/generated/` との差分ゼロを検査する（Rust ジョブ／`check-all` で実行し、<1 秒の `arch-check.mjs` からは呼ばない）。
  3. 平坦な DTO を返す Tauri コマンドを `serde_json::json!()` ＋ `Response` から型付き DTO 返却へ順次切り替え、`arch-ratchet.toml` の `tauri_raw_json_macros`・`tauri_raw_response_commands` を引き下げる。`app/src/core/types.ts` は生成型を再エクスポートして既存フロント呼び出しと 100% 互換を維持する。
  4. **実 JSON 契約テスト（`app/test/ipc-contract.test.ts`）**：Rust 側で実直列化した JSON フィクスチャ（`null`・optional・tagged enum `kind`・境界数値）を TS 側で読み込み、生成型・パーサとの完全一致を検証する。

#### T8-07：Wave 2 品質レビュー（`/tri-review`）・回帰テスト追加・`scripts/check-all` 検証
- Batch A（`crates/scn-app-core` ＋ `ts-rs` DTO ＆契約テスト）、Batch B（`app/src-tauri` 全スライス移行 ＋ フロント接続）に分けて `/tri-review` を実施し、全有効指摘を修正＋回帰テスト追加後、`./scripts/check-all` を通して論理コミットする。

---

### Wave 3（T8-08〜T8-11）：スキーマ駆動・実コード越境インターリーブ検証基盤（おすすめ 2）

「Tauri 境界（7 件）＋ フロント状態遷移／複数ウィンドウ／IME・ドラフト保護（0 件）」のテスト空白を、本物の Rust＋本物の TS コードで埋める。

#### T8-08：ヘッドレス実コード検証ハーネス（`crates/scn-app-core/src/bin/scn_dst_harness.rs`）
- Tauri GUI を一切起動せず、**本物の `scn_app_core::AppCore`＋本物の `Workspace`＋本物の `LineIdGenerator`＋本物の二層リビジョン CAS/Undo** を標準入出力（JSON-lines）で駆動する専用バイナリを作成する（差し替えは仮想時計・決定論的 ID・模擬 AI 結果・模擬外部ディスク変更のみ）。
- 2 段階 `begin_long_read` / `commit_with_ticket` とプラン作成／消費を独立アクションとして公開し、計算途中への割り込みをハーネス外から自由に注入可能にする。`list_actions` メタコマンドで契約スキーマ（アクション名・`session_id` 要否・変更種別）を返せるようにする。

#### T8-09：Rust 側・幅優先小範囲全数探索 ＋ `#[cfg(test)]` 過去バグ 10 件検出ゲート
- **実行時間予算と高速化設計（Windows NTFS 爆発防止）**：
  - 最小作品（1 章数行）＋単一作業ディレクトリの高速リセット（または状態差分再生）を用い、状態等価キーは `(clean/dirty/conflicted, 論理本文ハッシュ, ディスクハッシュ, 相対 session_id 差, 相対 revision 差, 排他状態, 保留中ロングチケット集合, 準備済みプラン数)` へ正規化して強プルーニングする。
  - 先行計測のうえ深さ（既定深さ 4、10〜12 操作：`edit_buffer`, `save`, `external_change`, `undo_restore`, `switch_project`, `begin_auto`, `finish_auto`, `begin_batch`, `finish_batch`, `begin_ai_draft`, `commit_ai_draft`, `ai_window_stale_write`, `create_plan`, `consume_plan` 等、不具合ごとに必要な最短操作列を表に固定）を調整し、**総実行時間 macOS ≤ 3 秒・Windows ≤ 15 秒**を完了条件とする。
- **状態別の正確な普遍不変条件（正常な未保存編集・競合を誤検出しない）**：
  1. **状態別テキスト正本整合**：`clean` 時はメモリ == ディスク再解析結果、`dirty` 時は未保存編集が保持され `buffer_revision` が対応、`conflicted` 時はユーザー編集とディスク基準値が無断上書きされず両方保持される。
  2. **行 ID 不変性**：保存・AI 下書き・復元で既存人間行の行 ID が変化・消失しない。
  3. **セッション隔離**：旧セッション ID の要求（`parse_buffer` 含む）および遅延完了チケットが現行セッションへ副作用ゼロ。
  4. **排他フェンス**：自律／バッチ実行中の禁止書き込みが部分状態を残さず拒否される（バッチ中の通常保存は正常通過）。
  5. **単調版 CAS ＆ Undo 整合**：Undo しても `disk_revision` が単調増加し、旧版前提の遅延チケット・二重消費 Undo トークン・切替前プランが確実に拒否される。
  6. **`CommitReceipt` 完全性**：永続化成功時は必ず `disk_revision` 進行と変更ファイル一覧を返す。
- **過去バグ 10 件の検出能力証明ゲート（`crates/scn-app-core/src/dst_fault_gate.rs`、`#[cfg(test)]` 単体モジュール）**：
  - `tests/` 統合テストではなくクレート内 `#[cfg(test)]` モジュールに置くことで、**本番ビルドへの混入ゼロ・`feature` 二重コンパイルゼロ・通常の `cargo test --workspace` で毎回自動実行**を実現する。
  - フェーズ 6〜7 で実発した 10 種の欠陥（①セッション検証スキップ、②`AI_WINDOW` 未保存バッファ上書き、③ABA Undo 版巻き戻し、④自律実行中書き込み素通り、⑤バッチ×自律同時許可、⑥単回 Undo トークン二重消費、⑦作品切替後プラン再利用、⑧`CommitReceipt` 変更通知欠落、⑨`commit_with_ticket` 版検証スキップ、⑩外部変更後の非 CAS 上書き）を個別に注入し、各欠陥は最初の反例発見で即 `break` する高速探索で **10 件中 8 件以上（最低基準 5 件以上）の機械検出を毎回証明**する。

#### T8-10：TS 側本番 IME／同期状態遷移の純粋抽出 ＋ 独立スクリプト `test:dst` による Rust↔TS 越境検証
- **本番ロジックの純粋 `.ts` 抽出（二重実装ゼロ）**：
  - [app/src/editor/Editor.tsx](file:///Users/redjet/aruma/repos/zredjet/scn-studio/app/src/editor/Editor.tsx)（IME 変換中の置換保留キュー＆置換直前本文一致検査）と `editor/flags.ts`、[app/src/App.tsx](file:///Users/redjet/aruma/repos/zredjet/scn-studio/app/src/App.tsx)（`whenIdle` / `afterComposition` キュー）、[app/src/app/helpers.ts](file:///Users/redjet/aruma/repos/zredjet/scn-studio/app/src/app/helpers.ts)（`applyWorkspaceChanges`）、[app/src/app/useWorkspaceSession.ts](file:///Users/redjet/aruma/repos/zredjet/scn-studio/app/src/app/useWorkspaceSession.ts)、[app/src/ai/AiWindow.tsx](file:///Users/redjet/aruma/repos/zredjet/scn-studio/app/src/ai/AiWindow.tsx)（`Win B` 同期）、[app/src/ai/useAiCompare.ts](file:///Users/redjet/aruma/repos/zredjet/scn-studio/app/src/ai/useAiCompare.ts) から、IME 保留・ドラフト保護・版飛び再同期・遅延 AI 応答破棄の状態遷移を純粋 `.ts` モジュール（`app/src/app/workspaceSyncReducer.ts` 等）へ抽出し、実コンポーネント／フックから直接呼び出す。
- **独立スクリプト `test:dst`（CI `frontend` ジョブを壊さない）**：
  - 越境テストは `app/test/` の外に独立配置（`app/test-dst/cross-runtime.test.ts`）し、`app/package.json` に `"test:dst": "node --test --test-reporter=spec \"test-dst/**/*.test.ts\""` を新設する。
  - `scripts/check-all` / `scripts/check-all.ps1` および CI の `rust` ジョブでは `cargo build -p scn-app-core --bin scn_dst_harness` の直後に `pnpm -C app run test:dst` を実行する（バイナリ不在ならスキップせず即失敗。Windows の `.exe` 解決・stdin 終了・タイムアウト付きプロセス回収を明示実装）。
  - 仮想 IPC スケジューラが本物の Rust `scn_dst_harness` と 2 つの実 TS 状態インスタンス（`Win A`［メイン］＋ `Win B`［別ウィンドウ］、各々 `composing: boolean` と未保存ドラフト保持）を繋ぎ、応答遅延・到着順逆転・片方ウィンドウ通知遅延・IME 変換中更新・作品切替直後の遅延 AI 応答・版飛びを注入して不変条件を検証する。

#### T8-11：Wave 3 品質レビュー（`/tri-review`）・回帰テスト追加・`scripts/check-all` 検証

---

### Wave 4（T8-12〜T8-16）：事前依存解消 → 4 粗粒度クレート分割・`scn-lsp` 依存解放・ファサード撤廃

#### 確定依存 DAG（循環依存ゼロ・`scn-ai` と `scn-ext` は完全並列）

```text
               crates/scn-lang     （重い依存ゼロ：reqwest/keyring/url/minijinja/toml_edit/similar/ts-rs 既定なし）
              /       |       \
             v        v        \
       scn-lsp   scn-workspace  (toml_edit, similar, scaffold/templates。ai/ext 依存ゼロ)
                   /        \
                  v          v
               scn-ai      scn-ext  (minijinja のみ。reqwest/keyring/url/scn-ai ゼロ)
                  \          /
                   v        v
          scn-app-core / scn-cli / app/src-tauri (scn-app)
```

#### T8-12：クレート移動前の `scn-core` 内部依存解消（DAG 機械検証付き）
いきなりファイルを移さず、まず単一クレート `scn-core` の内部で境界違反を 0 にする：
1. **`AiTaskDef`（純粋 YAML 定義）と `AiTask`（実行時 4 フィールド付き）の分離**：`Project.ai_tasks` を `Vec<AiTaskDef>` に切り替え、`project.rs` から `ai/{plot,develop,impact,production}` への依存を完全切断。
2. **`ideas` ↔ `flowedit` の整理**：`flowedit` は `ast`/`project`/`syntax` のみに依存するため `scn-lang` 所属とし、`ideas.rs:30` の `foreshadow.yaml` 参照だけ最小定数（または `scn-workspace` 側の昇格処理）へ分離して `scaffold` 依存を切る。
3. **`ai/` 内の「純粋データ／テキスト編集／影響範囲」と「LLM 実行／スキーマ／キャッシュ」の分離**：
   - `workspace.rs` と `mcp.rs` が参照する全純粋型・純粋関数（`Proposal`, `apply_proposals`, `project_blocks`, `FieldProposal`, `FieldDiffItem`, `ConceptDraft`, `EntriesDraft`, `EntryDraft`, `BranchProposal`, `SkeletonScene`, `IdeaCandidate`, `draft_into_scene`, `is_stub`, `is_scene_id`, `scene_range`, `set_meta_line`, `line_ids_in`, `with_line_ids`, `scene_checks`, `skeleton_scene_text`, `skeleton_targets`, `plan_concept_write`, `plan_entry_write`, `plan_concept_proposals`, `plan_entry_proposals`, `new_entry_text`, `diff_entry_texts`, `character_overlap`, `w406_halfwidth_replacement`, `has_disallowed_control`, `compute_impact_scope`, `ImpactSources` / `read_impact_sources`［`SummaryCache`/`ProductionSnapshot` を引き込まない最小ソース読込］）を `ai/` の LLM 層（`client`, `repair`, `run`, `context`, `cache`, `connection`）から独立モジュールへ分離する。
4. **微小逆依存と `pub(crate)` 境界の整理**：
   - `script::csv_table` → `csv` モジュール（`scn-lang` 予定）。
   - `rename.rs` が参照する `renpy::{RENPY_PROFILE, read_profile}` の設定データ構造とパーサを `scn-lang` 側の軽量モジュール（`export_profile`）へ移す。
   - `ProjectBuffers`（`scn-lsp` が使う全 9 メソッド：`open`, `root`, `project`, `text`, `relative`, `set_buffer`, `external_change`, `external_changes`, `reload_from_disk`）を独立型として切り出し、`Workspace` が内部フィールドとして包含・委譲する構成にする（二重実装ゼロ）。
   - クレート横断で必要になる内部 API（`line`, `sema`, `without_bom`, `ensure_inside_root`, `falls_through`, `missing_refs`, `FORESHADOW_PAYOFF`, `VoiceIndex`, `anonymous_stem`, `line_id::insert`, `validate_field_key`, `is_relationship_type`, `set_entry_field_as_agent` 等）を `#[doc(hidden)] pub mod internal` に整理し、許可外クレートからの利用を `arch-check.mjs` で監視する。
5. **機械 DAG 検証**：モジュール依存グラフを解析し、4 クレート予定配置に 1 本も逆辺・循環が無いことを確認してから T8-13 へ進む。

#### T8-13：`crates/scn-lang` 抽出 ＆ `crates/scn-lsp` の重い依存からの完全解放
- `crates/scn-lang` へ移動：`ast`, `diag`, `line`, `inline`, `expr`, `syntax`, `sema`, `ir`, `index`, `check`, `graph`, `route`, `playthrough`, `wording`, `assist`, `complete`, `navigate`, `rename`, `search`, `layout`, `line_id`, `preview`, `overview`, `relations`, `bible`, `vardecl`, `typedef`, `assets`, `ideas`, `synopsis`, `concept`, `comments`, `i18n`, `voice`, `provenance`, `review`, `project`, `flowedit`, `csv`, `ai_task`, `export_profile`, `project_buffers`（`ProjectBuffers`）。※`scaffold` と `templates/` は意図的に含めない（プロンプト・ガイド編集で `scn-lang`/`scn-lsp` を再ビルドさせないため）。
- **`crates/scn-lsp` の依存を `scn-lang` のみに変更**し、`scripts/check-deps.mjs`（`cargo metadata` 推移依存木検査）で `reqwest`/`keyring`/`url`/`minijinja`/`toml_edit`/`similar` 0 件を恒久強制する。
- 純粋言語系テスト＋fixture＋スナップショット（`preview__*.snap`, `route__*.snap` 含む）＋`benches/analyze.rs` を `crates/scn-lang/` へ移管し（`autotests = false`・スナップショット命名マクロ・`every_test_file_is_registered` 維持、スナップショット本文無変更）、**同一コミット内で** `.gitattributes`（CRLF 例外 `ok_crlf.scn`・`fmt/*`）、`app/test/preview.test.ts`、`app/test/route.test.ts`、`crates/scn-cli/tests/cli.rs`、`app/src-tauri/src/lib.rs:347` の参照パスを同期する。

#### T8-14：`crates/scn-workspace` 抽出 ＆ `workspace.rs` の責務別解体
- `crates/scn-workspace`（依存：`scn-lang`, `similar`, `toml_edit` のみ。`scn-ai` 依存 0）を新設し、以下を収容する：
  - `workspace/`（8,632 行単一ファイルを責務別に解体：`mod.rs`, `story.rs`, `bible.rs`, `production.rs`, `ai_adopt.rs`, `io.rs`）
  - `scaffold` ＋ `templates/`、`merge`, `history`, `gitops`, `projectedit`、および T8-12 で切り出した純粋編集・提案適用・影響範囲モジュール群。
- `Workspace` 依存の結合テスト（`workspace`, `merge`, `flowedit` の書込部, `gitops`, `projectedit`, `forms`, `assets`/`ideas`/`layout`/`provenance`/`relations`/`rename`/`synopsis` の `Workspace` 利用ケース）を `crates/scn-workspace/tests/` へ移管。

#### T8-15：`crates/scn-ai` と `crates/scn-ext` の並列独立化 ＆ `scn-core` ファサード完全撤廃
- **`crates/scn-ai`**（依存：`scn-lang`, `scn-workspace`, `reqwest`, `keyring`, `url`, `similar`）：AI 実行・接続 5 系統・プロンプト文脈・自律・バッチ・翻訳バッチ・並列比較・履歴・キャッシュ・スキーマ・自動修復・リファイン・3 骨格生成、および AI 結合テスト一式＋自前ハーネス 3 本（`claude_code`, `codex_cli`, `agy_cli`）を移管する（`ai_generate.rs`・`ai_wave3.rs` の `script` 連携検証は `scn-ext` を `[dev-dependencies]` に置くか統合テスト側へ切り分け、本番依存グラフの並列性を保つ）。
- **`crates/scn-ext`**（依存：`scn-lang`, `scn-workspace`, `minijinja` のみ。**`scn-ai`/`reqwest`/`keyring`/`url` 非依存**）：`renpy`, `tyrano`, `utage`, `book`, `plugin`, `script`, `plaintext`, `xlsx`, `mcp`、および `renpy`/`tyrano`/`utage`/`book`/`plugin`/`script`/`mcp`/`reading`/`production`/`robustness` テストを移管する。
- `crates/scn-cli`（2,819 行の `main.rs` もコマンド群別モジュールへ整理）、`crates/scn-app-core`、`app/src-tauri` の依存を直接 4 クレートへ切り替え、**`crates/scn-core` をワークスペースから完全撤廃**する。
- `scripts/check-map.json`・`arch-ratchet.toml`・`docs/generated/arch-map.md`・`CLAUDE.md`・`.claude/rules/{rust,spec-and-samples}.md`・`CONTRIBUTING.md`・`docs/spec/{scn-format-v0,project-files}.md` を新 4 クレート構成へ同期する。

#### T8-16：Wave 4 品質レビュー（`/tri-review`）・Before/After 速度実測・`scripts/check-all`・進捗／決定記録（D107）
- サブシステム別 `/tri-review`（Batch A: `scn-lang`/`scn-lsp`/`scn-workspace`、Batch B: `scn-ai`/`scn-ext`/`scn-cli`/`scn-app`＋スクリプト・ドキュメント整合）を実施し、全有効指摘を修正＋回帰テスト追加。
- **Before / After 実測**（全体 `check-all`、FE のみ `check-fast`、LSP/lang のみ差分ビルド＆テスト、AI のみ差分ビルド＆テスト、DST 実行時間）を記録し、`docs/progress.md` と `docs/decisions.md`（D107）を更新して最終論理コミットを行う。

---

## 守る制約と不変条件

1. **テキストファイル正本**：独自 DB に真実を持たず、`.scn` / `project.toml` / `bible/` / `plot/` / `notes/` / `i18n/` / `ai/` のファイル形式・Git 互換・CLI（`scn`）全サブコマンド互換を 100% 維持する。
2. **サンプルとスナップショットの不変性**：`samples/houkago/`・`samples/amayadori/` は一切変更しない。既存 210 個のスナップショットの内容（移動に伴うパス更新除く）と既存テストの検証強度を一切弱めない。
3. **日本語 IME 安全性・両 OS 対応**：変換中ガード・`styles.test.ts` のトークン規約・macOS / Windows 両対応（PowerShell 5.1 BOM UTF-8、`.gitattributes` CRLF 例外、シンボリックリンク／パス安全境界、64MB スタック保護）を 100% 維持する。
4. **パニック禁止 lint**：新設する `scn-lang` / `scn-workspace` / `scn-ai` / `scn-ext` / `scn-app-core` のすべてに `#[cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice))]` を継承する。
5. **新旧併存ゾンビ禁止**：Wave 2 の `Mutex` スライス移行はスライス単位で旧経路を物理削除し、Wave 4 の `scn-core` ファサードも同 Wave 内で完全撤廃する。
