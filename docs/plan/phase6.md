# フェーズ6 作業手順：AI 機能の体験・品質・コスト効率の底上げ（Wave 0〜3）

フェーズ6では、フェーズ5（Wave 0〜4）で整えた AI ワークベンチ・実制作基盤・別ウィンドウの上で、AI 機能の **実行基盤（キャッシュ・構造化出力・自動修復）**（Wave 0）、**共作ループと修正動線（軽量リファイン・ストリーミング表示・全指摘／診断からの 1 クリック修正）**（Wave 1）、**運用とスケール（役割別モデルプロファイル・履歴永続化・並列比較・一括バッチ点検）**（Wave 2）、**実制作 AI 拡張（多言語翻訳・収録演技メモ）**（Wave 3）の 6 テーマを段階的に計画・実装する。

状態：Wave 0 完了（D102、2026-12-30）。Wave 1 完了（D103、2026-12-30）。Wave 2 完了（D104、2026-12-30）。Wave 3 完了（D105、2026-12-30）。フェーズ6 全 Wave（T6-01〜T6-12）完了。

---

## 共通方針・制約

1. **scn-studio の原則を守る**：
   - テキストを正式なデータとする（重い独自チャット DB は持たない。キャッシュ・実行履歴など派生データのみ作品フォルダの `.cache/`［`.gitignore` 対象］へ置く）。
   - AI は共作者（人が書いた行・設定値を通知なしに上書きせず、差分・候補・提案として出す）。
   - ローカル LLM（Ollama / LM Studio / llama.cpp 等）／クラウド API（OpenAI 互換・Anthropic）／外部 CLI（`claude` / `codex` / `agy`）の全系統に対応する。
   - 定義ファイル（`project.toml`・`ai/*.yaml`）の手編集を要求しない（D093・D094）。
2. **ネイティブ `Provider::Gemini`（Gemini API 直叩き）は今回は見送る**：
   - 必要になったタイミングで後日対応する。フェーズ6 では現行の `Via::Agy` および `Provider::OpenaiCompatible` 経由の範囲で、プレフィックス安定化・構造化出力・キャッシュヒット可視化・自動修復を最大限効かせる。
3. **サンプル作品は一切変更しない**：
   - `samples/houkago/` と `samples/amayadori/` には一切手を付けない（`crates/scn-core/templates/ai/*.yaml` の既存 19 ファイルも `builtin_tasks_match_templates` でサンプル一致を検証しているため変更しない）。
4. **計画と決定記録の整備**：
   - 各 Wave の着手前に詳細仕様と確認が必要な設計判断を整理し、合意後に `docs/decisions.md`（D102 以降）へ記録してから実装に入る。
5. **検証と品質レビューの運用**：
   - 開発中は変更箇所に絞ったテスト（`cargo test -p scn-core --test integration <対象>` に加え、独立バイナリの CLI テスト `--test claude_code`・`--test codex_cli`・`--test agy_cli`、`cargo clippy -p <対象>`、`pnpm -C app test` 等）のみを回し、`./scripts/check-all` は各 Wave のコミット前最終ゲートで **1 回だけ** 通す。
   - 各 Wave 完了時に `/tri-review`（Gemini 敵対的サブエージェント＋Codex CLI＋Claude CLI の 3 者並列。外部レビューの品質が低い場合は Gemini のレビューを厚くする）を実施し、有効指摘を全件修正＋回帰テストを追加する。
   - 10〜15 ファイル単位の論理コミットに分割してローカル `main` へ積む（`git push` は指示があるまで行わない）。
6. **デザイン・IME の既存規約**：
   - 画面 CSS はすべて `tokens.css` のトークン経由（`app/test/styles.test.ts` の制約を守る）。
   - 日本語入力（IME）の変換中は解析・補完・ショートカット・画面差し替え・送信確定を発火させない（`.claude/rules/frontend.md`）。

---

## 全体ロードマップ（Wave 0〜3）

```
Wave 0（AI 実行基盤の底上げ：キャッシュ・構造化出力・自動修復）
  T6-01 固定プレフィックス構成と Prompt Caching（Anthropic cache_control・OpenAI prompt_cache_key）
  T6-02 全 5 系統のキャッシュヒット数統一取得（Usage 拡張・UI／ログ表示・自律上限の扱い）
  T6-03 構造化出力の穴埋めと安定化（Anthropic API・OpenAI strict＋安全フォールバック・entries strict 化・重複例示整理）
  T6-04 JSON パース失敗時の 1 回自動修復リトライ（全系統共通・誤爆防止・fail-closed 維持）
        │
        ▼
Wave 1（AI 共作ループと修正動線の完成）
  T6-05 結果カードからの「一言足して作り直す（軽量 1 往復リファイン）」＋ ストリーミング途中表示
  T6-06 全指摘カード＆検証診断（段階 1・2）からの 1 クリック修正案生成
        │
        ▼
Wave 2（役割別モデル運用・履歴永続化・並列比較 ＋ 一括バッチ点検）
  T6-07 役割別モデルプロファイル（高速／執筆／精密）と自動振り分け
  T6-08 AI 実行履歴の永続化（.cache/ai-history.json）と再確認・再採用
  T6-09 複数モデル並列比較（広幅 AI パネル／AI ワークベンチ・副作用分離）
  T6-10 章・ルート・作品全体の一括バッチ AI 点検（キャッシュ活用・進捗・キャンセル・途中再開・修正案接続）
        │
        ▼
Wave 3（実制作 AI 拡張：多言語翻訳＆収録演技メモ）
  T6-11 キャラ設定・用語集つきの AI 多言語翻訳（i18n/<lang>.yaml・source_hash 検知・単一シーン＆一括バッチ）
  T6-12 収録演技メモ（notes/comments.yaml）の AI 提案と選択採用
```

| Wave | ID | テーマ | 内容 | 主な対象層 |
| --- | --- | --- | --- | --- |
| Wave 0 | T6-01 | 基盤最適化 | 固定プレフィックス構成（`context.rs`）・Anthropic `cache_control`・OpenAI `prompt_cache_key`・全呼び出し元オプション統一 | `scn-core`, `scn-cli`, `scn-app` |
| Wave 0 | T6-02 | 基盤最適化 | `Usage` にキャッシュヒット／作成数を追加し全 5 系統から統一取得、UI・ログ表示と自律上限の扱い整理 | `scn-core`, `scn-app`, `app` |
| Wave 0 | T6-03 | 基盤最適化 | スキーマ解決一本化・Anthropic API 構造化出力・OpenAI `strict: true`＋統一フォールバック・`entries` strict 化・重複例示整理 | `scn-core`, `scn-app`, `app` |
| Wave 0 | T6-04 | 基盤最適化 | 共通 `ParseReport` に基づく JSON パース失敗時の 1 回軽量自動修復リトライ（全系統共通・fail-closed 維持） | `scn-core`, `scn-app`, `app` |
| Wave 1 | T6-05 | 軽量リファイン | 結果カードからの「一言足して作り直す（1 往復リファイン）」＋ 試行番号付きストリーミング途中表示 | `scn-core`, `scn-app`, `app` |
| Wave 1 | T6-06 | 指摘→修正案 | 全指摘カード＆検証診断（段階 1・2）からの 1 クリック修正案生成（対象種別マトリクス付き） | `scn-core`, `scn-app`, `app` |
| Wave 2 | T6-07 | 役割別プロファイル | 環境設定の役割別モデルプロファイル（高速／執筆／精密）と自動振り分け（既存ガード・`destination` 維持） | `scn-core`, `scn-app`, `app` |
| Wave 2 | T6-08 | 履歴永続化 | 実行履歴の `.cache/ai-history.json` 原子的永続化、過去提案の再確認・再採用、トークン／キャッシュ確認 | `scn-core`, `scn-app`, `app` |
| Wave 2 | T6-09 | 並列比較 | 広幅 AI パネル／AI ワークベンチ上での 2〜3 モデル並列比較・副作用分離・選択採用 | `scn-core`, `scn-app`, `app` |
| Wave 2 | T6-10 | 一括バッチ点検 | 章・ルート・作品全体の一括バッチ点検（文脈ソース固定キャッシュ活用・進捗・キャンセル・再開・修正接続） | `scn-core`, `scn-app`, `app` |
| Wave 3 | T6-11 | AI 多言語翻訳 | `i18n/<lang>.yaml` の行ハッシュ／構造化読み書き拡張＋キャラ設定・用語集つき AI 翻訳（単一シーン＆一括バッチ） | `scn-core`, `scn-app`, `app` |
| Wave 3 | T6-12 | AI 収録演技メモ | `notes/comments.yaml` 連携の感情・テンポ・ニュアンス演技メモ AI 提案と既存演出メモ保護付き選択採用 | `scn-core`, `scn-app`, `app` |

---

## Wave 0 詳細仕様（AI 実行基盤の底上げ：キャッシュ・構造化出力・自動修復）

Wave 0 は Wave 1〜3（特に Wave 2 の一括バッチ点検・並列比較、Wave 3 の一括翻訳）の品質・応答速度・コスト効率を支える足回り強化。外部から見た既存ワークフロー・データ送信境界・fail-closed 原則を壊さず、全 5 系統（OpenAI 互換 API・Anthropic API・Claude Code CLI・Codex CLI・AGY CLI）の底上げを行う。

### T6-01 固定プレフィックス構成と Prompt Caching（全系統対応）

**目的**：同一作品・同一タスクに対するバッチ実行・自律実行・連続実行で、先頭の文脈プレフィックスをバイト単位で一致させ、暗黙キャッシュ（OpenAI / Codex / Gemini・AGY）と明示キャッシュ（Anthropic）の両方でヒット率を最大化する。

**現状の課題**
- `crates/scn-core/src/ai/context.rs` の `SECTION_ORDER` では、シーンごとに変わる `previous_summaries` が `characters`・`terms`・`types` より前に置かれている。
- `characters` はシーン指定時に登場順で絞り込まれ、`terms` もシーンごとの言及語のみ抽出されるため、バッチや自律実行でシーンが変わるたびに先頭プレフィックスが崩れる。
- `client.rs` の Anthropic API は `cache_control` を付けておらず、OpenAI API も `prompt_cache_key` を送っていない。
- `ai_prepare`（`app/src-tauri/src/ai/tasks.rs`）・`ai_summarize_missing`（`app/src-tauri/src/ai/adopt.rs:543`）・`run_task`（`run.rs`）・`auto.rs`・`scn ai context`（`crates/scn-cli/src/main.rs:1882`）のすべてで文脈組み立てオプションを一貫させる必要がある。

**設計**
1. **文脈組み立ての `PrefixMode` と `AssembleOptions`（`crates/scn-core/src/ai/context.rs`）**
   - `PrefixMode`（`Compact`［既定］／`FixedPrefix`）と `AssembleOptions { prefix_mode, structured }` を導入し、`assemble_with_options(...)` を追加する。既存の `assemble(...)` は `AssembleOptions::default()`（`Compact`, `structured: false`）へ委譲し、単発実行のデータ送信境界（登場キャラ・言及用語のみ）と既存 `EntryContext` 表示・単発コスト・既存スナップショットとの整合を保つ。
   - **`PrefixMode::FixedPrefix` の適用対象**：
     - `auto.rs`（章自律実行の複数シーン＋点検ループ）
     - `adopt.rs` の `ai_summarize_missing`（不足要約の一括生成）
     - Wave 2 の一括バッチ点検（`T6-10`）・並列比較（`T6-09`）・Wave 3 の一括翻訳（`T6-11`）
     - 単発実行向けのオプトイン切替にも `RunOptions { prefix_mode, ... }` 経由でそのまま使えるようにする（Wave 1 の軽量リファイン等にも再利用可）。
   - **真に静的な節と動的な節の明確な分離**：
     - 既存の `concept → plot → style` の先頭順は維持し（`tests/synopsis.rs:273` 互換）、静的・動的の境界を厳密に分ける：
       - **静的プレフィックス候補（先頭に固める）**：`concept`・`plot`・`style`・`types`・`characters`・`terms`・`ideas`・`structure`・`route_summaries`・`chapter_summaries`・`scene_summaries`
       - **動的サフィックス（常に `stable_prefix_bytes` より後ろ、`# 依頼` の直前へ寄せる）**：`plot_order`（案出し位置の `★` を含むため動的）・`missing_entries`（自律実行中に変化するため動的）・`previous_summaries`・`variables`・`target_related`・`impact_excerpts`・`impact_scope`・`target_entry`・`scene`
     - **対象エントリ除外（`is_excluded_path`）との整合**：`target_entry` または `impact_scope` を持つタスクでは `characters`・`terms` から対象エントリが重複除外される（`tests/ai_develop.rs:225-250`）。重複除外を維持しつつ、除外が発生したタスクでは `stable_prefix_bytes` の終端を `characters`・`terms` の **手前** に止める（対象変更時にキャッシュ境界を汚さない）。
     - **`Compact` と `FixedPrefix` の挙動差**：
       - `Compact`：従来のシーン絞り込み（登場キャラ・言及用語・対象ルートあらすじ、スタブの言及順）を維持しつつ、`previous_summaries`・`variables` が静的節の後ろにある形にする。
       - `FixedPrefix`：`characters` は作品内全キャラを ID 昇順固定、`terms` は作品内全非キャラエントリを `path` 昇順固定、`plot` は `target_route` 未指定なら全ルートあらすじを固定順で展開する。ただし **`FixedPrefix` の静的節が 1 つでも `TRIM_ORDER` で削られる・短くされる場合、または上限に入りきらない場合** は自動的に `Compact` へ安全フォールバックし、バッチ内では「静的プレフィックス単体の見積もりトークンが上限の 60% 以下か」でバッチ開始時に 1 回判定してシーン間でのモード揺れを防ぐ。
   - **プレフィックス境界（`stable_prefix_bytes`）の不変条件**：
     - `Assembled` に `stable_prefix_bytes: Option<usize>` と `fixed_prefix: bool` を追加する。
     - `stable_prefix_bytes` は **`TRIM_ORDER` による削減が完了した後** に計算し、生き残った静的節が **1 件以上** あるときのみ、最後の静的節の直後（`\n\n` 区切りの手前）の有効な UTF-8 文字境界バイト位置を `Some(bp)` とする。静的節が 0 件なら `None`（空ブロックや `# 文脈` 見出しのみのキャッシュ境界を絶対に作らない）。
     - 同一作品スナップショット・同一タスク（同一 `system`）・同一 `PrefixMode` において、異なるシーン間で `system` と `user[..bp]` がバイト完全一致することを保証する（タスクをまたぐ共有は `system` が変わるため対象外と明記。また `auto.rs` の `beats` 段階では `system` を差し替えず `prompt` 側で展開メモ指示を渡し、同一シーン内の `beats → draft → fix` でもプレフィックスを共有できるようにする）。
2. **Anthropic API の `cache_control: {"type": "ephemeral"}`（`crates/scn-core/src/ai/client.rs`・`run.rs`）**
   - `ChatMessage` に `#[serde(skip)] pub cache_breakpoint: Option<usize>` を追加（既定 `None`）。
   - `chat_request()` は `assembled.stable_prefix_bytes` があり、かつ **キャッシュ対象（`fixed_prefix == true` または静的プレフィックスの見積もりトークンが最小閾値 `>= 1_024` かつ連続／キャッシュ有効実行、あるいは設計判断で合意した条件）** のときだけ先頭 `User` メッセージへ `cache_breakpoint` を設定する（単発の短い呼び出しで 1.25 倍のキャッシュ書込割増を無駄払いしない）。
   - `request_body()` の `Provider::Anthropic` では、`0 < bp && bp <= m.content.len() && m.content.is_char_boundary(bp)` を検証したうえで `content` を配列化する：
     - Block 0：`{"type": "text", "text": prefix, "cache_control": {"type": "ephemeral"}}`
     - Block 1（`!suffix.is_empty()` のときのみ）：`{"type": "text", "text": suffix}`
   - 複数メッセージのリクエストでもブレークポイントは先頭の指定 `User` 1 箇所のみとし、空テキストブロックは決して生成しない。
   - 第三者 Anthropic 互換サーバーが `cache_control` を 400/422 で拒否した場合は、T6-03 と共通の **統一フォールバック状態機械** で `cache_control` を外した元の文字列形式へ安全に降格する。
3. **OpenAI API の `prompt_cache_key`（`crates/scn-core/src/ai/client.rs`・`run.rs`）**
   - `ChatRequest` に `pub prompt_cache_key: Option<String>` を追加。`assembled.stable_prefix_bytes` がある場合に、`system`＋`0x1f`＋`user[..bp]` の FNV-1a 64bit ハッシュから PII・パスを含まない `scn-<16進16桁>` を生成する（同一プレフィックスの連続実行で一致するルーティングキー。ログ・エラー文にはそのまま露出させない）。
   - **安全送信ポリシー**：
     - ローカル／LAN 接続（`!conn.cloud`）および非 HTTPS URL には一切送信しない。
     - `Provider::OpenaiCompatible` かつ `Via::Api` かつ正規化ホスト（小文字化＋末尾 `.` 除去）が **`api.openai.com`・`openai.com`・`*.openai.com`・`*.openai.azure.com`（ドット境界厳格一致、`evilopenai.com` を除外）** のときのみ送信する。
     - 万一拒否（400/422）された場合は、統一フォールバック状態機械で `prompt_cache_key` を外して 1 回だけ安全に降格する。
     - 注記：`prompt_cache_key` は OpenAI のサーバー側ルーティング最適化であり、OpenAI の暗黙プレフィックスキャッシュは先頭一致トークン列に効く（将来の OpenAI 新モデル仕様に合わせて、静的文脈を独立先頭ブロック／システム直後に寄せる構成を維持し、効果は `cached_input_tokens` で実測する）。
4. **全呼び出し元のオプション統一と実行 API 整備**
   - `AssembleOptions::for_connection(conn, task, prefix_mode)` と `RunOptions { prefix_mode: PrefixMode, repair: RepairPolicy }`（`run_task_with_options`）を導入する。
   - `ai_prepare`（`app/src-tauri/src/ai/tasks.rs`）・`run_task`・`ai_summarize_missing`（`app/src-tauri/src/ai/adopt.rs:543`）・`auto.rs`・`scn ai context`（`crates/scn-cli/src/main.rs:1882`）のすべてが同じオプション解決を通るようにし、`content_digest` の不一致（`Unconfirmed`）を防ぐ。
   - `content_digest` に実効 `structured` フラグ・`effort`・`output_tokens`・`prefix_mode` の識別要素も含め、事前確認と実送信の乖離を防ぐ。
   - **外部 CLI（Codex / AGY）のキャッシュヒット検証**：`cli_common.rs` は呼び出しごとに一意な空 `WorkDir` を作るため、Codex（`-C`）や AGY が作業フォルダパスをプロンプト先頭へ混ぜるかどうかを含め、Wave 0 の検証時に連続 2 回実行の `cached_input_tokens` を実測して結果をドキュメントへ反映する。

**完了条件**
- [x] `FixedPrefix` で同一作品の異なるシーン間で `system`＋`user[..stable_prefix_bytes]` がバイト単位で完全一致し、静的節トリミング発生時や小規模予算（8K 等）で安全に `Compact` へフォールバックするテストがある
- [x] `stable_prefix_bytes` が空静的節で `None` になること、`plot_order`・`missing_entries`・`target_entry` 除外時に動的側がプレフィックスへ漏れないことの回帰テストがある
- [x] Anthropic API リクエスト JSON（および `client::request_preview`）に `cache_control: {"type": "ephemeral"}` が正しく付与されるテストがある
- [x] OpenAI 公式ホスト（ドット境界正規化、`evilopenai.com` 拒否）でのみ `prompt_cache_key` が送信され、ローカルサーバーおよび非 OpenAI 互換クラウドには送信されないテストがある
- [x] `ai_prepare`・`run_task`・`ai_summarize_missing`・`scn ai context` のすべてでオプションと `content_digest` が一致する回帰テストがある
- [x] `SECTION_ORDER` 変更に伴う既存スナップショット（`crates/scn-core/tests/snapshots/ai_context__houkago_*.snap`）および `tests/ai_context.rs` の更新を明示管理し、`samples/` を一切変更せずに全テストが通る

---

### T6-02 全 5 系統のキャッシュヒット数統一取得（`Usage` 拡張・UI／ログ表示・自律上限）

**目的**：Prompt Caching の効果を全 5 系統で正確に計測・可視化し、Wave 2 の実行履歴・一括バッチ点検のコスト把握基盤を整える。

