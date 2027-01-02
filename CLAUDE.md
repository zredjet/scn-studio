# scn-studio（仮称）

分岐する物語（ADV・ビジュアルノベル）のための執筆ツール。Tauri 2 + React 製のデスクトップアプリ（対象 OS：macOS / Windows、Linux 対象外）、CLI（`scn`）、言語サーバー（`scn lsp`）、VS Code 拡張、Lezer 文法を単一リポジトリで開発している。

現在は **フェーズ 8（開発生産性・テスト速度・保守性の構造刷新：高速検証・構造ゲート・`scn-app-core`・Rust↔TS 越境決定論検証・4 クレート分割、D107）まで完了**している。

## 作業を始めるとき

- まず `docs/progress.md` の先頭（直近の記録）と進行中フェーズの計画書（`docs/plan/phase8.md`）を読む。
- 構造・クレート依存・Tauri コマンド一覧は自動生成の `docs/generated/arch-map.md` を参照する。
- 資料は作業に関係する節だけを読む（全部を一度に読み込まない）。

| 知りたいこと | 資料 |
| --- | --- |
| リポジトリ構成・クレート依存・Tauri コマンドとガード一覧 | `docs/generated/arch-map.md`（自動生成） |
| `.scn` の文法と意味、診断コード | `docs/spec/scn-format-v0.md` |
| 作品フォルダの `.scn` 以外のファイル規約 | `docs/spec/project-files.md` |
| 日本語の用語とコード上の名前の対応 | `docs/glossary.md` |
| なぜそう決めたか（D001〜D107） | `docs/decisions.md` |
| 全体設計・画面トークンとモック | `docs/design.md`、`docs/ui/README.md`、`docs/ui/tokens.md` |
| `scn` コマンドの全仕様（`SCN.md` 生成元） | `docs/guide/scn.md` |
| アプリの操作・ショートカット一覧 | `docs/guide/app.md` |
| 現在のフェーズ計画・進捗・人確認待ち | `docs/plan/phase8.md`、`docs/progress.md`、`docs/review-for-human.md` |
| 実データサンプル（フェーズ 8 では無変更・新例は fixture へ） | `samples/houkago/`、`samples/amayadori/` |

## 設計の原則（変えるときは人に確認する）

1. **テキストを正式なデータとする**：フロー図や一覧はすべてテキストから導出し、アプリ独自の DB に真実を持たない（索引・キャッシュ `.cache/` のみ Git 管理外）。
2. **コアは Rust、フロントは表示と入力だけ**：ファイルアクセス、解析、検証、AI 通信は Rust 側が担当し、CLI・LSP・アプリで共有する。
3. **演出は意味名で書く**（`@背景 屋上/夕方`）：ファイルパスやエンジン固有命令はエクスポート時に解決する。
4. **壊れたまま書ける**：パーサはエラー回復を行い、1 行の誤りで残りの解析を止めない。
5. **行 ID は不変**（`^k3f9`）：編集・移動・再整形で行 ID を変えない。ボイス・翻訳・コメント・既読・AI 出自がすべて行 ID に依存する。
6. **AI は共作者**：空いている箇所には生成を書き込んでよいが、人が書いた行は直接書き換えず差分の提案として出す。

## コマンド

- **日常の高速検証（編集直後）**：
  - macOS：`scripts/check-fast`（`--dry-run` / `--scope fe|rust|all` / `--base main` 対応）
  - Windows：`powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check-fast.ps1`（`-DryRun` / `-Scope fe|rust|all` / `-Base main` 対応）
  - 先頭で 1 秒未満の構造ゲート（`scripts/arch-check.mjs`）を実行し、変更領域に応じた最小検査だけを走らせる。
- **コミット前の完全検証**：`scripts/check-all`（macOS）／`powershell -NoProfile -ExecutionPolicy Bypass -File scripts\check-all.ps1`（Windows）。構造ゲート → スクリプト自己テスト → `cargo fmt --check` → `clippy` → `cargo test` → `pnpm install --frozen-lockfile` → Biome → 型検査 → フロントテストを順に実行する。開発途中は連打せず、`scripts/check-fast` や個別コマンドを使う。
- **構造レポート＆ライブ地図更新**：
  - `node scripts/arch-check.mjs --report`（構造ラチェット残高と巨大ファイル等の観察警告を表示）
  - `node scripts/gen-arch-map.mjs`（`docs/generated/arch-map.md` を再生成。`--check` で差分検証）
