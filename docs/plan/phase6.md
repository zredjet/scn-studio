# フェーズ6 作業手順：AI 機能の体験・品質・コスト効率の底上げ（Wave 0〜3）

フェーズ6では、フェーズ5（Wave 0〜4）で整えた AI ワークベンチ・実制作基盤・別ウィンドウの上で、AI 機能の **実行基盤（キャッシュ・構造化出力・自動修復）**（Wave 0）、**共作ループと修正動線（軽量リファイン・ストリーミング表示・全指摘／診断からの 1 クリック修正）**（Wave 1）、**運用とスケール（役割別モデルプロファイル・履歴永続化・並列比較・一括バッチ点検）**（Wave 2）、**実制作 AI 拡張（多言語翻訳・収録演技メモ）**（Wave 3）の 6 テーマを段階的に計画・実装する。

状態：Wave 0 完了（D102、2026-12-30）。Wave 1（T6-05〜T6-06）詳細設計の確認待ち。

---

## 共通方針・制約

1. **scn-studio の原則を守る**：
   - テキストが正（重い独自チャット DB は持たない。キャッシュ・実行履歴など派生データのみ作品フォルダの `.cache/`［`.gitignore` 対象］へ置く）。
   - AI は共作者（人が書いた行・設定値を黙って上書きせず、差分・候補・提案として出す）。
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
   - `content_digest` に実効 `structured` フラグ・`effort`・`output_tokens`・`prefix_mode` の識別要素も含め、下見と実送信の乖離を防ぐ。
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
   - `parse_entries_draft()` は **配列形式 `[{"key": "...", "value": ...}]`** と **従来のオブジェクト形式 `{"key": ...}`** および `fields: null` のすべてを同一の型検証パイプラインで受け入れる。配列形式の重複キーは先勝ち＋`notes` 警告、不正要素（`key` 欠落・非文字列等）も `notes` に記録する。また `FORESHADOW_PAYOFF` の配列検証で非文字列混入（`["s001", false]`）を弾く既存バグも合わせて防ぐ。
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
     - その他の JSON タスク + `structured == true`：冗長な JSON テンプレートや矛盾する NDJSON 指示（「1行に1つの JSON」「何も返さない」）を除き、**最上位キーと項目キーを示す 1 行**（`response_format` を黙って無視する一部互換サーバーへの保険）＋ドメイン規約（`^` 抜き行 ID・指摘無しは空配列・該当しない任意項目は `null`・タスク依頼文の個別形式指定よりこの JSON 構造を優先すること［`concept_questions.yaml` との衝突解消］）を簡潔に渡す。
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
     - OpenAI `refusal`（`delta.refusal` / `message.refusal` を新設抽出して保持）・`content_filter`・`ThinkingOnly`・`stop_reason == "length" | "max_tokens"`（途中切れで後ろの項目が欠落しているため、黙って切り詰めて「完品」扱いしない）。
     - `ParseReport::ValidItems`（部分成功を含む）または `ParseReport::ExplicitEmpty`。
   - **発動条件**：上記除外に該当せず、`ParseReport::MalformedItems` または `ParseReport::Unrecognized`（非空テキストあり）のときのみ 1 回だけ発動する。
   - **クラウド送信前確認（`confirm_before_send`）との整合（設計判断 #4）**：
     - `confirm_before_send == true` の接続先では、ユーザー確認済みの内容以外を黙って送らない原則（D093・D094）に従い、確認画面に「JSON が読めないとき同じ接続先へ 1 回だけ整形リトライする」旨を明示して許可に紐づける（または `confirm_before_send == true` のときは自動修復を無効化する）方針を合意して D102 へ記録する。