**設計**
1. **`Usage` の拡張と正規化（`crates/scn-core/src/ai/client.rs`）**
   ```rust
   #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
   pub struct Usage {
       /// 総入力トークン数（キャッシュ読取・書込を含む）。
       pub input_tokens: u64,
       pub output_tokens: u64,
       /// キャッシュから読まれた入力トークン数（`input_tokens` の内数）。
       #[serde(default)]
       pub cached_input_tokens: u64,
       /// キャッシュへ新規書き込みされた入力トークン数（`input_tokens` の内数）。
       #[serde(default)]
       pub cache_creation_input_tokens: u64,
       /// 応答に数が無く、文字数から見積もった。
       #[serde(default)]
       pub estimated: bool,
   }
   ```
   - `Usage::accumulate(&mut self, other: Usage)` ヘルパーを用意し、すべての加算に `saturating_add` を使用（`estimated |= other.estimated`、`cached_input_tokens` を `input_tokens` へ二重加算しない）。
2. **全 5 系統からの統一マッピング**
   | 系統 | 参照フィールド | `input_tokens`（総入力） | `cached_input_tokens` | `cache_creation_input_tokens` |
   | --- | --- | --- | --- | --- |
   | Anthropic API（SSE / 一括） | `message_start.message.usage`・`message_delta.usage`・`usage` | `raw_input + raw_cache_creation + raw_cache_read`（`saturating_add`） | `raw_cache_read` | `raw_cache_creation` |
   | Claude Code CLI | `result.usage` | `input_tokens + cache_creation_input_tokens + cache_read_input_tokens`（`saturating_add`） | `cache_read_input_tokens` | `cache_creation_input_tokens` |
   | OpenAI 互換 API（SSE / 一括） | `usage` | `prompt_tokens` | `prompt_tokens_details.cached_tokens`（フォールバック：`prompt_cache_hit_tokens`・`cached_tokens`、`<= input_tokens` クランプ） | `prompt_tokens_details.cache_write_tokens`（無ければ `0`、`<= input_tokens.saturating_sub(cached)` クランプ） |
   | Codex CLI | `turn.completed.usage` | `input_tokens` | `cached_input_tokens`（`<= input_tokens` クランプ） | `0` |
   | AGY CLI | `result.usage` | `input_tokens` | `cache_read_tokens`（フォールバック：`cached_input_tokens`、`<= input_tokens` クランプ） | `0` |
   - **Anthropic SSE の安全な生カウンタ蓄積**：`anthropic_stream` では `raw_input: Option<u64>`・`raw_cache_creation: Option<u64>`・`raw_cache_read: Option<u64>`・`raw_output: Option<u64>` を個別に保持し、`message_start` と `message_delta` で **JSON に存在するキーだけ** 上書きして、ストリーム完了時に 1 回だけ `Usage` へ正規化する（`message_delta` が `output_tokens` のみ送る場合も、全 4 項目を累積で送る場合も二重計上・消失・`cached > input` を起こさない）。
   - **OpenAI SSE の空 `usage: {}` 防御**：`openai_usage` は `prompt_tokens` と `completion_tokens` のどちらも存在しない空オブジェクトなら `None` を返し、直前チャンクの有効な `usage` を消さない。
   - **見積もりフォールバック判定**：応答から `input_tokens`・`output_tokens` のどちらも得られなかった場合のみ `estimate_tokens` で見積もる。
3. **自律実行（`auto.rs`）のトークン上限と累計表示**
   - `AutoEvent::Tokens { used, cached }`・`AutoOutcome.cached_tokens: u64` を追加し、すべての途中終了パス（キャンセル・上限到達・エラー）で一貫したヘルパー経由で累計を返す。
   - **上限判定（`budget.tokens`）の扱い（設計判断 #6）**：キャッシュ読取分（`cached_input_tokens`）を上限消費から除く（課金相当の実質トークン `input_tokens.saturating_sub(cached_input_tokens) + output_tokens` で判定し、UI 表示は総数＋キャッシュ内数を併記する）方式を推奨案として確認する。
4. **フロントエンド UI への反映**
   - `app/src/core/types.ts`：`AiTestResult["usage"]`・`AiRunOutcome["completion"]["usage"]`・`AutoEvent`・`AutoResult` に `cached_input_tokens?: number`・`cache_creation_input_tokens?: number` を追加。
   - `app/src/ai/model.ts`（`tokensText`・`AutoRun`）・`app/src/preferences/connection.ts`（`usageText`）・`app/src/app/useAiWorkflow.ts`・`app/src/ai/AutoPanel.tsx`：
     - `cached_input_tokens > 0` かつ `input_tokens > 0` のとき：`（キャッシュ 9,800 / 79%）` を入力の後ろに添える（`input_tokens == 0` での 0 除算 `NaN%` を防ぐ）。
     - `cached_input_tokens == 0 && cache_creation_input_tokens > 0` のとき：`（キャッシュ作成 9,800）` を添える。
     - どちらも 0 のときは既存表示（`preferences.test.ts`・`ai.test.ts` の書式）をそのまま維持する。

**完了条件**
- [x] 全 5 系統（Anthropic SSE［`start` のみ／`delta` に `output` のみ／`delta` に全項目］・Anthropic 一括・Claude Code CLI・OpenAI SSE［空 `usage: {}` 防御含む］・OpenAI 一括・Codex CLI・AGY CLI）の `Usage` 取得・合算・クランプの自動テストがある
- [x] `auto.rs` の上限判定と累計（全途中終了パス含む）のテストがある
- [x] `tokensText`・`usageText`・`AutoPanel` のキャッシュ表示（0 除算防御・既存書式維持含む）のフロントテストが通る

---

### T6-03 構造化出力の穴埋めと安定化

**目的**：Anthropic API・OpenAI API・Codex CLI・AGY CLI のすべてで、全 11 種の JSON タスクが厳密な構造化出力（JSON Schema）で安定して通るようにし、タスク固有指示との矛盾やローカル互換サーバーの互換性破壊を根絶する。

**設計**
1. **スキーマ解決の一本化と変換器共通化（`crates/scn-core/src/ai/schema.rs` 新設）**
   - `codex.rs` の `strict_schema` を `schema.rs` へ移し、`ai::strict_schema`（および互換再エクスポート `ai::codex_strict_schema`）と `ai::anthropic_schema` を提供する。
   - **単一のスキーマ解決関数 `effective_output_schema(conn: &Connection, task: &AiTask) -> Option<ResolvedSchema>`** を設け、`Connection::sends_structured_output`（`resolve.rs:71-84` の `Via::Api` 制約を含む）・`AssembleOptions`・`ai_prepare`・`client.rs`・`codex.rs`・`agy.rs`・`repair.rs` のすべてがこの 1 関数を参照する（プロバイダ間の判定ズレを構造的に防ぐ）。
   - **`strict_schema`（OpenAI `strict: true` / Codex `--output-schema` 向け）**：
     - 全 `object` に `additionalProperties: false` と全キー `required`、非必須キーの nullable 化（プリミティブは `["<type>", "null"]`、`anyOf` ノードは `{"type": "null"}` 追加）。`properties`・`items`・`anyOf` を再帰変換し、open object は `None` で拒否。
   - **`anthropic_schema`（Anthropic `output_config.format` 向け）**：
     - 全 `object` に `additionalProperties: false` を設定（open object は `None` で拒否）。元の `required` は維持（任意項目を無理に必須化しない）。
     - 既存の配列 `type`（例：`{"type": ["array", "null"], "items": ...}` や `{"type": ["string", "null"], "enum": [...]}`）を変換する際は、**型固有キーワード（`items`・`properties`・`required`・`additionalProperties`・`null` を除いた `enum`）を非 `null` 分岐の内側へ完全に巻き上げ**、`{"anyOf": [<非nullスキーマ>, {"type": "null"}]}` の形にする（親階層に `anyOf` と `type`/`items`/`properties`/`enum` を同居させない）。`anyOf` 配下も再帰変換する。
   - **タスク単位のスキーマ精密化（`output_schema_for_task(task: &AiTask)`）**：
     - 通常の `TaskOutput::Diff` では採用検証（`proposal.rs`）に必要な `before` を必須（非 null）にし、採用不能な `before: null` 案をスキーマ段階で防ぐ。
     - `TaskOutput::Diff` + `DiffScope::Selection` では `line` に `"const": "selection"`（または `"enum": ["selection"]`）を設定した専用スキーマを使う。
2. **`entries` スキーマの strict 対応（`crates/scn-core/src/ai/fielddraft.rs`）**
   - `entries_schema()` の `"fields": {"type": "object"}` を閉じた配列形式 `[{"key": string, "value": ...}]` に変更する（`value` は `string | number | boolean | array<string|number|boolean>` の `anyOf`、または設計判断 #3 の代替案）。
   - `parse_entries_draft()` は **配列形式 `[{"key": "...", "value": ...}]`** と **従来のオブジェクト形式 `{"key": ...}`** および `fields: null` のすべてを同一の型検証パイプラインで受け入れる。配列形式の重複キーは先勝ち＋`notes` 警告、不正要素（`key` 欠落・非文字列等）も `notes` に記録する。また `FORESHADOW_PAYOFF` の配列検証で非文字列混入（`["s001", false]`）を除外する既存バグも合わせて防ぐ。
   - プロジェクトに極端に深い入れ子リスト型（例：`list<list<number>>`）が定義されている場合の挙動も明記し（配列スキーマで表現できない場合は `notes` へ案内または非構造化フォールバック）、標準型すべてが strict に通ることを保証する。
3. **Anthropic API の構造化出力対応（`crates/scn-core/src/ai/client.rs`・`connection/`・`app/src/preferences/`）**
   - `Via::supports_structured_output`（`connection/mod.rs:147`）・`Connection::sends_structured_output`（`connection/resolve.rs:79`）・フロント `canStructureOutput`（`app/src/preferences/connection.ts:46`）をすべて `Provider::Anthropic`（`Via::Api`）対応へ更新する。
   - `request_body()` の `Provider::Anthropic` で単一の `output_config` マップを構築し、`effort` と `format: {"type": "json_schema", "schema": anthropic_schema}` が同時有効でも上書きし合わないようにする。
   - 既存テスト（`tests/ai.rs:1411-1427`・`tests/codex_cli.rs:536,619-629`・`app/test/preferences.test.ts:647`）の期待値を仕様変更に合わせて更新する。
   - **API 経路の `strip_thinking` 保護（`client.rs:808`）**：`codex.rs:555`・`agy.rs:424` と同じく、構造化出力で妥当な JSON が返っている場合は自由文用 `strip_thinking` をスキップし、JSON 値中のリテラル `</think>` による誤切断を防ぐ。
4. **統一された有限 HTTP 400/422 フォールバック状態機械（`crates/scn-core/src/ai/client.rs`）**
   - `prompt_cache_key`（OpenAI）・`cache_control`（Anthropic）・`strict: true`（OpenAI）の 3 機能に対し、個別の ad-hoc リトライではなく **単調降格する 1 つの非再帰ループ** を実装する：
     - エラー応答の JSON（`error.param`・`error.code`・`error.message`）から原因を特定できる場合は該当機能のみを無効化して再送する（認証 401/403・文脈超過・`max_tokens`・モデル不正・無関係な `effort` の 400 は **絶対に再送しない**）。
     - 原因が曖昧で OpenAI に `prompt_cache_key` と `strict: true` が同時に載っている場合は、`prompt_cache_key` → `strict: true`（非 strict `json_schema` へ降格）の順で最大 2 回まで降格する。
     - 毎試行前に `cancel` を確認する。降格再送が通信エラー（`Connect`/`Timeout`）で落ちた場合は **初回のマスク済み HTTP 400/422 エラーを保持して返す**（単発モックや切断サーバーで原因を隠蔽しない）。
     - 最終失敗時の構造化出力ヒント文はプロバイダ別に正確に使い分ける（OpenAI：`response_format`／Anthropic：`output_config.format`）。
     - 同一プロセス内で `(endpoint, model)` ごとに降格結果（非 strict 等）を記憶する軽量キャッシュ（テストからリセット可）を設け、バッチ実行で毎シーン 400 往復する無駄を防ぐ。
5. **構造化出力有効時のプロンプト重複例示の整理（`crates/scn-core/src/ai/context.rs`）**
   - 指示関数は `task: &AiTask` と `structured: bool` を受け取り、`is_skeleton(task)` および `DiffScope::Selection` を正しく分岐する：
     - `DiffScope::Selection` + `structured == true`：専用の `SELECTION_DIFF_INSTRUCTION_STRUCTURED` を渡し、`{"proposals": [{"line": "selection", ...}]}` 形式と `"line": "selection"` 固定・見出し/行ID禁止・段落字下げ保持を矛盾なく指示する。
     - その他の JSON タスク + `structured == true`：冗長な JSON テンプレートや矛盾する NDJSON 指示（「1行に1つの JSON」「何も返さない」）を除き、**最上位キーと項目キーを示す 1 行**（`response_format` を通知なしに無視する一部互換サーバーへの保険）＋ドメイン規約（`^` 抜き行 ID・指摘無しは空配列・該当しない任意項目は `null`・タスク依頼文の個別形式指定よりこの JSON 構造を優先すること［`concept_questions.yaml` との衝突解消］）を簡潔に渡す。
     - `structured == false`（および Claude Code CLI）：従来どおり具体 JSON 例示付き指示を使う（`Entries` はオブジェクト形式・配列形式ともパーサが受理するため非構造化では従来表記を維持）。

**完了条件**
- [x] 全 11 種 JSON タスクについて `strict_schema` と `anthropic_schema` の両方が `Some(...)` になり、再帰的不変条件（全 object の `additionalProperties: false`、`anyOf` と `type`/`items`/`properties`/`enum` の非同居、配列 `items` と `enum` の保持）と代表 JSON インスタンス検証を通るテストがある
- [x] Anthropic API で `effort`＋`structured_output` 同時指定時に単一 `output_config` へ統合されるテストと、Anthropic `sends_structured_output`・`ai_prepare` 同期テストがある
- [x] 統一 400/422 フォールバック状態機械（`prompt_cache_key`＋`strict` 併用・非 strict 降格成功・両方失敗時ヒント・文脈超過/認証の非リトライ・通信失敗時の初回エラー保持・マルチリクエストモック）のテストがある
- [x] `DiffScope::Selection` × 構造化オン、`concept_questions` × 構造化オン、`parse_entries_draft` の配列／オブジェクト／`null`／重複キーの回帰テストがある
- [x] API 経路でのリテラル `</think>` を含む構造化 JSON 保護の回帰テストがある
- [x] 独立テストターゲット（`claude_code`・`codex_cli`・`agy_cli`）を含む全関連テストが通る

---

### T6-04 JSON パース失敗時の 1 回自動修復リトライ（全系統共通）

**目的**：ローカル LLM・クラウド API・外部 CLI のいずれでも、構造化出力オフ時や出力崩れ（末尾カンマ・閉じ括弧欠落・コードフェンス崩れ・誤キー名等）で JSON パースに失敗した際、安全境界と fail-closed 原則を保ちながら 1 回だけ軽量リトライして救済する。

**設計**
1. **ドメインフィルタ前の共通パース分類（`ParseReport`）**
   - `crates/scn-core/src/ai/repair.rs` を新設し、全 11 JSON タスクのパーサから **ドメインフィルタ（`DiffScope`・`target_keys`・`ideas` 存在確認・構造行除外）を掛ける前段階** の判定を統一分類する：
     - `ValidItems`：JSON 構文・スキーマ抽出を通過した有効項目が 1 件以上ある（後段のドメインフィルタで 0 件になっても **絶対にリトライしない**）。
     - `ExplicitEmpty`：正当な空 JSON コンテナ（`[]`・`{"findings": []}` 等、読めなかった要素 0 件）、または構造化オフ時の `Findings` 空応答（**絶対にリトライしない**）。
     - `MalformedItems`：JSON コンテナは認識できたが、要素が 1 件以上あるのに 1 件もスキーマ抽出を通らなかった（例：`{"findings":[{"msg":"..."}]}` の誤キー名、`Concept` の未知キーのみオブジェクト、`Entries` の全件キー不正）。
     - `Unrecognized`：非空テキストが JSON として読めなかった（閉じ括弧欠落・末尾カンマ・JSON 周辺崩れ等）。
2. **厳格な発動条件（誤爆防止・fail-closed 絶対維持）**
   - **リトライを禁止する終端状態（最優先で除外）**：
     - 応答テキスト（`strip_thinking` 後）が空（空応答には修復材料がなく、文脈無しリトライでは捏造か誤った「問題なし」になるため絶対に修復しない）。
     - OpenAI `refusal`（`delta.refusal` / `message.refusal` を新設抽出して保持）・`content_filter`・`ThinkingOnly`・`stop_reason == "length" | "max_tokens"`（途中切れで後ろの項目が欠落しているため、通知なしに切り詰めて「完品」扱いしない）。
     - `ParseReport::ValidItems`（部分成功を含む）または `ParseReport::ExplicitEmpty`。
   - **発動条件**：上記除外に該当せず、`ParseReport::MalformedItems` または `ParseReport::Unrecognized`（非空テキストあり）のときのみ 1 回だけ発動する。
   - **クラウド送信前確認（`confirm_before_send`）との整合（設計判断 #4）**：
     - `confirm_before_send == true` の接続先では、ユーザー確認済みの内容以外を黙って送らない原則（D093・D094）に従い、確認画面に「JSON が読めないとき同じ接続先へ 1 回だけ整形リトライする」旨を明示して許可に紐づける（または `confirm_before_send == true` のときは自動修復を無効化する）方針を合意して D102 へ記録する。
3. **軽量修復リクエストの組み立てと結果検証**
   - 作品全文脈は再送せず、同一接続先へ最小構成で 1 回だけ送る：
     - `system`：元の応答を事実・意味を変えず有効な JSON へ整形する専用指示（`DiffScope::Selection` 時は `"line": "selection"` 規約を明記）。欠落項目や新しい事実を創作しないことを明記。
     - `user`：① 失敗診断（`serde_json` エラー箇所や不足必須キー）、② 期待 JSON Schema（タスク単位のコンパクト形式）、③ `<broken_output>...</broken_output>` で区切った元の壊れた応答テキスト。
     - **切り詰め禁止の安全予算チェック**：`repair_system + schema + diagnostic` の見積もりトークンを `limit` から差し引き、**元の壊れた応答が切り詰めなしで収まる場合のみ** 修復を実行する（収まらなければ通知なしに切り詰めず修復を見送り、初回結果を維持する）。
     - `schema`：`effective_output_schema(conn, task)` により接続先が構造化出力対応なら修復リクエストにもスキーマを付与する。
     - 修復呼び出しにも `ensure_answer` を通す。
   - **修復結果の採用条件（fail-closed）**：
     - **修復後の結果が `ParseReport::ValidItems`（有効項目 1 件以上）になった場合のみ修復結果を採用**する。
     - 非空の壊れた応答が修復後に空配列（`{"findings": []}` 等）へ化けた場合は **絶対に採用せず**、初回の `unread` をそのまま維持する（`impact.rs:2294` の「読めない応答を『矛盾なし』にしない」不変条件を 100% 死守する）。
     - 書き込みを伴うタスク（`Concept`・`Entries`）が修復で救済された場合は `RunOutcome.repaired == true` に加え、フロント側（`useAiWorkflow.ts`）および `auto.rs` で自動書き込みせず必ず人の確認（提案カード）へ回す。
   - **トークン合算・進捗分離・透過表示**：
     - 修復呼び出しが発生した場合、成否にかかわらず実際に課金された `Usage` を `Usage::accumulate` で合算する。
     - `RunOutcome` に `pub repaired: bool`（修復採用成功）と `pub repair_attempted: bool`（修復試行有無）を追加し、UI に「JSON 自動修復（1回リトライ）」を表示する。
     - 修復呼び出し中は `on_text` へ壊れた初回テキストと連結されないよう別試行（または `ai-run-progress` の `attempt` / `phase: "repairing"` イベントで表示を分離）として扱い、Wave 1 のストリーミング表示（`T6-05`）を汚染しない。
     - `auto.rs` 専用の `Meter::call_repair` を設け、`Halt::Budget` 超過時はスキップ・`Halt::Cancelled` のみ即中断（書き込み直前にも `cancelled()` を再確認）・その他の失敗は初回結果へ安全に戻し、`inspect()` で読めなかった指摘は通知なしに「問題なし」にせず `issues` へ明示記録する。