- **個別検証の例**：
  - Rust：`cargo test -p scn-lang -p scn-lsp` / `cargo test -p scn-workspace` / `cargo test -p scn-ai --test integration` / `cargo test -p scn-ext` / `cargo clippy --workspace --all-targets -- -D warnings` / `cargo fmt --all`
  - 外部 CLI 模擬テスト：`cargo test -p scn-ai --test claude_code --test codex_cli --test agy_cli`
  - スナップショット更新：差分を目視確認し、`*.snap.new` を消してから `INSTA_UPDATE=always cargo test -p <対象クレート>`
  - パニック耐性検査：`PROPTEST_CASES=20000 cargo test -p scn-ext --release --test integration robustness::`
  - 解析ベンチマーク：`cargo bench -p scn-lang --bench analyze`
  - 推移依存境界検査：`node scripts/check-deps.mjs`
  - 越境決定論テスト：`cargo test -p scn-app-core --test dst_exhaustive && cargo test -p scn-app-core --lib dst_fault_gate::` / `cargo build -p scn-app-core --bin scn_dst_harness && pnpm -C app run test:dst`
  - フロント：`pnpm lint` / `pnpm fmt` / `pnpm typecheck` / `pnpm test` / `pnpm -C app tauri dev` / `pnpm -C app build`
  - Lezer 文法再生成：`pnpm -C packages/lezer-scn build`（生成される `src/parser.ts`・`src/parser.terms.ts` はコミットしない）
  - Ren'Py 実機自動テスト（macOS）：`scripts/renpy-check [SDKのフォルダ]`
  - VS Code 拡張実機テスト：`cargo build -p scn-cli && pnpm -C packages/vscode-scn test:vscode`
- **ビルド高速化設定**：`[profile.dev]` は `debug = false`（デバッガ用シンボルが必要なときのみ `CARGO_PROFILE_DEV_DEBUG=line-tables-only`）。macOS では Spotlight の検索対象から `target/` を外し、長時間作業中は `caffeinate -i` でスリープを抑止すると安定する。`scn-lang`・`scn-workspace`・`scn-ai`・`scn-ext` は `autotests = false` で結合テストを単一バイナリへ統合しているため、新規テストファイル追加時は各クレートの `tests/integration.rs` に `mod` 登録する（漏れは `every_test_file_is_registered` が検出）。
- **CI・リリース**：`.github/workflows/ci.yml`（`arch-gate`・`frontend`・`rust` 並列実行）、`.github/workflows/release.yml`（タグ `v<バージョン>` push でビルド＆下書き作成、`.github/scripts/version.py` がバージョン整合を検証）。

## 作業の進め方

- 1 セッションで計画書のタスク単位（例：T8-01）を扱う。`/phase-task <ID>` で手順を呼び出せる。
- 複数ファイルにまたがる変更や設計判断を含む変更は先に計画を立て、大きな変更は 10〜15 ファイル単位の論理コミットに分ける。
- 検証できる形で進める。パーサの変更は先に fixture とテストを書いてから実装する。
- タスクを閉じる前に、`plan-reviewer` サブエージェントで差分を計画・仕様と照合し、正しさと完了条件に関わる指摘を直す。
- 完了報告には実行コマンド・テスト件数・警告有無の根拠を添え、未実行の確認を「確認済み」と書かない。
- 下の「止まって確認する場面」に当たらない限り、人の返事を待たずに最後まで進めてよい。
- コマンド・オプション追加時は `docs/guide/scn.md`（`cargo test -p scn-cli` が自動照合）、画面操作・キー変更時は `docs/guide/app.md` を同期する。
- タスクの区切りで `docs/progress.md` を更新し、決定は `docs/decisions.md` へ追記する。
- コミットメッセージは日本語で先頭に種別とタスク ID を付ける（例：`feat(T8-01): 変更領域選択型の高速検査とCI並列化を追加`）。人への報告・質問は日本語で行い、会話を要約（コンパクト）するときは作業中のタスク ID・変更したファイル・未解決の問題・検証コマンドを残す。

## 止まって確認する場面

以下に当たったら作業を止め、選択肢と推奨案を示して人に聞く。

- `.scn` の文法や意味を変える、または仕様書に書かれていない解釈を決める
- 設計の原則、または `docs/decisions.md` の決定と食い違う
- 大きな依存（UI コンポーネント集、大型状態管理ライブラリ、パーサ生成器等）を加える（小さく定番のクレート／パッケージは決定と理由を記録して追加可）
- テストを通すために `samples/` の作品データを書き換えたくなった
- 現在のフェーズより先の機能が必要に見える
- 人の環境でしか確認できない（IME の実機挙動、実機での見た目等）

## コーディング規約

- 識別子は英語で `docs/glossary.md` に合わせる。コメントとドキュメントは日本語でよい。
- テキストは UTF-8。全角空白（U+3000）は本文の一部として扱い、行頭の半角空白とタブは整形用として無視する。文字列全般を通知なしに正規化（NFC 化・記号の置き換え）しない。
- 位置情報はコアでは UTF-8 バイト位置、フロントとの変換は境界 1 箇所（`app/src/core/position.ts`）のみで行う。
- 言語ごとの詳細規約は `.claude/rules/rust.md`・`.claude/rules/frontend.md`・`.claude/rules/spec-and-samples.md` を参照する（フェーズ 8 ではサンプル不変を優先し、新規例は fixture に置く）。
- `scn-lang`・`scn-workspace`・`scn-ai`・`scn-ext`・`scn-app-core` のライブラリコードでは `unwrap` / `expect` / `panic!` / 添字スライスによるパニックを禁じる（テストコードのみ可）。
- 範囲の規律：現フェーズの範囲外や先回りの抽象化を作らず、1 つの変更に関係のない整形・リネームを混ぜない。