3. **軽量修復リクエストの組み立てと結果検証**
   - 作品全文脈は再送せず、同一接続先へ最小構成で 1 回だけ送る：
     - `system`：元の応答を事実・意味を変えず有効な JSON へ整形する専用指示（`DiffScope::Selection` 時は `"line": "selection"` 規約を明記）。欠落項目や新しい事実を創作しないことを明記。
     - `user`：① 失敗診断（`serde_json` エラー箇所や不足必須キー）、② 期待 JSON Schema（タスク単位のコンパクト形式）、③ `<broken_output>...</broken_output>` で区切った元の壊れた応答テキスト。
     - **切り詰め禁止の安全予算チェック**：`repair_system + schema + diagnostic` の見積もりトークンを `limit` から差し引き、**元の壊れた応答が切り詰めなしで収まる場合のみ** 修復を実行する（収まらなければ黙って切り詰めず修復を見送り、初回結果を維持する）。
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
     - `auto.rs` 専用の `Meter::call_repair` を設け、`Halt::Budget` 超過時はスキップ・`Halt::Cancelled` のみ即中断（書き込み直前にも `cancelled()` を再確認）・その他の失敗は初回結果へ安全に戻し、`inspect()` で読めなかった指摘は黙って「問題なし」にせず `issues` へ明示記録する。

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

## Wave 1〜3 概要仕様（各 Wave 着手前に詳細仕様と設計判断を別途確定）

### Wave 1（AI 共作ループと修正動線の完成）

- **T6-05 結果カードからの「一言足して作り直す（軽量 1 往復リファイン）」＋ ストリーミング途中表示**
  - 深掘り候補（`field_candidates`）・続き候補（`continuation_candidates`）・試し掛け合い（`dialogue`）・言い換え（`diff`）・あらすじ（`plot`）・スタブ下書き（`draft`）・箱の案（`plot_candidates`）・アイデア候補（`idea_candidates`）等の結果カードに、短い追加指示欄（例：「もう少し皮肉っぽく」「3行短く」）と「この案をもとに作り直す」ボタンを追加する。
  - 重いチャット履歴 DB は持たず、「直前の生成結果＋追加指示」を `task_for` の構造化依頼として動的サフィックス側（`content_digest` 対象）に添えて 1 往復だけ再実行する（Wave 0 の固定プレフィックスによりキャッシュヒットを狙える）。
  - `ai-run-progress` イベントへ **試行番号（`attempt`）・フェーズ（`thinking` / `text` / `repairing`）・シーケンス番号付きのバッファ吐き出しチャンク** を載せ、AI パネル・エディタ右パネル・別ウィンドウでストリーミング途中経過を欠落・混線なくリアルタイム描画する（完了時は確定パース結果へ置換）。
- **T6-06 全指摘カード＆検証診断（段階 1・2）からの 1 クリック修正案生成**
  - フェーズ5 Wave 1（T5-05）の影響確認で確立した「指摘 → 対象に応じた修正案生成（`diff` / `field_candidates` / `plot`）」動線を共通化し、対象種別ごとの **診断→修正アクション対応マトリクス** を整備する：
    - 既存 AI 指摘カード：`tone_check`・`setting_check`・`wording_check`・`thin_branches`・`plot_review`・`concept_questions` 等（行 ID あり／シーン単位／企画・設定単位で分岐、未解決対象は直接採用を抑止）。
    - 検証画面（段階 1・2 診断）：未登録話者（`W202`：曖昧一致と未登録を区別）・未定義参照（`W806`：新規作成／修正へルーティング）・行き止まり／到達不能・表記ゆれ（`I204`〜`I206`）など AI 修正提案が有効な診断。
  - 未保存変更ガード・競合検知・出自記録・Undo をすべて既存採用経路と統一する。

### Wave 2（役割別モデル運用・履歴永続化・並列比較 ＋ 一括バッチ点検）

- **T6-07 役割別モデルプロファイル（高速／執筆／精密）と自動振り分け**
  - 環境設定（`ai.toml`）に用途別の役割プロファイル（`fast`［高速］／`writing`［執筆］／`precise`［精密］）を設け、任意の接続先・モデル・考える量（`effort`）を **不変の実行時オーバーレイ** として割り当てられるようにする（同一接続先を共有する別役割でもモデル・`effort` を干渉させない）。
  - 優先順位は「個別タスク上書き → 一括固定 → 役割プロファイル → タスク定義 → 既定 → 自動フォールバック」とし、送信無効クラウド・破損宣言・キーチェーンエラー時の fail-closed 規則と `Connection::destination()`・`content_digest()` への反映を維持する。