**完了条件**
- [x] 壊れた JSON（閉じ括弧欠落・末尾カンマ・誤キー名 `{"findings":[{"msg":"..."}]}`・`Concept`/`Entries` 未知キーのみ等）で 1 回だけ軽量リトライが行われ、修復成功時に採用・`Usage` 合算・`repaired == true` になる結合テストがある
- [x] 正当な空結果（`{"findings": []}` 等）、部分成功（1 件以上有効）、ドメインフィルタ後 0 件（`DiffScope`・`target_keys`・未知メモ）、空応答、拒否、`length` 途中切れではリトライが発動しない回帰テストがある
- [x] 修復モデルが `{"findings": []}` を返しても fail-closed で採用せず初回の `unread` を維持する回帰テストがある
- [x] `auto.rs` で修復失敗時に全体が停止しないこと、キャンセル直前に書き込みが起きないこと、消費トークンが必ず合算されることの回帰テストがある

---

## Wave 0 設計判断（着工前確認項目 → 合意後に D102 へ記録）

`/tri-review` の結果も踏まえ、Wave 0 着工前に以下の **6 点** を確認したい（すべて推奨案で進めてよいか）：

1. **固定プレフィックス構成（`PrefixMode`）の適用範囲（T6-01）**
   - **推奨案**：単発実行（`assemble()` 既定）は **`Compact`（従来のシーン絞り込み：登場キャラ・言及用語・対象ルートあらすじのみ）を維持**し、データ送信範囲・単発コスト・`EntryContext` 説明の整合を守る。全キャラ／全用語／全あらすじを先頭に固定展開する **`FixedPrefix`** は、再利用が確実な **自律実行（`auto.rs`）・要約一括更新（`adopt.rs`）・Wave 2 一括バッチ点検（`T6-10`）・並列比較（`T6-09`）・Wave 3 一括翻訳（`T6-11`）** で自動適用する（静的節が削られる場合は自動で `Compact` へ安全フォールバック）。
   - **代替案**：`context_tokens >= 32_768` の接続先では単発実行でも `FixedPrefix` を自動展開する（ただし単発クラウド送信範囲が全キャラ・全用語へ広がり、初回コスト増と `EntryContext` UI・既存テスト 20+ 件の書き換えを伴う）。
2. **OpenAI 互換 API への `prompt_cache_key` 送信条件（T6-01）**
   - **推奨案**：ローカル／LAN 接続（`!conn.cloud`）および非 OpenAI 互換クラウド（Gemini OpenAI 互換・Groq 等）には送らず、**HTTPS の OpenAI 公式ホスト（`api.openai.com`・`*.openai.com`・`*.openai.azure.com`、ドット境界厳格照合）のみ既定送信**＋統一 400/422 フォールバック状態機械で安全降格する。
   - **代替案**：クラウドの OpenAI 互換すべてにまず送信し、400/422 を返したホストだけ自動降格＋プロセス内記憶する（ローカルには送らない）。
3. **`entries` スキーマの strict 化と既存 Anthropic 設定の扱い（T6-03）**
   - **推奨案**：`entries_schema()` の `fields` を閉じた配列 `[{"key": string, "value": string|number|boolean|array}]` にして全 11 JSON タスクを strict 対応（パーサは配列形式・旧オブジェクト形式・`null` すべて互換）。Anthropic API でも構造化出力（`output_config.format`）を解禁し、既存の `structured_output = true` 設定（これまで無視されていたもの）はそのまま有効化する。OpenAI API の `strict: true` が 400/422 で拒否されたら非 strict へ自動降格＋プロセス内記憶する。
   - **代替案**：`entries` の `fields[].value` を `string` 単独（改行区切りリスト文字列）にして `anyOf` を排除し、パーサ側で数値・真偽値・リストへ変換する。
4. **JSON 自動修復リトライの方式と `confirm_before_send` 時の扱い（T6-04）**
   - **推奨案**：全文脈を再送しない **軽量リトライ（非空の破損出力が切り詰め無しで収まる場合のみ、エラー箇所＋スキーマ＋壊れた応答を 1 回送信。有効項目 1 件以上が得られたときだけ採用し、空配列への化けは絶対に採用しない）**。`confirm_before_send == true` のクラウド接続では、**確認画面に「応答 JSON が崩れたとき同じ接続先へ 1 回だけ整形リトライします」と明記して確認に含める**。修復で救済された `Concept`/`Entries` は自動書き込みせず人の確認（提案）へ回す。
   - **代替案**：`confirm_before_send == true` のクラウド接続では自動修復リトライ自体を行わない（毎回確認の厳格解釈を優先）。
5. **キャッシュヒット数の `Usage` 集計と UI 表示（T6-02）**
   - **推奨案**：全 5 系統で `input_tokens` を「キャッシュ読取・書込を含む総入力トークン数」に統一し、`cached_input_tokens` と `cache_creation_input_tokens` を内数として保持（OpenAI の `cache_write_tokens` も取得）。UI はキャッシュヒット（または作成）が 1 以上のときだけ括弧書きで割合付き表示（例：`入力 12,400（キャッシュ 9,800 / 79%）・出力 420 トークン`）。
6. **自律実行（`auto.rs`）のトークン上限（`budget.tokens`）におけるキャッシュ読取分の扱い（T6-02）**
   - **推奨案**：キャッシュ読取分（`cached_input_tokens`）はコストが大幅に低く（Anthropic 10%・OpenAI 50% 等）、固定プレフィックス導入で上限に早く達してしまわないよう、**上限判定はキャッシュ読取を除いた実質消費（`input_tokens - cached_input_tokens + output_tokens`）で行い、UI 表示は総数＋キャッシュ内数を併記する**。
   - **代替案**：従来どおりキャッシュ読取を含む `input_tokens + output_tokens` の総数で上限判定する。

---

## Wave 1 詳細仕様（AI 共作ループと修正動線の完成：T6-05〜T6-06）

Wave 1 は、Wave 0 で底上げした AI 実行基盤（固定プレフィックス・構造化出力・自動修復）の上で、① 結果カードからその場で「一言足して作り直す（軽量 1 往復リファイン）」＋リアルタイムのストリーミング途中表示（`T6-05`）、② 既存の全 AI 指摘カードおよび検証画面（`scn check` 段階 1・2）からの 1 クリック修正案生成（`T6-06`）を完成させる。

> **設計原則（3 者並列 `/tri-review` 反映済み）**：
> - `route` 引数を過負荷せず、**`fix_hint: Option<FindingFixHint>`** と **`refine: Option<RefineRequest>`** を直交する独立引数として `ai_prepare` / `ai_run` へ追加し、単一の解決ヘルパー `resolve_prepared_task`（`task_for` → `apply_fix_hint` → `apply_refine`）で組み立てて `content_digest` を 100% 一致させる。
> - 実行時に不変の **`WritePolicy`（`"auto" | "propose"`）** と **`RunOrigin`（通常／指摘修正／診断修正の識別）** を導入し、`refine != null`・`fixHint != null`・修正起点の実行は **出力種別や自動修復の有無を問わず強制的に `"propose"`（自動書き込みゼロ）** とする。
> - すべての Wave 1 変更系・Undo 系コマンドに **`expected_session_id`** 検証と原子的出自ロールバック（書込前出自取得・失敗時ファイル巻戻し）を組み込み、作品切替・未保存編集・IME 変換中・別ウィンドウ競合によるデータ破壊を構造的に防ぐ。

### T6-05 結果カードからの「一言足して作り直す（軽量 1 往復リファイン）」＋ ストリーミング途中表示

**目的**：重い独自チャット DB を持たずに「出してもらった案に一言足して作り直す」共作ループを主要結果カード全体へ広げ、さらに実行中の応答をリアルタイムに可視化して待ち時間の体感と安心感を大きく引き上げる。

**設計**
1. **軽量 1 往復リファインのコア契約（`crates/scn-core/src/ai/refine.rs` 新設）**
   - 既存のタスク別 `route` JSON（`PlotRequest`・`FieldCandidatesRequest`・`RephraseSelectionRequest`・`ContinueSceneRequest`・`IdeaRequest` 等）や `EditorSelectionSnapshot` のキーを壊さないよう、直交するオプション型 `RefineRequest` を定義する：
     ```rust
     #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
     pub struct RefineRequest {
         /// 直前の生成結果（整形済みテキストまたは選択した 1 案。空禁止・接続先の入力予算に応じた上限［最大 6,000 文字、8K モデルは概ね 2,000 文字相当］）。
         pub previous: String,
         /// 作者からの短い追加指示（例：「もう少し皮肉っぽく」「3行短く」。空禁止・最大 1,000 文字）。
         pub instruction: String,
         /// 複数案のうち特定 1 案をベースにする場合のラベル（任意・最大 120 文字）。
         #[serde(default)]
         pub target_label: Option<String>,
         /// スタブ下書きリファイン時に元の未書込スタブ本文を文脈へ使うための識別（後述）。
         #[serde(default)]
         pub stub_base_scene_text: Option<String>,
     }
     ```
   - `ai_prepare` および `ai_run`（`app/src-tauri/src/ai/tasks.rs`）へ `refine: Option<RefineRequest>` と `fix_hint: Option<FindingFixHint>` を追加する（既存呼び出しはどちらも `None` で完全後方互換）。
   - `apply_refine(task: &AiTask, refine: &RefineRequest, budget_limit: usize) -> Result<AiTask, String>` は `task_for` → `apply_fix_hint` の **後段** で適用する：
     - **改行・制御文字・区切り安全化**：`\r\n`/`\r` を `\n` に正規化し、`\n`・`\t` は許可しつつ非空白制御文字（`\0`・`\x1b` 等）を拒否。`previous`・`instruction`・`target_label` に含まれない動的ユニーク区切り（衝突回避フェンス、または JSON 文字列化ブロック）で囲み、`</previous_output>` や偽装見出しによるプロンプト境界突破を防ぐ。
     - **接続先予算連動チェック**：`previous` の許容上限を接続先の入力上限（`limit`）に応じて計算し、8K 等の小規模モデルで文脈全体＋スキーマを圧迫しすぎる場合は「1 案だけ選んでリファインしてください」と明示案内する。またリファイン追記により初回より多く文脈節が削られた場合は `assembled.notes` に明示通知する。
     - **安全境界とキャッシュ効率**：`task_for` の後段で適用するため、`character_overhaul` の `keep_keys`・`rephrase` の `DiffScope::LineIds`/`DiffScope::Selection`・`target_entry`・`target_route`・`target_at` の全制約がそのまま効く。文脈構成・トリミングが変わらない範囲では `system` と `# 文脈` の静的プレフィックスが前回実行とバイト一致し、暗黙キャッシュが効く。
     - **`content_digest` と確認キーの分離**：フロントでは **不変ターゲットスナップショットキー**（元 `request`・`EditorSelectionSnapshot`・`PlotAt`・`keep_keys`・対象エントリ・シーン）と **クラウド確認キー**（元 `request`＋`refine`＋`fixHint`＋`destination` の組）を分離し、追加指示の 1 文字変更でも古いクラウド確認を即無効化する。
2. **リファイン対象の全 8 種結果カードと書き込み安全策**
   - 共通 UI コンポーネント `RefineBar`（短い 1 行入力＋既存 `isComposingKey` による `nativeEvent.isComposing || keyCode === 229` 変換中 Enter 送信防止＋実行中無効化＋クラウド確認フロー）を新設し、以下の 8 種結果カードへ配置する：
     1. **深掘り候補／見直し案（`field_candidates`）**：`CharacterDevPanel`・`CharacterOverhaulTab`（全体または 1 案を選んでリファイン。元エントリ・`keep_keys`・対象キーをスナップショット継承）
     2. **続き候補（`continuation_candidates`）**：`EditorAiPanel`（全体または 1 案を選んでリファイン。元の `ContinueSceneRequest`・カーソル基準を維持）
     3. **試し掛け合い（`dialogue`）**：`CharacterDevPanel`（掛け合い全文をベースにリファイン）
     4. **選択範囲言い換え・本文差分（`diff`）**：`EditorAiPanel`（親 `run` の不変 `EditorSelectionSnapshot` をリファイン子孫へ引き継ぎ、同一テキスト別位置の衝突やライブ選択上書きを防止）・`ProposalPanel`（`AiScreen`・`FindingFixDrawer`）
     5. **あらすじ下書き・同期（`plot`）**：`PlotAiPanel`・`PlotWorkbench`（**初回自動書込 `PlotDraft::Written` の結果にも `generatedPlot` 本文を保持して `RefineBar` を表示**。リファイン時は常に `writePolicy: "propose"` で `PlotDraft::Proposed` の前後比較として返し、採用＋出自復元付き Undo を提供）
     6. **カード案（`plot_candidates`）**：`PlotAiPanel`・`PlotWorkbench`（元の `PlotAt`［`before`/`after`/`replace`］とルートを親スナップショットから継承）
     7. **アイデア候補（`idea_candidates`）**：`IdeaBrainstorm`（企画画面・プロット画面・AI ワークベンチ）
     8. **スタブ下書き（`draft`）**：`EditorAiPanel`・`AiScreen`
   - **スタブ下書き（`draft_stub`）リファインの専用安全経路（`replace_ai_draft`）**：
     - 初回書き込み成功時、結果スロットとは独立した `stubSnapshots: Map<run, StubDraftSnapshot>` へ `{ sessionId, file, scene, stubBeforeText, afterWriteText, generatedBody, writtenIds }` を保持する（リファイン結果で上書きしない。置換成功後は `afterWriteText`/`writtenIds` のみ更新して `stubBeforeText` を維持し、連鎖リファイン `v1 → v2 → v3` でも一貫して安全に置換できる）。
     - `draft_stub` のリファイン時は、`previous` に行 ID なしの `generatedBody` を渡し、文脈組み立て（`context.rs`）の対象シーンも `stubBeforeText`（スタブ状態）を使うことで、**「維持したい行を行 ID ごと返して `generated_body()` に捨てられる」事故および本文二重送信を構造的に防止**する。また `useAiWorkflow.ts` の `writeDraft` 分岐を `task.output === "draft" && task.level === "generate"` に厳格限定し、`draft_plot` 等が誤流入しないようにする。
     - `refine != null` では自動書き込みを行わず、結果カードにプレビュー案を表示する。「この下書きで置き換える」には新規専用 IPC **`replace_ai_draft`**（既存 `write_ai_draft` は絶対に流用しない）を用意し、ワークスペースロック下で **`expected_session_id`・`refuse_during_auto`・一意シーン・未保存バッファ／競合なし・ディスク本文が `afterWriteText` と完全一致・元の `writtenIds` 一致** を検証してから `stubBeforeText` 基準で新本文を差し込み（辺・構造無変更検証＋新行 ID 付与＋原子的出自記録）、`FileChange` と直前のバージョン（`afterWriteText`）復元用の `PriorLineProvenance`（削除・新規双方の行 ID）を返す。
     - フロントではエディタ `!isComposing`・`!dirty.has(file)`・保存処理中でないことを検証（別ウィンドウ `AI_WINDOW` では未保存／同期未確定なら置換を無効化）し、常に「コピー」フォールバックを提供する。
   - **あらすじ（`draft_plot`）リファインのクリーン本文保持**：`RunResult` にフロントマターを含まない純粋な本文 `plotBody`（`outcome.plot`）を `PlotDraft::Written`・`PlotDraft::Proposed` 双方で保持し、`RefineBar` は常に `plotBody` を `previous` へ渡す（`PlotDraft::Written` のフロントマター混入と `plot/*.md` との文脈二重投入を防止）。
   - **確認プレビュー（`propose_only`）と自動修復（`repaired`）の UI 分離**：`previewConcept`・`previewEntries`・`RunResult` に `previewMode: "propose_only" | "repaired"` を導入し、意図的な確認プレビュー時は `wroteOk: true` と適切な案内文（「確認用の案として表示しています」）を返す（自動修復エラー表示の誤爆を防ぐ）。
3. **リアルタイム ストリーミング途中表示（`crates/scn-core`・`app/src-tauri`・`app`）**
   - **共有ストリーミング思考サニタイザ（`crates/scn-core/src/ai/client.rs`）**：
     - `ThinkTracker` を bool 判定から **セグメント分割器（`Vec<Received>`）** へ刷新し、1 チャンク内に `</think>答え…` が混在しても回答の冒頭を落とさず、タグ判定保留中の `<` が思考タグでなかった場合もそのまま `Text` へ流す。開きタグ無しの単独 `</think>` を検出した場合は `reset: true` で直前までの思考プレビューを破棄し、Anthropic / OpenAI / Claude Code / Codex / AGY の全 5 系統へ共通適用する（妥当な構造化 JSON 内のリテラル `</think>` は壊さない）。
   - **増分（Append）＋全文置換（Replace）対応の進捗プロトコル（`crates/scn-core/src/ai/run.rs`・`codex.rs`・`agy.rs`・`tasks.rs`）**：
     - `StreamPhase`（`Thinking` / `Text` / `Repairing`）と `StreamOp`（`Append` / `Replace`）を持つ `RunProgress` および `run_task_with_progress(...)` を追加する（既存 `run_task` / `run_task_with_options` は互換維持）。
     - **Codex 書き換え対応**：`codex.rs` はアイテム単位で本文を保持し、`item.updated` で prefix 連続性が切れた書き直し・短縮時（`猫 → 犬`・`はい  → はい` 等）に `Replace`（`reset: true`＋正本全文）を通知し、古い途中表示が残らないようにする。
     - **自動修復遷移**：`run.rs` で修復開始時に `attempt = 2, phase = Repairing, reset = true` を通知し、修復中は `phase = Repairing`・`delta = ""`（文字数 `chars` のみ更新、`chars` は試行開始時に 0 へリセット）を維持して「JSON 形式を整えています…」を表示する（修復生 JSON による混線を防止。修復失敗時は正規 `RunOutcome` の初回応答が正本になる）。
     - **Tauri `ai-run-progress` イベント（後方互換維持）**：
       ```ts
       export interface AiRunProgress {
         readonly run: number;
         readonly seq: number;          // 単調増加連番
         readonly attempt: number;      // 1 = 初回、2 = JSON 自動修復
         readonly phase: "thinking" | "text" | "repairing";
         readonly chars: number;        // 現試行の累計受信文字数（attempt 切替で 0 にリセット）
         readonly thinking: boolean;    // 後方互換（phase === "thinking"）
         readonly delta: string;        // reset === true 時は置換全文（空可）、false 時は増分
         readonly reset: boolean;
       }
       ```
     - **終端フラッシュと欠落耐性**：Rust 側は非思考テキストを 100ms 間隔（または 1,024 バイト到達・フェーズ／試行切替・正常完了直前）で必ずフラッシュし、キャンセル時は未送信バッファを破棄する。フロント `useAiWorkflow.ts` は `lastSeqRef`（`run` 開始ごとに 0 へ初期化）で `run === taskRun.current && attempt >= prevAttempt && seq > lastSeqRef.current` のみ受理し、`attempt` 増加時は暗黙リセット、欠番時は最新スナップショットまたは完了時 `RunOutcome` へ安全復帰、表示バッファはサロゲートペアを割らない形で最大 64 KiB に上限管理する。
   - 共通コンポーネント `StreamingPreview` を全実行面（`QuickRun`・`AiScreen`・`EditorAiPanel`・`AiWindow`・`PlotAiPanel`・`PlotWorkbench`・`IdeaBrainstorm`・`CharacterDevPanel`・`FindingFixDrawer`）の実行中表示へ組み込み、ユーザーが上へスクロールしたら自動追従を止め、完了した瞬間に確定結果カードへ差し替える。

**完了条件**
- [x] `apply_refine` の入力検証（`\n`/`\t` 許可・制御文字拒否・`target_label` 上限・接続先予算連動チェック・衝突回避区切りによる `</previous_output>` インジェクション防御）・`content_digest` 反映・`keep_keys`/`DiffScope` 維持の Rust 結合テストがある
- [x] `replace_ai_draft`（`expected_session_id`・未保存/競合拒否・ディスク一致・辺無変更・行 ID 付き応答で行消失ゼロ・原子的出自記録と Undo）および `draft_plot` 初回書込後リファインの結合テストがある
- [x] `ThinkTracker` 分割チャンク／偽タグ、Codex 途中書き直し（`Replace`）、修復遷移（`attempt: 2, phase: repairing`）、終端フラッシュ、キャンセル破棄の Rust テストがある
- [x] フロントの `StreamingPreview` 状態機械（`seq` 順序・欠番・`attempt` リセット・完了後遅延イベント破棄・64 KiB 上限）、`RefineBar` の `isComposingKey`（`isComposing` + `keyCode === 229`）、不変スナップショット継承、確認キー分離のテストがある

---

### T6-06 全指摘カード＆検証診断（段階 1・2）からの 1 クリック修正案生成

