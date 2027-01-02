# 進捗ログ

Claude Codeは、作業を始めるときにこのファイルを読み、タスクの区切りで更新する。新しい記録を上に足す。

## 現在の状態

- フェーズ：4（ローカルのLLMと、企画・設定の生成）を、人の確認を除いて終えた（T4-7、2026-10-09、D081）。人の相談と判断（D080）で足したフェーズ。計画は `docs/plan/phase4.md`、残りは `docs/review-for-human.md` の3節（Y1〜Y9 と、画面の点検の Z1〜Z5）で人の判断を待っている。フェーズ3（支援と拡張）は、人の確認を除いて終えた（T3-17、2026-10-09）。設計検討書の範囲はそこまで。範囲の外の残り（X1〜X16）は推奨案のまま（D079）。フェーズ3の計画は `docs/plan/phase3.md`、設計検討書との突き合わせは `docs/plan/design-check.md`。フェーズ2のゲートは、条件1（書き出したRen'Pyを最後まで遊べる）を自動の範囲で満たし、人の確認（H9、2OSのIMEテスト、H1〜H17）は待ちのまま、人の指示に沿って先へ進めた（T2-11、D062）。フェーズ1のゲートも人の確認待ち（T1-13、D052）。フェーズ0のゲートは条件付きで通過した（T0-9、D040）
- 作業中のタスク：なし。人の依頼（2026-10-10、D092）で足したプロットの工程（T4-34〜T4-38）は済（人の確認 H57〜H61 は待ち）。T4-32・T4-33 は済（v0.1.0 は人が公開した。人の確認 H55・H56 は待ち）
- 次のタスク：なし（`docs/review-for-human.md` の3節の Y1〜Y9・Z1〜Z5 で人の判断を待つ。人の判断が届くまで新しい作業を始めない）。T4-27〜T4-38 は済。人の判断（D087）で足した T4-21〜T4-26 は済（N7・N10・N11 は保留。N10 の「選んだシーンの後ろにスタブを差し込む」は T4-34 の挿入位置で作る）。人の確認（`docs/review-for-human.md` の2節）は、届いたら T3-1 で取り込む
- 2026-10-08 から、人の指示で、人に聞かずに設計検討書の範囲（フェーズ1の残り、フェーズ2、フェーズ3）を進めている。人に確認する判断は推奨案で決め、人の環境でしか確認できないことと一緒に `docs/review-for-human.md` にまとめている
- T1-1（Windowsでの確認）は、Windowsの環境を用意できたときに行う（`docs/review-for-human.md` の H1。フェーズ3の T3-1 で取り込む）。内容は、フェーズ0で別途対応にした3件（`scripts/check-all.ps1`、アプリの起動、IMEテストのW1）

## フェーズ2へ（フェーズ1では作らないが、気づいたこと。T1-13で `docs/plan/phase2.md` の各タスクに割り当てた）

- BOM（`EF BB BF`）で始まる設定ファイル（`assets/catalog.yaml` など）は、節が2つ以上あると読み込みで E801（YAMLとして読めない）になる（Windows のエディタが BOM を付けることがある）。読み込みで BOM を読み飛ばすか、診断を分かりやすくする（T2-3 のレビューで気づいた。T2-10）→ T2-10 で済（読み飛ばし、書き換えでは残す。D061）
- `scn ir` は整形したJSONを出すので、入れ子の深い本文では字下げで出力が大きくなる（`@if` 3000段で約800MB）。実際の作品では起きにくい。整形しない出力（`--compact` など）を検討する（T1-4で気づいた。T2-10）→ T2-10 で済（`scn ir --compact`。D061）

## 後に回したこと（フェーズ3の中で気づいた。T3-17 で見直す）

- 自動巡回（T3-2）は、ハブを回るたびに上限の無い数え上げをする作品（「話しかけるたびに好感度 +1」など）では、5万の状態で調べきれず、作品全体の W506・W507・W509 が出なくなる。範囲の抽象化（比べている定数より大きい値をまとめる、宣言の `range` で抑えるなど）を、そういう作品が出たときに考える（D063）
- カーソル位置から再生の最短経路（`route_to`）も、自動巡回と同じく `@呼出` の積み重ねで状態を見分けるので、再帰する呼び出しでは状態が増える（T3-2 で深さの上限64段を足したので、際限なくは増えない）
- → T3-17 で見直した：どちらも作品が出たときに考える。`docs/review-for-human.md` の X12 にまとめた

## 設計検討書の範囲の外（作らずに書き残したこと。フェーズ3の締めくくり T3-17 で人に示す）

T3-17 で `docs/review-for-human.md` の3節（X1〜X16）に、推奨案を付けてまとめた。人の確認（X1）、Windows の残り（X2）、配布（X3）、CI（X4）、MCP サーバー（X5）、マクロ（X6）、形式の移行（X7）、命令の名前の整形（X8）、行IDで引く翻訳・コメント・既読（X9）、索引の保存とサムネイル（X10）、補完と定義へ移動をアプリでもコアに寄せる（X11）、上限の無い数え上げの作品の自動巡回（X12）、台詞の判定の誤検出の率（X13）、推奨案で決めたことの見直し（X14）、LLM の学習や微調整（X15）、一部だけ作ったものの残り（X16）。

## フェーズ3へ（フェーズ2では作らないが、気づいたこと。T2-11で `docs/plan/phase3.md` の各タスクに割り当てた）

- 条件つきの分岐を通って、どのエンディングに着けるかを CLI で確認する手段が無い（`scn check` は条件を見ない段階1）。ゲートの短編では、プレビューのランタイムのテストで全部の選択肢をたどって確認した。検証の段階2（自動巡回）で `scn check` に入れる（T1-13で気づいた。T3-2）→ T3-2 で済（`scn check --stage 2`。D063）
- Claude Code が書いた行の出自を `ai/provenance.jsonl` に書くのを、`scn fmt --json` の出力から自分で組み立てた。`scn fmt` に出自を書き足す選択肢があると手間が減る（T1-13で気づいた。出自の記録と一緒に。T3-4）→ T3-4 で済（`scn fmt --provenance`。D065）
- 打ってからコアの解析が走るまでの約200ミリ秒の間に F5 を押すと、となりの行から始まるか「始められません」になることがある。本文を直した直後に着けない行で F5 を押すと、通知が上書きされることがある（T2-4 のレビューで気づいた細かい点。T3-1 で人の確認と一緒に見る）
- Windows で Ren'Py の確認（`scripts/renpy-check`）を走らせる PowerShell 版が無い（T2-2。T3-1 で Windows の確認と一緒に見る）

## フェーズ1へ（フェーズ0で気づいたこと。T0-9で `docs/plan/phase1.md` の各タスクに割り当てた）

- 全角記号の誤入力（`＠背景`、`－＞ s012`、`”灯”`、全角の数字）は、通知なしに地の文になるか E601 になる。見つける警告やクイックフィックスを検討する（T0-2で気づいた）
- 未登録の話者（W202）を、エディタから設定DBへすぐ登録できる操作があるとよい。D022 でモブも登録するルールにしたため（T0-2）
- 外部のAIエージェント（Claude Codeなど）が書いた行を、`ai/provenance.jsonl` にどう記録するか決める。今の `task` はAIタスクの定義名を指す（T0-2で、サンプルに `^k3fh` を足したときに気づいた）
- 設定ファイル（`project.toml`、`variables.yaml`、カタログ、設定DB）の誤りに診断コードを足し、壊れたファイルを飛ばして解析を続けられるようにする。フェーズ0では読み込みのエラーで止めている（T0-4、D036）
- `story/` をフォルダ分けしたいなら、サブディレクトリを読み、IDの無いシーンの仮のIDが重ならない付け方を決める（T0-4、D036）
- 設定DBのキャラクターを、型定義の `builtin: character` で見分ける。フェーズ0ではディレクトリ名 `character` で見分けている（T0-4）
- エディタのテーマの `&.cm-focused .cm-selectionBackground` は、CodeMirrorの基本テーマより詳細度が低く、フォーカス中の選択は基本テーマの色（`#d7d4f0`）になっている。`--accent-tint` を効かせるように直すときは、今の行の上で選択が見えにくくならないか確認する（今の行の背景は60%に薄めている）。T0-8のレビューで気づいた（T1-7で直した。D046）

## 記録

### 2027-01-02 フェーズ8（Wave 1〜4）：開発生産性・テスト速度・保守性の構造刷新（T8-01〜T8-16、D107、人の依頼）

- `/tri-idea`（おすすめ 1〜3 全対応）と計画段階 `/tri-review` を経て合意した 4 Wave 計画（`docs/plan/phase8.md`・`D107`）を、全 Wave で 3 モデル並列 `/tri-review`（Gemini 独立サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus`）と回帰テスト化を実施しながら完遂した
- 主な変更：
  - **Wave 1（T8-01〜T8-03：変更領域選択型の高速検証・CI 並列化・構造ゲート・ライブ地図）**：
    - `scripts/check-map.json`＋`scripts/check-fast.mjs`（`scripts/check-fast` / `scripts/check-fast.ps1`）を新設し、変更パスに応じた最小検査へルーティング（判定不能時は全量フォールバック）
    - `.github/workflows/ci.yml` を `arch-gate (ubuntu/windows)`・`frontend (macos/windows)`・`rust (macos/windows)` の並列ジョブへ分離し、PowerShell 5.1 構文・UTF-8 BOM 検査（`scripts/test/check-ps1.ps1`）とスクリプト自己テストを CI 化
    - 1 秒未満の純粋静的構造ラチェットゲート（`scripts/arch-check.mjs`＋`arch-ratchet.toml`＋`scripts/lib/lex.mjs`）と自動生成ライブ地図（`scripts/gen-arch-map.mjs` → `docs/generated/arch-map.md`）を導入し、`CLAUDE.md` を最新・簡潔化
  - **Wave 2（T8-04〜T8-07：Tauri 非依存 `scn-app-core`・スライス移行・`ts-rs` IPC 型生成）**：
    - `crates/scn-app-core` を新設し、二層単調リビジョン（`disk_revision`/`buffer_revision`）・2 段階 `LongTicket`・`AutoLease`・`ExecutionGateState`・`PreparedStore`・`RuntimeControl` を集約。`app/src-tauri` の旧 13 ロックをスライス単位で完全移行し、`AppState` 生 `Mutex` を `watcher` 1 個のみへ削減（`tauri_direct_state_locks = 1`・`tauri_appstate_raw_mutexes = 1`）
    - `ts-rs` v12（optional feature `ts-export` 既定 OFF）と `scripts/gen-ipc-types.mjs`（`--check` 付き）を導入し、28 個の境界 DTO（`app/src/core/generated/`）と契約フィクスチャ（`app/test/fixtures/ipc-contract.{json,ts}`）を自動生成・検証
  - **Wave 3（T8-08〜T8-11：Rust↔TS 実コード越境決定論検証基盤）**：
    - ヘッドレス実コード検証ハーネス `crates/scn-app-core/src/bin/scn_dst_harness.rs`、Rust 幅優先全数状態探索 `tests/dst_exhaustive.rs`、過去バグ 10 件の欠陥注入ゲート `src/dst_fault_gate.rs`（`#[cfg(test)]`・10/10 機械検出証明）を実装
    - 本番 IME 保留・ドラフト保護・版飛び再同期遷移を純粋 TS リデューサ `app/src/app/workspaceSyncReducer.ts`＋ゼロ依存 `app/src/editor/lineBreaks.ts` へ抽出・本番接続し、`app/test-dst/cross-runtime.test.ts`（`pnpm -C app run test:dst`、8 テスト・25 シード×16 ステップ＝400 実越境遷移）を `check-all` と CI `rust` ジョブへ組み込んだ
  - **Wave 4（T8-12〜T8-16：`scn-core` の 4 クレート分割・`scn-core` 完全撤廃・推移依存検査・`scn-cli` 分割）**：
    - 事前疎結合（`csv`・`export_profile`・`ai_task`・`ProjectBuffers`・`cache`・`proposal`・`draft_edit`・`field_edit`・`impact_scope` 分離、`workspace_to_ai_refs = 0`）を経て、単方向 4 クレート DAG（`crates/scn-lang` → `crates/scn-lsp` & `crates/scn-workspace`［`workspace/` 6 子モジュール分割］ → 並列 `crates/scn-ai` & `crates/scn-ext`）へ分割し、`crates/scn-core/` を物理撤廃した（全 210 スナップショットは内容 0 バイト変更で移動、`samples/` 無変更、全 5 ライブラリクレートにパニック禁止 lint 維持）
    - `crates/scn-cli/src/main.rs`（2,819 行）を 5 コマンドモジュール（`main`・`parse_cmd`・`export_cmd`・`ai_cmd`・`project_cmd`）へ分割
    - `scripts/check-deps.mjs`（`cargo metadata` による全 6 クレート推移依存境界強制）を新設し、`check-all`・`check-all.ps1`・`check-fast`・CI `rust` ジョブへ統合
  - **品質レビュー（全 5 マイルストーン：計画・Wave 1・Wave 2 Batch A/B・Wave 3・Wave 4 Batch A/B、計 21 レビュー）**：
    - 全レビューの有効指摘を修正し回帰テストを追加。Wave 4 `/tri-review` では `check-deps.mjs` の `isDirectRun` 化・`scn-app-core` を含む全 6 クレート境界と欠損検出、全 4 `ts-export` クレート（`scn-lang`・`scn-workspace`・`scn-ai`・`scn-app-core`）での `clippy --features ts-export`、`arch-check.mjs` の `unauthorized_lang_internal_refs = 0`（全 10 指標化）・`#[path]` / `repo_root().join` / 型別名 / `--base-ratchet` 厳格化、未使用直接依存 3 件（`scn-lang/unicode-ident`・`scn-workspace/thiserror`・`scn-ai/similar`）削除、broken intra-doc links 修正、`scn-cli` の `BrokenPipe` 保護、`CLAUDE.md` コマンド修正を完了
  - **実測ベンチマーク（Apple Silicon macOS、ウォームキャッシュ実測）**：
    - 構造ラチェットゲート（`node scripts/arch-check.mjs`）：**0.56 秒**（全 10 指標合格）
    - 推移依存境界検査（`node scripts/check-deps.mjs`）：**0.25 秒**（全 6 クレート・違反 0 件）
    - FE のみ高速検証（`./scripts/check-fast --scope fe`）：**3.32 秒**（フェーズ 8 前の全量 `./scripts/check-all` 58 秒比で **約 17 倍高速化**）
    - `scn-lang`＋`scn-lsp` テスト：**6.13 秒**／`scn-workspace` テスト：**5.49 秒**／`scn-ext` テスト：**4.92 秒**／`scn-ai` テスト：**13.72 秒**
    - Rust 全数状態探索 `dst_exhaustive`：**2.48 秒**／過去バグ 10 件欠陥注入ゲート `dst_fault_gate`：**8.70 秒**（10/10 検出）／Rust↔TS 実コード越境テスト `test:dst`：**0.81 秒**（8/8 合格）
  - 確認したこと：最終 `./scripts/check-all` 全項目合格（警告 0、`scripts/test` 34/34、app 422/422、test:dst 8/8、全 8 Rust クレートテスト全合格、`samples/` 変更 0 行、全 210 スナップショット内容同一、`RUSTDOCFLAGS="-D rustdoc::broken_intra_doc_links" cargo doc --workspace --no-deps` 成功）

### 2027-01-02 フェーズ7（Wave 1〜3）：UI/UX 共通基盤改善 ＆ 解像度 3 段階・全編仮稿ワークスペース・既読ゲート・原因別レビュー（T7-01〜T7-06、D106、人の依頼）

- `/tri-idea` ＋ `/gemini-frontend-design` の 3 者ブレインストーミング・匿名スパーリングで合意した方針（`docs/plan/phase7.md`・`D106`）に基づき、共通 UI/ビジュアル改善（Wave 1）、Rust コア／Tauri 基盤（Wave 2）、解像度 3 段階ワークスペース・既読ゲート・原因別レビュー＆設定改憲 UI（Wave 3）を一貫実装した
- 主な変更：
  - **Wave 1（T7-01：UI・ビジュアル設計の共通基盤改善）**：
    - `app/src/styles/{tokens.css,components.css,app.css}` の最小文字サイズを `--fs-caption: 12px` へ底上げし、`--surface-subtle`・`--motion-fast: 160ms`・`--motion-ease`（`prefers-reduced-motion` 対応）・全 3 テーマ（ライト／セピア／ダーク）WCAG AA（4.5:1 以上）検証済みの `--reviewed-*` / `--unread-ai-*` トークンを整備
    - `PanelWidthBar`（`PanelLayoutContext.tsx`）を 1 行の「幅：… ▾」メニュー＋「AI フォーカス」へ圧縮、`LeftBar.tsx` の 9 画面を 3 群（執筆／資源／検証）へ視覚グループ化、`AiScreen.tsx` の全タスク未設定／クラウドオフ時の単一セットアップバナー化＋タスク検索フィルタを追加
  - **Wave 2（T7-02〜T7-04：Rust コア ＆ Tauri IPC）**：
    - `crates/scn-core/src/review.rs` を新設し、Git 管理可能な `ai/review.jsonl`（ロック・シンボリックリンク拒否・128-bit ハッシュ照合による本文変更時の自動未読化）、`compute_review_summary`（`total_chars == reviewed_chars + unread_ai_chars` 不変条件・既定 3 シーン／4,000 字の未読 AI 生成ゲート・スタブ除外・破損出自検知）、`collect_scene_review_records`（明示既読／未読・`up_to_byte` UTF-8 境界検証・未採番 `ai-draft` および重複 ID 拒否）、`summary_change_impact`（下流書き直し規模・上流未確定シーン BFS）、`detect_static_scenes`（決定論的無変化シーン検出）・`spot_check_scenes`（未読優先の章ごと抜き取り候補）を実装
    - `crates/scn-core/src/ai/skeletons.rs` を新設し、3 骨格生成の事前確認・クラウド確認ダイジェスト・入力予算検証（`prepare_story_skeletons`）、全 5 系統対応の `effective_output_schema_for_raw`＋`temperature: None`＋1 回軽量 JSON 修復（`run_story_skeletons`）、ルート横断重複 ID の安全再割当て・メタ情報注入拒否・終端 `next: []` 保持の採用計画（`plan_skeleton_adoption`）を実装
    - `crates/scn-core/src/workspace.rs` で `REVIEW_FILE` 監視、`write_skeleton` のルート名検証＆既存プレフィックス非破壊保存（`save_ai_text_preserving_prefix`）、`add_chapter` のシンボリックリンク／原子的作成保護＆`delete_chapter_if_unchanged`、`PlotDraft::Written` の `prior_provenance` 返却と `restore_files_with_provenance` の新規章 Undo 対応を実装
    - `app/src-tauri/src/{review.rs,lib.rs,story.rs,settings.rs}` に 8 個のレビュー／3 骨格コマンド（`read_review_summary`・`mark_scene_reviewed`［`async`・未保存/競合拒否・ブランチ自律排他・再ロック検証］・`scene_summary_impact`・`static_scenes_report`・`prepare_story_skeletons`・`ai_story_skeletons`・`preview_story_skeleton_adoption`・`adopt_story_skeleton`［`with_ir` 大スタック・完全 Undo 差分返却］）を追加し、`edit_scene_card` / `set_entry_field` / `set_entry_body` へセッション検証を追加
  - **Wave 3（T7-05〜T7-06：解像度 3 段階ワークスペース・既読マーク・原因別レビュー UI）**：
    - `app/src/story/{model.ts,StoryResolutionBar.tsx,WholeDraftView.tsx,ChapterDraftView.tsx,SkeletonCompareDrawer.tsx}` を新設し、離散 3 段階解像度（全編 `⌥⌘1`・章 `⌥⌘2`・シーン `⌥⌘3`）、分岐折りたたみ＆余白分岐帯、要約変更の書き直し字数プレビュー、クラウド確認・1 手 Undo つき 3 骨格比較ドロワー、未読 AI ゲート（`ChapterDraftView`・`AutoPanel`）を統合
    - `app/src/editor/{provenance.ts,Editor.tsx,ModeBar.tsx}`・`app/src/scenes/{WritingProgressBar.tsx,SceneList.tsx}`・`app/src/graph/SceneGraph.tsx` で未読 AI（透過ハイライト＋`未読` ガター）と既読確認済（`済` ガター）の分離、明示的既読ボタン、既読済文字数主体の進捗バー、1024px コンテナクエリ対応を実装
    - `app/src/ai/{causeReview.ts,CauseReviewPanel.tsx,AiScreen.tsx,AiWindow.tsx}` で原因別レビュー＆設定改憲（最長一致クラスタリング・テキスト項目限定インライン更新・波及件数表示・抜き取り確認・別ウィンドウ同期）を実装
  - 品質レビュー（`/tri-review`：Batch 1［Rust コア／Tauri］・Batch 2［フロントエンド］× Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の計 6 本）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust / Tauri**：`ai_story_skeletons` のクラウド送信前確認ゲート（`prepare_story_skeletons`＋ダイジェスト検証）・`temperature: None` 化（Anthropic 思考モード／OpenAI 推論モデルの HTTP 400 回避）・`route.name` フロントマター注入防御・ルート横断重複 ID 再割当てと明示終端 `next: []` 保持・新章／あらすじ／出自の完全 Undo と外部書込保護ロールバック・未採番 `ai-draft` 保存後の既読素通り防止・混在未採番／重複行 ID／`up_to_byte`／複数行台詞正規化・`mark_scene_reviewed` の `async` 化＋未保存拒否＋ブランチ自律排他＋セッション必須化・`with_ir` 適用・`is_repair_blocked_completion` 再利用と `Cancelled`/認証エラー伝播
    - **フロントエンド**：`.editor-pane[hidden] { display: none; }` ＆ CodeMirror `requestMeasure()`・未読 AI 行背景の透過化（`drawSelection` 保護）・`CauseReviewPanel` の構造化フィールド破壊防止（`want` 修正・`list<text>` 保護）・編集中ドラフト／完了通知保持・最長一致マッチング・セッション検証・`ChapterDraftView` の章スナップバック修正と章指定の自律委任連携・全ジャンプ導線でのシーン表示復帰・`ModeBar` の 1024px 収容・`WritingProgressBar` 分母統一・`SkeletonCompareDrawer` の確認フロー／閉鎖キャンセル／再プレビュー・`whenIdle` による IME 保護・選択中原因行メタ文字コントラスト 4.5:1 以上
  - 確認したこと：`./scripts/check-all` 成功（58 秒、Rust 648 件［`scn-app` 7 件含む］・app 408 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）、`pnpm -C app build` 成功

### 2026-12-30 フェーズ6 Wave 3：キャラ設定・用語集つきの AI 多言語翻訳 ＆ 収録演技メモの AI 提案（T6-11〜T6-12、D105、人の依頼）

- フェーズ6の Wave 3（T6-11〜T6-12：`docs/plan/phase6.md`）を完了し、フェーズ6（Wave 0〜3）の計画項目をすべて終えた
- 主な変更：
  - **T6-11（キャラ設定・用語集つきの AI 多言語翻訳：`translate_scene` ＋ 章/全体バッチ翻訳）**：
    - `crates/scn-core/src/i18n.rs` に 16 桁小文字 hex の FNV-1a 64-bit 原文ハッシュ（`source_line_hash`：行種別・話者 ID・`display_name`・`style`・本文意味インラインのみを対象とし演出命令は除外）、5 状態分類（`Untranslated` / `Stale` / `Fresh` / `Unmeasured` / `Ambiguous`）、`{=式}` 多重集合照合・演出命令（全角空白含む）／ルビ・傍点混入検査（`validate_translation_text`）、大文字小文字衝突拒否（`ensure_canonical_lang`）、未知拡張キー・BOM・CRLF・未訳 `null` 保持と重複キー／壊れた YAML／シンボリックリンク拒否、選択採用 API（`adopt_translations`、`expected_origin` と `source_hash` CAS 保護、既定安全モードは未訳＋`Stale` かつ `ai` 出自のみ）、1 手 Undo（`restore_production_file`）を実装
    - `crates/scn-core/src/provenance.rs` に実制作ファイル専用述語（`is_production_file`）と `value_hash`（外部手動編集の上書き保護用）・`append_records`（`ai/.provenance.lock` ロック付き原子的追記＋失敗時ロールバック対応）を追加し、`scn provenance`・`export/provenance.csv`・アプリの出自バッジへ統合
    - `crates/scn-core/src/ai/production.rs`・`crates/scn-core/templates/ai/translate_scene.yaml`（`TaskOutput::Translations`）・`context.rs`・`run.rs`・`history.rs` に共有実制作プランナ（80 行／出力予算連動自動チャンク分割、`next_chunk_line_ids` 引き継ぎ、関連キャラの一人称・口調・関係性・用語集・同一シーン確定訳サンプルの動的文脈注入、長大シーン時の対象チャンク前後抜粋縮退、`<think>` 除去＋厳格 JSON パース＋JSON 自動修復、全 5 バックエンド strict schema 対応）を実装
    - `crates/scn-core/src/ai/translate_batch.rs` に章・ルート・作品全体の一括翻訳バッチ（言語別キャッシュ `.cache/ai-translate-batch-<lang>.json` によるゼロ自動書込・`FixedPrefix` キャッシュ最大化・`Partial` 行単位再試行・`revision` CAS・中断時の途中保存・致命停止／サーキットブレーカー）を実装
    - `crates/scn-cli/src/main.rs` へ `scn ai context translate_scene` / `acting_notes`（`--lang`・`--mode`・`--line`・`--instructions`・`--all-lines`・`--include-narration`・`--comment-kind`）を追加し、`docs/guide/scn.md`・`docs/guide/app.md`・`docs/spec/project-files.md` を同期
  - **T6-12（収録演技メモの AI 提案：`acting_notes`）**：
    - `crates/scn-core/src/comments.rs` に `notes/comments.yaml` の未知拡張キー・BOM・CRLF 保持、重複キー／壊れた YAML／シンボリックリンク拒否、3 モード選択採用（`skip_if_exists`・冪等 `append`［行単位比較＋人間メモ追記時 `ai-edited` 出自］・明示 `replace`）、`expected_origin` 照合、1 手 Undo を実装
    - `crates/scn-core/templates/ai/acting_notes.yaml`（`TaskOutput::ActingNotes`）と `ai/production.rs` の演技メモプランナ（既定は台詞行かつ未記入行のみ、キャラ設定・関係性・既存コメント参考の注入、台本出力 `scn export script --with-comments` との整合）を実装
  - **Tauri IPC ＆ フロント UI 統合**：
    - `app/src-tauri/src/{ai_production.rs, production.rs, state.rs, story.rs, export.rs, ai/tasks.rs, ai/compare.rs, ai/history.rs}` に `adopt_translations` / `adopt_comments` / `restore_production_file`（バックエンド発行単回消費 `undo_token` 検証付き）・`ai_translate_batch_{plan,run,load,mark,clear}`・`translation_status` を実装し、並列比較（最小出力予算で全スロット同一チャンク凍結）・実行履歴（再採用・Undo）・`AI_WINDOW` 排他ロック／プロジェクト切替クリア・`ai_lines`／`export_provenance` のロック解放後解析へ統合
    - フロント `app/src/ai/{production.ts, ProductionProposalList.tsx, TranslationWorkbench.tsx, ActingNotesWorkbench.tsx, useAiTranslateBatch.ts}`・`ComparePanel.tsx`・`HistoryView.tsx`・`AiScreen.tsx`・`RefineBar.tsx`・`editor/LineNotesPanel.tsx`・`export/ExportScreen.tsx`・`styles/app.css` で翻訳ワークベンチ（1 シーン＋章/ルート/全体一括翻訳バッチ・次チャンク連続実行・単一行インプレースリファイン・ライブ訳文警告・人間訳保護チェック・1 手 Undo）、収録演技メモワークベンチ（3 採用モード・既存メモ比較・台本出力連携）、および行パネルの競合検出・再読込・直接誘導動線を実装
  - 品質レビュー（`/tri-review`：Rust コア／CLI と Tauri／フロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust コア／CLI**：`i18n.rs` の大文字小文字言語コード衝突検知・`source_hash` 無意味差結合・プロンプトなし `@選択` 行 ID 重複検知・全角空白 `{w　0.5}` 検査・`comments.rs` の引用符内 `#` 誤検知修正と行単位 `merge_append_comment`・`provenance.rs` の `value_hash` 外部編集保護と `ai/.provenance.lock` ポストプリフライト失敗ロールバック・`production.rs` の明示 `line_ids` 80 行チャンク化・重複シーン ID 拒否・`<think>` 除去・壊れた YAML ライブ検査・`@もし` のみ非スタブ判定・`translate_batch.rs` の `AllLines`/`Partial` 再開・`instructions` 継承／変更検知・CAS クリア／マーク・チャンク間キャンセル永続化
    - **Tauri IPC**：`state.rs` の単回消費 `production_undo_tokens` と `clear_all_prepared` への `translate_batch_plans` 追加、`ai_production.rs` の `resume: true` 時未保存章検査・計画／実行／チャンク毎ライブ接続／クラウド確認／セッション検証・完了後ライブ再読込・実行中マーク拒否＋`ai-batch-changed` 送出、`production.rs` の `with_ir` 跨ぎプロジェクト指紋競合検知と `create_language` セッション検証、`export.rs` のミューテックス解放後 `with_ir` 化、`history.rs` の `read_provenance` エラー伝播
    - **フロント UI**：`ProductionProposalList.tsx` の再描画時ドラフト消失修正（`resetKey` 基準＋非破壊プルーニング）・ライブドラフト警告・`safeOnly` の採用済/却下済除外・`ComparePanel` 排他採用フック、`TranslationWorkbench.tsx`/`ActingNotesWorkbench.tsx` のクラウド確認バイパス防止・`activePrepareReqRef` 競合防止・`next_chunk_line_ids` 連続実行・単一行リファインのインプレース反映・`requestedLangSeq` 単回適用・クリア／再生成確認、`LineNotesPanel.tsx` の競合検出と `"最新を取り込む"` `draftVersion` 同期・保存失敗時即再読込、`App.tsx` のプロジェクト切替／別ウィンドウ終了時 `aiWindowRequest` 消去
  - 確認したこと：`scripts/check-all` 成功（36 秒、Rust 640 件［`scn-app` 7 件含む］・app 396 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-30 フェーズ6 Wave 2：役割別モデルプロファイル・実行履歴永続化・複数モデル並列比較・一括バッチ AI 点検（T6-07〜T6-10、D104、人の依頼）

- フェーズ6の Wave 2（T6-07〜T6-10：`docs/plan/phase6.md`）を完了した
- 主な変更：
  - **T6-07（役割別モデルプロファイルと自動振り分け）**：
    - `crates/scn-core/src/ai/connection/{machine,resolve,routing,status}.rs` に `ModelRole`（`fast` / `writing` / `precise`）・3 状態 `EffortOverride`（`inherit` / `off` / `low` / `medium` / `high`）・`RoleProfile`（`expected_via`/`expected_provider` 紐づけによる API⇔CLI 切替時の誤送信 fail-closed 検知）・`TaskOverride.role`（`model` との同時指定 fail-closed）・`default_role_for_task`（全 29 組み込み＋カスタムタスク分類）・不変オーバーレイ合成・`Connection::execution_signature()` を実装。送信無効クラウド×仮モデル複合ケースの非フォールバック保護も強化
    - `app/src-tauri/src/ai/connections.rs` に `set_ai_role_profile`・`set_ai_task_connection`（接続先／役割両対応）・`ai_connections` / `ai_tasks` への役割状態返却を実装し、フロント `RoleProfilesSection.tsx`・`PreferencesScreen.tsx`・`TitleBar.tsx`・`AiScreen.tsx`・`QuickRun.tsx`・`AutoPanel.tsx` で 3 役割設定・クラウド切替警告・タスク別役割上書き・`execution_signature` による事前確認無効化を統合
  - **T6-08（AI 実行履歴の永続化 `.cache/ai-history.json` と安全再採用）**：
    - `crates/scn-core/src/ai/cache.rs` を新設し、OS ファイルロック（`File::try_lock`）＋シンボリックリンク／非通常ファイル拒否＋16 MiB 防御上限＋`sync_all` 必須＋Windows リトライ付き原子的置換を実装。既存の `store_summary` もロック内再読込マージの `upsert_summary` / `upsert_summary_with_prior` / `restore_summary_entry_if_matches`（CAS 復元）へ刷新
    - `crates/scn-core/src/ai/history.rs` を新設し、最大 100 件・全体 4 MiB（整形後サイズ実測）・256 KiB 超非切り詰め（`payload_omitted`）・ホワイトリスト投影 `HistoryTarget`＋全 17 種構造化 `HistoryPayload`・破損保護・`<think>`/URL 資格情報/絶対パス除去サニタイザ・現行本文への指摘位置再解決（`line_hash`＋`scene_hash` 照合・`re_resolve_impact_findings`）を実装
    - `app/src-tauri/src/ai/history.rs`（`ai_history_list` / `ai_history_get` / `ai_history_delete` / `ai_history_clear`＋`ai-history-changed` 通知）とフロント `useAiHistory.ts`・`HistoryView.tsx` でオンデマンド詳細・トークン／キャッシュ統計・出力種別ごとの安全再採用（`blockDirty`・1 手 Undo・`Concept`/`Entries` 非自動書込・`"selection"` コピー専用）を提供
  - **T6-09（複数モデル並列比較）**：
    - `app/src-tauri/src/ai/compare.rs`（`ai_compare_prepare`・`ai_compare_run_slot`）を新設し、単一スナップショット凍結＋全スロット一括プリフライト（1 スロット不備で比較開始抑止・`compare_id: null`）＋無条件副作用ゼロ＋実行時ライブ設定／権限再検証を実装。既存採用コマンド（`write_ai_draft`・`set_scene_summary`［採択要約キャッシュ一致＋CAS Undo］・`write_ai_skeleton`・`write_plot_draft`・`add_ai_ideas`）へ `expected_session_id`・Undo 情報返却・`AI_WINDOW` 未保存／競合拒否を整備
    - フロント `compare.ts`・`useAiCompare.ts`・`ComparePanel.tsx`・`AiScreen.tsx`・`EditorAiPanel.tsx` で 2〜3 スロット独立ストリーミング・個別／一括キャンセル・CSS Container Queries 横並び・排他採用状態マシン（同一スロット内複数項目連続採用＋他スロットロック・1 手 Undo 解除）・`AiWindowMutation { kind: "findings" }` による別ウィンドウ→メインエディタ同期を実装
  - **T6-10（章・ルート・作品全体の一括バッチ AI 点検）**：
    - `crates/scn-core/src/ai/batch.rs` を新設し、`SceneJob`（`tone_check`/`setting_check`/`wording_check`/`scene_summary`/カスタム）と `ProjectJob`（`thin_branches` 作品全体のみ 1 回）の分離、`Summary` 先行 → `Findings`（タスク外側×シーン内側）→ `ProjectJob` 順＋`RunOptions.cache_prefix` による `FixedPrefix`/Anthropic キャッシュ最大化、`input_digest`＋単調 `revision` 付きチェックポイント（`.cache/ai-batch-state.json`）厳格再開、読取不能／拒否／途中切れ／空応答の `Failed` 記録、致命エラー即停止＋連続 3 回一過性エラーでのサーキットブレーカーを実装
    - `app/src-tauri/src/ai_batch.rs`（`ai_batch_plan`・`ai_batch_run`・`ai_batch_load`・`ai_batch_clear`＋`ai-batch-progress`/`ai-batch-changed`）と `AppState.batch`（プロセス全体 1 本排他・固定ロック順 `auto` → `batch` による `ai_auto` 相互排他・凍結スナップショット検証）およびフロント `batch.ts`・`useAiBatch.ts`・`BatchInspectPanel.tsx` で進捗・リアルタイム キャッシュ効率・途中再開・集約指摘フィルタ・Wave 1 `<FindingFixDrawer />` 直結・問題解消シーンの古い指摘クリアを実装
  - 品質レビュー（`/tri-review`：Rust コア／Tauri とフロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust コア**：`cache.rs` の OS `File::try_lock` 化・非通常ファイル／16 MiB 上限・Windows `ResourceBusy` リトライ、`context.rs` の `upsert_summary_with_prior`/`restore_summary_entry_if_matches` CAS、`machine.rs` の未知 `[roles]` 耐性、`resolve.rs`/`status.rs` の `execution_signature` 網羅・非空 `model_override` の `expected_via`/`expected_provider` 必須化・`base_machine` 基準 `local_task_names`、`run.rs` の `content_digest` 拡充（非 JSON タスクの `structured_output` 不変条件維持）・`enforce_digest` 強制・致命修復エラー伝播、`auto.rs` の完全 `Usage` 蓄積、`history.rs` の `<think>`/URL/パス除去サニタイザ・`line_hash`/`scene_hash`・`re_resolve_impact_findings`・`schema_version == 1` 厳格化・整形後 4 MiB 実測、`batch.rs` の `concept_questions`/`plot_review` 除外・`thin_branches` 厳格化・`revision` CAS・`Summary` 先行時の下流再利用延期・全ジョブ `pre_send_digest`・拒否/途中切れ/空応答 `Failed` 化・非一過性 `Server` と連続カウンタリセット
    - **Tauri バックエンド**：`state.rs` の最古 eviction・`compute_project_fingerprint`/`compute_non_summary_sources_fingerprint`・`refuse_stale_ai_window_story_write` 強化、`connections.rs` の `confirm_model` と設定変更時キャッシュ消去、`compare.rs` の全スロット ready 強制・単回消費・ライブ再検証・キャンセル／`pending_reset`、`ai_batch.rs` の検証後プラン消費・`BatchBroadcastGuard`・`summaries.json` のみ再読込・ライブ結果再解決・クリア時プラン退避、`adopt.rs`/`history.rs`/`tasks.rs`/`ai_auto.rs`/`settings.rs` の失敗時バッファ復元・`verify_workspace_session_required` 統一・`ai_tasks` への `via`/`provider` 返却・不正 JSON 非フォールバック・`execution_signature` トークン統一
    - **フロント UI**：`useAiCompare.ts` の `prepareGenRef`/`runGenRef` 分離と全スロット準備検証、`useAiBatch.ts` の同期ロック・`onAiBatchChanged` 購読・完了済み含む進捗初期化・保存／設定変更時プラン無効化、`ComparePanel.tsx`/`HistoryView.tsx`/`BranchProposals.tsx`/`BatchInspectPanel.tsx`/`RoleProfilesSection.tsx` の手動シーン選択維持・凍結出力描画・ルート選択・設定変更時確認破棄・同期二重採用ガード・選択範囲差分／読取不能指摘ガード・`entries` `only_entry` 正規パス解決・全 ID 名前空間分離・同一スロット連続採用＋他スロット `readOnly`・`resetField`/`resetBranchKey`/要約 Undo 部分失敗再試行・`textVersion` 未保存編集追従・`@container` クエリ化
  - 確認したこと：`scripts/check-all` 成功（39 秒、Rust 628 件・app 389 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-30 フェーズ6 Wave 1：軽量 1 往復リファイン・リアルタイムストリーミング表示・全指摘＆検証診断からの 1 クリック修正案生成（T6-05〜T6-06、D103、人の依頼）

- フェーズ6の Wave 1（T6-05〜T6-06：`docs/plan/phase6.md`）を完了した
- 主な変更：
  - **T6-05（結果カードからの「一言足して作り直す」軽量 1 往復リファイン ＋ ストリーミング途中表示）**：
    - `crates/scn-core/src/ai/refine.rs` を新設し、直交引数 `RefineRequest`（`previous`・`instruction`・`target_label`・`stub_base_scene_text`）を `task_for` → `apply_fix_hint` → `apply_refine` の単一解決ヘルパーで処理。制御文字拒否・動的衝突回避フェンス（`backtick_fence`）・接続先予算連動チェック・`content_digest` 反映・`keep_keys`/`DiffScope`/静的プレフィックスキャッシュ維持を実現
    - `crates/scn-core/src/ai/client.rs` の `ThinkTracker` をセグメント分割器へ刷新し（構造化 JSON のリテラル `</think>` 保護・偽タグ／単独 `</think>` 対応）、`codex.rs` の途中書き直し `Replace`（`replay_preview`）・`claude_code.rs` の `ThinkTracker` 適用・`run.rs` の `RunProgress`（`StreamPhase`: `Thinking`/`Text`/`Repairing`、`StreamOp`: `Append`/`Replace`、修復試行 `attempt = 2` 遷移）・`app/src-tauri/src/ai/tasks.rs` の 100ms バッチ＋終端フラッシュ＋キャンセル破棄を実装
    - `crates/scn-core/src/workspace.rs`・`app/src-tauri/src/ai/adopt.rs` にスタブ下書きリファイン専用置換コマンド `replace_ai_draft`（`expected_session_id`・未保存/競合拒否・ディスク完全一致・元スタブ基準差し込み・行 ID/出自原子的記録＋1 手 Undo）を新設
    - フロント `app/src/ai/{streaming.ts,StreamingPreview.tsx,refineFormat.ts,RefineBar.tsx}` を新設し、全 8 種結果カード（深掘り候補・続き候補・試し掛け合い・言い換え/本文差分・あらすじ下書き/同期・箱の案・アイデア候補・スタブ下書き）へ IME 安全（`isComposingKey`）・不変スナップショット継承・確認キー分離・64 KiB UTF-8 バイト上限のリアルタイム表示を組み込み
  - **T6-06（全 AI 指摘カード＆検証診断［段階 1・2］からの 1 クリック修正案生成）**：
    - 新組み込みタスク `finding_fix_scene`（`crates/scn-core/templates/ai/finding_fix_scene.yaml`、`scaffold::TEMPLATES` 38 件・組み込み 29 件・`samples/` および既存 19 サンプル一致テンプレート無変更）と `crates/scn-core/src/ai/fix.rs`（`FindingFixSceneRequest`・`FindingFixHint`・コア診断適合解決器 `resolve_diagnostic_fix`・`w406_halfwidth_replacement`）を追加し、CLI `scn ai context finding_fix_scene` と `docs/guide/scn.md` を同期
    - `crates/scn-core/src/workspace.rs`・`app/src-tauri/src/{state,settings,story,ai/adopt}.rs` に `create_ai_entry_only`・`undo_created_entry`・`append_concept_ending`・`apply_w406_quickfix`・`adopt_field_proposal_with_undo`・`adopt_branch` の出自返却・`proposal_semantic_problem`（採用前再解析ガード）・`safe_rollback_write`/`safe_rollback_remove`・全変更系コマンドの必須 `expected_session_id` 検証を整備
    - 共通ドロワー `app/src/ai/{findingFix.ts,FindingFixDrawer.tsx}` を `AiScreen`・`EditorAiPanel`・`ContextPanel`・`PlotAiPanel`/`PlotWorkbench`・`Concept/AiAside`・`CheckScreen`（段階 1・2 診断＋診断消滅後も残る永続 Undo バナー）へ全面展開し、`RunOrigin` 分離と `WritePolicy: "propose"` 強制（自動書込ゼロ）を貫徹
  - 品質レビュー（`/tri-review`：Rust コア／CLI・Tauri とフロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust コア／CLI・Tauri**：`context.rs` の単一シーン抽出（`extract_single_scene_slice`）と動的フェンス長、`refine.rs` の非シーン／骨格ガード、`task.rs`/`run.rs` の `target_branch_scene` 厳格検証と修復 `reset` 伝播、`client.rs`/`claude_code.rs`/`codex.rs` の非構造化 JSON 思考タグ保護と非末尾アイテム `Replace`、`fix.rs` の `Output::Diff` 強制・半端エントリ／不正エンディング拒否・共通ルートあらすじ優先・W703 仕込み後シーン優先・`excerpt` 600 字切り詰め・W406 行末空白修正・W702 発生シーン解決・W503 試行再検証・W504 事前フィルタ＋24 候補上限、`workspace.rs` の `replace_ai_draft` 集合完全一致＆AI 出自検証・未作成 `concept.md` の `create_new_file_atomic`＋`BODY_KEY` Undo・no-op 書込スキップ・`save_ai_text` 出自破損 fail-closed・マルチセット意味診断比較・外部編集非破壊ロールバック、`tasks.rs`/`adopt.rs`/`settings.rs`/`state.rs` の無条件 `finding_fix_scene` ガード・`output_tokens` 返却・終端進捗フラッシュ・全 5 コマンドの `verify_workspace_session_required`
    - **フロント UI**：`streaming.ts`/`StreamingPreview.tsx` の厳密 64 KiB UTF-8 バイト上限＆サロゲート保護と `aria-live` 局所化、`editorAi.ts` の `inlineLineKind`（Rust `proposal.rs::line_kind` 完全一致）、`refineFormat.ts`/`RefineBar.tsx` の `targetLabel` 制御文字サニタイズ・`output_tokens` 予算計算・確認キー網羅・キャンセルボタン・失敗時指示文保持＋`refineError` 表示、`findingFix.ts`/`FindingFixDrawer.tsx`/`CheckScreen.tsx` の `plot_review` ルート優先・W702 厳格抽出＆初回値固定・W504 分岐検証・`resolveEntryOverhaulCandidate`（`replace` 既定＋不適合項目分離）・`diagnosticKeyOf`（`message` 含む）・背景更新中ドロワー維持・Undo 失敗警告・重複 Undo 解消・フック順序修正、`useAiWorkflow.ts`/`useAiAdapters.ts`/`useCharacterDevStore.ts`/`SceneGraph.tsx`/`EditorWorkspace.tsx`/`AiScreen.tsx`/`AiWindow.tsx` の全 `await` 後セッション照合・`isNormalRun` 徹底・スタブ単一シーン切り出し＆セッション照合＆Undo 復元・IME 変換中／別ウィンドウ未同期時置換ブロック・`AiWindow` 二重イベント修正
  - 確認したこと：`scripts/check-all` 成功（26 秒、Rust 620 件・app 385 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-30 フェーズ6 Wave 0：AI 実行基盤の底上げ（Prompt Caching・統一 Usage・構造化出力拡張・JSON 自動修復）（T6-01〜T6-04、D102、人の依頼）

- フェーズ6（Wave 0〜3：`docs/plan/phase6.md`）の土台となる Wave 0（T6-01〜T6-04）を完了した（ネイティブ `Provider::Gemini` は方針どおり見送り、`Via::Agy` と `Provider::OpenaiCompatible` で最大限効かせた）
- 主な変更：
  - **T6-01（固定プレフィックス構成と Prompt Caching）**：
    - `crates/scn-core/src/ai/context.rs` に `PrefixMode`（`Compact`［単発既定］／`FixedPrefix`［`auto.rs`・`adopt.rs` の一括要約・Wave 2/3 バッチ向け］）と `AssembleOptions`（`for_connection` / `for_connection_batch`）を導入。静的節（企画書・あらすじ・文体・型・全キャラ/用語等）を先頭に固め、動的節（`plot_order`・`missing_entries`・`previous_summaries`・`variables`・対象エントリ・対象シーン）を末尾へ寄せてバイト一致プレフィックス境界（`stable_prefix_bytes`）を算出（静的節・動的節のトリミング超過時は自動で `Compact` へ安全フォールバック）
    - `crates/scn-core/src/ai/client.rs`・`run.rs` で Anthropic API に `cache_control: {"type": "ephemeral"}`（`fixed_prefix` または連続バッチで 1,024 トークン以上のときのみ付与し単発 1.25x 割増を回避）、OpenAI API に公式 HTTPS ホスト（`*.openai.com`・`*.openai.azure.com`、厳格ホスト／ポート／userInfo 検証）限定の `prompt_cache_key`（FNV-1a 非 PII ハッシュ）を実装し、`content_digest`・`ai_prepare`・`scn ai context` のオプション解決を統一
  - **T6-02（全 5 系統のキャッシュヒット数統一取得と自律上限）**：
    - `Usage` に `cached_input_tokens`・`cache_creation_input_tokens` と `billable_tokens()`・`accumulate()` を追加し、Anthropic API（SSE／一括）・Claude Code CLI・OpenAI 互換 API（SSE 分割チャンク／空 `usage: {}`／明示ゼロ対応）・Codex CLI・AGY CLI の全 5 系統から統一取得
    - `auto.rs` の `budget.tokens` をキャッシュ読取除きの課金相当トークン（`input - cached + output`）で判定するよう変更し、`AutoEvent::Tokens { used, cached }`・`AutoOutcome.cached_tokens` を追加。フロント `tokensText`・`usageText`・`AutoPanel` でキャッシュ内数・作成数・実質消費を 0 除算安全に表示
  - **T6-03（構造化出力の穴埋めと安定化）**：
    - `crates/scn-core/src/ai/schema.rs` を新設し、単一解決関数 `effective_output_schema`・`strict_schema`（OpenAI `strict: true` / Codex 向け）・`anthropic_schema`（Anthropic `output_config.format` 向け、`effort` と単一 `output_config` へ安全統合）を一本化
    - `entries_schema()` の `fields` を閉じた配列形式 `[{"key": string, "value": ...}]` に移行し、全 11 種 JSON タスクを全系統で strict 対応（`parse_entries_draft` は配列・旧オブジェクト・`null` すべて互換＋重複キー先勝ち警告）
    - `client.rs` に `prompt_cache_key`・`cache_control`・`strict: true` を単調降格する統一 HTTP 400/422 状態機械とプロセス内互換キャッシュ（応答デコード成功後のみ永続化、認証・文脈超過・`effort` 等の無関係 4xx は非リトライ、通信障害時は初回 4xx エラーを保持）を実装。構造化出力時のプロンプト重複例示整理と、妥当／フェンス付き JSON 内のリテラル `</think>` 誤切断防止を追加
  - **T6-04（JSON パース失敗時の 1 回自動修復リトライ）**：
    - `crates/scn-core/src/ai/repair.rs` を新設し、ドメインフィルタ前の共通分類（`ParseKind`：`ValidItems` / `ExplicitEmpty` / `MalformedItems` / `Unrecognized`）と非空・非拒否・非途中切れ限定かつ切り詰め禁止の 1 回軽量修復リトライを `run.rs`・`auto.rs` へ実装
    - 修復結果が `ValidItems` かつドメインフィルタ後に有効項目 1 件以上のときだけ採用（fail-closed：空配列化けを絶対不採用）、課金トークンを成否・SSE 途中失敗を含め確実に合算。修復で救済された `Concept`/`Entries` は `Workspace::preview_concept_draft`・`preview_entries_draft` により自動書き込みせず人の確認（提案カード・`PendingEntriesPanel`）へ回す
  - 品質レビュー（`/tri-review`：Rust コア／CLI・Tauri／フロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust コア**：`schema.rs` の混合 `anyOf` 拒否・型別 `enum` フィルタ、`repair.rs` の大文字 `MAX_TOKENS`／`model_context_window_exceeded`・安全フィルタ（`refusal`/`content_filter`/`safety` 等）検知と wire schema トークン予算計上、`context.rs` の `Compact` シーン依存除外・`impact_scope` 単独除外・`FixedPrefix` 動的トリミング時フォールバック・`AUTO_SCENE_INSTRUCTION`、`client.rs` の `prompt_cache_key` 厳格 URL 検証・`OpenaiUsageAcc` 分割 SSE 蓄積・`complete_observing_usage` 途中エラー課金捕捉・`blames_schema_format` の `output_config.effort` 保護・フェンス付き JSON の `</think>` 保護、`run.rs` の空フェンス／同行フェンス／`before: null` 修復拒否、`fielddraft.rs` の空 `volume` 厳密分類・空先行重複キー一貫検出、`workspace.rs` の未作成 `concept.md` 採用初期化・ゼロ書込プレビュー、`auto.rs` の読取不能点検での修正ループ抑止・`Step::write` 後キャンセル再確認・行IDなし修復拒否・`MalformedItems` 段階失敗化
    - **Tauri / CLI / フロント**：`ai_auto.rs` のロック取得後キャンセル再確認、`adopt.rs` の `FixedPrefix` ループ外固定とメモリ要約更新、`scn-cli` の接続未解決時フォールバック、`useAiWorkflow.ts`/`AutoPanel.tsx`/`AiScreen.tsx`/`FieldProposals.tsx` の修復済み `Concept`/`Entries` ゼロ自動書込＋確認パネル表示、読取不能 `findings` の過去指摘保護、`autoBudgetProgress` の `budget <= 0`・`aria-valuenow` 防御、キャッシュ＋作成同時表示、`FixedPrefix` 全文脈開示
  - 確認したこと：`scripts/check-all` 成功（43 秒、Rust 609 件・app 375 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-30 フェーズ5 Wave 4：実制作支援（行コメント・多言語翻訳・収録ボイス・台本絞り込み）・作品専用 MCP サーバー・AI 別ウィンドウ（T5-15〜T5-17、D101、人の依頼）

- フェーズ5の最終 Wave である Wave 4（T5-15〜T5-17）を完了し、フェーズ5（Wave 0〜4：T5-01〜T5-17、D097〜D101）を全件完了した
- 主な変更：
  - **T5-15（実制作支援：`[11]` / X9・N7）**：
    - `crates/scn-core/src/{comments,i18n,voice}.rs` を新設し、`.scn` 本体を汚さず行IDベースで管理する行コメント（`notes/comments.yaml`）、多言語翻訳（`i18n/<lang>.yaml`、翻訳進捗・孤立 ID・通読テキスト訳文適用 `plain_text_with_translations`）、収録済みボイス解決（`VoiceIndex` による単一走査・`assets/catalog.yaml` 優先＋`assets/voice/` 規約探索・symlink 脱出／非音声拒否）を実装
    - `crates/scn-core/src/script.rs`・`crates/scn-cli/src/main.rs` にキャラ別絞り込み（`--character`）・再収録候補のみ（`--retakes-only`）・行コメント備考反映（`--with-comments`）・決定的 Unicode／大文字小文字衝突回避つきキャラ別分割出力（`--split-by-character`）および `scn export text --lang <言語>` を追加
    - `app/src-tauri/src/{production,export}.rs` に実制作 IPC 群を追加し、`app/src/editor/{production.ts,comments.ts,LineNotesPanel.tsx,Editor.tsx}`・`ContextPanel.tsx`・`EditorWorkspace.tsx`・`PreviewScreen.tsx`・`ExportScreen.tsx` で本文右パネル「メモ・翻訳」タブ（コメント編集・シーン内一覧ジャンプ・言語追加／翻訳進捗／行訳編集・収録ボイス試聴・エディタ右端マーカー）、ADV プレビュー自動ボイス再生（音量／ミュート／スキップ連動）、出力画面の台本絞り込み・分割出力・ボイス試聴・言語別通読テキスト書き出しを統合
  - **T5-16（作品専用 MCP サーバー `scn mcp` ＋ `scn provenance --record`：`[12]` / X5・Y7）**：
    - `crates/scn-core/src/mcp.rs`・`crates/scn-cli/src/main.rs` に stdio JSON-RPC 2.0 MCP サーバー（`2025-03-26` / `2024-11-05` 互換、バッチ対応、厳格プロトコル・引数型検証）を自己完結実装し、読み取り 9 ツール（`project_summary`・`check`・`entry_usage`・`entry_impact_scope`・`project_overview`・`relation_graph`・`list_entries`・`read_entry`・`search_story`）・安全更新 4 ツール（`set_entry_field`・`create_entry`・`assign_line_ids`・`record_provenance`、`--read-only` 起動時は拒否）・読み取り専用リソース群を公開
    - `crates/scn-core/src/provenance.rs` にプロセス間ロックファイル（`ai/.provenance.lock`）と実在キー／行ID厳格検証・`record_field_provenance`／`record_line_provenance` を追加し、`scn provenance --record` CLI と `docs/guide/scn.md`（`guide_covers_every_command_and_option` 通過）を整備
  - **T5-17（AI パネルの別ウィンドウ切り出し：`AI-4`）**：
    - `app/src-tauri/capabilities/default.json`・`app/src-tauri/src/{state,story,production,lib,ai/*,ai_auto}.rs` に独立ウィンドウ `ai`（`AI_WINDOW`）・作品セッション ID（`workspace_session`）・ウィンドウ別 AI 実行キャンセル管理・実行元ウィンドウ宛てイベント配送（`ai-run-progress` / `ai-summarize-progress` / `ai-auto-progress` / `ai-draft-written`）・端末 AI 設定変更ブロードキャスト（`ai-connections-changed`）・作品切替通知（`ai-project-changed`）・ディスク基準分離スナップショット（`current_project_snapshot`）を実装
    - `app/src/ai/{aiWindowSync.ts,AiWindow.tsx,AiScreen.tsx}`・`main.tsx`・`App.tsx`・`PanelLayoutContext.tsx`・`commands.ts`・`useAiConnections.ts`・`useAiWorkflow.ts` で、右パネル上部「別ウィンドウ」・AI 画面「別ウィンドウで開く」・⌘K から 2 カラム統合 AI ワークベンチを独立ウィンドウで開き、メイン画面の選択対象・未保存章保護・書き込み同期・テーマ／表示倍率・AI 接続設定・ナビゲーションを双方向同期
  - 品質レビュー（`/tri-review`：Rust/Tauri/CLI・フロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust コア・CLI**：`comments.rs`/`i18n.rs` の YAML 生文字列キー逆シリアライズ（`0x1a2b`/`0012`/`12e4`/`true` 等の型変換防止）・コメント専用／null YAML 許容・重複正規化キー拒否・BOM／CRLF／`|+` 末尾改行／未知キー／`source_hash`／null プレースホルダ保持・`Workspace` 自己変更通知抑止、`voice.rs`/`assets.rs`/`synopsis.rs`/`ideas.rs`/`ai/context.rs`/`plaintext.rs`/`script.rs`/`provenance.rs` 全面の `ensure_inside_root`・symlink 脱出／非音声拒否、`script.rs` の未一致 `--character` 拒否・`retakes_only` 時の `missing_line_ids` 保持・順序非依存 Unicode ケース安全分割ファイル名、`provenance.rs` のロックファイル排他・実在キー／行ID検証、`workspace.rs` のエージェント向け非 `ai-edited` 更新・`#body` フロントマター注入／未終端保護・Windows 予約名拒否、`mcp.rs` のバッチ／厳格 `id`・引数型検証・`isError: true`＋`structuredContent`・競合／部分書込出自保持・`origin: "human"` 拒否、`scn-cli` の `--baseline --no-ai-drafts`／破損基準＋`--retakes-only`／衝突ルート名回避
    - **Tauri バックエンド**：`current_project_snapshot` の `async` 化＋`disk`/`dirty`/`session_id` 分離、`script_sheet`/`export_script`/`export_text` の `async` 化、全 4 種 AI イベントの実行元ウィンドウ宛て配送とウィンドウ別キャンセル管理（`AI_WINDOW` 閉鎖・作品切替時の自動停止）、ブランチ自律実行中のメモ／翻訳書込排他、`ai_branch_merge`/`ai_branch_delete` のセッション ID 検証、`ai-connections-changed`／`ai-project-changed` 通知
    - **フロント UI**：`App.tsx`/`AiWindow.tsx`/`useAiWorkflow.ts` の `disk` 基準差分同期（別章の未保存編集保護）・未保存章への別ウィンドウ書き込み全面ブロック・同作品再オープン時リセット・テーマ＆表示倍率同期・`lineId` ベース生本文ジャンプ・`onAiConnectionsChanged` 同期、`production.ts` の CRLF 座標統一・先頭空行カーソル 0 修正・複数行台詞閉じ行話者解決・地の文／メタ情報／`@raw` 非誤認、`LineNotesPanel.tsx`/`EditorWorkspace.tsx`/`ContextPanel.tsx` の未保存下書き保持・IME カーソル維持・非同期陳腐化ガード・`aria-controls` 整合・`KeepAlive` 離脱時の音声確実停止、`PreviewScreen.tsx` のオート切替時ボイス再再生抑止、`ExportScreen.tsx` の再読込中ガード・空一致キャラ選択の全員拡大防止・`aiDrafts=false` 時基準更新ブロック、`app.css` の 3 タブ 1 行配置・AI 行×コメント行の二重マーカー共存
  - 確認したこと：`scripts/check-all` 成功（48 秒、Rust 597 件・app 373 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-30 フェーズ5 Wave 3：俯瞰ダッシュボード・キャラクター相関図（T5-13〜T5-14、D100、人の依頼）

- フェーズ5の Wave 3（T5-13〜T5-14、長編・分岐の可視化）を完了した
- 主な変更：
  - **T5-13（俯瞰ダッシュボード `[5]`）**：
    - `crates/scn-core/src/overview.rs`（および `route.rs` の `Observer::assigned_at`・`Observer::returned`・`Searcher::set -> bool`）を新設し、章×キャラの出番・台詞数マトリクス（登録キャラ＋未登録話者の初出順集計・重複シーンID保護）、伏線タイムライン（`setup`/`payoff` 厳密照合・状態判定・抜け道検知・`complete`/`limit` 明示）、ルート／エンディング別の最短到達経路における変数推移（状態・イベント・バイト上限つき、周回リセット `replay_resets`、インシーン選択肢・`@呼出`/`@戻る` 境界の厳密追跡）を純粋導出
    - `app/src-tauri/src/story.rs` に `async fn project_overview`（`spawn_blocking` + 64 MiB スタック）を追加
    - `app/src/overview/{model.ts,OverviewScreen.tsx}`・`SceneGraph.tsx`・`shell/status.ts`・`app/commands.ts` でフロー画面の 3 択切替（`グラフ｜プロット｜俯瞰`）と ⌘K 直接起動を実装。出番ヒートマップ・伏線タイムライン（同シーン仕込み／回収ピン上下ずらし）・インライン SVG ステップ折れ線グラフ（未宣言初期値ギャップ・同シーン複数代入サブステップ・周回リセット反映・7 変数目以降破線）・右パネル連動詳細と本文／設定DBジャンプを提供
  - **T5-14（キャラクター相関図 `[6]`）**：
    - `crates/scn-core/src/relations.rs`・`layout.rs`・`rename.rs`・`workspace.rs` を拡張し、`relationship` エントリ（実線）・キャラ間参照（点線）・同一シーン共演（点線・既定オフ・件数上限つき）のグラフ導出、`layout.json` の後方互換 `relation` キー保存（キャラ ID リネーム連動）、立ち絵ラスター画像マジックバイト検証、カスタム `builtin: character` 型対応の原子的 `Workspace::create_relationship`（型＋エントリ同時作成・失敗時ロールバック）を実装
    - `app/src-tauri/src/{story,settings}.rs` に `async fn relation_graph`、`create_relationship`、`write_layout` の `expected_root` 作品境界ガードを追加
    - `app/src/relations/{model.ts,RelationNodesEdges.tsx,RelationGraphView.tsx}`・`BibleScreen.tsx`・`App.tsx`・`shell/layout.ts`・`usePanelLayout.ts` で設定DB画面の 2 択切替（`一覧・フォーム｜相関図`）を実装。`@xyflow/react` による自動配置・平行／双方向／複数自己ループ曲率分離・ボタン化ラベル・ドラッグ＆キーボード移動保存・自動整列・登場シーン／関連シーン一覧からの双方向ジャンプ・ノード間ドラッグ接続による新規関係作成ダイアログ（IME 確定保護・多重送信防止）を提供
    - `app/src/styles/{tokens,app}.css` にヒートマップ／チャートトークンを追加し、ライト／セピア／ダーク全テーマで WCAG コントラスト基準（テキスト 4.5:1・非テキスト線色 3:1）を満たす回帰テストを `app/test/styles.test.ts` へ追加
  - 品質レビュー（`/tri-review`：Rust/Tauri・フロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust / Tauri**：`route.rs`/`overview.rs` のルート境界カットオフ（インシーン選択・`@呼出`/`@戻る`・周回リセット・最短エンディング比較・イベント総量上限・重複正規化変数統合）、`relations.rs` の `FieldType::Ref` 直接判定・ラスターヘッダ検証・シーン出現ベース共演・壊れた `ref<character>` 警告・不完全関係 ID 衝突回避・登場シーン一覧、`workspace.rs` の原子的 `create_relationship` とカスタムキャラ型置換、`rename.rs` の `relation` 配置追従、`story.rs`/`settings.rs` の真の `async` 化・`expected_root` 境界保護・自動実行中排他
    - **フロント UI**：`OverviewScreen.tsx`/`RelationGraphView.tsx` の `<PanelResizeHandle />`/`<PanelWidthBar />` 兄弟構造とスクロール・背景修正、`SceneGraph.tsx`/`RelationGraphView.tsx` の `<ReactFlow id>` 分離（`<KeepAlive>` 間 SVG パターン衝突解消）、`RelationNodesEdges.tsx` の `<button>` ラベルと複数自己ループ・一致端点フォールバック、`RelationGraphView.tsx` の `Map` 座標（`constructor`/`__proto__` 耐性）・ドラッグ中位置保護・複数ノード＆キーボード移動保存・直列書き込みキュー・`layoutLoaded` ガード・`savedVersion` 再取得・原子的関係作成ダイアログ、`App.tsx`/`usePanelLayout.ts` の俯瞰／相関図での AI フォーカス自動解除と左一覧なし幅計算・二重未保存確認解消、`styles.test.ts` の全テーマ WCAG コントラスト検証
  - 確認したこと：`scripts/check-all` 成功（47 秒、Rust 585 件・app 364 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-30 フェーズ5 Wave 2：テーマ切替・ホバー辞書＆エンディング直編集・ミニライブステージ・進捗バー＆履歴比較部分復元・素材サムネイル＆D&D（T5-08〜T5-12、D099、人の依頼）

- フェーズ5の Wave 2（T5-08〜T5-12、執筆体験・エディタ UX の磨き込み）を完了した
- 主な変更：
  - **T5-08（テーマ切替 `[7]`）**：
    - `app/src/styles/tokens.css` に `:root[data-theme="sepia"]`（紙色）と `:root[data-theme="dark"]`（ダーク）を追加し、`app.css` / `components.css` / `preview.css` / `editor/state.ts` / `SceneGraph.tsx`（`data-theme` 監視による SVG 矢印色追従）のすべてをトークン経由で統一
    - `app/src/shell/viewPrefs.ts`・`main.tsx`・`SettingsPages.tsx`・`commands.ts`・`PreviewWindow.tsx` に `light` / `sepia` / `dark` / `system`（OS 追従、`storage` イベントでプレビュー別ウィンドウにも即時同期）を追加
  - **T5-09（エディタ内ホバー辞書 ＋ 企画書エンディング直接編集 `[8]`）**：
    - `crates/scn-core/src/navigate.rs` に `HoverInfo`・`hover_needs_ir`・`hover_info_in_source_opt`（キャラ／変数／シーン／その他設定DBエントリの構造化ホバー情報、非シーン参照時は IR 解析省略）を追加、Tauri `editor_hover`（`async`）と `app/src/editor/hover.ts`（CodeMirror `hoverTooltip`、IME 変換中・非表示時・クリック時即時閉鎖、執筆モードのジャンプウィジェットオフセット補正、「定義を開く（F12）」導線）を接続
    - `app/src/concept/{endings.ts,EndingsEditor.tsx,ConceptScreen.tsx}` で `concept.md` の `endings` を追加・編集・並べ替え・削除・未登録 `@エンディング` 1 クリック取り込みまでフォーム直編集可能に（`seen` 衝突検知・編集中の他行操作ガード・未一覧時の適切な案内つき）
  - **T5-10（エディタ連動ミニライブステージ `[4]`）**：
    - `crates/scn-core/src/route.rs` に `scene_entry_stage`（シーン入口までの背景・立ち絵・BGM を `route_to` 最短経路で算出・分岐ごとのステップ上限リセット）、`preview.rs` に `mini_stage_assets` を追加
    - `app/src/editor/{miniStage.ts,MiniStage.tsx}`・`ContextPanel.tsx`・`EditorWorkspace.tsx` で、カーソル行までのライブ `.scn`（未保存編集・条件分岐スタック・全角字下げ・エスケープ・表示名上書き・ルビ・複数行台詞対応）を 16:9 ミニ舞台へリアルタイム描画（折りたたみ＋前シーン引き継ぎトグル記憶、IME 変換中は更新停止＆再生抑止）
  - **T5-11（執筆進捗バー ＋ Git 履歴／退避スナップショット差分比較＆部分復元 `[9]`）**：
    - `Summary.target_chars` と `app/src/scenes/{progress.ts,WritingProgressBar.tsx}` で想定文字数に対する全体／ルート／章進捗とスタブ・AI 下書き残数を本文左一覧とプロット画面ヘッダに表示
    - `crates/scn-core/src/{gitops,history,bible,workspace}.rs` に安全な Git 履歴取得（`--literal-pathspecs`・`--diff-filter=d`・`rev-parse --verify`・`ls-tree` 通常ファイル確認・16 MiB 上限・`cat-file blob <hash>:./<safe>`）・`ideas/` 退避スナップショット構造抽出（末尾アンカーで埋め込み見出し誤認防止・作成日時昇降順統合）・行ハンク差分・項目単位差分＆部分復元（`is_body`/`present` 分離・`remove_field`・再読込失敗時ロールバック）を追加
    - `app/src/history/{hunks.ts,HistoryModal.tsx}`・`Editor.tsx`・`editor/lineid.ts`・`BibleScreen.tsx` で本文ハンク左右比較＆エディタ部分復元（`historyRestore` ＋ `isolateHistory.of("full")` で 1 回の `⌘Z` に完全分離）と設定DB項目部分復元を実装
  - **T5-12（素材画面サムネイル一覧 ＋ D&D ファイル割り当て `[10]`）**：
    - `app/src/assets/{model.ts,AssetsScreen.tsx}` に一覧／サムネイル切替（背景 16:9 カード・立ち絵キャラ×差分マトリクス内サムネイル）と Tauri ネイティブ D&D 割り当て（`innerSize().width / window.innerWidth` による DPR・ズーム安全座標変換、`<KeepAlive>` 非表示ガード）を追加
    - `crates/scn-core/src/{assets,workspace}.rs` に `import_and_assign_asset_file` を追加（ラスター画像・音声のみ許可し SVG・シンボリックリンク・256 MiB 超を拒否、作品外ファイルは `assets/<種別>/` へコンポーネント単位の脱出検証つき 64 KiB ストリーミング非破壊コピー＆連番回避のうえ `catalog.yaml` へ割り当て）
  - 品質レビュー（`/tri-review`：Rust/Tauri・フロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust / Tauri**：`project.rs` の予測不能 `create_new(true)` 一時ファイル、`gitops.rs` の厳格相対パス検証・サブディレクトリリポジトリの `:./` 固定・`textconv` 抑止・unborn HEAD 対応、`history.rs` の終端アンカー構造抽出・前後共通行トリミング優先・作成日時マージ、`navigate.rs` のキャラ名／ID ホバー統一と非シーン IR 省略、`assets.rs` の SVG 除外・Windows 予約名サニタイズ・ソースシンボリックリンク拒否・256 MiB 上限・コンポーネント検証、`route.rs` の未知シーン即終了と不完全再生時初期化、`workspace.rs` の `is_body`/`present` 分離・`remove_field`・再読込失敗時ロールバック・`entry_files` 境界検証、`story.rs`/`settings.rs`/`export.rs` の `async` 化
    - **フロント UI**：`tokens.css`・`editor/state.ts`・`app.css`・`SceneGraph.tsx` のダーク／セピアコントラスト＆キャレット・ツールチップ・SVG 矢印追従、`Editor.tsx`・`lineid.ts`・`hunks.ts`・`HistoryModal.tsx`・`BibleScreen.tsx` の同期復元＆`isolateHistory` 1 手 Undo・重複行ID検知・陳腐化応答破棄・適用中クローズ抑止・同期失敗時モーダル保持、`hover.ts` の執筆モードオフセット補正＆クリック閉鎖、`endings.ts`・`EndingsEditor.tsx` の厳格フォーム編集可否・ID 追跡・編集中排他、`miniStage.ts`・`MiniStage.tsx`・`EditorWorkspace.tsx` の分岐スタック・`.scn` 構文整合・`openSeq` 初期化・IME ガード、`AssetsScreen.tsx`・`api.ts` のズーム対応 DPR 変換・`<KeepAlive>` 非表示ガード・排他ロック
  - 確認したこと：`scripts/check-all` 成功（44 秒、Rust 574 件・app 352 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-30 フェーズ5 Wave 1：設定DB全型への深掘り横展開・影響指摘からの直接修正案生成・本文右パネル 1 クリック AI 支援（T5-05〜T5-07、D098、人の依頼）

- フェーズ5の Wave 1（T5-05〜T5-07、AI 共作の完成）を完了した
- 主な変更：
  - **T5-06（設定DB全型への深掘り・見直し・影響確認の横展開 `[1]`）**：
    - 既存 7 タスク ID（`character_*`）の互換性を保ったまま、`crates/scn-core/src/ai/{develop,impact,context}.rs` とテンプレート 7 本を全 14 組み込み型＋ユーザー独自型へ適応（型名・項目定義に応じたプロンプト／見出し自動切替、`relationship` 型での関連 2 キャラ自動解決による試し掛け合い・関係設定反映、非対象型の掛け合い拒否）
    - `compute_impact_scope` を非キャラ型へ拡張：`foreshadow` の `setup`/`payoff` シーン取り込み、`relationship` の関係 2 キャラ登場シーン＆該当ルートあらすじ取り込み、素材種別ごとの参照照合、変更前後の参照・別名・避ける表記による言及捕捉
    - フロント `app/src/bible/{characterDev.ts,BibleScreen.tsx,CharacterDevPanel.tsx}`・`app/src/ai/CharacterWorkbench.tsx` で全 14 型の観点プリセットと型別 `<optgroup>` セレクタを導入（キャラ・関係型は 5 タブ、他型は掛け合い非表示の 4 タブ）
  - **T5-05（影響確認の指摘カードから修正案生成への直接接続 `[2]`）**：
    - 組み込みタスク `impact_fix_scene`（`level: propose`、`output: diff`、`context: [scene, target_entry, characters, terms, style]`）を追加し、CLI `scn ai context impact_fix_scene` にも対応（全 28 組み込みタスク、`samples/` は無変更）
    - `CharacterImpactTab.tsx`・`ImpactFixDrawer.tsx`・`useCharacterDevStore.ts` で、解決済み指摘（`!unresolved`）カードから対象種別に応じて直接修正案を生成→Container Queries 左右 2 カラム比較→採用→出自巻き戻しつき一括 Undo まで完結（`scene` → `impact_fix_scene` 行差分、`character`/`relationship`/`foreshadow`/`entry` → `character_overhaul` 項目案、`synopsis` → `plot_sync` 改訂あらすじ）
    - `Workspace::restore_files_with_provenance`・`PriorLineProvenance` を追加し、シーン差分採用・あらすじ採用の Undo 時にも `ai/provenance.jsonl` の出自を正確に巻き戻す
  - **T5-07（本文エディタ右パネルの 1 クリック AI 支援 `[3]`）**：
    - 出力形式 `TaskOutput::ContinuationCandidates`（`continuation_candidates`、閉じた strict JSON Schema）と組み込みタスク `continue_scene`、および `rephrase` の選択範囲対応・`DiffScope`（`LineIds` / `Selection`）を `crates/scn-core/src/ai/assist.rs` 等に追加
    - `ContextPanel.tsx` に「このシーン」／「AI 支援」タブを新設（本文画面の AI フォーカス `⌥⌘A` で自動展開）し、`EditorAiPanel.tsx`・`editorAi.ts`・`Editor.tsx`・`EditorWorkspace.tsx` で口調チェック・設定矛盾チェック・選択範囲言い換え（行IDつき行も未保存行もインライン前後比較＆エディタ反映で `⌘Z` 即 Undo）・カーソル位置の続き 3 方向数行提案（1 クリック挿入）・スタブ下書きを完結
  - 品質レビュー（`/tri-review`：Rust/Tauri/CLI・フロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust / Tauri / CLI**：`Loader::read`/`Loader::bible` への `ensure_inside_root` シンボリックリンク脱出防止、`DiffScope` による提案スコープ外・見出し等構造行の `unread` 除外と非矛盾指示、`assist.rs` の 4,000 字超 fail-closed・全角空白字下げ保持・不正末尾行ID除去・空案報告、`impact.rs` の非キャラ `usage_scenes` 分離・`before`/`after` 双方の参照抽出・種別つき素材照合・`relationship` 2 キャラ組の非統合・`ImpactFixSceneRequest` 検証、`develop.rs` の関連エントリ 200/280 字圧縮とカスタム `relationship` 反映フォールバック、`tasks.rs` の厳格 JSON/シーン照合、シーン・あらすじ Undo の出自ロールバック、`scn ai context impact_fix_scene` 対応
    - **フロント UI**：`Editor.tsx` / `editorAi.ts` の CRLF 安全 `Text.of(lines)` と執筆モード `rangeTo` の行ID拡張・`replace_line_id` の `expectedBefore` 検証＆カーソル配置・`openSeq`/`inlineSeen` による別作品再適用防止・IME 変換中選択クリア・ライブカーソル位置への続き挿入・4,000 字／混在行IDガード、`EditorWorkspace.tsx` への選択スナップショット／適用済みキーリフトと `currentSceneSummary` ファイル照合、`ContextPanel.tsx` の `visible` 連動と検索バー併用解消、`EditorAiPanel.tsx` のスタブ完了／エラー表示分離・`liveSel` フォールバック廃止、`useAiWorkflow.ts` / `useAiAdapters.ts` / `useCharacterDevStore.ts` のセッション隔離・`runTask` 戻り値照合・影響修正中の他タブ競合ブロック・`expectedUndoId` 厳密照合、`characterDev.ts` / `CharacterImpactTab.tsx` / `ImpactFixDrawer.tsx` の `Object.hasOwn`・`unresolved` fail-closed・`parseImpactScanRequest` 凍結差分＆陳腐化警告・`mergeStoryUndoSteps`・`SynopsisFixResult` 競合再読込＆対象一致検証、`app.css` のサブタブ可変列
  - 確認したこと：`scripts/check-all` 成功（42 秒、Rust 569 件・app 336 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-30 フェーズ5 Wave 0：基盤ファイル分割・補完／定義解決のコア一本化・AI パネル広幅化＆ワークベンチ化（T5-01〜T5-04、D097、人の依頼）

- フェーズ5（Wave 0〜4：`docs/plan/phase5.md`）の土台となる Wave 0（T5-01〜T5-04）を完了した
- 主な変更：
  - **T5-01（巨大ファイルの機能別分割）**：
    - Rust コア：`crates/scn-core/src/ai/connection.rs`（1,579 行）を `connection/{mod,machine,resolve,routing,status}.rs` の 5 モジュールへ分割（公開シンボルと既存パスを 100% 維持）
    - Tauri 層：`app/src-tauri/src/lib.rs`（786 行 → 290 行）から `state.rs`・`analyze.rs`・`prefs.rs` を切り出し、`app/src-tauri/src/ai.rs`（1,385 行）を `ai/{mod,connections,tasks,adopt}.rs` の 4 モジュールへ分割
    - フロント：`app/src/App.tsx`（2,560 行 → 1,871 行）から `app/{useWorkspaceSession,usePanelLayout,useGlobalShortcuts,EditorWorkspace,useCharacterDevStore}.ts*` を、`app/src/preferences/PreferencesScreen.tsx`（1,237 行 → 353 行）から `ConnectionCard.tsx`・`ConnectionOverrideFields.tsx` を抽出
  - **T5-02（補完・定義へ移動の `scn-core` 一本化・X11）**：
    - `crates/scn-core/src/complete.rs` に `CompleteOptions { allow_create_stub }`・`CompletionAction`・行単位の軽量 `complete_line()` を追加、`navigate.rs` に `DefinitionTarget`（`Scene` / `Entry` / `Variable`）・`definition_target_in_buffer()` を追加し、単一パスの `rename::lookup_at_source()` で未登録キャラと曖昧別名を厳密に区別
    - Tauri IPC に `editor_complete`（現在行 `before`/`after` とシーン一覧のみ転送）と `editor_definition`（現在章テキスト＋`PositionMap.utf16ToByte` 変換済み UTF-8 バイト位置）を追加
    - フロント `app/src/editor/{complete,navigate,Editor}.ts*` から重複規則と Lezer 依存ロジックを削除して IPC へ統一し、F12 / ⌘-クリックでシーン・キャラ（話者・`@立ち絵`・`@退場`）・他設定DBエントリ・変数宣言（自動スクロール＆フォーカス）のすべてへジャンプ可能に
  - **T5-03（右パネル広幅化・幅プリセット・Container Queries・AI フォーカスモード）**：
    - `app/src/shell/{layout.ts,PanelLayoutContext.tsx}` と `usePanelLayout.ts` で、全 9 画面の `.ctx-column` 左端にドラッグ＆キーボード操作（左右矢印・`Home`/`End`）対応のリサイズハンドル（`300px` 〜 ウィンドウ幅 65%、中央最小幅 340px 保護）、画面別幅の `localStorage` 記憶、幅プリセット（標準／半々／ワイド）を導入
    - CSS Container Queries（`ctx-panel`：`520px` / `640px` / `720px`、`ai-card`：`420px`）により、広幅時に複数案カードの 2 列グリッドと変更前後の左右 2 カラム差分比較（`.ai-field-proposal`・`.char-dev-diff-item`・`.ai-proposal`）へ自動切替
    - 企画・プロット・設定DB・本文の 4 画面に「AI フォーカス」モード（ショートカット `⌥⌘A`、環境設定キー一覧にも追加）を追加。狭いウィンドウでも左一覧を自動折りたたみして対象 40%：AI パネル 60% の 2 ペインへ切り替え、`Esc`（IME 変換中やオーバーレイ表示中を除く）／再クリック／画面遷移で元のレイアウトへ復帰
  - **T5-04（`AiScreen` の 2 カラム統合ワークベンチ化）**：
    - `"ai"` を `CONTEXT_SCREENS` から外し、「実行の設定」を中央ヘッダ内の折りたたみ詳細へ移して常時 2 カラム化
    - `app/src/ai/{AiScreen.tsx,workbench.ts,CharacterWorkbench.tsx,PlotWorkbench.tsx}` と共有ストア `useCharacterDevStore.ts` により、案内だけの状態を撤廃し、キャラ深掘り（案出し・問い返し・試し掛け合い・見直し・影響確認）・プロット AI・アイデアネタ出し・標準タスクのすべてを対象セレクタ付きで広い中央領域から直接実行・比較・採用・Undo できる統合ワークベンチへ刷新（設定DB・プロット画面と書き込み・Undo・再読込を同期）
  - 品質レビュー（`/tri-review`：Rust/Tauri・フロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：全 6 レビューが品質ゲートを通過。有効指摘を全件修正し回帰テストを追加：
    - **Rust / Tauri**：`editor_definition` の CRLF オフセットずれ解消（UTF-8 バイト位置統一）、`utf16_to_utf8` サロゲート中間切り下げ、`\r` と `\n` 間の補完ガード、`suggest_scene_ids` のゼロ埋め幅上限（20）と `checked_add` によるパニック・既存ID衝突防止、`complete_line` のコメント除外／全角空白／末尾トークン・`_anon_`・完全一致時の `CreateStub` 抑止と曖昧別名時の立ち絵候補抑止、`navigate.rs` の匿名シーン拒否＆非キャラエントリ解決、`story.rs` の不明ファイル時の安全な `null` 返却
    - **フロント UI**：`Editor.tsx` / `navigate.ts` の `PositionMap` 統一・同ファイル `resolvedUtf16`（200ms デバウンスずれ解消）・`visible` 連動と `defSeq` 失効・`button === 0`＋プラットフォーム修飾キー判定・IME ガード、`complete.ts` の前後 `isComposing` ガード・章切替／ドキュメント変更競合破棄・重複 `#sceneId` ガード、`useCharacterDevStore.ts` と `App.tsx` の `settingsVersion` 同期・タスク切替時の Undo／ドラフト／進行中書込保持・単調増加 `undoSeq`、`PlotWorkbench.tsx` / `SceneGraph.tsx` / `PlotAiPanel.tsx` の `onPlotWritten` 同期・`adoptedSkeleton` 整合・`shownSummary`＋`expectedRoute` 検証・Undo 対応・`readSynopses` エラー表示、`workbench.ts` のバインド済みタスク厳密ルーティング（カスタムタスク保護）、`PanelLayoutContext.tsx` / `usePanelLayout.ts` / `useGlobalShortcuts.ts` のドラッグ終了完全クリーンアップ・共通 `hasVisibleOverlay`（`[hidden]` 除外・検索バー／補完ポップアップ考慮）・`FieldInput`/`SceneList` の `Esc` 伝播停止、`VariablesScreen.tsx` の対象行スクロール＆フォーカス、`.ai-proposal` 左右差分 Container Query 追加
  - 確認したこと：`scripts/check-all` 成功（48 秒、Rust 565 件・app 327 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-29 キャラクター深掘りAI（第2段・第3段：T4-40・T4-41、D096、人の依頼）

- キャラクターの大幅見直しを安全に支える第2段（T4-40：方針転換の一括見直し提案・選択採用・スナップショット退避・`FileChange` ベースの原子的 Undo）と、作品全体との整合を確認する第3段（T4-41：設定差分＋コア逆引きによる影響範囲スキャン・該当箇所への直接移動・メモ化）を実装した
- 主な変更：
  - コア（`crates/scn-core`）・CLI（`crates/scn-cli`）：
    - 組み込みタスク2種 `character_overhaul`（`output: field_candidates`）と `character_impact_scan`（`output: impact_findings`、`context: [target_entry, impact_scope, concept]`）を追加（全26タスク・サンプルは無変更）。`scn ai context --change` に対応
    - `FieldCandidatesRequest::Overhaul`（`keep_keys` の厳密検証・変更対象除外）、`Workspace::snapshot_entry`（`ideas/idea-NNN.md` へ `status: 保留`・タグ「設定スナップショット」＋キャラ名・人手出自で排他作成）、`AdoptEdit::Saved` の `changes`/`diffs`/`prior_provenance` 返却、および設定DB専用の原子的ロールバック `Workspace::restore_entry_files`（ファイル内容＋`ai/provenance.jsonl` の出自を途中失敗ロールバック付きで一括復元。物語用の `restore_files` とは責務を分離）
    - `ai/impact.rs` 新設：`diff_entry_texts`／`diff_entry_against_loaded`／`normalize_explicit_diffs`、`compute_impact_scope`（`entry_usage` に加えて話者・立ち絵の無い言及のみシーン［1文字漢字の誤爆ガード・変更前の名前／別名対応］、該当ルートのあらすじ、登場シーンに仕込み・回収がある伏線・関係、紐づく変数を抽出）、`ContextItem::ImpactScope` と `impact_excerpts` の分離（8K 予算で `plot` → `concept` → `impact_excerpts` → `target_related` の順に削り、`impact_scope` は一覧→最小見出しへ段階短縮するのみで削除しない）、閉じた nullable strict JSON Schema の `TaskOutput::ImpactFindings`（6種ターゲットの厳密解決・架空対象や非シーンへの行ID付与は `unresolved: true`）
  - Tauri 層（`app/src-tauri`）：`task_for` の `overhaul`／`impact_findings` 経路、`restore_bible_files`・`snapshot_entry`・非同期 `entry_impact_scope` IPC コマンド、`story::restore_files` の設定隔離
  - フロント UI（`app/src`）：`CharacterOverhaulTab.tsx`（方針転換指示・守る項目・チェック選択一括採用・既定オンの採用前退避＆手動退避・セッション内一括 Undo・影響スキャン導線）、`CharacterImpactTab.tsx`（直近差分／採用前ドライラン／手入力の3経路・AI不要の逆引きサマリ・AI矛盾スキャンの重大度／種類フィルタ・エディタ該当行／他エントリ／プロットあらすじへの直接移動・`ideas/` メモ保存）、`PlotView.tsx` の対象あらすじフォーカス展開、`BibleScreen.tsx` のキュー直列化とプロジェクト切替リセット、`characterDev.ts` の差分・ドライラン・Undo ヘルパー
  - テスト：`crates/scn-core/tests/ai_develop.rs`、`crates/scn-core/tests/ai_context.rs`、`crates/scn-core/tests/ai.rs`、`crates/scn-cli/tests/cli.rs`、`app/test/character_dev.test.ts`（スナップショット `analyze__settings__ai_task_items` 更新）
  - 品質レビュー（`/tri-review`：Rust/Tauri・フロントの2バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の3者並列）：全6レビューが品質ゲートを通過。精査した有効指摘を全件修正し回帰テストを追加：
    - **Rust / Tauri / CLI**：シンボリックリンク脱出の fail-closed 検証（`ensure_inside_root` を設定書込・退避・採用・復元・出自追記へ統一）、`restore_entry_files` の複数ファイル＋出自の完全原子化と `restore_files` からの設定ファイル拒否、`create_idea_as` の排他作成、`snapshot_entry` の改行無損失と同じバージョン読込、`keep_keys` の不明／曖昧ラベル拒否、`impact_scope` の言及のみシーン捕捉・ID話者／本文抜粋・長文あらすじの該当行中心抜粋・`impact_scope` 削除禁止（段階短縮のみ）と `plot` 重複削減、`impact_findings` の空／途中切れ応答での `unread` 保証・厳密ターゲット解決（グローバル行ID乗っ取り防止・非シーン行IDの `unresolved` 化）・nullable strict スキーマ、`entry_impact_scope` の非同期化と全ファイル再読込排除、`scn ai context --change` 未使用時の警告
    - **フロント UI**：`CharacterImpactTab` の無限 IPC 再取得解消（安定参照とプリミティブ依存キー）・エントリ切替時の同期整合ガードと古いキャッシュ検知・未解決行IDフォールバック明示・フィルタ後も安定するメモ保存キー、`BibleScreen` のアンマウント競合防止（`mountedRef`）・`enqueue` 内 `undoByEntryRef` 解決と兄弟状態更新・プロジェクト切替時のキー再マウントと `useAiWorkflow`/`useAiAdapters` の状態リセット＆陳腐化応答破棄・手動保存時の直近差分クリア・ドライラン時の選択ドラフトフォールバック・削除済みエントリ移動時の通知、`CharacterOverhaulTab` の `<fieldset>` 化とキャッシュ済み案の `keep_keys` 強制・退避／出自復元失敗の表面化、`PlotView` の対象ルートあらすじ自動展開とフォーカス、`AiScreen` の実行ボタン保護と `historyStatus` の未読指摘表示、300px 幅カードと折り返し調整
  - 確認したこと：`scripts/check-all` 成功（45 秒、Rust 562 件・app 322 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-29 キャラクター深掘りAI（第1段：T4-39、D095、人の依頼）

- 設定DBのキャラクター画面の右カラムに「逆引き」／「キャラ深掘りAI」のタブ切替を新設し、3つの深掘り機能（観点別・項目別の複数案出し、問い返し→ラフ回答→更新案の1往復フロー、試し掛け合い→口調・口癖への反映案抽出＆アイデアメモ保存）を実装した
- 主な変更：
  - コア（`crates/scn-core`）・CLI（`crates/scn-cli`）：保護された文脈項目 `target_entry`（対象エントリ全文・型の項目定義・相手キャラ。`TRIM_ORDER` で削らない）と、予算超過時に削れる直接関連エントリ節 `target_related`（最大12件、`characters`・`terms` と重複除去）、出力形式3種（`field_candidates`・`entry_questions`・`dialogue`）、閉じた配列 JSON Schema（OpenAI/Codex strict JSON Schema・AGY・ローカル構造化出力対応）、ローカル LLM 出力の柔軟な正規化・カスタム最小型での検証（`ai/develop.rs`）、組み込み5タスク（`character_candidates`・`character_questions`・`character_from_answers`・`character_dialogue`・`character_dialogue_reflect`、全24タスクに拡張・サンプルは無変更）、原子的なモード付き採用 `Workspace::adopt_field_proposals`（置き換え・追記・リスト重複除去・衝突時は無変更・出自 `ai` 記録）、`scn ai context --entry / --partner` 対応
  - Tauri 層（`app/src-tauri`）：`task_for` のリクエスト JSON ルーティング、`adopt_field_proposals` IPC コマンド
  - フロント UI（`app/src`）：`bible/characterDev.ts`（観点プリセットと作品型定義の自動積集合・型別採用モード・リクエスト組み立て・メモ変換）、`bible/CharacterDevPanel.tsx`（3サブタブ・`QuickRun` の `requestKey` によるクラウド事前確認失効・項目別＆案単位まとめて採用・折りたたみ）、`BibleScreen.tsx` の右カラムタブ切替、`AiScreen.tsx` の案内と履歴表示、トークン準拠 CSS
  - テスト：`crates/scn-core/tests/ai_develop.rs`（模擬サーバー5タスク・strict スキーマ・8K 文脈保護・カスタム型正規化・原子的バッチ採用と衝突）、`crates/scn-cli/tests/cli.rs`（`ai context --entry / --partner`）、`app/test/character_dev.test.ts`
  - 品質レビュー（`/tri-review`：Rust / フロントの2バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の3者並列）：全6レビューが品質ゲートを通過。精査した有効指摘を全件修正し回帰テストを追加：
    - **Rust / CLI**：`target_entry`（保護）と `target_related`（トリム可能）の分離と `characters`・`terms` との重複除去、`entry_context` の関連エントリ開示、`set_body` の未終端フロントマター保護、`adopt_field_proposals` のシンボリックリンク脱出防止・不正YAML/ID変更衝突検知・改行コード正規化比較・空白保持追記・無変更時の書込/出自抑止・書込直前ディスク再照合と適用後フロントマター健全性検証・重複/別名衝突・`foreshadow.payoff` 等の型規則、`parse_field_candidates` の単一候補JSON/JSON配列文字列/負数/中黒人名/`/`区切り/カスタム`body`キー優先/確認済み参照解決、`EntryQuestions` の `unread` 二重計上修正、同一キャラ掛け合い拒否、`scn ai context --entry / --partner` 追加
    - **フロント UI**：`useAiAdapters` のタスク厳密一致（誤フォールバック防止）・`(taskId, entryPath)` 別結果キャッシュ（キャラ切替や再実行キャンセルで既存の質問・回答を失わない）・決定/保存状態のリフトと `onSaveIdea` 保存結果分離、`QuickRun` の同期的な `requestKey` 事前確認失効、`BibleScreen` のソース未保存時採用ブロックとクリック時同期 `seen` 取得（`onBlur` 無視上書き防止）、`CharacterDevPanel` の WAI-ARIA タブ＋キーボード操作・`longtext` 非破壊追記既定・競合採用クリア・`選び直す`・掛け合い更新時の古い抽出結果抑止・300px幅折り返し調整、`AiScreen` の非対象タスクの事前確認ボタン無効化と空掛け合い警告
  - 確認したこと：`analyze__settings__ai_task_items` スナップショット（E802 の `output`・`context` 一覧更新）を受け入れ、`scripts/check-all` 成功（23 秒、Rust 557 件・app 319 件・lezer-scn 43 件・vscode-scn 26 件、警告 0、`samples/` は無変更）

### 2026-12-29 Codex CLI・AGY CLI 統合対応（D094、人の依頼）

- 実バイナリ（`codex-cli 0.180.0`・`agy 1.6.5`）のフラグ・JSONL/NDJSON 出力・構造化出力・ログイン確認・モデル一覧を実測したうえで、D093 の定義ファイル不要化・既定有効化方針と統合実装した
- 主な変更：
  - `crates/scn-core/src/ai/cli_common.rs` に共通プロセス管理（PATH 補完・空作業フォルダ・一時フォルダ・Windows `CREATE_NO_WINDOW` / `taskkill /T /F`・行単位ストリーミング・キャンセル／タイムアウト停止）を切り出し、`claude_code.rs`・`codex.rs`・`agy.rs` を並置
  - `connection.rs` の `Via` に `Codex`・`Agy` を追加し、`provider = "anthropic"`・既定 URL の制約（`claude_code_capable`）を撤廃。`cli_paths` で CLI ごとのパスを分離保持し、モデル省略時は CLI の既定モデル（`<cli>（既定）`）を使用。CLI 経由は常にクラウド（行き先 `cli <呼び方>`）扱いとし、キーチェーン非参照・`[cloud] blocked`・`confirm_before_send`・`content_digest` を維持
  - Codex は隔離フラグ一式＋標準入力（`-`）＋OpenAI strict JSON Schema 変換（`--output-schema`。open object の `entries` は省略）＋`codex login status` に対応。AGY は `--input-format stream-json` / `--output-format stream-json`＋`--disable-slash-commands`＋`--sandbox`＋`--json-schema`（`result.structured_output` 優先）＋`agy models`＋`agy login --status` に対応し、仕様上の制限（ツール・MCP・個人設定・会話履歴の完全遮断フラグなし、`max_tokens`/`temperature` 不可）を UI と仕様書に明記
  - 模擬 CLI ハーネス（`tests/codex_cli.rs` 13 件、`tests/agy_cli.rs` 12 件、`tests/claude_code.rs` 10 件）とフロントエンド単体テスト（`app/test/preferences.test.ts`）を追加
  - `/tri-review`（Gemini 独立サブエージェント・Codex・Claude の 3 並列レビュー）を実施し、指摘を全件精査して修正・回帰テストを追加：Unix プロセスグループ停止（孫プロセス孤児化防止）、呼び出しごとの一意非公開空作業フォルダ（`0o700`・終了時削除）、`via_overrides` による呼び方別モデル／トークン分離、旧バージョン Claude Code ブロックの fail-closed 引き継ぎと旧 `cli` パス退避、`destination()` / `content_digest()` への CLI 実行ファイル含有、`--model` オプション注入検証、他プロバイダ鍵環境変数の除去、64 KiB 超 stderr の EOF 吸い上げ、非 UTF-8 安全 stdout、固定期限 linger 停止、stdin 配送検証、Codex スナップショット正本再構成・空応答拒否、AGY `init.permission_mode == "request-review"` 検証・`result: null` 拒否・ANSI/ノイズ耐性モデル一覧、構造化 JSON への `<think>` 誤除去防止、`ai_prepare` の `sends_structured_output` 正確化、フロントエンドの CLI 予算継承整合・`CliCheckRecord` 照合・`viaBusy` 競合防止・`modelList` 読込漏れ防止

### 2026-12-29 開発ビルド・テストの高速化と巨大ファイルの分割（人の依頼）

- 背景：`target/debug/deps/` に約 84.5 万個の `.rcgu.o`（リンク数上限 65,535・ディレクトリ 27 MB）が蓄積し、44 本の結合テストバイナリ・AI テストの macOS `SCDynamicStore` / XProtect 遅延・巨大ファイル（`lib.rs` 4,760 行、`App.tsx` 4,813 行）が開発ループのボトルネックになっていた
- 実施した対策（小刻みな 4 コミットで段階的に反映）：
  1. **開発プロファイル最適化＋`target/` クリーン＋AI/CLI テスト遅延解消**（`aaf8ff3`）
     - `target/` を削除し `target/.metadata_never_index` を配置して Spotlight 対象から除外
     - `Cargo.toml` に `[profile.dev] debug = false`・`[profile.dev.package."*"] debug = false` を設定（macOS / Windows 両対応で `.rcgu.o` 蓄積を抑止。必要時は `CARGO_PROFILE_DEV_DEBUG=line-tables-only` で一時有効化）
     - `scripts/check-all`・`scripts/check-all.ps1` の `cargo test --workspace` に `--lib --bins --tests` を追加（空の doctest 3 件を省略）
     - `crates/scn-core/src/ai/client.rs` で `conn.cloud == true` でもループバック／LAN（`is_local_host`）宛ては `.no_proxy()` を指定し、macOS の OS プロキシ解決による約 17 秒待ちを解消（`tests/ai.rs` 16.85s → 0.82s、`tests/ai_run.rs` 17.09s → 0.02s）
     - `crates/scn-core/tests/claude_code.rs`（Unix）で模擬 CLI をハードリンクからシンボリックリンク＋`argv[0]` 判定へ変更し、macOS の初回バイナリ走査による約 9.3 秒待ちを解消
  2. **`scn-core` 結合テスト 43 本を単一バイナリ `integration` に統合**（`94db458`）
     - `crates/scn-core/Cargo.toml` に `autotests = false` と `[[test]] name = "integration"` を設定（自前ハーネスの `claude_code` のみ独立維持。44 本 → 2 本）
     - `crates/scn-core/tests/integration.rs` にスナップショット名を `<mod>__<name>.snap` に保つマクロを用意し、既存スナップショット 210 件を無変更のまま維持。`tests/plugin.rs` の自己呼び出し名を `plugin::child_command` に更新し、Unix ではシンボリックリンクを使用
     - `CLAUDE.md` に開発中の個別確認（変更対象のみ実行し `scripts/check-all` はコミット前 1 回に限定）、`[profile.dev]`、Spotlight 除外、`caffeinate -i`、10〜15 ファイル単位の分割コミット方針を追記
  3. **Tauri バックエンド `app/src-tauri/src/lib.rs` の 6 モジュール分割**（`5f3511e`）
     - 4,760 行 → `lib.rs`（782 行）・`story.rs`（785 行）・`settings.rs`（770 行）・`export.rs`（716 行）・`ai.rs`（1,313 行）・`ai_auto.rs`（540 行）に機能別分割。全 123 個の Tauri IPC コマンド名は完全一致を検証済み
  4. **フロントエンド `app/src/App.tsx` の機能別フック分割**（`a6067a6`）
     - 4,813 行 → `App.tsx`（2,557 行）＋ `app/src/app/` 配下 9 モジュール（`helpers.ts`・`commands.ts`・`useStage2.ts`・`useProjectSearch.ts`・`usePreviewController.ts`・`useRenameAndChapters.ts`・`useAiConnections.ts`・`useAiWorkflow.ts`・`useAiAdapters.ts`）に抽出。`pnpm -C app build`（Vite 179ms）も通過
- 確認したこと（改善前 → 改善後）：
  - `target/debug/deps`：約 84.5 万ファイル（27 MB）→ 2,312 ファイル（74 KB、`*.rcgu.o` = 0 件）
  - `scn-core` 結合テスト 402 件：6.35 秒（`cargo clippy -p scn-core` 2.81 秒、`cargo clippy -p scn-app` 1.04 秒）
  - `scripts/check-all`（初回 `scn-cli`/`scn-lsp` ビルド込み）：4 分 22 秒〜35 分 19 秒 → **43.75 秒**（Rust 525 件、app 310 件、lezer-scn 43 件、vscode-scn 26 件、警告 0）。`samples/` は無変更
- 品質レビュー（`/tri-review`：Rust / フロントの 2 バッチ × Gemini 敵対的サブエージェント・Codex CLI `gpt-6.3-astra`・Claude CLI `opus` の 3 者並列）：
  - Tauri 6 モジュール分割および `App.tsx` 9 モジュール分割はいずれも新規機能リグレッション 0 件を確認
  - 指摘の修正と回帰テスト追加：
    - **High**（Gemini Rust）：単一バイナリ化した `integration` 内で `parse.rs` の `insta::glob!` がプロセス大域の `GLOB_STACK` を共有し並列実行時に他モジュールの失敗誤帰属・握り潰しを起こす問題を、スレッドローカルな `with_settings!` ループへ置換し `insta` の `glob` feature を削除して根絶
    - **Medium**（Codex + Gemini Rust）：`ai/client.rs` の `conn.cloud == true` 時 `.no_proxy()` 例外を `is_local_host`（LAN/`*.local` を含む）から新設 `is_loopback_host` に絞り、LAN 内の企業ゲートウェイ向けプロキシ設定を維持（単体回帰テスト `os_proxy_bypass_only_applies_to_local_connections_and_loopback` を追加）
    - **Medium**（Claude Rust）：`autotests = false` でのテストファイル追加漏れを防ぐ `every_test_file_is_registered` テストを `tests/integration.rs` に追加、`CLAUDE.md` に手順を明記
    - **Low**（Codex + Gemini + Claude Rust）：`claude_code.rs` の親なし `argv[0]` 解決（回帰検証追加）、`tests/ai.rs` の通常呼び出しアイドルタイムアウトを 400ms → 5s に緩和、`scripts/check-all*` に doctest 除外コメントを追記
    - **フロント＆既存ライフサイクル修正**（Codex + Claude + Gemini Frontend）：React 19 非推奨 `MutableRefObject` → `RefObject` 統一、変換中に積まれた複数 `workspace-changed` の競合・追加ファイル上書き防止（`applyWorkspaceChanges` 抽出＋回帰テスト 2 件）、章削除時の `latest.current.currentFile` 同期更新、`runAuto` のプロジェクト切替キャンセル＆ガード、`useAiConnections` の接続テスト終了判定 `aiRunning.current !== run` 修正・`openSeq` 対応、`load()` 時の `parseBuffer` 世代無効化、`useProjectSearch` の `needRanges` 世代ガード、`docs/progress.md` の D093 記載修正
  - 再検証：対象クレート・パッケージのみ再実行（`cargo clippy --workspace --all-targets -- -D warnings` 警告 0、`cargo test -p scn-core --lib --tests` 467 件合格、`pnpm run lint` 警告 0、`pnpm -C app build` 成功、`pnpm -C app test` 312 件合格）

### 2026-12-29 D093 AI接続・タスクの定義ファイル不要化とデフォルト有効化（人の依頼）

- 決定：`docs/decisions.md` の D093。`project.toml`・`ai/*.yaml` を一切書き換えずに全AI機能をローカル／クラウド両対応で即使えるようにし、クラウド送信は既定で許可し、送信前の毎回確認は既定でオフ（1クリック実行。使う側の責任、環境設定から任意で無効化・毎回確認をオン可）にした。仕様 `docs/spec/project-files.md`、ガイド `docs/guide/app.md`・`docs/guide/scn.md`、`README.md`、`CLAUDE.md`、`.claude/rules/` を更新
- コア（`scn-core`・`scn-cli`）：
  - 組み込み接続先 `local`（`openai-compatible`、`http://localhost:11434/v1`）と `cloud`（`anthropic`、`https://api.anthropic.com/v1`）を常時提供（`effective_decls_for`）。破損した `[ai.<名前>]`（`Settings.broken_ai`）は組み込みで置き換えず誤りとして示す
  - 組み込み19タスクを `effective_tasks_for` で自動補完（作品側の `ai/*.yaml` を優先し、破損した `Project.broken_ai_tasks` は組み込みで置き換えず拒否）
  - 端末設定 `ai.toml`（一時ファイル経由の原子的書き込み）に `active_connection`・`[connections.<名前>].provider`・`[cloud].blocked`・`[cloud].confirm_before_send`（既定 `false`）を追加（旧 `allowed` は互換読み込み）。`provider` 切替時は旧プロバイダの URL・モデル・トークン上限・構造化出力を引き継がない
  - タスク接続先の解決順を「個別上書き → 一括 `active_connection` → タスク定義 `model` → 既定接続先（作品宣言を優先、無ければ `local`）」にし、明示指定が無い場合だけ未設定（モデル未設定・仮モデル名 `[…]`・キー不足・送信無効）から設定済み接続先へ自動フォールバック（送信無効のクラウドからはローカルのみ）。未知接続先・破損定義・不正 URL・キーチェーン読取エラーはフォールバックせず、仮モデル名の実行も拒否。個別上書きは一括切替で消さず保持
  - `/models` 一覧取得をクラウド OpenAI 互換と Anthropic（`limit=100`・`after_id` ページング対応）にも拡張（HTTP+キー拒否・無効化拒否・リダイレクト非追従を維持）。`run_task` は `confirm_before_send = false` でも明示ダイジェスト不一致は `Unconfirmed` で拒否
- Tauri（`app/src-tauri`）：`AppState.ai_settings_lock` で `ai.toml` 読み書きを直列化。`ai.toml` 破損時は fail-closed（実行・テスト・一覧・保存を拒否）。`set_ai_active_connection`・`clear_ai_task_connections`・`set_ai_cloud_confirm` を追加。`ai_test` の `confirmed_destination` 照合、`ai_prepare` の `destination` 返却、キーチェーン参照の `spawn_blocking` 化、`ai_summarize`・`AppAutoHost` での実行中 `ai.toml` 再読込と接続先ドリフト／確認変更時の停止を実装
- フロント（`app/src/`）：タイトルバーの AI ポップオーバー・環境設定・AI実行画面に全タスク一括切替と個別上書き一括解除を追加。環境設定に接続の種類（`provider`）上書き・クラウド送信前確認トグル・モデル一覧読込（ローカル／クラウド）を追加。`QuickRun` にその場での接続先切替を追加。`App.tsx` で `aiConnections`・`aiTaskList` を連番付き `refreshAi` で同期更新し、設定変更中の競合や古い事前確認（`preparedFor` の `destination` 照合）・未保存 API キー誤保存・`AutoPanel` のタスク別確認トークン漏れを防止
- 品質レビュー（`/tri-review`：Gemini 敵対的サブエージェント + Codex CLI `gpt-6.3-astra` + Claude CLI `opus` の3者並列）：全3者が品質ゲートを通過。破損 `ai.toml` の fail-open、破損 `ai/*.yaml` / `[ai.*]` の組み込みマスク、一括切替による個別上書き消失、provider 切替時のモデル／トークン上限引き継ぎ、接続先変更時の古い事前確認・未保存キー誤保存、`ai_test`／`ai_auto`／`ai_summarize` の確認抜け・実行中設定変更、Anthropic `/v1/models` ページング、`QuickRun` 重複ラベル、キーチェーンエラーのフォールバック誤認などを全件修正し、回帰テストを追加
- 確認したこと：`scripts/check-all` 成功（Rust 525件、app 310件、lezer-scn 43件、vscode-scn 26件、警告0）。`samples/` は無変更

### 2026-10-10 T4-38 プロットへの AI 支援2（人の依頼。D092）

- 仕様：9節に出力の形 `plot_candidates`（カード案）、文脈の項目 `plot_order`（プロットの並び。あらすじのすぐ後、削るのはあらすじの1つ前）、組み込みのタスク19（`plot_alternatives`・`plot_review`。`idea_brainstorm` の文脈に `plot`）、カード案・プロットの点検・ルートを添えたネタ出しの書き方。8節のネタ出しに、プロット表示からは採用で足すこと
- コア：`TaskOutput::PlotCandidates`、`ContextItem::PlotOrder`、`AiTask.target_at`、`ai::PlotAt`・`PlotRequest` の `at` と `count`（1〜5、既定3）・`PlotCandidate`・`parse_plot_candidates`（複数行の要約は1行に）・`plot_order_text`（列ごとのカードの並び・数・字数・出口、伏線の位置と、同じ列で回収が先かどうか、案を出す位置の ★）、`RunOutcome.plot_candidates`、構造化出力の形。`IdeaRequest.route`（依頼に対象のルート、文脈のあらすじもそのルート）。`flowedit::StubMeta` と `Workspace::add_stub_with`・`stub_preview_with`（`status: ai-draft` で足す）。`Workspace::add_ai_ideas` の `adopted`（採用のメモ）。ひな形 `plot_alternatives.yaml`・`plot_review.yaml` と両サンプルのコピー。CLI の `scn ai context --route` がカード案（`--scene` を差し替えるカードに）とネタ出しにも効く
- スナップショット：`ai_context__houkago_plot_alternatives`・`plot_review` を足し（プロットの並びの列・字数・出口・伏線を読んで確認した）、`idea_brainstorm` にあらすじの節が入ったのを確認して受け入れた
- Tauri：`task_for` がカード案の依頼（JSON）を読む、`add_stub`・`stub_preview` の `ai_draft`、`add_ai_ideas` の `adopted`
- フロント：`graph/PlotAiPanel.tsx` を、あらすじ・カード・点検・ネタ出しのまとまりに分けた。カード案（選んだカードの後ろ・前・差し替えと数。前後の案は `StubDialog` の `candidate` で書く行を見せてから `aiDraft` で足す。差し替えは今／案と「この要約にする」）、点検の指摘（シーンを押すとカードを選ぶ）、ネタ出し（`IdeaBrainstorm` の `route`。採用のメモにし、列のルートをタグに）。`ai/model.ts` の `plotCandidatesArg`・`plotRequestAt`・`ideaRequestArg` の `route`・`ideaRequestRoute`、`graph/plot.ts` の `plotAtText`。AI実行の画面ではカード案のタスクを案内して実行させない。企画の画面のネタ出しは、ルートを添えずに依頼した結果だけを見せる
- 確認用のページ（実行を模擬）で確認したこと：s021 を選んで「後ろに入るカード」の案 → 「ここに足す…」で題名と要約の入った欄（「AIのカード案を足す（s021 の後ろ）」、書き込む行に `status: ai-draft`）→ 足すと s021 の後ろに入り取り消し履歴に追加される。s014 の差し替えの案（今と案、「この要約にする」でカードの要約が変わる）。点検の指摘（s030 を押すとカードを選ぶ、無いシーンは押せない）。紬の列のネタ出し（依頼に `route: 紬`、選んだ候補が `#紬` の採用のメモとして未配置に出る）。結果は依頼した列にだけ出る
- plan-reviewer の指摘で直したこと：E802 の項目の一覧に `plot_order` が入ったスナップショット（`analyze__settings__ai_task_items`）を確認して受け入れた。プロットの並びの内訳で、本文の無い AI下書きをスタブにも数えていた（行のラベルと同じ決め方で数える。テストを足した）。`plot_order` を文脈から削らない（入らなければ実行しない。R245 を直した。テスト `plot_order_is_not_trimmed`）。`start_scene` の無い作品で最初のシーンより前にスタブを足すと開始シーンが通知なしに変わる（動かすときと同じく拒否する。R249。挿入位置・カード案・未配置のメモに効く。T4-34 のテストは開始シーンを書いた作品にし、`stub_keeps_start_scene` を足した）
- 確認したこと：`cargo test -p scn-core --test ai_plot`（21件）・`--test ai_context`（14件）・`--test flowedit`（21件）、`pnpm -C app test`（308件）、`scripts/check-all`（成功。Rust のテスト519件、app 308件、lezer 43件、VS Code 拡張 26件、警告0）
- 人の確認：H61

### 2026-10-10 T4-37 プロットへの AI 支援1（人の依頼。D092）

- 仕様：9節に出力の形 `plot`（生成は空いていれば書き、あれば案。提案はいつも案）、組み込みのタスク17（`draft_plot`・`plot_sync`。`route_skeleton` の文脈に `plot`）、あらすじと「あらすじをカードに分割する」（採用しなかった候補へのジャンプは書かない）
- コア：`TaskOutput::Plot`、`ai::PlotRequest`・`with_plot_request`（対象のルートと方向性を依頼に、`target_route` で文脈のあらすじもそのルート）・`parse_plot_text`・`adopted_skeleton`、`RunOutcome.plot`、出力の指示。`Workspace::write_plot_draft`（空いていれば書いて出自 ai、あれば案）・`adopt_plot_draft`（案の採用。無ければ作る。出自 ai）。あらすじの書き込みを人と AI で分けた（`write_synopsis_as`）。ひな形 `draft_plot.yaml`・`plot_sync.yaml` と両サンプルのコピー、`route_skeleton` の文脈。CLI の `scn ai context --route` があらすじのタスクにも効く
- スナップショット：`ai_context__houkago_draft_plot`・`plot_sync` を足し、`route_skeleton` にあらすじの節（企画書のすぐ後）が入ったのを確認して受け入れた
- Tauri：`task_for` があらすじのタスクの依頼（JSON）を読む、`write_plot_draft`・`adopt_plot_draft`、`write_ai_skeleton` の `adopted`（選んだ候補だけ。前と後を返す）
- フロント：`graph/PlotAiPanel.tsx`（右パネルの「プロットのAI」：列、方向性、3つの実行、結果（書いた・今／案・候補））、骨格の候補を列に点線のカードで重ねる（PlotView の `candidates`）、App の `runTask` にあらすじの下書きを書く分岐と骨格を書かずに候補として持つ分岐（`SkeletonTarget.preview`）、`plotRequestArg`・`plotRequestRoute`
- 確認用のページ（実行を模擬）で確認したこと：選んだカードの列が初めに選ばれる、下書きの「今／案」と採用（`adopt_plot_draft`）、骨格の候補が列に点線のカードで出る、選んだものを足すと列に入り取り消し履歴に追加される、書く章の初めの値がその列のカードのある最後の章になる（最後の章になっていたのを直した）
- plan-reviewer の指摘で直したこと：前の回の結果が新しく依頼した列に出て、骨格では違うルートで書けてしまう（結果に依頼した対象と「候補として持った」かを持たせ、依頼した列にだけ見せる。実行中は隠す。結果の部品は回ごとに作り直す。`plotResultOf`・`skeletonResultOf` にテスト）、AI実行の画面からあらすじのタスクを実行すると結果が見えずにルートの無いあらすじを作る（AI実行の画面では案内を出して実行させない。履歴の文に「あらすじを書きました／案」）。あわせて、ルートの無い列では骨格を頼めないようにした、あらすじを書けなかった理由を結果に残す、候補を1枚ずつ足せる（足したものを除いて残す。全部を足したら閉じる）、前に作った作品に「タスクの定義を足す」、本文が空のあらすじのファイルに書くテスト
- 完了条件の「送る前の確認」は、今の `QuickRun` をそのまま使うので確認用のページでは見ていない（計画書の完了条件に書き添えた。H60）
- 確認したこと：`cargo test -p scn-core --test ai_plot`（16件）、`pnpm -C app test`（plot 15件）、`scripts/check-all`（成功。Rust のテスト512件、app 304件、lezer 43件、VS Code 拡張 26件、警告0）
- 人の確認：H60

### 2026-10-10 T4-36 あらすじと未配置（人の依頼。D092）

- 仕様：`docs/spec/project-files.md` に16節「あらすじ（`plot/`）」（`plot/*.md`、フロントマターの `route` で列と結ぶ、同じルートは先のもの、読めないものは通知して読み飛ばす、本文は自由な Markdown、作るときの名前、出自）。1節の木、8節（未配置から置く昇格）、9節（出自のファイル、文脈の項目 `plot`、並べ方と削る順）
- コア：`synopsis` モジュール（読み方、作るときの名前と内容）。`Workspace::write_synopsis`（本文だけを差し替える・seen で比べる・同じルートは作らない・人が AI の本文を直したら `ai-edited`）。ファイルの監視（`Change::Plot`）、`restore_files` にあらすじ、`provenance::is_field_file` に `plot/`。`Promotion::Scene` に `place` と `route`（未配置から挿入位置へ）。文脈の項目 `plot`（対象のルート（`AiTask.target_route`。`with_route` が入れる）、無ければ今のシーンのルート、どちらも無ければすべてを列の順に。企画書のすぐ後、削るのは企画書の1つ前）
- 試験用の設定ファイル（`tests/fixtures/settings/ai_task_items/ai/items.yaml`）が知らない項目の例に `plot` を使っていたので `plotline` に替え、スナップショットを受け入れた（通知の文に全部の項目が並ぶ）
- サンプル：`samples/houkago/plot/akari.md`（route 灯。新しいファイルの使用例）
- Tauri：`read_synopses`・`write_synopsis`、`promote_idea` がスタブにしたときにメモと章の前と後を返す
- フロント：`plot.ts`（列にあらすじ、シーンの無いルートのあらすじは列を足す、`unplacedIdeas`）、`PlotView`（列の上の `SynopsisBox`、左の未配置の欄、メモのドラッグと「置く」）、`StubDialog` のメモの形（題名はメモの最初の文、要約はメモの最初の行）、`RouteDialog`（「＋ ルート」）、`SceneGraph`（あらすじとメモを読む、書く、置く。取り消し履歴に追加する）、App（`plotVersion`）
- 確認用のページで確認したこと：未配置の欄（採用のメモ1枚、保留の切り替え）、あらすじの欄（共通は「書く」、灯は初めの行）、打って欄を離れるとあらすじを作る（`route: 共通`）、メモの「置く」→「ここへ動かす」→「メモを置く（s013a の後ろ）」の欄（題名・ルート・要約・書き込む行）→ 置くと灯の列の s013a の後ろに入り、取り消し履歴に追加される、「＋ ルート」（同じ名前は拒否する、湊の列ができる）。作ったあらすじの欄がたたまれる（部品の key がファイルで変わっていた）のを直した
- plan-reviewer の指摘で直したこと：BOM 付きのあらすじがいつまでも書けない（内容をそのまま持つ）、あらすじを打っている間の外部の変更を通知なしに上書きする（seen は打ち始めたときの内容、競合したら今の内容を見せて選ばせる）、企画の画面で採用にしたメモが未配置に出ない（画面を見せるたびに読み直す）、メモを置く欄で見せる要約と書く要約が違う（`memoSummary`。コアの `summary_line` と同じ）。あわせて、あらすじのルート名の前後は半角空白とタブだけを除く（メタ情報の値と同じ）、サンプルの README に `plot/`
- 確認したこと：`cargo test -p scn-core --test synopsis`（6件）、`scripts/check-all`（成功。Rust のテスト508件、app 302件、lezer 43件、VS Code 拡張 26件、警告0）
- 人の確認：H59

### 2026-10-10 T4-35 動かす・消す・取り消す（人の依頼。D092）

- コア：`Workspace::move_scene`（シーンのブロックを章の中・章をまたいで動かす。別の列ならルートの行を直し、改行は行き先にそろえ、ブロックの後ろの空行をそろえる。読み直して、辺が変わらない・開始シーンが変わらない・誤り（E）が増えない（動かす章の合計）ことを確認する。別のルートへ動かしたらフロー図の位置を除く）、`delete_stub`（スタブだけ。メモに残す（保留、題名・要約・元の行）。入ってくるジャンプは消さない。章を書けることを先に確認し、書けなければ作ったメモも消す。フロー図の位置を除く）、`restore_files`（すべてのファイルが書いた後のままのときだけ、書いたときと逆の順に前に戻す。本文の章とアイデアメモだけ）。それぞれに見せるもの（`move_scene_preview`・`delete_stub_preview`）と前と後（`FileChange`）。`flowedit` にブロックの置き方（`placed_block`・`moved_block`・`without_block`）、`layout::remove_layout_key`
- Tauri：`move_scene_preview`・`move_scene`・`delete_stub_preview`・`delete_stub`・`restore_files`（本文の章を書くものは `refuse_during_auto`）。`add_stub`・`edit_scene_card` も前と後を返す
- フロント：`graph/plot.ts` に `neighborSlot`（Alt+↑↓）・仮のカード・`routeChangeFor`・`pushUndo`。`graph/PlotView.tsx` にドラッグ（ポインタのイベント。依存は足さない）・「動かす」の後に挿入位置を選ぶ・Alt+↑↓・「消す」（スタブだけ）・仮のカード（「このIDでスタブを作る」）・⌘Z。`graph/PlotDialogs.tsx`（動かす・消す前の確認）。`SceneGraph` に取り消し履歴（50段）と「取り消す」、除いた位置の扱い、メモを書いたら企画の画面へ通知する（`onIdeasWritten`）
- 仕様：`docs/spec/project-files.md` の8節（消したスタブのメモ）と10節（`layout.json` の例外。R235）
- 確認用のページで確認したこと：スタブを選ぶと「動かす」「消す」、消す欄（消す行・残すメモ・入ってくるジャンプ）、消すと仮のカード（s012 のセル）と企画の画面への通知、取り消すと戻る（フロー図の位置も）、「動かす」の後に「ここへ動かす」（22の挿入位置）と動かす欄（抜き出す行・書き込む行・ルートの修正）、Enter で動かすと列が変わる、Alt+↓ で「s014 の後ろ」、ドラッグで落とすと動かす欄（落とした後も選んだまま）
- plan-reviewer の指摘で直したこと：誤り（E）を持つシーンを章をまたいで動かせない（章ごとでなく合計で比べる）。消すのに失敗してもメモが残る（章を先に確認し、失敗したらメモを消す）。取り消しの書く順（逆の順に）。`start_scene` の無い作品で開始シーンが通知なしに変わる（拒否する。R241）。開始シーンのスタブを消すときの通知。ドラッグ中の pointercancel。仮のカードの置き場所を R240 に記録した
- 確認したこと：`cargo test -p scn-core --test flowedit`（20件）、`scripts/check-all`（成功。Rust のテスト502件、app 299件、lezer 43件、VS Code 拡張 26件、警告0）
- 人の確認：H58

### 2026-10-10 T4-34 プロット表示（人の依頼。D092）

- 人の依頼（2026-10-10）で、プロットの工程（T4-34〜T4-38）を計画に足した（D092、推奨案は R224〜R239）。人の判断：共通の列は開始シーンのルート（予約語の `common` は作らない）、動かし方は置いてから確認する、T4-38 まで止まらずに続ける
- コア：`flowedit::StubPlace`（章の末尾・シーンの直前・直後）と `stub_text`（見出しと `summary`・`route`）。`Workspace::add_stub`・`stub_preview` に `route` と `place` を足した（今の呼び出しは章の末尾のまま。`ideas::stub_scene` も `stub_text` に任せる）。`edit_scene_card`（見出しの題名は `set_heading_title`、要約は `ai::set_meta_line`、空なら `remove_meta_line`。値は `meta_value` で確認し、書いた後に読み直して、書いたとおりに読めない（行IDと読み違えるなど）か章の誤りが増えるなら書かない）。`assist::scene_options`（選択肢の数。入れ子も）を、Tauri の表示に必要なデータのシーンに `choices` として足した
- Tauri：`add_stub`・`stub_preview` に `route`・`place`、`edit_scene_card`（`refuse_during_auto`）
- フロント：`graph/plot.ts`（列・レーン・セル・カード・挿入位置。テストは `app/test/plot.test.ts`）、`graph/PlotView.tsx`（カード、その場で直す、挿入位置）、フローのヘッダーバーの切り替えは「ルート・章・シーン｜プロット」の1つ（R239。別にすると 1280 の幅でバーに入りきらない）。`StubDialog` に、挿入位置から開くときの章・位置・ルート（欄の「あらすじ」は「要約」に呼び直した。あらすじは `plot/` の名前にするため）。選んだシーンは App の `flowScene` を正にし、フローで人が選んだときだけ本文の画面のファイルとカーソルを合わせる（`goTo` の `stay`、エディタにフォーカスを入れない `Focus.quiet`）。本文の画面でカーソルのシーンが変わると `flowScene` もそれにする
- 確認用のページ（Vite でフローの画面を houkago のデータで描き、Tauri の呼び出しを模擬。コミットしない）を内蔵ブラウザで開いて確認したこと：列（共通 4枚・灯 6枚・紬 3枚）と章のレーン、カード（マーク・字数・出口・選択肢・入口・開始とエンドのラベル）、空のセルの挿入位置、選ぶと右パネルに詳細、選んだカードの題名と要約をその場で直す（内容を選んだ状態で開き、Enter で1回だけ書く、Esc でやめる）、選んでいないカードのダブルクリックで本文を開く、挿入位置からの欄（位置・決まった章・ルート・書き込む行）と足したカードが位置に入ること、保存していない章のレーンの通知と押せない挿入位置、グラフとの切り替え、1280 の幅でのレーン（グラフで 880px。実際のアプリのレーンは約 916px）。本文の画面との選択の共有は実際のアプリで確認していない（この端末の画面操作の許可が無いため。H57）
- plan-reviewer の指摘で直したこと：選んだシーンの共有で、関数の同一性が変わるたびに選択が2つのシーンを行き来し、カーソルが引き戻される（選択を App の1つに持ち上げ、`selectFlowScene` の同一性を変えない）。章の粒度の概要の「選ぶ」で違うシーンが選ばれる（同じ直しで）。題名が空の見出し（`## #s01`）の題名を直せない（`set_heading_title` を仕様書5節の読み方に合わせ、テストを足した）。選んでいないカードの題名のダブルクリックで本文が開かない
- 確認したこと：`cargo test -p scn-core --test flowedit`（12件）、`--test assist`（9件）、`scripts/check-all`（成功。Rust のテスト494件、app 294件、lezer 43件、VS Code 拡張 26件、警告0）
- 人の確認：H57

### 2026-10-10 T4-33 縦書きビューのルビで、親文字が行からずれる（人の報告の修正）

- 人の報告：縦書き表記で、ルビがあるとルビが無い文字と縦方向がずれる
- 原因：WebKit の縦書きの `ruby` 要素は、親文字とルビをまとめて行の中央に置くので、親文字がルビの幅の半分だけ行の外側（左）へずれる。デバッグのビルドの .app で houkago の縦書きの2ページ目を撮り、画素で測った（「乱《みだ》」の親文字だけが約4.5px 左）
- 直し：`VerticalView` のルビを `ruby` 要素でなく、親文字の `span`（`.v-ruby`、`position: relative`）とルビの `span`（`.v-rt`、絶対位置、字の中心から字の幅の半分だけ右、縦は親文字の中央）にした。ルビは行の並びに入らないので、長いルビは前後の字の横へはみ出す。直した後に同じページを撮って計測し、親文字がほかの字と同じ線（x 95..123）に並び、ルビが親文字の右（x 126..137）の同じ高さ（y 312..338）にあることを確認した
- 画面の確認：人の確認（H56）

### 2026-10-10 T4-32 GitHub Releases、作品の改行のそろえ方、VS Code 拡張の LICENSE（人の依頼。D091）

- 人の判断：載せるものはアプリ・`scn`・VS Code 拡張、macOS は Apple Silicon だけ、Windows は x64 と ARM64、CI が下書きを作り人が公開する。インストーラーと署名は一旦無し。バージョンは 0.1.0
- `scn new` の `.gitattributes` に `* text=auto eol=lf`（規約に、前に作った作品への足し方を書いた）。`docs/guide/scn.md` の組み込みの AI タスクの数を15に直した（T4-29 で増えていた）
- VS Code 拡張：フォルダに LICENSE のコピーを置き、パッケージの手順を `npx @vscode/vsce@4.0.0 package --no-dependencies` にした（パッケージに `extension/LICENSE.txt` が入ることを確認した）
- リリースの CI（`.github/workflows/release.yml`）：バージョンを確認する（`.github/scripts/version.py`）→ macOS（`tauri build --bundles app`、ad-hoc の署名を `codesign --verify` で確認する）・Windows x64 と ARM64（x64 のランナーで `--target`、`--no-bundle` の exe を `scn-studio.exe` に）・VS Code 拡張（ubuntu）→ タグなら下書きのリリース（`SHA256SUMS.txt`、説明は `.github/release-notes.md`）。`tauri.conf.json` に ad-hoc の署名（`bundle.macOS.signingIdentity: "-"`）と著作権を足した。Windows は C のランタイムを静的にリンクし（`+crt-static`。VC++ の再頒布可能パッケージの無い機械でも動くように）、`dumpbin /dependents` で VC のランタイムの DLL に頼っていないかを確認する
- plan-reviewer の指摘で直したこと：Windows の `scn.exe`（と ARM64 のアプリ）が VCRUNTIME140.dll に頼っていた（`+crt-static`）。手動で動かしたときはタグを選んでもリリースを作らない。縦書きのルビの `-webkit-user-select`。リリースの手順に `Cargo.lock`。作品の `.gitattributes` で書き出したもの（`export/`）を変えない。H56 に Windows も
- 説明：README に「ダウンロード」、CONTRIBUTING に「リリースの作り方」、CLAUDE.md のコマンドにリリース、アプリの使い方の「はじめに」
- 試しに手動で動かして（リリースは作らない）、すべての組み方が成功した。落とした成果物で確認したこと：ZIP の内容（フォルダに .app か exe と LICENSE）、macOS の .app の署名（`adhoc,runtime`、`codesign --verify --deep --strict` が通る、arm64）、macOS の `scn` が動く（`scn --version` が 0.1.0、`scn check samples/amayadori` が0件）、.vsix に LICENSE、Windows の exe が VC のランタイムの DLL に頼らない（`dumpbin /dependents` に vcruntime・msvcp が無い。UCRT だけ）
- タグ `v0.1.0`（30a35a9）を push して、下書きのリリース「scn-studio 0.1.0」ができた（ファイル8つ：アプリ3・`scn` 3・.vsix・`SHA256SUMS.txt`。説明のバージョンも埋まった）。公開は人がリリースのページで行う（H55 の確認の後）
- 人がリリースのページから公開した（2026-10-10 03:28 UTC。https://github.com/zredjet/scn-studio/releases/tag/v0.1.0。最新のリリース）

### 2026-10-10 T4-31 GitHub への公開と CI、ドキュメントの整備（人の依頼。D090）

- 人の判断：MIT、CI は macOS と Windows、ブランチは `main` に改名（どれも推奨案）。人の依頼で、README などのドキュメントを整え、要らないファイルを上げず、アイコンを人の用意したもの（案 3b「原稿用紙」）にした
- 公開の前の確認：履歴（95 コミット）にキーやトークンは無い（テストの偽のキー `sk-ant-secret-0123456789` だけ）。作者は GitHub の noreply のアドレス。手元のパスやメールアドレスは無い。追跡しているファイルは、ソース・テスト・サンプル・資料・アイコンだけ。手元だけのファイル（`.vscode/`、`mise.toml`、`samples/houkago/layout.json`）は `.git/info/exclude` に、サンプルの書き出したもの（`export/` の下の pdf・epub・tyrano・utage・xlsx・収録の基準）は `.gitignore` に足した
- `LICENSE`（MIT）と、Cargo（`[workspace.package]` の `license`・`repository`）と package.json の `license`（VS Code 拡張は `UNLICENSED` から MIT に）
- CI：`.github/workflows/ci.yml`（macOS と Windows で `scripts/check-all`。actions/checkout v7、pnpm/action-setup v6、actions/setup-node v7（Node.js 24）、Swatinem/rust-cache v2）
- ドキュメント：README を書き直し（概要と英語の要約、特長、画面の画像、`.scn` の例、動作環境、ソースから動かす、AI、ドキュメントの一覧、開発、ライセンス）、アプリの使い方 `docs/guide/app.md`（画面ごとの操作、保存のしかた、AI、環境設定、キーの一覧、困ったとき）と `CONTRIBUTING.md` を足した。画面の画像 `docs/images/`（6枚、JPEG）は、デバッグのビルドの .app（`pnpm -C app tauri build --debug --bundles app`）でサンプル作品を開いて撮った
- アイコン：`app/src-tauri/icons/` を人の用意した一式に替え、元の SVG（`icon.svg`、32px 以下用の `icon-small.svg`）も置いた。SVG は Biome の対象から外した（`biome.json`。アクセシビリティの検査が画像の素材に当たるため）
- 公開：`gh repo create zredjet/scn-studio --public`、ブランチを `master` から `main` に改名して push。トピック（visual-novel・scenario-writing・tauri・rust・renpy・japanese）
- CI を Windows で初めて走らせて、落ちたところを直した（4回目で macOS と Windows とも成功。Windows の Rust のテストは482件で、Unix だけのテスト5件を除く）：
  - `scn` の出すパスで区切りが混ざっていた（`samples/houkago\story/chapter01.scn`）。`join_display` で、フォルダを `/` で書いたときは `/`、ほかは `\` にそろえる（Windows だけ。ほかの OS は前と同じ）
  - テストだけの違い：Windows は閉じたポートを拒否するまでに2秒ほどかかる（つながらないときのテストは本番と同じ待つ時間に）、Git の既定の `core.autocrlf=true`（gitops のテストのリポジトリで切る）、Ren'Py のコピーする素材の元のパスの区切り（テストの見せ方を `/` に）
  - まとめての検査の Rust のテストを `--no-fail-fast` にした（失敗をまとめて通知する）
- 公開の後、人の依頼で、アイコンの PNG（14枚）の C2PA の chunk（`caBX`）と SVG（2つ）の C2PA の `<metadata>` を除いた（画素は元と同じことを確認した。ICO と ICNS には入っていなかった）。前のコミットの履歴には残る。claude.ai のリンクは公開しないのでそのまま（人の判断）
- 人の確認 H50〜H53 を「済」と記録した（前の会話での人の返事から）
- plan-reviewer の指摘で直したこと：アプリの使い方の素材の画面の絞り方と、企画書のエンディング（フォームでなく表で見せ、直すのはソース）を実装に合わせた。サンプルで動かしたフロー図の位置 `samples/*/layout.json` を `.gitignore` に足した。画面の操作やキーを変えたら `docs/guide/app.md` も直す規約を CLAUDE.md と `.claude/rules/frontend.md` に足した

### 2026-10-10 T4-30 画面の倍率（人の依頼。D089）

- 人の依頼：画面の文字が小さく感じるので、全体の倍率を 70%〜130% ぐらいで変えたい（見た目は崩れてもよい）
- 環境設定の「文字と表示」の最初の行に「画面の倍率」（70%〜130%、10% ずつ。既定は 100%）。WebView のページの倍率（Tauri の `setZoom`。`core/api.ts` の `setUiZoom`）で、文字も部品もまとめて拡大・縮小する。表示設定（この端末の localStorage）に `zoom` を足し、読み方を App から `shell/viewPrefs.ts` に移した（起動したときに `main.tsx` が描き始める前に依頼するため。プレビューの別ウィンドウも開いたときに読む）。選んだら App が合わせる。権限 `core:webview:allow-set-webview-zoom` を足した
- plan-reviewer の指摘で直したこと：`setUiZoom` を async にした（Tauri の外で呼んでも投げず、描くのを止めない）
- テスト：`app/test/viewprefs.test.ts`（3件：選択肢、倍率の読み方（間・範囲の外・数でない）、覚えた文字の読み方（前のバージョンで倍率が無い・壊れている））
- 画面の確認：人の確認（H54）。済（2026-10-10。130% でウィンドウの幅を小さくするとボタンが見切れるが、仕方ないとした）

### 2026-10-10 T4-29 アイデアメモのネタ出し（人の依頼。D088）

- コア（新しい `ai/brainstorm.rs`）：出力の形 `idea_candidates`（提案の段階）。依頼に今回の方向性と数（1〜10、既定5）を書き足し（`with_idea_request`。Tauri は実行の `route` の JSON から）、候補（題・本文・タグ）を読む（`parse_idea_candidates`。構造化出力の形も）。選んだ候補をメモ（未整理）にして本文の出自を `ai` と記録する（`workspace::add_ai_ideas`。アイデアメモも項目の記録を持てるようにした：`provenance::is_field_file`。人が本文を直すと `ai-edited`。メモを同じ名前に作り直したら古い AI の記録を打ち消す）。組み込みのタスク `idea_brainstorm`（ひな形と両サンプル）。前に作った作品には、ひな形からタスクの定義を足せる（`workspace::add_task_template`）。Tauri の `add_ai_ideas`・`add_task_template`
- 企画の画面：右パネルに「ネタ出し」（`concept/IdeaBrainstorm.tsx`。方向性・数・実行・候補の一覧とチェック・選んだものをメモにする・結果を閉じる。タスクの定義が無ければ「タスクの定義を足す」）。メモのカードに AI マーク（`IdeaCard` の `origin`）。AI実行の画面でも候補の一覧を出す（選ぶのは企画の画面）
- plan-reviewer の指摘で直したこと：アイデアメモを項目の記録の対象にしたので、段階を選んだ自律の間にメモの書き換えまで止めていた（`refuse_settings_during_auto` でメモのパスを除く）。メモを足す途中で失敗すると、追加した項目が画面に出ず二重に足せた（`add_ai_ideas` は失敗したところで止めて、追加した項目と理由を返し、画面は追加した項目にマークを付けて一覧を読み直す）。仕様・`scn provenance` の説明・出力の画面の文にアイデアメモを足した。確認の要るもののうち、確認の途中で方向性や数を変えたら確認をやり直す、「メモにしました」のマークを App で持つ（画面を作り直しても二重に足さない）、人がメモを作ったときの出自の記録の誤りをその場で受け取る、も直した。置き場所はメモの一覧と同じ画面の右の AI の欄と D088 に書いた
- テスト：`crates/scn-core/tests/ai_plot.rs`（4件：候補の読み方とメモにすることと出自、依頼の既定、ひな形を足す、途中で失敗したとき）、`ai_context.rs`（組み込みのタスクが15、文脈のスナップショット `ai_context__houkago_idea_brainstorm.snap`）、`app/test/ai.test.ts`（1件）
- 画面の確認：人の確認（H53）

### 2026-10-10 T4-28 思考量（エフォート）を接続先ごとに決める（Y9。人の依頼。D088）

- 仕様：端末の設定 `ai.toml` の `[connections.<名前>]` に `effort`（`low`・`medium`・`high`。無ければ送らない）
- コア：`ai::Effort`。`Override.effort`（`set_override` で書く。呼び方と CLI の場所は残す）、`Connection.effort`、状態の `effort`。送り方は OpenAI 互換が `reasoning_effort`、Messages API が `output_config.effort`（beta のヘッダーは要らない。API の資料で確認した）、Claude Code が `--effort`。拒否された（400・422）ら「思考量」を既定にするよう添える（`effort_hint`）。送信内容の確認にも出る。Tauri の `set_ai_override` に `effort`
- 環境設定：接続先のカードの「この端末での上書き」に「思考量」（既定（送らない）・低・中・高。選んだら保存）と、上の表に今の値（`effortChoice`・`effortValue`・`effortLabel`）
- plan-reviewer の確認で直したこと：Messages API では思考機能を送らないと 4.6〜4.8 の系が考えないので、思考量を選んだら `thinking: {"type": "adaptive"}` も送る。AI実行と QuickRun の送る前の確認に思考量の一言（`ai_prepare` の `connection.effort` と `effortNote`）
- テスト：`crates/scn-core/tests/ai.rs`（2件。接続先ごとの送り方と拒否されたときの通知、端末の設定）、`app/test/ai.test.ts`（1件）、`crates/scn-core/tests/claude_code.rs`（1件。`--effort`）、`app/test/preferences.test.ts`（1件）
- 画面の確認：人の確認（H52）

### 2026-10-10 T4-27 AI の下書きの結果を閉じる・畳む（人の確認の後の修正。D088）

- 人の確認（H50 の後）：設定DBの画面で「空欄をAIで下書き」の後、結果（通知と本文の案）が画面の大半を占め、消せなかった
- 設定DBと企画の画面の結果に「結果を閉じる」（App の `hiddenResults` に閉じた回を覚え、その画面では見せない。AI実行の画面の履歴には残す）。採用・却下した案は1行（項目の名前、決めたこと、ファイル）に畳み（「内容を見る」で開き、「畳む」で戻す）、今の値と案は高さを 12em に抑えてスクロールさせる（AI実行の画面と自律の段階の案も同じ）。判断は `ai/fields.ts` の `proposalFolded`・`resultShown`
- テスト：`app/test/ai.test.ts`（1件）
- 画面の確認：人の確認（H51）

### 2026-10-10 T4-26 の直し：始まりの行のプラグインで止まっていた（人の確認 H50 の報告）

- 人が試すと「plugins を使える状態で始まったので、止めました」と出て、どの呼び出しも止まった。この端末の CLI（2.1.232）を `--safe-mode` で起動して始まりの行だけを見ると（LLM には依頼せずに止めた）、`tools` と `mcp_servers` は空で、`plugins` には CLI の組み込みのもの（`cc-plugin-agents-md`・`cc-plugin-telemetry`・`cc-plugin-plugin-authoring`。`path` は `builtin`）と入れたもの（`rust-analyzer-lsp`）がいつも並ぶ
- 始まりの行の確認から、プラグインの一覧を外した（ツールか MCP があれば止めるのは今までどおり）。ツールが無ければプラグインのスキル・エージェント・コマンドは動かず、MCP は `mcp_servers` で、フックは `--safe-mode` で止まる。代わりに、依頼が `/` で始まるとスラッシュコマンドとして読まれうるので、「依頼：」の見出しを前に置く（見せる内容にも入る）
- テスト：模擬の CLI の始まりの行を実際のものと同じ形（ツールと MCP は空、組み込みのプラグインは並ぶ）にし、`/` で始まる依頼の確認を足した（`crates/scn-core/tests/claude_code.rs`）

### 2026-10-10 T4-26 Claude Code（CLI）で使う（N3。人の追加の依頼。D087）

- 仕様：端末の設定 `ai.toml` の `[connections.<名前>]` に `via`（`api`・`claude-code`）と `cli`（CLI の場所）を足した（`docs/spec/project-files.md`）。作品の `project.toml` は変えない
- コア（`ai/claude_code.rs`）：`via = "claude-code"` の Messages API の接続先は、`complete` が `claude -p` を起動して呼ぶ（`--output-format stream-json --verbose --include-partial-messages --tools "" --strict-mcp-config --no-session-persistence --model`。指示は `--system-prompt-file`、依頼は標準入力。呼ぶたびに作る空のフォルダで動かし、終わったら消す）。届いた文字と思考内容を順に渡し、取り消しと次のデータまでの時間の区切りで止める。終わりの行の誤り・ログインしていない・止まった・見つからないを通知する。送ることの許可と送信内容の確認（`request_preview` は CLI の起動の仕方と指示と依頼）はそのまま。キーは要らない（`needs_key` は偽、Tauri の `key_for` も読まない）。CLI の場所は `find_cli`（書いた場所か、PATH とよく入る場所）、バージョンは `cli_version`。`MachineSettings::set_via`（ほかの上書きは残し、`set_override` は呼び方と CLI の場所を残す）。Tauri の `set_ai_via`・`ai_cli_check`
- 環境設定：Messages API の接続先のカードに「使い方」（APIキー・Claude Code（CLI））と、CLI の場所・「CLI を確認する」。Claude Code ではキーの欄を出さない
- plan-reviewer の指摘で直したこと：人の Claude Code の設定（`~/.claude/CLAUDE.md`・フック・プラグイン）が効いて、見せた内容のほかが送られうる（`--safe-mode` を足し、始まりの行にツール・MCP・プラグインがあれば止める）。Windows の `claude.cmd` で取り消しと時間切れが node を止めない（`taskkill /T`）。Finder から起動したアプリで npm の CLI が node を見つけられない（子の PATH の先に CLI のフォルダとよく入る場所）。AI実行の確認の要約値に呼び方が入っていない（`content_digest` に混ぜる）。H50 の手順の誤り。確認の要るもののうち、Claude Code は既定の URL の接続先だけ（送ることの許可のエンドポイントと合わせる）、ログインを `claude auth status --json` で確認する、終わりの行の後に CLI が終わらなければ少し待って止める、決まった作業用のフォルダ（指示のファイルだけ呼ぶたびに作る）、Windows でコンソールのウィンドウを出さない、標準エラーを UTF-8 でなくても読む、も直した。出力トークンの上限は渡さないまま（CLI に引数が無い）
- テスト：`crates/scn-core/tests/claude_code.rs`（`harness = false`。テストの実行ファイルを `claude` の名前でつないで模擬の CLI にする。9件：ツールのある始まりで止めることと終わりの行の後に止めること、を足した。少しずつの文字と思考内容、まとめての返事、ログインと止まったとき、時間の区切りと取り消し、見つからない・許可していない、バージョン、送信内容と端末の設定、書いた場所）、`app/test/preferences.test.ts`（1件）
- 画面の確認：実際の CLI では確認していない（人の確認 H50。画面を操作する許可も得られていない）

### 2026-10-10 T4-25 環境設定のページ（N6。人の追加の依頼。D087）

- コア（新しいモジュール `projectedit`）：`project.toml` の決まったキー（作品名・開始シーン・台詞の括弧の組・`[screen]`・`[message_window]`・`[editor]` の2つ）を、コメントと並び（行末のコメント、BOM と `\r\n` も）を残して直す（`edit_project_toml`）。値の形を確認してから書き、書いた後の内容を読み直して（`project::read_settings` を足した）、直したキーが書いた値で読めることと新しい診断（E802 など）が出ないことを確認する。片方だけの大きさ、ほかの組と重なる括弧、英字でない表示スタイル、最後の括弧の組を消すこと、直せないキー（`format_version`・`[ai.*]` など）、表でないところへの書き込みは拒否する。`[dialogue.brackets]` の無い（空の）作品で括弧を足すときは、既定の「」も書く。書いた後に、直していないキー（括弧は直した組のほか）の読み方が変わっていたら拒否する。消したキーや表の直上のコメントは一緒に消える（R223）。`workspace::set_project_settings`。Tauri の `project_settings`・`set_project_settings`（自律の実行中は拒否する。台詞の括弧が変わるとどの章も読み方が変わるため）
- 依存：`toml_edit`（0.25。コメントと並びを残して TOML を直すための定番の crate。Tauri の依存でもう Cargo.lock にあった。人の判断で決めた。D087）
- 環境設定：左の一覧にページを足した（モック 11）。このアプリは「文字と表示」（書体・集中モード・タイプライタースクロール）「AIの接続」「キーの割り当て」（見るだけ。`preferences/keys.ts`）、この作品は「作品の情報」（作品名・開始シーン・台詞の括弧を足す・表示スタイル・消す）「メッセージウィンドウ」（画面の大きさ、はみ出しを調べるか、行数と字数）「エディタ」。欄を離れたときに保存し（Z1）、書いたら作品名・括弧・エディタの設定・補完の材料・解析の結果を入れる（`onProjectWritten`）。外部で変わったら読み直す。修正方法の判断は `preferences/project.ts`。「一般」「外部エディタとGit」「検証の規則」「AIに送る範囲」は作らない（D087）
- plan-reviewer の指摘で直したこと：`[dialogue.brackets]` の無い作品で括弧を足すと、既定の「」が消えて「」の台詞が地の文になった（既定の「」も書き、直していないキーの読み方が変わったら拒否する確認を足した）。消したキーの直上のコメントが消えることは R223（推奨案：一緒に消す）にして、仕様と画面の説明に書いた
- テスト：`crates/scn-core/tests/projectedit.rs`（7件。コメントと並び、表を足す・消す、拒否する値、前からある誤り、BOM と \r\n、括弧を足しても既定の「」を残す、消した項目の直上のコメント）、`app/test/projectsettings.test.ts`（3件）
- 画面の確認：画面を操作する許可が得られず、アプリでは確認していない（人の確認 H49）

### 2026-10-10 T4-24 変数の取りうる値（N9。人の追加の依頼。D087）

- コア：自動巡回の結果に、変数ごとの調べた経路で出た値（`Playthrough::variables`。始め方ごとの始めの値と、`@設定` で入れた値。`route` の `Observer` に `assigned` を足した。変数ごとに50個まで、書ききれなければ `more`。流れに関わらない変数は、流れに関わる変数が同じ経路を1つにまとめて調べるので、まとめた経路の先の値を数えないことがあり、`flow` で分ける）。`scn check --stage 2` は標準エラーに `変数 akari.好感度：0 | 1 | 2 | 3` を出す（`--json` は `playthrough.variables`）
- 変数の画面：右パネルに「取りうる値（検証の段階2）」（モック 08）。値（整数が3つ以上切れ目なく続くなら `0〜3`）と通知（調べきれなかった、多くて先だけ、流れに関わらない）。調べていない・調べている・本文が変わって捨てた・誤りのときはそう通知し、「検証で調べる」で検証の画面へ（`check/playthrough.ts` の `possibleValues`・`valueRangeText`）。モックの読む場所ごとの値と、条件に届く経路の文は作らない（decisions-v1）
- plan-reviewer の指摘で直したこと：周回で、流れに関わらない永続の変数を初期値に戻していたので、実際には出ない値を出した（次の周へ永続の変数をすべて持ち越す。始め方を見分けるのは今までどおり流れに関わる永続の変数だけなので、状態・診断・エンディングの到達条件は変わらない。仕様書16節に書き足した）。仕様書16節の「診断ではない結果」に変数ごとの値を書き足した
- テスト：`crates/scn-core/tests/playthrough.rs`（スナップショットに変数の行。fixture 7つとサンプル。周回で永続の変数をすべて持ち越すこと、50個の上限）、`crates/scn-cli/tests/cli.rs`（標準エラーと JSON）、`app/test/check.test.ts`（1件）
- 画面の確認：画面を操作する許可が得られず、アプリでは確認していない（人の確認 H48）

### 2026-10-10 T4-23 ローカルのモデルを一覧から選ぶ（N4。人の追加の依頼。D087）

- コア：接続先に入っているモデルの一覧（`ai::list_models`。model の無い接続先も `resolve_for_models` で読める。ローカルの OpenAI 互換の接続先だけ、`<base_url>/models` の `data[].id` を名前の順に重ねずに。クラウドと Messages API には依頼しない。プロキシを通さず、リダイレクトに従わない。誤りの文からキーを除き、パスの無い URL で「無い」と返されたら /v1 の通知を添える）。Tauri の `ai_models`（この端末の上書きを適用した接続先で、つなぐまで5秒・応答まで20秒）
- 環境設定：ローカルの OpenAI 互換の接続先の「この端末での上書き」に「一覧を読む」（読んだ後は「一覧を読み直す」）。読めたら「入っているモデル」の選択肢と「この接続先に入っている N 個から選べます」、読めなければ「モデルの一覧を読めません：…」。選んだら欄を離れたときと同じに保存する。URL が変わったら前の一覧は見せない（`preferences/connection.ts` の `canListModels`・`currentModelList`・`modelListText`）。モデルの欄は残した（project.toml の名前や一覧に無い名前も書けるよう。モック 11 は選択肢だけ）
- plan-reviewer の指摘で直したこと：押したときに URL の欄から外れて上書きを保存すると、一覧に付けた URL（押したときのもの）とコアが依頼した URL が食い違い、一覧が隠れた。古い依頼の返事が新しい一覧を上書きした（`ai_models` が依頼した URL を返し、一覧はその URL のものとして持つ。最後に依頼したものの返事だけを使う）。model の無い接続先で、ボタンが出るのに必ず失敗した（コアに model の要らない解決 `resolve_for_models` を足し、状態の一覧もその URL とローカルかどうかを返す）。クラウドの接続先ではキーチェーンを読まない
- テスト：`crates/scn-core/tests/ai.rs`（4件。一覧の読み方と依頼方法、ローカルの OpenAI 互換だけ、誤り（/v1 の通知・キーを除く・形の違う応答・移り先・タイムアウト）、model の要らない解決）、`app/test/preferences.test.ts`（1件）
- 画面の確認：画面を操作する許可（画面全体の操作）が得られず、アプリでは確認していない（人の確認 H47）。T4-22 の再確認の修正（すべての章を覚えたまま開き直す）も同じく H46 に回した

### 2026-10-10 T4-22 作品全体の検索と「本文だけ」（N1。人の追加の依頼。D087）

- コア（新しいモジュール `search`）：章ごとの検索の範囲（`story_search_ranges`・`search_ranges`）。本文は台詞の括弧の中と地の文で、仕様書6節で地の文として読む台詞の形の行（閉じ括弧の後ろに文が続く行、話者を解決できない行）は話者から行の終わりまで。台詞として読む行の話者の名前・選択肢の表示文と問いかけ文・行ID・演出・メタ情報・コメント・文中の命令は入れない（R222）。行IDの範囲（W303 も）も返す。保存していない本文も。Tauri の `story_search_ranges`
- 検索の欄（`editor/findPanel.ts`）：「本文だけ」のラベルと、探す範囲（このファイル・すべての章・このシーン）。この章の絞り込みは問い合わせの `test`（`findTest`）。範囲は StateField（`findRanges`）に置き、編集に合わせてずらす。新しい範囲は、範囲を作ったときの本文とエディタの本文が同じときだけ入れ、変換中は終わってから入れる。範囲を入れ直したら光らせ直す（すべての章は再依頼しない）。ほかから入った問い合わせ（欄を開いたまま選んだ文字で ⌘F）には範囲の `test` を付け直す。執筆表示で行IDを除く `test`（`lineid.ts`）は、問い合わせの `test` と重ねるようにした（前は上書きしていた）。章を切り替えても、検索の欄を同じ問い合わせと範囲で開き直す（範囲と「本文だけ」はエディタごとに覚える）。欄を閉じたら（Esc・×、エディタからの Esc も。`findPanelWatch`）すべての章の結果を消し、範囲を読むのをやめる。探す文字の欄の変換中は、すべての章を探さない
- すべての章：App がアプリの持つ本文（保存していない変更も）を同じ問い合わせで探し（`editor/projectSearch.ts` の `findAll`。正規表現・大文字と小文字・語として・本文だけ。執筆表示では隠れた行IDの中を除く。文字どおりの `\n` と1行ずつの正規表現は CodeMirror にそろえた。位置は UTF-8 のバイト、上限 1000）、右パネルを「検索の結果」にする（章ごとに、行・シーン（`sceneAt`）・前後の文字。押すとその一致へ移る。× で閉じる）。探し始めたら右パネルを出す。置換は開いている章だけ
- 「すべて選ぶ」は置換の行へ移した（探す範囲を足して1行目に収まらなくなったため）
- plan-reviewer の指摘で直したこと：範囲が編集の後もずれたまま使われ、変換中にも入れ替わった（StateField でずらし、同じ本文のときだけ入れる）、欄を開いたまま選んだ文字で ⌘F を押すと範囲の `test` が外れた、× で閉じた結果が光らせ直しで戻った、閉じ括弧の後ろに文が続く行の前半を本文から外していた（仕様書6節）、執筆表示のすべての章が隠れた行IDの中の一致まで並べた、結果のシーンの判断にテストが無かった、エディタからの Esc で欄を閉じても結果が残った、CodeMirror の検索と件数が合わないことがあった、範囲を一度読むと閉じても読み続けた。再確認の指摘で直したこと：「すべての章」を覚えたまま欄を開き直すと探さなかった（章の切り替えで開き直すときは `reopenFindPanel` でマークを付け、新しく開いたときだけ探し直す）、シーンの範囲の元の本文に、送った後で結果が届く前の本文を使うことがあった（要約と一緒に見せた診断の本文 `analysis.text` にした）、改行の種類が混ざった章では最初の編集まで範囲が入らなかった（診断と同じく改行だけ違う本文も同じと見る）、地の文として読む台詞の形の行に、途中のコメントの行・文中の命令・行IDの候補（途中の行の W303 と E304）が入った
- テスト：`crates/scn-core/tests/search.rs`（3件）、`app/test/projectsearch.test.ts`（6件。絵文字と \r\n の後のバイトの位置、行ID、CodeMirror にそろえたこと、シーンを含む）、`findpanel.test.ts`（2件足した。範囲の絞り込み、範囲のずらし方）、`lineid.test.ts`（1件足した）
- 画面の確認（デバッグビルドをコピーしたサンプル）：すべての章で「好感度」（6件・2章）、「本文だけ」で演出の行が消え、「灯」で話者の名前を除いて7件、chapter02 の結果を押して章が移り検索の欄がそのまま開くこと、「このシーン」で今のシーンの1件だけ、執筆表示で「灯」の章ごとの数が欄の件数と同じ（chapter01 は29）、× で閉じた結果が本文を打った後も戻らないこと（再確認の修正の後は、画面を操作する許可が得られず、アプリでは確認していない）。撮った画像は `target/ui-audit/t422/`（コミットしない。「すべて選ぶ」を移す前のものもある）

### 2026-10-10 T4-21 点検の修正（フローのエンディングのマーク、⌘K の並び。人の追加の依頼。D087）

- 人の確認（T4-20 の後）と判断：フローのエンディングのノードで文字が切れる、本文の画面で ⌘K の初めの選択が違う。H45 は済。N1・N3・N4・N6・N9 は作る（T4-22〜T4-26）、N2・N5・N8 は作らない、N7・N10・N11 は保留。⌘K・N3・N6 の進め方は推奨案（D087）
- フローのノード：エンディングのマークをモック 03 のとおり「エンド」にし（読み上げとツールチップは「エンディング」）、見出しの行（状態のマーク・ID・マーク）を折り返さない。長いID（仮のID `_anon_…` など）は「…」で縮め、マークは縮めない。マークが2行になって題名と字数の行に重なっていた
- ⌘K：何も打っていないときは、今の画面で使うコマンド（`Command` の `screens`。本文の画面では、ここから再生・名前を変える・表示の切り替え・集中モード・タイプライター・書体・章を削除）を先に並べ、今いる画面への移動（`target`）は出さない（`palette.ts` の `paletteCommands`）。打ったら決まった並び。本文の画面のコマンドは、書く操作・表示・章の削除の順にした。あわせて、検索パレットでマウスを載せた行と選んでいる行が2つ光っていたので、選んでいる行だけを光らせ、マウスを動かすと選ぶ行が移るようにした（⌘K・⌘P）
- 計画：T4-22〜T4-26 を `docs/plan/phase4.md` に足した。決めたことは D087
- plan-reviewer の指摘で直したこと：長いIDでマークが切れて見えなくなった（IDを縮める）、マークの読み上げが「エンド」だった
- テスト：`app/test/palette.test.ts`（1件足した）
- 画面の確認（デバッグビルドをコピーしたサンプル）：フローの紬ルートのエンディングのノード、本文の画面とフローの画面の ⌘K。撮った画像は `target/ui-audit/t421/`（コミットしない）

### 2026-10-10 T4-20 重ね表示（モック v1。人の追加の依頼。D086）

- 部品（`shell/Overlay.tsx`、components.css の `overlay-*`）：ダイアログ（`Dialog`。後ろを暗くし、Esc で閉じる。外を押しても閉じない。主のボタンは右に1つ）と検索パレット（`Finder`。⌘K・⌘P。上から 72px、外を押すと閉じる）。幅は 320・480・600・960。ポップオーバーはタイトルバーの `tb-pop`（T4-17）のまま。ボタンの暗幕は inset だけでは広がらないので、幅と高さも決めた
- コマンドパレット（⌘K）：コマンドに加えて、シーン（状態のマーク・ID・ルートと章・AI下書きのラベル）・設定DBのエントリ（型）・素材（種類・使用回数・仮素材と未登録のラベル）を種類ごとに各5件まで。`>` で始めるとコマンドだけ、何も打っていなければコマンドだけ。探し方は `shell/palette.ts` の `findGroups` など。選ぶと App の `openFound` で開く（素材は素材の画面の `request` で絞り込みを外して選ぶ）。シーンを開く（⌘P）は同じ形の行で、状態のマーク・ID・名前・ルート
- 書き込む行を見せてから行う：コアに、名前の変更の変わる行（`rename::StoryChange` の `lines`、Tauri の `rename_preview` の `places`）と、スタブ・辺の書き込む行（`Workspace::stub_preview`・`edge_preview`。足すときと同じ確認と内容。`add_edge` と同じ確認を `checked_edge` にまとめた）を足した。名前の変更は「変わる場所 N」の表（章ごとの行・設定・ファイル名）と「Nか所を変える」、スタブは名前・シーンID・章・あらすじと書き込む行、辺は元→先・つなぎ方（ジャンプ・選択肢）と書き込む行。書き込む行が出るまで足せない。文にするのは `shell/writes.ts`
- 保存していない変更の確認：OS の確認をやめ、3択のダイアログ（保存しない・キャンセル・保存する。`shell/UnsavedDialog.tsx`、判断は `shell/unsaved.ts`）。作品を開く・作る・ウィンドウを閉じるときは「保存する」で本文を保存してから続ける（エディタで開いている章は `saveRequest` でエディタに保存させて行IDを入れ、ほかの章は `onSave`。待ち始めた後に始まった保存だけが答える。15秒で打ち切る）。ソース表示の書きかけはその画面でしか保存できないので、あれば「保存する」を出さない。ソース表示から移るとき（`leaveSettings`・`useSourceGuard`）も同じダイアログ（保存しない・キャンセル。画面からは `UnsavedContext`）
- マージ：960 のダイアログ。左にこのアプリ、右に外、競合ごとに「このアプリ・外・両方を残す（外部の行はコメントに）」。選んだ側は藍の薄い面と左の線（赤と緑は使わない）。「あとで決める」「選んだ内容で取り込む」
- T4-18 から回したこと：本文の検索と置換の欄を自前に（`editor/findPanel.ts`。モック 02b：件数「2 / 29」・前へ・次へ・正規表現・大文字と小文字・語として・すべて選ぶ・閉じる、置き換える文字・置換・すべて置換、F2 への案内）。変換中の Enter・Esc では動かず、ほかのキーは CodeMirror の検索のキー（Esc で閉じるなど）に渡す。件数は問い合わせの `test`（執筆表示で行IDを除く）も適用して数える（1000 で止める）
- モックと変えたこと（`docs/ui/decisions-v1.md` の最後に書いた）：⌘P の最近開いた順と右に並べて開く、スタブと辺の足し方（今のまま）、ソース表示の書きかけは確認から保存しない、保存でない確認は OS の確認のまま、マージの行番号、検索の「本文だけ」と範囲と結果の欄（N1）
- plan-reviewer の指摘で直したこと：書式と clippy（行の数え方の添字）、検索の欄を初めて開いたときに欄へフォーカスが入らなかった（`mount`）、スタブ・辺を足すのに失敗した理由が出なかった、書き込む行を見せる前に足せた、Windows でのキーの書き方（⌘P、⇧Enter）、作品を開き直しても素材の画面への依頼が残った、組み込みの欄にあった「語として」と「すべて選ぶ」を落としていた、閉じる直前の ⌘S の保存が「保存する」の待ちに答えてしまう
- テスト：Rust（`tests/rename.rs` の `rename_plan_lines`、`tests/flowedit.rs` の `write_previews`）、`app/test/palette.test.ts`（4件）・`writes.test.ts`（3件）・`unsaved.test.ts`（3件）・`findpanel.test.ts`（3件）・`merge.test.ts`（1件足した）
- 画面の確認（デバッグビルドをコピーしたサンプルで、1440）：⌘K（「屋上」でシーンと素材、`>` でコマンドだけ、後ろが暗くなる）、⌘P、名前の変更（灯→ひかり、変わる場所 22）、スタブを足す（書き込む行がコアから出る）、辺を足す（フローで引いて、119行目に `-> s013a`）、保存の確認（ウィンドウを閉じる→保存するで章を保存して閉じた、キャンセルでウィンドウが残る）、マージ（外部で同じ行を変えて、このアプリを選んで取り込む）、検索の欄（2 / 29、Enter で次へ、Esc で閉じる）。撮った画像は `target/ui-audit/t420/`（コミットしない）
- 人の確認：H45（日本語入力での検索の欄・検索パレット・ダイアログ、保存の確認で2つの章が保存されること）

### 2026-10-10 T4-19 検証・出力・環境設定・AI実行・企画・プレビュー（モック v1。人の追加の依頼。D086）

- 検証（`check/CheckScreen.tsx`、判断は `check/fixes.ts`）：ヘッダーバーに重大度のチップ（すべて・エラー・警告・情報）・まとめ方（種類ごと・ファイルごと・シーンごと）・「段階2を調べる」。段階1と段階2の様子の行、表（まとまりの行、コード・内容・場所（シーン・ファイル・行）・行き先）。行き先は今ある移り先（本文で開く・企画を開く・設定で見る・変数で見る・素材で見る）、未登録の話者の登録は前のまま。右パネルに選んだ問題の名前・説明・該当の行と前後1行・場所・修正方法。修正方法の表は仕様書の56のコードすべて（種類・名前・説明・修正方法）。段階2の結果（カバレッジとエンディング）は表の下（`PlaythroughPanel.tsx` は結果を描くだけに）。問題を選ぶと右パネルを出す（狭いウィンドウでも見えるように）
- 出力（`export/ExportScreen.tsx`、カードは `export/tiles.ts`）：ヘッダーバー（書き出し先・AI下書き）と、「制作に渡す」（収録の台本・Ren'Py・発注リスト・通読用テキスト）と「ほかの形」（EPUB・縦書きPDF・ティラノスクリプト・宴・書き出しのプラグイン・AIの出自）の2群のカード（1行の説明、形式、前回の時刻、再収録の候補の数）。選んだカードの設定と「書き出す」を右パネルに出し、カードを選ぶと右パネルを出す（`shell/layout.ts` の `showPanel`。検証と出力を右パネルのある画面に足した）。台本の内容の表は台本のカードを選んだときに一覧の下に。発注リストの書き出しを画面から使えるようにした（今あるコマンド `export_orders`）
- 環境設定：一覧を「このアプリ（すべての作品）」（AIの接続）と「この作品（project.toml）」（説明だけ）の2群に、ヘッダーバーと、接続先を名前ごとのカード（モックの pf の形。上書きとキーの節は枠を持たない）
- AI実行：一覧を部品の行（関わり方ごと、使えない接続先に鍵のマークと薄い文字）と実行の履歴、ヘッダーバー（関わり方のラベル・名前・接続先・この端末の接続先）、右パネルを「実行の設定」（kv・書く範囲・文脈の項目・定義）。自律の結果の表を部品の `table` に
- 企画：ヘッダーバー（アイデアメモ・企画書）、絞り込みを `chip`、メモを `card`、企画書の欄を 440 の明るい面に、右パネルを「AI」のタスクごとの節（問い返す・企画書の下書き・メモの分類案・ルートの骨格（AI実行で開く））と、鍵のマークの注（鍵の付いた操作があるときだけ）
- プレビュー：明るい作業領域に暗い舞台（`preview.css` を書き直し、使わなくなったトークン3つを消した）。ヘッダーバーは作業領域の上だけで、ADV と縦書きで共通のレーン（`PreviewScreen` の `head`）に表示ごとの操作を入れる（ADV：同期・最初から・音、縦書き：経路・注記・字数×行数）。縦書きのヘッダーバーに音の操作は無いので、縦書きの間は BGM を止める。デバッグパネルを「いまの位置」「変数」「ジャンプ」「選択肢」「ログ」の節に。縦書きの右パネルをシーンの行（`lrow`）に
- T4-17 から回したこと：縦書き表示のステータスバー（経路・ページ・字数×行数。`shell/status.ts` の `verticalStatus`）
- モックと変えたこと（`docs/ui/decisions-v1.md` の最後に書いた）：作らなかったもの（検証の「フローで見る」「AI に聞く」「この警告を出さない」、環境設定の新しいページと「使い分け」「上限」、AI実行の進み方の段の表と下端の操作バー、出力の細かい指定と履歴）は、モックにあって今は無い機能（N1〜N10）
- plan-reviewer の指摘で直したこと：エンジンの3枚のカードが同じ部品を使い回して前のカードの結果が出た（すべてのカードを右パネルに隠して残す。切り替えても書き出しの途中の結果を失わない）、縦書きで BGM を止められなかった、E304・W107 の説明が仕様と違った、検証の表のクラス名が文脈パネルにも効いた、狭いウィンドウで選んだ問題が見えなかった、主のボタンを CSS の `order` で下に見せていた（Tab の順と見た目の順を合わせ、プラグインの行の「書き出す」を主のボタンでなくした）、本文でないファイルのまとまりの順が重大度で決まった（名前の順に）、人の確認 H18 の「走らせる」の言葉
- テスト：`app/test/checkscreen.test.ts`（4件：表が仕様書の全コードを覆う、重大度で絞る、3通りのまとめ方と本文でないファイルの順、行き先と該当の行）、`app/test/exporttiles.test.ts`（2件）、`app/test/layout.test.ts`（`showPanel` と `verticalStatus` を足した）
- 画面の確認（デバッグビルドをコピーしたサンプルで、1440）：検証（問題を選んだ右パネル）・出力（カードの切り替えと、発注リストを書き出してから別のカードを見て戻っても結果が残ること）・環境設定・AI実行（一覧と自律）・企画（右パネルを開いて）・プレビュー（ADV と縦書き）を、モック 09・10・11・07・01・06・06b と見比べた。撮った画像は `target/ui-audit/t419/`（コミットしない）
- 確認：`scripts/check-all` 成功（Rust のテスト 453件、アプリのテスト 249件、lezer-scn 43件、vscode-scn 26件、警告なし）

### 2026-10-09 T4-18 本文・フロー・設定DB・素材・変数（モック v1。人の追加の依頼。D086）

- コア：シーンのアウトライン（`assist::scene_outline`。シーンの頭の演出の並び、一番外の選択と条件分岐、出口（入れ子の中も、出た順に1行）。位置はバイト）と、章の見出し（`ir::analyze_with_chapters`。IR の形は変えず、同じ構文解析から章ごとの `# ` の見出しを返す）。アプリは要約に `chapters`、シーンの情報に `outline` を足した。テストは `crates/scn-core/tests/assist.rs`（2件）と `scn-app` の要約のテスト
- 本文：シーン一覧（`scenes/SceneList.tsx`、判断は `scenes/list.ts`）を章の見出しで折りたためるようにし（章の行に数と操作のメニュー、下にファイル名と字数）、シーンの行を「状態のマーク（形で分ける）・名前・ルート名（狭いウィンドウで隠す）・ID」に、今のシーンの下にアウトライン（行番号付き。押すとその行へ）、絞り込み、マークの凡例。ヘッダーバー（`editor/ModeBar.tsx`）は章とシーンの道しるべ・表示の切り替え・検索（CodeMirror の検索欄を開く）・表示のメニュー（集中モード・タイプライター・書体）。執筆表示の幅を 860 にし、AI の行のマークを左のガターの「AI」ラベルにした（人が直した行は点線のラベル）。右パネル（`shell/ContextPanel.tsx`）を「このシーン」の区切り（登場キャラ・変数・素材・このシーンの問題・AI の指摘）にし、問題はシーンの中だけ（シーンの外ならファイル全体）
- フロー：ヘッダーバー（粒度・ルート・条件・スタブを足す・自動整列・拡大率。xyflow の既定の操作部品をやめ、拡大率を自前に）、凡例を図の左下へ、ノードに状態のマーク。何も選んでいないときの右パネルを「フローの概要」（手引き・数・ルートごとの数・構造の問題（W503・W504・W505・W701・W702。「選ぶ」と「企画」）・スタブ・操作）にした（判断は `graph/model.ts`）
- 設定DB：型とエントリを1つの一覧（248）にまとめ（型の項目の表は一覧から外し、「〜の型の項目を直す」から型の編集を開く）、フォームを2列にした（長文・リスト・複数選択・読むだけの欄は2列ぶち抜き。`bible/fields.ts` の `isWideWidget`。空いた領域は次の欄で詰める）。立ち絵の差分と紐づく変数は2列ぶち抜きの区切りに（紐づく変数は書き・読みを分けた表）
- 素材：ヘッダーバーに件数のバッジ（ファイルあり・仮素材・未登録）、絞り込みの行に種類・仮素材と未登録だけ・フォルダ・検索、表は部品の `table`（未登録の行は薄い琥珀）、右パネルは選んだ素材（ファイル・使っているシーン・操作）→キャラ×差分（モックの `mx`）→発注リストの順。未登録を `--warn-strong` で塗っていたラベル・マス・凡例を、ラベルと同じ見た目にした
- 変数：左に一覧（名前空間ごとの数、問題で絞る：書いて読まない・使っていない・宣言されていない）、表を名前空間ごとにまとめ（範囲・値、保存、書き・読み、問題）、右パネルに宣言のフォーム・紐づくエントリ・書く場所・読む場所（シーン・その行・行番号。押すとその行へ）。判断は `variables/rows.ts`
- T4-16 から回したこと：部品のクラス（`table`・`lrow`・`search`・`card`・`chip`）を5つの画面で使い（表示の切り替えは前からの `.mode-switch` を `seg` と同じ見た目で使う）、28 に満たない入力欄と選択を 28 にした。入力欄の中のラベルの「×」は、見える大きさを保って押せる範囲を 28 にした（U12 の「×を無くし Backspace で外す」形は操作が変わるので作っていない）。設定DBの2列のフォームは、モックと同じく空いた領域を次の欄で詰める（見た目の並びと Tab の順がずれる）
- 作らなかったこと（モックにあるが今は無い機能か、別のタスクで扱うもの）：シーン一覧の「＋」でシーン・スタブを足す（章だけ）、右パネルの AI の操作（口調を確認する・要約を作り直す）、フローの「辺を足す」のボタン（右の点から引くのは今のまま）とスタブの AI 下書き、設定DBの差分の使用回数と「素材を開く」と「変数を足す」、変数の「名前の変更」のボタンと取りうる値（N9）、執筆表示の左のガターの警告のマーク（今は波線のまま）、検索と置換の欄をモック 02b の形にすること（T4-20 に回した）。モックにある今の機能への新しい入口は `docs/review-for-human.md` の N11 にまとめた
- plan-reviewer の指摘で直したこと：章・ルートの粒度で概要の欄の「選ぶ」が選択を外していた、章・ルートの粒度で概要のエンディングの数を 0 と出していた（シーンの粒度だけ出す）、作品を開き直すと検索の欄が開いた、新しく足した拡大率・スタブの一覧・文中のリンクが 28 に満たなかった、出口の区切りをモックの「・」に、変数の場所の行の計算を章ごとに1回に
- テスト：`app/test/scenelist.test.ts`（5件）、`app/test/variables.test.ts`（2件足した）、`app/test/graph.test.ts`（1件）、`app/test/bible.test.ts`（1件）
- 画面の確認（デバッグビルドをコピーしたサンプルで、1440）：本文（ソース表示と執筆表示、アウトライン、右パネル）・フロー（概要の欄、ノードのマーク、拡大率、凡例）・設定DB（一覧、2列のフォーム）・素材・変数（選んだ変数の右パネル）を、モック 02・02b・03・04・05・08 と見比べた。撮った画像は `target/ui-audit/t418/`（コミットしない）。ルートの粒度で概要のスタブのラベルを押すと、シーンの粒度に移って選ばれることも確認した

### 2026-10-09 T4-17 骨格（モック v1。人の追加の依頼。D086）

- タイトルバーを自前で描いた（`shell/TitleBar.tsx`）。macOS は `tauri.macos.conf.json` の重ねるタイトルバー（信号機のボタンを左上に。左に 64px 空ける）、Windows は `tauri.windows.conf.json` で枠を消し、しまう・最大化・閉じるを右端に置いた（確認するのは人：H44）。空いた領域に `data-tauri-drag-region`、権限（ウィンドウを動かす・しまう・最大化）を足した
  - 左：作品メニュー（最近開いた5件・開く ⌘O・新しく作る ⌘N・フォルダを表示（新しいコマンド `reveal_project`）・この作品の設定）とブランチ（`ai_branches` の今のブランチ。作品を開いたときとウィンドウに戻ったときに読む。押せない表示だけ）
  - 中央：検索欄。T4-20 で何でも探すようにするまでは「コマンドを探す」で、押すか ⌘K でコマンドパレットを開く
  - 右：AI の様子（接続先を名前ごとに ●接続中・○つながらない／まだ・鍵 送ることを未許可 で並べ、実行中の数。押すとポップオーバーで接続先ごとの様子とモデル・行き先・応答の速さ、未許可のクラウドに「許可する…」（環境設定を開く）、AI実行と環境設定への入口）・再生の分割ボタン（本文はカーソルの位置から、フローは選んだシーンから、ほかは最初から。▾で最初から・このシーンから）・右パネルの開け閉め（⌥⌘B）
- 接続の警告バナーをほかの画面から無くした（U03）。実行できない理由を、タスクの定義のもの（`taskBlocker`。レーンのまま）と接続先のもの（`connectionBlocker`。押せないボタンと鍵のマーク `AiMark locked` と説明だけ）に分けた。対象は AI実行の画面・自律・同期・ほかの画面から実行するボタン（`QuickRun`）
- 左端のバー（`shell/LeftBar.tsx`）：モックの SVG（`shell/icons.tsx`）と名前、環境設定は線で区切って下、検証の件数（警告だけなら琥珀、エラーで赤）、AI の実行中の点
- ステータスバー（`shell/StatusBar.tsx`、判断は `shell/status.ts`）：左は画面ごと（企画・フロー・設定・素材・変数・出力・プレビューは画面が `useScreenStatus`・`ScreenStatus` で出し、本文・検証・AI実行・環境設定は App が作る）。本文の行と列は、カーソルが動くたびに App を描き直さないよう小さなストア（`cursorStore`）から描く。右は保存の様子（保存中…・保存済み・保存していない変更・保存できません。自動保存はしない）・問題の数（押すと検証）・形式（狭いウィンドウで隠す）。今は無いデータの欄（検証の最後に調べた時刻、素材の監視しているフォルダ）は作らない。出力の「最後の書き出し」はこのウィンドウで書き出したもの
- 右パネルの開け閉めを画面ごとに覚える（`shell/layout.ts`、localStorage）。ウィンドウの幅 1280 を境に、狭いと閉じて始め、開くと 320 で作業領域に重ねる（Esc・外を押す・もう一度ボタン・画面の移動で閉じる。フローの図が押した通知を止めるので捕捉の段階で受ける）。狭いウィンドウから 1280 以上に広げたら、今の画面の右パネルを出す。一覧は 248（狭いと 220）、右パネルは 300（画面ごとの古い幅より強くする）
- T4-16 から回したこと：古い接続のマーク（`.ai-indicator`）は AI の様子に置き換えた。本文の一覧の「＋ 章」の欄と章の名前のボタンを 28 にした
- plan-reviewer の指摘で直したこと：再生の▾の「このシーンから」がカーソルの行から始めていた（フローは選んだシーン、ほかは本文のカーソルのシーンの頭から）、要約の作り直しを実行中に数えていなかった、「保存できません」が別の作品を開いても残った（失敗した章がまだ保存していないときだけ出す）、ソース表示の「未保存」の色を消していた、章の名前のボタンが 28 に満たなかった。あわせて、ソース表示（設定DB・変数・企画）の書きかけも「保存していない変更」に数え、新しいキー（⌘K・⌘O・⌘N・⌥⌘B）は macOS では ⌘ だけで受ける（Ctrl+K などは入力欄の OS のキー）
- 決めたこと（モックの読み方）：まだ試していない接続先は ○（言葉はポップオーバーと説明に出す。タスクの成功で「接続中」にするかは、困ったら考える）。「1280 以上に広げたら必ず出す」は、今の画面の右パネルを出す（ほかの画面の閉じた覚えは残す）。「形式 v0」は今は v0 しか無いので直書き。縦書き表示のステータスバーは T4-19 に回した
- テスト：`app/test/layout.test.ts`（9件：幅のルール、右パネルの開け閉めと覚え方、保存の様子、ステータスバーの内容、行と列）、`app/test/preferences.test.ts`（AI の様子）、`app/test/ai.test.ts`（理由の分け方）
- 画面の確認（デバッグビルドをコピーしたサンプルで）：1440 と 1024 で、タイトルバー・作品メニュー・AI の様子・再生の始め方・左端のバー・ステータスバー（全画面）・右パネルの開け閉め（画面ごとに覚える、重ねた欄が外を押すと閉じる）・⌘K・⌥⌘B・保存の様子の移り変わり（打つ → 保存していない変更 → ⌘S → 保存済み）
- 確認：`scripts/check-all` 成功（Rust のテスト 451件、アプリのテスト 233件、警告なし）

### 2026-10-09 T4-16 トークンと部品の土台（モック v1。人の追加の依頼。D086）

- `app/src/styles/tokens.css` を v1 の値にした（`docs/ui/mockups/scn-ui.css` の `:root` と同じ。アプリだけの追加はプレビューの暗い面 `--preview-*` で、`--preview-stage` を足した）。名前の変わったトークン（`--text-muted`→`--text-2`、`--font-body`→`--font-text`、`--radius-*`→`--r*`、`--titlebar-height`→`--h-titlebar` など）を全体で置き換えた
- `app/src/styles/components.css`（新規）：モックの部品（ボタン `btn` 系、ラベル `tag`、`chip`、`card`、警告バナー `notice`、保存 `save`、入力欄、`seg`、表、ダイアログ・ポップオーバー・メニュー）と、見出しの既定（h1 18・h2 15・h3/h4 13、太さ 600）。旧クラス（`small-button`・`primary-button`・`link-button`・`export-warning`・`ai-badge`・`flow-badge`・`idea-tag` など）を部品のクラスに置き換え、旧い定義を消した。表示の切り替え（`.mode-switch`）は `seg` の見た目にした
- 直書きを無くした：`app.css`・`preview.css`・CodeMirror のテーマ（`editor/writing.ts`・`editor/state.ts`）・構文の色（`packages/lezer-scn`）の文字の大きさ（7段）・太さ（400 と 600）・角丸・色。マージと名前の変更のダイアログの影をやめ、枠を `--border-strong` にした。執筆表示の本文は 16/30、話者は 15/600、シーンの見出しは明朝 22。画面の名前はゴシック 18、エントリの名前は明朝 22/30。フローの矢印の色は CSS 変数を実行時に読む（`graph/SceneGraph.tsx` の `tokenColor`）
- AI に依頼する操作のボタン（AI実行の「実行」、「自律で実行」、提案の「採用できるものをすべて採用」）に緑青の ✦（`shell/AiMark.tsx`。U07）。タイトルバーの接続のマークのクラスは `ai-indicator-mark` に分けた
- `app/test/styles.test.ts`（4件）：CSS（`app.css`・`components.css`・`preview.css`）と CodeMirror のテーマと構文の色に、トークンを通らない色（色の名前を含む）・文字の大きさ・太さ（`font` の一括指定も）・角丸・影（`text-shadow`・`drop-shadow` も）が無いこと、使っている変数（`src/` の TS が実行時に読む名前も）がすべて `tokens.css` にあること。例外は、塗った面の上の白の文字、左の線の inset、丸（50% と 999px）、em の文字の大きさ
- 画面の確認（デバッグビルドをコピーしたサンプルで、1440 と 1024 の幅）：本文（執筆表示とソース表示）、フロー、設定、素材、変数、検証、AI、出力、環境設定、企画、プレビュー（ADV と縦書き）、パレット、名前の変更。見つけて直したこと：`btn` が折り返さないので、プレビューのデバッグパネルのジャンプの行が欄の幅を超えた（選択を1行に置き、欄を内容で広げない）、企画の AI の欄の長いボタンが切れた（その場で折り返す）。plan-reviewer の指摘で直したこと：`notice` の中の見出しと一覧が横に並んだ（内容を1つに包む。出力プロファイルの誤りを出して確認した）、`<p class="notice">` にブラウザの余白が付いた（`margin: 0`）、縦書きのシーン一覧のボタンが中央寄せで長い名前の左が切れた、AI の操作のボタンから AI マークが消えた
- 後に回したこと（計画の T4-17・T4-18 の手順6に書いた）：タイトルバーの接続のマークの色、28 に満たない押せる部品、画面ごとのカード・表・入力欄を部品のクラスにすること、素材の未登録の塗り、フローの拡大率の操作（xyflow の既定の影）
- 確認：`scripts/check-all` 成功（Rust のテスト 451件、アプリのテスト 224件、警告なし）。直した後に `pnpm lint`・`pnpm -C app typecheck`・`pnpm -C app test`（224件）も成功

### 2026-10-09 モック v1 の取り込みと人の判断（D086）

- Claude Design からモック v1（`scn-studio-ui-v1.zip`：15画面と部品のモック、`tokens.md`、`decisions-v1.md`、共通の `scn-ui.css`）が届いた。外から読み込むものとスクリプトは無い。`docs/ui/` の v0 を置き換えた（README の「このリポジトリでの扱い」と、`decisions-v1.md` の「決めていないこと」「実装でモックと変えること」は、こちらで書き足した）
- 人の判断：タイトルバーは自前で描く。右パネルの開け閉めは画面ごとに覚える（モックどおり）。自動保存はしない（Z1 のまま）。今は無い機能は後で（N1〜N10）。AI の接続先は名前付きのまま。モックの W606 は仕様の意味に合わせる
- 計画：T4-16（トークンと部品）、T4-17（骨格）、T4-18（本文・フロー・設定DB・素材・変数）、T4-19（検証・出力・環境設定・AI実行・企画・プレビュー）、T4-20（重ね表示）

### 2026-10-09 T4-15 Claude Design に渡すものをそろえる（人の追加の依頼。D085）

- 直した後（T4-12〜T4-14）の全画面を撮り直した（`target/ui-audit/after/`。コミットしない。狭いウィンドウは直す前の画像のまま）
- `docs/ui/design-brief.md`：依頼したいこと（骨格、狭いウィンドウ、部品の組、モックの無い画面、画面ごとの修正）、守る条件、渡す画像、書き出してほしいもの、Claude Design に貼る依頼の文、届いた後に Claude Code がやること
- 人に、Claude Design に渡す時期が来たことを通知した（人の依頼）。案を反映するタスク（T4-16）は、書き出したモックが届いてから足す
- 人の作業 H43（Claude Design で案を作り、書き出す）

### 2026-10-09 T4-14 キーボードと重ね表示（人の追加の依頼。D085）

- 作ったもの
  - 本文の検索と置換（`@codemirror/search` 6.7.2 を足した。CodeMirror の公式の小さなパッケージで、エディタの検索の定番のため。文言は日本語。U9）。置き換えは行IDにかかる変更を除く（`lineid.ts` の `replaceFilter`。`changeFilter` なので行IDの置き直しより先に動き、選択の位置も変更に合わせて移す。行を分けたり結合したりする置換の後は、いつもの置き直しが9節どおりに行う）。執筆表示の検索は、隠れた行IDの中の一致を除く（`searchOutsideIds`）
  - ⌘1〜⌘9（左端のバーの順）と ⌘,（環境設定）で画面を移る。パレットに AI実行と環境設定を足し、キーを OS に合わせた書き方（⌘⇧／Ctrl+Shift+）で出す。左端のバーの title にもキー。F5 はどの画面でも効く。判断は `shell/palette.ts` の `keyLabel`・`SCREEN_KEYS`（U10、U11）
  - 重ね表示（パレット、シーンを開く、名前の変更、スタブと辺のダイアログ、マージ）は、中のどこにフォーカスがあっても Esc で閉じ、閉じたら開く前の場所へフォーカスを戻す（`shell/useOverlay.ts`。U12）
  - エラーバナーに「閉じる」。本文の解析がうまくいったときに消すのは解析の失敗のバナーだけ。ステータスバーの通知は8秒で消す（U13）
  - 企画の画面の長いボタンを枠に収める（V8）。プレビューの見出しを画面の幅いっぱいに出し、ADV と縦書きで並びを同じにした。縦書きの AI下書きは見出しの欄に従う（V10）
  - `color-scheme: light`（Z3、V12）。ウィンドウの最小 1024×700（Z2）
- テスト：`app/test/editor-tools.test.ts`（キーの書き方、画面のキー）、`app/test/lineid.test.ts`（置き換えが行IDにかからない、置換での分割と結合、1件の置き換えで選択が進む、執筆表示の検索が隠れた行IDの一致を除く）
- 実機（`.app` にまとめたデバッグビルド）：⌘F で日本語の検索の欄が出て一致に色が付く。⌘3 でフロー、⌘, で環境設定。パレットに「画面：AI実行」「画面：環境設定」と ⌘1〜⌘9・⌘, の表記。パレットはリストにフォーカスがあっても Esc で閉じ、閉じた後に ↓ でエディタのカーソルが進む（フォーカスが戻る）。スタブと辺のダイアログが開いた直後の Esc で閉じる。ステータスバーの通知が時間で消える。ADV と縦書きの見出しの並びが同じ。企画の長いボタンが枠に収まる。エラーバナーを閉じるのは、レーンを出す誤りを起こせなかったのでコードで。ウィンドウの最小は設定で。画面操作ツールで送れない ⌘, などは `osascript`（System Events の keystroke）で送った
- レビュー（plan-reviewer）：置換の絞り込みを transactionFilter から `changeFilter` にした（transactionFilter は後ろから動くので、行IDの置き直しの後に絞り込んで行IDが重なった。1件の置き換えで選択が進まなかった）。執筆表示の検索が隠れた行IDの一致に止まり続けるのを直した。重ね表示の「開く前の場所」を最初の描画で覚え、中にフォーカスが無ければ外枠に入れる（パレット・シーンを開く・スタブでフォーカスが戻らず、辺のダイアログが開いた直後に Esc で閉じなかった）。F5 などで再生へ移るときもフォーカスを外す
- `scripts/check-all`：成功（Rust 451件、拡張 26件、Lezer 43件、アプリ 220件）
- 人の確認 H42（Windows のキーの表記と Ctrl+数字、日本語入力での検索の欄（変換中の Esc で欄が閉じないか）、ウィンドウの最小、OS の暗い外観）

### 2026-10-09 T4-13 画面の状態を残す（人の追加の依頼。D085）

- 作ったもの
  - 一度開いた画面（企画、フロー、設定DB、素材、変数、検証、AI実行、出力、環境設定）を、ほかの画面へ移っても `hidden` で隠して残す（`shell/KeepAlive.tsx` で隠している間は描き直さない。プレビューは残さない。作品を開き直したら作り直す。U5）
  - フローの初めの表示：全体を収めた表示（`getViewportForBounds`）が読める縮尺 0.8 より小さければ、その縮尺で図の左端と開始のシーンのあたりを見せる（`graph/model.ts` の `readableViewport`。ReactFlow の `fitView` の指定はやめた。粒度を変えたら、今の粒度のノードがそろって計測し終えてから求める。U6）
  - シーン一覧で、カーソルのあるシーンを示す（U8）。押したらカーソルが入るのは前からだった（点検の U8 の後半は撮るのが早すぎた誤り。`docs/ui/audit.md` を直した）
  - プレビュー中は左端のバーで本文を選んだ形に。集中モードで左端のバーを隠すのは本文の画面だけ（U16）
  - 問題の一覧（検証の画面と文脈パネル）に、本文の診断の行の番号とシーンのIDを出す（`check/group.ts` の `diagnosticPlaces`。改行を UTF-8 のバイトで数える。U17）。設定ファイルの診断には出さない（選ぶとその画面を開く）
- テスト：`app/test/check.test.ts`（行とシーン。CRLF、全角、シーンの前、ほかのファイルのシーン）、`app/test/graph.test.ts`（初めの表示）
- 実機（`.app` にまとめたデバッグビルド）：設定DBで選んだ「紬」が本文へ行って戻っても残る。フローのシーンの粒度が読める縮尺で開始のシーンから開き、章→シーンと切り替えても同じ。シーン一覧に今のシーン、検証と文脈パネルに「34行 · s011」のような位置。プレビュー中は左端の「本文」が選ばれる。文脈パネルから設定DBのキャラを2回続けて開ける。ソースに書きかけて画面を移り「はい」を選ぶと、戻ったときに書きかけが消えている
- レビュー（plan-reviewer）：画面を残したことで出た3つを直した。設定DBへの依頼の番号を増え続ける数にした（前は処理すると null に戻して番号が1に戻り、残った画面が2回目の依頼を無視した）。粒度を変えた直後に前の粒度のノードで表示を決めないようにした。`leaveSettings` で「破棄して移動」を選んだら、その画面を外して作り直す（隠れた画面に書きかけが残らないように）。あわせて、外部で直してもバージョンの数に入らないファイル（`export/book.yaml` などとプラグイン、`assets/` のファイル）を、画面を見せるたびに読み直すようにした（App の `shownCount`）
- `scripts/check-all`：成功（Rust 451件、拡張 26件、Lezer 43件、アプリ 214件）

### 2026-10-09 T4-12 書いたものを失わないようにする（人の追加の依頼。D085）

- 作ったもの
  - ソース表示の未保存を聞くフック `bible/useSourceGuard.ts`（設定DB・変数の画面の同じ処理をまとめた）。企画の画面のフォームへの切り替えも聞くようにした（U1）
  - 別ウィンドウのプレビューの「エディタで表示」は、App の `leaveSettings` を通してから本文へ移る（U2）。画面を切り替えるときは、先にフォーカスを外す（入れかけの欄を離れたときに書くため。キーで切り替えるときにも効く）
  - 環境設定の「この端末での上書き」は、欄を離れたとき（変換中でない Enter、選んだとき）に保存する（Z1、U3）。保存のボタンはやめ、「欄を離れると保存します」と出す。判断は `preferences/connection.ts` の `overrideSave`（比べる先は最後に保存を依頼した値）・`overrideOutputProblem`。正しくない欄なら保存せずに「正しくない欄があるので、上書きを保存していません」と出す
  - フローの「自動整列」は、その粒度に動かした位置があるときだけ聞く。「キーを消す」も聞いてから消す（U4）
  - `.claude/rules/frontend.md` に、ソース表示の確認、上書きの保存、自動整列のルールを書いた
- テスト：`app/test/preferences.test.ts` に5件（変わっていない、保存する値、正しくない・R221、出力トークンの上限の通知、最後に保存を依頼した値と比べる）
- 実機（`.app` にまとめたデバッグビルド、houkago のコピー）：企画のソースに書きかけてフォームを押すと「concept.md に保存していない変更があります。破棄して移動しますか？」が出て、「いいえ」で残り「はい」で捨てる。自動整列は動かした位置が無ければそのまま、あれば聞く。環境設定のモデルの欄を離れると保存され、出力トークンの上限にコンテキスト長と同じ値を入れても保存しない。この端末の `ai.toml` は試す前に退避し、試した後に戻した（`cmp` で同じことを確認した）。キーを消すは試した接続先にキーが無いのでコードで、別ウィンドウからの「エディタで表示」もコードで確認した
  - 作業用の `HOME` で起動すると、システムのダイアログ（キーチェーンらしい）でウィンドウが止まった。普段の `HOME` で起動し、端末の設定は退避して戻す形にした。画面操作ツールでウィンドウを前に出すには `osascript`（System Events の `frontmost`）が要った
- レビュー（plan-reviewer）：保存しなかったときに前の「保存しました」が残る点を直した。比べる先を最後に保存を依頼した値にし（同じ値を2回書かない、取り直す前に打ち直した値を書きそびれない）、欄を離れたときの保存では `busy` を立てない（ほかのボタンを止めない）ようにした
- `scripts/check-all`：成功（Rust 451件、拡張 26件、Lezer 43件、アプリ 212件）

### 2026-10-09 人の判断（画面の点検の Z1〜Z5）

- Z1〜Z5 はすべて推奨案のまま（D085）。Z5 の順に、T4-12（失う）・T4-13（画面の状態）・T4-14（キーボードと重ね表示）を Claude Code で直し、T4-15 で Claude Design に渡すものをそろえる。人の依頼：Claude Design に渡す時期が来たら通知する
- `docs/ui/README.md` の狭いウィンドウのルールを、Z2（ウィンドウの最小 1024×700、1280より狭いときは文脈パネルをたたむ）に書き換えた

### 2026-10-09 T4-11 画面の見た目と操作感の点検（人の追加の依頼。D084）

- 人の相談：ツールのデザインと操作感を見直したい。Claude Code と Claude Design のどちらに依頼するのがよいか。答え：操作感は Claude Code、見た目の方向は Claude Design（今のモックの出所）。何が困るかはまだ漠然としているので、まず Claude Code が今のアプリを点検して分ける（人が推奨案を選んだ）
- やったこと
  - サンプル houkago のコピー（作業用の場所。Git の作業ツリーにして、変えたものは戻した）を、`.app` にまとめたデバッグビルド（`pnpm -C app tauri build --debug --bundles app`。`tauri dev` の素の実行ファイルは画面操作ツールからウィンドウが見えないため）で開き、全画面と、幅1026の狭いウィンドウを撮った（`target/ui-audit/screens/`、29枚。コミットしない）
  - モックを headless の Chrome で 1440×900 の画像にし（`target/ui-audit/mockups/`）、見比べた
  - 代表的な流れを操作して確認した：企画書のソースの書きかけがフォームへの切り替えで通知なしに消える（U1）、設定DBで選んだエントリが画面を移ると戻る（U5）、⌘F で何も出ない（U9）、フローの「スタブを足す」が Esc で閉じない（U12）、自動整列に確認が無い（U4）、壊れた設定を保存するとエントリの中に E801 が出る
  - 報告 `docs/ui/audit.md`：操作感 U1〜U19、見た目 V1〜V12、Claude Design に渡すもの、人が決めること Z1〜Z5。画像とモックを並べたページ：https://claude.ai/artifact/XfcRNJu6jTeaEswCJh38gv
- レビュー（plan-reviewer）：引用を約30か所コードと突き合わせた。直したもの：U2 の根拠（確認を通らずに下書きを失う経路は、別ウィンドウのプレビューの「エディタで表示」だった）、V1 の幅（縮んだ画像の上で測っていたので CSS の値に）、U9・V12 の根拠、U17 の行、U14 の担当、Z5 に V12（Z3）を入れる、Z1 に環境設定のキーと R221 の例外
- アプリのコードと `samples/` は変えていない（未追跡の `samples/houkago/layout.json`・`export/pdf/` は人のもので、触っていない）
- 人の確認 H41（報告を読み、直すものと Z1〜Z5 を決める）。直すタスクは、人が選んだ後に足す

### 2026-10-09 人の判断と確認（フェーズ4の残り）

- Y3（タスクごとのコンテキスト長と出力トークンの上限の上書き）：対応しない。人の考え：コンテキスト長によって出力トークンの上限を切ることがそもそも適切でない。返す量を制限しても失敗した応答の API の費用はかかるので、事前に思考量（エフォートなど）を調整できるほうがよい。これを Y9 として3節に足した。人の判断：作る候補として残す（将来用。確認の途中で、ほかの対応が要るかもしれないので今は作らない）
- Y5（設定の段階の後に `project.toml` を読めないときの数え方）：対応しない（まれ）
- Y6（LLM を呼ぶ CLI）：対応しない（必要になったときに考える）
- 人の確認 H32〜H35 は済（H39・H40 も済）。残りは H36〜H38

### 2026-10-09 T4-10 出力トークンの上限の上書き（人の追加の依頼。D083）

- 人の報告：ローカルの推論モデル（LM Studio、コンテキスト長 262144）で、生成がちょうど 4096 トークンで終わり（考える分だけ）、「思考だけで長さの上限に達し、回答がありません」で止まった。出力トークンの上限は `min(コンテキスト長 / 4, 4096)` で固定で、コンテキスト長を増やしても 4096 より増えなかった
- 作ったもの
  - 接続先の設定 `output_tokens`（`project.toml` の `[ai.<名前>]`、端末の `ai.toml` の `[connections.<名前>]`。端末 → project.toml → 既定。正の整数でなければ E802）。`Connection.output_tokens` と `Connection::budget`、`ConnectionStatus` の `output_tokens`（解決した値。書いていなければ既定から決めた値）・`project_output_tokens`・`override_output_tokens`
  - `ai::TokenBudget`（コンテキスト長と出力トークンの上限。`u64` からも作れるので、コンテキスト長だけを渡す呼び出しは今までどおり）。`assemble` は出力トークンの上限を引いた残りを文脈の上限にし、`Assembled.output_tokens` に持つ。出力トークンの上限を書いて、それがコンテキスト長以上なら実行できない理由にする。`max_tokens` は今の計算（コンテキスト長 − 文脈の上限）のままで、上書きした値になる
  - 誤りの文：`AiError::ThinkingOnly { chars, max_tokens }`。「思考だけで出力トークンの上限（N トークン）に達し、回答がありません（思考 X 字）。環境設定で接続先の「出力トークンの上限」を増やすか、思考を無効にしたモデルを使います」。`ensure_answer` に送った `max_tokens` を渡す
  - 自律・要約・Tauri の文脈の組み立ては `conn.budget()` を渡す
  - Tauri の `set_ai_override` に `output_tokens`。環境設定の接続先に「出力トークンの上限」の表示と上書きの欄（読み方はコンテキスト長と同じ。コンテキスト長以上なら通知して保存できない。`connection.ts` の `parseOutputTokens`・`outputTokensProblem`）。AI実行の画面の見積もりの文に「出力トークンの上限」
  - CLI `scn ai context --output-tokens N`（省くと接続先の `output_tokens`）。標準エラーの1行目に「出力トークンの上限」
  - 仕様（2節の `output_tokens`・端末の上書き・推論モデルの誤り、9節のコンテキスト長と `max_tokens`）、`docs/guide/scn.md`、用語集、`.claude/rules/*.md`、`CLAUDE.md`
- テスト：`tests/ai.rs` の `output_tokens`（解決の順番、既定、0 は上書きにしない、接続先の様子）と端末の設定のファイルへの書き込み、`thinking_only_is_no_answer`（文に上限の数）、`tests/ai_run.rs`（上書きした値が `max_tokens` になる、コンテキスト長以上なら送らずに実行できない、考えるだけの誤りの文）、`tests/ai_context.rs` の `output_budget`（文脈の上限、既定は今と同じ、実行できない理由）、`analyze` の `toml_ai`（`output_tokens = -5` は E802。スナップショットは診断が1つ増え、`[ai.broken]` の行が 19 から 24 に移っただけ）、CLI の `ai_context`、`app/test/preferences.test.ts`（欄の読み方と通知）、`app/test/ai.test.ts`（見積もりの文）
- レビュー（plan-reviewer）：正しさの誤りは無し。仕様9節の `scn ai context` の書式に `--output-tokens` を足し、`max_tokens` を u32 に収まらないときは u32 の最大に切り詰め（上限なしで送らない）、環境設定の比べ方を保存したときに効く値にし、どちらの欄も空なら比べない（`project.toml` だけの食い違いで、ほかの上書きを止めない）ようにした。出力トークンの上限を書いているときの「入りきりません」の文に、減らしても入ることを添えた。H33・H40 の文を今の画面に合わせた
- `scripts/check-all`：成功（Rust 451件、拡張 26件、Lezer 43件、アプリ 207件）
- 推奨案で決めたこと R221、人の確認 H40（`docs/review-for-human.md`）。H40 は済（2026-10-09。人が、上限が反映されて問題無いことを確認した）

### 2026-10-09 T4-9 設定DBの既定の型とテンプレート集（人の追加の依頼。D082）

- 作ったもの
  - 型のテンプレート集（`scaffold::TYPE_TEMPLATES`、`crates/scn-core/templates/types/*.yaml`）：キャラクター（30の項目。役割の select、読み、二人称、口癖、年齢・性別・誕生日・身長、外見、性格、好き嫌い、得意なこと、欲求・本当に必要なもの・葛藤、秘密、生い立ち、物語での変化、所属・住まい・関わりの深い人物・初登場、イメージカラー、モチーフ、声優、演技メモ。今のキーは残した）、場所、組織、アイテム、用語、出来事（年表）、世界観の決まり、関係、伏線、種族、能力、文化、モチーフ、汎用の14。項目はどれも1行の `- { … }`（型定義のフォームで直せる）
  - `scn new` が汎用のほかの13の型を置く（要らなければ消す）。伏線への昇格で作る型もテンプレートの伏線にした（`ideas::FORESHADOW_TYPE_TEXT`）
  - 型を作るときの元（`typedef::TypeSource`：空・テンプレート・今ある型の複製）。コピーするときは `typedef::retitle_type` で名前の行を替えて `builtin` の行を除き、`workspace::create_type` が `project::parse_entry_type`（読み込みと同じ読み方。`Loader::entry_type_text` に切り出した）で読み直して、名前・builtin・項目を確認してから書く
  - Tauri の `create_type`（`source`）と `type_templates`。設定DBの画面の「＋ 型」に「元にするもの」の選択（テンプレートの説明と項目の名前、名前とIDを入れておく。人が書き換えた欄は変えない）。判断は `bible/typeform.ts`
  - 仕様（`docs/spec/project-files.md` の1節・5節「既定の型と型のテンプレート」・「型定義の書き換え」・8節）、用語集、`docs/guide/scn.md`、`.claude/rules/*.md`、`CLAUDE.md`、`README.md`
- テスト：`scaffold::tests::type_templates_are_readable_and_editable`（どのテンプレートも読み込みの診断が出ず、キーが重ならず、select に選択肢があり、どの項目もフォームで直せる。コードが読むキャラクターのキーがある）、`typedef` の `retitles_types`、`tests/forms.rs` の `types_from_templates_and_copies`（テンプレート・キャラクターのテンプレート・複製から作る、builtin をコピーしない、元を変えない、使われているID・無いテンプレート・無い型・コピーできない書き方を拒否する）、`tests/graph.rs`（`scn new` が13の型を置き、検証は W503 だけ）、`app/test/forms.test.ts`（元の選択肢の値、入れておく名前とID、説明）
- 見た目：一時的なページ（モックの `invoke`）で、「＋ 型」の欄にテンプレートと複製を選び、説明と入れておく名前・IDを確認した（項目の名前が長すぎたので初めの8つと数にし、テンプレートの名前にもIDと同じ番号を付けた）。ページは消した
- レビュー（plan-reviewer）：正しさの誤りは無し。元を選び直したときに人の欄を残す判断を `typeform.ts` の `refillTypeForm` に出してテストを足し、使われている型IDを定義のある型だけにした（コアが拒否するのと同じ。定義の無いフォルダの型IDや、消したキャラクターの型IDをそのまま使える）。仕様のコピーできないときの例を実際の動き（同じキーが2つなら YAML として読めないと通知する）に合わせ、自分の型を指す参照は元の型を指したままコピーすることを仕様と R219 に書いた。`Loader` の doc コメントの位置を直した
- 残った課題：新しい作品では、設定の下書きの文脈で設定DBの型の節が約2200トークンになり、キャラクターの空いている項目が30並ぶ。ローカルの LLM で、ほかの節が早く削られる・応答が切れる・今無いIDへの参照（W806）が増えるおそれがある。実際の LLM で確認する（H39 に足した）
- `scripts/check-all`：成功（Rust 449件、拡張 26件、Lezer 43件、アプリ 206件。警告なし）
- 推奨案で決めたこと R218〜R220、人の確認 H39（`docs/review-for-human.md`）。H39 は済（2026-10-09。人が設定DBのテンプレートを確認した）

### 2026-10-09 T4-8 scn コマンドの使い方の説明（人の追加の依頼。D082）

- 作ったもの
  - `docs/guide/scn.md`：インストール、早見表（したいこと → コマンド）、共通のルール（作品フォルダの指し方、標準出力と標準エラー、`--json`、`-o`、診断の形、終了コード）、コマンドごとの使い方と例（new・format-doc・fmt・check・parse・graph・ir・provenance・ai context・export の各種とプラグイン・lsp）、よくある流れ（外部のエディタと AI エージェント、収録、通読と書き出し、Git）、つまずいたとき。出力の例はサンプルで実際に出したもの
  - `scaffold`：`scn new` が作品フォルダに `SCN.md`（説明の見出しを替え、書いたバージョンを添える）を置き、`scn format-doc` が `FORMAT.md` と一緒に書き直す（`GENERATED_DOCS`・`stale_docs`・`write_generated_docs`。`format_doc_is_stale`・`write_format_doc` は置き換えた）。`--check` はどちらかが古ければ1で、ファイルごとに通知する
  - 作品フォルダの `CLAUDE.md` のひな形の「最初に読むもの」と「進め方」に `SCN.md` を足した（サンプルの `CLAUDE.template.md` も同じ頭に直した。共通のひな形とそろっていることをテストが見る）
  - `scn --help` の説明の1行を「開発用CLI（フェーズ0）」から直し、説明の場所を添えた
  - 仕様（`docs/spec/project-files.md` の1節と10節）、`README.md`、`CLAUDE.md`、`.claude/rules/rust.md`
- テスト：`scn-cli` の `guide_covers_every_command_and_option`（clap の定義をたどり、すべてのコマンドと長いオプションが説明にあること。プラグインの引数も）、`format_doc`（`SCN.md` の書き直しと `--check`）、`scn-core` の `graph.rs`（`scn new` が `SCN.md` を書く、片方だけ古い・無いときの `stale_docs`）と `scaffold::tests::scn_doc_has_the_guide`
- レビュー（plan-reviewer）：コードの誤りは無し。説明の食い違い（上限で止まったときに出さない診断は W506・W507・W509 だけ、`-o -` で標準出力に書けるのはファイル1つを書くものだけ、エンディングの注記の形、縦書きの既定、エラーの数を通知する書き出し、CLI は端末のコンテキスト長の上書きを読まない、Ren'Py などの書き出しを拒否する理由、`parse` には行IDが付かない、段階1の W806）を直した
- `scripts/check-all`：成功（Rust 446件、拡張 26件、Lezer 43件、アプリ 204件。レビューの後の説明の修正の後は、説明を読むテスト `cargo test -p scn-cli --bin scn` と `scaffold` のテストを走らせた）
- 推奨案で決めたこと R217、人の確認 H38（`docs/review-for-human.md`）

### 2026-10-09 T4-2 の修正（H33 の報告：接続を試す上限）

- 人の報告：LM Studio の推論モデル（qwen3.6）で「接続を試す」と、思考内容 95 字で上限（32 トークン）に達し、答えが出なかった
- 直したこと：「接続を試す」の返す長さの上限を 32 から 1024 にした（`ai::TEST_MAX_TOKENS`。答えは「はい」なので費用はほとんど変わらない）。仕様の呼び出しの節に書いた
- 確認したこと：`cargo test -p scn-core --test ai`（24件）

### 2026-10-09 T4-7 フェーズ4の締めくくり

- 完了の判定（`docs/plan/phase4.md` の「完了の条件」）
  1. ローカルの LLM だけで、組み込みのすべてのタスクを、作品フォルダを書き換えずに端末の設定だけで実行できる：満たした。タスクの接続先（`[tasks.<タスク>]`）とコンテキスト長（`[connections.<名前>] context_tokens`）は端末の `ai.toml` で選ぶ（T4-1）。推論モデルの思考内容は、指摘・要約・提案・下書き・骨格・分類案・企画書と設定の下書きのどれにも入らない（すべて `ai::complete` の `strip_thinking` を通る。T4-2）。構造化出力は OpenAI 互換で選べる（T4-2）。根拠は `tests/ai.rs`・`ai_run.rs`
  2. 企画書と設定の下書きを、生成（企画の画面・設定DBの画面・AI実行の画面）と自律（前段と章の後）から作れる。空いている項目にだけ書き、人の値は案になる。項目の出自が記録され、人が直すと `ai-edited`：満たした（T4-3〜T4-6。`tests/provenance.rs`・`ai_concept.rs`・`ai_entries.rs`・`ai_auto.rs`）
  3. 模擬のサーバーのテストと `scripts/check-all`：満たした（最後の `scripts/check-all` は T4-6 で成功。Rust 444件、拡張 26件、Lezer 43件、アプリ 204件）
  4. 人の確認（H32〜H37）と、実際の LLM での企画書と設定の下書き：待ち
- 整理：推奨案で決めたこと R190〜R216（1節）、人の確認 H32〜H37（2節）、作らずに残したこと Y1〜Y8（3節の「フェーズ4で作らずに残したこと」）。`CLAUDE.md` と `README.md` の「現在のフェーズ」を更新した
- 新しい作業は始めず、人の判断を待つ

### 2026-10-09 T4-6 自律に企画と設定を入れる

- 作ったこと
  - 自律の企画と設定の段階（`ai::AutoStages`、`run_stage`）：前段の「企画書の空欄を埋める」（`draft_concept`）と「不足している設定を作る」（`draft_entries`）、章の後の「章の後に設定を作る」（`draft_entries`）。書き方は企画書と設定の下書きと同じ（`AutoHost::write_concept`・`write_entries`）。段階の後の検証（W701・W702、W805・W806・W202）を数える。取り消したら、その段の下書きは書かない。タスクが無ければ、その段は行わずに続ける。段階の結果（`AutoStage`）と進み具合（`AutoEvent::Stage`・`StageDone`）
  - 空の `{"entries": []}` を読める応答にした（足すものが無い）
  - Tauri：`ai_auto` の `stages`。段階のタスクもクラウドの確認に入れる。段階を選んだ自律の間は、企画書と設定DBを書き換えるコマンドを拒否する（`refuse_settings_during_auto`）。ブランチでは書いた企画書・エントリ・出自の記録もコミットする
  - 画面：自律の画面に段の選択、進み具合の段、結果の「企画と設定の段階」（書いた項目・作ったエントリ・検証・案）。段階を選べばスタブの無い章でも実行できる
  - 推奨案で決めた（R213〜R216）。依存は足していない
- 再レビューで直したこと：自律の後に設定を読み直せなくても、結果は返す（設定は null）。残したこと：設定の段でファイルを書いた後に `project.toml` を読めないと、書けたエントリを書けなかったと数える（まれ。`write_settings_file` の読み直しの誤り）
- 確認したこと：`scripts/check-all` 成功（Rust 444件、拡張 26件、Lezer 43件、アプリ 204件）。`tests/ai_auto.rs`（3つの段と章の順、空いている theme に書き人の tone は案、章の後に miura の空欄、段階の後の検証（サンプルにもともとある W701）、段階の通知、出自のタスク、タスクが無い段は行わない、取り消したら書かない）、`app/test/ai.test.ts`（段の進み具合と文）。確認用のページ（コミットしていない）で自律の画面の段の欄と結果を見た
- レビュー（`plan-reviewer`）で直したこと：テストが足りなかった（章で出た新しい話者を章の後の段で作る、前段で上限に達したら章へ進まない、ブランチにコミットするファイル（`written_paths`））。段が途中で抜けると終わりを通知せず「実行中」が残った（`run_auto` が必ず `StageDone` を出す）。段で出自を書けなかったことを捨てていた（段階の通知に出す）。段階で書いた後に補完と診断が古いままだった（`ai_auto` が設定を読み直して返す）。確認した後に段を足しても確認が外れなかった（マークに段を入れる）。2つの段の同じ項目の案が混ざった（見分けに段階の名前）。段の文が数だけだった（作ったエントリと書いた項目を名前で）。前段の後に止めたときトークン数が0になった。設定の段の途中で書けないと、作ったエントリをコミットから落とした（書けないエントリだけ飛ばして続ける）。あわせて、「章の後に設定を作る」を選んだら章の点検で W202 を数えない、AI のブランチで書いた案は見せるだけ、アイデアメモの書き換えは止めない、規約（`rust.md` の Tauri の節）
- 人の確認：H37

### 2026-10-09 T4-5 設定の下書き

- 作ったこと
  - 出力の形 `entries`（`generate`）と組み込みのタスク `draft_entries`（ひな形と両サンプル。文脈は企画書・メモ・キャラクター・用語・設定DBの型・不足している設定）。出力の指示と構造化出力の返す形（`entries`）
  - 文脈の項目 `types`（設定DBの型と項目）と `missing_entries`（不足している設定と、空いている項目のあるエントリ）。削る順にも足した
  - 不足している設定（`ai::missing_entries`）：本文の未登録の話者（W202。回数）、企画書の主要キャラにあってエントリの無いキャラ、参照先の無い参照（W806 の判断を `bible::missing_refs` にまとめて共通に）。空いている項目（`ai::empty_fields`）
  - 応答の読み方（`ai::parse_entries_draft`）と書き方（`Workspace::write_entries_draft`）：新しいエントリは `status: ai-draft` で作り（型の順、出自 `ai`）、今あるエントリは空欄だけ（`plan_entry_write`。企画書と共通の `plan_fields`）。対象のエントリだけに書く形（`with_entry_target`、Tauri の `task_for` の `route` で渡す）
  - 文体を必ず入れて削らないのは、本文を書くタスク（出力が `draft`）だけにした（`writes_body`。企画書の下書きにも効く）
  - 画面：設定DBの画面に「不足している設定をAIで作る」と「空欄をAIで下書き」（`bible/AiDraftPanel.tsx`）、結果の文（`entriesWrittenText`）と案。AI実行の結果は、ファイルごとの案を並べる（`RunResult.fields` をリストにした）
  - 推奨案で決めた（R208〜R212）。依存は足していない
- 確認したこと：`scripts/check-all` 成功（Rust 441件、拡張 26件、Lezer 43件、アプリ 203件）。`tests/ai_entries.rs`（不足している設定と空いている項目、2人以上に当てはまる話者と型の定義の無い型を除く、1行に1つの JSON・伏線の回収・名前の重なるキャラを作らない、エントリの案の採用、文脈の節と文体が要らないこと、対象のエントリ、読み方と読まないもの、新しいエントリの内容と出自、空欄と案、作った後に不足している設定が消える、対象だけに書く、模擬のサーバーで構造化出力の返す形）、`tests/ai_context.rs`（`ai_context__houkago_draft_entries.snap` を読んで受け入れた）、`app/test/ai.test.ts`（結果の文、履歴）。確認用のページ（コミットしていない）で、設定DBの画面の欄と結果を見た
- レビュー（`plan-reviewer`）で直したこと：2人以上に当てはまる話者（W202 は出る）を未登録の話者にしていた（`resolve_character_in` で除く）。書かなかった理由（`EntriesWritten.notes`）と読まなかった理由が、設定DBの画面に出ていなかった（`RunResult.notes` と結果の欄に出す。エントリを選んでいなくても結果を出す）。エントリの案の採用のテストが無かった。あわせて、今あるキャラクターと名前・呼び名が重なる新しいキャラクターは作らない、型の定義の無い型への参照は不足している設定から除く、型の定義の無いキャラクターの型で呼び名を伝えない、伏線の `payoff` はシーンIDのリストも受け付ける、1行に1つの JSON の応答も読む
- 人の確認：H36

### 2026-10-09 T4-4 企画書の下書き

- 作ったこと
  - 出力の形 `concept`（`generate`）と組み込みのタスク `draft_concept`（ひな形と両サンプル。文脈は企画書・メモ・キャラクター・文体）。出力の指示と、構造化出力の返す形（`concept`）
  - 応答の読み方（`ai::parse_concept_draft`）：JSON の対応表を、コードブロックと前置きを越えて読む。知らないキーと形の合わない値は読まずに通知する
  - 書き方（`ai::plan_concept_write`、`Workspace::write_concept_draft`）：空いている項目と、ひな形のままの本文にだけ書き、出自 `ai` を記録する。値のある項目は案（`FieldProposal`）。企画書が無ければひな形で作る。読めない企画書には書かない
  - 案の採用（`Workspace::adopt_field_proposal`）：その項目を案で置き換え、出自 `ai`。外部でその項目が変わっていれば書かない
  - `bible::set_field` が、対応表のリストを1行に1つの `- { … }` のブロックのリストで書くようにした（`id`・`name` を先に）。`endings` をひな形と同じ形で書くため
  - `is_skeleton` は出力が `draft` のものだけ（企画書の下書きを骨格と取り違えない。アプリも）
  - 画面：AI実行の結果と企画の画面の「AIで下書き」に、書いた項目の文と案（`ai/FieldProposals.tsx`）。履歴の文
  - 推奨案で決めた（R204〜R207）。依存は足していない
- 確認したこと：`tests/ai_concept.rs`（読み方と読まない値、空いている項目だけに書く・人の項目は案・`endings` の形・本文、もう一度書いても書かない、人の本文は案、企画書が無ければ作る、読めない企画書には書かない、採用と出自と外部の変更、模擬のサーバーで実行して構造化出力の返す形）、`tests/ai_context.rs`（新しいタスクの文脈のスナップショット `ai_context__houkago_draft_concept.snap` を読んで受け入れた）、`app/test/ai.test.ts`（見せ方の文、履歴、骨格の判断）。確認用のページ（コミットしていない）で、案の並びと採用を内蔵ブラウザで見た
- レビュー（`plan-reviewer`）で直したこと：仕様の読まない値の書き方（短い項目はどれも改行を含めば読まない）、`endings` の `name`・`intent` と `volume` の知らないキー・読める値の無い `volume` を通知せずに落としていた（通知する）。あわせて、CRLF の企画書でひな形のままの本文を見分けられなかった（改行の種類を比べない）、書けなかったときの結果の文
- `scripts/check-all` 成功（Rust 432件、拡張 26件、Lezer 43件、アプリ 202件）
- 人の確認：H35

### 2026-10-09 T4-3 企画書と設定の出自（ファイルと項目）

- 作ったこと
  - 出自の記録に項目の形（`file`・`key`。本文は `#body`）を足した（`provenance::Record`。行の記録の形は変えない。どちらか一方だけが読める記録）。今の出自は `latest_fields`
  - 人が直した AI の項目：`Workspace::set_entry_field`・`set_entry_body`・`write_entry_source`（フォーム、本文の欄、ソース表示）が企画書かエントリを書いた後に、書く前のディスクの内容と比べて `ai-edited` を書き足す（`edited_ai_fields`）。アイデアメモは数えない。書けなかったら、設定を書いた後の応答の `provenance_problem` で通知する
  - エントリのIDを変えてファイルの名前が変わったら、項目の今の記録を新しいパスで書き足す（`moved_field_records`）
  - 一覧：`provenance_field_rows`（今ある項目だけ）。`scn provenance` とアプリの「出力」の一覧・CSV に、行の後ろに項目の行を続け、CSV に「項目」の欄を足した。数も出す
  - 画面：設定DBの画面と企画の画面で、AI の項目に線とラベル（`ai` 実線、`ai-edited` 点線）、`status: ai-draft` のエントリの見出しに「AI下書き」（`bible/origin.ts`）
  - 推奨案で決めた（R201〜R203）。依存は足していない
- 確認したこと：`scripts/check-all` 成功（Rust 427件、拡張 26件、Lezer 43件、アプリ 201件）。`tests/provenance.rs`（項目の記録の読み書きと読めない形、壊れた YAML を数えない、作り直したら打ち消す、フォーム・本文の欄・ソース表示での `ai-edited`（人の項目・同じ値・前後の空白・もう ai-edited は数えない）、IDの変更でコピーする、項目の一覧と CSV）、`crates/scn-cli/tests/cli.rs`（`scn provenance` の項目の行・数・CSV・JSON）、`app/test/bible.test.ts`（マークの判断）。確認用のページ（コミットしていない）で、線とラベルの見た目を内蔵ブラウザで見た
- レビュー（`plan-reviewer`）で直したこと：ソース表示で YAML を壊した・直したとき、値の分からない AI の項目まで `ai-edited` にしていた（フロントマターを両方読めたときだけ比べる）。消したエントリと同じIDで作り直したとき・名前の変更の移り先に、古い AI の記録が当たっていた（`human` の記録で打ち消す。`reset_field_records`）。計画書の完了条件、仕様の一覧の欄と名前の変更の扱い、CLAUDE.md の `scn provenance` の説明
- 人の確認：H34

### 2026-10-09 T4-2 推論モデルと構造化出力

- 作ったこと
  - 思考内容：応答の本文の初めの `<think>…</think>`（`<thinking>` も、閉じが無ければ終わりまで、閉じだけのときはその前まで）を除いて読む（`ai::strip_thinking`）。OpenAI 互換の `reasoning_content`・`reasoning` と Messages API の `thinking_delta` は本文に入れない。字数を `Completion::thinking_chars` に数え、進み具合の差分は `ai::Received`（`Text`・`Thinking`）で渡す（ストリームの途中で、思考中かを `ThinkTracker` で見分ける。タグが分かれて届いても）。タスクの実行と自律の各段は、思考だけで上限に達して回答が無ければ誤り（`ensure_answer`、`AiError::ThinkingOnly`）。「接続を試す」は誤りにせず、結果の文に出す
  - 構造化出力：接続先の `structured_output`（`project.toml` の `[ai.<名前>]` と端末の上書き。OpenAI 互換だけ。既定は使わない）。真なら、指摘・提案（差分）・メモの分類案の依頼に `response_format`（`json_schema`。`ai::output_schema`）を付ける（`ChatRequest::schema`。`chat_request` はタスクを受け取る）。拒否されたら（400・422）誤りの文に通知を添える。環境設定に「構造化出力（JSON の形を指定）」の欄、送る前の確認に通知
  - 進み具合：「思考中です · 受け取った文字 N」（`ai-run-progress` の `thinking`、`progressText`）
  - ひな形の `project.toml` のコメントに、LM Studio の URL、`context_tokens`、`structured_output` を足した
  - 端末の上書きの書き方を `MachineSettings::set_override(name, Override)` にまとめた（項目が増えたため）
  - 推奨案で決めた（R197〜R200）。依存は足していない
- 確認したこと：`scripts/check-all` 成功（Rust 421件、拡張 26件、Lezer 43件、アプリ 200件）。`tests/ai.rs`（`<think>` がストリームの途中で分かれる・思考内容の無い応答はそのまま・閉じだけ・`<thinking>`・閉じない・`reasoning_content` のストリームとまとめての応答・思考だけで上限・構造化出力を付ける条件と送信内容の見せ方・拒否されたときの通知）、`tests/ai_run.rs`（構造化出力の指摘のタスクで、思考内容を除いて `{"findings": [...]}` を読む、思考だけで上限なら誤り）、`app/test/preferences.test.ts`（接続を試した結果の文、構造化出力の欄）、`app/test/ai.test.ts`（進み具合の文）
- レビュー（`plan-reviewer`）で直したこと：`structured_output` の読み込み（E802。fixture `settings/toml_ai` に足した）と決め方（端末の上書き → `project.toml` → 使わない、`anthropic` は使わない）のテストが無かった。あわせて、`reasoning_content` と `reasoning` の両方があるとき二重に数えていた（先にあるものだけ）、思考を無効にしたモデルの空の `<think></think>` を数えていた（前後の空白を除いて数える）、仕様の閉じのタグの書き方、構造化出力の通知を出す確認の範囲（自律と同期には出さない）を直した
- 人の確認：H33

### 2026-10-09 T4-1 タスクの接続先とコンテキスト長を端末で選ぶ

- 作ったこと
  - 端末の設定（`ai.toml`）に、タスクごとの接続先（`[tasks.<タスク>] model`）と、接続先ごとのコンテキスト長（`[connections.<名前>] context_tokens`）の上書きを足した。仕様は `docs/spec/project-files.md` の2節と9節
  - タスクの接続先の決め方（端末の上書き → 定義の `model` → 既定）を Tauri からコアの `ai::task_connection`・`task_connection_name` に移した。AI実行・ほかの画面からの実行・自律とその点検・要約は、すべてこれを通る。端末で選んだ接続先が作品に無ければ、定義へ戻さずに通知する
  - AI実行の画面の見出しに「この端末の接続先」（定義のまま・作品の接続先）。選び直すと送信内容の確認をやり直す。一覧の行き先に「端末」を添える。環境設定の接続先に「コンテキスト長（トークン）」の上書きの欄と、今のコンテキスト長
  - 推奨案で決めた（R194〜R196）。依存は足していない
  - レビュー（`plan-reviewer`）で直したこと：選び直しても、自律と同期の「クラウドへ送ることを確認しました」が残り、別のクラウドへ確認せずに送れた（コアは真偽しか見ていなかった）。確認した送信先（エンドポイントとモデル。`Connection::destination`）を渡してコアが照合するようにし、画面も送信先が変われば確認を外す（自律のタスクを切り替えたときも外れる）。自律の途中の呼び出し（`AppAutoHost::connection`）も、確認した送信先でなければ送らない（実行の途中で `project.toml` が変わったとき。前からあった穴）。上書きしたコンテキスト長で文脈を組むことのテストが無かった（`assemble` で上限と、入りきらないときを確認した）。用語集の「端末の設定」が古かった
- 確認したこと：`tests/ai.rs` の `task_connection_order`（決め方の順、作品に無い接続先、コンテキスト長の宣言・上書き・既定、上書きした長さで文脈を組む・入りきらなければ拒否する、0 を上書きにしない、端末の設定のファイルへの書き読み、環境設定の様子）、`app/test/ai.test.ts`（送信先の並べ方）、`app/test/ai.test.ts`（選択肢と行き先の文）、`app/test/preferences.test.ts`（コンテキスト長の欄の読み方）。確認用のページ（コミットしていない）を内蔵ブラウザで開き、AI実行の画面の選択（選ぶと「ローカル · 端末」に変わり、許可の通知が消える）と、環境設定の欄（誤った値で通知して保存できない）を見た
- `scripts/check-all` 成功（Rust 413件、拡張 26件、Lezer 43件、アプリ 198件）
- 人の確認：H32

### 2026-10-09 T3-1 の一部（H20：ローカルの LLM の URL）

- 人の確認の報告：H20 で LM Studio を試したところ、「接続先が途中で誤りを返しました：Unexpected endpoint or method. (POST /chat/completions)」で失敗した。URL の上書きに LM Studio の「Reachable at」の `http://127.0.0.1:1234` をそのまま入れていた（仕様は `/v1` まで。`http://127.0.0.1:1234/v1` にすれば `/v1/chat/completions` へ依頼する）
- 直したこと：URL にパスが無いことを通知する（勝手に `/v1` を足さない。R193）。コアの `ai::missing_path_hint`、`complete` の誤り（404・405 と途中の誤り）の文に添える、`ConnectionStatus.url_hint` を環境設定の URL の下に出す
- 確認したこと：`tests/ai.rs` に、パスの無い URL で LM Studio と同じ誤り（200 と 404）を返す模擬のサーバーのテストと、パスがあれば添えないテスト、環境設定の様子の `url_hint` のテストを足した
- レビュー（`plan-reviewer`）：直す指摘は無し。画面の言葉を「経路」から「パス」に（用語集の「経路」は通読の経路）、仕様書（`docs/spec/project-files.md`）に通知方法を一文足した。パスの無いまま動くクラウド（DeepSeek など）でも通知が出るのは、R193 で承知のうえ（「多くの接続先は」と書く）
- 確認したこと（続き）：`scripts/check-all` 成功（Rust 412件、拡張 26件、Lezer 43件、アプリ 195件）。言葉を直した後に `cargo test -p scn-core --test ai`（16件）と `pnpm lint` を走らせた
- 残った課題：人が `/v1` を付けて H20 を確認する

### 2026-10-09 T3-1 の一部（H3・H5 の確認と、素材のフォルダ・プレビューの音量）

- 人の確認の報告：H3 は直したラベルで見やすくなった（済）。H5 はプレビューを操作でき、素材を置いて音も確認した（済）。あわせて2つの依頼：素材を足すときに作品の素材のフォルダを Finder で探すのに手間取ったので、今のフォルダを開くかパスをコピーできるとよい。プレビューで素材ごとの音量がまちまちでうるさいものがあったので、全体の音量とミュートがほしい
- 作ったこと
  - 素材の画面：素材のフォルダ（`assets/`）の絶対パスを見せ、「フォルダを開く」と「パスをコピー」。素材を選ぶと「場所を開く」（ファイルを選んだ状態で）か「置く場所を開く」と「パスをコピー」。Tauri の `asset_location`（`assets/` の外は拒否する。OS の `open`・`explorer` で開く。場所の決め方 `asset_target` にテスト）、`core/api.ts` の `assetLocation`・`copyText`（クリップボードの API が拒否されたら、選んでコピーする）
  - プレビュー：ヘッダーバーに「ミュート」と音量のつまみ（BGM と効果音に共通。`preview/sound.ts`、この端末に保存する、別ウィンドウとも合わせる）
  - 推奨案で決めた（R191・R192）。依存は足していない
  - レビュー（`plan-reviewer`）で直したこと：別ウィンドウとの音量の同期が、続けて変えると互いに書き返し合った（同期をやめ、人が操作したときだけ覚える。D055 のウィンドウどうしで状態を共有しないルールにも合わせた）。Windows でカタログの `/` 区切りが混ざったパスになり、長いパスの接頭辞 `\\?\` も付いた（OS の区切りで積み、マークを外す）。macOS でフォルダを `open` に渡すと `.app` のようなバンドルが起動した（素材のフォルダそのもの以外は選んだ状態で見せる）。外の判断を Tauri から コアの `assets::asset_location` に移し、確認できないものは拒否する（`tests/assets.rs` に外を指すリンクのテスト）。鳴っている効果音に音量とミュートが効かなかった。コピーを押したその場でコピーする（選んだ素材の場所は先に求めて見せる）。人の確認 H31 を足した
- 確認したこと：`scripts/check-all` 成功（Rust 411件、拡張 26件、Lezer 43件、アプリ 195件）。確認用のページ（Tauri の呼び出しを模擬）を内蔵ブラウザで開き、素材のフォルダの欄とボタン、場所を開くときにコアへ渡すパス、パスのコピー（クリップボードの API が拒否される場合の予備で写せた）、ミュートと音量の表示と覚え方を見た（確認用のページはコミットしていない）。Finder が実際に開くかは、人が開発用のアプリで確認する

### 2026-10-09 T3-1 の一部（H3：フロー図の辺のラベル）

- 人の確認の報告：H3 で、フロー図を自動整列すると、辺のラベル（青い文字の条件と選択肢）が重なって読みにくい（同じシーンから出る辺が縦の線を共有し、ラベルが辺の中点に集まって、互いと、ルートのレーンの見出しと、ノードに重なっていた。段の間はノードの間で 48px しかなかった）
- 直したこと：ラベルを行き先のノードの手前に置く辺（`app/src/graph/edges.tsx` の `LabeledEdge`。縦の線を出元のそばに寄せる）、同じ行き先に入るラベルの振り分け（`graph/model.ts` の `withLabelSlots`・`labelPlacement`）、ラベルを出すときの段の間（`LABEL_COLUMN_GAP`）、ラベルの見た目（枠と背景、長いラベルは省略して全文はマウスを載せて見せる）。推奨案で決めた（R190）
- 確認したこと：`scripts/check-all` 成功（Rust 409件、拡張 26件、Lezer 43件、アプリ 192件）。`app/test/graph.test.ts` にラベルの振り分けと段の間のテストを足した。houkago のフロー図（コアの本物の構造データ）を確認用のページで描き、内蔵ブラウザで、ラベルが重ならずレーンの見出しにもかからないことを見た（確認用のページはコミットしていない）
- 残った課題：人が H3 をもう一度確認する

### 2026-10-09 T3-17 完了（フェーズ3の締めくくり）

- 完了の判定（`docs/plan/phase3.md` の「完了の条件」）
  1. ロードマップのフェーズ3の内容と、設計検討書で段階3・フェーズ3としたもの：満たした（人の確認を除く）。T3-2〜T3-16 の完了条件は、人の確認の項目を除いてすべて「済」。根拠は各タスクの記録と、`docs/plan/design-check.md` の表
  2. AI の一連の流れ（スタブ → AI下書き → check → 人が直す → 出自が ai-edited）：自動のテストでは段階ごとに確認した（一続きのテストは無い）。下書きの読み取りと書き込みは `tests/ai_generate.rs`（書き込みは `write_draft` を直接呼ぶ）、自律の点検は OpenAI 互換の模擬のサーバーで `tests/ai_auto.rs`、ネイティブの接続（Messages API）は接続の層の `tests/ai.rs`、ai-edited は `tests/provenance.rs`（別の小さな作品で）。実際の LLM（ローカルとクラウド）で一続きに通すのは人の確認（H20〜H25）
  3. 書き出したティラノスクリプト・宴・EPUB・縦書きPDFをそれぞれのツールで開く、VS Code で診断と補完が出る：自動では、書き出しのスナップショット（ZIP と XML の形を含む）と、VS Code の起動のテスト（診断・補完・定義へ移動。T3-16 で手元の VS Code で走らせた）まで。ツールで開くのは人の確認（H26〜H28、H30）
  4. 人の確認（H1〜H30）：すべて未。T3-1（H1〜H17）は、人の確認が届くまで始めない。H18〜H30 も、届いたら同じ形で取り込む（X1）
  - よって、フェーズ3は「人の確認を除いて完了」。フェーズ1・2のゲートも、人の確認を待っている（D052、D062）
- 設計検討書との突き合わせ（`docs/plan/design-check.md`）
  - ロードマップのフェーズ0〜3の内容は、自動で確認できる範囲ではすべて作った
  - 作っていないもの7件（形式の移行、命令の日英名をそろえる整形、マクロ、行IDで引く翻訳・コメント・既読、索引の保存とサムネイル、MCP サーバー、配布）。違えたもの18件（すべてに理由の決定がある）。一部だけのもの（Windows の確認が未、補完と定義へ移動のルールがアプリとコアに2つ、ほか細かいもの。X11・X16）
  - 突き合わせで見つけた文書の古い箇所を直した：仕様書10節の W401 の説明（「フェーズ1でマクロとして解決する」）、R184 と D076 の文面（アプリの補完はコアを呼んでいない）
- レビュー（`plan-reviewer`）で直したこと：完了の条件2の書き方（一続きのテストは無い）、範囲の外の漏れ（LLM の学習や微調整、`@呼出` の再帰、一部だけ作ったものの残り）、突き合わせの表の誤り（ツールが作るファイル、ファイル監視とTauriの方針の3項目、I403 の決定、ai-edited を違えたものに数える、アプリのホバーと参照の言い方）
- 範囲の外の残り：`docs/review-for-human.md` の3節（X1〜X16）に、今の扱いと推奨案を付けてまとめ、ここで止まった（D078）
- 確認したこと
  - `scripts/check-all`：成功（下の T3-16 と同じ件数。この締めくくりでは仕様書の文と文書だけを直した）
  - 突き合わせは、設計検討書の文ごとにコード・仕様書・決定・計画を照合した（作業の一部をサブエージェントに任せ、結論を確認して表にした）

### 2026-10-09 T3-16 完了（人の確認を除く。VS Code拡張）

- やったこと
  - `packages/vscode-scn`（新規）：言語の登録（`.scn`、コメント、括弧）、TextMate の文法（`syntaxes/scn.tmLanguage.json`。行の種類は Lezer の文法と同じ）、言語サーバー（設定 `scn.path` の `scn lsp`）への接続（`vscode-languageclient` 10）、行IDの装飾（薄く・隠す・そのまま。設定 `scn.lineIds` とコマンド「行IDの見せ方を切り替える」、言語サーバーの再起動のコマンド）。esbuild で `out/extension.cjs` にまとめる
  - パッケージにする手順（`README.md`。`npx @vscode/vsce package --no-dependencies`。手元で .vsix を作れることを確認した。配布はしない）
  - 依存（`packages/vscode-scn` の中だけ）：`vscode-languageclient`、開発用に `@types/vscode`・`esbuild`・`vscode-textmate`・`vscode-oniguruma`・`@vscode/test-electron`（計画の「拡張に要る定番のパッケージ」）。esbuild のインストールスクリプトは実行しない（`pnpm-workspace.yaml` の `allowBuilds`）
- 決めたこと（D077。推奨案で決めたことは `docs/review-for-human.md` の R186〜R189）
  - ハイライトの文法、拡張の作り方、行IDの見せ方、拡張のテストとパッケージ
- レビュー（`plan-reviewer`）で直したこと
  - 文法：本文の `---` からメタ情報が始まり次の見出しまで色が付かなかった（見出しの直後だけにした）。閉じていないメタ情報がシーンの終わりまで本文を飲み込んだ（`キー: 値` でない行で終える）。閉じ括弧の後ろに文が続く行が台詞の色になった（入れ子を除いた最初の閉じ括弧が行末にある行だけを台詞にし、閉じ括弧の後ろに文が続けばそこで閉じる。行をまたいで先を読めないので、複数行の台詞の最後の行に文が続くときは、その前の行まで台詞の色になる）。`漢字《《傍点》》` を自動ルビとして読んだ。あわせて、`->` で始まる行はすべてジャンプ、`@raw` の後ろは区切りが要る、全角の空白で挟んだ `@end`、`-` の後ろのタブ、話者の半角の `()`、同じ種類の括弧の入れ子、違う種類の閉じ括弧、台詞の後ろのインライン命令の色。どれも Lezer の行の種類を確認してテストにした
  - 行IDの装飾が全角の `＠raw` を生コードの始まりとして扱った（半角の `@` だけ）。起動の途中に再起動や `scn.path` の変更が来ると止められず古いサーバーが残った（起動と停止を順に行い、止められなければ捨てる）
  - 確認の項目から：信頼していないフォルダでの動き（`untrustedWorkspaces: limited`、`scn.path` はフォルダの設定を使わない）、`.scn` の語の候補を切る、R186 の括弧の書き方を正確にした、H30 に制限モードと通知を足した
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 409件、フロント（拡張 26件、Lezer 43件、アプリ 191件）。警告なし。拡張の型検査とまとめも入った）
  - `pnpm -C packages/vscode-scn test`：26件（サンプル3章の全行の行の種類が Lezer の期待値と同じ、見出し・メタ情報・行ID・文中の記法・選択肢・式の scope、`@raw` の中と全角の ＠、壊れた入力や小説の体裁の行の行の種類（Lezer と同じ）、行IDの見つけ方（UTF-16 の位置、コメントと `@raw`、全角の ＠raw、サンプル）と見せ方の切り替え）
  - `pnpm -C packages/vscode-scn test:vscode`：手元の VS Code 1.141 で、houkago のコピーを開き、言語の登録、言語サーバーの診断、定義へ移動、補完、行IDの見せ方の切り替えを確認した（成功）
- 残った課題
  - 人が VS Code で、見た目（ハイライトと行IDの装飾）と、名前の変更・参照・ホバー、Windows を確認する（H30。完了条件）

### 2026-10-09 T3-15 完了（言語サーバー）

- やったこと
  - `crates/scn-lsp`（新規。`tower-lsp-server`）：初期化（作品フォルダを開く）、文書の同期（丸ごと）、診断（読み込み・構文・意味と検証の段階1を作品のすべてのファイルに）、補完、定義へ移動、参照、名前の変更（と prepareRename）、ホバー、ファイルの監視（設定ファイルの変更を読み直す）。位置の変換は `position` の1か所（UTF-8 のバイト位置と UTF-16）
  - コアに `complete`（アプリのエディタの補完のルールを移したもの）と `navigate`（定義・参照・ホバー）。`rename` に `Symbol::span` と `occurrences`、`layout` に `renamed_layout_text`、`Workspace::relative` を公開
  - CLI の `scn lsp`（大きなスタックのスレッドの上で、1つのスレッドの tokio の実行環境）
  - 依存に `tower-lsp-server` 0.23 と `tokio`（R181。tokio はもう依存にあった）
- 決めたこと（D076。推奨案で決めたことは `docs/review-for-human.md` の R181〜R185）
  - LSP の依存とクレート、作品フォルダと同期、診断の範囲、補完、名前の変更の範囲
- レビュー（`plan-reviewer`）で直したこと
  - 保存してから閉じると、サーバーの本文がディスクより古い内容に戻った（保存したらディスクの内容を取り込み（設定ファイルは読み直し、知らない章は足す）、本文はディスクの内容にそろえ、閉じたら今のディスクの内容を読む。`Workspace::reload_from_disk`）。古い本文で名前の変更の位置を作ってしまうおそれがあった
  - 補完の候補（`＠bg` から `@背景`、呼び名から話者）が VS Code の絞り込みで消える（打った文字を絞り込みの文字にし、`isIncomplete` で返す）。スニペットは受け付けるクライアントだけ
  - 本文の先頭の BOM で0行目の位置が1つずれた（幅0として数える）。診断の位置の変換が診断の数×ファイルの長さに比例した（ファイルごとに行頭の表を作る。2万行の章で 3.2秒 → 0.06秒）
  - 確認の項目から：参照で定義を含めないときはシーンの見出しを除く、CRLF の行の外を `\r` の前に寄せる、名前の変更の通知を `window/showMessage` で出す、エントリのIDの変更を prepareRename で拒否する、フォルダの変更も受け取る（`external_changes`）、補完をアプリにそろえた（題名の無い見出し、`{se ` の後ろの全角空白、2文字の数え方。アプリは `_anon_` を飛び先に出さないようにした）、シーンIDの番号のあふれ、参照と名前の変更でもファイルごとに行頭の表を一度だけ作る
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 409件、フロント 43件と191件。警告なし）
  - `cargo test -p scn-lsp`：結合テスト7件（JSON-RPC をテストの中でやり取り：診断が編集に追いつく・サロゲートペアと全角の行の範囲・閉じたら戻る、補完・定義・参照・ホバー・prepareRename・名前の変更と拒否、設定ファイルの変更で診断が変わる、保存して閉じる、BOM の付いた章、補完の絞り込みの文字とスニペット、エントリのIDの変更を拒否する、監視の無いクライアントで設定ファイルを保存したら読み直す）と位置の変換の単体テスト4件（BOM、行頭の表）
  - `cargo test -p scn-core --test navigate`：5件（houkago で定義・参照・ホバー・補完・空いているシーンID）。`robustness` に補完・定義・参照・ホバーを足した
  - `cargo test -p scn-cli`：`lsp_over_stdio`（`scn lsp` を標準入出力で初期化して終わらせる）
- 残った課題
  - VS Code での確認は T3-16（拡張）で人が行う

### 2026-10-09 T3-14 完了（書き出しのプラグイン）

- やったこと
  - コアに `plugin.rs`（新規）：出力プロファイル `export/<名前>.yaml` の `template`（minijinja のテンプレート。`ir`・`project`・`characters`・`roads`・`profile` とフィルタ `plain`）と `command`（シェルを通さず作品フォルダで実行し、IR の JSON を標準入力で渡す。`{output}` などの置き換えと `SCN_*`、終了コード、標準出力と標準エラー、タイムアウト）。`book.rs` に `pdf_command`・`pdf_timeout`（`plugin::typeset`）
  - CLI の `scn export <プロファイル名> [project-dir] [-o] [--no-ai-drafts]`（clap の外部のサブコマンド）と `scn export pdf --typeset`
  - アプリ：Tauri の `export_plugins`・`export_plugin`、`export_book` の組版（非同期にした）、作品フォルダのコマンドの確認（`command_approved`。アプリの設定のフォルダの `export-commands.json`）。「出力」の画面に「書き出しのプラグイン」のカードと「印刷用 HTML から PDF も組む」のチェック（`export/plugin.ts` の `runApproved`）
  - `docs/spec/project-files.md` の15節（と14節の `pdf_command`、10節、11節、1節）
  - 依存に `minijinja` 2.24（設計検討書の「アーキテクチャ」に名前がある。R174）
- 決めたこと（D075。推奨案で決めたことは `docs/review-for-human.md` の R174〜R179）
  - プラグインのプロファイルと CLI、テンプレートに渡すもの、外部コマンドの実行の仕方、アプリでの実行の確認、縦書きPDFを組むコマンド
- レビュー（`plan-reviewer`）で直したこと
  - CLI に作品フォルダを相対パスで渡すと、区切りを含むコマンドの名前が macOS で見つからなかった（Windows では見つかり、OS で違った）。作品フォルダを絶対のパスにしてから数える。CLI のテスト `export_plugin_relative_project`
  - アプリの確認で、ダイアログを出している間にプロファイルが書き換わると、人が見ていないコマンドが確認したことになった。画面が見せたコマンドの1行を返し、今のコマンドと同じときだけ実行する（違えば再確認する）
  - 置き換えた値の中の `{…}` がさらに置き換わった（左から1回だけ置き換える）。仕様の出力の見せ方（後ろの 64KB を受け取り、画面には約4000字）
  - 確認の項目から：プロファイルの `output` を `export/` の下に限った（R180）、テンプレートのローダーがシンボリックリンクで外へ出ない、スレッドを作れないときにパニックしない、`--typeset` なしで `pdf_command` を実行しないことのテスト。macOS の GUI から開いたアプリの PATH を仕様と H29 に書いた
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 392件、フロント 43件と191件。警告なし）
  - `cargo test -p scn-core --test plugin`：10件成功（テンプレートで両サンプルを書き出したスナップショット `plugin__*_scenes`、外部コマンドで両サンプルを書き出したスナップショット `plugin__*_command`（作業フォルダ、環境変数、引数の置き換えも）、失敗・タイムアウト・見つからない・標準入力を読まない・作品フォルダから数える名前、テンプレートのルール、プロファイル、コマンドの区切り方、PDF を組むコマンド、置き換えは1回だけ、テンプレートのシンボリックリンク）。外部コマンドは、テストの実行ファイルそのものを `scn-plugin-mode=…` の引数で呼ぶ（Rust の小さなコマンド。Windows と macOS で同じに動く。この環境で確認したのは macOS だけ）
  - `cargo test -p scn-cli`：`export_plugins`（テンプレート、`-o -`、外部コマンド、失敗、無い名前、`--typeset` の有り無し）、`export_plugin_relative_project`（親のフォルダから相対パスで作品フォルダを渡す）
  - アプリの画面は、確認用のページ（模擬のコア）を内蔵ブラウザで開き、プラグインの一覧、確認のダイアログの文、失敗とコマンドの出力、PDF も組むチェックと通知を見た（確認用のページはコミットしていない）
- 残った課題
  - 人が Windows と macOS で、プラグインと確認のダイアログ、`.cmd` のコマンド、Vivliostyle での `pdf_command` を確認する（H29）

### 2026-10-09 T3-13 完了（人の確認を除く。EPUBと縦書きPDF）

- やったこと
  - コアに `book.rs`（新規）：出力プロファイル（`export/book.yaml`）、通読の本文から EPUB 3（`mimetype` を先頭に圧縮しない ZIP。package.opf・nav.xhtml・style.css・text.xhtml）と、縦書きPDFを組むための印刷用の HTML（CSS の `@page`）。ルビ、傍点、縦中横、注記、縦書きと横書き。ZIP は `xlsx::Zip` を使う
  - CLI の `scn export epub|pdf [project-dir] [--route | --ending] [--horizontal] [--no-notes] [--no-ai-drafts] [-o]`。アプリの「出力」の画面に「EPUB・縦書きPDF」のカード。Tauri の `export_book`
  - `docs/spec/project-files.md` の14節
- 決めたこと（D074。推奨案で決めたことは `docs/review-for-human.md` の R170〜R173）
  - EPUB の単位（経路ごと）、縦書きPDFの作り方（印刷用の HTML を CSS 組版ツールで）、プロファイル、縦中横と傍点のルール
- レビュー（`plan-reviewer`）で直したこと
  - アプリが `book.yaml` の `notes`・`writing` を使わず、チェックの見た目と結果が食い違った（Tauri の `book_settings` を足し、チェックの初めの値をプロファイルから決める）
  - 傍点の中の数字が縦中横にならなかった。`-o -` で「-」という名前のファイルができた（標準出力に書く）
  - 確認の項目から：最初のシーンの見出しでも改ページして扉を独立させ、`page-break-before: always` を併記した。単位の無い `font_size` と注釈の `/*` を読み飛ばして通知する。書き込みを本文と同じ一時ファイルからの置き換えにした。印刷用の HTML の `<style>` の途中に入っていた `@charset` を EPUB の CSS だけにした。H28 の Vivliostyle のパスを直し、改ページを特に見るよう書いた
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 379件、フロント 43件と186件。警告なし）
  - `cargo test -p scn-core --test book`：4件成功（houkago の灯ルートと amayadori の初めの経路の EPUB の中のファイルのスナップショット、ZIP の形、縦書きと横書き・縦中横・ルビと傍点・注記・XML の文字・印刷用の HTML・プロファイル）
  - `cargo test -p scn-cli`：`export_epub_and_pdf`
  - 書き出した EPUB を Python で開き、`mimetype` が先頭で圧縮していないこと、XML のファイルが整形式であることを確認した。epubcheck と Java はこの環境に無いので、H28 で人が行う
- 残った課題
  - 人が epubcheck、電子書籍の閲覧ソフト、Vivliostyle で組んだ PDF で確認する（H28。完了条件）

### 2026-10-09 T3-12 完了（人の確認を除く。宴への書き出し）

- やったこと
  - コアに `utage.rs`（新規）：出力プロファイル（`export/utage.yaml`）の読み方、IRから宴のシナリオのシート（列 `Command`・`Arg1`〜`Arg6`・`WaitType`・`Text`・`PageCtrl`・`Voice`。開始のシートとシーンごとのシート。ラベルとジャンプだけの流れ、`Selection`、条件つきの `Jump`、`JumpSubroutine`、テキストタグ）と設定のシート（Character・Texture・Sound・Param）、素材のコピーと PNG の仮素材、書き出し（まるごと作り直す。マークの無いフォルダは消さずに止める）。`xlsx` に複数のシートのブック（`xlsx_book`）
  - CLI の `scn export utage [project-dir] [-o dir] [--no-ai-drafts]`。アプリの「出力」の画面に宴のカード。Tauri の `export_utage`
  - `docs/spec/project-files.md` の13節（プロファイル、書き出すもの、名前、変換）。宴の公式の説明（コマンド一覧、Selection、設定のシート、テキストタグ）を調べて決めた
- 決めたこと（D073。推奨案で決めたことは `docs/review-for-human.md` の R166〜R169）
  - テキストタグ、ブックとシート、流れと式、立ち絵と台詞の名前
- レビュー（`plan-reviewer`。宴の公式の説明と突き合わせた）で直したこと
  - 立ち絵のレイヤーを書いていなかったので、宴では2人目が1人目を消した（位置ごとの Character のレイヤーを Layer のシートに足し、`Arg3` に書く）
  - `Wait` の秒と `CharacterOff` のフェードを `Arg6` へ（宴の説明のとおり）。問いかけ文の行の `PageCtrl` に `Input`（選択肢と一緒に見せる）
  - 31文字で切ったシートの名前が重なった（ラベルを決めるときに27文字までに切ってから重なりを避ける）。シートの名前と同じ `*ラベル` の行が重ね定義になるおそれ（書かない）。開始のシート `Start` が新しい作品の `Start` と重なる（`scn_start` にした）
  - 選択肢の文の式の埋め込みの `Param` の行が `Selection` の並びを切った（先に書く）。大きな画面の大きさで掛け算があふれてパニックし、仮素材が巨大になった（u64 で計算し、一辺を4096まで）
  - 確認の項目から：CharacterName が表示の名前と同じなら通知する。宴の `/` と0での割り算、空の `Value`、インライン文字列のセルなどは H27 に足した
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 374件、フロント 43件と186件。警告なし）
  - `cargo test -p scn-core --test utage`：7件成功（両サンプルの書き出しのスナップショット（シートを読める形で）、文中の記法、制御の流れ、プロファイルと素材（PNG とブックのシートの一覧、Layer のシートも）、書き込みと止め方、長いラベルと選択肢の文の埋め込み）
  - `cargo test -p scn-cli`：`export_utage`
  - 書き出した PNG を Python で読み、チャンクの CRC と zlib を確認した
- 残った課題
  - 人が宴で読み込み、エンディングまで遊ぶ（H27。完了条件）

### 2026-10-09 T3-11 完了（人の確認を除く。ティラノスクリプトへの書き出し）

- やったこと
  - コアに `tyrano.rs`（新規）：出力プロファイル（`export/tyrano.yaml`）の読み方、IRからティラノスクリプト（`.ks`）への変換（ラベルとジャンプだけの流れ、`[glink]` の選択肢、`[jump cond]` の条件、`f[…]`・`sf[…]` の変数、JavaScript の式、名前の欄と `[p]`、ルビと傍点、待ちと速さ、`[emb]` の埋め込みと文字、立ち絵の `chara_new`・`chara_face`・`chara_mod`・`chara_show`・`chara_hide`、`[bg]`・`[playbgm]`・`[playse]`、ボイス、`@raw tyrano`）、素材のコピーと SVG の仮素材、書き出し（作り直すフォルダのマーク、人のフォルダと `first.ks` は消さずに止める）。プロファイルの読み方と素材の集め方は `renpy.rs` のものを使う
  - CLI の `scn export tyrano [project-dir] [-o dir] [--no-ai-drafts]`。アプリの「出力」の画面にティラノスクリプトのカード（Ren'Py のカードと共通にした）。Tauri の `export_tyrano`
  - `docs/spec/project-files.md` の12節（プロファイル、書き出すもの、名前、変換）
- 決めたこと（D072。推奨案で決めたことは `docs/review-for-human.md` の R162〜R165）
  - 書き出し先とプロファイル、流れの書き方、開始と first.ks、立ち絵の表示と位置
- レビュー（`plan-reviewer`）で直したこと
  - 初めが `&`・`%` の属性の値（選択肢の文、ルビの読み、表示の名前）が式・マクロの引数として読まれた（文字列の式 `&'…'` にする）
  - 表示中のキャラクターの位置の変更が効かなかった（`[chara_move]` を足した）。エンディングから始め直すと前の立ち絵や音が残った（開始のファイルで舞台を空にする）
  - 選択肢の文の `{se}` を通知せずに捨てていた。CLAUDE.md のコマンドの節に `--no-ai-drafts` が無かった
  - 2回目のレビューの軽い点：位置へ動かすのはすぐに（待ちを増やさない）、始め直すたびに名前の欄が重ならないよう先に消す
  - 確認の項目から：`#名前` には名前の欄の準備が要るので、プロファイルの `setup`（既定でメッセージ枠と名前の欄を書く、`null` で書かない）を足した。ラベルの名前が重なるシーンは書かずにいたのを、`_2` を付けて書くようにした
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 366件、フロント 43件と186件。警告なし）
  - `cargo test -p scn-core --test tyrano`：7件成功（両サンプルの書き出しのスナップショット、文中の記法、制御の流れ、プロファイルと素材、書き込みと止め方、属性の値とラベルの名前）
  - `cargo test -p scn-cli`：`export_tyrano`（既定の書き出し先、`-o`、人のフォルダは2）
- 残った課題
  - 人がティラノスクリプトで起動し、エンディングまで遊ぶ（H26。完了条件）

### 2026-10-08 T3-10 完了（人の確認を除く。プロットとフローへのAI支援）

- やったこと
  - コアに `ai/plot.rs`（新規）：提案ノード（分岐案）の応答の読み方、ルートの骨格の応答の読み方とスタブの本文、構造の検証の結果の文脈（ルートの分量、エンディングへの到達、カバレッジ、結果が同じになる選択、流れと伏線の診断。どれもコアの計算）、要約のずれとメタ情報の1行の書き換え、メモの分類案。文脈の項目 `structure`・`ideas`、出力の形 `ideas`、骨格の出力の指示。`flowedit` に `@設定` つきの選択肢。ワークスペースの `adopt_branch`（スタブと選択肢を書き足し、出自と検証）・`write_skeleton`・`set_scene_summary`
  - 組み込みのタスクに `branch_ideas`（分岐案）・`concept_questions`（問い返し）・`idea_sort`（メモの分類案）を足し、`thin_branches` の文脈に `structure` を足した（両サンプルのコピーも同じにした。サンプルの作品データではなく、組み込みのタスクのコピー）。CLI の `scn ai context --route`
  - アプリ：Tauri の `adopt_branch_proposal`・`write_ai_skeleton`・`summary_drift`・`set_scene_summary`・`ai_summarize`（章の要約をまとめて作り直す）、`ai_prepare`・`ai_run` の `route`。フロー図に提案ノード（点線の仮ノード）と文脈パネルの「AIの提案」、AI実行の画面にルートの骨格の対象（ルートと書く章）・分岐案のカード・同期（要約のずれ）・分類案、企画の画面の右端に「AIの問い返し」（質問、メモにする、分類案を適用する、ルートの骨格へ）。ほかの画面からの実行は `ai/QuickRun.tsx`
  - `docs/spec/project-files.md` の9節（出力の形 `ideas`、文脈の項目、組み込みのタスク、対象のルート、プロットとフローへの AI 支援の5つの役割）
- 決めたこと（D071。推奨案で決めたことは `docs/review-for-human.md` の R156〜R161）
  - 提案ノードの形と採用、ルートの骨格の書き方、レビューの文脈に入れるコアの計算結果、同期のずれの見せ方と採用、問い返しと分類案、ほかの画面からの実行と使うタスク
- レビュー（`plan-reviewer`）で直したこと
  - 案ごとに .scn をコードブロックで囲み、見出しをブロックの外に書く応答で、提案ノードが0件になった（ブロックの外の `### ` の見出しと `理由：` も読む。骨格もブロックの外のシーンの見出しを読む）。`### まとめ` などの節が採用できない案になった（選択肢もスタブも無い節は捨てる）
  - 複数行の要約で、同期の案が1行目だけになり、要約のキャッシュも切り詰めた文で上書きした（案は1行にしたもの、キャッシュは元の要約のまま）。summary を書く前に本文が変わっていても、古い要約を新しい本文のハッシュでキャッシュに入れた（書く前の本文が要約を作った本文と同じときだけ書き直す）
  - 章の要約をまとめて作り直すときのクラウドの確認に、送る回数が無く、章を選び直しても確認したままだった（章ごとの作り直すシーンの数をコアから受け取って見せ、章を変えたら再確認する）
  - 新しい章に骨格を書くとき、入出力の誤りで作った章が残った（誤りでも消す）。書けなかったときも履歴が「書き込みました」だった（書けたかを別に持つ）
  - 分岐の薄さの指摘の文脈にキャラクターの欲求と葛藤が無かった（`characters.want`・`characters.conflict` を足した）
  - 確認の項目から：骨格の書く先を、LLM を呼ぶ前に確認し、書けなかった骨格を LLM を呼ばずに書き直せるようにした。構造の検証の結果に解析の診断（無いシーンへのジャンプ）も入れた。`scn ai context --route` は骨格のタスクのときだけ使う
  - 2回目のレビューの軽い点：「書き直す」の二度押しで同じ骨格を2回書かない、ブロックの外と中にくり返した見出しを1つのシーンとして読む、要約のキャッシュが今の本文から作ったものかの判断をコアに移してテストを付けた（`ai::fresh_summary`）
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 358件、フロント 43件と186件。警告なし）
  - `cargo test -p scn-core --test ai_plot`：8件成功（模擬のサーバーで、分岐案を提案ノードとして読み、採用でスタブ（ai-draft）と選択肢（`@設定` つきも）が書き足され、出自が ai、検証に誤りなし、採用できない案・同じスタブ・保存していない章は拒否する。ルートの骨格で人の行が変わらずにスタブが足され、行き先の無い骨格・重なるID・閉じないブロックは書かない。案ごとにコードブロックで囲んだ応答と `### まとめ` の節。複数行の要約の案と、作り直すシーン。要約のずれが今の summary・案・文字の差分で出て、採用で summary の1行だけが変わる。問い返しの質問と分類案を読める。分岐の薄さの指摘の依頼に、コアの計算結果（分量、着かないエンディング、カバレッジ、W509）が入る。結果が同じになる選択）
  - `cargo test -p scn-core --test ai_context`：組み込みのタスクが12、`branch_ideas`・`thin_branches`・`route_skeleton` のスナップショットを読んで確認して更新し、`concept_questions`・`idea_sort` を足した
  - `cargo test -p scn-core --test ai_run`：提案ノードと骨格が実行できるようになったので、拒否するのは自律と、対象のシーンを文脈に入れない提案ノードにした
  - `app/test/ai.test.ts`・`graph.test.ts`：履歴の文、骨格のタスク、使うタスク、記号、タグの足し方、書いた結果の文、提案ノードの置き方と行き先の文、ルートの名前
  - 確認用のページ（コミットしない）で、提案ノード、AIの提案のカードとクラウドの確認、同期の差分、企画の画面の問い返しを内蔵ブラウザで見た
- 残った課題
  - 人が実際の LLM と画面で確認する（H25）

### 2026-10-08 T3-9 完了（人の確認を除く。生成と自律）

- やったこと
  - コアに `ai/generate.rs`（応答から本文の行を取る、スタブへの差し込みと `status: ai-draft`、差し込んだ行にだけ行ID、AI下書きを省いた IR）・`ai/auto.rs`（自律：展開メモ → 本文 → 点検 → 直す、反復とトークン数の上限、取り消し、`AutoHost`）・`gitops.rs`（`git` コマンドでブランチを作る・コミット・差分・取り込む・捨てる）。`run.rs` で今のシーンに書く生成を実行する。ワークスペースの `write_draft`（スタブだけ、辺が変わる下書きは書かない、保存と出自）
  - CLI：`scn export script|text|renpy --no-ai-drafts`
  - アプリ：Tauri の `write_ai_draft`・`ai_auto`（別のスレッドで、書き込むときだけワークスペースをロック。進み具合 `ai-auto-progress`、書いた本文 `ai-draft-written`）・`ai_branches`・`ai_branch_diff`・`ai_branch_merge`・`ai_branch_delete`、書き出しと通読のコマンドに `ai_drafts`。AI実行の画面で生成の下書きを書き込み、自律の画面（`ai/AutoPanel.tsx`。章、ブランチ、クラウドの確認、進み具合、生成したシーン、AI のブランチ）。出力の画面と縦書きビューに「AI下書きを含める」
  - `docs/spec/project-files.md` の9節（生成、自律、ブランチ、AI下書きを含める）
- 決めたこと（D070。推奨案で決めたことは `docs/review-for-human.md` の R149〜R155）
  - 生成はスタブだけ、人のスタブのメタ情報は `status` だけ、自律の進め方と上限、ブランチと Git の無い作品、クラウドを使う自律の確認方法、AI下書きを含める、自律の実行中の人の編集とブランチの後始末
  - シーンを足す生成（`route_skeleton`）はフロー図の AI 支援（T3-10）で作る
- レビュー（`plan-reviewer`）で直したこと
  - ブランチで自律を実行している間の人の保存が AI のブランチに入り、基のブランチから消えた（走っている間は本文の保存を止める。ブランチでは書いたファイルと出自の記録だけをコミットする。自律は1つずつ、detached HEAD では始めない、別の作品フォルダを開いたら止める、何も書かなければブランチを消す、コミットできなければブランチにとどまる、競合した取り込みはやめて元に戻す、破棄は確認してから、`scn new` の `.gitattributes`）
  - 「直す」段がほぼ働かなかった（修正の応答の仮の行IDを除いて読む。点検の結果の仮の行IDを書いた行IDに付け替える。点検に表記の検査 I204〜I206 を足した）
  - 応答の前置きや後書き、2つ目のシーンを本文として書いた（コードブロックの中だけ、2つ目の見出しの前だけを読む。下書きの初めの、スタブに今ある行（コピーした演出の命令）は差し込まない。メタ情報が閉じていないシーンと、本文の読み方の設定を読めない作品には書かない）
  - 取り消しても書き込み、トークン数の上限に達しても点検の段を始め、止めたことも返さなかった（段階の合間ごとに見る。取り消したら書かない。上限ならできている下書きを書いて止める）
  - 2回目のレビュー：直した後の点検の前に止めると、前の点検の結果を今の下書きに付けていた（捨てて、そう通知する）。修正の応答に仮の行IDを残したときのつなぎ目のテストを足した
  - 自律の書いた本文をエディタに入れるときの元を、コアの書く前の本文にした。クラウドの確認に点検のタスクの接続先と文脈も並べ、確認は1回ごとにした。Git の名前とメールアドレスの両方を見る
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 350件、フロント 43件と183件。警告なし）
  - `cargo test -p scn-core --test ai_generate`：6件成功（応答から本文の行（前置き・後書き・2つ目の見出し・仮の行ID）、スタブへの差し込み（メタ情報、CRLF、改行の無い終わり、コピーした行、E102）、ワークスペースで書き込む（前の行はそのまま、差し込んだ行にだけ行ID、`ai-draft`、辺が変わらない、出自、スタブでなければ書かない）、本文の読み方の設定を読めなければ書かない、範囲の中だけの行ID、AI下書きを省いた IR）
  - `cargo test -p scn-core --test ai_auto`：6件成功（模擬のサーバーで、展開メモ → 本文 → 点検で W202 → 直す → 書き込む、反復の上限、トークン数の上限で点検も次のシーンも始めない、取り消し、本文の後の取り消しで書かない、点検の I204、修正の応答に残った仮の行ID）
  - `cargo test -p scn-core --test gitops`：2件（ブランチを作って書き、コミットし、戻り、差分、取り込み、捨てる。書いたファイルだけをコミットする、競合する取り込みをやめて元に戻す。`git` が無ければ確認しない）
  - `cargo test -p scn-core --test ai_run`：9件（生成のタスクの実行を足した）
  - `cargo test -p scn-cli`：`export_without_ai_drafts`
  - `app/test/ai.test.ts`：9件（自律の進み具合、ブランチの後の文を足した）
  - 確認用のページ（コミットしない）で、自律の画面の見た目を内蔵ブラウザで見た
- 残った課題
  - 人が実際の LLM で下書きを作る（H24）

### 2026-10-08 T3-8 完了（人の確認を除く。提案と行ごとの採用）

- やったこと
  - コアに `ai/proposal.rs`（新規）：提案の形（`Proposal`）、`ai/proposals/*.md` の読み方、今の本文との照合方法（採用できるか、文字ごとの差分）、採用（`apply_proposals`。採用できる行だけを字下げと行IDを残して置き換える）。`run.rs` の JSON の項目の読み方を指摘と提案で共通にし、`output: diff` のタスクを実行できるようにした
  - ワークスペースの `adopt_proposals`（適用して保存し、採用した行の出自を `ai` として書き足す。外部の変更と競合すれば本文を戻して採用しない）、変更の通知 `proposals`
  - アプリ：Tauri の `proposal_files`・`view_proposals`・`adopt_proposals`。AI実行の画面に提案のカード（`ai/ProposalPanel.tsx`。今と案の文字の差分、採用・却下・行へ移動、まとめて採用）と、左の「提案ファイル（ai/proposals）」
  - `docs/spec/project-files.md` の9節（提案の形、採用のルール）。作品フォルダの指示書（ひな形と両サンプル）に提案ファイルの形を書いた
- 決めたこと（D069。推奨案で決めたことは `docs/review-for-human.md` の R143〜R147）
  - 提案の形と採用しないとき、採用した行の出自は `ai`、差分は `similar` でカードに（`@codemirror/merge` は足さない）、採用は章を保存する、提案の持ち方と却下
- レビュー（`plan-reviewer`）で直したこと
  - 段落頭の全角空白が採用で通知なしに消え、差分にも出なかった（今の行の段落頭の全角空白は案に無ければ残し、差分も適用する内容で作る。ファイルの値の全角空白も落とさない）
  - 提案ファイルが外部で書き換わってもカードを再照合しなかった（まとまりの id に内容の鍵を入れる）。画面を切り替えると却下が消え、「すべて採用」で却下した案が当たった（却下を App に持つ）
  - 保存が入出力の誤りで終わると、ワークスペースに採用した本文が残った（戻す）。ほかの章との行IDの重なりを見ていなかった、コメントの行と `@raw` の中の行IDを数えていた、案の中の `\r` を改行として拒否しなかった、行IDの前の空白が2つ以上あると1つになった
  - 2回目のレビューで：行の種類の判定が粗く、台詞の閉じ括弧を落とす案や `@選択` をほかの命令にする案を採用できた（適用した後の章を解析し、有効な行IDの集まりが変わるか構文の誤り・警告が増える案は採用しない）。再照合を待つ間に古いカードで採用できた、閉じ忘れの `@raw` を見出しで閉じなかった、指示書の「今」の書き方
  - 推奨で直したこと：行の種類が変わる案と複数行の台詞は採用しない、値の末尾の自分の行IDは除いて読む、LLM への指示に「行の内容」と書く、規約の `at` の扱い（R148）
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 334件、フロント 43件と181件。警告なし。2回目のレビューの修正の後）
  - `cargo test -p scn-core --test ai_proposal`：9件成功（行IDが効かなくなる案を足した）（段落頭の全角空白・空白・コメントと `@raw`・行の種類・`\r`・自分の行ID、本文全体の重なりと複数行の台詞を足した）（JSON とファイルの読み方、今の本文との照合方法と差分、採用した行だけが変わり字下げ・行ID・CRLF・ほかの行のバイトが変わらない、重なった行ID、ワークスペースで採用して保存し出自を ai と記録、外部の変更と競合すれば採用しない、フォルダの読み方）
  - `cargo test -p scn-core --test ai_run`：8件成功（提案のタスクを模擬のサーバーで実行を足した）
  - `cargo test -p scn-core --test workspace`：`ai/proposals/*.md` の変更の通知
  - `app/test/ai.test.ts`：7件（提案のまとまり、様子の文、採用できるもの、章ごとのまとめ、履歴の文を足した）
  - 確認用のページ（コミットしない）で、提案のカードの見た目を内蔵ブラウザで見た
- 残った課題
  - 人が macOS で画面と、採用の後の取り消し（Cmd+Z）を確認する（H23）

### 2026-10-08 T3-7 完了（人の確認を除く。AI実行の画面と指摘）

- やったこと
  - コアに `ai/run.rs`（新規）：タスクの実行（`run_task`。今は指摘の段階）、応答から指摘を読む（崩れた応答も読み取れた部分）、行IDで本文の位置を引く、シーンの要約を読む
  - アプリ：Tauri の `ai_tasks`・`ai_prepare`・`ai_run`（別のスレッドで呼び、届いた文字の数を `ai-run-progress` で通知する。シーン要約は `.cache/summaries.json` へ）・`cancel_ai`（「接続を試す」と共通）。左端のバーに「AI」（`app/src/ai/AiScreen.tsx`。タスクの一覧と履歴、対象のシーン、送信内容、実行と取り消し、結果、実行の設定）。エディタの指摘の行のマーク（`editor/findings.ts`）、文脈パネルの「AIの指摘」（行へ移動、閉じる）
  - `docs/spec/project-files.md` の9節（実行、指摘の読み方と持ち方、シーン要約）
- 決めたこと（D068。推奨案で決めたことは `docs/review-for-human.md` の R137〜R141）
  - 実行するのは指摘の段階だけ、指摘の形と読み方、指摘はアプリの中だけに持つ、クラウドは送信内容を見せてから送る、出力トークンの上限
- レビュー（`plan-reviewer`）で直したこと
  - 「行へ移動」が実行したときのバイト位置で移っていた（今の本文の中を行IDで探す。`locateLine`）
  - クラウドで、見せた内容と送信内容が食い違う経路があった（古い「送信内容を見る」の応答、見せた後の外部の変更）。見せた内容の要約値を添えて依頼し、コアが組み立て直した内容と照合して、違えば送らない
  - 前置きの文とコードブロックの中の整形した JSON の配列を読めなかった
  - 2回目のレビューで：CRLF の本文で、保存の前後で要約のハッシュが変わった（行末の `\r` をそろえる）。指摘の文の中に `[…]` があると1件も読めなくなった（切り出しは指摘が読めたときだけ採る）
  - 推奨で直したこと：要約のハッシュを行末の行IDを除いた本文で取る、取り消した回の要約を書かない（書く前にキャッシュを読み直す）、本文に無いシーンを書いた指摘を対象のシーンに付ける、同じ作品を開き直しても指摘を消す、変換中に届いた指摘は変換の後に入れる（R142）
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 324件、フロント 43件と180件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test ai_run`：7件成功（整形した配列と前置き、クラウドは確認した内容と同じときだけ送る、を足した）（崩れた応答を含む指摘の読み方、行IDとシーンへの対応、模擬のサーバーで口調チェックとシーン要約を実行、提案・生成・自律とシーンの無い実行を送る前に拒否する）
  - `app/test/ai.test.ts`：6件（指摘の行へ移る位置、見た内容の照合を足した）（タスクの並べ方、実行できない理由、指摘の置き換えとシーンごと・行ごと、履歴と数の文）
  - 確認用のページ（コミットしない）で、AI実行の画面の見た目を内蔵ブラウザで見た
- 残った課題
  - 人が macOS で、実際の LLM で口調チェックを走らせる（H22）

### 2026-10-08 T3-6 完了（人の確認を除く。AIタスクの定義と文脈の組み立て、設定DBの画面の残り）

- やったこと
  - コアに `ai/task.rs`（`ai/*.yaml` の読み方。`project` が読み込みで読み、誤りは E801・E802）と `ai/context.rs`（文脈の組み立て：節の並べ方、削る優先順位、コンテキスト長、シーンの要約のキャッシュ `.cache/summaries.json`、設定DBのエントリが渡る内容）。`[ai.<名前>]` に `context_tokens`
  - 組み込みのタスク9つを `crates/scn-core/templates/ai/`（`scn new`）と両サンプルの `ai/` に置いた（houkago の既存の `tone_check`・`branch_ideas`・`draft_route` は変えていない）
  - `scn ai context <タスク> [--scene ID] [--tokens N] [--json]`（LLM を呼ばずに文脈を見る）
  - アプリ：設定DBの逆引きの欄に「AIに渡す内容」（`bible/aicontext.ts`。逆引きのコマンドがコアの `ai::entry_context` も返す）、キャラクターのフォームの「＋ 差分を追加」（素材カタログに仮素材の差分を足す）
  - `docs/spec/project-files.md` の2節（`context_tokens`）・9節（タスクの定義、文脈の項目、組み立て方、削る優先順位、要約、組み込みのタスク）・10節（`.cache/summaries.json`）
- 決めたこと（D067。推奨案で決めたことは `docs/review-for-human.md` の R130〜R135）
  - 誤りは E801・E802 でキーを既定にして続ける。`output` に `summary`・`draft` を足す。前のシーンまでの経路はシーンの辺の上の最短の経路。削る優先順位、コンテキスト長の既定、要約のキャッシュ、組み込みのタスクの置き方、「＋ 差分を追加」の書き先
- レビュー（`plan-reviewer`）で直したこと
  - `ai/*.yaml` を外部で直しても、アプリが読み直さなかった（ワークスペースの外部の変更で設定として読み直す。テストを足した）
  - 生成のタスクで文体見本が必ず入るとは限らなかった（`context` に書いていなくても入れ、`style.md` が無ければ実行しない。組み込みの `route_skeleton` にも `style` を書いた）
  - `characters.<項目>` のタスクで、短くする段が依頼していない一人称と口調メモを入れた（書いた項目のうちだけにする）
  - 言及された用語のテストが無かった（s021 の「髪留め」）。規約の9節の箇条の位置、CLI の説明の位置、amayadori の README のファイルの表を直した
  - 推奨で直したこと：スタブのシーンでは本文に名前か呼び名が出るキャラクターを入れる、`scn new` の `project.toml` に接続先の例をコメントで置く、「AIに渡す内容」の文にシーンを選ばないタスクのことを足す、章・ルートの対象の指定は T3-9 へ（R136）
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 317件、フロント 43件と174件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test ai_context`：12件成功（言及された用語、スタブの登場キャラ、短くする段の項目、生成の文体を足した）（サンプルのタスクを診断なしで読む、サンプルの全タスクの文脈のスナップショット13件（削った文脈と、入りきらない生成のタスクを含む）、削る優先順位、生成のタスクで文体を削らない、シーンと prompt が要る、要約のキャッシュ（ハッシュが変わったらメタ情報へ戻る）、設定DBのエントリが渡る内容、組み込みのタスクがひな形と同じ）
  - `cargo test -p scn-core --test analyze`：fixture `settings/ai_task_items/`（E801・E802）と `toml_ai` の `context_tokens`
  - `cargo test -p scn-core --test ai`：`context_tokens` の既定と上限
  - `cargo test -p scn-cli`：`ai_context`（文脈、シーンが要る、入りきらない、JSON、無いタスク）
  - `app/test/bible.test.ts`：差分の名前、AIに渡す内容の文
  - `scn check samples/amayadori --stage 2`：診断0件のまま
  - 確認用のページ（コミットしない）で、「AIに渡す内容」と「＋ 差分を追加」の見た目を内蔵ブラウザで見た
- 残った課題
  - 人が macOS で設定DBの画面を確認する（H21）
  - シーン要約を作って `.cache/` に入れるのは、タスクを実行する T3-7
  - 章・ルートを対象にするタスクの対象の指定は T3-9

### 2026-10-08 T3-5 完了（人の確認を除く。AIの接続とキーの保管）

- やったこと
  - コアに `ai` モジュール（新規。`ai/connection.rs`・`client.rs`・`keys.rs`）：接続先の解決（`project.toml` の `[ai.<名前>]` に、端末の設定 `ai.toml` の URL・モデルの上書きとクラウドの許可を重ねる。ローカルかクラウドか、既定の接続先）、呼び出し（`complete`：OpenAI 互換のチャットの補完と、ネイティブの Anthropic の Messages API。SSE で届いた内容を順に渡し、返さないサーバーはまとめて読む。タイムアウト、取り消し、トークン数、通知する文からキーを除く）、キーの保管（`KeyStore`。OS のキーチェーンの `SystemKeys` と、テスト用の `MemoryKeys`）
  - `project.rs`：`[ai.*]` を読む（型の誤りは E802 でその接続先を読み飛ばす）。fixture `settings/toml_ai/`
  - アプリ：Tauri の `ai_connections`・`set_ai_override`・`set_ai_cloud_allowed`・`set_ai_key`・`delete_ai_key`・`ai_test`（別のスレッドで呼ぶ）・`cancel_ai_test`。左端のバーに「環境設定」（`app/src/preferences/`。接続先ごとの URL とモデル、上書き、キー、クラウドの許可、「接続を試す」と取り消し。クラウドは送信内容を見せてから送る）。タイトルバーに既定の接続先と、試した結果のマーク
  - 依存：`reqwest`（`blocking`、`native-tls`。設計検討書の「アーキテクチャ」にある）、`keyring`（同）、`url`（`reqwest` が使っている URL の型の名前を書くため。小さく定番）
  - `docs/spec/project-files.md` の2節（`[ai.<名前>]`、端末の設定、キー、呼び出しのルール）
- 決めたこと（D066。推奨案で決めたことは `docs/review-for-human.md` の R123〜R129）
  - 置き場所：種類・URL・モデルは作品フォルダ、上書きとクラウドの許可は端末の `ai.toml`、キーは OS のキーチェーン（行き先ごと）。誤りは型だけ E802、ほかは使うときに通知する
  - ストリーミング（SSE）、タイムアウト（つなぐまで10秒、次のデータまで180秒、全体は区切らない）、トークン数（`usage`、無ければ見積もり）、ローカルとクラウドの見分け（ホストで）、http のクラウドへキーを送らない、「接続を試す」の内容
- レビュー（`plan-reviewer`）で直したこと
  - 別の URL へ移るよう返されると（307 など）、reqwest がキーと本文を移り先へ送り直していた（許可していないエンドポイントや http へ）。従わずに誤りにする（テスト `redirects_are_not_followed`）
  - `HTTP://…`・`http:/…`・`http:\\…` のような書き方で、http のクラウドへキーを送らない検査をすり抜けた。読んだ URL の書き方にそろえ、送るときは読んだ URL の scheme で見る
  - 画面：`project.toml` や上書きを変えた後も、前の設定で試した結果（タイトルバーの ●）が残った。試したときのエンドポイントとモデルを覚え、違えば見せない。設定を変えたら走っている回を取り消し、後で届く結果を捨てる
  - 取り消しの旗を、作品とキーチェーンを読んだ後に登録していたので、その間の取り消しが効かずに送っていた。画面が付けた回の番号で、最初に登録して照合する（始まる前に届いた取り消しも覚える。違う回を止めない）
  - 2回目のレビューで：試している最中に `project.toml` が変わると、見せない前の回の記録のせいで「接続を試す」が全部押せなくなった（見せている回だけを数え、新しい回を始めるときに前の回を取り消す）。キーと許可を変えたとき、同じ行き先の接続先のうち最初の1つの結果しか忘れなかった（すべて忘れる）
  - 規約の表が空行で切れていた。`[ai.*]` の誤りで行IDの付与を止めないことのテストに `toml_ai` を足した
  - 推奨で直したこと：キーが要るのは Messages API だけ（クラウドの OpenAI 互換もキー無しで試せる）、キーチェーンを読むコマンドをメインスレッドの外で動かす、ローカルの OpenAI 互換はキーチェーンを読めなくても試す、読めない `ai.toml` を書き換えない、応答が空なら終わった理由を添える
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 303件、フロント 43件と172件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test ai`：14件成功（従わないリダイレクト、URL の書き方を足した）（OpenAI 互換のストリーミング（UTF-8 の途中で分かれた書き込み、`usage`、送った本文とヘッダー）、まとめての応答と見積もり、Messages API のストリーミングとまとめての応答、認証の誤り（キーを文に出さない）・404・途中の誤り・途中で切れた・JSON でない、つなげない、タイムアウト（始まりと途中）、取り消し、接続先の解決と上書き、ローカルとクラウドの見分け、クラウドの規則（許可、キー、http）、既定の接続先と送信内容、キーが様子・端末の設定・作品フォルダに出ない、サンプルの接続先）。単体テスト3件（SSE、見積もり、誤りの文）
  - `cargo test -p scn-core --test analyze`：`toml_ai` の E802 のスナップショット
  - `app/test/preferences.test.ts`：5件（足りないもの、タイトルバーのマーク、設定が変わった後の結果、応答の文、数の文）
  - 確認用のページ（コミットしない）で、環境設定の画面とタイトルバーのマークを内蔵ブラウザで見た
- 残った課題
  - 人がローカルの LLM とクラウドにつなぎ、キーチェーンを macOS と Windows で確認する（H20）

### 2026-10-08 T3-4 完了（人の確認を除く。出自の記録の自動化）

- やったこと
  - コアに `provenance` モジュール（新規）：`ai/provenance.jsonl` を読む（いちばん後ろの記録が今の出自。読めない行は読み飛ばして通知する）、書き足す（今の内容の後ろに足すだけ。改行はファイルにそろえる）、保存の前後で直した AI の行（`ai-edited`）、AI の行の一覧と CSV。時刻は協定世界時（依存を足さずに日付を求める）
  - `scn fmt --provenance <タスク> --model <モデル名>`（付けた行IDを `ai` として書き足す）と `scn provenance`（AI の行の一覧と数、`-o` で CSV）。`scn new` のひな形と両サンプルの指示書（`CLAUDE.template.md`）の手順を書き換えた
  - アプリ：保存で、直した AI の行に `ai-edited` を書き足す（ワークスペースの `save`）。エディタで AI の行に緑青の線（`editor/provenance.ts`）、出力の画面に「AIの出自」（数と `export/provenance.csv`）。Tauri の `ai_lines`・`export_provenance`
  - `docs/spec/project-files.md` の9節（記録の読み方、書き足し方、`scn fmt --provenance`、アプリの `ai-edited`、一覧）
- 決めたこと（D065。推奨案で決めたことは `docs/review-for-human.md` の R118〜R122）
  - 出自の粒度は行の単位（設計検討書の未決事項）。行を分けたときの新しい行IDは人の行、つないだ行は ai-edited、行を消しても記録は消さない。外部のエディタの変更は ai-edited にしない
- レビュー（`plan-reviewer`）で直したこと
  - 外部で変わって「自分の変更を残す」をした後の保存で、人が触っていない AI の行が ai-edited になった（比べる相手が外部の内容だった）。ワークスペースが人の直し始めた元の本文を覚え（`base`。残す・マージでは変えない）、元とも外部の内容とも違う行だけを数える
  - 名前の変更（F2）で保存していない AI の行の修正が書かれても、記録しなかった。書く前に、名前を置き換える前の本文で記録する（名前の置き換えは数えない）
  - 字下げを変えただけで ai-edited になった。行頭と行末の半角空白・タブと行IDを除いて比べる
  - `ai-edited` のマークが色の濃さだけで分かれていた。点線にする（`docs/ui/README.md` の「色だけで区別しない」）
  - 行をつないだときの扱いを決めた（無くなった AI の行のすぐ前の行を ai-edited。R120）。H19 の手順（amayadori には人の行が無い）を直した
  - 2回目のレビューで：コアが読み込み直した後にアプリの未送信の編集が残った競合で、まだ誤って ai-edited になった。アプリが覚えていた元を `keep_mine`・マージで渡し、ワークスペースの元にする（`remember_base`。テスト `remembered_base_after_reload`）。`scn fmt` で出自を書けなかったのに「記録しました」と出た、`--json` で出力に失敗すると書き足さなかったのを直した。つないだ行は、残った行が無くなった行の文字を含むときだけにした。名前の変更の記録は本文を書けてから
  - 3回目のレビューで：通知の「自分の変更を残す」ボタンから残すと、覚えていた元を消してから残していたため、コアに元が渡らなかった。消す前に読んで渡す
  - 推奨で直したこと：アプリの保存より先に行IDが付いた AI の行は人の行とみなすことを仕様に（R122）、`ai/provenance.jsonl` が外部で変わったらマークを取り直す（変更の通知 `provenance`）、一覧の本文で行末の全角空白を残す、マークの作り直しを変換中は見送る（`isComposing` と `stale`）、`scn fmt` で出力に失敗しても書いたファイルの記録を残す、出自を読めないときはマークを消す、記録できなかった行IDを通知に添える
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 286件、フロント 43件と167件。警告なし。3回目のレビューの修正の後）
  - `cargo test -p scn-core --test provenance`：5件成功（`keep_mine_and_rename`・`remembered_base_after_reload` を足した）（書き足しでほかの行が変わらない（CRLF・終わりに改行なし・読めない行）、アプリで直した AI の行が ai-edited になり、人の行ともう ai-edited の行には書かない、一覧と CSV）。単体テスト3件（日付、読み飛ばし、直した行）
  - `cargo test -p scn-cli`：`fmt_provenance_and_listing`（`--check` と `--model` なしでは書かない、付けた5行の記録、一覧と CSV と JSON）
  - `app/test/editor-tools.test.ts`：行の出自の引き方
  - 確認用のページ（コミットしない）で、エディタの AI の行の線を内蔵ブラウザで見た
- 残った課題
  - 人が macOS で確認する（H19）

### 2026-10-08 T3-3 完了（表記ゆれと用語の検査）

- やったこと
  - コアに `wording` モジュール（新規）：本文（台詞、地の文、選択肢の問いかけ文と表示文）の文字から、一人称の表記ゆれ（I204。設定DBの `first_person` と読みが同じで書き方の違う一人称。読みの組は7組）、避ける書き方（I205。エントリの任意のキー `variants`）、未登録の用語（I206。名前・呼び名と、かなの違いだけが違う書き方）。語の区切りを前後の文字の種類で見て、語の一部（`私立`、`ボクシング`、`シノブ`）には出さない。比べるときだけかなをそろえ、本文は変えない
  - `playthrough::stage2` で自動巡回とまとめ、`scn check --stage 2` とアプリの検証の画面の「走らせる」で出す（見出しを「自動巡回と表記の検査」に）
  - 仕様書16節（診断表と段階2の節）、`docs/spec/project-files.md` の5節（`variants`）、fixture `wording/`（4つ）と README、houkago の README の段階2の表に I204（`^k3ff` の「私」。「フェーズ2以降の検証で出る予定」としていたもの）
- 決めたこと（D064。推奨案で決めたことは `docs/review-for-human.md` の R114〜R117）
  - 規則で決まる3つだけを作り、カタカナの語の出現回数や敬称から推し量るものは作らない（サンプルで「ルート」「行くん」のような誤りが出た）。意味まで見る点検は、AI のタスク「表記ゆれと誤字」（T3-6）に任せる
- レビュー（`plan-reviewer`）で直したこと
  - 本文を IR の文字から探していたので、字下げの全角空白や伸ばした形（`あかりー`）を含む切り出しで、登録した書き方そのものに I206 が出た。位置も行の中で最初の文字列（`私立` の `私`、表示名の中）を指した。構文木の文中の記法から、見える文字とファイルの中の位置を取り、語の区切りに合う現れそのものを指すように作り直した
  - 2字のカタカナの名前（トモ・カナなど）が、ひらがなのよくある語（ともだち・かな）に当たった。ひらがなだけの書き方には I206 を出さない（R117）
  - 避ける書き方と未登録の用語が、登録した名前の中の現れ（`北風高校` の中の `北風高`、`アカリ堂` の中の `アカリ`）にも出た。名前・呼び名の中の現れは除き、`variants` にある書き方には I206 を重ねない
  - 1万行・用語200で22秒かかった。行ごとにかなをそろえた形を1度だけ作り、用語は最初の文字で引く（5000行・用語200のテストがデバッグビルドで1秒ほど）
  - 2回目のレビューで：台詞の形で地の文として扱う行（閉じ括弧の後ろに文が続く）で、括弧の外（話者名・表示名・後ろの文）を調べていなかった。調べる（fixture `variants/` に足した）
  - 推奨で直したこと：ルビで読みを示した一人称（`｜私《わたくし》`）には I204 を出さない、語の後ろの記号を広く区切りにする、頑健性の proptest で表記の検査が走るようにキャラクターに一人称と避ける書き方を足す、fixture をレビューの例で強くした（`ok_wording` に `しの` と北風高校など）、欄の `aria-label`
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 277件、フロント 43件と166件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test wording`：5件成功（fixture のコードとスナップショット、各コードに fixture、README の一覧、サンプル：amayadori は0件、houkago は I204 だけ、大きな作品の速さ）。`wording` の単体テスト（語の区切り、かなをそろえる）2件
  - 頑健性の proptest で段階2（自動巡回と表記の検査）を通す（`PROPTEST_CASES=3000` でも成功）
- 残った課題：なし（画面は T3-2 の欄の見出しと説明を変えただけなので、人の確認は H18 に含める）

### 2026-10-08 T3-2 完了（人の確認を除く。検証の段階2（自動巡回））

- やったこと
  - コアに `playthrough` モジュール（新規）：開始シーンから、選べる選択肢の組み合わせをすべて実行する。実行器はカーソル位置から再生（`route`）と共通にし（`Searcher::run` に `Observer` と `EndReason` を足した）、状態ごとにメモ化する。永続の変数は、エンディングで書いた値から周回する。上限（状態5万、周回16通り、命令10万）に当たったら、「無い」と言う診断を出さずに調べきれなかったことを書く
  - 診断 W506（決して選べない選択肢）・W507（決して真にならない条件）・W508（選べる選択肢が無くなる選択）・W509（条件をどう選んでも着かないシーン。入ったシーンからの辺の行き先だけ）・W704（仕込みを通らない伏線。経路の例つき）。診断ではない結果として、カバレッジとエンディングごとの到達条件（着いたか、状態の数、選択肢のいちばん少ない経路の例、変数の値）
  - CLI の `scn check --stage 2`（結果は標準エラー、`--json` では `{"diagnostics", "playthrough"}`）。既定は段階1のまま
  - アプリの検証の画面に「自動巡回（検証の段階2）」（`check/PlaythroughPanel.tsx`、見せ方は `check/playthrough.ts`）。診断は検証の一覧に足し、本文が変わったら結果を捨てる。Tauri の `playthrough`
  - 仕様書16節（診断表と「検証の段階2」の節）、fixture `playthrough/`（6つ）と README、houkago の README に段階2で出る診断（W506・W509）
- 決めたこと（D063。推奨案で決めたことは `docs/review-for-human.md` の R108〜R113）
  - 整数の範囲の記号的な解析は作らない（計画の手順5。メモ化した実行は上限の中で正確。ハブで数え上げる作品の扱いは「後に回したこと」）
- レビュー（`plan-reviewer`）で直したこと
  - 上限まで行っても重すぎた：エンディングに着くたびに経路の例を作り直していた（ハブを回るたびに数える作品で28秒）、伏線の経路探しでキューに入れるたびに経路を複製していた、`@呼出` の再帰でメモリが膨らみ続けた（6.6GB）。経路の例は初めて着いたときだけ、伏線の経路は前の区間へのマークでたどる、`@呼出` の深さは64段まで（実行器の上限なので最短経路も同じ）。合成データのテスト（`hub_counting_stops_quickly`・`call_recursion_stops`）を足した
  - 周回で、2周目でしか着かないエンディングの経路の例が前の周を欠き、仕込みのシーンで立てた永続の変数でしか回収へ行けない伏線に誤って W704 が出た。周回の始め方ごとに生んだエンディングの区間を覚えて、前の周からつなぐ（R113。fixture `foreshadow_replay/`）
  - アプリ：走らせている途中で本文が変わると、古い結果が残った。結果を受け取ったときに本文が変わっていれば捨てる。CLI：調べきれなかったときも「着かない」と出していた。「見つかっていない」にする
  - 推奨で直したこと：構文の崩れた条件（E601）に W506・W507 を重ねない（fixture `broken_condition/`）、無いシーンの仕込み・回収は除いて調べる、アプリは作品のコピーを取ってからロックを放して調べる、`--json` の `playthrough.diagnostics` を空にしない、書ききれなかった変数の値に「…」
- 自動巡回で分かったこと
  - houkago：`s012` の選択肢 `勇気 >= 2`（`^k3fe`）は、`勇気` を2まで上げる経路が無いので決して選べない。その先のスタブ `s014` と、bad_end の `s061`（`s030` の `@else` の枝）には着かない（D050 の bad_end を、CLI で確認できるようになった）
  - amayadori：3つのエンディングすべてに選択肢だけで着き、段階2の診断も0件
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 270件、フロント 43件と166件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test playthrough`：7件成功（fixture のコードとスナップショット、段階2の各コードに fixture、README の一覧、サンプル、状態の上限、ハブの数え上げ、`@呼出` の再帰）
  - `cargo test -p scn-cli`：`check_stage2` を足した
  - 頑健性の proptest に自動巡回を足した（`PROPTEST_CASES=2000` でも成功）。最短経路のテスト（`route__*.snap` と `app/test/route.test.ts`）は、実行器を共通にした後も変わらず通る
  - 確認用のページ（コミットしない）で、自動巡回の欄（エンディングの表、調べきれなかったときの通知）を内蔵ブラウザで見た。検証の一覧と横に並んでしまうのを縦に直した
- 残った課題
  - 人が macOS で検証の画面を確認する（H18）

### 2026-10-08 T2-11 完了（人の確認を除く。フェーズ2のゲート判定とフェーズ3の計画）

- ゲート判定（D062）
  - 条件1「書き出したRen'Pyのプロジェクトが起動し、最後まで遊べる」：自動で確認できる範囲で満たした。`scripts/renpy-check`（Ren'Py 8.5.2 の SDK）を T2-10 の後に走らせ直し、両サンプルとも lint の誤りなし。自動プレイ（Ren'Py の testcase）で、houkago は akari_end・tsumugi_end（選択肢だけ）・bad_end（s030 から）・行き止まりのスタブ s014、amayadori は rain_end・bus_end・stay_end（選択肢だけ）まで進んだ。書き出しのスナップショットのテストもある（T2-2）。人が起動して遊ぶことは H9 で確認待ち
  - 条件2「フェーズ1から持ち越した人の確認（H1〜H8）が済み、2OSで IMEテストの必須項目が合格する」：未確認。フェーズ2で足した人の確認（H9〜H17、`docs/plan/ime-test.md` の 28〜31 など）も確認待ち。人の指示に沿い、確認待ちのままフェーズ3へ進む（R104）
- やったこと
  - `docs/plan/phase3.md` の草案を作った（`docs/design.md` のロードマップのフェーズ3と、各節で段階3・フェーズ3としたもの、「フェーズ3へ」の書き残しから。タスク T3-1〜T3-17。ロードマップにゲートが無いので、閉じる条件を置いた。設計検討書にフェーズ4は無いので、T3-17 で範囲の外の残りを示して止まる）
  - `CLAUDE.md` と `README.md` の「現在のフェーズ」をフェーズ3にした。`docs/progress.md` の「フェーズ3へ」を各タスクに割り当て、「設計検討書の範囲の外」の節を置いた
- 決めたこと（D062。推奨案で決めたことは `docs/review-for-human.md` の R104〜R107）
- 実行したコマンドと結果
  - `scripts/renpy-check`：成功（上のとおり）
  - `scripts/check-all`：T2-10 のコミットの直前に成功。T2-11 で変えたのは文書だけ（`docs/`・`CLAUDE.md`・`README.md`。検査の対象外）なので、走らせ直していない
- 残った課題
  - 人の確認（H1〜H17、Ren'Pyで遊ぶ、2OSのIMEテスト）。フェーズ3の計画の確認（R105）
- 次のタスク：T3-2（検証の段階2）

### 2026-10-08 T2-10 完了（人の確認を除く。設定DB・変数・台本の残り）

- やったこと
  - 型定義のフォーム：コアに `typedef`（新規。1行の `- { … }` の項目を `key` で指して、直す・並べ替える・消す・足す。直した行だけを書き換え、読み直して確認する）。`workspace` の `type_text`・`edit_type`・`create_type`。アプリの設定DBの画面に「型の項目」の「直す」（`bible/TypeEditor.tsx`、`typeform.ts`）と「＋ 型」
  - 変数のフォーム：コアに `vardecl`（新規。宣言の1つの項目の行を差し替える・足す・消す、宣言を足す）。`workspace` の `set_variable_field`（外部で変わっていても、その項目が変わっていなければ重ねる）・`add_variable`。アプリの変数の画面に、選んだ変数の宣言のフォーム（`variables/form.ts`）、「＋ 変数」、宣言の無い変数の「〇〇として宣言する」
  - 変数の値の検査を W807（警告）に：既定値の型、列挙の値、範囲の形と向き、既定値が範囲の中、スコープ。fixture `settings/variables_values/` とスナップショット
  - `story/` のサブディレクトリ：下のフォルダも読む（隠しフォルダとファイルは読まない、パスの順）。仮のIDは `_anon_part1_ch01_1`（同じ名前になる章は番号を続ける）。Ren'Py の章のファイル名、章を足す（`part1/ch01`）・名前を変える（同じフォルダの中）、外部の変更（フォルダごとの通知も）、読めない下のフォルダは E801。fixture `subfolders/`
  - 台本の Excel 形式：コアに `xlsx`（新規。依存を足さない最小のブックと、圧縮しない ZIP）。`scn export script --format xlsx`、アプリの「出力」の形式
  - 再収録候補：`--baseline`（アプリのチェック）で `export/script-baseline.json` に収録の基準を記録し、基準の後に変わった台詞・足した台詞を備考に書き、無くなった台詞の行IDとともに数を通知する
  - 設定ファイルの先頭の BOM を読み飛ばし、アプリの書き換え（フォーム、素材カタログ、名前の変更）では残す（「フェーズ2へ」の1つ目）
  - `scn ir --compact`（「フェーズ2へ」の2つ目）
- 決めたこと（D061。推奨案で決めたことは `docs/review-for-human.md` の R94〜R103）
- レビュー（`plan-reviewer`）で直したこと
  - 範囲の無い変数に、フォームから範囲を書けなかった（片方を入れても、もう片方を宣言からしか取っていなかった）。入れかけの片方を覚えて、両方そろったら書く。2回目のレビューで、入れかけが欄に出ず残り続ける（見えない値が書かれる、通知なしに書かれない）ことを直した：入れかけを欄に出して通知、変数を選び直したときと宣言の範囲が変わったときに捨てる（`variables/form.ts` の `commitRange`・`rangeShown` とテスト）
  - 変数のフォームで型を消す・値の無い列挙にすると、読み込みで読み飛ばされる宣言になり、フォームで戻せなかった。コアで拒否し、型の欄に「（未設定）」を出さず、値の無い変数を列挙にするときは値・型の順に書く
  - 型定義の終わりに改行が無いと項目を足せず、「YAMLとして読めません」と誤って通知していた。改行を足して書き、自分の書き換えを読めないときは「ソースで直す」にする
  - 台本の中で行IDが重なっていると、基準を記録した直後でも再収録候補が出た。重なった行IDは基準にも比較にも使わない
  - 推奨で直したこと：名前の変更も BOM を残す、外部でフォルダごと動かしたときに章の一覧を直す（R101）、読めない下のフォルダを E801 に（R102）、型定義のフォームで行末のコメントを残す（コメントや引用符の中の `}` を閉じと取り違えない）、列挙の値を全部消そうとしたときの通知、選択肢の要らない型に変えたら選択肢を書かない、並べ替えで読めない項目を飛ばす、無くなった台詞の行IDを通知する、フロー図の章の名前を `story/` からのパスに、型定義の画面が読み直している間も前の内容で競合を確認する、引用符で書いたキーの行末のコメントを残す、古い説明（`story/*.scn`）と用語集
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 262件、フロント 43件と165件。警告なし。2回目のレビューの修正の後）
  - `cargo test -p scn-core --test forms`：型定義と変数の書き換えで、直した行のほかが変わらない（完了条件）。BOM 付きの設定ファイルの読み込みと書き換え
  - `cargo test -p scn-core --test script`：サンプルの Excel 形式（ZIP の部品、セルはインライン文字列、同じ台本から同じバイト列、シートのスナップショット）、再収録候補（変わった・足した・無くなった、重なった行ID）、基準のファイルの読み書き
  - `cargo test -p scn-cli`：`export script --format xlsx`・`--baseline`、台詞を直した後の再収録候補、読めない基準
  - 頑健性の proptest に、変数と型定義の書き換えと Excel 形式を足した（`PROPTEST_CASES=3000` でも成功）
  - 書き出した `script.xlsx` を Python の `zipfile` で検査（CRC と、各部品が整った XML）し、Excel で開いて、セルの値・シート名・行数を読んだ
  - 確認用のページ（コミットしない）で、変数のフォーム、型定義の編集、出力の画面を内蔵ブラウザで見て、書き込みの呼び出しを確認した（Enter の後にフォーカスが外れて同じ変更を2回書く不具合を見つけて直した）
- 残った課題
  - 人が macOS で確認する（H17）

### 2026-10-08 T2-9 完了（人の確認を除く。フロー図からの編集）

- やったこと
  - コアに `flowedit` モジュール（新規）：引いた辺を、本文のジャンプか選択肢として書き足す内容を作る（シーンの最後の内容の行の後ろか、最後の選択ブロックの `@end` の前。行き先の決まった終わり方のシーンには足さない）
  - `workspace`：`add_stub`（章の末尾にスタブ。昇格と同じ書き方）、`add_edge`（保存していない変更のある章、外部で変わった章には足さない）
  - アプリ：フロー図のシーンの粒度に「＋ スタブ」と、ノードの右の点から引いて「ジャンプ」「選択肢」を書き足す欄。スタブのノードは選んだシーンの右に置き、位置を `layout.json` に書く。Tauri の `add_stub`・`add_flow_edge`
- 決めたこと（D060。推奨案で決めたことは `docs/review-for-human.md` の R89〜R93）
- レビュー（`plan-reviewer`）で直したこと
  - 選択肢の表示文が `if ` で始まると、条件として読まれて選択肢が壊れていた（` if ` の前の空白は `-` の後の空白と兼ねる。仕様書11節）。拒否する
  - 行き先の決まった終わり方を最後の文だけで見ていて、途中にジャンプがあるシーン（後ろは実行されない）にも足していた。`check` の流れと同じく、どこかに行き先の決まった文があれば拒否する。最後の選択ブロックより前にあるときも拒否する
  - 最後の文が閉じていないブロック（`@raw`・`@選択`・`@if`）だと、書き足しがブロックの中に入っていた。拒否する
  - 推奨で直したこと：末尾のコメントの前に足す（R93）。誤りの文に作品フォルダのパスが付かないように（`ProjectError::Refused`）、昇格と共通の文を「書き足して」に。無いシーンの仮のノードとIDの無いシーンにはつながない。スタブのノードを次の列の少し下に置く。表示文と題名の前後は半角空白とタブだけを除く。H16 に `git clean` の手順
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 238件、フロント 43件と160件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test flowedit`：5件成功（行き先の決まった文が途中にあるシーン、閉じていないブロック、`if ` で始まる表示文、末尾のコメント、を足した）（完了条件：書き足した後の本文は、足した行を除くと前の行が同じ順に並ぶ。ジャンプ（スタブのメタ情報の後ろ）、行き先の決まった終わり方・無いシーンでは拒否する、選択肢（CRLF の章の選択ブロックの `@end` の前に、字下げをそろえて。選択ブロックの無いシーンには新しいブロック）、表示文の誤り、スタブ、保存していない変更のある章、終わりの改行の無い章）
  - `app/test/graph.test.ts`：スタブのノードの位置のテストを足した
  - 頑健性の proptest に、引いた辺の書き足しを足した（`PROPTEST_CASES=2000` でも成功）
  - 確認用のページ（コミットしない）で、スタブの欄と辺の欄を内蔵ブラウザで見た
- 残った課題
  - 人が macOS で確認する（H16）

### 2026-10-08 T2-8 完了（人の確認を除く。エディタの残り）

- やったこと
  - コアに `rename` モジュール（新規）：F2 の名前の変更。章ごとの AST から名前の現れ（シーンID、話者、立ち絵のキャラクター、変数）を集め、シーンID・キャラクターの名前・変数・エントリのIDを置き換える内容と、あわせて書き換える設定ファイル（開始シーン、フロー図の位置、ref の項目、昇格先、変数の宣言、素材カタログと Ren'Py のキャラクター、企画書の主要キャラ、エントリのファイル名と `id`）を作る。`symbol_at`（カーソル位置の名前）
  - `workspace`：`rename`（本文は保存していない変更ごと書く。外部で変わった章があれば拒否する）、`rename_chapter`（保存していない変更を持ち越し、フロー図の章の位置を移す）、`delete_chapter`。`layout::rename_layout_key`。`sema` のキャラクターの照合を共有の関数にした
  - `route::route_stats`：共通とルートごとの、通読の文字数と読み終えるまでの目安（1分に400字）
  - アプリ：エディタの F2 と名前の変更の画面（打つと見積もりを見せる）、設定DBの画面の「IDを変える」。本文の画面の章の「名前を変える」「削除」。コマンドパレット（⌘⇧P）、集中モード（⌘⇧F）、タイプライタースクロール、本文の書体（明朝・ゴシック）。ステータスバーのルートの文字数と目安。W406 の「半角にする」「地の文のままにする」。Tauri の `symbol_at`・`rename_preview`・`apply_rename`・`rename_chapter`・`delete_chapter`・`route_stats`
- 決めたこと（D059。推奨案で決めたことは `docs/review-for-human.md` の R81〜R88）
- レビュー（`plan-reviewer`）で直したこと
  - `cargo fmt` をかけ忘れて check-all が失敗していた
  - CRLF の章で F2 を押すと、エディタが `\n` でつないだ本文を送り、ファイルの改行が LF に変わっていた。改行をそのまま送る（`sliceDoc`）
  - キャラクターの名前に、話者や名前空間として書けないもの（`@灯`、`//灯`、`Dr.灯`、数字で始まるIDなど）を受け付け、本文が壊れていた。`新「…」` が台詞候補になること、名前空間に使われていれば `新.x` が変数になることを確認する
  - 話者・名前空間を書かれた文字だけで比べていて、同じ名前の別のキャラクターや、IDの段で別のキャラクターに決まる話者まで変えていた。照合の段でそのキャラクターに決まるものだけを変える
  - 設定ファイル（開始シーン、変数の宣言、素材カタログ、Ren'Py のプロファイル）を書き換えられないとき、通知なしに先へ進んでいた。古いキーがあるのに書き換えられなければ拒否する
  - 途中で書けないと一部だけ書かれていた。書く前に、すべてのファイルが書けることを確認する。それでも途中で書けなければ、書いたものを返し、App が画面をそろえて通知する
  - App が衝突を通知している章でも名前の変更を通していた（まだ選んでいない外部の変更が消える）。拒否する。書いた章を「未保存」から外す
  - W406 の「半角にする」で、全角空白が後ろにある `＃＃　屋上` が `##　屋上`（見出しにならない）になっていた。全角空白とタブは半角空白に置き換える
  - 再確認で直したこと：話者として書けるかを「」で決め打ちして試していて、「」を書いていない作品では名前を変えられなかった。作品の台詞の括弧の最初の組で試す
  - 推奨案で決めたこと（R87・R88）：新しい名前が、まだ登録していない話者・キャラクターでない名前空間・行き先の無いジャンプと同じなら拒否する。Ren'Py のプロファイルの `variables` のキーも書き換える。ボイスのファイル名と `@raw` は見積もりで通知する
  - そのほか：移したエントリの元のパスの監視の通知を無視する。章の名前を変えた直後にエディタの波線が消えていた。集中モードを終えるボタンをどの画面にも出す。タイプライタースクロールを、変換が終わったときにも寄せる。project-files 5節の `id` の記述
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 233件、フロント 43件と159件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test rename`：12件成功（使えない名前、照合の段、設定ファイルを書き換えられないとき、書く前の確認、作品の台詞の括弧（「」を書いていない作品）、を足した）（完了条件：シーンID・キャラクターの名前・変数（名前空間あり・なし）・キャラクターのIDの変更で、どの章の行IDも並びも変わらず、診断のコードと数も変わらない。置き換え漏れが無い（古いIDが本文に残らない。変数の読み書きの数が同じ）。地の文の同じ文字は変えない。開始シーン・ref<scene>・昇格先・フロー図の位置・変数の宣言・素材カタログ・企画書の主要キャラ・エントリのファイル名も書き換える。正しくない名前、使われている名前、外部で変わった章では何も変えない。F2 のカーソル位置の名前。章の名前の変更と削除）。`rename.rs` の単体テスト（YAMLのキー、開始シーン、`id` の行）
  - `cargo test -p scn-core --test reading`：`route_stats` のテストを足した
  - `app/test/editor-tools.test.ts`：3件成功（W406 の半角、パレットの絞り込み、ルートの文字数の見せ方）
  - 頑健性の proptest に、カーソル位置の名前と名前の変更の組み立てを足した（`PROPTEST_CASES=3000` でも成功）
  - 確認用のページ（Tauri の呼び出しを置き換えたもの。コミットしない）で、名前の変更の画面（見積もり）とコマンドパレットを内蔵ブラウザで見た
- 残った課題
  - 人が macOS で確認する（H15、`docs/plan/ime-test.md` の29〜31）

### 2026-10-08 T2-7 完了（人の確認を除く。外部エディタとの同時編集のマージ）

- やったこと
  - コアに `merge` モジュール（新規）：3方向のマージ（元・自分・外部）。`.scn` は行IDのある行を行IDで、無い行を内容で対応させる（`merge_scn`）。設定ファイルのテキストは内容だけ（`merge_text`）。競合は、自分・外部・両方から選ぶ（`Merge::resolve`）。両方は外部の行をコメントにしてマーカーで囲む。ソース表示用に `<<<<<<<` のマーカーで囲む形（`with_markers`）
  - `workspace`：`merge_view`・`apply_merge`（結果は保存していない変更として開く。「自分の変更を残す」と同じ扱い）。読み込み直す前の内容を覚え、通知の途中の競合でもマージできるようにした。エントリの本文は、外部でも本文が変わっていれば3方向でマージし、競合しなければ書く
  - アプリ：外部の変更と競合したときの通知に「マージする」。マージの画面（競合を並べ、まとまった部分は前後の2行だけ見せる。自分・外部・両方を選ぶ）。設定DBと変数のソース表示の衝突に「マージする」（競合は競合マーカー付きで下書きに入れ、マーカーが残っている間は保存しない）。Tauri の `merge_view`・`apply_merge`・`merge_source`
  - 依存：`similar`（3.2、`std` だけ）を足した。行の対応に Myers の差分を使うため。小さく定番の差分のクレートで、ほかの依存は無い
- 決めたこと（D058。推奨案で決めたことは `docs/review-for-human.md` の R75〜R80）
- レビュー（`plan-reviewer`）で直したこと
  - 片方が行を動かし、もう片方がその行を直すと、既定の「両方」でも行IDが2つになっていた（E301）。動かした先に直した内容を置くようにし、それでも同じ行IDが自分にも外部にも無いほど並べば、後のものをコメントにする安全策を入れた。proptest に、行IDの数が増えないこと、動かしと修正で行IDが一意のままのことを足した
  - マージの画面を開いた後に外部か自分が変わると、競合の数が同じなら、見ていない競合に選択が当たっていた。マージに入力の見分け（`token`）を付け、適用するときに照らして、違えば何も変えずに拒否する。画面を開いている間にそのファイルが外部で変わったら閉じる
  - 通知の途中の競合の後にもう一度外部で変わると、元を取り違えて最初の外部の変更が通知なしに戻っていた。また、マージした結果の置き換えを見送ると、もうマージできなかった。コアが読み込み直す前の内容を覚えるのをやめ、その2つの場合だけ App が元を覚えて渡す
  - 推奨で直したこと：別の作品を開いたらマージの画面を閉じる。差分に時間の上限（2秒）。設定DBの本文をマージして書いている間に打っていたら、次に書くときにもう一度マージさせる（外部の変更を通知なしに戻さない）。`@raw` の中の競合の注意を画面に書いた（R79）
  - 再確認で直したこと：変換中に外で2回書かれると、2回目の読み込み直しの通知で、覚えたマージの元を上書きしていた（間の外部の変更が通知なしに戻る）。最初に覚えた元を残す（`rememberBase`）。マージの見分けに、できたマージも混ぜる（差分の時間の上限で切れ目が変わっても、別の競合に選択が当たらない）。昇格で章を書いたときに保存していない変更があれば、元を覚える。設定DBの本文をマージしたかの見分けを、フロントマターの後ろの本文で比べるようにした（`bodyOfText`）
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 218件、フロント 43件と156件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test merge`：14件成功（行の移動と修正、古いマージの画面を拒否する、競合の後にまた外部で変わったときを足した。`PROPTEST_CASES=20000` でも成功）（完了条件：行IDのある行（隣り合う行を直しても競合しない、行IDで対応させるので直した行の前に足した行も入る）、行IDの無い行（内容で対応、同じ行を違うように直すと競合する）、競合（自分・外部・両方。両方でも行IDが2つにならない）、行IDが外部で消えた行（直していなければ消し、直していれば競合する。自分が消して外が直したとき）、同じ変更と改行（CRLF、終わりの改行の無いファイル）、設定ファイルのマーク、ワークスペースのマージと保存、通知の途中の競合、エントリの本文のマージ。proptest：どちらかが変えていなければもう片方になる、どの選び方でも行IDは自分か外部にあるものだけ（`PROPTEST_CASES=5000` でも成功））
  - `app/test/merge.test.ts`：5件成功（選び方の既定、まとまった部分の畳み方、行の分け方、マーカーの残り、マージの元を上書きしない）。`app/test/bible.test.ts` にフロントマターの後ろの本文の読み方を足した
  - 確認用のページ（houkago の chapter01 を、自分と外部で直した実際のマージの結果で描いたもの。コミットしない）を内蔵ブラウザに 1280×800 で出し、通知の「マージする」、競合の並び、まとまった部分の畳み方を見た。内容が短いときに画面が縦に伸びていたので、内容の高さにした
- 残った課題
  - 人が macOS で VS Code と並べて確認する（H14）

### 2026-10-08 T2-6 完了（人の確認を除く。企画の画面とアイデアメモ）

- やったこと
  - コアに `ideas` モジュール（新規）：`ideas/*.md` の読み方（状態、タグ、昇格先の解決）、新しいメモ、昇格で書く内容（スタブのシーン、伏線の標準の型）
  - コアに `concept` モジュール（新規）：企画書の画面のデータ（フロントマターの項目、主要キャラの欲求と葛藤、企画書のエンディングと本文の `@エンディング` の対応）
  - `workspace`：企画書とメモも、設定DBのエントリと同じ書き換え（直したキーの行だけ）で直せるようにした。`create_idea`（`ideas/idea-NNN.md`）、`create_concept`（ひな形）、`promote_idea`（エントリかスタブのシーンを作り、メモに `status: 採用` と `promoted_to` を書く）。`ideas/` の外部の変更は `Change::Ideas`
  - `bible::set_field`：値が文字列・数・真偽値だけの対応表を `{ chars: 300000, routes: 2 }` の形で書く（企画書の `volume`）
  - アプリ：左端のバーの先頭に「企画」。アイデアメモ（状態ごとの列、タグの絞り込み、追加、状態・タグ・本文・昇格先を直す、昇格）と企画書（フォームとソース。エンディングの表から本文へ、主要キャラから設定DBへ移る）。Tauri の `read_ideas`・`create_idea`・`promote_idea`・`read_concept`・`create_concept`
- 決めたこと（D057。推奨案で決めたことは `docs/review-for-human.md` の R69〜R74）
- レビュー（`plan-reviewer`）で直したこと
  - 伏線の型の定義（`bible/types/foreshadow.yaml`）があるのに読めない（YAML の誤り）とき、「無い」と扱って標準の定義で上書きしていた。ファイルがあれば上書きせずに拒否する
  - メモが読み取り専用のとき、昇格先（章のスタブ、エントリ）だけを作ってエラーになり、画面とコアの内容が食い違っていた。昇格先を作る前にメモに書けるかを確認し、作った後で書けなかったときは、作ったものを返して画面に入れ、通知する
  - 推奨で直したこと：章を差し替えてから表示に必要なデータを渡す（外部の変更の取り込みと同じ順）。読み直しに通し番号を付け、古い結果で書く時点の内容を戻さない。昇格の欄はフォームの暗黙の送信で昇格しない（変換を確定する Enter と取り違えない）。要約は行頭の全角空白を残す。拒否のテスト（取り込んでいない外部の変更のある章）を足した
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 204件、フロント 43件と150件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test ideas`：12件成功（読めない伏線の型の定義、読み取り専用のメモ、取り込んでいない外部の変更のある章、メモを書けなかったときを足した）（houkago のメモの読み方と昇格先、状態の無い・知らない・読めないメモ、昇格（完了条件：スタブシーンへの昇格で、メモは status の行（行末のコメントは残る）と足した promoted_to の行だけが違い、章は末尾に足すだけで、ほかの章のバイトは変わらない。CRLF のメモ）、設定と伏線への昇格（伏線の型の定義を作る）、昇格できないとき（使われているID、形の誤ったID、無い章、題名が空、保存していない変更のある章、外部で変わったメモ）は何も変えない、新しいメモの名前、外部の変更、メモと企画書の項目の書き換え、企画書の画面のデータ、企画書が無いとき）
  - `app/test/ideas.test.ts`：4件成功（状態ごとの並べ方と絞り込み、タグの順と枚数、昇格先の見せ方、題名とシーンIDの初めの値）
  - 頑健性の proptest にメモの読み方、スタブのシーン、企画書の画面のデータを足した
  - 確認用のページ（houkago のメモと企画書のデータで Tauri の呼び出しを置き換えたもの。コミットしない）を内蔵ブラウザに 1400×860 で出し、メモの列、選んだメモの直す欄、スタブシーンへの昇格の欄（シーンIDの案 s062、保存していない章は選べない）、企画書のフォームとエンディングの表を見た。エンディングの表が横にはみ出していたので、到達イメージの欄を折り返すようにした。選んだメモの列が狭かったので、2列分に広げた
- 残った課題
  - 人が macOS で企画の画面を確認する（H13）

### 2026-10-08 T2-5 完了（人の確認を除く。縦書きビューとプレーンテキストの書き出し）

- やったこと
  - コアの `route` に通読（`read`）：経路（共通のみ、ルート、エンディング、選んだ選択肢の順）に沿って本文を実行し、台詞・地の文・段落の区切り・選んだ選択肢・シーンの見出し・エンディングを並べる。経路の候補（`reading_choices`）と名前（`target_label`）。ルートとエンディングの経路は、最短経路（T2-4）で求める
  - コアに `plaintext` モジュール（新規）：通読を小説の形の通読用テキストにする（ルビは `｜親文字《読み》`、傍点は `《《傍点》》`、選択とエンディングの注記）。`export/text/<経路の名前>.txt`
  - CLI の `scn export text [project-dir] [--route 名前 | --ending ID] [--no-notes] [-o 書き出し先]`
  - アプリ：プレビューの画面の「ADV／縦書き」の切り替えと縦書きビュー（経路の選択、注記、字数×行数、ページ送り、原稿用紙換算、シーンの一覧、このページをエディタで表示）。組み方は `preview/vertical.ts`（折り返し、縦中横、ページ、原稿用紙換算）。「プレビューで選んだ経路」は ADV のバックログから作る（`stepsFromLog`）。出力の画面にプレーンテキストのカード
  - `Span` を JSON から読めるようにした（アプリから経路を受け取るため）
- 決めたこと（D056。推奨案で決めたことは `docs/review-for-human.md` の R61〜R68）
- レビュー（`plan-reviewer`）で直したこと
  - 縦書きビューで、見出しの余白（`padding-block-start`）が縦書きでは列の幅になり、見出しのあるページの最後の行が切れていた。字下げ（`padding-inline-start`）にした
  - シーンの一覧が、同じシーンが2度出る（`@呼出` で呼ばれた s90）と同じ key になり、2つ目を押しても1つ目へ移っていた。段落の番号で見分けて移る
  - 推奨案で直したこと（R65〜R68）：呼ばれたシーンには見出しを出さない。「〇〇ルート」は着ける最初のエンディングまで読む。「プレビューで選んだ経路」が合わない選択肢では、残りの経路から合うものを探す。ルートの無い作品は「通し」として読む・書く。CLI で1つの経路を指定して着けなければ2。本文の `《` は `｜《`
  - そのほか：縦書きビューの間は Enter・Space で ADV を進めず、縦書きに切り替えたらオート・スキップを止める。縦書きのまま「▶ ここから」・F5 で再生を依頼されたら ADV に戻す。見出しは字下げの3字を引いて折り返す（小さな字数でページの下で切れないように）。字数・行数の入力は打っている途中で書き換えず、使うときに範囲（10〜60字、4〜40行）に収める。「このページをエディタで表示」に行IDを渡す。出力の画面の経路の選択を範囲に収める
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 189件、フロント 43件と146件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test reading`：5件成功（呼ばれたシーンに見出しが無いこと、ずれた経路の扱いを足した）（両サンプルのすべての経路の通読の流れのスナップショット（完了条件。houkago の灯ルートは akari_end まで、紬ルートは tsumugi_end まで、bad_end は着けない、共通のみは灯のシーンの手前で止まる。amayadori の3つのエンディング）、プレーンテキストのスナップショット（houkago の灯ルート、amayadori の stay_end）、注記なし、選んだ選択肢の順と、使い切った後の選び方）
  - `cargo test -p scn-cli --test cli export_text`：共通とすべてのルートのファイル、`--route`・`--ending`・`--no-notes`・`-o -`、指定した経路が無い・着けないときは2、`-o` は1つの経路だけ、ルートの無い作品（`scn new`）は「通し.txt」
  - `app/test/vertical.test.ts`：6件成功（縦中横と傍点と改行、折り返し、段落、ページと原稿用紙換算（見出しの字下げを含む）、段落の行ID、字数・行数の入力）。`app/test/route.test.ts` に `stepsFromLog` を足した
  - 頑健性の proptest に通読とプレーンテキストを足した
  - 確認用のページ（コアの通読の結果を一時的なテストで書き出したもの。どちらもコミットしない）で、縦書き、ルビ（乱《みだ》）、傍点（ゴマ）、注記、ページ送り、シーンの一覧を見た。ページの幅が内容で変わっていたので、行数ぶんの幅に固定した
- 残った課題
  - 人が macOS で縦書きビューを確認する（H12）

### 2026-10-08 T2-4 完了（人の確認を除く。カーソル位置から再生と、プレビューの別ウィンドウ）

- やったこと
  - コアに `route` モジュール（新規）：行から始める命令を決め（`target_at`）、開始シーンからの最短経路（選んだ選択肢の数がいちばん少ない経路）と、その経路での変数・`@呼出` の積み重ねを求める（`route_to`）。式の評価と命令の実行はプレビューのランタイムと同じ規則。`Op::span` を足した
  - フロントのランタイムに `replay`（経路の選択肢を選んで速送りし、始める命令の手前で止めてから再生する。内部に `runTo`・`chooseTo` を作った）と `resumeAt`（本文が変わったとき、同じ行IDの行から続ける）
  - アプリ：エディタの F5 とタイトルバーの「▶ ここから」で、カーソルの行から再生する。デバッグパネルに「最短経路で開始」。本文が変わったら、同じ行IDの行から自動で続ける（行IDが無ければ前のとおり選ばせる）。プレビューの別ウィンドウ（「別ウィンドウで開く」。Tauri の2つ目のウィンドウ `preview`、ウィンドウどうしはイベントでつなぐ）
  - 仕様書14節に、最短経路も同じ評価の規則で求めることを書いた
- 決めたこと（D055。推奨案で決めたことは `docs/review-for-human.md` の R55〜R60。R31 を R57 で変えた）
- レビュー（`plan-reviewer`）で直したこと
  - 別ウィンドウの外枠のクラス名が、メッセージウィンドウのクラス（`.preview-window`）と重なっていた（外枠がずれ、ボタンが隠れる）。`preview-window-root` にした
  - 開発モード（StrictMode）では、別ウィンドウを開いたときの依頼が、副作用の片付けで捨てられていた。受け取った依頼は捨てない
  - ウィンドウを作るコマンドが同期で、Windows で固まる（Tauri の注意）。非同期にした。開いたときの依頼はいつも預ける（読み込みの途中の通知が失われても残る）
  - 本文を直した直後の F5 が、別ウィンドウで古いデータのまま速送りして通知なしに失われていた。依頼は位置で渡し、プレビューがデータを取り直してから最短経路を求める。本文が変わったときの続きより、依頼を勝たせる
  - 推奨案で直したこと：永続の変数をプレビューの今の値から探す（速送りと同じ初めの変数）。状態の見分けを流れに関わる変数だけにする（選択肢の結果を別々のフラグに書く2択が15個以上続くと探しきれなかった）。F5 をどのウィンドウでも止める（Windows で読み込み直さない）。`docs/plan/ime-test.md` に項目28（変換中の F5）。そのほか、型の定義を1か所に、続きでバックログに同じ行を2つ並べない、「▶ ここから」でカーソルが無ければそのファイルの最初のシーンから
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 182件、フロント 43件と139件。警告なし。レビューの修正の後）
  - `cargo test -p scn-core --test route`：6件成功（下の4件に、永続の変数と、2択が30個続く作品を足した）（両サンプルのすべての命令までの最短経路と変数のスナップショット（完了条件）。houkago の s013a は2つの選択肢で好感度3、bad_end（s061）と「黙ってうなずく」の中には着けない。amayadori の3つのエンディングに着き、構内放送の中では呼び出し元が積まれている。始める命令の決め方。評価と実行の規則）
  - `app/test/route.test.ts`：4件成功（コアの経路を TS のランタイムで速送りすると、両サンプルの着けるすべての命令で、コアと同じ変数・呼び出しで手前に止まる。AI下書きを含めなくても着く。台詞から始めるとその台詞で止まる。今の行IDから続ける）
  - `PROPTEST_CASES=3000 cargo test -p scn-core --release --test robustness`：成功（任意の本文のすべての行から探して、落ちずに終わる）
  - 確認用のページ（実データ：houkago のプレビューのデータと経路。コミットしない）で、s013a の台詞から始めると s012 の背景・s013a の立ち絵・勇気1・好感度3がそろうこと、「最短経路で開始」で s021 の背景・立ち絵・ルート「灯」がそろうことを見た
- 残った課題
  - 人が macOS で、別ウィンドウで並べて使えることを確認する（H11。F5 の変換中の扱いを含む）。別ウィンドウはアプリを起動しないと確認できないので、自動では確認していない
  - 細かい点（レビューで気づいた。直していない）：打ってからコアの解析が走るまでの約200ミリ秒の間に F5 を押すと、エディタの本文で数えた位置を古い本文に適用するので、となりの行から始まるか「始められません」になることがある。本文を直した直後に、着けない行で F5 を押すと、着けないことの通知が「本文が変わったので…」に上書きされることがある

### 2026-10-08 T2-3 完了（人の確認を除く。素材カタログの画面と発注リスト）

- やったこと
  - コアに `assets` モジュール（新規）：カタログに書かれたファイルの読み方（プレビューから移し、プレビューと Ren'Py への書き出しと共通にした）、素材の一覧（状態：ファイルあり・仮素材・未登録、使用位置、使用シーン、カタログに足せるか）、発注リスト（`export/orders.csv`）、カタログの書き換え（意味名を足す `add_entry`、ファイルを割り当てる `set_file`。1行を足すか1行の値を差し替え、読み直して確認する）
  - ワークスペース：`add_catalog_entries`・`assign_asset_file`（`assets/` の中のファイルだけ。立ち絵の差分はキャラクターが設定DBにあるときだけ）。書いた内容の監視の通知は無視する
  - CLI の `scn export orders [project-dir] [-o 書き出し先]`。台本の CSV の書き方を `csv_table` に切り出して共通にした
  - アプリ：左端のバーの「素材」と、素材カタログの画面（件数、種類のタブ、「仮素材と未登録のみ」、検索、一覧の表、キャラ×差分の表、選んだ素材の使用シーン・縮小した画像か音の再生欄・カタログに追加・ファイルを割り当てる、発注リストの書き出し）。設定DBの画面の立ち絵差分に仮素材のマーク（T1-10 の残り）。検証の画面からカタログの問題を開くと素材の画面へ
  - 仕様：`docs/spec/project-files.md` の4節（状態、アプリの書き換え）と10節（`export/orders.csv`）
- 決めたこと（D054。推奨案で決めたことは `docs/review-for-human.md` の R49〜R54）
  - 発注リストはモックの7列に備考を足した8列。仮素材と未登録をすべて書き、立ち絵はキャラと差分の列で表す（別の表にしない）
  - 書いたファイルが見つからない素材は仮素材（プレビューと同じ）
  - カタログの書き換えは、いつも今のディスクの内容に適用する（足すか1行を差し替えるだけなので、外部の変更と衝突しない）
- 確認用のページで見つけて直したこと：状態のクラス名 `placeholder` が、全体の段落のクラス `.placeholder`（余白24px）と重なり、キャラ×差分の表の行が高くなっていた。素材の画面と設定DBのマークのクラスを `provisional` にした
- レビュー（`plan-reviewer`）で直したこと：値の中の「空白＋引用符」（`{ file: x 'y.png }`）を引用符の始まりと数えて、ファイルを割り当てたときに行末のコメントが消えていた。引用符の始まりを、行頭か `:`・`{`・`,`・`[` の後だけにした。再確認で、意味名を `"…"` で囲むときに JSON の書き方のまま U+2028 などを書き、YAML が改行と読んでキーが変わる（書き換えは拒否するので壊しはしない）ことが proptest で見つかった。YAML が改行や印字できない文字と読む文字を `\uXXXX` にした（その例を単体テストに足し、`PROPTEST_CASES=20000` で通した）。そのほか、立ち絵の差分を足せる条件をコアでも確認する、`samples/*/export/orders.csv` を `.gitignore` に入れる、ファイル選択の誤りを画面に出す、`scn export orders` でもエラーの診断の数を通知する
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 176件、フロント 43件と135件。警告なし。レビューの修正の後に再実行して同じ結果）
  - `cargo test -p scn-core --test assets`：8件成功（両サンプルの一覧と発注リストのスナップショット（完了条件）、両サンプルのカタログに未登録と新しい意味名を足して、1件ごとに「ほかの行が変わらず1行だけ増える」こと（完了条件）、節やキャラクターを作る・CRLF・コメント・桁そろえ・終わりの改行の無いファイル・`{}` の節・引用符の要る名前、書き換えられない書き方、ファイルの割り当て（`loop` と行末のコメントを残す、`dir` から数える、`dir` の外を拒否する）、状態、任意の名前の proptest）
  - `cargo test -p scn-core --test workspace catalog`：書いて設定を読み直す、書いた内容の通知を無視する、`assets/` の外を拒否する、設定DBに無いキャラクターの差分を拒否する、外部で変わった内容に重ねて書く
  - `cargo test -p scn-cli --test cli export_orders`：既定の書き出し先、行数、`-o -`、作品フォルダでないとき
  - `pnpm -C app test`：135件成功（`assets.test.ts`：絞り込み、件数、足せる意味名、キャラ×差分の表、使用箇所）
  - 素材の画面を確認用のページ（Tauri の呼び出しを置き換えたもの。コミットしない）で内蔵ブラウザに出し、1400×860 で見た目、行の選択、キャラ×差分の表、カタログに追加の通知を確認した
  - レビューは、別に作った検査（壊れたカタログや変わった書き方を20万件）で、パニックが無く、ファイルの割り当てで2行以上が変わらないことを確認した
- 残った課題
  - 人が macOS で画面を確認する（H10。OS のファイル選択を含む）
  - BOM で始まる設定ファイルが読めない（前からある問題。上の「フェーズ2へ」に書いた）

### 2026-10-08 T2-2 完了（人の確認を除く。Ren'Pyへの書き出し）

- やったこと
  - コアに `renpy` モジュール（新規）：出力プロファイル（`export/renpy.yaml`）を読み、IRから Ren'Py のスクリプト（`game/scn/` の `scn_defs.rpy`・`scn_start.rpy`・章ごとの `story_<章>.rpy`）と、コピーする素材（カタログのファイル、ボイス、フォント）を作る。書き出し先（既定は `export/renpy`）の `game/scn/` だけを作り直し、書き出したもののマークが無ければ消さずに止める
  - CLI の `scn export renpy [project-dir] [-o 書き出し先]`、アプリの「出力」の画面の Ren'Py のカード（Tauri の `export_renpy`。通知とプロファイルの誤りを並べる）
  - 仕様：`docs/spec/project-files.md` の11節（プロファイルのキー、書き出すもの、名前、変換の表）、1節と10節
  - サンプル：houkago のプロファイルに `font` を足し、amayadori にプロファイル（`暗転` の効果と `font`）を置いた。書き出し先（`samples/*/export/renpy/`）と台本を `.gitignore` に入れた
  - `scripts/renpy-check`（macOS）と `scripts/renpy/*.rpy`：両サンプルを書き出し、Ren'Py の SDK で lint し、Ren'Py の testcase で全エンディングまで自動で遊ぶ。lint は誤りがあっても0で終わるので、誤りの行（`game/…`）の有無で判定する。画面の無い設定（SDL の dummy）では Ren'Py のテストが進まないので、ゲームのウィンドウを短い間開く
  - 頑健性の proptest に Ren'Py への書き出しを足した（パニックしない）
  - 依存：`unicode-ident`（Python の識別子の規則 XID で名前を作るため。dtolnay の小さな定番の crate で、`proc-macro2` が使っていて Cargo.lock に既にあった）
- 決めたこと（D053。推奨案で決めたことは `docs/review-for-human.md` の R41〜R48）
  - 素材は `game/scn/` にコピーする。ファイルの無い画像は名前入りの色の矩形、ファイルの無い音は鳴らさない
  - プロファイルの値の誤りは書き出しのときに通知する（診断コードは足さない）。知らないキーは通知なしに読み飛ばす
  - `gui.rpy` の無いプロジェクトでも起動できるよう、画面の大きさと Ren'Py の既定の画面（`layout.defaults()`）を設定する。`gui.init` は既定のウィンドウのスタイルを消すので呼ばない（最初に呼んだら、台詞のウィンドウが無くなり、左上に文字が重なった）
  - シーンの終わり：Ren'Py のラベルは次へ進むので、出口の無い経路が残るシーン（W503）と存在しないシーンへのジャンプ（E501）は、行き止まりを見せてタイトルへ戻る。`@エンディング` の既定は `$ renpy.full_restart()`
  - マクロは作らない（W401 はコメントにして通知する）
- レビュー（`plan-reviewer`）で直したこと
  - `extend` が元の say 文の引数を引き継ぐため、`{se}` の後で閉じ括弧が消えていた（amayadori の s06）。`extend` には括弧を両方とも書く
  - `{se}` の直後の `{p}` が消えていた。クリックを待ってから次の say 文にする
  - 選択肢の無い `@選択`（E106）で空の `menu` を書き、Ren'Py が読めなくなっていた。行き止まりにする
  - 選択肢がすべて条件付きのとき、どれも選べないと Ren'Py では次のラベルへ進んでいた。`menu` の前で止める
  - `①` などの Python で使えない文字が名前に残っていた。XID と基本面の文字に限る
  - そのほか：真偽の埋め込みを `true`・`false` に、埋め込みに `!q`、整数の割り算を正確に（`_scn_div`）、ボイスのある台詞の続きに `voice sustain`、マーカーファイルを最後に消す、画面に見せる名前の `[`・`{` を重ねる
- 確認したこと
  - `scripts/check-all`：成功（Rust のテスト 166件、フロント 43件と129件。警告なし）
  - `cargo test -p scn-core --test renpy`：6件成功（両サンプルのスナップショット `renpy__houkago.snap`・`renpy__amayadori.snap`（完了条件）、文中の記法、制御、プロファイルの誤り、素材と書き込み）
  - `cargo test -p scn-cli --test cli export_`：2件成功（`export_renpy`：既定の書き出し先、`-o`、プロファイルの誤りの通知、人の `game/scn/` を消さずに2、作品フォルダでないとき2）
  - `PROPTEST_CASES=5000 cargo test -p scn-core --release --test robustness`：成功
  - `scripts/renpy-check`（Ren'Py 8.5.2 の SDK）：両サンプルとも lint の誤りなし。自動プレイで、houkago は akari_end・tsumugi_end（選択肢だけ）、bad_end（s030 から）、行き止まりのスタブ s014、amayadori は rain_end・bus_end・stay_end（選択肢だけ）まで進み、タイトルへ戻った。わざと違うエンディングを待つテストは失敗した（テストが空回りしていない）
  - レビューの再現例（引数付き `extend`、`{se}{p}`、真偽の埋め込み、すべて条件付きの選択肢、選択肢の無い `@選択`、`_scn_div`）を書き出して lint と自動プレイを通し、Ren'Py の画面で閉じ括弧と `true`・`false` が出ることを見た
  - アプリの「出力」の画面の Ren'Py のカードを、確認用のページ（コミットしない）で内蔵ブラウザに出して見た
- 残った課題
  - 人が Ren'Py で起動して遊ぶ確認（H9）
  - Ren'Py のランチャーで作ったプロジェクト（`gui.rpy`・`screens.rpy` のあるもの）への書き出しは、自動では確認していない（ランチャーが作る GUI の画像が SDK のひな形に無いため）。H9 で確認してもらう
  - Windows での `scripts/renpy-check` は無い（PowerShell 版は作っていない）

### 2026-10-08 T1-13 完了（人の確認を除く。フェーズ1のゲート判定）

- やったこと
  - ゲートの短編「雨宿りの駅」（`samples/amayadori/`）を、このツール（CLI）と Claude Code だけで書いた。`scn new` で作品フォルダを作り、作品フォルダの `CLAUDE.md` の手順どおりに、企画書（エンディング3つ）→ 設定DB（遥人・志乃・佐伯）と変数（4つ）と素材カタログ → スタブ（見出し・要約・出口）→ 本文と降りた。スタブの段階で `scn check` を走らせ、構内放送のシーン（`@呼出`）に着けないことと、書き込まれない変数を見つけてから本文を書いた。書いた後に `scn fmt` で行IDを付け（56行）、`ai/provenance.jsonl` に出自を書いた（58行）。全シーンを `status: ai-draft` にした。作品フォルダの指示書は `CLAUDE.template.md` の名前で置いた（開発作業中に読み込まれないよう。houkago と同じ）
  - 規模：12シーン（2章）、選択肢2つ（3つの枝と2つの枝。条件つきの枝1つ）、エンディング3つ（bus_end・stay_end・rain_end）、`@呼出`／`@戻る`、`@if`／`@elif`／`@else`、表示名（`志乃（少女）`）、心の声（『』）、`{w}`・`{p}`・`{se}`、傍点、`@効果`
  - プレビュー：コアのテストでデータのスナップショット（`preview__amayadori.snap`）を作り、フロントのテストで選択肢のすべての組み合わせをたどって、3つのエンディングすべてに選択肢だけで着けることを確認した（サンプル「放課後の灯」は akari_end と tsumugi_end）
  - `docs/plan/phase2.md` の草案を作った（ゲート：書き出したRen'Pyのプロジェクトが起動し最後まで遊べる。タスク T2-1〜T2-11）。`CLAUDE.md` と `README.md` の「現在のフェーズ」をフェーズ2にした
- ゲート判定（D052）
  - 条件1「分岐のある短編1本（シーン10以上、選択肢2つ以上、エンディング2つ以上）を、このツールとClaude Codeだけで書き切る」：満たした。12シーン・選択肢2つ・エンディング3つ。`scn check samples/amayadori`：エラー0件、警告0件、情報0件。プレビューで3つのエンディングまで通して遊べる（テスト）。`scn export script samples/amayadori`：台詞を書き出せた（行IDの無い台詞0）。ただし、本文を書いたのは Claude Code で、人が書いてツールの足りなさを確認する手順（計画の手順1）は人の確認待ち（`docs/review-for-human.md` の H7）
  - 条件2「WindowsとmacOSで、`docs/plan/ime-test.md` の必須項目がすべて合格する」：未確認（H1・H2）。人の指示に沿い、確認待ちのままフェーズ2へ進む
- 書いている途中で困ったこと（計画の手順2）
  - 条件つきの分岐を通ってすべてのエンディングに着けるかを、CLI で確認できない（`scn check` は条件を見ない）。プレビューのランタイムのテストで確認した（「フェーズ3へ」：検証の段階2）
  - 出自の記録（`ai/provenance.jsonl`）を、`scn fmt --json` の出力から自分で組み立てた（「フェーズ3へ」）
  - 企画書のエンディングのキーを、規約（`id`・`name`・`intent`）と違う `title`・`summary` で書いてしまった（知らないキーは通知なしに読み飛ばされるので、診断にならない）。`scn new` のひな形の `concept.md` に、エンディングの書き方の例をコメントで足した
  - 物語の細部で、話しかけていない道筋でも地の文と話者が「志乃」になっていた（遥人は名前を知らない）。条件の枝で表示名（`志乃（少女）`）を使い分け、バス停で名乗る行を足した（行IDと出自の記録も足した）
  - ほかに、書き切るのを止めるもの（誤った診断、台詞の判定の誤り、遅さ）は無かった
- 決めたこと（D052）：推奨案で決めたもの（`docs/review-for-human.md` の R38〜R40）
- 実行したコマンドと結果
  - `cargo run -p scn-cli -- new samples/amayadori --title 雨宿りの駅`、`check`（スタブの段階で警告3件、本文の後に0件）、`fmt`（56行）、`graph`、`export script`
  - `cargo test -p scn-core --test preview`：5件成功（`gate_story_preview_data` を足した）
  - `pnpm -C app test`：`preview.test.ts` 17件成功（ゲートの短編の3つのエンディング、サンプルの選択肢だけで着けるエンディング）
  - `scripts/check-all`：成功
- `plan-reviewer` で確認した。指摘（作品フォルダの指示書が `CLAUDE.md` の名前で開発作業中に読み込まれる、企画書のエンディングのキーが規約と違う、フェーズ2のゲートの条件が houkago では満たせない、Windows での画面と `scn` の確認が引き継がれていない、README のフェーズの記述が古い、フェーズ2の計画に章の名前の変更の漏れとフェーズ3の検証の混入）を直した。あわせて、D052 の書き方（自動で確認した範囲）、出自の記録の日時、物語の細部（名前を知らない道筋）、`FORMAT.md` を置かない、フェーズ2の計画の細部（マクロ、依存、仕様と fixture、CI）、確認の表の並び、も直した
- 残った課題
  - 人が新しい作品フォルダで短編を書いて、ツールが足りるかを確認する（H7）。WindowsとmacOSのIMEテスト（H1・H2）。Windowsで T1-6〜T1-11 の画面と、PowerShell での `scn` の手順を確認する（H8。計画の T1-13 の完了条件1）。フェーズ2の計画の確認（R40）
- 次のタスク：T2-2（Ren'Pyへの書き出し）

### 2026-10-08 T1-11 の修正（コミットの後の確認から）

- `plan-reviewer` でコミット 95c1c54 の修正を確認し、直し残しを直した：プレビューのデータの返事が画面を離れた後に届くと古いデータで始まる（返事を捨てる）、「エディタへ戻る」でマークの行のファイルを開かないのでマークが見えない（開く。カーソルは動かさない）、ページ分けの数え方が W203（`check::max_page_lines`）と違う（最初と最後の空の行を1つずつだけ除く、行の幅の合計で数える、変数の埋め込みは数えない。行の中の折り返しはブラウザに任せる）
- `pnpm -C app test`：`preview-expr.test.ts` に W203 と同じ数え方のテストを足した（効果音だけの行、半角と全角が混ざる行、変数の埋め込み）
- `scripts/check-all`：成功

### 2026-10-08 T1-12 完了（人の確認を除く）

- やったこと
  - 台本を CSV で出す：コアの `script` モジュール（新規）、CLI の `scn export script [project-dir] [-o 書き出し先]`（既定は `export/script.csv`、`-o -` で標準出力）、アプリの左端のバーの「出力」の画面（表で内容を見てから「書き出す」）
  - 列は、行ID、シーン、キャラ、台詞、直前の地の文、ボイスファイル名（`キャラID_行ID`）、備考。1行が1つの台詞（選択肢の内容と条件の枝も）。ルビは `親文字（読み）`。行IDの無い台詞は空で出して数を通知する。UTF-8（BOM付き）・CRLF
  - `docs/spec/project-files.md` の10節に `export/script.csv` の形を書いた
- 決めたこと（D051）：推奨案で決めたもの（`docs/review-for-human.md` の R32〜R36）
- 人への確認：なし（人の指示で推奨案で進めた）。列と内容を見ることは `docs/review-for-human.md` の H6
- 実行したコマンドと結果
  - `cargo test -p scn-core --test script`：3件成功（サンプルの台本のスナップショット `script__houkago.snap`（完了条件）、CSV の引用と BOM と CRLF、文中の記法と選択肢の内容とブロックの後ろの地の文と行IDの重なり）
  - `cargo test -p scn-cli`：27件成功（`export_script`：既定の書き出し先、パスと行数、行IDの無い台詞の数、`-o -`、無いフォルダへの書き出し、作品フォルダでないとき）
  - `cargo run -p scn-cli -- export script samples/houkago -o -`：16行（行IDの無い台詞2行）
  - 確認用のページ（Vite で出力の画面だけを描く。確認の後に消した）を内蔵ブラウザで開き、表と通知と書き出しの通知を確認した
  - `scripts/check-all`：成功
- `plan-reviewer` で確認した。指摘（「直前の地の文」のブロックの後ろの扱いが仕様の文と合わない）を、実装に合わせて仕様と D051 に書き足して直した。あわせて、行IDの重なり（E301）を備考に書く、形の合わない行IDの台詞の通知方法、CLI でエラーの診断の数を出す、既定の書き出し先への書き込みをコアの `write_script`（`write_source`）にそろえる、書けないときにパスを出す、も直した
- 加えた依存：なし
- 残った課題
  - 人が台本の列と内容を見る。Excel で開けるか（`docs/review-for-human.md` の H6）。Excel の自動の変換（R37）
- 次のタスク：T1-13（短編を書き切る（ゲート判定）とフェーズ2の計画）

### 2026-10-08 T1-11 完了（人の確認を除く）

- やったこと
  - プレビューの画面（`app/src/preview/`）を `docs/ui/mockups/06-preview.html` に合わせて作った。タイトルバーの「再生」から開く。舞台（背景、立ち絵の左・中・右、BGM、効果音、フェード）、メッセージウィンドウ（名前欄、表示スタイルの括弧、文字の出方、`{w}`・`{p}`・`{speed}`・`{se}`、ルビと傍点、変数の埋め込み、はみ出す行のページ分け）、選択肢（選べないものは条件を添えて）、通知パネル（エンディング、行き止まり、無いシーン、呼び出し元の無い `@戻る`、スタブ、省いたAI下書き）、操作（戻る・次へ・オート・スキップ・ログ）、情報の行、デバッグパネル（現在位置と「エディタで表示」、変数の編集、ジャンプ、選択肢の自動選択、通知、バックログ）
  - ランタイム（`runtime.ts`）：IRを解釈し、停止位置まで進める。呼び出しと戻り、条件、選択肢の内容と `-> ID`、AI下書きを含めるかの切り替え、スタブ、待ち、状態の履歴。式の評価（`expr.ts`）とメッセージの組み立て（`text.ts`）を分け、仕様書14節に「評価」の規則を足した
  - 素材：素材カタログの `file`・`dir` を `assets/` から数えて、`assets/` の中にあるファイルだけをアセットプロトコルで見せる。無ければ仮素材（色の矩形、人影、無音とラベル）
  - エディタとの同期（`editor/marker.ts`）：プレビュー中の行にマーク（カーソルは動かさない）。行IDで探し、無ければバイト位置（`preview/locate.ts`）
  - コア：`preview` モジュール（新規。IR全体と、画面・ウィンドウ・括弧・キャラクター・変数の初期値・素材のファイル）、`project.toml` の `[screen]`（E802 の fixture `settings/toml_screen`）、`scn new` のひな形に `[screen]`。Tauri：`preview_data`、`protocol-asset` とアセットプロトコルの許可（開いた作品の `assets/` だけ）、CSP の `media-src`
- 決めたこと（D050）：推奨案で決めたもの（`docs/review-for-human.md` の R19〜R31）
- 人への確認：なし（人の指示で推奨案で進めた）。遊んで確認することは `docs/review-for-human.md` の H5
- 実行したコマンドと結果
  - `cargo test -p scn-core --test preview`：4件成功（サンプルのプレビューのデータのスナップショット `preview__houkago.snap`、変数の初期値、素材のファイル：外を指すパスと無いファイルとシンボリックリンクは使わない）
  - `pnpm -C app test`：126件成功（`preview.test.ts` 15件：完了条件の、サンプルの akari_end・tsumugi_end まで選択肢を決めて通すテストと、bad_end まで選択肢で s030 へ進めてデバッグパネルで変数を変えて通すテスト（ジャンプで通すテストも）、選択肢で止まっているときの変数の編集、宣言の型に合わない `@設定`、選べない選択肢と自動選択、AI下書きを含めない、スタブ、スキップ、行の位置、舞台、呼び出しと戻り・無いシーン・呼び出し元の無い `@戻る`・待ち・範囲の外、誤りのある条件と永続の変数、データの形。`preview-expr.test.ts` 7件：式、条件、`@設定`、文中の記法、ページ分け（各ページの最初と最後の空の行）、行の探し方）
  - 確認用のページ（Vite でプレビューの画面だけを、サンプルのスナップショットで描く。確認の後に消した）を内蔵ブラウザで開き、最初の行、台詞の名前欄と括弧、バックログ、ジャンプ（s012）、立ち絵と背景と BGM のラベル、選択肢（選べないものの条件）、自動選択とスキップで tsumugi_end までを確認した。メッセージウィンドウの文が上下の中央に寄るのを直した
  - `scripts/check-all`：成功
- `plan-reviewer` で確認した。指摘（プレビューに2回目に入ると古いデータで始まり「本文が変わりました」が出る、「エディタと同期」のマークがプレビューを閉じると消えて見えない、ページ分けが W203 と違って各ページの最初と最後の空の行を数える）を直した。あわせて、文字の出方が親の描き直しでやり直しになる、文字の大きさに開き括弧の余裕が無い、開いた後に作った `assets/` の素材を見せられない、デバッグで変数を変えても表示中の選択肢の可否が変わらない、宣言の型に合わない `@設定 =` を書いてしまう、`[screen]` の誤りが行IDの付与を止めないことの仕様とテスト、シンボリックリンクのテスト、も直した。bad_end は、選択肢で s030（スタブ）まで進めてデバッグパネルで変数を変えて通すテストを足した
- 加えた依存：Tauri の機能 `protocol-asset`（Tauri の公式の機能。素材のファイルをアセットプロトコルで見せるため。`http-range` 0.1.5 が入った）
- 残った課題
  - 人がmacOSで、サンプルを遊んで確認する（`docs/review-for-human.md` の H5）。.ogg を WKWebView で鳴らせるかも
  - サンプルの bad_end には選択肢だけでは着けない（s030 へ行く経路で必ず紬の好感度が1になる）。サンプルを直すかは人が決める（R19）
  - 「エディタと同期」のマークは、プレビュー中はエディタが見えないので、本文へ戻ったときに見る形（並べて見るのは別ウィンドウと一緒にフェーズ2）
  - プレビュー中に本文を変えると、「このシーンの頭から続ける」か「最初から」を選ぶ（今の行から続けることはしない）
- 次のタスク：T1-12（台本の出力）

### 2026-10-08 T1-10 完了（人の見た目の確認を除く）

- やったこと
  - 設定DBの画面（`app/src/bible/`）を `docs/ui/mockups/04-bible.html` に合わせて作った：型の一覧（件数、型の項目）、エントリの一覧（名前・呼び名・IDで検索、「＋」で作る）、型から作るフォーム（text・longtext・number・bool・date・select・multiselect・asset・ref・list の入力欄、型に合わない値は読むだけ）、キャラクターの立ち絵差分と紐づく変数、本文（Markdown）、ソース表示、右パネルの逆引き（登場シーン、台詞の数、初出、参照している・されている）
  - フォームで直した値は、コアがエントリのファイルの、そのキーの値だけをテキストで差し替えて書く（`bible::set_field`）。ほかの行と本文は変えず、書いた後に読み直して確認し、保てない書き方なら書かずにソース表示で直すよう通知する。項目ごとの自動保存。外部の変更とは、直した項目が外部で変わっていなければ重ねて書く
  - 変数の画面（`app/src/variables/`）：宣言の表（型と範囲、初期値、スコープ、説明、使用箇所）、宣言の無い変数、読み書きしているシーン（押すと本文へ）、`variables.yaml` をテキストで直す
  - 値の検査：W805（項目の値が型に合わない。段階0）、W806（参照切れ。段階1）、読めない項目の型は E802。仕様書16節と `project-files.md` 5節に、値の書き方・検査・アプリでの書き換えを書いた
  - 未登録の話者の登録を、設定DBの画面の「作る」の欄へ渡すようにした。F12 と文脈パネルのキャラクター名から設定DBの画面へ移る。検証の画面で設定DBと変数の診断を選ぶと、その画面を開く
  - コア：`bible` モジュール（新規）、`FieldDef.kind`、`VarDecl` の `default`・`range`・`desc`、`Workspace` のエントリと `variables.yaml` の書き込み・`create_entry`・自分で書いた設定ファイルの通知の無視。Tauri：`read_bible`・`entry_usage`・`set_entry_field`・`set_entry_body`・`write_entry_source`・`create_entry`・`read_variables`・`write_variables`（`register_character` は置き換えた）
- 決めたこと（D049）：推奨案で決めたもの（`docs/review-for-human.md` の R11〜R18）
- 人への確認：なし（人の指示で推奨案で進めた）。見て直せることの確認は `docs/review-for-human.md` の H4
- 実行したコマンドと結果
  - `cargo test -p scn-core --test bible`：13件成功（完了条件のテスト：サンプルのすべてのエントリのすべてのキーに13種の値を書いて、そのキーの行の外と本文が変わらないこと。任意の文字列とリストの往復の proptest。コメント（行末、値の後ろ、値の途中は書かない）・キーの順・flow 形式・CRLF・BOM・ブロック・アンカー・同じキー・読めないフロントマター・`id`。コメントとブロックのあるエントリでも、ほかの行が変わらないこと（proptest にも足した）。逆引き。変数の一覧）。`PROPTEST_CASES=20000` でも成功
  - `cargo test -p scn-core --test workspace`：22件成功（追加7件：項目だけの書き込み、外部の変更との重ね合わせと衝突、書き換えられない書き方とエントリでないパス、本文とソースと改行、エントリを作る、`variables.yaml`、読めないエントリの一覧）
  - fixture：`settings/bible_field_types`（E802）、`settings/bible_values`（W805）、`check/references`（W806）。スナップショットは内容を読んで受け入れた
  - `pnpm -C app test`：104件成功（`bible.test.ts` 9件、`variables.test.ts` 3件を含む）
  - 確認用のページ（Vite で設定DBと変数の画面だけを、サンプルから書き出したデータで描く。確認の後に消した）を内蔵ブラウザで開き、キャラクター・伏線・組織のフォームと逆引き、ソース表示、変数の画面を確認した。値を直したときの書き込みの呼び出し（選択肢、チップの削除、Enter）を確認し、Enter の後にフォーカスが外れると同じ値を2回書く不具合を直した
  - `scripts/check-all`：成功
- `plan-reviewer` で確認した。指摘（値の途中の引用符や字下げしたコメントの行でコメントが消える、ソース表示と `variables.yaml` が直している間の外部の変更を通知なしに上書きする、入力欄が直している間の外部の変更を上書きする、設定DBへの依頼が画面を開くたびに繰り返される、変換中の Escape で下書きを捨てる、ソース表示の下書きが切り替えで通知なしに消える）を直した。あわせて、続けて押したリストの足し引きを書く時点の値に適用する、外部で自分の書いた内容に戻されたときも読み直す、`create_entry` で素のままでは文字列として読めないIDを引用する、キャラクターの型が無くても一覧に出す、新しい診断コードを fixture の一覧のテストに足す、W806 の文言を実装に合わせる、も直した。2回目の確認の指摘（入力欄と本文の元の内容が古いまま残り、誤った衝突が出続ける、クイックオープンと「＋」でソース表示の下書きが通知なしに消える、`灯 'x # メモ` のような素の文字列の途中の引用符で行末のコメントが消える）と、3回目の確認の指摘（衝突の後に入力欄へ人の値が残り、外部の変更を見ないまま上書きできる、作る欄の「作る」でソース表示の下書きが消える）も直した
- 加えた依存：なし
- 残った課題
  - 人がmacOSで、サンプルのキャラクターと伏線を見て直せることを確認する（`docs/review-for-human.md` の H4）
  - フォーカス中の入力欄の、まだ決まっていない値は、アプリを閉じると確認なしに消える（ソース表示の変更は聞く）
  - 立ち絵差分の仮素材のマーク（素材カタログの画面と一緒にフェーズ2）
- 次のタスク：T1-11（簡易ADVプレビュー）

### 2026-10-08 T1-9 完了（人の見た目の確認を除く）

- やったこと
  - フローの画面（`app/src/graph/`）を `docs/ui/mockups/03-flow.html` に合わせて作り直した。粒度（ルート・章・シーン）の切り替え、データはコアの構造グラフ（Tauri の `scene_graph`）。フローの画面を開いているときだけ取り、本文が変わったら300ミリ秒待って取り直す
  - シーンの粒度：ルートごとのレーンで囲む、ルートで絞り込む、ノードは3行（ID、題名、字数と状態）、スタブ・AI下書き・選択の見分け、「開始」「エンディング」のラベル、無いシーンへの辺は仮のノード。辺は折れ線と矢じり、選んだノードの出口は藍、呼び出しは点線、「条件を表示」で条件と選択肢のラベルを出し入れ
  - 章・ルートの粒度：まとまりのノードと、外へ出る辺（同じ行き先は「N本」）
  - 文脈パネル（`FlowPanel.tsx`）：要約・ルート・状態・字数、出口、入口、読み書きする変数。まとまりでは中のシーンの一覧。ダブルクリックか「本文を開く」で本文へ
  - 凡例と数（到達できない・行き止まり・スタブ・AI下書き・エンディング）
  - `layout.json`：コアの `layout` モジュール（読む・書く・`update_layout`）。動かしたら400ミリ秒待ってまとめて書く。「自動整列」はその粒度の位置を捨てる。外部で変わったら読み直す（`Change::Layout`）。自分で書いた変更の通知は無視する。形は `docs/spec/project-files.md` の10節
  - 式の見せ方（`≥` など）を `app/src/core/expr.ts` にまとめ、執筆表示と共通にした
- 決めたこと（D048）：推奨案で決めたもの（`docs/review-for-human.md` の R7〜R10）。開始とエンディングのラベルと呼び出しの見せ方、シーンの粒度はルートのレーンで囲む、無いシーンを指す位置は残す、壊れた `layout.json` は「自動整列」のときだけ書き直す
- 人への確認：なし（人の指示で推奨案で進めた）。見た目と位置の保存は `docs/review-for-human.md` の H3
- 実行したコマンドと結果
  - `cargo test -p scn-core --test layout`：9件成功（往復、無いファイル、壊れたファイル、形の合わない値、無いシーン、外部の変更と自分の書き込み、重ね合わせ、自動整列、壊れたファイルを上書きしない、知らない粒度）
  - `pnpm -C app test`：92件成功（`graph.test.ts` 8件：自動の配置、保存した位置、レーン、無いシーン、ルートの絞り込み、粒度、辺のラベルと入口と凡例、開始のラベル、重なったシーンID）
  - 確認用のページ（Vite でフローの画面だけを描く。確認の後に消した）を内蔵ブラウザで開き、サンプルの3つの粒度、レーン、ラベル、選んだときの文脈パネル、全体が収まる表示を確認した。xyflow の組み込みの `group` の見た目と競合するのでノードの種類を `cluster` にした、測る前に収めるとはみ出すので測った後に収める、倍率を1までにした
  - `scripts/check-all`：成功
- `plan-reviewer` で確認した。指摘（スタブとAI下書きを選んでも枠が出ない、自分で書いた `layout.json` の通知で動かしたノードが戻る、複数選択の位置を保存しない・Backspace でノードが消える、保存の重ね合わせがTauriにありテストが無い、一覧のキーの重複、`start_scene` が無いときの開始のラベル、自動整列の直前の位置が戻る、シーンIDに `constructor` などを使うと位置を読み違える、重なったシーンIDの題名）を直した。壊れた `layout.json` の扱い（R10）は、Gitの競合マーカーを消さないよう推奨案を変えた
- 加えた依存：なし
- 残った課題
  - 人がmacOSで、粒度ごとの見え方と位置の保存を確認する（`docs/review-for-human.md` の H3）
  - 数千シーンの作品では、クリックのたびの組み立て直しが重くなりうる（短編では問題ない）
- 次のタスク：T1-10（設定DBと変数の画面）

### 2026-10-08 T1-8 完了（人のIMEの確認を除く）

- やったこと
  - 補完（`app/src/editor/complete.ts`。`@codemirror/autocomplete` のウィンドウ）：行頭のキャラ名 → `名前「」`、`@`（全角の `＠` も）→ 命令と、続けて引数（背景名、キャラ、差分、位置、曲名、効果音、シーンID、変数）、`->` → シーンID（無いIDなら章の終わりにスタブを作る候補）、シーン見出しの ` #` の後ろ → 空いているシーンID、文中の `{se ` → 効果音。自動では出さず、変換を確定した後と、変換を使わずに打った後に開く。変換が始まったら閉じる
  - 入力補助（`typing.ts`）：括弧の補い（閉じ括弧の重ね打ち、空の括弧の Backspace）、三点リーダとダッシュの正規化、Enter で地の文の段落頭に全角空白。正規化と字下げは `project.toml` の `[editor]` で入れたときだけ（無ければ切）
  - 行IDの扱い：ソース表示でも行の分割と結合のときは仕様書9節のルールどおりに置き直す（行IDの文字を書き換える編集は妨げない）。執筆表示でコピーするときは行IDを外す。行IDに診断のある行は執筆表示でも行IDを見せる
  - 書いている最中の情報：文脈パネル（今のシーンの登場キャラと一人称・口調メモ、変数の読み書き、素材と仮素材、このファイルの問題）、ステータスバーのシーンとファイルの文字数、はみ出し（W203）の波線を入力が止まるたびに出す
  - クイックオープン（Mod-P）、定義へ移る（F12、Mod-クリック。シーンIDからシーンへ、話者名から文脈パネルのカードへ）
  - 未登録の話者（W202）を、問題の一覧からIDを入力して設定DBに登録する
  - コア：`assist` モジュール（文字数、シーンの情報、補完の材料）、`check::overflow`、`[editor]` の読み込み（`EditorSettings`）、`syntax::DIRECTIVES`、`Workspace::register_character`。Tauri：`parse_buffer` の `scene`、`scene_info`、`register_character`、開いたときと外部の変更で `assist` と `editor` を渡す
  - `docs/plan/ime-test.md` の8・9（補完と括弧の補いがある前提に）・13・17を見直し、24〜27（`@` の補完、正規化、字下げ、クイックオープン）を足した
- 決めたこと（D047）：人に聞いたもの（`[editor]` の既定とひな形、正規化と字下げのルール、文字数の数え方、W202 の登録、スタブの置き場所、執筆表示のコピーと行IDの診断、クイックオープンと定義へ移る）と、レビューの後に推奨案で決めたもの（`docs/review-for-human.md` の R1〜R6）
- 人への確認：AskUserQuestionで2回（7問。どれも推奨案）。レビューの後の判断は、人の指示で推奨案で決めた
- 実行したコマンドと結果
  - `cargo test -p scn-core`：成功（`tests/assist.rs` 5件、`register_character`、`settings/toml_editor` のスナップショット、`directive_table_matches_parser` を含む）
  - `cargo test -p scn-app`：3件成功（はみ出しが解析の結果に入り、検証の段階1からは除かれること）
  - `pnpm -C app test`：87件成功（入力補助それぞれの「変換中は動かない」テスト、行の分割と結合、コピー、文脈パネルのシーンの決め方）
  - 確認用のページ（Vite で `Editor` だけを描く。確認の後に消した）を内蔵ブラウザで開き、補完ウィンドウ、命令の後の引数の候補、`灯「」` の展開、閉じ括弧の重ね打ち、正規化と字下げ、`->` の候補、執筆表示のジャンプのラベルからシーンへ移ることを確認した
  - 受け渡しの時間（10万行、`tauri dev --release`）：今のシーンの情報なしで中央値59.0ミリ秒、ありで64.0ミリ秒（D047）
  - `scripts/check-all`：成功
- `plan-reviewer` で確認した。指摘（正規化が記法の中でも動いて `---` を打てない、確定の範囲が変換の始まりから今のカーソルまでで打っていない本文まで変わりうる、閉じ括弧ごと確定すると閉じ括弧が2つになる、行頭の Enter で全角空白だけの行ができる、補完の変換中のテストが足りない）を直した
- 加えた依存：`app/` に `@codemirror/autocomplete` 6.20（CodeMirror 公式の補完ウィンドウ。候補ウィンドウと選び方を自分で作らないため。変換中の扱いは `activateOnTyping: false` にして、こちらで開く）
- 残った課題
  - 人がmacOSで、`docs/plan/ime-test.md` の必須の項目（8・9・24〜27を含む）を確認する（`docs/review-for-human.md` の H2）
  - 補完ウィンドウの Enter と、日本語入力の予測変換の Enter・Tab が競合しないか（項目17、任意）
  - Safari では `compositionend` の後に確定の文字が流れ込むことがあり、補助が二重に動きうる（範囲を持つようにしたので起きにくい。IMEの確認で見る）
  - 設定DBの画面（T1-10）ができたら、話者名から定義へ移る先を、文脈パネルから設定DBの画面に変える
- 次のタスク：T1-9（構造グラフ）

### 2026-10-08 T1-7 完了

- やったこと
  - 執筆表示（`app/src/editor/writing.ts`）：Lezer の構文木から、見えている範囲だけ飾る。行は1行ずつのまま、ディレクティブはチップ、`@選択`・`@if` などはラベル、選択肢と条件と生コードのブロックはカード風、シーンの見出しは大きな明朝とラベル、メタ情報は日本語のラベル、本文は明朝、話者名は藍、ルビ・傍点・文中の命令・変数の埋め込みを畳む。カーソルのある行は記法をそのまま見せ、行IDはどの行でも隠す。変換中は飾りを作り直さず、ずらすだけにする
  - ソース表示：生のテキストと行番号、行IDは薄い色（これまでの表示）
  - 切り替え：Mod-/（⌘/、Ctrl+/）とエディタの上のバナーのボタン。既定のコメントの切り替えは外した。ステータスバーに今の表示を出す。ファイルごとの表示は、アプリの設定のフォルダの `view-modes.json` に覚える（Tauri の `view_modes`・`set_view_mode`）
  - 執筆表示で行IDを守る（`app/src/editor/lineid.ts`）：カーソルを行IDに入れない。分割・結合・内容を消す編集の後に、行IDを仕様書9節のルールどおりに置き直す。行IDの手前の Delete は結合にする
  - フォーカス中の選択の色を、テーマの色にした（「フェーズ1へ」から）
  - `docs/plan/ime-test.md` に執筆表示の項目（18〜22は必須、23は任意）を足した。仕様書9節に、分割の細部（字下げ、台詞の行）を書き足した
- 決めたこと（D046）：書体は同梱せずOSの書体、ファイルごとの表示はアプリの設定のフォルダ、執筆表示は1行ずつのまま飾る、執筆表示で行IDを守る（T1-8の手順2のうち執筆表示の分割と結合を前倒し）、台詞の括弧の中での改行では行IDを閉じ括弧の行に残す、内容を空にしたら行IDも消す、Mod-/ で切り替えてコメントの切り替えは外す
- 人への確認
  - AskUserQuestionで、書体（OSの書体）、表示を覚える場所（アプリの設定のフォルダ）、行IDを守る範囲（T1-7で守る）、モックへの合わせ方（1行ずつのまま飾る）、レビューの後に、台詞の括弧の中での改行（閉じ括弧の行に残す）と、空にした行の行ID（消す）。どれも推奨案に決まった
  - 人がmacOSで、執筆表示の見た目（モックに近いこと、カーソルのある行だけ記法が見えること、切り替え、ファイルごとの表示を覚えること、選択の色）を確認した（「問題ない」）
  - 人がmacOSで、`docs/plan/ime-test.md` の必須の19項目（1〜12、14、16、18〜22）を執筆表示で確認した。M1（標準の日本語入力）とM3（ATOK）とも、すべて合
- 実行したコマンドと結果
  - `pnpm -C app test`：58件成功（執筆表示7件、行IDを守る扱い16件を含む）
  - 確認用のページ（Vite で `Editor` だけを描く。確認の後に消した）を内蔵ブラウザで開き、サンプルの章で見た目を確認した。`@raw` のブロックが閉じない不具合（`RawEnd` の節が改行を含む）を見つけて直し、テストを足した。行末で打った文字が行IDの手前に入ること、Enter の後も行IDが元の行に残ること、⌘/ での切り替えも確認した
  - `scripts/check-all`：成功（Rust のテスト、lezer-scn 43件、app 58件、Biome、型検査）
- `plan-reviewer` で3回確認した。指摘（字下げの後ろで Enter を押すと行IDが消える、台詞の括弧の中で分割すると W303 になり保存で行IDが変わる、`{{`・`}}`・`｜《` の文字ごと隠れる、閉じ括弧が下の行にある行の行IDを閉じ括弧の行へ移して本文を壊す）を直した。台詞の扱いと空にした行の扱いは人に聞いた
- 加えた依存：`app/` に `@lezer/common` 1.5（構文木の型。CodeMirror を通して同じバージョンがもう入っていた）
- 残った課題
  - 執筆表示でのコピーと切り取り：隠した行IDも一緒にコピーされるので、貼り付けると行IDが重なる（E301）。行IDの診断（E301、W303、E304）は隠した範囲に付くので、執筆表示では下線が見えない（問題の一覧には出る）。コピーするときに行IDを外すか（移動の切り取りでは残すか）、診断のある行だけ行IDを見せるかを、T1-8で決める
  - ソース表示での分割と結合の行IDの扱いは、T1-8で決める（今は、同じ操作でも表示によって結果が違う）
  - ビュープラグインが変換中に作り直しを見送り、変換が終わってから作り直すところは、DOMが要るので単体テストが無い（人のIMEテストの18〜22で確認した）
  - モックのうち作っていないもの：仮素材のチップ（I403）、AI マークの欄、続いたディレクティブを1列にまとめる、診断の下線のモックどおりの形、パンくずのシーン名、カーソルのある行の文中の命令を等幅にする
  - Windows（T1-1）では、執筆表示と Ctrl+/ も確認する
  - 解析中にメインスレッドを待たせる件（T1-6）は、IMEの確認をサンプル（小さい作品）で行ったので、大きな作品での影響はまだ確認していない
- 次のタスク：T1-8（エディタ：入力補助と書いている最中の情報）

### 2026-10-08 T1-6 完了

- やったこと
  - コアに `workspace::Workspace`（開いている作品フォルダ。保存していない本文とディスクの内容を持つ）を作った。保存（行IDを付ける。まだ取り込んでいない外部の変更の上には書かずに衝突にする）、外部の変更の取り込み（読み込み直し、衝突、外部で足された・消された章、読めないファイル、設定ファイルの読み直し）、章を足す。開いているファイルのパスだけを読み書きする
  - 行IDの付与を止める `project.toml` の誤りを、本文の読み方に関わるもの（`format_version`、`[dialogue]`、`project.toml` を読めない）だけにした（`Settings::reading_errors`）。`scn fmt` も同じ。fixture `settings/toml_title/`
  - アプリ（Tauri）のコマンド：`open_project`・`create_project`（`scn new` と同じひな形）・`parse_buffer`（表示に必要なデータだけを返す）・`save_file`・`reload_file`・`keep_mine`・`add_chapter`・`recent_projects`、開発用の `dev_settings`・`dev_report`。ファイルの監視（`notify`、150ミリ秒まとめる）と `workspace-changed` の通知。最近開いたもの（`recent.json`）。CSP
  - 画面の骨格：タイトルバー、左端のバー（本文・フロー・検証。設定・変数・出力は作るまで押せない）、本文の画面（章とシーンの一覧と「＋ 章」、エディタ、競合バナー、改行の混在の通知、このファイルの問題）、フロー、検証（プロジェクト全体の診断。選ぶとその行へ移る）、ステータスバー、はじめの画面
  - エディタ：保存（Ctrl+S／Cmd+S）は1つずつ行い、保存を待つ間の編集に、付いた行IDを入れる（`replace.ts` の `savedChanges`）。変換中は保存・置き換え・表示の更新をせず、変換が終わってから行う。改行の種類が混ざった本文は多いほうにそろえて読み込み、通知する。外部の変更は違う範囲だけを置き換える（カーソルを動かさない）
  - `CLAUDE.md`（アプリのコマンドと開発用の環境変数、`scn fmt` の止まる条件）、`.claude/rules/frontend.md`・`rust.md`、仕様書9節・16節、`docs/spec/project-files.md`（`title`）を更新した
- 決めたこと（D045。D042の行IDを止める条件を改めた）：保存のときに行IDを付ける、行IDを止める条件、保存を待つ間の編集と行ID、変換中の扱い、改行の混在、外部の変更の取り込み方と衝突、読めないファイル、開いているファイルだけを読み書きすること、画面の骨格、ダイアログ、CSP、開発用の測定
- 人への確認
  - AskUserQuestionで、保存のときに行IDを付けるか（付ける）、改行の混ざった本文（通知して多いほうにそろえる）、行IDを止める `project.toml` の誤り（読み方に関わるものだけ）。どれも推奨案に決まった
  - 人がmacOSで、本番と同じCSPが効くビルド（`pnpm -C app tauri build --debug --no-bundle` の `target/debug/scn-app`）を使い、サンプルの複製で確認した：開く、編集して保存（行IDが付き、カーソルは動かない）、フローのグラフの表示、新しく作る、「＋ 章」、保存していない変更があるときの閉じる前の確認。外部の変更は、Claude Code（このセッション）が2つの章の末尾に1行ずつ足し、保存していない変更の無い章は読み込み直され、ある章には競合バナーが出て、「自分の変更を残す」の後に保存できた（ファイルの内容も確認した）。「問題無い」。確認のダイアログのボタンが Yes・No だったので、「はい」「いいえ」に直し、人が再び確認した
- 実行したコマンドと結果
  - `cargo test -p scn-core --test workspace`：14件成功（保存の前後のバイト（CRLF、BOM、全角空白、絵文字）、保存のときの行ID、外部の変更（保存していない変更がある場合と無い場合、足された・消された章、設定ファイル）、開いていないパスを拒否すること、消された章の開き直し、読めないファイル、通知の前の外部の変更と通知の途中の保存を上書きしないこと）
  - `cargo test -p scn-core --test analyze`：13件成功（`reading_errors` の範囲を含む。`settings__toml_title` のスナップショットは内容を読んで受け入れた）
  - `cargo test -p scn-app`：2件成功（深い入れ子、表示に必要なデータに命令列を含まない）
  - `pnpm -C app test`：35件成功（置き換えと、保存を待つ間の編集への行IDの入れ方、改行の混在、検証の画面のまとめ方を含む）
  - 受け渡しの時間（`SCN_MEASURE_IPC=1 SCN_DEV_PROJECT=<10万行の合成データ> pnpm -C app tauri dev --release`、Apple M4 Max）：10万行（20ファイル、3241シーン）で、コアの側（解析と表示に必要なデータのJSON）が48〜53ミリ秒、フロントで測った往復は中央値54ミリ秒（最小52、最大154。最大は1回目）。Rustをデバッグビルドにすると中央値約670ミリ秒
  - `scripts/check-all`：成功
- `plan-reviewer` で4回確認した。指摘（読み込み直しで任意のパスを読める、保存を待つ間の編集や続けての保存で書いた行IDが変わる、改行の混ざった本文が通知なしにそろう、消された章が未保存のマークと衝突に残る、変換中に一覧と検証の表示が変わる、`title` の E802 のfixtureが無い、保存が通知の前の外部の変更を上書きする、通知の途中の保存が外部の変更を上書きする、保存を待つ間に行IDのある行と結合すると行IDが2つ並ぶ）を直した。改行の混在と行IDを止める条件は人に聞いた
- 加えた依存
  - `app/src-tauri`：`notify` 8.2（ファイルの監視。Rustで定番）、`tauri-plugin-dialog` 2（Tauri公式。フォルダを選ぶ、保存の場所を選ぶ、確認）
  - `app/`：`@tauri-apps/plugin-dialog` 2.8（上のフロント側）
- 残った課題
  - Windowsでの確認（ファイルの監視、ダイアログ、CSP、`recent.json` の場所）は、T1-1かT1-13で行う
  - Tauriの同期のコマンドはメインスレッドで動くので、解析の間（10万行で約50ミリ秒。監視の取り込みはロックを持ったまま解析する）は画面を待たせる。ふつうの大きさの作品では数ミリ秒。大きな作品でIMEに影響が出るかを、T1-7のIMEの確認で見て、要れば非同期のコマンドにする
  - 保存を待つ間に行IDのある行と結合すると、後ろの行の行IDが残る（ふつうの編集で結合したときと同じ）。仕様書9節の結合の規則（先頭の行のIDを残す）は、T1-8でエディタの操作として作るときに合わせる
  - 人の確認で、行IDの文字を消して ` ^` だけにした行に、新しい行IDが付いた（` ^ ^xxxxxx`）。仕様どおり（`^` だけは行IDの候補でない）だが、執筆表示（T1-7）で行IDを隠すか守るかを決める
  - 作品フォルダのひな形の `CLAUDE.md` の `scn fmt` の説明（「`project.toml` にエラーがあれば止まる」）は、止める条件を絞った後も、安全側の説明としてそのままにした（サンプルの `CLAUDE.template.md` と同じに保つため）
  - 起動時のログの `error messaging the mach port for IMKCFRunLoopWakeUpReliable` は、macOSの入力メソッドの既知のログ（T0-7）
- 次のタスク：T1-7（エディタ：執筆表示とソース表示）

### 2026-10-08 T1-5 完了

- やったこと
  - 作品フォルダの規約を `docs/spec/project-files.md` にまとめた（`project.toml`、`variables.yaml`、素材カタログ、設定DB、企画書、文体、アイデアメモ、`ai/` と出自の記録、ツールが作るファイル）。人が確認した（D044）
  - `scn graph [project-dir] [--level scene|chapter|route] [--json]`（コアの `graph::build_graph`）。シーンごとに出る辺・エンディング・読み書きする変数、章とルートでは外へ出る辺を出す
  - `scn new <dir> [--title 作品名]`（コアの `scaffold::create_project`）。ひな形は `crates/scn-core/templates/`
  - `FORMAT.md` は、仕様書の1〜16節と作品フォルダの規約をつなげたもの（`scaffold::format_doc`）。`scn format-doc [project-dir] [--check]` で書き直す
  - `CLAUDE.md` の共通のひな形を作り、サンプルの `CLAUDE.template.md` を「共通のひな形＋この作品のルール」にした（テストで確認する）。手順は `scn check`・`scn fmt`・`scn graph` を使い、リダイレクトを使わない
  - `CLAUDE.md` のコマンドの節と資料の表、`README.md`、`.claude/rules/rust.md`、仕様書の冒頭を更新した
- 決めたこと（D044。どれも人が推奨案を選んだ）：規約の置き場所（別の文書）、`scn new <dir>`、`FORMAT.md` の作り方と `scn format-doc`、新しい作品フォルダの内容（スタブ1つと共通のひな形）、規約の内容（項目の型の名前、`promoted_to`）
- 実行したコマンドと結果
  - `cargo test -p scn-core`：成功（graph 5件を含む。サンプルの構造の一覧のスナップショット3件は、粒度ごとに内容を読んで確認した）
  - `cargo test -p scn-cli`：26件成功（`scn graph` の2件、`scn new` と `scn format-doc` の2件を含む）
  - `cargo run -p scn-cli -- graph samples/houkago --level route`：ルート 共通・灯・紬と、ルートをまたぐ辺（s012 → 灯、s013b → 紬）、エンディングと変数の読み書きを出す
  - 新しく作った作品フォルダで `scn check`：エラー0件、警告1件（スタブ `s001` の W503）、終了コード0
  - `scripts/check-all`：成功
- `plan-reviewer` で確認した。指摘（`scn new .` で作品名が空になる、`scn graph` が `@elif` の枝を `@if` と書く、`CLAUDE.md` に `scn graph` の終了コードが無い）を直した。確認が必要な点のうち、`FORMAT.md` に入らない17節への参照、`title` を読まないこと、改行が `\r\n` の `FORMAT.md` を古いとみなすこと、`cargo install` に `--locked` が無いことを直した。入れ子の辺の外側の文脈は出さない（いちばん内側だけ）と D044 に書いた
- 人への確認：AskUserQuestionで2回（規約の置き場所・コマンド・`FORMAT.md`・内容の4問、規約の内容）
- 加えた依存：なし
- 残った課題
  - 設定DBの項目の値を型と照合する検査（T1-10）
  - アプリの「新しく作る」（T1-6）は `scaffold::create_project` を使う
- 次のタスク：T1-6（アプリの骨格、開く・作る・保存、外部の変更の取り込み）

### 2026-10-08 T1-4 完了

- やったこと
  - 検証の段階1（`crates/scn-core/src/check.rs`、`check::check`）を作った。IRと索引とプロジェクトの宣言から調べ、IRの診断には入れない（D043）
    - W203 メッセージウィンドウからのはみ出し（`project.toml` の `[message_window]`）
    - W503 行き止まり、W504 開始シーンから着けないシーン、W505 どのエンディングにも着かないシーン（循環）。`start_scene` が存在しないシーンなら `project.toml` に E501
    - W605 書き込むだけの変数、W606 読まれるだけの変数（`persistent` は除く）
    - W701・W702 企画書（`concept.md` の `endings`）と本文のエンディングの食い違い、W703 回収の無い伏線（型 `foreshadow` の `payoff`）
  - W406 行頭の全角記号（`＠`・`－＞`・`ー＞`・`＞`・`＃＃`）の地の文を、構文解析で出すようにした（「フェーズ1へ」から）
  - 読み込みに足したもの：`[message_window]`、`start_scene` の位置、変数の `scope` と宣言の位置、企画書のエンディング、エントリのキーの位置
  - `scn check [project-dir] [--json]` を作った。診断に行IDを添える。CLIのコマンドを64MBのスタックのスレッドで実行するようにした（T0-7の残り）
  - fixture：`crates/scn-core/tests/fixtures/check/` に14のプロジェクトと、構文系の `fullwidth_symbol_line.scn`。README に節を足した
  - サンプルの「意図して残している診断」を、出るようになったものに合わせた（W203・W503・W605×2・W701。W605 の理由は人が確認した）
  - 仕様書の7節・16節、`CLAUDE.md`、`.claude/rules/rust.md` を更新した
- 決めたこと（D043。どれも人が推奨案を選んだ）：はみ出しの数え方（各ページの最初と最後の空の行は数えない）、W504・W505 を足すこと（呼び出しを挟んだ循環は呼ぶ側に出し、ジャンプを挟んで `@戻る` に着く呼ばれる側には出さない）、W606 から `persistent` を除くこと、伏線の見分け方（型ID `foreshadow`）、W406 を足すこと（台詞候補の行には出さない）、サンプルの W605 の理由
- 実行したコマンドと結果
  - `cargo test -p scn-core`：成功（ライブラリ25件、analyze 12件、check 4件、index 2件、line_id 8件、parse 8件、robustness 3件）。スナップショットは、検証の15件と W406 の1件が新しく、既にあるものは変わらなかった
  - `cargo test -p scn-cli`：22件成功（`scn check` の4件：サンプル、JSONと今のフォルダ、エラーのあるプロジェクト、入れ子の深い本文）
  - `PROPTEST_CASES=20000 cargo test -p scn-core --release --test robustness`：成功（索引と検証の段階1も、でたらめな入力でパニックしない）
  - `cargo run -p scn-cli -- check samples/houkago`：エラー0件、警告5件（W203 `^k3ff`、W503 `s014`、W701 `true_end`、W605 ×2）、情報7件（I302 ×5、I403 ×2）。終了コード0
  - `scripts/check-all`：成功
- `plan-reviewer` で確認した。指摘（`scn check` の出力にかかる時間が、診断の数とファイルの大きさの積で増える。4万行・I302 が4万件で10秒かかったのを、0.4秒にした。W701 の位置が企画書の別の文字列を指すことがある。シーンが無いと `start_scene` の E501 が出ない）を直した。確認が必要な点（`{p}` の隣の改行の数え方、呼び出しを挟んだ循環、台詞候補の行の W406）は人に聞いて決めた
- 人への確認：AskUserQuestionで5回（はみ出し・つながり・変数・伏線の4問、全角記号、サンプルの W605 の理由、レビューで見つかった3問と2問）
- 加えた依存：なし
- 残った課題
  - エディタでの段階1の診断の見せ方（はみ出しの波線など）はT1-8。W406 の直す提案もT1-8
  - `samples/houkago/CLAUDE.template.md` を `scn check` を使う手順に書き直す（T1-5）
  - `scn ir` の整形したJSONが、入れ子の深い本文で大きくなる（「フェーズ2へ」）
- 次のタスク：T1-5（`scn graph` と作品フォルダの用意）

### 2026-10-07 T1-3 完了

- やったこと
  - 設定ファイル（`project.toml`、`variables.yaml`、`assets/catalog.yaml`、設定DB）の誤りを、読み込みのエラーで止めずに診断にした（D042）。E801 読めない（構文の誤り、UTF-8でない）、E802 項目の形が不正、E803 対応していない `format_version`、W804 型定義の無いエントリのフォルダ。読めた部分で解析を続ける。本文のファイルがUTF-8でなければ E801 で読み飛ばす。`project.toml` の無いフォルダだけは、今までどおり読み込みのエラー
  - `variables.yaml` を丸ごと読めないときは W602 を出さない
  - 設定DBを、型定義とエントリの一般の形で読むようにした（`Project::bible`）。キャラクターは型定義の `builtin: character` で見分け、そういう型が無ければフォルダ名 `character` を使う
  - 読み込みの診断を、IRの診断の先頭に並べた。`scn parse` は、そのファイルの診断に加えて設定ファイルの診断も出す。終了コード2は、使い方の誤り、`project.toml` の無いフォルダ、ファイルの入出力の誤りだけになった
  - 索引（`crates/scn-core/src/index.rs`、`build_index`）を、IRとプロジェクトの宣言から作った。シーン、キャラクターの出現、変数の読み書き、素材の使用、行ID。仕様書17節に形を書いた（`index_version` 1）。人がサンプルの索引を確認した
  - fixture：`crates/scn-core/tests/fixtures/settings/` に19のプロジェクト（正常系2、E801〜W804 の各場合）。README に節を足した
  - `project.toml` にエラーがあるときは、`scn fmt` は何も書かずに終了コード2で終える（台詞の括弧が既定に戻り、間違った行に行IDを付けるため）。空の `[dialogue.brackets]` は既定の「」を使う
  - ベンチマークに10万行（20ファイル、3241シーン）を足した
  - 仕様書（14節・16節・17節）、`CLAUDE.md`、`CLAUDE.template.md`、`.claude/rules/rust.md`、用語集（索引）、計画書（T1-6に、渡すものを絞る手順と完了条件）を更新した
- 性能の測定（2026-10-07、Apple M4 Max、リリースビルド、`cargo bench -p scn-core --bench analyze`）
  - 1万行（1ファイル、324シーン）：構文解析 2.35ミリ秒、解析全体 3.96ミリ秒
  - 10万行（20ファイル、3241シーン）：解析全体 47.7ミリ秒、索引 8.6ミリ秒、IRのJSONへの直列化 9.9ミリ秒。IRのJSONは 10,757,349 バイト
  - フロントでの読み込み：Node 24（V8）で、このJSONの `JSON.parse` が 31ミリ秒（中央値）。診断・シーンの一覧・辺だけにすると約1MBで 2ミリ秒
  - Tauriのプロセス間の受け渡しは測っていない（T1-6でアプリを動かして測る）
  - 判断（人が選んだ。D042）：ファイル単位の差分更新は作らない。時間の多くはJSONの大きさとフロントでの読み込みで、差分更新では減らないため。代わりに、入力のたびに渡すものを表示に必要なデータに絞る（T1-6）
- 決めたこと（D042。どれも人が推奨案を選んだ）：診断コードの切り方、W602 を出さないこと、性能の判断、索引の形、`project.toml` にエラーがあるときの `scn fmt`（終了コード2）、空の `[dialogue.brackets]`
- 実行したコマンドと結果
  - `cargo test -p scn-core`：成功（ライブラリ23件、analyze 12件、index 2件、line_id 8件、parse 8件、robustness 3件）。スナップショットは、設定ファイルの19件と索引の1件が新しく、既にあるものは変わらなかった（読み込みを書き直しても、サンプルとfixtureの結果は同じ）
  - `cargo test -p scn-cli`：18件成功（壊れた設定ファイルの診断と終了コード、`parse` での設定ファイルの診断の位置とパス、ほかの章の診断を出さないこと、`project.toml` のエラーでの `fmt` の停止）
  - `PROPTEST_CASES=20000 cargo test -p scn-core --release --test robustness`：成功
  - `cargo bench -p scn-core --bench analyze`：上のとおり
  - `scripts/check-all`：成功
- `plan-reviewer` で確認した。指摘（`project.toml` が壊れていると `scn fmt` が間違った行に行IDを付ける、`scn parse` がほかの章の E801 も出す、形の誤りを E802 を出さずに捨てる箇所、W602 を抑える条件の書き方が14節と16節で違う、括弧の検査などのテストが抜けている）を直した。確認が必要な点（空の `[dialogue.brackets]`、フロントマターの値の型、パスが絶対パスになる場合、Tauriの受け渡しの測定をT1-6へ送ったこと）は、人に聞くか、直して D042 に書いた
- 人への確認：AskUserQuestionで3回（診断コード・W602・性能の3問、索引の内容、`fmt` の停止と空の括弧の2問）
- 加えた依存：なし
- 残った課題
  - 設定DBのエントリの項目の値を、型定義に照らして確認する（T1-10）
  - アプリへ渡すものを絞り、受け渡しの時間を測る（T1-6）
  - アプリは、設定ファイルの診断をステータスバーの件数に数えるが、一覧には出さない（検証の画面はT1-6）
- 次のタスク：T1-4（検証の段階1と `scn check`）

### 2026-10-07 T1-2 完了

- やったこと
  - 閉じ括弧の後ろがインライン命令と空白だけの行（`灯「またね」{p}`）を台詞にした（D041）。コア（`Text::is_commands_only`、`Dialogue::has_trailing_text`、sema、IRで命令を台詞の本文の末尾に付ける）、Lezer文法（`isCommandsOnly`）、仕様書6節、fixture（`ok_dialogue_commands_after_close.scn`、`dialogue_unknown_command_after_close.scn`、既存2件に追記）。サンプルの chapter02 の1行に使用例（`{w 1}`）を足した
  - 行IDの付与をコアに作った（`crates/scn-core/src/line_id.rs`：`assign_line_ids`、`LineIdGenerator`）。I302 の出る行の末尾に ` ^` と6文字のIDを足すだけで、ほかのバイトは変えない。既存のIDと重ねない。乱数はSplitMix64を自前で持つ（依存を足していない）
  - 本文を書き換えるコアの関数 `write_source` を作った（一時ファイルに書いてディスクへ書き出してから置き換える。読み取り専用は拒む。シンボリックリンクはリンク先を書き換える）。T1-6の保存でも使う
  - `scn fmt <project-dir> [--check] [--json]` を作った。付けた行を `ファイル:行:列 ^ID` で出す。`--check` は書き換えずに、付ける行があれば終了コード1。本文のエラーでは止めない
  - 仕様書の5節（IDの無い見出しに `scn fmt` はIDを付けない）と9節（付ける行と場所）を補った
  - `samples/houkago/CLAUDE.template.md` に、`scn fmt` で行IDを付けて、外部のAIエージェントが自分の書いた行の出自を `ai/provenance.jsonl` に書き足す手順を書いた
  - `CLAUDE.md` のコマンドの節に `scn fmt`、`.claude/rules/rust.md` のモジュールの表に `line_id` を足した
- 決めたこと（D041。どれも人が推奨案を選んだ）
  - 閉じ括弧の後ろがインライン命令と空白だけなら台詞。変数の埋め込み・ルビ・傍点・知らない命令は文とみなし、地の文
  - `scn fmt` は I302 の出る行すべて（`ai-draft` のシーンの行も）に付ける
  - 外部のAIエージェントの出自は、エージェントが `scn fmt` の出力を見て自分で書き足す（`task` は `external:<エージェント名>`）。自動で書く仕組みはフェーズ3
  - IDの無いシーン見出しに `scn fmt` はIDを付けない。シーンIDは人かエージェントが付け、エディタの補助はT1-8で決める
  - サンプルに使用例を1つ入れる
- 実行したコマンドと結果
  - `cargo test -p scn-core`：成功（ライブラリ23件、analyze 8件、line_id 8件、parse 8件、robustness 3件）。スナップショットの更新は、差分を読んで確認してから受け入れた（台詞の末尾の命令、fixtureの名前と本文、サンプルの `{w 1}` による位置のずれ）
  - `cargo test -p scn-cli`：15件成功（`scn fmt` の6件を含む）
  - `PROPTEST_CASES=20000 cargo test -p scn-core --release --test robustness`：成功。でたらめな入力で、付けた位置が I302 と一致する、足した部分のほかのバイトが変わらない、付けた後に I302 が残らない、ほかの診断が変わらない、2回目は何も変えない、を確認している
  - `pnpm -C packages/lezer-scn test`：43件成功（サンプルの行の種類の期待値は、chapter02 の1行の文面だけが変わった）
  - サンプルのコピーに `scn fmt`：I302 の5行（chapter01 の105・106・108行、chapter02 の22・23行）にだけ付き、`diff -r` でほかの違いは無かった。2回目は何もしない
  - `scripts/check-all`：成功（Rustのテスト66件、lezer-scn 43件、app 17件、Biomeの指摘0件、clippyの警告0件）
- `plan-reviewer` で確認した。指摘（途中のファイルで書き込みに失敗すると、書き終えたファイルの行IDが出力されない。作品フォルダの手順で、書き始める前の `scn fmt` が本文を書いた後に来ていた）を直した。確認が必要な点（読み取り専用・シンボリックリンク・ディスクへの書き出し、付与のfixtureをファイルにすること、サンプルの使用例、出自の記録の形をどこに書くか、シーンIDの付与、出力のパス、`markup` という名前が用語集と合わない）は、人に聞くか、直した。出自の記録の形は、T1-5の手順2に足した
- 加えた依存：なし
- 人への確認：AskUserQuestionで2回（記法だけの台詞・付ける行・出自の記録の3問、シーンIDとサンプルの2問）。どれも推奨案に決まった
- 残った課題
  - 出自の記録（`ai/provenance.jsonl`）の形と `task` の書き方を、作品フォルダの規約の文書にまとめる（T1-5）
  - エディタでの行IDの付与（保存のとき、T1-6）と、行の分割と結合（T1-8）
- 次のタスク：T1-3（索引、設定ファイルの診断、性能の測定）

### 2026-10-07 T0-9 完了（フェーズ0のゲート判定とフェーズ1の計画）

- ゲート判定：条件付きで通過（人の判断。D040）
  - ゲート1（`samples/houkago/` を解析でき、分岐を含むIRが出る。意図して残した診断以外のエラーが無い）：満たした
    - `cargo run -p scn-cli -- ir samples/houkago`：終了コード0。IRは `ir_version` 1、シーン13、辺12。命令に選択肢（`choice`）2、条件分岐（`if`）2、ジャンプ（`jump`）12、エンディング（`ending`）3を含む
    - 診断はエラー0件、警告0件、情報7件。I302が5件（`s013b` の3行、`s021` の2行）、I403が2件（`s011` の `@SE チャイム`、`s040` の `@背景 駅/夕方`）で、`samples/houkago/README.md` の「意図して残している診断」と一致する
    - `cargo run -p scn-cli -- parse` を3章それぞれに実行：どれも終了コード0、エラー0件、警告0件（情報は上と同じ）
  - ゲート2（WindowsとmacOSで、`docs/plan/ime-test.md` の必須項目がすべて合格する）：macOSだけ満たした
    - macOS 26.7：標準の日本語入力（M1）とATOK（M3）で、必須14項目がすべて合（T0-8）
    - Windows（W1、W2）：確認していない（人の判断で飛ばした）
  - 判定：Windowsでの確認3件をフェーズ1のT1-1にして、フェーズ1へ進む。コアとCLIのタスクはOSの差を受けにくく、日本語入力に触れるのはエディタのタスク（T1-7、T1-8）なので、その前に確認すれば手戻りが小さい
- フェーズ1の計画：`docs/plan/phase1.md` の草案を作り、人が確認して確定した
  - タスクはT1-1〜T1-13。形はフェーズ0の計画書にそろえた（目的、手順、完了条件、やらないこと）
  - ゲート（フェーズ2へ進む条件）：分岐のある短編1本（目安：シーン10以上、選択肢2つ以上、エンディング2つ以上）を、このツールとClaude Codeだけで書き切る。WindowsとmacOSで、IMEテストの必須項目（フェーズ1で足す項目を含む）がすべて合格する
  - 人が決めた線引き（D040）：差分更新は測ってから決める、外部の変更の取り込みは読み込み直しと選択まで（マージの画面はフェーズ2）、フロー図からの編集はフェーズ2。`docs/design.md` で段階1寄りのプレーンテキストの出力、台本のExcel形式、変数と型定義のフォームでの編集、ルートの文字数と推定プレイ時間、`story/` のサブディレクトリもフェーズ2
  - 「フェーズ1へ」の7件と、T0-7で「フェーズ1で決める」とした事柄の割り当て：
    - 全角記号の誤入力の診断 → T1-4（足すかを人に確認）
    - 未登録の話者の登録 → T1-8、T1-10
    - 外部のAIエージェントが書いた行の出自の記録 → T1-2
    - 設定ファイルの誤りを診断にする → T1-3
    - `story/` のサブディレクトリ → フェーズ2（やらないこと）
    - キャラクターを `builtin: character` で見分ける → T1-3
    - フォーカス中の選択の色 → T1-7
    - 保存とファイル監視 → T1-6、配置の保存（`layout.json`）→ T1-9、CSP → T1-6、書体の同梱 → T1-7、CLIの解析を大きなスタックのスレッドで行う → T1-4、`scn` とアプリの配布 → やらないこと（T1-13ではリリースビルドを手元で作って使う）
- フェーズの記述の更新
  - `CLAUDE.md`：現在のフェーズを1にし、計画を `docs/plan/phase1.md` にした。リポジトリ構成の「T0-xで作る」を消した
  - `.claude/rules/rust.md`：差分更新は測ってから決める（D040）
  - `.claude/rules/frontend.md`：フロー図の座標の保存はT1-9
  - `README.md`：フェーズ1を進めていること、始め方、計画書と仕様書の行
  - この文書：「現在の状態」をフェーズ1にし、フェーズ0の別途対応3件をT1-1にまとめた。「フェーズ2へ」の節を足した
- 実行したコマンドと結果
  - `cargo run -p scn-cli -- ir samples/houkago`、`cargo run -p scn-cli -- parse samples/houkago/story/<章>.scn`（3章）：上のとおり
  - `scripts/check-all`：成功
  - `plan-reviewer` で確認した。ゲート判定の数は、レビューでの実行結果と一致した。計画書の指摘（T1-2の完了条件が人の判断を先取りしていた、T1-7〜T1-12の独立の書き方、W503の定義が仕様書と違った、T1-13にWindowsでの画面の確認が無かった、README の始め方の古い手順、別途対応への古い参照）を直した。確認が必要な点（フェーズ2へ回したもの、出自の記録の範囲、終了コードの説明の更新、T1-4の完了条件、T1-1の図、手順にある確認の完了条件、Windowsでの `scn` の確認）は、人に聞くか、計画書に足した
- 人への確認：AskUserQuestionで2回（ゲート判定と計画の線引きの4問。フェーズ2へ回すものと草案の確定の2問）。どれも推奨案に決まった
- 残った課題
  - Windowsでの確認（T1-1）
  - `灯「またね」{p}` の扱い（T1-2）
- 次のタスク：T1-2（仕様の積み残しと行IDの付与）

### 2026-10-07 T0-8 完了（Windowsでのテストを除く）

- やったこと
  - `docs/plan/ime-test.md` の表を、具体的な操作に書き直した手順を用意し、人がmacOSでIMEテストを行った
  - 結果を `docs/plan/ime-test.md` に記入した。ATOKを普段使っているので、環境に M3（macOS・ATOK）を足した
  - 表の項目の外で見つかった問題（1行の中の選択の色が見えない）を直し、見た目の設定が戻らないようにテストを足した
- テストの環境と結果（2026-10-07）
  - macOS 26.7（25G229）
  - M1：標準の日本語入力（JapaneseIM 6.3）。必須14項目がすべて合
  - M3：ATOK 36（36.0.1）。必須14項目がすべて合
  - M2（Google日本語入力）は使っていないので対象外。任意の項目（13、15、17）は個別には記録していない（15はエディタに検索が無いので対象外）
  - W1・W2（Windows）は、人の判断で飛ばした（別途対応）
- 不合格だった項目と対処
  - 表の必須項目に不合格は無かった
  - 表の項目の外：1行の中を Shift+← で選択すると、選択の色が見えなかった（選択はされていて、コピーして貼り付けはできた。Shift+↑ は見えた）
    - 原因：エディタの今の行（`.cm-activeLine`）の背景を不透明にしていた。CodeMirrorの drawSelection は、選択の色を本文の後ろの層に描くので、1行の中の選択が今の行の背景に隠れた。複数行の選択は、今の行以外の部分が見えていた
    - 対処：今の行の背景を透けさせた（`app/src/editor/state.ts`、`color-mix` で60%）。人が直ったことを確認した。背景が不透明に戻らないことを確認するテストを `app/test/editor.test.ts` に足した
- 実行したコマンドと結果
  - `pnpm -C app tauri dev`：人のテストのために起動した（直した後に起動し直した）
  - `pnpm -C app test`：17件成功
  - `scripts/check-all`：成功
- T0-7で「T0-8で気にかける」とした起動のログ（`IMKCFRunLoopWakeUpReliable`）：テストのために起動したときも出ていたが、必須項目はすべて合で、影響は見られなかった。これで閉じる
- 人への確認：AskUserQuestionで2回（結果と、使っている日本語入力。直した後の選択の表示と、ATOKの結果）
- 残った課題
  - Windowsでのテスト（別途対応）。T0-7のWindowsでの起動の確認と一緒に行うとよい
  - 任意の項目（再変換、予測変換）は記録していない。フェーズ1でエディタの機能（検索、補完など）を足すときに、表を見直す
- 次のタスク：T0-9（ゲート判定とフェーズ1の計画）

### 2026-10-07 T0-7 完了（Windowsでの起動の確認を除く）

- やったこと
  - `app/` に、Tauri 2（2.12）・React 19・Vite 8・TypeScript の構成を作った。Tauri公式のひな形（create-tauri-app の react-ts）を元にし、使わないプラグインを外した。`app/src-tauri`（パッケージ名 `scn-app`）をCargoのワークスペースに加えた
  - Tauriのコマンド：`open_project(path)`（本文・台詞の括弧・IR）、`parse_buffer(file, text)`（保存していない本文で全体を解析し直し、IRを返す）、`dev_project_path()`（デバッグビルドでだけ `samples/houkago` を返す。起動時に開く）
  - 画面：左にシーンの一覧（IRから）、中央にCodeMirrorのエディタ（`lezer-scn` のハイライト、診断の下線）、右にxyflowのシーンのグラフ（開始シーンからの深さで並べる自動配置）、下にステータスバー（診断の件数）
  - 日本語入力：補完と括弧の自動補完を入れない。入力が止まって200ミリ秒たち、変換中でないときだけ解析を依頼する。変換中に届いた結果は、変換が終わってから診断・グラフ・一覧に反映し、本文が変わっていれば診断は捨てる
  - 本文を通知なしに変えない：Enter で全角空白を消さない。改行が `\r\n` の本文はそのまま保つ（貼り付けた文字列の改行もそろえる）
  - 解析とJSONへの直列化は、スタックを64MBにした専用のスレッドで行う（深い入れ子でアプリが落ちないように。スタックが1MBの呼び出し元から `@if` 1000段を通すテストを足した）
  - 位置の変換 `PositionMap`（`app/src/core/position.ts`。`\r\n` はエディタと同じく1つに数える）と、全角文字・サロゲートペア・BOM・CRLF を含むテスト。エディタの状態のテスト（Enter、CRLF）、グラフの配置のテスト
  - デザイントークンをCSS変数にした（`app/src/styles/tokens.css`）
  - `CLAUDE.md` のコマンドの節に、アプリの起動・テスト・ビルドを足した
- 人への確認
  - AskUserQuestionで4回（macOSでの確認、レビューの後に2問：アプリの識別子は `io.github.zredjet.scnstudio`、Windowsでの確認は別途対応にしてT0-7を閉じる、直した後の再確認）。どれも推奨案に決まった
  - レビューの指摘を直した後に、人がmacOSで再び起動し、同じ2点を確認した（「問題ない」）。起動のログに出る `error messaging the mach port for IMKCFRunLoopWakeUpReliable` は、macOSの入力メソッドがWebViewで出す既知のログで、動作には影響しない。T0-8で気にかける
  - 人がmacOSで `pnpm -C app tauri dev` を起動し、サンプルを開けることと、編集すると入力が止まってから診断（下線）とグラフが更新されることを確認した（「両方とも問題ない」）
  - Windowsでの確認は、別途対応にした（「現在の状態」に書いた）
- 実行したコマンドと結果
  - `pnpm -C app tauri dev`：macOSで起動し、サンプルが開いた（ログにエラー無し）
  - `pnpm -C app test`：16件成功（位置の変換8件、エディタの状態5件、グラフの配置3件）
  - `cargo test -p scn-app`：1件成功（深い入れ子）
  - `pnpm -C app build`：成功（Viteの「500kBを超えるかたまりがある」という案内が出る。手元で読むデスクトップアプリなので、分割はしていない）
  - `cargo clippy -p scn-app --all-targets -- -D warnings`：警告0件
  - `scripts/check-all`：成功（Rustのテスト49件、lezer-scn 41件、app 16件、Biomeの指摘0件）
  - `plan-reviewer` で3回確認した。2回目の指摘（CRLF の本文に LF の文字列を貼り付けると行の中に `\n` が入る、IRの直列化がメインスレッドで行われ Windows で深い入れ子のまま落ちる）も直した。1回目の指摘（Enter で全角空白が消える、200ミリ秒以内にファイルを切り替えると最後の編集が失われる、同じパスのファイルを持つ別のプロジェクトを開くと前の本文が残る、CRLF のファイルで診断と移動位置がずれる）を直した。確認が必要な点（Windowsでのスタックの大きさ、変換中のグラフの更新、知らないパスの `parse_buffer`、アプリの識別子、Windowsでの確認）は、人に聞くか、直して D039 に書いた
- 決めたこと（D039）：ひな形の扱い、コマンドの形と同期で動かすこと、エディタの日本語入力の扱い、位置の変換をまとめる場所、配置のライブラリを使わない簡単な配置、デザイントークン、テストに `node --test` を使うこと
- 加えた依存
  - `app/`：`react`・`react-dom`、`@tauri-apps/api`、`@xyflow/react`、`@codemirror/view`・`state`・`language`・`lint`・`commands`（D002・D003、計画書のとおり）。開発用に `@tauri-apps/cli`、`vite`・`@vitejs/plugin-react`、`typescript`、`@types/react`・`@types/react-dom`・`@types/node`
  - `app/src-tauri`：`tauri`・`tauri-build`（2系）、`serde`
  - 配置のライブラリ（dagre など）は入れていない
- 残った課題
  - Windowsでの起動の確認（別途対応）
  - フェーズ1で決めること：保存、ファイル監視、配置の保存（`layout.json`）、CSP、書体の同梱、`scn` とアプリの配布
  - `pnpm -C app tauri dev` は、Rustのソースや文法が変わると作り直して起動し直す（開発用の動き）
  - CLI（`scn`）は、メインスレッドで解析する。Windowsのメインスレッドのスタックは1MBで、レビューの測定では `@if` の入れ子が200段ほどであふれる（macOSの8MBでは1200段まで成功）。実際の作品では起きにくいので、アプリと同じ大きなスタックのスレッドにするかを、フェーズ1かWindowsでの確認のときに決める
- 次のタスク：T0-8（IMEテスト。人が `docs/plan/ime-test.md` に沿って2OSでテストし、結果を記入する）

### 2026-10-07 T0-6 完了

- やったこと
  - `packages/lezer-scn` を作った。ハイライト用のLezer文法（`src/scn.grammar`）、外部の字句解析（`src/tokens.ts`）、ハイライトのタグ（`src/highlight.ts`）、CodeMirror 6の言語サポート（`src/index.ts`：`scn({ brackets })`、`scnLanguage`、`scnHighlightStyle`、`scnSyntaxHighlighting`、`configureParser`）
    - 行の種類（章見出し、シーン見出し、メタ情報、コメント、ディレクティブ、`@raw` のブロック、選択肢、ジャンプ、台詞、地の文、行IDだけの行）、行ID、文中の記法（ルビの親文字と読み、傍点、インライン命令、変数の埋め込み、エスケープ）、ディレクティブの名前と引数、式の字句（変数名、数、文字列、真偽、演算子）を見分ける
    - メタ情報、`@raw` の内容、複数行の台詞（途中のコメントを含む）だけを文法の状態で行をまたいで持つ。`@選択`・`@if` の対応は取らないので、閉じていないブロックがあっても次の行から正しい状態に戻る
    - 台詞の括弧の対応は記法より先に生の文字で取る。閉じ括弧の後ろに文が続く台詞候補（`彼は「行こう」と言った。`）は、先読みして地の文に見せる
    - 色は画面モックに合わせ、デザイントークンのCSS変数で書いた（引数・値・式・見出しのタイトルは本文の色）
  - テスト41件（`node --test`）：サンプル3章の全行の行の種類（期待値 `test/expected/*.txt`）と括弧の設定、閉じていないブロック・台詞・入れ子の括弧・メタ情報・文中の記法・閉じ括弧の後ろの文など23件と、でたらめな行の組み合わせ2000件（エラーにならず、空行の後の見出しが見出しになる）、字句の切り出し、ハイライトのタグ、画面モックの色との対応、括弧の設定、差分の再解析（決めた編集7件とでたらめな編集300件で、全体の解析と同じ結果）
  - `CLAUDE.md` のコマンドの節に、`pnpm -C packages/lezer-scn test`・`build` と、期待値の作り直し方を足した
- 実行したコマンドと結果
  - `pnpm -C packages/lezer-scn test`：41件成功、失敗0件
  - `pnpm -C packages/lezer-scn typecheck`：成功（TypeScript 7、strict）
  - 生成物（`src/parser.ts`）を消した状態から `pnpm lint`・`pnpm typecheck`・`pnpm test` を走らせ、成功することを確認した
  - `scripts/check-all`：成功（Rustのテスト48件、Biomeの指摘0件、lezer-scn のテスト41件）
  - `git diff --check` と、ステージした後の `git diff --cached --check`：指摘なし（期待値のファイルの行末に空白を残さない）
  - `plan-reviewer` で確認した。指摘（台詞の中の記法が閉じ括弧をまたいで後続の行が台詞の続きになる、引数とメタ情報の値がAIの色になる、メタ情報の中の行IDだけの行）を直した。確認が必要な点は人に聞いて反映した
  - サンプル3章の行の種類の期待値は、全行を読んで、仕様書とRustのコアのスナップショットに照らして確認した。構文木のエラーは0件
- 人への確認：AskUserQuestionで1回（2問）。どちらも推奨案に決まった（閉じ括弧の後ろに文が続く行は地の文に見せる、まれな入力での違い3つは許した違いとして記録）
- 決めたこと（D038）：外部の字句解析で行の種類を決める作り、行をまたいで持つものの範囲、括弧の対応の取り方、コアと違う見え方を許容する箇所、括弧の渡し方、字句の名前と色、生成物をコミットしないこと、テストに `node --test` を使うこと
- 加えた依存（`packages/lezer-scn`）
  - `@lezer/lr`・`@lezer/common`・`@lezer/highlight`：Lezerの構文解析とハイライト（計画書のとおり）
  - `@codemirror/language`・`@codemirror/state`：CodeMirror 6の言語サポート（D003、計画書のとおり）
  - 開発用：`@lezer/generator`（文法から構文解析器を作る。計画書のとおり）、`typescript`（型検査）、`@types/node`（テストの型。Node 24 に合わせて24系）
- 残った課題
  - コアと違う見え方を許容した箇所（D038）。エディタでは、コアの診断を重ねて見せる（T0-7以降）
  - 閉じ括弧の後ろが記法だけの台詞（`灯「またね」{p}`）の扱いは、人の判断待ち（「現在の状態」に書いた）
  - T0-7への申し送り：アプリの起動やビルドの前に `pnpm -C packages/lezer-scn build` が要る。プロジェクトの `[dialogue.brackets]` をコアから受け取って `scn({ brackets })` に渡す。色はCSS変数（`--accent`、`--line-number`、`--text-2`、`--ai-text`、`--warn`）を前提にしている
- 次のタスク：T0-7

### 2026-10-07 T0-5 完了

- やったこと
  - 開発用CLI `scn`（`crates/scn-cli`、clap）を作った
    - `scn parse <file.scn> [--json]`：上のディレクトリに `project.toml` があればプロジェクト全体で解析してそのファイルの診断だけを、無ければ構文解析の診断を、`ファイル:行:列 コード メッセージ` の形（`--json` ならJSON）で出す。件数のまとめは標準エラーに出す
    - `scn ir <project-dir>`：プロジェクト全体のIRを、整形したJSONで標準出力に出す
    - 終了コード：成功が0、エラー（E）の診断があれば1、使い方や入出力の誤り（設定ファイルが読めない場合も含む）は2
  - 行と列の計算（`LineIndex`）を `scn-core` に移し、CLIと scn-core のテストで同じものを使うようにした（列は文字の数、先頭のBOMは数えない）
  - CLIの端から端までのテスト9件（`crates/scn-cli/tests/cli.rs`、assert_cmd）：サンプルの `ir`、エラーのあるプロジェクトの `ir`（終了コード1）、サンプルの章の `parse`（その章の診断だけ）、構文系のfixture 58件すべての `parse --json`（診断のコードと終了コード）、行と列、警告だけなら0、プロジェクトの中での意味解析（設定DB・別のファイル・括弧の設定）、使い方と入出力の誤り（終了コード2）、出力先のパイプが閉じても終了コードが診断に従うこと
  - `CLAUDE.md` のコマンドの節（`parse`・`ir`・CLIのテスト・`cargo install --path crates/scn-cli`）と、`samples/houkago/CLAUDE.template.md` の検証の手順（`scn` の入れ方、ファイルごとの `scn parse`、最後に `scn ir . > /dev/null` で作品全体、終了コード0・1・2）を、実際のコマンドに合わせた
- 実行したコマンドと結果
  - `cargo run -p scn-cli -- ir samples/houkago`：JSONを出し、終了コード0
  - `cargo run -p scn-cli -- parse crates/scn-core/tests/fixtures/if_unclosed.scn`：`…:3:1 E103 @if が @end で閉じていません` を出し、終了コード1
  - `cargo install --path crates/scn-cli --root <一時フォルダ>` で入れた `scn` を使い、サンプルのフォルダの中で `CLAUDE.template.md` に書いた `scn parse story/chapter03.scn` と `scn ir . > /dev/null` が動き、終了コード0になることを確認した（人の環境の `~/.cargo/bin` には入れていない）。ビルドした `target/debug/scn` でも `parse`（`--json` も）と `ir .` を確認した
  - `cargo test --workspace`：48件成功（scn-cli 9件、scn-core 39件）
  - `cargo clippy --workspace --all-targets -- -D warnings`：警告0件
  - `scripts/check-all`：成功（CLIのテストも `cargo test --workspace` に含まれる）
  - `git diff --check`：指摘なし
  - `plan-reviewer` で2回確認した。1回目の指摘（出力先のパイプが閉じると、エラーがあっても終了コード0になる）を直し、直す前の動きでは新しいテストが失敗することも確認した。確認が必要な点（`scn` の入れ方、作品全体の確認の手順）は人に聞いて反映した
- 人への確認：AskUserQuestionで1回（2問）。どちらも推奨案に決まった
- 決めたこと（D037）：プロジェクトの見つけ方、`story/*.scn` でないファイルもプロジェクトの本文に加えて解析すること、出力の形（引数のとおりのパス、`行:列`、JSONの形）、終了コードの細部（設定ファイルの誤りは `parse` でも2、パイプが閉じたらエラーを出さずに書き込みをやめ、終了コードは診断に従う）、`scn` の入れ方（`cargo install --path crates/scn-cli`）、作品フォルダの手順に作品全体の確認を入れること
- 加えた依存
  - `clap`（`derive`）：引数の解析（計画書のとおり）
  - `serde`・`serde_json`：診断とIRをJSONで出す（scn-core と同じもの）
  - `assert_cmd`（開発用）：端から端までのテスト（計画書のとおり）
- 残った課題
  - `scn parse` はそのファイルの診断だけを出すので、別のファイルに出るエラーは `scn ir .` の終了コードで確認する（作品フォルダの手順に書いた）。プロジェクト全体の検証は、フェーズ1の `scn check` で扱う
  - 配布（`cargo install` 以外の入れ方、Windowsでの確認）はフェーズ1で決める
- 次のタスク：T0-6（T0-7 は T0-4 と T0-6 の後）

### 2026-10-07 T0-4 完了

- やったこと
  - `scn-core` に、プロジェクトの読み込み（`project`）、意味解析（`sema`）、IR（`ir`）を作った。入口は `load_project(dir)` と `analyze(&project)`（IRを返す。診断はIRの `diagnostics` に入る）
    - `project`：`project.toml`（`format_version`、`start_scene`、`[dialogue.brackets]` の検証）、設定DB（型とエントリが読めることを確認し、キャラクターのID・名前・呼び名を取る）、`variables.yaml`、`assets/catalog.yaml`、`story/*.scn`。誤りはパスつきの `ProjectError` で止める
    - `sema`：話者の解決（ID、名前、呼び名の順。同じ段で2人以上ならあいまい）、変数の名前空間の正規化、型の検査、ジャンプ先、シーンIDと行IDのプロジェクト全体での重複、素材の意味名の照合、W502。意味系の診断11種をすべて出す
    - `ir`：シーンごとの命令列、シーン間の辺、`ir_version` 1。serdeでJSONにする
  - 仕様書17節（IRの形）を、実装に合わせて書き直した
  - fixture：共通のプロジェクト `tests/fixtures/project/`（キャラクター3人、変数5つ、カタログ）と、意味系のfixture 26件（`tests/fixtures/sema/`。正常系10件、異常系16件。一覧の23件に、D036 の確認用の3件を足した）
  - テスト38件：単体19件、`tests/analyze.rs` 8件（意味系のfixtureごとの診断コードとスナップショット、11コードそれぞれにfixtureがあること、README の一覧との一致、サンプルの診断の件数とIRのスナップショット、サンプルのIRの要所、読み込みのエラー）、`tests/parse.rs` 8件、`tests/robustness.rs` 3件（proptest に `analyze` も通すようにした）
  - スナップショット：意味系26件とサンプル全体のIR 1件（`crates/scn-core/tests/snapshots/analyze__sample_houkago.snap`）。すべて内容を読んで確認した
  - ベンチマーク `benches/analyze.rs`（`criterion`）。`CLAUDE.md` のコマンドの節に足した
- 人への確認
  - AskUserQuestionで4回（実装前に6問、レビューの後に2問、IRの確認1問）。IRの確認を除いて、すべて推奨案に決まった
  - 人がサンプル全体のIR（位置を省いて読みやすくしたもの）を読み、「このままでよい」と確認した。話者（灯→`akari`）、変数（`灯.好感度`→`akari.好感度`）、選択肢、条件分岐、辺、エンディングを含む（2026-10-07）
- 実行したコマンドと結果
  - `cargo test -p scn-core`：38件成功、失敗0件
  - `cargo clippy --workspace --all-targets -- -D warnings`：警告0件
  - `scripts/check-all`：成功
  - `PROPTEST_CASES=20000 cargo test -p scn-core --release --test robustness`：3件成功（構文解析に加えて、意味解析とIRも通す）
  - `git diff --check`：指摘なし
  - サンプル全体の解析：エラー0件、警告0件。情報は I302 が5件（`s013b` の3行、`s021` の2行）と I403 が2件（`@SE チャイム`、`@背景 駅/夕方`）で、`samples/houkago/README.md` の「意図して残している診断」と一致する
  - `cargo bench -p scn-core --bench analyze`：合成データ10017行（324シーン、診断0件）、Apple M4 Max、リリースビルド
    - 構文解析（`parse`）：2.37ミリ秒（中央値。範囲 2.36〜2.39）
    - 解析全体（`analyze`：構文解析・意味解析・IR）：4.08ミリ秒（範囲 4.06〜4.11）
    - 目安の100ミリ秒を大きく下回る。レビューでの測定も 2.27／3.86 ミリ秒で、ほぼ同じ
  - `plan-reviewer` で2回確認した。1回目の指摘（実行されないブロックの中に W502 が重なって出る、W502 の数え方と型の規則が仕様書に無い、ベンチマークのコマンドが `CLAUDE.md` に無い）を直した。確認が必要な点は人に聞いて反映した
- 決めたこと（D036。仕様書の5・6・13・14・17節を更新）
  - YAMLは `yaml_serde`。設定ファイルの誤りは読み込みのエラーで止める。無いファイルは空
  - 閉じ括弧の後ろに文が続く台詞候補は、話者を解決できても地の文。複数行の台詞はIRで `line_break` を挟む
  - IRは、命令・文中の記法・式のどれも `kind` で示す。`ir_version` は1。辺はジャンプと呼び出しごとに1本で、いちばん内側の文脈と条件の文字列を持つ
  - W502 は要素ごとに1つ、ブロックは開きの行だけ。型の規則（演算子ごとの型、列挙の比べ方）
  - 本文は `story/*.scn` だけを読む。そのほか、重複したシーンIDのIRでの扱い、仮のID、メタ情報のIRでの形、キャラクターの見分け方、括弧の検証、辺の `label`
- 加えた依存
  - `serde`（`derive`）と `serde_json`：IRをJSONにする（`.claude/rules/rust.md` のとおり）
  - `thiserror`：読み込みのエラーの型（`.claude/rules/rust.md` のとおり）
  - `yaml_serde`：`variables.yaml`・カタログ・設定DBのフロントマターを読む。従来の serde_yaml は保守が終わっているため、YAMLの公式組織が保守する後継を選んだ（人の判断）
  - `toml`：開発用から通常の依存に移した（`project.toml` を読む）
  - `criterion`（開発用）：ベンチマーク（計画書のとおり）
- 残った課題
  - ブロックの入れ子の深さに上限が無い（T0-3から）。意味解析とIRの再帰が加わり、レビューでの測定（リリースビルド）では、2MBのスタックのスレッドで `@if` 1200段まで成功、1500段でスタックあふれ。8MBでは4000段まで成功、8000段であふれる。実際の作品では起きにくいので記録にとどめる（T0-3での人の判断）。T0-7でTauriのコマンドを別スレッドで動かすときに、スタックの大きさに気をつける
  - T0-5への申し送り
    - `scn ir <dir>` は `load_project` と `analyze` を呼び、`serde_json` で出せばよい。`ProjectError` は終了コード2
    - `scn parse <file>` で行と列を出すには、バイト位置から行と列を求める処理が要る。テストの補助 `tests/support` の `LineIndex` を、ライブラリに移して使うとよい
    - ファイルがプロジェクトの中にあるかは、上のディレクトリへ `project.toml` を探して決める。意味解析はプロジェクト全体で行い、そのファイルの診断だけを出す
- 次のタスク：T0-5（T0-6も並行して始められる）

### 2026-10-07 T0-3 完了

- やったこと
  - `scn-core` に構文解析を作った。入口は `scn_core::parse(source, &ParseOptions)` で、AST（`ast::Chapter`）と診断を返す
    - `diag`：診断コード（構文系の20種）、重大度、位置（`Span`）
    - `line`：行の分割（BOM、LF・CRLF）、行末の空白の除去、コメント、行IDの切り出し、行頭の空白とエスケープ、行の分類、台詞候補の判定
    - `syntax`：行の並びからASTを組み立てる。ブロックの入れ子は再帰でなく明示的なスタックで扱う。メタ情報、複数行の台詞、空行から `break`、`@raw` の字下げの除去、各種の回復
    - `inline`：ルビ、傍点、インライン命令、変数の埋め込み
    - `expr`：条件式と代入式（入れ子は64段まで）
  - fixture 58件（構文系の正常系21件、異常系37件）。T0-2の一覧に、D035 の正常系3件を足し、README も更新した
  - テスト28件：単体17件、`tests/parse.rs` 8件（fixtureごとの診断コードとスナップショット、20コードそれぞれにfixtureがあること、README の一覧とfixtureと `// expect:` の一致、サンプル、スパン）、`tests/robustness.rs` 3件（proptest）
  - スナップショット61件（fixture 58件、サンプル3章）。すべて内容を読んで確認した
  - `CLAUDE.md` のコマンドの節に、スナップショットの受け入れ方と、proptestの件数の増やし方を足した。`.gitignore` に insta の未確認のファイルを足した
- 人への確認：AskUserQuestionで2回（実装前に4問、レビューの後に4問）。すべて推奨案に決まった
- 実行したコマンドと結果
  - `cargo test -p scn-core`：28件成功、失敗0件
  - `cargo clippy --workspace --all-targets -- -D warnings`：警告0件
  - `scripts/check-all`：成功
  - `PROPTEST_CASES=20000 cargo test -p scn-core --release --test robustness`：3件成功（30000件でも成功）
  - `git diff --check`：指摘なし
  - サンプル3章の構文解析：診断0件（エラー・警告・情報とも）。`灯『……』` は `project.toml` の括弧の設定で、表示スタイル `thought` の台詞候補になる
  - `plan-reviewer` で2回確認した。1回目の指摘（行IDだけの空行に W303 が出ない、捨てたディレクティブの前後の空行が `break` になる、テストのコメントが実際より多くを確認していると書いている）を直し、ASTのすべてのスパンを確認する検査を足した。確認が必要な点は人に聞いて反映した
- 決めたこと
  - 仕様の解釈（D035。仕様書の4・5・6・8・10・14・15・16節を更新）：行末の半角空白とタブを取り除く、コメントの行から行IDを切り出さない、メタ情報の中のコメントを読み飛ばす、空の表示名、式の中の全角空白、閉じていない `"` は E402、`｜《` も `《` そのもの、複数行の台詞の途中の `# ` の行は続き
  - 実装の判断（仕様の解釈ではなく、位置と回復のしかた）
    - スパンは `parse` に渡した文字列の先頭から数える（先頭のBOMも数に入れる）
    - 引数の足りない `@if`・`@elif`・`@raw` も、E402 を出したうえでブロックとして開く。`@end`・`@else`・`@戻る` に余分な引数があれば、E402 を出して命令としては働かせる。それ以外で E402 になった命令は捨てる
    - 閉じていない台詞（E201）の行IDは、台詞に含めた最後の行のものにする
    - 選択肢が無く、閉じてもいない `@選択` には、E103 と E106 の両方を出す
    - 最初のシーンより前で無視する行（W101）と、`@選択` の直後で読み飛ばす行（E402）には、W303 を出さない（E304 は出す）
    - 1つの式の誤りは、最初の1つだけを E601 にする
    - E110 の `status` の値や、リストでない `tags` も、ASTでは書かれたまま持つ
- 加えた依存（どれも `scn-core` の開発用）
  - `insta`（`glob` 機能）：スナップショットテスト（計画書と `.claude/rules/rust.md` のとおり）
  - `proptest`：パニックしないことの検査（計画書のとおり）
  - `toml`：サンプルの `project.toml` から `[dialogue.brackets]` だけを読むため（T0-2の申し送り）。T0-4の `project` モジュールで通常の依存として使う見込み
- 残った課題
  - ブロックの入れ子の深さに上限が無い。解析は再帰しないが、ASTの解放・複製・比較が再帰するため、極端に深いとスタックあふれで異常終了する（レビューでの測定：2MBのスレッドで、`@if` の解放は2万段、複製は2千段で異常終了）。実際の作品では起きにくいので、記録にとどめる（人の判断）。T0-4の意味解析とIR、T0-7のTauriのスレッドで問題になれば扱う
  - `# ` や `## ` だけの行は、行末の空白を取り除くと見出しにならず、地の文になる（D035 の影響）
  - T0-4への申し送り
    - 複数行の台詞は、ASTでは行ごとに本文を分けて持つ（`Dialogue::lines`）。IRでどうつなぐか（改行を入れるか）を決め、仕様書17節に書く
    - 台詞候補を地の文にするときは、話者、（表示名）、括弧、本文、閉じ括弧、後ろの文（`trailing`）をそのまま並べ直す。話者と表示名は文中の記法として読まない
    - I302 は `LineIdSlot::Absent` の行にだけ出す（`Malformed` には出さない）
    - E111 の `@エンディング` は `id: None` で残している。メタ情報の不正な値の扱いも決める
    - 構文系のfixtureは、プロジェクトの外の1ファイルとして構文解析だけを行う前提で作っている（意味解析を通すと W202 などが出る）
  - T0-6への申し送り：D035（行末の空白、コメントの行と行ID、`｜《`、複数行の台詞の中の `# ` の行）をLezer文法にも反映する
- 次のタスク：T0-4（T0-6も並行して始められる）

### 2026-10-07 T0-2 完了

- やったこと
  - 仕様書の未決事項13項目と、実装で必ず当たる細部の解釈を、人に確認して決めた。仕様書の該当節を書き直し、状態を「v0確定（2026-10-07）」にした。18節（未決事項）は「なし」、19節に決めた項目の一覧を置いた
  - `docs/decisions.md` に D016〜D034 を追記した
  - fixtureの一覧 `crates/scn-core/tests/fixtures/README.md` を作った（構文系と意味系、正常系と異常系。期待する診断つき）
  - 用語集に「表示スタイル（dialogue style）」と「エスケープ（escape）」を足した
  - 計画書のT0-3とT0-4の完了条件にある診断の一覧を、新しい診断に合わせて更新した。元の一覧には W401 がどちらにも無かったので、T0-3に入れた
  - サンプルに使用例を2行足した（`s012` に心の声の台詞 `灯『……やっぱり、言えないかも』 ^k3fh`、`s013a` に `@BGM 停止`）。既存の行と行IDは変えていない
  - `docs/design.md` の形式の節の頭に、仕様書を正とする注記を1行足した
- 人への確認：AskUserQuestionで7回（未決事項13項目を4回に分けて聞いた回と細部の8項目、書き込み時に足した6項目、1回目のレビューで見つかった点の4問、2回目のレビューで見つかった点の2問）。すべて推奨案に決まった（資料の扱いだけは「設計書に注記と、サンプルに2行」）
- 実行したコマンドと結果
  - `scripts/check-all`：成功（文書だけの変更で、Rustのテストは0件のまま）
  - `git diff --check`：指摘なし
  - 仕様書16節の段階0の診断（31件）と、fixtureの一覧の異常系の「期待する診断」を突き合わせ、漏れが0件であることを確認した
  - `plan-reviewer` で3回確認した。1回目の指摘（`@raw` の中の行の扱い、`@選択` の行の I302、用語集の誤記）と、2回目の指摘（メタ情報の閉じの `---` を探す範囲、D029 への変更の注記）は直し、確認が必要な点は人に聞いて反映した
- 決めたこと（詳しくは D016〜D034）
  - 選択肢の条件は素の ` if 式`。シーンの終わりでは止まり、省略記法は設けない。章見出しは先頭に任意で1つ
  - シーンIDとエンディングIDは英数字と `_`。行IDは4〜12文字を受け付け、6文字で作る
  - 変数の名前空間にキャラのID・名前・呼び名を使える。列挙の値は文字列
  - 未登録の話者は地の文とW202。モブも設定DBに登録する。台詞の括弧は `project.toml` で決め、既定は「」だけ
  - 空行は本文に挟まれたときだけ段落の区切り。`@raw` の中は解析せず、共通の字下げだけを取り除く
  - `@end` などの制御の命令は英語名だけ。行頭の `\` はどの文字の前でも使える
  - 加えた診断：E111（シーンID・エンディングIDの形）、W112（先頭以外の `# `）、W113（メタ情報のキーの重複）、E114（メタ情報の行の形）。E102 の回復は「次の空行まで」から「`キー: 値` の形の行が続く間」に変えた
- 残った課題
  - サンプルに足した `^k3fh` の文面はAI（Claude Code）が書いた。人が文面を確認する。出自記録には足していない（「フェーズ1へ」に記録）
  - 仕様書17節（IRの形）は初期案のまま。T0-4で実装に合わせて更新する
  - T0-3への申し送り：fixtureの一覧のとおりに作る。`ok_crlf.scn` は `.gitattributes` でそのファイルだけ `-text` を指定する
  - T0-3への申し送り：サンプルの `灯『……やっぱり、言えないかも』 ^k3fh` は、`project.toml` の `[dialogue.brackets]` を読まないと台詞候補にならない（既定は「」だけ）。サンプルを構文解析するテストでは、`project.toml` の括弧の設定だけを読んで渡す（設定DBには依存しない）
- 次のタスク：T0-3（T0-6も並行して始められる）

### 2026-10-07 T0-1 完了（Windowsでの実行の確認を除く）

- やったこと
  - Cargoのワークスペース。メンバーは `crates/scn-core`（ライブラリ）と `crates/scn-cli`（実行ファイル名は `scn`）。どちらも内容は空の最小構成
  - `rust-toolchain.toml`、`rustfmt.toml`。editionは2024（Rust 1.99.0で選べる最新）
  - pnpmのワークスペース（`packages/*` と `app`、まだ空）、ルートの `package.json`、`biome.json`
  - `scripts/check-all`（macOS）と `scripts/check-all.ps1`（Windows、BOM付きUTF-8）
  - `.gitattributes`（改行をLFにそろえる）
  - `CLAUDE.md` のコマンドの節を、実際に動くコマンドだけに書き直した
  - それまでコミットが無かったので、準備資料を先に最初のコミット（`chore: 準備資料を追加`）にした
- 実行したコマンドと結果
  - `scripts/check-all`：成功（終了コード0）。Rustのテストは0件（まだテストする内容が無い）、clippyの警告0件、Biomeは2ファイル（`package.json`、`biome.json`）を検査して指摘0件、型検査とフロントのテストは対象のパッケージが0件
  - 作業用の複製で、書式・clippy・Rustのテスト・Biome・型検査・フロントのテストをそれぞれわざと壊し、その段階で止まって0以外の終了コードになることを確認した（型検査とフロントのテストは、仮のパッケージを置いて確認した）
  - `scn-core` の禁止lint：作業用の複製で、ライブラリに `unwrap`・添字アクセス・文字列のスライスを書くとclippyが失敗し、`#[cfg(test)]` の中では失敗しないことを確認した
  - `CLAUDE.md` のコマンドの節に書いたコマンドを1つずつ実行し、すべて終了コード0
  - `scripts/check-all.ps1` は、このMacにPowerShellが無いため実行していない
- 決めたこと
  - TypeScriptの整形と静的検査はBiome 2.5.15。理由：整形、静的検査、importの整理が1つのツールと1つの設定で済み、ESLintとPrettierを組み合わせたときのような設定の食い違いが起きない。依存が少なく速い。ルートの `biome.json` で全体を一度に検査し、各パッケージには `lint` を置かない。`docs/`（画面モックのHTML）と `samples/`（作品データ）は対象から外す。バージョンが上がると整形の結果が変わるので、バージョンは固定する（`-E`）
  - Biomeの警告もエラーとして扱う（`biome check --error-on-warnings`）。Rustの `-D warnings` とそろえ、`.claude/rules/frontend.md` の「`any` を使わない」を検査で守らせるため（Biomeの `noExplicitAny` は既定で警告）。`plan-reviewer` の指摘で足した
  - Rustは1.99.0に固定（この日の最新の安定版）。理由：clippyのバージョンによって警告が変わり、`-D warnings` の結果が人や環境でずれるのを防ぐ。上げるときは `rust-toolchain.toml` を変え、check-allが通ることを確認する
  - pnpmは `package.json` の `packageManager` で12.9.1に固定（この日の最新の安定版）。別のバージョンのpnpmから実行しても、このバージョンに切り替わる
  - `scn-core` のライブラリのコードでは、`unwrap`・`expect`・`panic!`・添字アクセス・文字列のスライスをclippyで禁止した（`lib.rs` の先頭。テストは対象外）。`.claude/rules/rust.md` の約束を、検査で守らせるため
  - `.gitattributes` で改行をLFにそろえる。理由：Windowsで取り出しても、rustfmtとBiomeの書式の検査と、バイト位置を含むスナップショットの結果が変わらないようにする
  - check-allは `pnpm install --frozen-lockfile` も行う。新しい環境でもそのまま走らせられ、lockfileの更新忘れも見つけられるため
- 加えた依存：`@biomejs/biome`（開発用、理由は上のとおり）。crateは加えていない
- 残った課題
  - Windowsで `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check-all.ps1` を実行し、成功するかを人が確認する
    - 2026-10-07：Windowsの環境を用意しにくいため、別途対応とする（人の判断）。T0-7とT0-8、フェーズ0のゲート2もWindowsでの確認を含むので、それまでに環境が要る
  - T0-3への申し送り：仕様（1節）ではCRLFも受け付ける。CRLFのfixtureを置くときは、`.gitattributes` でそのファイルだけ `-text` を指定する（指定しないとLFに変換される）
- 次のタスク：T0-2

### 2026-10-07 準備

- 設計検討書、形式仕様v0のドラフト、用語集、決定記録、画面モック、サンプル作品を用意した。
- 次は T0-1。`/phase-task T0-1` で始める。

<!--
記録の書き方の例：

### 2026-10-08 T0-1 完了
- やったこと：Cargoとpnpmのワークスペース、check-all スクリプト
- 実行したコマンドと結果：scripts/check-all 成功（Rustテスト 2件、警告 0）
- 決めたこと：TypeScriptの検査は Biome（理由：整形と検査が1つで済む）
- 残った課題：なし
- 次のタスク：T0-2
-->