- **T6-08 AI 実行履歴の永続化（`.cache/ai-history.json`）と再確認・再採用**
  - 実行ごとのメタ情報（日時・タスク・対象・接続先・モデル・役割・トークン・キャッシュヒット／作成数・自動修復有無）と採用可能な構造化結果を `.cache/ai-history.json` へ保存する（作品ルート境界検証・マルチウィンドウ排他ロック付き原子的 read-modify-write・上限件数ローテーション・思考文や未採用ブレスト候補等の除外ポリシーを明確化。合わせて `store_summary` にもルート境界検証と原子的書き込みを適用する）。
  - 履歴タブから過去の提案を再表示・再採用（現在の本文・設定との最新照合付き）でき、モデル別のキャッシュ効率や消費トークンを振り返れるようにする。
- **T6-09 複数モデル並列比較（広幅 AI パネル／AI ワークベンチ）**
  - 実行モードを「通常実行」と「**副作用なしの比較実行（企画書・設定・下書き・あらすじ・要約キャッシュを自動書き込みせず、比較結果のみ保持）**」に明確分離する。
  - 広幅 AI パネル・AI ワークベンチ・別ウィンドウ上で、同一タスクを 2〜3 の接続先／プロファイルで並列実行し（実行 ID・モデル単位で独立キャンセル・独立状態管理）、生成案・指摘・トークン・キャッシュ・所要時間を横並び比較して、採用ボタンを押した 1 案だけを最新原稿へ安全に反映する。
- **T6-10 章・ルート・作品全体の一括バッチ AI 点検**
  - 複数シーン（章単位／ルート単位／作品全体）に対して `tone_check`・`setting_check`・`wording_check`・`scene_summary` などを一括実行できるバッチランナーを追加する（バッチ開始時の `ContextSources` を凍結＋Wave 0 の `FixedPrefix`＋Prompt Caching でヒット率を最大化。途中での接続先変更検知・クラウド送り先確認は自律実行と同じ安全境界を採用）。
  - 進捗表示・任意キャンセル・完了済み分の保持と「本文ハッシュ／タスク／実効モデル一致を検証したうえでの途中再開」に対応し、集約された指摘一覧から Wave 1 の 1 クリック修正案生成へ進める動線を備える。

### Wave 3（実制作 AI 拡張：多言語翻訳＆収録演技メモ）

- **T6-11 キャラ設定・用語集つきの AI 多言語翻訳**
  - 前提基盤として `crates/scn-core/src/i18n.rs` を拡張し、① 台詞・地の文・選択肢問いかけ・選択肢表示文の正規化原文ハッシュ関数、② `{ text, source_hash }` の構造化読み書き API（手動編集時にも `source_hash` を正しく更新し、既存プレーン訳を「未計測ベースライン」として区別）、③ 言語別の翻訳出自記録を整備する。
  - 登場キャラの一人称・口調・関係性・用語集・前後文脈を載せて未訳行／原文変更行のみを翻訳提案する（1 シーン単位＋章/全体バッチの両方に対応、Wave 0 の `FixedPrefix` キャッシュ活用）。
  - 採用時は現在の原文と現行訳を再照合したうえで差分確認・行単位／一括選択採用を行い、訳文と `source_hash` を原子的に更新する。
- **T6-12 収録演技メモ（行コメント）の AI 提案**
  - 既存の `notes/comments.yaml`（行 ID ベース）に対して、登場キャラ設定とシーン前後の流れから台詞行ごとの感情・テンポ・ニュアンス等の収録演技メモ案（`kind: 収録`）を構造化出力で生成する。
  - 既存の人間が書いた演出メモ（`kind: 演出` 等）を黙って上書きしないよう、既存コメントとの比較・追記マージ／明示置換の選択・採用前の楽観的競合チェック・AI 出自の扱い・台本書き出しの備考列連動オプションとの整合を担保する。