**目的**：フェーズ5 Wave 1（T5-05）で影響確認に導入した「指摘 → 対象に応じた修正案生成 → 比較 → 採用 → 出自巻き戻し付き Undo」動線を共通基盤化し、既存の全 AI 指摘カードおよび検証画面（`scn check` 段階 1・2）の主要診断へ横展開する。

**設計**
1. **新組み込みタスク `finding_fix_scene`・`FindingFixHint`・コア診断適合解決器（`crates/scn-core`）**
   - `crates/scn-core/templates/ai/finding_fix_scene.yaml` を新設し、`crates/scn-core/src/scaffold.rs` の `TEMPLATES`（37 → 38、`builtin_task_templates()` が 29 組み込みタスクを返す；`samples/houkago/` の 19 サンプル一致テンプレートと `samples/` 自体は一切変更しない）へ登録する。既存テストの組み込み数（28→29・`houkago` 29→30）・`app/src/ai/workbench.ts`・`scn ai context finding_fix_scene`（`--entry` 不要で `--scene` / `--message` 等を受け付ける CLI 対応＋`docs/guide/scn.md`）も同期更新する。
   - `finding_fix_scene` は構造化リクエスト必須タスクとし、`AiScreen` の汎用単発実行からは無効化／案内表示にする（Rust 側でも未指定・不正種別リクエストを無条件拒否）。
   - `crates/scn-core/src/ai/fix.rs`（新設）に以下 3 つを実装する：
     1. **`FindingFixSceneRequest` と `with_finding_fix_scene_request`**：
        - `source`・`scene`（必須・実在検証）・`line`（任意・`^` 除去＋形式検証）・`excerpt`・`code`・`message`（必須）・`hint`・`strict_line_scope: bool`。
        - 常に **`task.target_scene = Some(scene)`** と **`task.target_line = clean_line`** を設定（モデルが別シーンの行 ID を返しても初回・修復ともに必ず除外する）。
        - **`strict_line_scope == true` で `line` が無い・または `scene` 内に実在しない場合は即エラー**とし、有効時のみ `task.diff_scope = Some(DiffScope::LineIds(vec![line]))` を設定する。
        - `W203` 時は「改行で行を分けず、1 行のまま短くするか `{p}` で改ページする」、`W506` 時は「選択肢行の条件と文面のみを見直し、行き先や構造を壊さない」ことを明示指示する。
     2. **`FindingFixHint`（`route` から独立した型付き補足引数）**：
        - `draft_concept`・`draft_entries`・`branch_ideas`・`plot_sync`・`character_overhaul` へ「どの指摘／診断を直すための案か」（診断コード・メッセージ・期待エントリ型/ID・期待誘導先シーン等）を `task.prompt` 末尾へ安全に追記する（`route` の既存意味を一切壊さない）。
        - `draft_entries` に期待する `(target_type, target_id)` が指定された場合は返却候補をその 1 件へ絞り、無関係なエントリの混入を防ぐ。
        - `character_overhaul` が `W805`・`W806`・`W703` の参照項目（`ref<T>` / `ref<scene>`）を直す際は、実在する有効な参照先 ID 一覧（件数上限付き）を `FindingFixHint` へ自動添付し、`character_overhaul.yaml` の文脈に無い非キャラ型・シーン ID でも正確に有効値を選べるようにする。
        - `finding_fix_scene` が `plot_review`・`thin_branches` 起点で呼ばれる場合は、対象ルートのあらすじ抜粋も `FindingFixHint`（または動的文脈）へ添える。
     3. **コア診断適合解決器（`resolve_diagnostic_fix` / Tauri コマンド `resolve_diagnostic_fix`）**：
        - 文字列の正規表現ではなく **実解析済みの AST・IR・Index・Bible** から診断の正確な修正可否・一意識別子（同一リスト内の複数 `W806` を `(entry_path, field_key, target_type, missing_id)` で完全分離！）・対象行の `^xxxx` 適合性（単一行・非複数行台詞・非重複 ID）・`flowedit::insert_choice` 事前適合性・`W805`/`W806` 対象項目の編集可否（`id`/`name`/`status` 除外）を算出する。
2. **全 AI 指摘カードからの修正案生成マトリクス（共通 `FindingFixDrawer`）**
   - 共通ドロワー `FindingFixDrawer`（展開 → 実行［クラウド確認対応］→ 差分比較 → 必要に応じ `RefineBar` で微調整 → 採用 → 1 手 Undo）を、**すべての AI 指摘レンダラ**へ接続する：
     - `AiScreen.tsx`・`EditorAiPanel.tsx`・**`ContextPanel.tsx`（「このシーン」タブの AI 指摘欄）**・`PlotAiPanel.tsx` / `PlotWorkbench.tsx`・`Concept/AiAside.tsx`。
   - **実行結果の完全分離（`RunOrigin`）**：通常結果（`aiResults`）とは別の `findingFixResults: Map<findingKey, ...>` へ保持し、`QuickRun` は `(origin, taskId)` で自分の実行中状態だけを識別する（複数ドロワー間や通常タブとの上書き・混線を禁止）。
   - **対象種別ごとの自動ルーティング**：
     | 指摘の条件 | 提供する 1 クリック修正アクション | 採用・安全経路 |
     | --- | --- | --- |
     | `!unresolved && scene != null`（`tone_check`・`setting_check`・`wording_check`・`thin_branches`・カスタム `findings`） | **「修正案を出す（本文差分）」**（`finding_fix_scene`、`diff`） | すべて厳格な Rust `adoptProposals`（`blockDirty: true`・`expectedFile`・`expectedScene`・`expected_session_id`）経由で比較・採用・原子的出自＋1 手 Undo（エディタ右パネルの緩いインライン置換は使わない） |
     | `plot_review`（`plot_review.yaml` はルート全体指摘を先頭カードへ紐づけるため） | 主アクション **「あらすじ改訂案を出す」**（`plot_sync` + `fix_hint`、`writePolicy: "propose"`。`scene == null` のルート全体指摘でも実行元 `plot_review` の対象ルートを受け継いで有効化）。`line != null` または非スタブシーンでは副アクション **「シーン本文を直す」**（`finding_fix_scene`） | `PlotDraft::Proposed` 前後比較 → `adoptPlotDraft` → 1 手 Undo |
     | `thin_branches` で `!unresolved && scene != null`（`insert_choice` 事前適合時） | 上記に加え **「分岐案を出す」**（`branch_ideas` + `fix_hint`、`proposals`） | `BranchProposals` → `adoptBranchProposal`（`FileChange`＋出自返却）→ 1 手 Undo |
     | `concept_questions`（`line == null && scene == null`） | **「企画書の追記案を出す」**（`draft_concept` + `fix_hint`、`writePolicy: "propose"`） | `FieldProposals`（自動書込ゼロ・確認採用、採用ごとに `seen` を更新し連続採用衝突を防止）→ `restore_entry_files` 1 手 Undo |
     | `setting_check` で設定側を直したい場合 | 副アクション **「設定DBを直す…」**（対象エントリを選んで `character_overhaul` + `fix_hint`） | 項目差分比較 → 共通 `adoptEntryBatch`＋Undo ヘルパー（`AiWindow`・`AiScreen`・`EditorAiPanel` すべてで同一動作） |
     | `unresolved == true`（本文に存在しない行ID・シーンID） | **修正ボタン無効化（fail-closed）**＋理由明示 | — |
3. **検証画面（`CheckScreen.tsx`・段階 1＆2 診断）からの 1 クリック修正案生成と確定的クイックフィックス**
   - `CheckScreen` 右パネル「選んだ問題（`Detail`）」へ、コア解決器（`resolve_diagnostic_fix`）に基づく正確なアクションを表示する：
     | 診断コード（段階） | アクション | 安全ガード・事前検証 |
     | --- | --- | --- |
     | **`W203`**（はみ出し・段階1）・**`I204`〜`I206`**（表記ゆれ・段階2）・**`W506`**（選べない選択肢・段階2） | **「本文の修正案を出す」**（`finding_fix_scene`、`strict_line_scope: true`） | コアが単一行・非重複 `^xxxx`・`proposal.rs` 適合を確認したときのみ有効（複数行台詞・未保存行・`E304` 不正行 ID は理由表示で抑止）。`W506` 等は採用前にプロジェクト全体を再解析し、新規 `E501`/`W602` や意図しない辺変更を持ち込む案を拒否 |
     | **`W202`**（話者解決不能・段階1） | 未登録話者：① 既存「設定DBに登録」、② **「AI でキャラ設定案を作成」**（`draft_entries` + `fix_hint` + `writePolicy: "propose"` → `create_ai_entry_only`）、③（単一行 `^xxxx` 適合時）「本文の話者表記を直す」（`finding_fix_scene`）。曖昧一致：③ のみ | コアが未登録 vs 曖昧一致を厳密判別。新規エントリ採用は `create_ai_entry_only` で既存エントリへの衝突上書きを禁止 |
     | **`W406`**（全角記号誤入力・段階1） | LLM を呼ばず既存 **`quickfix.ts`（`halfwidthOf`：「半角にする」／`\` で地の文のまま）** を右パネルから 1 クリック実行（`FileChange`＋Undo 対応） | `proposal.rs` は行種別変更を拒否するため確定的修正の方が高速・確実 |
     | **`W805`**（設定DB型不一致）・**`W806`**（`ref<...>` 参照先欠落・段階1）・**`W703`**（伏線回収 `payoff` 欠落・段階1） | 対象項目が編集可能なら **「設定エントリの修正案を出す」**（`character_overhaul`、`keys: [offendingKey]`、非空 `direction`）。`W806` で参照先が実在する作成可能な設定 DB 型のときは **「欠落エントリを AI で下書き」**（`draft_entries` + `fix_hint` + `writePolicy: "propose"` → `create_ai_entry_only`）も提示 | `id`/`name`/`status`・`scene` 参照・未定義型には作成不能ボタンを出さない。リスト内複数 `W806` を `(entry, field, target, id)` で完全識別 |
     | **`W702`**（本文エンディングが企画書に無い・段階1） | **「企画書エンディング追記案を出す」**（`draft_concept` + `fix_hint` + `writePolicy: "propose"`） | 配列全置換による既存 `endings` 消失を防ぐため、**診断対象 1 件だけを既存 `endings` 配列末尾へ安全マージする専用採用（`append_concept_ending`）** で差分比較・競合検知・Undo を行う |
     | **`W503`**（行き止まり・段階1）・**`W504`**（到達不能・段階1）・**`W505`**（エンディング未着循環・段階1） | `W503`・`W505` は対象シーンが `flowedit::insert_choice` 事前適合を通過するときのみ **「つなぎの分岐案を出す」**（`branch_ideas` + `fix_hint`）。`W504` は到達可能シーンから「接続元シーン」を選ばせ、`target = 診断対象シーン` に制約した分岐案を生成 | `insert_choice` 不可（無条件ジャンプ終端等）のシーンでは理由を表示して抑止。採用前に辺検証 |
     | **`W701`・`W508`・`W704`・`E201`・機械的構文/行ID/設定エラー（`E102`〜`E114`・`E301`〜`E304`・`E801`〜`E803` 等）** | AI 修正ボタンは出さず、既存の確定的な修正方法・経路情報・該当箇所ジャンプを案内 | 現行の行 ID 置換・スタブ追加契約では安全に完結しないため、失敗する偽ボタンを置かない |
4. **採用経路ごとの原子的出自・セッション保護・Undo 契約表（全経路統一）**
   | 採用経路 | 専用 / 拡張コマンド | `expected_session_id` | 変更前＆出自の返却 | 復元コマンド（1 手 Undo） |
   | --- | --- | --- | --- | --- |
   | 本文行差分（`diff`） | `adopt_proposals`（＋採用前プロジェクト意味検証） | 必須 | `changes` + `prior_line_provenance`（読取不能時は fail-closed、出自追記失敗時は本文ロールバック） | `restore_files_with_provenance` |
   | スタブ下書き置換（`draft` リファイン） | **`replace_ai_draft`**（新設） | 必須 | `changes` + 削除・新規双方の `prior_line_provenance` | `restore_files_with_provenance` |
   | 分岐提案ノード（`proposals`） | `adopt_branch_proposal`（`changes` + `prior_line_provenance` 返却へ拡張） | 必須 | `changes` + `prior_line_provenance` | `restore_files_with_provenance` |
   | あらすじ改訂（`plot`） | `adopt_plot_draft`（既存） | 必須 | `changes` + `prior_field_provenance` | `restore_files_with_provenance` |
   | 設定エントリ項目（`field_candidates`） | `adopt_entry_batch`（既存） | 必須 | `changes` + `prior_field_provenance` + `undoId` | `restore_entry_files` |
   | 企画書項目・`W702` エンディング追記 | `adopt_field_proposal`（`before` + `prior_field_provenance` 返却へ拡張）／**`append_concept_ending`**（新設） | 必須 | `changes` + `prior_field_provenance` | `restore_entry_files` |
   | AI 新規エントリ作成（`PendingEntriesPanel`） | **`create_ai_entry_only`**（新設：既存衝突は必ず拒否） | 必須 | 作成ファイルパス・`after` 本文・出自 | **`undo_created_entry`**（ディスク一致検証付き削除＋出自ロールバック） |
   - **検証画面の永続 Undo バナー**：採用で診断が解消（段階 1 再解析で一覧から消滅／段階 2 レポート破棄）されても Undo ボタンが消えないよう、Undo 履歴は `CheckScreen.Detail` より上位（作品セッション＋採用 ID 単位）で保持し、画面上部バナーからいつでも 1 クリック Undo → 診断復帰できるようにする。
   - **エディタ右パネルの既存言い換えインライン適用（`Editor.tsx`）の厳格化**：ID 付き行のインライン置換でも空でない `expectedBefore` 一致と行種別無変更を必須化する。

**完了条件**
- [x] `finding_fix_scene` 組み込み登録（`scaffold::TEMPLATES` 38 件・組み込み 29 件・`houkago` 30 件・サンプル一致 19 件維持・`samples/` 無変更）、`target_scene`/`target_line`/`strict_line_scope` 強制（初回＋修復のシーン外行 ID 拒否）、`scn ai context finding_fix_scene`、`docs/guide/scn.md` のテストがある
- [x] `resolve_diagnostic_fix` の全対象コード（`W203` 単一行 vs 複数行、`I204`〜`I206`、`W202` 未登録 vs 曖昧、`W506` 再解析ガード、`W805`/`W806` 複数リスト参照分離・編集可否・`scene`/未定義型除外、`W703` `payoff`、`W702` 安全追記マージ、`W503`〜`W505` `insert_choice` 事前検証、`W406` クイックフィックス、`W701`/`W508`/`W704`/構文エラー非表示）の Rust 結合テストがある
- [x] `create_ai_entry_only`（既存衝突拒否＋作成 Undo）、`append_concept_ending`（既存配列非破壊＋競合拒否）、`adopt_branch_proposal` / `adopt_field_proposal` の `FileChange`＋出自返却、全変更系コマンドの `expected_session_id` 拒否、出自追記失敗時ファイルロールバックの故障注入テストがある
- [x] `FindingFixDrawer`（`AiScreen`・`EditorAiPanel`・`ContextPanel`・`PlotAiPanel`・`AiAside`・`CheckScreen` 全画面）の `WritePolicy::propose` 強制、`RunOrigin` 分離、`plot_review` 主アクション、未解決 fail-closed、検証画面の診断消滅後も残る Undo バナーのフロントテストが通る

---

## Wave 1 設計判断（着工前確認項目 → 合意後に D103 へ記録）

3 者並列 `/tri-review` の検証結果も踏まえ、Wave 1 着工前に以下の **5 点** を確認したい（すべて推奨案で進めてよいか）：

1. **軽量リファインの依頼形式・予算・連鎖方針（T6-05）**
   - **推奨案**：重いチャット履歴 DB は持たず、`ai_prepare`/`ai_run` に独立の任意引数 `refine: { previous, instruction, target_label }`（および修正用 `fix_hint`）を追加し、単一ヘルパー（`task_for → fix_hint → refine`）で動的サフィックスへ安全区切り付きで 1 往復分だけ追記する（既存 `route`・`keep_keys`・`DiffScope`・静的プレフィックスキャッシュを維持）。`previous` の上限は接続先の入力予算に連動させ（最大 6,000 文字、8K モデルは概ね 2,000 文字相当）、超過時は 1 案選択を案内。最新結果から何度でも 1 往復リファインを連鎖可能。
   - **代替案**：直近 2〜3 往復分のやり取りをセッション内配列に積んで毎回すべて送る。
2. **書き込み系結果（`draft_stub`・`draft_plot`・`draft_concept`・`draft_entries`）のリファイン／修正時の書き込み安全策（T6-05・T6-06）**
   - **推奨案**：実行時に `WritePolicy`（`"auto" | "propose"`）を中央管理し、**リファイン実行・指摘修正・診断修正は出力種別や自動修復の有無を問わず強制的に自動書き込みゼロ（確認プレビューのみ）** とする。`draft_stub` の置換には専用コマンド `replace_ai_draft`（`expected_session_id`・未保存/競合なし・ディスク一致・元スタブ基準で文脈再構築して行消失を防止・1 手 Undo 付き）を新設し、手編集済みや別ウィンドウ未保存時は上書き拒否＋コピー導線とする。新規エントリ採用も専用 `create_ai_entry_only`（既存衝突拒否＋作成 Undo）で行う。
   - **代替案**：`draft_stub` のリファインは常にコピー専用とし、本文置換コマンドは設けない。
3. **ストリーミング途中表示の仕様（思考分離・Codex 書き直し・JSON タスク）（T6-05）**
   - **推奨案**：`ThinkTracker` をセグメント分割へ刷新して思考タグ境界の冒頭欠落・漏洩を根絶し、`ai-run-progress` へ `seq`・`attempt`・`phase`（`thinking`/`text`/`repairing`）・`delta`・`reset`（増分 `Append`＋Codex 書き直し／修復切替の全文 `Replace`）を追加（100ms 間隔バッチ＋終端フラッシュ＋キャンセル破棄）。自由文タスクは通常高さ、JSON 出力タスクもコンパクトなスクロール枠で受信途中経過を表示し、完了時に確定カードへ即置換する。
   - **代替案**：JSON タスクは文字数とフェーズ表示のみとし、本文ストリーミングは自由文タスクだけに限定する。
4. **全 AI 指摘カードからの修正案生成タスクと画面カバレッジ（T6-06）**
   - **推奨案**：新組み込みタスク **`finding_fix_scene`**（`scaffold::TEMPLATES` 登録・`samples/` および既存 19 サンプル一致テンプレートは無変更、`target_scene`/`target_line`/`strict_line_scope` 厳格強制、汎用単発実行は抑止）を追加し、`AiScreen`・`EditorAiPanel`・`ContextPanel`・`PlotAiPanel`/`PlotWorkbench`・`Concept/AiAside` の全指摘レンダラへ共通 `FindingFixDrawer`（`RunOrigin` で通常結果と完全分離）を接続する。`plot_review` は「あらすじ改訂案（`plot_sync`）」を主アクションとし、すべての採用を厳格な Rust コマンド＋`expected_session_id`＋原子的出自 Undo へ統一する。
   - **代替案**：新タスクを追加せず既存 `rephrase` を流用する（ただし `variables`・`terms` が文脈に入らず、`setting_check` や分岐指摘で根拠が不足する）。
5. **検証画面（`scn check` 段階 1・2）からの修正対象マトリクスと非 AI クイックフィックス（T6-06）**
   - **推奨案**：Rust コアの診断適合解決器（`resolve_diagnostic_fix`）により、実際に安全・確実に採用できる診断だけに絞って右パネルから 1 クリック修正を提供する：
     - **本文行差分（`finding_fix_scene`、`strict_line_scope: true`）**：単一行 `^xxxx` 適合の `W203`（改行なし短縮／`{p}`）・`I204`〜`I206`・`W506`（採用前再解析ガード付き）・`W202`（曖昧／誤記）
     - **確定的クイックフィックス（LLM 不要）**：`W406`（全角記号 → 既存 `quickfix.ts` で 1 クリック半角化／`\` エスケープ）
     - **設定 DB・企画書**：`W202` 未登録話者（`draft_entries` → `create_ai_entry_only`）・`W805`/`W806`/`W703`（`character_overhaul`、`W806` 実在型のみ新規案可）・`W702`（既存配列を壊さない単一エンディング追記 `append_concept_ending`）
     - **分岐構造（`branch_ideas`、`insert_choice` 事前適合時のみ）**：`W503`・`W504`（到達可能シーンから接続元を選択）・`W505`（末尾選択ブロック時）
     - **案内・ジャンプのみ**：`W701`・`W508`・`W704`・機械的構文／行 ID／設定ファイルエラー（破綻する偽ボタンを出さない）。採用後に診断が消えても Undo できるよう、検証画面上部に永続 Undo バナーを設ける。
   - **代替案**：`W701` 用の `@エンディング` 挿入コマンドや `W508` 用の無条件選択肢追加コマンドまで Wave 1 で同時新設する（スコープが拡大し、フロー編集仕様の追加設計が必要）。

---

## Wave 2 詳細仕様（役割別モデル運用・履歴永続化・並列比較 ＋ 一括バッチ点検：T6-07〜T6-10）

Wave 2 は、Wave 0 の固定プレフィックス＋キャッシュ計測・構造化出力・自動修復、および Wave 1 のストリーミング・軽量リファイン・1 クリック修正ドロワーの上で、長編制作の実運用と品質・コスト最適化を大きく引き上げる 4 機能（`T6-07` 役割別モデルプロファイル、`T6-08` 実行履歴の永続化と再採用、`T6-09` 複数モデル並列比較、`T6-10` 一括バッチ AI 点検）を実装する。

> **共通基盤の設計原則（3 者並列 `/tri-review` 反映済み）**：
> - **原則順守**：テキストを正式なデータとする・重い独自チャット DB は持たない・AI は共作者（比較実行やバッチ点検中に本文／設定を通知なしに書き換えない）・定義ファイル（`project.toml`・`ai/*.yaml`）の手編集不要・全 5 系統（OpenAI 互換・Anthropic・Claude Code CLI・Codex CLI・AGY CLI）対応・ネイティブ `Provider::Gemini` は引き続き見送り・`samples/` および既存 19 サンプル一致テンプレートは無変更。
> - **原子的セッション管理とマルチウィンドウ保護**：`open_project` / `create_project` で `state.workspace` ロック保持中に `workspace_session` を更新して `(workspace, session_id)` を原子的に差し替え、`"main"` と `AI_WINDOW` の両方の実行をキャンセルする。Wave 2 の準備・実行・読込・採用の全コマンド（既存 `write_ai_draft`・`set_scene_summary`・`write_ai_skeleton`・`write_plot_draft`・`add_ai_ideas` を含む）へ `expected_session_id` を導入し、さらに `AI_WINDOW` からの本文採用では `set_buffer` の **手前** でバックエンドの未保存状態（`workspace.is_dirty(file)`）とディスク一致を検証して `"main"` の未保存編集上書きを構造的に防ぐ。
> - **実行フィンガープリント（`Connection::execution_signature()`）の統一**：既存の `Connection::destination()`（キーチェーン・クラウドブロック・既存 CLI テスト互換）は保ったまま、`destination`・接続先名・`effort`・`context_tokens`・`output_tokens`・`structured_output` を含む非可逆／構造化フィンガープリント `execution_signature()` を新設し、クラウド確認・実行中設定変化検知・再開照合を統一する（生 URL のクエリ／認証情報や CLI 絶対パスを作品フォルダの `.cache/*.json` へ書かない）。
> - **`.cache/` 専用トランザクション永続化（`crates/scn-core/src/ai/cache.rs` 新設）**：`.cache/summaries.json`・`.cache/ai-history.json`・`.cache/ai-batch-state.json` のすべてで、① `ensure_inside_root` に加えて **作品内シンボリックリンク別名を含む一切のシンボリックリンク／リパースポイントを拒否**（`symlink_metadata` 検証、対象への `canonicalize` 追跡禁止）、② プロセス内 `Mutex`＋オーナートークン検証付きロックファイル（`Drop` 時に他プロセスのロックを誤削除しない）、③ **ロック取得後にディスクを再読込して単一更新をマージ**するトランザクション（`upsert_summary` を新設し `store_summary` の更新ロストを根絶）、④ `create_new(true)` 一時ファイル＋必須 `sync_all`（エラー握り潰し禁止）＋Windows 共有競合リトライ付き原子的リネームを統一適用する。

---

### T6-07 役割別モデルプロファイル（高速／執筆／精密）と自動振り分け

**目的**：環境設定で用途別の 3 役割（`fast`［高速］／`writing`［執筆］／`precise`［精密］）に任意の接続先・モデル・思考量（`effort`）を割り当て、タスク種別ごとに最適モデルへ自動振り分けしつつ、一括固定やタスク個別上書きも破綻なく共存させる。

**設計**
1. **データモデルと `ai.toml` 拡張（`crates/scn-core/src/ai/connection/`）**
   - `ModelRole` 列挙型（`Fast` / `Writing` / `Precise`、`#[serde(rename_all = "snake_case")]`）、3 状態の `EffortOverride`（非推論モデル向けに親接続先の `effort` を明示無効化できるようにする）、および `RoleProfile` を追加する：
     ```rust
     #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
     #[serde(rename_all = "snake_case")]
     pub enum ModelRole {
         Fast,
         Writing,
         Precise,
     }

     /// 役割・比較スロットにおける思考量の上書き（親接続先の `effort` を明示的にオフにできる）。
     #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
     #[serde(rename_all = "lowercase")]
     pub enum EffortOverride {
         /// 接続先の設定をそのまま引き継ぐ。
         #[default]
         Inherit,
         /// 接続先に `effort` があっても送らない（非推論・高速モデル向け）。
         Off,
         Low,
         Medium,
         High,
     }

     #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
     pub struct RoleProfile {
         /// 使う接続先の名前（`local` / `cloud` / 作品固有 `[ai.<名前>]`）。空・None なら未割当。
         #[serde(default, skip_serializing_if = "Option::is_none")]
         pub connection: Option<String>,
         /// 役割専用のモデル名オーバーレイ（空・None なら接続先のモデルをそのまま使用）。
         #[serde(default, skip_serializing_if = "Option::is_none")]
         pub model: Option<String>,
         /// `model` を保存した時点の接続先の呼び方／種類（D094 隔離：接続先が API⇔CLI で切り替わったときの誤送信を fail-closed 検知）。
         #[serde(default, skip_serializing_if = "Option::is_none")]
         pub expected_via: Option<Via>,
         #[serde(default, skip_serializing_if = "Option::is_none")]
         pub expected_provider: Option<Provider>,
         /// 役割専用の思考量（Inherit / Off / Low / Medium / High）。
         #[serde(default, skip_serializing_if = "EffortOverride::is_inherit")]
         pub effort: EffortOverride,
         /// 任意：モデル差し替え時に接続先と異なる文脈長・出力上限が必要な場合の上書き。
         #[serde(default, skip_serializing_if = "Option::is_none")]
         pub context_tokens: Option<u64>,
         #[serde(default, skip_serializing_if = "Option::is_none")]
         pub output_tokens: Option<u64>,
     }
     ```
   - `MachineSettings` に `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")] pub roles: BTreeMap<ModelRole, RoleProfile>` を追加（完全後方互換：未知の役割キーがあっても `ai.toml` 全体を壊さず警告または安全に扱う）。
   - `TaskOverride` に `#[serde(default, skip_serializing_if = "Option::is_none")] pub role: Option<ModelRole>` を追加する。セッターで `model`（接続先個別指定）と `role`（役割個別指定）を排他管理し、さらに **読み込み／検証時に両方が同時に非空なら fail-closed エラー** にする。`task_override_count()` は `model` と `role` の **両方** を集計する。
   - `TaskConnectionSource` に `Role`（`"role"`）を追加し、`task_connection_name()` も `Role` と `TaskOverride.role` に対応する。
2. **タスク種別 → 既定役割の自動マッピング（`default_role_for_task(task: &AiTask) -> ModelRole`）**
   - **高速（`Fast`）**：軽量要約・表記・分類・言い換え・問い返し
     - `scene_summary`（`Summary`）・`wording_check`・`idea_sort`（`Ideas`）・`rephrase`・`concept_questions`・`character_questions`（`EntryQuestions`）
   - **執筆（`Writing`）**：本文下書き・続き・掛け合い・あらすじ・ネタ出し・案出し・カード案・分岐案
     - `draft_stub`・`draft_chapter`・`continue_scene`（`ContinuationCandidates`）・`draft_plot`・`plot_sync`・`plot_alternatives`（`PlotCandidates`）・`route_skeleton`・`branch_ideas`（`Proposals`）・`idea_brainstorm`（`IdeaCandidates`）・`character_dialogue`（`Dialogue`）・`character_candidates`・`character_from_answers`・`character_dialogue_reflect`・`draft_concept`（`Concept`）・`draft_entries`（`Entries`）
   - **精密（`Precise`）**：口調・設定矛盾・構造点検・影響スキャン・一括見直し・指摘／診断修正
     - `tone_check`・`setting_check`・`thin_branches`・`plot_review`・`character_impact_scan`（`ImpactFindings`）・`character_overhaul`・`impact_fix_scene`・`finding_fix_scene`
   - **ユーザー独自タスク（または `ai/*.yaml` で `output` を変更したタスク）**：組み込み ID 一致時でも `output` が期待と大きく異なる場合は `(task.level, task.output)` に従って決定的に分類（`Summary | Ideas | EntryQuestions` → `Fast`、`Findings | ImpactFindings` → `Precise`、その他 → `Writing`）。
3. **不変オーバーレイ合成・安全フォールバック修正・ルーティング優先順位（`connection/{resolve,routing,status}.rs`）**
   - `resolve_with_role_overlay(decl, machine, profile) -> Result<Connection, String>`：
     - `resolve_for_models(decl, machine)` で接続先ベースを解決し、`profile.model` が非空なら **`expected_via` / `expected_provider` が現在の接続先と一致することを検証**（不一致時は「接続先の呼び方／種類が変わったため役割のモデルを選び直してください」と fail-closed）したうえで、返却 `Connection` へ `model`・`effort`（`Off` は `None`）・任意の `context_tokens`/`output_tokens` を **不変オーバーレイ** として適用する（`machine.connections` は一切変更しない）。
     - 合成後に `!via.is_cli() && model.is_empty()`・`validate_cli_model`・`reject_placeholder_model` を厳格検証する。
     - `content_digest` と新設の `Connection::execution_signature()` がオーバーレイ後の `model`・`effort`・予算を確実に反映する（`Connection::destination()` の既存書式は維持）。
   - **既存の送信無効クラウド・フォールバック穴の同時修正（`routing.rs`）**：
     - `resolve_task_connection` で `!conn.allowed` を `is_placeholder_model` やモデル未設定より **先** に評価し、送信無効クラウドが仮モデル／未設定と重なっても絶対に別のクラウドへ自動フォールバックしないようにする。
   - **一覧と実行の単一解決関数統一**：
     - `ai_tasks` 一覧表示と実行時で同一の役割対応解決結果を使い、キー不足・キーチェーンエラー・送信無効・モデル不正・破損宣言を区別する（ベース接続先の `ready` と実効役割の `ready` を混同しない）。
   - **解決優先順位**：
     1. タスク個別上書き（`MachineSettings::tasks[task.id]`：`model` または `role`）→ `TaskConnectionSource::Machine`（fail-closed）
     2. 全タスク一括接続先（`MachineSettings::active_connection`）→ `TaskConnectionSource::Global`（タイトルバーやサイドバーから一時的に「すべて local 固定」にする既存導線を維持；役割プロファイルが有効なときは「既定（役割／定義どおり）」と明記）
     3. 役割プロファイル（`MachineSettings::roles[default_role_for_task(task)]` に `connection` が設定されている場合）→ `TaskConnectionSource::Role`（fail-closed：破損接続先・不在接続先・送信無効クラウド・`via` 不一致・仮モデル・キーチェーンエラーで通知なしに別クラウドへ逃げない）
     4. タスク定義の `model` → `TaskConnectionSource::Task`
     5. 既定の接続先 → `TaskConnectionSource::Default`
     6. 自動フォールバック → `TaskConnectionSource::Fallback`
   - **自律実行（`draft_chapter`）および CLI（`scn ai context`）の契約明記**：
     - `draft_chapter` の `beats`/`draft`/`fix` は `draft_chapter` 自身の解決先を継承し、`checks`（`tone_check` 等）と任意段（`draft_concept`・`draft_entries`）は各自のタスク／役割で独立解決する。`AutoPanel` には参加する全タスクの実効モデル・役割を表示し、クラウド確認トークンおよび途中変更検知に `task\t<execution_signature>` を用いる。
     - `scn ai context` は従来どおり作品フォルダの `project.toml` のみを参照する仕様を明記する（端末 GUI の `ai.toml` には依存しない）。
4. **Tauri IPC と全 UI 反映（`PreferencesScreen`・`TitleBar`・`AiScreen`・`QuickRun`）**
   - `ai_connections` に `roles`（各役割の設定・実効解決結果・エラー・適用対象タスク一覧）を含め、`set_ai_role_profile`・`set_ai_task_connection`（接続先／役割両対応）を整備する。`ai_tasks` には `default_role`・`effective_role`・`role_override` および `connection.effort`・`connection.execution_signature` を返す。
   - **環境設定 → 「AIの接続」ページ**（`RoleProfilesSection.tsx` 新設）：3 役割（高速／執筆／精密）の設定フォーム（接続先［他作品固有の接続先名も保持して選び直せる］・モデル名［取得済みモデル候補補助付き］・思考量［接続先のまま／オフ／低／中／高］・任意のコンテキスト長/出力上限・解除）。クラウド接続先を役割へ割り当てる際は、元の定義が `local` のタスク（`rephrase`・`scene_summary`・`tone_check` 等）もそのクラウドへ切り替わる旨と対象タスク一覧を明示する。
   - **`TitleBar`・`AiScreen`・`AiWindow`・`QuickRun`**：すべてで `role_override`・`source === "role"`・`effort` 変化による `preparedFor` 無効化・`task_override_count`（役割上書き含む）を一貫対応する。

**完了条件**
- [x] `ModelRole`・`EffortOverride`（`Inherit`/`Off`/`Low`/`Medium`/`High`）・`RoleProfile`・`TaskOverride.role`（同時指定 fail-closed・`task_override_count` 両集計）の `ai.toml` 往復テストと 29 組み込み＋カスタムタスクの役割分類テストがある
- [x] 共有接続先での非干渉・`expected_via`/`expected_provider` 不一致検知・送信無効クラウド×仮モデル複合ケースの非フォールバック・優先順位・`execution_signature()` と `content_digest()` 反映の Rust テストがある
- [x] `PreferencesScreen`・`TitleBar`・`AiScreen`・`QuickRun` の役割表示／上書き／`preparedFor` 無効化（`effort` 変更含む）のフロントテストが通る

---

### T6-08 AI 実行履歴の永続化（`.cache/ai-history.json`）と再確認・再採用

**目的**：AI の実行結果・モデル・トークン・キャッシュ効率を作品フォルダの `.cache/ai-history.json`（`.gitignore` 対象）に安全に永続化し、アプリ再起動や画面切替の後でも過去の提案を再確認・再採用し、コストとキャッシュヒット率を振り返れるようにする。

**設計**
1. **`.cache/` トランザクション永続化と `upsert_summary`（`crates/scn-core/src/ai/cache.rs` 新設・`context.rs`）**
   - `cache.rs` に `read_json_safe`・`update_json_locked`・`remove_file_safe` を実装し、`.cache` ディレクトリおよび配下の対象／ロック／一時ファイルで **一切のシンボリックリンク（作品内別名含む）を拒否**、プロセス内 `Mutex`＋オーナートークン付きロックファイル＋ロック内再読込＋`create_new` 一時ファイル＋必須 `sync_all`＋Windows リトライ付き原子的置換を行う。
   - 既存の `store_summary` をロック内再読込マージの **`upsert_summary(root, scene, source, summary)`** へ刷新し（既存の呼び出し箇所 `tasks.rs`・`adopt.rs` を移行）、複数ウィンドウやバッチ間の要約更新ロストを防ぐ。
   - **破損 JSON 時のファイル別ルール**：
     - `.cache/summaries.json`：読取エラーを通知し、次回の正常生成時に安全に再構築可能。
     - `.cache/ai-history.json`：破損ファイルまたは未知の将来の `schema_version > 1` を検出したら **無断上書きせず保護**し、`history_problem` として非致命通知（AI 実行自体は失敗させない）。`ai_history_clear` のみ破損ファイルを安全に削除できる。
     - `.cache/ai-batch-state.json`：破損ファイルは再開を拒否し、明示クリアまたは新規バッチ開始でのみ置換する。
   - **Git 保護チェック**：Git リポジトリ内で `.cache/` が `.gitignore` に含まれていない（または追跡されている）場合は履歴画面に注意を表示する（作品ファイルやサンプルの `.gitignore` は自動改変しない）。
2. **厳格型付き履歴スキーマとプライバシー・容量境界（`crates/scn-core/src/ai/history.rs` 新設）**
   - `HISTORY_FILE = ".cache/ai-history.json"`、`HISTORY_SCHEMA_VERSION = 1`。`TaskLevel`・`TaskOutput`・`Finding` にも `Deserialize`（または専用の versioned DTO）を整備する。
   - **上限と切り詰め禁止ルール**：最大 **100 件**・全体 **4 MiB** を上限とし超過時は古い順からローテーションする。単一レコードのペイロードが **256 KiB** を超える場合は **途中切り詰めを絶対に行わず**、`payload: None, payload_omitted: true`（メタ情報のみ・再採用不可）として保存する。
   - **ホワイトリスト投影による厳格プライバシー境界**：
     - 生の `route` 文字列（選択本文・カーソル前後文・影響差分本文等を含みうる）・`RefineRequest`・`FindingFixHint`・`<think>` 思考文・生プロンプト・API キー・生の `unread` 文字列・キャンセル済み途中出力・生 URL（認証情報／クエリ付き）や CLI 絶対パスは **一切保存しない**。
     - 検証済み `AiTask` から抽出した厳格な型付き **`HistoryTarget`**（`Scene { scene, file }` / `Plot { route, at }` / `Entry { path, keep_keys, allowed_keys }` / `Skeleton { route }` / `Project`）のみを保持する。
   - **保存項目（`AiHistoryRecord`）**：
     - `id`・`at`（ISO-8601 UTC）・`group_id: Option<String>`（`T6-09` 並列比較スロット群のグルーピング用）
     - `task_id`・`task_name`・`task_level`・`task_output`・`target: HistoryTarget`・`target_label: Option<String>`
     - `connection`・`model`・`role: Option<ModelRole>`・`via: Option<Via>`・`effort: Option<Effort>`
     - `kind`（`normal` / `refine` / `finding_fix` / `compare` / `batch` / `auto`）・`status`（実行生成結果の要約文）・`usage: Usage`・`elapsed_ms: u64`・`repaired: bool`・`error: Option<String>`・`payload_omitted: bool`
     - **`HistoryPayload`（全構造化出力を網羅、自由 `Text` フォールバックは設けない）**：
       - `Diff { scope, target_scene, target_file, proposals }`
       - `Findings { findings }`（行 ID・シーン・重大度・メッセージ・対象行抜粋を保持し、読込時に現行本文へ位置再解決）
       - `Summary { summary }` / `Draft { lines }` / `Plot { text, route }` / `PlotCandidates { candidates, route, at }` / `Branches { proposals }` / `ContinuationCandidates { candidates }` / `Dialogue { text }` / `FieldCandidates { entry_path, candidates, keep_keys, allowed_keys }` / `IdeaCandidates { candidates, route }` / `EntryQuestions { questions }` / `ImpactFindings { findings }` / `Skeleton { scenes, route }` / `Ideas { suggestions }` / `Concept { draft }` / `Entries { draft, only_entry }`
   - **単一課金オーナー原則（二重計上防止）**：
     - `T6-09` 比較はスロットごとに 1 レコード（共通 `group_id`、合算レコードは作らない）。
     - `T6-10` バッチは 1 回の実行呼び出しにつきタスク単位で **その呼び出しで新たに発生した `Usage` のみ** を 1 レコード記録（再開前の累計を二重計上しない）。
     - `ai_auto` も完了時に `kind: "auto"` として 1 レコード記録する。
3. **オンデマンド IPC とマルチウィンドウ同期**
   - **`ai_history_list(expected_session_id)`**：軽量メタ情報一覧（`payload` を含めない）＋集計統計（総入力・キャッシュ読取/作成・ヒット率・総出力）＋`problem`＋`gitignore_warning` を返す（毎回の `ai-history-changed` ブロードキャストで 4 MiB を転送しない）。
   - **`ai_history_get(id, expected_session_id)`**：ユーザーが履歴項目を開いたときだけ該当 1 件の `payload` を読み込む。
   - **`ai_history_delete(id, expected_session_id)`**・**`ai_history_clear(expected_session_id)`**。
   - `ai_run` / `ai_auto` / `ai_batch_run` 完了時は開始時に捕捉した `(started_session, root)` に対してセッション一致を確認してから記録し、`history_problem` は非致命フィールドとして返す。イベント `ai-history-changed` には `{ session_id }` を含める。
4. **履歴ビューと安全な再確認・再採用 UI（`app/src/ai/HistoryView.tsx` 新設・`AiScreen.tsx`）**
   - 出力種別ごとの安全な再採用ルール：
     - `Diff`：`DiffScope::Selection`（`line == "selection"`）はコピー専用；行 ID 差分は `view_proposals` で現行本文・対象ファイル／シーン一致を再検証したうえ `adopt_proposals`（`blockDirty: true`・`expected_session_id`・1 手 Undo）を通す。
     - `Concept` / `Entries`：`preview_concept_draft` / `preview_entries_draft`（`propose_only`）で現行ファイルに対する提案へ再構成し、明示的な項目採用または衝突拒否付き `create_ai_entry_only` のみ許可（自動書込ゼロ）。
     - `Plot` / `FieldCandidates`：採用前に現行ディスクの `readSynopses` / `readBible` から最新の `seen` を再取得し、明示的 `mode`・`keep_keys` を守って `adopt_plot_draft` / `adopt_field_proposals`（＋1 手 Undo）を通す。
     - `Draft`：対象シーンが現在も **未執筆のスタブであるときだけ** `write_ai_draft`（`expected_session_id`＋Undo 返却付き）を許可し、すでに書かれている場合はコピー専用にする。
     - `Findings`：現行本文へ位置再解決し、変更・移動済みの行は陳腐化バッジを付けたうえでジャンプおよび `FindingFixDrawer` へ接続する。
     - `ContinuationCandidates` / `Dialogue` / 対象不完全レコード：安全なプレビュー＆コピー専用。

**完了条件**
- [x] `cache.rs` の作品内シンボリックリンク拒否・オーナートークン付きロック・`sync_all` 必須・`upsert_summary` 並列ロストゼロの Rust テストがある
- [x] `ai-history.json` の 100 件／4 MiB ローテーション・256 KiB 超 `payload_omitted` 非切り詰め・生 `route`/思考文/`unread` 非保存・全 `HistoryPayload` 往復・破損保護＆クリア・二重計上ゼロの Rust テストがある
- [x] `HistoryView` の軽量一覧＋オンデマンド取得・集計統計（0 除算防御）・`"selection"` コピー専用・`blockDirty`・`Concept`/`Entries` 非自動書込再採用のフロントテストが通る

---

### T6-09 複数モデル並列比較（広幅 AI パネル／AI ワークベンチ）

**目的**：広幅 AI パネル／AI ワークベンチ（`AiScreen`・`AI_WINDOW`）上で、同一タスクを 2〜3 の接続先／役割プロファイルで並列実行し、生成案・指摘・トークン・キャッシュ効率・所要時間を横並び比較して、気に入った 1 案だけを安全に採用できるようにする。

**設計**
1. **独立コントローラ・対象タスク分離・不変比較スナップショット（`crates/scn-core`・`app/src-tauri`・`app/src/ai/`）**
   - **独立比較コントローラ（`useAiCompare`）**：既存の単一実行用 `useAiWorkflow`（単一 `taskRun`・`aiResults`・`aiFindings`・`stubSnapshots`）とは完全に分離し、ウィンドウ共有の単調増加 `aiRun` 採番器・`openSeq`/アンマウント時キャンセル・`TitleBar` の `aiActive` 件数だけ共通化する。バックエンド `register_ai_run` も同一ウィンドウ内での重複 `run` ID 登録を拒否する。
   - **比較の 2 つの起動モード（型付き `CompareRequest`）**：
     1. **ワークベンチ単体比較（`ComparePanel`）**：`(scene?, route?)` だけで完結するタスク（`draft_stub`・`draft_plot`・`plot_sync`・`draft_concept`・`draft_entries`・`rephrase`［シーン全体］・`tone_check`・`setting_check`・`wording_check`・`thin_branches`・`plot_review`・`scene_summary`・`branch_ideas`・`idea_brainstorm`・`idea_sort`・`concept_questions`・`route_skeleton` および条件を満たすカスタムタスク）を対象とする。構造化リクエスト必須の `finding_fix_scene`・`impact_fix_scene`・`continue_scene`・`TargetEntry`/`ImpactScope` 系は単体セレクタから除外する。
     2. **文脈引き継ぎ比較**：`EditorAiPanel`・`CharacterWorkbench`・`PlotWorkbench`・`FindingFixDrawer` から現在の不変コンテキスト（`{ taskId, scene, route, fixHint, targetLabel }`）を凍結して起動する。`continue_scene` や選択範囲 `rephrase`（`line == "selection"`）は広幅の `EditorAiPanel` 内でライブ `onApplyInlineEdit` 付き比較するか、`AiScreen`/`AI_WINDOW` 側ではコピー専用として安全に扱う。
   - **比較ターゲット指定（`RunTargetOverride`）**：
     - `Role { role: ModelRole }`（未割当の役割はフォールバックせず明示エラー）
     - `Connection { connection, model?, expected_via?, expected_provider?, effort: EffortOverride }`
   - **単一スナップショット＋全スロット一括プリフライト（`ai_compare_prepare`）**：
     - 1 回のワークスペースロックで `(session_id, root, project, sources, machine)` を 1 度だけ凍結し、**2〜3 スロットすべての準備・権限検証（`allowed`・API キー存在・モデル検証・`via` 一致）・`execution_signature`・`digest`（ローカルスロット含む）をネットワーク送信前に一括検証**する。1 スロットでも不備があれば送信前に明示し、他スロットの無駄なトークン消費を防ぐ。
     - `confirm_before_send == true` のスロットが含まれる場合は、全スロットの送信先・モデル・思考量・見積もり・削られた節の差を一括確認してから同時実行する。
     - **必須の副作用抑止**：比較スロット実行ではバックエンド側で **無条件に副作用ゼロ（`.cache/summaries.json` 非書込・自動ファイル書込ゼロ）** を強制する。各スロットは自身の予算に応じた `Compact` 組み立てを行い（同時並列実行では明示キャッシュを相互生成しないため、実測されたトークン・キャッシュ・予算差による削減節の違いをそのまま正確に表示する）。
2. **並列実行・独立ストリーミング・独立キャンセル・採用マトリクス（`ComparePanel.tsx` 新設）**
   - 各スロットは独立 `run: u64` を持ち、`ai-run-progress` をスロット ID へ振り分けて 2〜3 モデルの生成途中を同時表示し、スロット別「取り消す」および「すべて取り消す」を提供する。
   - **全出力の採用・Undo・セッション保護マトリクス（既存 IPC の穴埋めを含む）**：
     - `write_ai_draft`・`set_scene_summary`・`write_ai_skeleton`・`write_plot_draft`・`add_ai_ideas` へ `expected_session_id` を追加し、`write_ai_draft` と `set_scene_summary` は `changes`＋`prior_provenance`（1 手 Undo 用）を返すよう拡張する。
     - **`set_scene_summary` キャッシュ不整合の修正**：比較や履歴から選んだ要約を採択する際、古いキャッシュ要約ではなく **採択した要約本文そのもの** を現行シーンハッシュに対して `.cache/summaries.json` へトランザクション保存（`upsert_summary`）し、Undo 時もキャッシュを巻き戻せるようにする。
     - **`draft_stub` の採用**：対象シーンが現在も未執筆のスタブであるときだけ `write_ai_draft` で採用＋1 手 Undo 可能とする（比較中は初回書込していないため `replace_ai_draft` は使わない；すでに書かれていればコピー専用）。
     - **`draft_concept` / `draft_entries`**：`preview_concept_draft` / `preview_entries_draft`（`propose_only`）経由で項目比較・明示採用または `create_ai_entry_only` のみ許可。
     - **`diff` / `plot` / `proposals` / `field_candidates`**：それぞれ `adopt_proposals`（`blockDirty: true`）・`adopt_plot_draft`・`adopt_branch_proposal`・`adopt_field_proposals` を `expected_session_id`＋`AI_WINDOW` バックエンド未保存検証＋1 手 Undo 付きで実行。
     - **`findings`**：カード内から直接 `FindingFixDrawer` 起動可能。「この指摘をエディタへ反映」は新設のセッション付き `AiWindowMutation { kind: "findings" }` で `AI_WINDOW` からも `"main"` エディタへ冪等に同期する。
     - **`add_ai_ideas` / 新規章作成を伴う `write_ai_skeleton`**：1 手 Undo 非対応である旨を明示表示（採用状態は共通ステートマシンで排他管理し、Undo 成功時のみ採用済みロックを解除）。

**完了条件**
- [x] `ai_compare_prepare` 単一スナップショット＋全スロット一括プリフライト（未割当役割エラー・送信無効／キー不足事前拒否・ローカル含むダイジェスト検証・無条件副作用ゼロ）と `set_scene_summary` 採択要約キャッシュ一致＋Undo・`expected_session_id`・`AI_WINDOW` 未保存拒否の Rust テストがある
- [x] `useAiCompare` の 2〜3 スロット独立ストリーミング・個別／一括キャンセル・重複 `run` ID 拒否・採用排他ステートマシン・`AiWindowMutation { kind: "findings" }` 同期のフロントテストが通る

---

### T6-10 章・ルート・作品全体の一括バッチ AI 点検

**目的**：複数シーン（章単位／ルート単位／作品全体）に対して口調チェック・設定矛盾チェック・表記ゆれ・シーン要約更新などを一括実行し、Wave 0 の `FixedPrefix`＋Prompt Caching を最大限に効かせたうえで、集約された指摘一覧から Wave 1 の 1 クリック修正案生成へシームレスに接続する。

**設計**
1. **ジョブモデル・対象範囲・キャッシュ最適化順（`crates/scn-core/src/ai/batch.rs` 新設）**
   - **`SceneJob` と `ProjectJob` の明確分離**：
     - **シーン単位バッチ対象（`SceneJob`）**：`runnable` かつ `needs_scene`（`ContextItem::Scene` または `PreviousSummaries`）かつ `output ∈ {Findings, Summary}` のタスク（組み込みの `tone_check`・`setting_check`・`wording_check`・`scene_summary`、および条件を満たすカスタムタスク）。
     - **作品全体 1 回点検（`ProjectJob`）**：`thin_branches`（`context` に `scene` も `previous_summaries` も持たない）はシーンごとに繰り返さず、`BatchScope::Project` のときだけ選べる **1 回実行（`scene: None`）** の独立ジョブとして扱う（既存テンプレートは無変更）。
   - **対象範囲（`BatchScope`）**：
     - `Chapter { file: String }`：指定章内の全シーン（本文順）
     - `Route { route: Option<String>, include_common: bool }`：IR 順の `scene.meta.route` 厳密一致（`plot.rs` の `start_route` 規則と統一し、共通／未設定ルート単独指定にも対応・存在しないルート名は拒否）
     - `Project`：作品内の全シーン（章・本文順）
     - 計画時に **重複シーン ID・重複タスク ID を拒否** する。
   - **未保存入力の安全方針**：
     - 計画時に対象章に未保存編集または未解決コンフリクトがある場合は、保存してから実行するよう明示して拒否する（`ai_auto` と整合し、書きかけバッファの送信や `.cache/summaries.json` への未保存ハッシュ記録を防ぐ）。実行開始後の通常編集はロックせず、後から編集されたシーンの結果は画面上で陳腐化バッジ表示する。
   - **実行順とキャッシュ最大化（`Summary` 先行・タスク外側 × シーン内側）**：
     - 複数タスク選択時は **`TaskOutput::Summary` を最優先に並べ**、続いて各 `Findings` タスクを **タスク外側 × シーン内側**、最後に任意の `ProjectJob` を実行する。
     - 各シーンの要約は完了ごとに **`upsert_summary`** で必ず `.cache/summaries.json` へ永続化する。メモリ上の `sources.summaries` は、そのタスクが `{SceneSummaries, ChapterSummaries, RouteSummaries}` のいずれかを使う間は凍結してプレフィックスを保ち、**タスク境界で必ず最新へ再読込**する（後続の `setting_check` が直前に生成した最新要約を参照できる）。
     - `RunOptions` に `pub cache_prefix: bool`（既定 `false`、`ai_batch_run`・`ai_summarize` で `true`）を追加し、`Compact` フォールバック時でも `AssembleOptions::for_connection_batch` により Anthropic `cache_control` を効かせる。各ジョブの実効 `fixed_prefix` と実測キャッシュ使用量を記録し、長大シーンの個別 `Compact` 降格も透過表示する。
2. **プラン固定確認・チェックポイント・厳格な途中再開（`.cache/ai-batch-state.json`）**
   - **`ai_batch_plan` による不変プラン登録**：
     - `(session_id, scope, task_ids, options, resume)` を検証し、確定した順序付きジョブ列・各タスクの `execution_signature`・各ジョブの **`input_digest`（組み立て済み文脈＋タスク定義＋`execution_signature`＋行 ID 集合ハッシュ）**・再利用スキップ件数を算出し、一意の `plan_id` を発行してバックエンドへ保持する。
     - `ai_batch_run` は `plan_id` と `confirmed_cloud`（`task_id\t<execution_signature>` 形式）を受け取り、プラン発行時からの作品／設定の乖離があれば送信前に拒否する。
   - **チェックポイント永続化（`BatchCheckpoint`、`cache.rs` 経由）**：
     - 生の `unread` 文字列や生 URL／CLI 絶対パスは保存しない。各項目は `task_id`・`scene_id`・`file`・`scene_title`・`scene_hash`・`input_digest`・`execution_signature`・`model`・`role`・`status`（`Done` / `Skipped` / `Failed { code, message }`）・`findings`（行 ID・シーン・重大度・メッセージ・対象行抜粋、上限付き）・`summary_updated`・`usage`・`repaired` を保持する。
   - **厳格な再開検証と読取不能 fail-closed**：
     - 再開時はチェックポイントに保存された `(scope, task_ids, options)` を復元する（設定を変えた場合は新規バッチとして実行）。
     - 既存アイテムがスキップされるのは **`status == Done` かつ 現在の `input_digest` が完全一致（かつ `Summary` タスクは `.cache/summaries.json` に一致する最新要約が実在）** するときだけ。キャラ口調設定・用語・プロンプト・行 ID・モデル／`effort` のいずれかが変わったジョブは自動再実行する。
     - 読取不能な指摘応答（`findings.is_empty() && !unread.is_empty()`・拒否・途中切れ・修復失敗）や欠落要約は絶対に `Done` にせず `Failed` として記録し、再開時に必ず再実行する。
3. **プロセス全体排他・エラー停止規則・差分進捗イベント（`app/src-tauri/src/ai_batch.rs` 新設）**
   - **プロセス全体の排他制御と `ai_auto` との相互排他**：
     - `AppState` にプロセス全体で 1 つの `batch: Mutex<Option<BatchRunning>>`（`root`・`batch_id`・`owner`・`run`、RAII ドロップガード付き）を設け、`"main"` と `AI_WINDOW` の同時バッチ起動を完全に禁止する。
     - 固定ロック順（`auto` → `batch`）で **相互排他**：バッチは同一 `root` のあらゆる `ai_auto`（通常／ブランチとも）実行中を拒否し、`ai_auto` も同一 `root` のバッチ実行中を拒否する。毎チェックポイント書込前に `batch_id` 一致を検証する。
   - **エラー継続／停止ポリシー**：
     - 致命／設定／認証エラー（`Auth`・`NoKey`・`CloudNotAllowed`・`Insecure`・`Connect`・`Cancelled`・途中での設定／`execution_signature` 変化）は **即座にバッチ停止**（完了済みの項目を保持）。
     - 単一シーン固有の失敗（`Context` 予算超過・`ThinkingOnly`・読取不能・単発 `Http`/`Timeout`）は該当ジョブを `Failed` 記録して次シーンへ継続し、**連続 3 回の `Http`/`Timeout` でサーキットブレーカー停止**する。
   - **軽量差分進捗イベント（`ai-batch-progress`）**：
     - `{ session_id, batch_id, run, seq, completed, total, active_job, totals, latest_item_summary }` の差分のみを送信し、完全な指摘一覧は `ai_batch_load(expected_session_id)`（ページング／フィルタ対応）で安全に取得する。
4. **一括バッチ点検 UI と Wave 1 修正動線接続（`app/src/ai/BatchInspectPanel.tsx` 新設・`AiScreen.tsx`）**
   - 進捗バー・リアルタイム キャッシュヒット率・キャンセル・「前回の設定で再開」／「やり直す」を提供。
   - 集約指摘一覧は現行本文に対して毎回位置再解決（変更・移動・削除された行は陳腐化バッジ表示）し、重大度・タスク・章／シーンで絞り込み、各カードにジャンプ・閉じる・**Wave 1 の `<FindingFixDrawer />`（1 クリック修正案生成 → 比較 → 採用 → 1 手 Undo）** を直結する。
   - 「エディタの表示へ反映」は `AiWindowMutation { kind: "findings" }` 経由で `AI_WINDOW` からも `"main"` エディタへ同期し、問題 0 件で再点検完了したシーンの古い指摘も確実にクリアする。

**完了条件**
- [x] `SceneJob` vs `ProjectJob`（`thin_branches` 1 回実行）・`BatchScope`（章／ルート［`None` 含む・未知拒否］／全体・重複 ID 拒否・未保存章拒否）・`Summary` 先行＋タスク境界要約再読込＋`RunOptions.cache_prefix` による `Compact` 時キャッシュ維持の Rust テストがある
- [x] `plan_id` 拘束確認・`input_digest` 再開照合（設定DB／行ID／モデル変更時の再実行）・読取不能応答の `Failed` 記録・致命エラー即停止／連続 3 回サーキットブレーカー・プロセス全体排他＆`ai_auto` 相互排他の Rust 結合テストがある
- [x] 差分進捗・リアルタイム キャッシュ率・陳腐化再解決・`FindingFixDrawer` 接続・`AI_WINDOW` からの冪等指摘同期（0 件シーンの古い指摘クリア含む）のフロントテストが通る

---

## Wave 2 設計判断（着工前確認項目 → 合意後に D104 へ記録）

3 者並列 `/tri-review`（Gemini・Codex・Claude）の指摘を反映したうえで、Wave 2 着工前に以下の **5 点** を確認したい（すべて推奨案で進めてよいか）：

1. **役割別プロファイル（`T6-07`）の構成・優先順位・安全ガード**
   - **推奨案**：`ai.toml` に 3 役割（`fast`［高速］／`writing`［執筆］／`precise`［精密］）の不変オーバーレイ（`connection`・任意 `model`［`expected_via`/`expected_provider` 紐づけで API⇔CLI 切替時の誤送信を fail-closed 検知］・3 状態 `effort`［`inherit`/`off`/`low`/`medium`/`high`］・任意トークン上限）を追加する。優先順位は **「タスク個別上書き（接続先または役割・両指定は fail-closed） → 全タスク一括固定（`active_connection`） → 役割プロファイル（設定済み時） → タスク定義 → 既定 → 自動フォールバック」** とし、送信無効クラウドのフォールバック保護も複合ケース含め強化する。クラウドを役割へ割り当てる際は切り替わる `local` タスク一覧を環境設定へ明示する。
   - **代替案**：役割プロファイルを全タスク一括固定（`active_connection`）より優先する。
2. **実行履歴永続化（`.cache/ai-history.json`、`T6-08`）の上限・プライバシー境界・再採用方式**
   - **推奨案**：専用の安全永続化層（`cache.rs`：作品内含む一切のシンボリックリンク拒否・オーナートークン付きロック・ロック内再読込・必須 `sync_all`；既存 `store_summary` も `upsert_summary` へ刷新）で **最大 100 件かつ全体 4 MiB**（単一ペイロード 256 KiB 超は途中切り詰めせず `payload_omitted` のメタ専用）を保持する。生 `route` 文字列・思考文 `<think>`・生 `unread`・認証情報付き URL／CLI 絶対パスは一切保存せず、検証済み `HistoryTarget` と全構造化 `HistoryPayload`（`Concept`/`Entries`/`PlotAt` 含む）をオンデマンド読込（`ai_history_list`＋`ai_history_get`）する。破損 JSON は無断上書きせず非致命通知＋明示消去で保護する。
   - **代替案**：メタ情報（モデル・トークン・件数）のみ永続化し、過去提案の再採用は持たない。
3. **複数モデル並列比較（`T6-09`）の対象範囲・スナップショット固定・採用整合**
   - **推奨案**：独立コントローラ `useAiCompare` で **2〜3 スロット**を並列実行（ワークベンチ単体比較は `(scene?, route?)` で完結するタスク、文脈必須タスクは `EditorAiPanel`/`CharacterWorkbench`/`PlotWorkbench`/`FindingFixDrawer` から凍結コンテキスト引き継ぎで起動）。単一バックエンドスナップショットから全スロットの権限・キー・ダイジェストを送信前に一括検証し、実行中は **無条件に副作用ゼロ** を強制する。合わせて既存採用コマンド（`write_ai_draft`・`set_scene_summary`［採択要約でキャッシュを正しく同期］・`write_ai_skeleton`・`write_plot_draft`・`add_ai_ideas`）へ `expected_session_id`・Undo 返却・`AI_WINDOW` バックエンド未保存検証を整備する。
   - **代替案**：並列比較を 2 スロット固定・テキスト提案系（言い換え・続き・下書き）のみに限定する。
4. **一括バッチ点検（`T6-10`）のジョブ分離・キャッシュ順・再開条件・エラー規則**
   - **推奨案**：シーン単位の `SceneJob`（`tone_check`・`setting_check`・`wording_check`・`scene_summary`・カスタム）と作品全体 1 回実行の `ProjectJob`（`thin_branches`、`Project` 範囲のみ）を明確分離し、**`Summary` 先行 → `Findings`（タスク外側×シーン内側）→ `ProjectJob`** の順＋`RunOptions.cache_prefix` でキャッシュヒット率を最大化する。`ai_batch_plan` の不変 `plan_id`＋`task\t<execution_signature>` で確認し、`.cache/ai-batch-state.json` にはジョブごとの `input_digest`（本文・設定DB・行ID・プロンプト・モデル／`effort` を含む）を記録して未変更かつ正常 `Done` のみ再開スキップ（読取不能応答は `Failed` 扱い）。致命／認証エラーは即停止、単一シーン失敗は記録継続（連続 3 回通信失敗で自動停止）。集約指摘は `AI_WINDOW` からも `"main"` エディタへ同期し、その場で Wave 1 の `FindingFixDrawer` へ接続する。
   - **代替案**：チェックポイントをメモリ内のみに持ち、アプリ再起動後の途中再開は行わない。
5. **バッチ点検の入力条件と同時実行排他（`T6-10`）**
   - **推奨案**：バッチ計画時に対象章へ未保存編集がある場合は保存を促して拒否（書きかけバッファの送信や未保存ハッシュの要約キャッシュ汚染を防止；開始後の通常編集はロックせず編集されたシーンの結果へ陳腐化バッジを表示）。バッチ実行は **プロセス全体（`"main"`＋`AI_WINDOW` 共通）で 1 本に排他** し、`ai_auto`（通常・ブランチ双方）とも相互排他する。
   - **代替案**：未保存バッファのままバッチ点検を実行し、実行中はエディタ保存も全面ロックする。

---

## Wave 3 詳細仕様（実制作 AI 拡張：多言語翻訳＆収録演技メモ）

Wave 3 では、フェーズ5（T5-15、D101）で構築した行 ID ベースのテキスト正本基盤（`i18n/<lang>.yaml`・`notes/comments.yaml`・`ai/provenance.jsonl`・台本書き出し `--with-comments`・通読テキスト `--lang`）と、フェーズ6 Wave 0〜2 の基盤（`FixedPrefix` Prompt Caching・構造化出力＋1 回自動修復・軽量 1 往復リファイン・役割プロファイル・実行履歴永続化・並列比較・一括バッチ点検）を接続し、実制作の翻訳・収録工程を AI 共作で大幅に底上げする。

> 本仕様は、着工前 3 者並列 `/tri-review`（Gemini・Codex・Claude）の指摘（出自述語分離・トランザクション補償ロールバック・人間訳上書き防止・`AI_WINDOW` 同期＆下書き競合防止・単発 1 チャンク完結＆言語別チェックポイント＆欠落 ID `Partial` 再試行・`{=式}` 表現と `plaintext.rs` 整合・動的トリム可能コンテキスト節・未保存章ガード）をすべて反映済み。

---

### 共通土台：実制作ファイル（`i18n/<lang>.yaml`・`notes/comments.yaml`）の出自・安全書込・クロスウィンドウ同期

Wave 3 の `T6-11`・`T6-12` は、以下の共通土台を共有する：

1. **実制作ファイル専用出自述語と一覧・CSV・バッジ統合（`crates/scn-core/src/provenance.rs`・`app/src-tauri/src/export.rs`・`crates/scn-cli/src/main.rs`）**
   - 既存の `is_field_file()` は **Markdown フロントマター対象（`concept.md`・`bible/entries/*/*.md`・`ideas/*.md`・`plot/*.md`）専用のまま広げない**（MCP エントリ編集やフロントマター書換の安全境界を厳守する）。
   - JSONL 記録形式（`Record { line: "", file: Some("i18n/<lang>.yaml" | "notes/comments.yaml"), key: Some("<line_id>"), origin, task, model, at }`）を再利用しつつ、専用述語 `is_production_file(file: &str) -> bool`（`notes/comments.yaml` および `i18n/<lang>.yaml`［`is_valid_lang` 検証済み］）と YAML 対応の値読取関数（`production_field_value`、シンボリックリンク拒否）を新設する。
   - `provenance_production_rows(root, provenance)` を追加し、`ai_lines` IPC（`production_counts` を `field_counts` と分けて返却し、`fields` マップへ実制作ファイル行も含める）・`export/provenance.csv`・`scn provenance` CLI・`ExportScreen`（「翻訳・行メモの、AIが書いた項目」を明示表示）へ統合する。
   - フロントエンドは `aiFieldMap` を `App.tsx` → `EditorWorkspace` → `ContextPanel` → `LineNotesPanel` へ配線し、`set_comment` / `set_translation` / `adopt_*` / `restore_production_file` 後に `bumpProvenance()` を呼んで即座にバッジ更新する。
2. **作品内シンボリックリンク拒否＋トランザクション補償ロールバック＋1 手 Undo（`crates/scn-core/src/workspace.rs`・`i18n.rs`・`comments.rs`）**
   - `ensure_inside_root` は作品内シンボリックリンクを辿るため、`cache.rs` 同等の `symlink_metadata` ベースの非シンボリックリンク検証を `i18n/`・`notes/`・対象 YAML・`ai/provenance.jsonl` の読込・書込・削除前に適用する。
   - 採用（`adopt_translations` / `adopt_comments`）は、事前に YAML 非破損・`ai/provenance.jsonl` 書込可否＆非シンボリックリンク・元のファイルバイト列（`before`）・変更対象キーの既存出自（`prior_provenance`）をプリフライト確保し、全採用行を 1 回の原子的 YAML 置換で書き出した後に `append_provenance` を実行する。`append_provenance` が失敗した場合は `safe_rollback_write` / `safe_rollback_remove` で YAML と `settings_written` 監視抑制状態を対称補償し、ロールバック自体が失敗した場合や途中外部編集が割り込んだ場合も明示エラーで報告する。
   - **1 手 Undo（`Workspace::restore_production_file`）**：対象パスが `is_production_file` であること、`expected_session_id` 一致、ブランチ自律実行排他、`prior_provenance` の全件が対象ファイル＆変更キーに厳格一致すること、現行ディスクが `after` と完全一致することを検証したうえで、`before` への復元（新規作成の取り消し時はファイル削除＋**自己削除の監視抑制登録**で偽の「外部変更」警告を防止）＋出自ロールバック（失敗時は対称補償）を実行する。共通フロント Undo ユニオン（`ComparePanel` の `CompareUndo`、`HistoryView` の `LocalUndo`、両ワークベンチ）へ `production` バリアントを追加する。
3. **未保存章ガード・楽観的競合検知・`AI_WINDOW` ⇔ `"main"` 双方向同期（`production.rs`・`AiWindow.tsx`・`aiWindowSync.ts`・`LineNotesPanel.tsx`）**
   - **未保存章（dirty / 外部競合）ポリシー**：AI 生成（単発・バッチ・比較）および AI 採用（`adopt_translations` / `adopt_comments`）は、対象章に未保存編集または未解決の外部競合がある場合は保存を促して拒否する（未保存メモリ由来の `source_hash` がディスク YAML へ書き込まれるのを防止）。手動保存 `set_translation` は執筆フローを止めないよう許可するが、対象章が未保存／競合中は `source_hash` を付けず `Unmeasured` として保存し、画面に控えめな注意を表示する。
   - **手動保存コマンドの楽観的競合検知**：`set_comment` および非同期化した `set_translation` に任意の `expected_session_id`・`expected_current` 引数（UI からは必須送信、既存 CLI／テスト互換は維持）を追加し、別ウィンドウ採用や外部編集で値が変わっていた場合は無断上書きを拒否する。
   - **クロスウィンドウ同期と下書き競合 UI**：`AiWindowMutation` に `{ kind: "notes", session_id, file, lang? }` を追加し、`AiWindowContext`（`aiWindowSync.ts`）に `notesVersion` およびハンドオフ用 `{ requestedTask?, requestedScene?, requestedLang?, requestedSeq? }` を追加する。`AiWindow.tsx` の `case "notes"` で `notesVersion` 更新を受信し、`App.tsx` でも `AiWindowMutation::Notes` 受信時に `notesVersion` と `provenanceVersion` を更新する。`LineNotesPanel` の未保存下書きは「編集開始時の基準値（baseline）」を保持し、`notesVersion` 更新でディスク側の値が基準値と食い違った場合は、下書きで通知なしに上書きせず非破壊の競合通知（最新を採用／自分の下書きを維持）を表示する。
4. **共有実制作プランナ・`ContextSources` スナップショット・0 件ショートサーキット・関係性動的節（`crates/scn-core/src/ai/production.rs`・`context.rs`・`task.rs`・`run.rs`）**
   - `ContextSources` に凍結済みの翻訳・コメントスナップショットを保持（破損 YAML は即 fail-closed 拒否し、空マップとして誤分類しない）し、単発・比較・バッチ・CLI 文脈プレビューが共通のプランナ（`plan_translation_task` / `plan_acting_notes_task`）を通る設計にする。
   - 対象行が 0 件の場合はエラー／失敗履歴にせず、モデル解決・クラウド送信確認・LLM 呼出の前に型付き **`NoTargets { reason }`** を返してトークン消費ゼロで正常終了する。
   - `translate_scene` / `acting_notes` で `route`（JSON リクエスト）が欠落・不正な場合は通知なしに元タスクへフォールバックせず必ずエラーにする（Tauri・CLI 双方）。
   - **トリム可能な動的文脈節（`context.rs`）**：`SECTION_ORDER` と `TRIM_ORDER` に専用の動的節（`scene_relationships`・`scene_existing_translations`［最大 12 件の近傍 `Fresh` 訳］・`scene_existing_comments`［既存メモ参照］）を追加し、無制限な参考情報をトリム不能な `task.prompt` へ詰め込んで 8K ローカルモデルの `BudgetTooSmall` を招くのを防ぐ。関係性抽出は `Entry::outgoing_refs` ベース（2 端点がシーン内登場キャラに一致するものを優先、登場キャラ 1 名以下なら 1 端点一致も許容）とし、`!(fixed_prefix && task.context.contains(&ContextItem::Terms))` のときのみ動的添付＋組み立て済み `terms` とエントリパス単位で重複排除する。`entry_context` も更新して `BibleScreen` の「AI に渡す内容」開示を正確にする。
   - **5 系統全対応と送信前開示**：OpenAI 互換 API（`strict: true`）・Anthropic API（`output_config.format`）・Codex CLI（`strict_schema`）・AGY CLI（基底スキーマ）・Claude Code CLI（通常 JSON 指示＋1 回自動修復）の 5 系統すべてで構造化出力 ON/OFF・nullable 項目・崩れた応答の修復をテストする（ネイティブ `Provider::Gemini` は見送り継続）。クラウド送信確認（`ai_prepare` / 比較 / バッチ）では実効送信先と含まれる実制作情報カテゴリ（既存訳・既存演出メモ・関係性）を明示開示する。

---

### T6-11 キャラ設定・用語集・関係性つきの AI 多言語翻訳（`i18n/<lang>.yaml` 連携）

**目的**：登場キャラの一人称・口調・関係性・作品用語集・直前文脈を踏まえて、未訳行／原文変更行のみを高品質に翻訳提案し、単一シーン（チャンク単位）および章／ルート／作品全体バッチの両方で差分確認・人間訳保護・選択採用・1 手 Undo まで一貫して行えるようにする。

**設計**
1. **`i18n.rs` 基盤拡張：統一再帰行抽出・正規化原文ハッシュ・4 状態＋重複検知（`crates/scn-core/src/i18n.rs`・`workspace.rs`）**
   - **統一再帰行抽出（`collect_translatable_lines`）**：既存の `collect_translatable_ids` と同じく `Op::If`・`Op::Choice` 本体も再帰走査し、`Op::Say`（`speaker`・`display_name`・`style`・`text: Vec<IrInline>`）・`Op::Narrate`（`text`）・`Op::Choice`（`line_id` と `prompt` が両方ある問いかけ＋各 `IrOption.text`）を IR 順に抽出する。ステータス計算・翻訳生成・採用検証・履歴再照合のすべてがこの単一関数を共有する。
     - 作品全体で重複する `line_id`（E301）は `Ambiguous` として抽出対象・採用対象から安全除外し、警告・`duplicate_ids` へ報告する。
     - ※ 選択肢の問いかけ文（`Choice.prompt`）は `i18n` 進捗・翻訳対象に含める一方、現行 `plain_text_with_translations` が選択した選択肢ラベルのみを出力する仕様であることは UI・仕様書へ明記する。
   - **正規化原文ハッシュ（`line_source_hash(line: &TranslatableLine) -> String`）**：
     - 行種別（`say` / `narrate` / `choice_prompt` / `choice_option`）・話者 ID・`display_name`・`style`（通常台詞⇔心の声の変更を検知）・意味インライン列（`Text`・`Ruby`・`Emphasis`・`Interpolation { expr_text }`・`LineBreak`）のみから FNV-1a 64-bit 16 桁 hex を算出する。
     - **演出専用インライン（`Wait`・`PageBreak`・`Se`・`Speed`）はハッシュに含めない**（間や効果音の微調整だけで大量の確定訳が偽 `Stale` になるのを防ぐ）。
   - **正規訳文表現と `{=式}` 検証（`plaintext.rs` 100% 互換）**：
     - `i18n/<lang>.yaml` に保存する訳文の正規表現を **「平文テキスト＋改行 `\n`＋原文どおりの `{=式}` 埋め込みのみ」** と定義する（ルビ `｜《》`・傍点 `《《》》`・演出命令 `{w}`/`{p}`/`{se}`/`{speed}` は翻訳プロンプトで出力禁止とし、`plaintext.rs` の `escape(tr)` による文字化け・生コマンド露出を防ぐ）。
     - 検証器は原文と訳文の `{=…}` を **多重集合（multiset）** として比較し、欠落・余剰・式改変・混入した演出命令や `《` を `warnings: Vec<String>` として差分カードへ明示警告する。
   - **既存 `i18n/<lang>.yaml` 互換・4 状態分類・行単位状態 API**：
     - `StoredTranslation::Structured` は `source_hash: Option<String>` を未知キー `extra` から独立して解析・保持する。`source_hash` は 16 桁小文字 hex のみ有効とし、不正形式は `Unmeasured` 扱い＋診断メッセージを出す。空白のみの値は `Untranslated` に統一する。
     - 4 状態（`TranslationLineState`）：`Untranslated`（不在 / `Null` / 空白のみ）・`Stale`（有効 `source_hash` があり現行ハッシュと不一致）・`Fresh`（一致）・`Unmeasured`（平文や `source_hash` なし／不正形式の既存訳）に加え重複行は `Ambiguous`。
     - `TranslationStatus` に `stale_lines`・`unmeasured_lines`・シーン別 `stale`/`unmeasured` に加え、バックエンド計算の **`stale_ids: Vec<String>`・`unmeasured_ids: Vec<String>`・`duplicate_ids: Vec<String>`** を追加する（TypeScript 側へ IR ハッシュ計算を重複実装せずに `LineNotesPanel` の現在行 `Stale` バッジを駆動する）。
     - 手動保存（公開 `i18n::set_translation` 署名は後方互換維持し `set_translation_with_hash` を追加）：クリーンな章の通常行なら現行 `line_source_hash` を `{ text, source_hash }` で更新、孤立／重複／未保存章なら `source_hash` を付与・残存させない。`ai` 由来行の編集は `ai-edited`、空文字削除時は `human` を `ai/provenance.jsonl` へ記録する。既存 YAML に `#` コメントが含まれる場合は全再書込でコメントが消える旨を採用前警告に表示する。
   - **人間訳保護の採用契約（`Workspace::adopt_translations`）**：
     - **生成対象と既定の一括採用対象を明確分離**し、バックエンドで強制する：
       - 既定の一括採用（`allow_replace_protected: false`）で自動許可されるのは **「未訳（不在／`Null`／空）」** または **「`Stale` かつ最新出自が `ai`」** の行のみ。
       - 既存訳が **`human`・`ai-edited`・出自不明（`Unmeasured` 等）** の行は、警告ゼロであっても一括採用で上書きせず、UI で個別チェック＋明示置換フラグ（`allow_replace_protected: true`）を付けた行のみ採用する。
     - 採用リクエスト各項目はバックエンドが送信時に凍結した不変ベースライン（`expected_source_hash`・`expected_current_text`・`expected_origin`）と現行ディスク／IR を照合し、重複 `line_id`・未保存章・原文変更・途中手動編集をすべて fail-closed で検証する。

2. **AI タスク定義 `translate_scene`・単発 1 チャンク完結・構造化出力・履歴（`crates/scn-core/src/ai/`）**
   - **新組み込みタスク `translate_scene`（`crates/scn-core/templates/ai/translate_scene.yaml`）**：
     - `level: propose`、`output: translations`（`TaskOutput::Translations`）、`model: cloud`、`default_role_for_task` は `ModelRole::Writing`、`target_lang: Option<String>` を `AiTask` へ保持。
     - `context`: `concept`, `style`, `characters`, `terms`, `previous_summaries`, `scene`。
     - `scaffold::TEMPLATES`（38→40）・`builtin_tasks()`（29→31、`houkago` 30→32、サンプル一致 19 は不変、`schemas` 11→13）で自動補完（`samples/` 無変更）。
   - **単発 1 チャンク完結プロトコル（`TranslateRequest`）**：
     - `{ kind: "translate_scene", lang: String, lang_label?: String, mode: "untranslated_and_stale" | "include_unmeasured" | "all_lines", line_ids?: Vec<String>, instructions?: String }`
     - 単発実行（`ai_prepare` / `ai_run` / `ComparePanel` / `RefineBar` / `streaming.ts`）は **常に「1 リクエスト＝1 チャンク」** を維持する（1 ダイジェスト＝1 クラウド確認＝1 実行＝1 履歴の契約を崩さない）。
     - チャンク上限は **「最大 40 行 かつ 原文文字数／出力トークン予算上限（既定 ~2,400 文字・`output_tokens` 連動）」** の両方で決定し、出力上限切れ（`max_tokens` で修復不能になる問題）を防ぐ。長大シーンでは単発画面に「次のチャンク（残り N 行）を翻訳」と「このシーンを全チャンク一括翻訳（バッチ `BatchScope::Scene` へ切替）」の両方を提示する。
   - **構造化出力スキーマ・欠落 ID 検知・不変ベースライン・履歴**：
     - スキーマ：`{"translations": [{"line": string, "text": string, "note": string | null}]}`（`required` は `run.rs:575-580` 規約準拠で `strict_schema` / `anthropic_schema` / AGY すべて通過）。
     - パース後検証：対象 `line_ids` 外の偽 ID・重複 ID・空白訳文を除外して `unread` へ記録し、さらに **`missing_line_ids = requested_ids − accepted_ids`** を必ず算出する。非空チャンクで応答が空（`ExplicitEmpty`）なら失敗扱い、一部欠落時は `missing_line_ids` を明示警告し欠落行のみの再試行を可能にする。
     - バックエンドが `RunOutcome` の各提案へ送信時スナップショット由来の不変ベースライン（`source_hash`・`source_text`・`baseline_text`・`baseline_origin`・`warnings`）を必須添付する。
     - `HistoryTarget` へ `lang: Option<String>`、`HistoryPayload::Translations { lang, scene, items }`（`<think>` 除去、`instructions` / 生 `route` は非保存）を追加。`ai_history_get` で現行 IR／YAML と再照合し、ベースライン欠落や `payload_omitted` はコピー専用にする。

3. **章・ルート・作品全体（＋単一シーン全チャンク）の一括翻訳バッチ（`crates/scn-core/src/ai/translate_batch.rs`・`app/src-tauri/src/ai_production.rs`）**
   - 対象範囲は `TranslateBatchScope`（`Scene` / `Chapter` / `Route` / `Project`）＋`lang`＋`mode`（既定 `untranslated_and_stale`）＋`skip_stubs`（既定 `true`）＋任意 `instructions`。
   - **原則：バッチ実行中は `i18n/<lang>.yaml` へ一切自動書込しない**。
   - **言語別独立チェックポイント（`.cache/ai-translate-batch-<lang>.json`）とサイズ上限**：
     - `cache.rs` 経由で **言語ごとに独立保存**（`zh-CN` を開始しても未採用の `en` 案を消さない）。未採用の提案が残っている同言語で新規開始する場合は明示確認を必須とする。
     - 書込前に直列化サイズを検証し 16 MiB 上限未満を保証（超過時は保存失敗を明示通知し、既存読取可能状態を壊さない）。
     - 計画時（`ai_translate_batch_plan`）に `i18n/<lang>.yaml` のハッシュも含む不変プランを登録し、各チャンクの **凍結 `line_ids` 集合**・チャンクキー（`lang + scene_id + chunk_line_ids_hash`）・各行の不変ベースライン（`source_hash`・`baseline_text`・`baseline_origin`）・行状態（`pending / adopted / rejected`）を保持する。
     - **一部採用後の再開＆欠落行 `Partial` 再試行**：再開用 `input_digest` には同シーンの可変な既存確定訳を含めず、計画時の対象 `(line_id, source_hash)`＋静的文脈＋`instructions_hash`＋`execution_signature` から算出する。すでに現行 YAML で `Fresh` 化（採用済み）の行はスキップし、一部欠落チャンクは **`Partial`** として有効提案を保持したまま `missing_line_ids` のみ再試行する。
   - **種別付きプロセス排他（`AppState.batch`）**：`BatchRunning`・`BatchActiveRun`・`ai-batch-changed` に `kind: BatchKind`（`Inspect` | `Translate { lang }`）を導入し、`auto → batch` の固定ロック順を保ちつつ点検バッチ UI と翻訳バッチ UI が互いの実行状態を誤表示しないようにする。
   - **集約差分レビュー＆選択採用**：全シーンの提案を現行 IR・現行 YAML・最新出自と再照合し、陳腐化・途中編集競合・人間訳保護・`{=式}` 警告・欠落行バッジを明示したうえで「チェック選択採用」「シーン単位採用」「安全な未訳／AI旧訳のみ一括採用」＋1 手 Undo で反映する。

4. **UI 統合（`LineNotesPanel.tsx`・`TranslationWorkbench.tsx`・`AiScreen.tsx`・`AiWindow.tsx`・`ComparePanel.tsx`・`HistoryView.tsx`）**
   - **`LineNotesPanel.tsx`**：言語進捗に `未訳`・`要再翻訳（stale）` バッジを表示（言語未作成時でもワークベンチ起動可）。現在行が `stale_ids` に含まれれば「原文が変更されています（要再翻訳）」、AI 出自なら `AI` / `AI編集` バッジを表示。「このシーンを AI 翻訳」から `{ task: "translate_scene", scene, lang }` を `AiScreen` / `AI_WINDOW` へ引き継ぐ。
   - **`TranslationWorkbench.tsx`**：1 シーン翻訳（1 チャンク＋次チャンク／全チャンクバッチ切替・`RefineBar`［チャンク／行単位フォーマッタ追加］・ストリーミング・`ComparePanel`［`externalCompareRequest` 経由、`isStandaloneCompareTask` は `false`］・`HistoryView`）と一括翻訳バッチをシームレスに切替可能。各行の訳文インライン編集・キーボード確定／キャンセルはすべて `isComposingKey` で IME 安全にし、`tokens.css` 規約を厳守する。

**完了条件**
- [x] `i18n.rs` / `provenance.rs` / `workspace.rs` の統一再帰抽出・`line_source_hash`（演出インライン非含有・`style`/`display_name` 含有）・4 状態＋`stale_ids`/`unmeasured_ids`/`duplicate_ids`・`is_production_file` 分離（`is_field_file` 不変）・非シンボリックリンク検証・人間訳保護付き `adopt_translations`・出自追記失敗ロールバック注入テスト・`restore_production_file`（自己削除監視抑制・`prior_provenance` 検証・ロールバック注入）の Rust テストがある
- [x] `translate_scene` の共有プランナ・破損 YAML 拒否・未保存章拒否・0 件 `NoTargets`・`scene_relationships`/`scene_existing_translations` 動的トリム節＆`entry_context`・1 チャンク上限（行数＋文字数）・`translations_schema` 5 系統互換（構造化 ON/OFF・nullable・修復）・`{=式}` 多重集合警告・`missing_line_ids` (`Partial`)・履歴不変ベースライン往復・言語別翻訳バッチ（`FixedPrefix`・一部採用後再開・16 MiB 上限・`BatchKind` 排他・ゼロ自動書込）・`scn ai context` CLI の Rust 結合テストがある
- [x] `model.ts` / `history.ts` / `compare.ts`（`never` 網羅化）・`refineFormat.ts`・`LineNotesPanel`（`stale_ids`・出自バッジ・下書き競合 UI・起動ハンドオフ）・`TranslationWorkbench`・`ComparePanel`・`HistoryView`・`AiWindow` 双方向同期・`ExportScreen`・IME (`isComposingKey`)・`tokens.css` のフロント単体テストが通る
- [x] `docs/spec/project-files.md`・`docs/guide/scn.md`・`docs/guide/app.md` の更新、およびテンプレート／組み込みタスク件数テスト（`TEMPLATES` 38→40、組み込み 29→31、`houkago` 30→32、サンプル一致 **19** 不変、スキーマ 11→13）が通る

---

### T6-12 収録演技メモ（行コメント `notes/comments.yaml`）の AI 提案と選択採用

**目的**：登場キャラ設定とシーン前後の流れ（感情の起伏・関係性・既存演出指示）から、台詞行ごとの感情・テンポ・ニュアンス等の収録演技メモ案を生成し、既存の人間の演出メモを壊さずに選択採用できるようにする。

**設計**
1. **`comments.rs` 基盤拡張：安全な選択採用・冪等追記マージ・混合出自・競合検知（`crates/scn-core/src/comments.rs`・`workspace.rs`）**
   - `LineComment` の YAML 構造（`{ text, kind, updated_at }`＋未知キー保持）は完全後方互換のまま維持する（`LineNotesPanel`・`script.rs --with-comments` がそのまま連動）。
   - **出自記録と混合出自規則（`ai/provenance.jsonl`）**：`file: Some("notes/comments.yaml"), key: Some("<line_id>")` で共通土台を使用。
     - 新規作成・明示置換で AI 案を書き込んだ行：`origin: "ai"`
     - 人間メモまたは `ai-edited` メモへ AI 案を追記マージした行：人間文と AI 文の混合のため **`origin: "ai-edited"`**
     - 既存の `Workspace::set_comment` で `ai` 行を人が編集したら `ai-edited`、削除したら `human` を記録。
   - **既存メモ保護の 3 モード（`CommentAdoptMode`）と冪等性**：
     - `SkipIfExists`：既存メモがある行はスキップ（既定の一括安全動作）。
     - `Append`（冪等追記マージ）：正規化比較で同一提案が既に `existing.text` に含まれていれば重複追記せず `AlreadyPresent` としてスキップ。未含有なら改行区切りで追記し、既存 `kind` を維持する（既存 `kind` が `"収録"` 以外のときのみ先頭に `【収録】` ラベルを付け、既存 `kind == Some("収録")` のときは二重ラベルを避ける；`kind` 未設定時は `"収録"` を付与）。
     - `Replace`（明示置換）：ユーザーが明示確認した行のみ新メモ（`kind: "収録"`）で置換。
   - **安全一括採用＆1 手 Undo（`Workspace::adopt_comments`・`Workspace::restore_production_file`）**：
     - `T6-11` と共通のトランザクション保護（`expected_session_id`・未保存章拒否・ブランチ自律実行排他・重複 `line_id` リクエスト拒否・非シンボリックリンク検証・現行 IR `line_source_hash` ＆現行 `(text, kind)` 楽観的競合検知・出自追記失敗時ロールバック・1 手 Undo）を適用する。

2. **AI タスク定義 `acting_notes`・厳格な未記入フィルタ・構造化出力・整形（`crates/scn-core/src/ai/`）**
   - **新組み込みタスク `acting_notes`（`crates/scn-core/templates/ai/acting_notes.yaml`）**：
     - `level: propose`、`output: acting_notes`（`TaskOutput::ActingNotes`、`#[serde(rename = "acting_notes")]` 明示）、`model: local`、`default_role_for_task` は `ModelRole::Writing`。
     - `context`: `concept`, `style`, `characters`, `previous_summaries`, `scene`（`terms` を持たないため、共通の動的 `scene_relationships` 節が `FixedPrefix` / `Compact` 双方で確実に添付され、`entry_context` にも開示される）。
     - クラウド系接続先や役割プロファイルが実効選択された場合は、送信前確認で実効送信先と「既存の演出・収録メモが含まれる」旨を明示開示する。
   - **構造化リクエスト（`ActingNotesRequest`）と厳格フィルタ**：
     - `{ kind: "acting_notes", scope: "dialogue_only" | "dialogue_and_narration", only_uncommented: bool, speakers?: Vec<String>, direction?: String, line_ids?: Vec<String> }`
     - 対象行抽出は `T6-11` と共通の再帰抽出器（`Op::If`/`Op::Choice` 含む、重複 `line_id` 除外）を使用。`scope: "dialogue_and_narration"` かつ `speakers` 指定時は該当話者の台詞のみに絞る。長大シーンは `T6-11` と共通の 1 チャンク上限（最大 40 行＋文字数予算）＋「次のチャンク」で安全処理する。
     - **`only_uncommented: true` の厳格分離**：既存コメントがある行は読取専用の動的節 `scene_existing_comments`（参考文脈）にのみ載せ、出力許可対象集合（`eligible_line_ids`）からは **完全除外** する。パーサは初回応答・JSON 修復後応答の双方で `eligible_line_ids` 外部の行を fail-closed 拒否する。
     - 対象行 0 件なら LLM を呼ばずに型付き `NoTargets` で正常終了する。
   - **構造化出力スキーマ（`acting_notes_schema`）・二重括弧回避整形・履歴**：
     - スキーマ：`{"notes": [{"line": string, "emotion": string | null, "tempo": string | null, "note": string}]}`（5 系統互換＋JSON 自動修復）。
     - **整形規則（`format_acting_note(emotion, tempo, note)`）**：`script.rs --with-comments` が `[収録] ...` を前置するため、感情・テンポは角括弧 `[...]` を避けて **`（照れ隠し・少し間を置いて）語尾を弱めに、視線を逸らす感じで`** の形式とし、`[収録] [照れ隠し]` の二重角括弧を防ぐ。
     - `ActingNotes` のスパース応答（一部行のみ提案）は正常な結果として許容しつつ、読取不能（`Unreadable`）と正当な空提案と対象 0 件（`NoTargets`）を明確区別する。
     - バックエンドが各提案へ不変ベースライン（`source_hash`・`existing_text`・`existing_kind`・`existing_origin`）を必須添付し、`HistoryPayload::ActingNotes { scene, items }`（`<think>` 除去、`direction` / 生 `route` 非保存）として保存・ライブ再照合する。

3. **UI 統合と台本書き出し連動（`LineNotesPanel.tsx`・`ActingNotesWorkbench.tsx`・`AiScreen.tsx`・`ExportScreen.tsx`）**
   - **`LineNotesPanel.tsx`**：行メモ節に「このシーンの演技メモを AI 提案」ボタンを配置し、`{ task: "acting_notes", scene }` を `AiScreen` / `AI_WINDOW` へ引き継ぐ。`aiFieldMap` から `notes/comments.yaml` の `AI` / `AI編集` バッジを表示。
   - **`ActingNotesWorkbench.tsx`**：対象シーン・範囲（台詞のみ／台詞＋地の文）・話者絞り込み・未記入行のみ・演出方針メモを指定して実行。地の文を含める選択時は **「台本 CSV/XLSX（`--with-comments`）へ出力されるのは台詞行のみ（地の文のメモはエディタ内参照用）」** と明示注記する。
   - 結果カードで話者・原文・感情/テンポ・提案メモ（インライン微調整可、IME 安全）・既存メモ比較を並べ、既存メモ行は既定チェックオフ＋`スキップ`／`追記マージ`／`置換` を明示選択。`RefineBar`・ストリーミング・`ComparePanel`（`externalCompareRequest` 経由）・`HistoryView`・1 手 Undo すべてに対応し、`script.rs --with-comments` の CSV/XLSX 出力（複数行・引用符・再収録候補併用）を結合テストで検証する。

**完了条件**
- [x] `comments.rs` / `workspace.rs` の `adopt_comments`（`SkipIfExists` / 冪等 `Append`＋`ai-edited` 出自 / 明示 `Replace`・重複 `line_id` リクエスト拒否・原文ハッシュ＆現行 `(text, kind)` 楽観的競合検知・出自追記失敗ロールバック注入）・`restore_production_file` 1 手 Undo・`script.rs --with-comments`（CSV/XLSX の複数行・引用符・`[演出]`＋追記・再収録候補併用）の Rust テストがある
- [x] `acting_notes` の共有プランナ・0 件 `NoTargets`・`only_uncommented: true` 厳格除外（初回＆修復後）・`scene_relationships`/`scene_existing_comments` 動的節＆`entry_context`・`format_acting_note`（二重角括弧回避）・`acting_notes_schema` 5 系統互換・履歴不変ベースライン往復の Rust 結合テストがある
- [x] `LineNotesPanel`（AI 起動・出自バッジ・下書き競合 UI）と `ActingNotesWorkbench`（話者絞り込み・地の文注記・既存メモ保護 3 モード・インライン編集・選択採用・1 手 Undo・リファイン・比較・履歴・IME 安全・`tokens.css`）のフロント単体テストが通る

---

## Wave 3 設計判断（着工前確認項目 → 合意後に D105 へ記録）

3 者並列 `/tri-review`（Gemini・Codex・Claude）の指摘を反映したうえで、Wave 3 着工前に以下の **6 点** を確認したい（すべて推奨案で進めてよいか）：

1. **`i18n/<lang>.yaml` の `source_hash`・未保存章・人間訳保護のポリシー（`T6-11`）**
   - **推奨案**：クリーンな章の AI 採用および手動保存時に `{ text, source_hash }`（16 桁 FNV-1a、話者・`display_name`・`style`・本文意味インラインを含め、**待ち時間・効果音・速度・改ページなどの演出専用インラインは含めない**）で保存し、既存の手書き平文や不正ハッシュは `Unmeasured` として区別する。既定の AI 生成対象は **`Untranslated`＋`Stale`** のみ、さらに **既定の一括採用は「未訳」または「`Stale` かつ AI 出自（`ai`）」のみに限定** し、人間訳・`ai-edited`・出自不明の行はバックエンド強制で個別明示確認がない限り上書きしない。対象章に未保存編集があるときは AI 生成・採用を拒否し、手動保存のみ `source_hash` なし（`Unmeasured`）で許可する。
   - **代替案**：既存平文や人間訳の `Stale` 行も一括採用の対象に含め、未保存バッファの原文ハッシュもそのままディスクへ書き込む。
2. **訳文に許容するインライン記法と `plaintext.rs` 互換性（`T6-11`）**
   - **推奨案**：`i18n/<lang>.yaml` の正規訳文表現を **「平文テキスト＋改行 `\n`＋原文どおりの `{=式}` 埋め込みのみ」** とし、翻訳プロンプトでルビ `｜《》`・傍点・演出命令（`{w}`/`{p}`/`{se}`/`{speed}`）の出力を禁止、パーサ側で `{=式}` の多重集合一致と混入記法を警告する。既存の `plain_text_with_translations`（`escape(tr)` のみ適用）を壊さず 100% 互換を維持する（選択肢問いかけ文は翻訳管理対象としつつ、通読テキスト書き出しでは現行どおり選択した選択肢のみ出力する旨を明記）。
   - **代替案**：`plain_text_with_translations` 側を拡張して訳文内のルビ・傍点・`{=式}` 評価パーサを新設する。
3. **長大シーンの単発翻訳チャンク方式と、言語別一括翻訳バッチ（`T6-11`）**
   - **推奨案**：AI は共作者の原則に従い、バッチ実行中は `i18n/<lang>.yaml` へ自動書込しない。単発 `translate_scene`（`ai_prepare`・`ComparePanel`・`RefineBar`）は **1 リクエスト＝1 チャンク（最大 40 行かつ文字数／出力トークン予算上限）** に固定してクラウド確認ダイジェスト・ストリーミング・リファインの整合を守り、長大シーンは「次のチャンク」または **バッチ（`BatchScope::Scene`）への 1 クリック切替** で全行処理する。バッチチェックポイントは **言語別に独立保存（`.cache/ai-translate-batch-<lang>.json`、16 MiB 上限検査つき）** し、未採用案が残っているときの破棄は確認必須、計画時に凍結した行 ID 集合＋行別状態（`pending`/`adopted`/`rejected`）＋欠落 ID の **`Partial` 部分再試行** で一部採用後の再開も壊れないようにする。`AppState.batch` には `Inspect | Translate { lang }` 種別を追加して排他しつつ UI 表示を分離する。
   - **代替案**：単発 `ai_run` 内部で複数チャンクを連続実行し、バッチチェックポイントは全言語共通の 1 ファイルで上書き運用する。
4. **収録演技メモ（`notes/comments.yaml`、`T6-12`）の対象範囲・既存メモ保護・整形・混合出自**
   - **推奨案**：既定は **台詞行のみ（`dialogue_only`）かつ未記入行のみ（`only_uncommented: true`）** とし、既存コメント行は読取専用の参考文脈にのみ載せて出力パーサ（初回＆修復後）で厳格除外する。採用時は既定 `SkipIfExists`、明示選択時は **冪等な `Append`（同一内容なら重複追記しない・既存 `kind` 維持・人間メモへの追記は `origin: "ai-edited"` と記録）** または `Replace` を選択可。メモ整形は `script.rs` の `[収録]` との二重角括弧を避け **`（感情・テンポ）本文`** とする。地の文メモを含める場合は「台本 CSV/XLSX へ出力されるのは台詞行のみ」と UI に明示する。
   - **代替案**：既存コメント行も常に生成対象へ含め、追記マージも `origin: "ai"` として記録する。
5. **実制作ファイルの出自統合・トランザクション補償・クロスウィンドウ同期（`T6-11`・`T6-12` 共通）**
   - **推奨案**：`ai/provenance.jsonl` の既存 JSONL 記録形式と `builtin_tasks()` 自動補完（`samples/` 無変更）を再利用する一方、既存の Markdown 用 `is_field_file()` は広げず **専用述語 `is_production_file()`＋YAML 値読取** を新設して `ai_lines`・`export/provenance.csv`・`scn provenance`・`LineNotesPanel` バッジへ安全統合する（`ExportScreen` では翻訳・行メモ件数を企画書・設定DB件数と区別して表示）。採用・1 手 Undo（`restore_production_file`）では作品内シンボリックリンク拒否と出自追記失敗時の対称ロールバックを必須化し、`AI_WINDOW` ⇔ `"main"` の `notes` 双方向同期と `LineNotesPanel` の下書き基準値による競合通知＋手動保存の楽観的競合検知を備える。
   - **代替案**：既存の `is_field_file()` をそのまま YAML へ拡張し、手動保存には楽観的競合検知を入れない。
6. **クラウド送信時の実制作情報開示（`T6-11`・`T6-12` 共通）**
   - **推奨案**：`acting_notes` は既定 `model: local`、`translate_scene` は既定 `model: cloud`（役割プロファイルで変更可）とし、クラウド接続先が実効選択された場合は、既存の送信前確認ダイアログに **実効送信先・含まれる実制作情報カテゴリ（既存訳・既存演出メモ・キャラ関係性）** を明示表示して確認する（別個のオプトイン設定は増やさず既存のクラウド確認基盤へ統一）。
   - **代替案**：既存演出メモのクラウド送信だけ別個の設定トグルを環境設定へ新設する。
