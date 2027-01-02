---
paths:
  - "app/src/**/*"
  - "app/index.html"
  - "app/package.json"
  - "packages/**/*"
---

# フロントエンドの規約

## 基本

- TypeScriptは `strict`。`any` を使わない。コアから受け取るIRや診断の型は、1か所（`app/src/core/types.ts` など）で定義する。
- Reactは関数コンポーネントとフックで書く。状態はまずReact標準の仕組みで持ち、状態管理ライブラリを足すときは人に確認する。
- コアの呼び出し（Tauriの `invoke`）は1つのモジュール（`app/src/core/` など）にまとめ、コンポーネントから直接呼ばない。
- UIコンポーネント集は使わない。見た目は `docs/ui/tokens.md`（値の正式な定義は `docs/ui/mockups/scn-ui.css` の `:root`）のデザイントークンをCSS変数にして使う。部品と画面の並べ方は `docs/ui/mockups/` のモック v1、ルールは `docs/ui/decisions-v1.md`（実装で変えたことは同じ文書の最後）。
- 部品（ボタン `btn`、ラベル `tag`、警告バナー `notice`、入力欄、表など）は `app/src/styles/components.css` のクラスを使い、画面ごとの調整だけを `app.css` に書く。色・文字の大きさ（`--fs-*`）・太さ（400 と 600）・角丸（`--r-*`）はトークンから取り、影は使わない（例外は、塗った面の上の白の文字、左の線の inset、丸（50% と 999px）、相対の em の文字の大きさ。`app/test/styles.test.ts` が CSS と CodeMirror のテーマと構文の色を確認する。T4-16）。AI に依頼する操作のボタンには `shell/AiMark.tsx` のマークを付ける（U07）。`btn` は折り返さないので、狭い欄で長い名前のボタンを置くときは、その場で `white-space: normal` にするか、並べ方を変える。

## エディタ（CodeMirror 6）

- 日本語入力の変換中は、補完、自動整形、括弧の自動補完、ライブ解析の結果反映を行わない。判定には `view.composing` と compositionstart／compositionend を使う。
- 変換中は、本文を置き換えない（保存で付いた行ID、外部の変更の読み込み直し）。保存もしない。変換が終わってから行う。本文の置き換えは、全体を入れ替えず、違う範囲だけを置き換える（カーソルを動かさないため。`app/src/editor/replace.ts`）。ただし、読み込み直しで改行の種類（`\r\n` と `\n`）が変わるときだけは、エディタが改行を1種類しか持てないので、状態を作り直す（D045）。
- 外部の変更とのマージ（T2-7、D058）は、コア（`merge_view`・`apply_merge`）が行い、画面（`editor/MergePanel.tsx`）は競合を並べて選ばせるだけ。開く前に、まだ送っていない編集をコアへ送る。適用するときは、見せたマージの `token` を返す（コアが入力と照合する）。適用した結果は、開いたときの自分の本文と照合して置き換える（後で打った編集があれば置き換えずに、もう一度選ばせる）。
- マージの元は、通知の途中の競合と、置き換えを見送ったときだけ App が覚えて渡す（`mergeBases`。置き換えを依頼するときに、見送ったときの元を `replaceText` の4つ目の引数で渡す）。保存、読み込み直す、自分の変更を残す、マージで忘れる。
- 執筆表示（`app/src/editor/writing.ts`）は見た目だけを変え、本文の文字は変えない。飾りは Lezer の構文木から、見えている範囲だけを作る。改行をまたぐ置き換えは作らない（ビュープラグインからは作れない）。変換中は飾りを作り直さず、前の飾りを変更に合わせてずらすだけにし、変換が終わってから作り直す。
- AI が書いた行のマーク（`editor/provenance.ts`。T3-4）は、行末の行IDで出自を引いて、行に線を付けるだけ（本文は変えない）。変換中は作り直さず、前のマークをずらすだけ。出自はアプリが作品を開いたとき・保存と読み込み直しのたび・`ai/provenance.jsonl` が外部で変わったとき（変更の通知 `provenance`）に取り直す。`ai` は実線、`ai-edited` は点線（色だけで分けない）。
- 執筆表示では行IDを隠し、守る（`app/src/editor/lineid.ts`）。カーソルを行IDに入れない。人の編集の後、分割と結合で仕様書9節のルールどおりに行IDを置き直す。変換中の入力、取り消し、プログラムによる置き換えには手を出さない（D046）。
- 入力補助（補完ウィンドウ、括弧の補い、正規化、段落頭の字下げ。`complete.ts`・`typing.ts`）は、変換を確定した後か、変換を使わずに打った後（と Enter）にだけ動かす。補完は自動で出さず（`activateOnTyping: false`）、確定の後に開き、変換が始まったら閉じる。どの補助にも、変換中は動かないことのテストを付ける（D047）。
- 検索と置換（`@codemirror/search`。T4-14、U9）は Mod-F などで開き、欄は自前（`editor/findPanel.ts` の `createFindPanel`。モック 02b：件数・前後・正規表現・大文字と小文字・語として・すべて選ぶ・閉じる、置換・すべて置換、F2 への案内。開いたら `mount` で探す文字の欄にフォーカスを入れる。探す範囲（このファイル・すべての章・このシーン）と「本文だけ」（T4-22、N1）：この章の絞り込みは問い合わせの `test`（`findTest`。範囲は StateField の `findRanges` で、編集に合わせてずらす。新しい範囲は、Editor が `find` の prop の範囲を作ったときの本文とエディタの本文が同じときだけエディタの位置にして `setFindRanges` で入れ、変換中は終わってから入れる）。光らせ直し（範囲が変わった）と、すべての章を探す依頼（欄を直した）は分ける。ほかから入った問い合わせ（選んだ文字で ⌘F）には `test` を付け直す。執筆表示の行IDを除く `test`（`lineid.ts`）はこれと重ねる。範囲はコア（`story_search_ranges`。本文（R222）と行ID）。すべての章は App がアプリの持つ本文を `editor/projectSearch.ts` の `findAll` で探し（執筆表示では隠れた行IDの中を除く。CodeMirror の検索にそろえる）、右パネルに「検索の結果」を出す（押すとその章へ移り、検索の欄は同じ問い合わせで開き直す。開き直すときは `reopenFindPanel` で、すべての章を探し直さない。新しく開いた欄は、すべての章を覚えていれば探し直す）。欄を閉じたら（Esc・×、どこから閉じても。`findPanelWatch`）結果を消し、範囲を読むのをやめる。判断にテストを付ける（`app/test/projectsearch.test.ts`・`findpanel.test.ts`・`lineid.test.ts`）。件数は `countMatches`（問い合わせの `test` も適用する）でテストを付ける。変換中の Enter・Esc では動かない。T4-20）。CodeMirror の文言は `editor/state.ts` の `SEARCH_PHRASES`。置き換え（ユーザーイベント `input.replace`）は、行IDにかかる変更を除く（`lineid.ts` の `replaceFilter`。`changeFilter` なので行IDの置き直しより先に動き、選択の位置も変更に合わせて移す。行を分けたり結合したりする置換の後は、いつもの置き直しが9節どおりに行う。執筆表示でもソース表示でも。設計の原則5）。執筆表示の検索は、隠れた行IDの中の一致を除く（`searchOutsideIds` が検索の問い合わせに `test` を足す）。
- 位置の変換：コアのスパンはUTF-8のバイト位置、CodeMirrorはUTF-16の位置。変換関数は1つだけ作り、そこを必ず通す。サロゲートペア（絵文字など）と全角文字を含むテストを付ける。
- 解析の依頼は、入力が止まってから行う（目安200ミリ秒のデバウンス）。変換中に解析結果で表示が変わらないようにする。
- ハイライトは `packages/lezer-scn` の文法で行う。Lezerは見た目のためだけに使い、意味の判断（台詞かどうか、参照が正しいか）はコアの結果に任せる。

## VS Code拡張（packages/vscode-scn）

- 拡張は起動と見た目だけ。処理は言語サーバー（`scn lsp`、コア）に置く。拡張で `.scn` を解析しない（行IDの装飾の位置を探すのは、見た目のための正規表現だけ。`src/lineids.ts`）。
- TextMate の文法（`syntaxes/scn.tmLanguage.json`）の行の種類は、Lezer の文法と同じに分ける。どちらかを変えたら、`test/grammar.test.ts`（サンプルの全行の行の種類を Lezer の期待値と突き合わせる）を通す。
- 拡張は esbuild で1つのファイル（`out/extension.cjs`）にまとめる（依存は入れずにパッケージにする）。依存のインストールスクリプトは実行しない（`pnpm-workspace.yaml` の `allowBuilds`）。

## Lezer文法（packages/lezer-scn）

- 壊れた入力でもハイライトが崩れきらないよう、寛容に書く。行単位で状態が戻るようにする。
- 仕様書の行の種類と記法に対応するトークンを持たせる。トークン名は `docs/glossary.md` の英語名に合わせる。
- `samples/houkago/story/*.scn` を入力にしたテストを置く。

## 設定DBと変数の画面

- フォームで直した値を書くのはコア（`bible::set_field`。直したキーの値だけを差し替え、読み直して確認する）。フロントでYAMLを組み立てない。
- 入力欄の値は、入力が決まったとき（フォーカスが外れた、変換中でない Enter、選んだ）に書く。変換中は書かない（D049）。
- 型から入力欄を選ぶ、入力を値にする、検索などの判断は `app/src/bible/fields.ts` に置き、テストを付ける。
- 変数の宣言のフォーム（T2-10、D061）は、設定DBと同じ入力欄（`FieldInput`）を `variables/form.ts` の項目の定義で使い、書くのはコア（`set_variable_field`。直した項目の行だけ）。範囲は最小と最大の欄を、両方そろってから `[最小, 最大]` で書く。
- AI が書いた項目のマーク（T4-3、R203）：コアの項目の出自（`ai_lines` の `fields`、設定を書いた後の `ai_fields`）を App が `bible/origin.ts` の `fieldOrigins` で表にし、設定DBの画面と企画の画面の `FieldInput`・`BodyField` に `origin` を渡す。`ai` は実線、`ai-edited` は点線とラベル（色だけで分けない）。判断は `bible/origin.ts`（テストは `app/test/bible.test.ts`）。
- 型を作る（「＋ 型」。T4-9）：元にするもの（空の型、型のテンプレート `type_templates`、今ある型の複製）を選び、コピーするのはコア（`create_type` の `source`）。元を選んだときに入れておく名前とID、選び直したときの欄、説明の文は `bible/typeform.ts` の `typeSourceDefaults`・`refillTypeForm`・`typeSourceText`（テストは `app/test/forms.test.ts`）。人が書き換えた欄は、元を選び直しても変えない。使われている型IDは、定義のある型だけ（コアが拒否するのと同じ）。
- 型定義の編集（`bible/TypeEditor.tsx`）は、項目を `key` で指し、画面が読んだときの型定義の内容を添えて書く（コアの `edit_type`）。項目の型の候補と選択肢の読み方は `bible/typeform.ts` に置き、テストを付ける（`app/test/forms.test.ts`）。Enter の後にフォーカスが外れても、同じ内容を2回書かない。

## プレビュー（app/src/preview/）

- ランタイム（`runtime.ts`）・式の評価（`expr.ts`）・メッセージの組み立て（`text.ts`）・行の探し方（`locate.ts`）は React と DOM に依存させず、テストを付ける。サンプルの各エンディングまで通すテスト（`app/test/preview.test.ts`）は、コアのスナップショット（`crates/scn-lang/tests/snapshots/preview__houkago.snap`）を読む。
- 素材のファイルはアセットプロトコル（`core/api.ts` の `assetUrl`）で見せる。許すのは開いた作品の `assets/` だけ。
- エディタとの同期は、カーソルもフォーカスも動かさない行のマーク（`editor/marker.ts`）で行う。プレビュー中の行は行IDで探し、無ければバイト位置に戻る（D050）。
- カーソル位置から再生（T2-4、D055）は、コアの最短経路（`route`）の選択肢を `runtime.ts` の `replay` で速送りして始める。式の評価や命令の意味を変えたら、コアの `route` も同じに直し、`app/test/route.test.ts`（コアのスナップショット `route__*.snap` を速送りして、同じ変数になることを確認する）を通す。
- プレビューの音量とミュート（T3-1、R192）は BGM と効果音に共通で、判断は `preview/sound.ts`（テストは `app/test/sound.test.ts`）。この端末の localStorage に、人が操作したときだけ保存する（読めなくても鳴らせる）。別ウィンドウとは合わせず、開いたときに読む（下のルールのとおり、ウィンドウどうしで状態を共有しない）。素材ごとの音量は持たない。
- プレビューのヘッダーバー（`PreviewScreen` の `head`）は作業領域の上だけに出し、ADV と縦書きで共通のもの（表示の切り替え、AI下書き、別ウィンドウ、閉じる）を同じ場所に置く。表示ごとの操作（ADV の同期・最初から・音、縦書きの経路・注記・字数×行数）は `head` に渡してヘッダーバーに入れる。縦書きの経路の AI下書きもヘッダーバーの欄に従う（T4-14、V10。モック 06・06b に合わせた。T4-19）。縦書きのヘッダーバーには音の操作が無いので、縦書きの間は BGM を止める（ADV に戻ると鳴らし直す）。縦書きのステータスバーは `shell/status.ts` の `verticalStatus`。
- 縦書きビュー（`preview/VerticalView.tsx`）は、コアの通読（`route::read`）を `preview/vertical.ts` で段落・行・ページにする。組み方（折り返し、縦中横、原稿用紙換算）は `vertical.ts` に置き、テストを付ける（`app/test/vertical.test.ts`）。ルビは `ruby` 要素を使わず、親文字の右に絶対位置で重ねる（`.v-ruby`・`.v-rt`。WebKit の縦書きの `ruby` は親文字をルビの幅の半分だけ行からずらすため。T4-33）。
- プレビューの別ウィンドウ（`preview/PreviewWindow.tsx`。ウィンドウのラベルは `preview`）とメインウィンドウは、Tauri のイベントでだけつなぐ（`core/api.ts` の `sendPreviewLine` など）。ウィンドウどうしで状態を共有しない。

## 環境設定（app/src/preferences/）

- AI の接続先（T3-5・D066・D093）：一覧と書き換えはコア（`ai_connections`・`set_ai_override`・`set_ai_active_connection`・`clear_ai_task_connections`・`set_ai_cloud_confirm`・`set_ai_cloud_allowed`・`set_ai_key`・`delete_ai_key`）。`project.toml` に `[ai.*]` が無くても組み込みの `local`・`cloud` を表示・設定でき、接続の種類（`provider`）もこの端末で上書きできる。キーは入力をコアへ渡すだけで、画面は受け取らない（入力欄は保存したら空にする）。クラウド送信と1クリック実行は既定で有効で、環境設定で接続先ごとの送信無効化や送信前確認のオンを選べる（送信前確認がオンのときだけ「接続を試す」や実行で送信内容を確認する）。使う前に足りないもの・タイトルバーのマークの判断は `preferences/connection.ts` に置き、テストを付ける（`app/test/preferences.test.ts`）。マークは色だけでなく形でも分ける。URL の書き方の通知（パスが無い。T3-1、R193）はコアが `url_hint` で渡し、画面は出すだけ。接続の種類の欄は `providerChoice`・`providerValue`、コンテキスト長の上書きの欄の読み方は `parseContextTokens`（T4-1）、出力トークンの上限の欄は `parseOutputTokens` と、コンテキスト長以上のときの通知 `outputTokensProblem`（T4-10）、構造化出力の欄は `structuredChoice`・`structuredValue`、思考量の欄（T4-28。既定は送らない・低・中・高。選んだら保存）は `effortChoice`・`effortValue`・`effortLabel`（AI実行と QuickRun の送る前の確認には `ai/model.ts` の `effortNote`）、接続を試した結果の文（思考内容を除いた・思考で上限に達した）は `replyText`（T4-2）。接続先に入っているモデルの一覧（T4-23・D093）はコア（`ai_models`。OpenAI 互換のローカル・クラウドとキーのある Anthropic API）が読み、コアは依頼した URL を一緒に返し、一覧はその URL のものとして持つ（最後に依頼したものの返事だけを使う）。読めるか・今の URL の一覧か・返事の読み方・通知の文は `canListModels`・`currentModelList`・`modelListOf`・`modelListText`。一覧から選んだら、欄を離れたときと同じに保存する。
- 使い方（T4-26、N3）：Messages API の接続先のカードで「APIキー」と「Claude Code（CLI）」を選び（書くのはコア `set_ai_via`。ほかの上書きは残す）、Claude Code なら CLI の場所の欄（欄を離れたときに保存）と「CLI を確認する」（`ai_cli_check`。場所とバージョン。ログインは「接続を試す」で）。Claude Code ではキーの欄を出さない。送ることの許可と送信内容の確認はそのまま。文は `preferences/connection.ts` の `cliCheckText`。
- ページ（T4-25、N6。モック 11）：左の一覧で「このアプリ」（文字と表示・AIの接続・キーの割り当て）と「この作品（project.toml）」（作品の情報・メッセージウィンドウ・エディタ）を選ぶ。ページは `preferences/SettingsPages.tsx`。文字と表示は App の表示設定（この端末の localStorage。画面の倍率も。T4-30）を変える。キーの割り当ては見るだけ（`preferences/keys.ts` の一覧。キーを足したらここにも、アプリの使い方 `docs/guide/app.md` のキーの一覧にも足す）。この作品のページは、欄の値から変更内容を `preferences/project.ts` の `*Plan` で決め（変わっていない・正しくない・書く。テストは `app/test/projectsettings.test.ts`）、書くのはコア（`set_project_settings`。読むのは `project_settings`）。欄を離れたときに保存する（Z1）。書いたら App の `onProjectWritten` が、外部で変わったときと同じに作品名・台詞の括弧・エディタの設定・補完の材料・解析の結果を入れる。外部で `project.toml` が変わったら（`settingsVersion`）読み直す。AI の接続のページは、ほかのページへ移っても隠すだけ（欄の書きかけを残す）。
- 「この端末での上書き」の欄は、欄を離れたとき（変換中でない Enter、選択肢を選んだとき）に保存する（T4-12、Z1。保存のボタンは無い）。保存するか（変わっていない、正しくない、保存する値）は `overrideSave`、出力トークンの上限の通知は `overrideOutputProblem`。比べる先は、最後に保存を依頼した値（接続先を取り直す前）。正しくない欄があれば保存せずにそう通知する。キーは「キーを保存」で保存し、「キーを消す」は聞いてから消す。
- 実行中の進み具合（T4-2）：コアが思考中かを `ai-run-progress` の `thinking` で通知し、文は `ai/model.ts` の `progressText`（「思考中です」）。送る前の確認に、構造化出力を付けるとき（`AiPrepared.connection.structured`）は `STRUCTURED_NOTE` を出す。
- タスクの接続先の端末での選択（T4-1・D093）：全タスク一括切替（`set_ai_active_connection`・`clear_ai_task_connections`）はタイトルバー・環境設定・AI実行の画面から行い、タスク個別の選択（`set_ai_task_connection`）は AI実行の画面と各画面の `QuickRun` ボタン横から行える（決め方はコアの `ai::task_connection_with_keys`）。選び直したら送信内容の確認をやり直す。選択肢と一覧の送信先の文・確認要否の判定は `ai/model.ts` の `globalConnectionOptions`・`connectionOptions`・`placeText`・`needsCloudConfirm`（テストは `app/test/ai.test.ts`）。

- 設定DBの「AIに渡す内容」（T3-6）はコアの `ai::entry_context`（逆引きの `entry_usage` と一緒に受け取る）を `bible/aicontext.ts` で文にする。「＋ 差分を追加」は素材カタログに書く（`add_catalog_entries`）。名前の確認方法は `bible/fields.ts` の `expressionNameProblem`。どちらもテストを付ける（`app/test/bible.test.ts`）。

## AI実行の画面（app/src/ai/）

- タスクの実行（T3-7、D068、D093）はコア（`ai_prepare`・`ai_run`・`cancel_ai`）。実行と指摘と履歴は App が持つ（画面を切り替えても続く）。結果は回の番号で照合し、取り消した回・前の作品の回の結果は捨てる。クラウドも既定では1クリックで実行でき、環境設定で送信前確認を有効にしたときだけ送信内容を見せてから送る（`needsCloudConfirm`）。
- 提案（T3-8、D069）は `ai/ProposalPanel.tsx` が今の本文と照合し（コアの `view_proposals`）、行ごとに採用・却下する。採用はコア（`adopt_proposals`）が置き換えて保存し、App がエディタの本文を置き換える（名前の変更と同じ扱い）。外部の変更と競合している章には採用しない。フロントで本文を書き換えない。
- 生成と自律（T3-9、D070）：生成の下書きはコア（`write_ai_draft`）がスタブに書き、App がエディタの本文を置き換える（`applyWrittenText`。採用と同じ）。自律は `ai/AutoPanel.tsx`（章、ブランチ、クラウドの確認、進み具合、生成したシーン、AI のブランチ）。自律が書いた本文は通知（`ai-draft-written`）で受け取り、変換中は待ってから入れる（置き換えの元は通知の `before`）。自律の実行中の保存はコアが拒否する。ブランチの破棄は確認してから。進み具合の適用方法と文は `ai/model.ts` に置き、テストを付ける。
- プロットとフローへの支援（T3-10、D071）：ほかの画面（フロー図、企画の画面）からの実行は `ai/QuickRun.tsx`（App の `runTask` と同じ実行、クラウドでは送信内容を見せてから）。提案ノードはフロー図に重ねるだけ（`graph/model.ts` の `proposalOverlay`。位置は保存しない）で、採用・骨格・summary の書き込みはコア（`adopt_branch_proposal`・`write_ai_skeleton`・`set_scene_summary`）が行い、App が本文を置き換える（`applyPlotWritten`・`applyWrittenText`）。分類案はメモの項目の書き換え（`set_entry_field`）で適用する。却下・閉じたものは App の中だけに持つ。判断と文は `ai/model.ts` に置き、テストを付ける。
- 自律の企画と設定の段階（T4-6、R213）：`ai/AutoPanel.tsx` で選び（既定は行わない）、`ai_auto` に `stages` を渡す。段階のタスクがクラウドなら送信先の確認に入れる。段階の結果の案は `FieldProposals` で並べ、採用は App の `adoptField`。進み具合と文は `ai/model.ts` の `applyAutoEvent`・`autoStageText`。Tauri は段階を選んだ自律の間、企画書と設定DBを書き換えるコマンドを `refuse_settings_during_auto` で拒否する（書き換えるコマンドを足したら、ここにも足す）。
- 設定の下書き（T4-5、R212）：設定DBの画面の `bible/AiDraftPanel.tsx`（まとめての「不足している設定をAIで作る」と、選んだエントリの「空欄をAIで下書き」。対象のエントリは実行の `route` の引数で渡し、書くのもそのエントリだけ）。結果の案は `FieldProposals`（項目の名前は型の定義から）。
- 企画書と設定DBの下書き（T4-4、R204〜R207）：書くのはコア（`write_concept_draft`。空いている項目にだけ）で、App が実行の後に書き、値のある項目への案を結果に持つ。案は `ai/FieldProposals.tsx`（AI実行の画面と企画の画面の `AiAside`）で並べ、採用はコア（`adopt_field_proposal`。案を見せたときの内容を `seen` に）、却下は App の中だけ。文は `ai/fields.ts`（テストは `app/test/ai.test.ts`）。決めた案は1行に畳み（開けば内容を見られる）、今の値と案は高さを抑えてスクロールさせる。設定DBと企画の画面の結果は「結果を閉じる」で隠す（App の `hiddenResults`。AI実行の画面の履歴には残す）。判断は `proposalFolded`・`resultShown`（T4-27）。
- 指摘はアプリの中だけに持つ。エディタのマーク（`editor/findings.ts`）は行末の行IDで引き、本文は変えない。変換中は作り直さず、前のマークをずらすだけ。並べ方・持ち方・文は `ai/model.ts` に置き、テストを付ける（`app/test/ai.test.ts`）。

## 出力の画面（app/src/export/）

- 書き出しはコアのコマンドが行い、画面は選んだものを渡して結果を見せるだけ。書き出しのプラグインと PDF の組版（T3-14、D075）で作品フォルダのコマンドを動かすときは、コアが `needs_approval` を返したら、コマンドを見せて人に確認（`confirm`）、「はい」のときだけ `approve` で呼び直す（`export/plugin.ts` の `runApproved`）。確認方法と結果の文は `export/plugin.ts` に置き、テストを付ける（`app/test/plugin.test.ts`）。

## 検証の画面（app/src/check/）

- 問題の一覧（検証の画面の `check/CheckScreen.tsx` と、文脈パネルの `check/CheckList.tsx`）は、本文の診断に行の番号とシーンのIDを添える（T4-13、U17）。求め方は `check/group.ts` の `diagnosticPlaces`（改行を UTF-8 のバイトで数える。位置の変換は通さない）。
- 検証の画面（モック 09。T4-19）：重大度のチップで絞り、種類ごと・ファイルごと・シーンごとにまとめる。コードごとの種類・説明・修正方法の表と、まとめ方・行き先・該当の行の判断は `check/fixes.ts` に置き、テストを付ける（`app/test/checkscreen.test.ts` が、仕様書のすべての診断コードに表の行があることを確認する。コードを足したら表にも足す）。
- 自動巡回と表記の検査（検証の段階2。T3-2・T3-3、D063・D064）は、検証の画面の「段階2を調べる」で、コア（`playthrough` コマンド。`playthrough::stage2`）が行う。保存のたびには走らせない。結果の診断は検証の一覧に足し、本文が変わったら結果を捨てる（位置がずれるため）。結果の見せ方（経路の例、変数の値、並べ方）は `check/playthrough.ts` に置き、テストを付ける（`app/test/check.test.ts`）。変数の画面の「取りうる値（検証の段階2）」（T4-24、N9）は、App の段階2の様子（結果・調べている・捨てた・誤り）を `possibleValues` で文にする（調べていなければ検証の画面で調べるよう通知する）。

## 名前の変更・コマンドパレット・表示の切り替え（T2-8）

- F2 はエディタの keymap で受け、変換中は動かさない。開く前に今の本文をコアへ送り、カーソル位置の名前はコア（`symbol_at`）が探す。置き換えもコア（`apply_rename`）が行い、変わった本文は `replaceText` でエディタに入れる。
- パレット・名前の変更・章の名前の欄は、変換を確定する Enter や矢印では動かさない（`isComposing` か `keyCode 229`）。フォームの暗黙の送信に頼らない。
- 重ね表示は `shell/Overlay.tsx` の部品で作る（モック 12、T4-20）：ダイアログ（`Dialog`。後ろを暗くし、Esc で閉じる。外を押しても閉じない。主のボタンは右に1つ、保存しない・消すは左に離す）と検索パレット（`Finder`。⌘K・⌘P。上から 72px、外を押すと閉じる）。幅は 320・480・600・960 の4つ。タイトルバーのポップオーバー（`tb-pop`）は暗くせず、外を押すと閉じる。
- 重ね表示（パレット、シーンを開く、名前の変更、フローのダイアログ、マージ、保存の確認）は `shell/useOverlay.ts` の `ref`・`onKeyDown` と `tabIndex={-1}` を外枠に付け（`Dialog`・`Finder` が付ける）、中のどこにフォーカスがあっても Esc で閉じ、閉じたら開く前の場所へフォーカスを戻す（開く前の場所は最初の描画で覚える。中にフォーカスが無ければ外枠に入れる。T4-14、U12）。重ね表示を足すときも付ける。
- 画面を切り替えるキーは ⌘1〜⌘9（左端のバーの順）と ⌘,（環境設定）。割り当ては `shell/palette.ts` の `SCREEN_KEYS`。キーの書き方は `keyLabel`（macOS は ⌘⇧、ほかは Ctrl+Shift+）で OS に合わせ、パレットと左端のバーの title に出す。F5（ここから再生）はどの画面でも効く（T4-14、U10・U11）。
- 全体のエラーバナーは閉じられる。本文の解析がうまくいったときに消すのは、解析の失敗のバナーだけ。ステータスバーの通知は8秒で消す（T4-14、U13）。
- 一度開いた画面（企画、フロー、設定DB、素材、変数、検証、AI実行、出力、環境設定）は、ほかの画面へ移っても `hidden` で隠して残し、`shell/KeepAlive.tsx` で隠している間は描き直さない（T4-13、U5。見せたときに新しい内容で描き直す）。プレビューは残さない（離れたら閉じて音を止める）。作品を開き直したら作り直す。`leaveSettings` で「破棄して移動」を選んだら、その画面を外して作り直す（隠れた画面に書きかけを残さない）。外部で直してもバージョンの数に入らないファイル（`export/*.yaml`、`assets/` のファイル）は、画面を見せるたびに読み直す（App の `shownCount`）。画面を切り替えるときは、先にフォーカスを外す（入れかけの欄を書くため。T4-12）。設定DBの画面への依頼の番号は増え続ける数で振る（画面が処理した番号を覚えているため）。
- 集中モードで左端のバーを隠すのは本文の画面だけ。プレビュー中は左端のバーで本文を選んだ形にする（T4-13、U16）。
- 集中モード・タイプライタースクロール・書体・画面の倍率は、この端末の localStorage に保存する（読めなくても表示は動く。読み方は `shell/viewPrefs.ts`、テストは `app/test/viewprefs.test.ts`）。画面の倍率（T4-30、D089。70%〜130%）は WebView のページの倍率（`core/api.ts` の `setUiZoom`）で、起動したとき（`main.tsx` が描き始める前に依頼する。プレビューの別ウィンドウも開いたときに読む）と選んだとき（App）に合わせる。CSS の `zoom` は使わない。タイプライタースクロールは `editor/typewriter.ts`（変換中は動かさない）。
- パレットの絞り込み、W406 の修正方法、ルートの文字数の見せ方は `shell/palette.ts`・`editor/quickfix.ts`・`shell/scene.ts` に置き、テストを付ける（`app/test/editor-tools.test.ts`）。
- コマンドパレット（⌘K）はコマンドに加えて、シーン・設定DBのエントリ（`readBible`）・素材（`assetList`）を種類ごとに探す（各5件まで、`>` で始めるとコマンドだけ、何も打っていなければコマンドだけ）。探し方は `palette.ts` の `findGroups`・`sceneItems` など（テストは `app/test/palette.test.ts`）。何も打っていないときは、今の画面で使うコマンド（`Command` の `screens`）を先に並べ、今いる画面へ移るコマンド（`target`）は出さない（`paletteCommands`。T4-21）。検索パレットは選んでいる行だけを光らせ、マウスを動かすと選ぶ行が移る。開くのは App の `openFound`（画面を移るものは `leaveSettings` を通す。素材は素材の画面の `request`）。T4-20。
- 名前の変更・スタブを足す・辺を足すは、書き込む行（変わる場所）をコアに聞いて（`rename_preview` の `places`、`stub_preview`・`flow_edge_preview`。足すときと同じ内容）ダイアログの中で見せてから行う。文にするのは `shell/writes.ts`（テストは `app/test/writes.test.ts`）。T4-20。
- 保存していない変更の確認は、OS の確認でなく App の `UnsavedDialog`（保存しない・キャンセル・保存する。判断は `shell/unsaved.ts`、テストは `app/test/unsaved.test.ts`）。作品を閉じる・切り替える・アプリを終えるときは「保存する」で本文を保存してから続ける（エディタで開いている章は `saveRequest` でエディタに保存させ、ほかの章は `onSave`）。ソース表示の書きかけはその画面でしか保存できないので、あれば「保存する」を出さない。ソース表示から移るとき（`leaveSettings`・`useSourceGuard`）も同じダイアログで、保存しない・キャンセルだけ（画面からは `UnsavedContext` の `useAskUnsaved`）。T4-20。

## 企画の画面（app/src/concept/）

- メモと企画書の項目は、設定DBの画面と同じ入力欄（`bible/FieldInput.tsx`、`BodyField`）と書き換え（`set_entry_field` など。直したキーの行だけ）を使う。フロントで YAML を組み立てない。
- 昇格はコア（`promote_idea`）が行う。章にスタブのシーンを足したら、App の `onStoryWritten` でエディタの内容を差し替える（外部の変更の読み込み直しと同じ扱い）。保存していない変更のある章は選ばせない。
- メモの並べ方、絞り込み、昇格の欄の初めの値は `concept/ideas.ts` に置き、テストを付ける（`app/test/ideas.test.ts`）。
- ネタ出し（T4-29、D088）：`concept/IdeaBrainstorm.tsx`（企画の画面の右パネル）。方向性と数を書いて依頼し（実行の `route` に `ai/model.ts` の `ideaRequestArg`。数は `ideaCount`）、候補を並べ、選んだものだけをコア（`add_ai_ideas`）でメモにする。足したメモは AI マーク（本文の出自。`IdeaCard` の `origin`）。結果は「結果を閉じる」で隠す（T4-27 と同じ）。タスクの定義が無い作品では「タスクの定義を足す」（`add_task_template`）。
- ソース表示（`bible/SourceView.tsx`）を持つ画面（設定DB、変数、企画）は、表示を切り替える前に `bible/useSourceGuard.ts` の `guard` を通し、保存していない変更を捨ててよいかを聞く（T4-12、U1）。画面を移るときは App の `leaveSettings` が聞く（`setScreen` を直に呼ぶ経路を足すときは、これらの画面から通れないかを確認する）。

## フロー図（xyflow）

- ノードと辺はIRから作る。座標は自動で配置し、人が動かした位置は `layout.json` に保存する（T1-9）。
- 辺のラベル（条件と選択肢）は、行き先のノードの手前に置く（`graph/edges.tsx` の `LabeledEdge`。縦の線は出元のそば）。同じ行き先のラベルの振り分けと、ラベルを出すときの段の間は `graph/model.ts` に置き、テストを付ける（R190）。
- 図からの編集（T2-9、D060）は、本文への書き足しだけ（コアの `add_stub`・`add_flow_edge`）。グラフにはノードと辺を消す操作は作らない（スタブを消すのはプロット表示から。T4-35）。欄は変換を確定する Enter で足さない。
- 「自動整列」は、その粒度に人が動かした位置があるときだけ、捨ててよいかを聞いてから並べ直す（T4-12、U4）。
- 開いたとき・粒度を変えたときの表示（`FitOnLoad`）は、全体を収めた表示が読める縮尺（`graph/model.ts` の `READABLE_ZOOM`）より小さければ、その縮尺で図の左端と開始のシーンのあたりを見せる（`readableViewport`。T4-13、U6）。ReactFlow の `fitView` の指定は使わない（後から上書きするため）。粒度を変えた直後は前の粒度のノードが残っているので、今の粒度のノードがそろって計測が終わってから求める。
- スタブ、AI下書き、選択中の見分け方は画面モックに合わせる。
- プロット表示（T4-34、D092）：フローの画面の切り替え（`graph/PlotView.tsx`。粒度の切り替えに「プロット」を並べる）。列・レーン・カード・挿入位置の組み立ては `graph/plot.ts`（React と DOM に依存させず、テストは `app/test/plot.test.ts`）。列の名前と順はコアの通読に合わせる（開始シーンのルートが「共通」で先頭、`route` の無いシーンは1列）。データは `summary`（シーン・メタ情報・字数・選択肢の数・辺）とシーンの粒度の構造グラフ（エンディング）。書き込みはコア（題名と要約は `edit_scene_card`、挿入位置からのスタブは `add_stub` の `place`・`route`）で、書いたら `onStoryWritten`。保存していない変更のある章のカードは直させず、挿入位置も使わせない（コアも拒否する）。選んだシーンは App の `flowScene` と共有し、フローで選ぶと本文の画面のファイルとカーソルを合わせる（`goTo` の `stay`。画面は移らず、エディタにフォーカスを入れない `Focus.quiet`）。本文の画面でカーソルのシーンが変わると `flowScene` もそれにする。動かす・消す・取り消す（T4-35）：置き場所（ドラッグ・Alt+↑↓ の `neighborSlot`・「動かす」の後の挿入位置）を決めたら、コアに聞いた変わる行を `graph/PlotDialogs.tsx` で見せてから書く（`move_scene`・`delete_stub`。消すのはスタブだけ）。プロット表示の書き込みは、返った前と後（`FileChange`）を `pushUndo` で SceneGraph の取り消し履歴に追加し、`restore_files` で戻す（書いた後に変わっていればコアが拒否する）。除いたフロー図の位置は取り消しで `write_layout` で戻し、画面の中の位置も合わせる（コアの書き込みは監視で知らされない）。メモを書いた・消したら `onIdeasWritten`（企画の画面が読み直す）。あらすじと未配置（T4-36）：あらすじはコア（`read_synopses`・`write_synopsis`。画面が読んだときの内容を seen に）で、列の上の `SynopsisBox`（欄を離れたときと ⌘S。seen は打ち始めたときの内容で、その後の読み直しでは変えない。競合したら今の内容を見せ、下書きは残して「今の内容にする」か「下書きで上書きする」を選ばせる）。未配置は画面を見せるたびにも読み直す（企画の画面の書き込みは通知が来ない）。メモを置く欄の要約は `concept/ideas.ts` の `memoSummary`（コアの `summary_line` と同じ）。プロットへの AI 支援（T4-37）：右パネルの `graph/PlotAiPanel.tsx`（`FlowPanel` の `extra`）。実行は App の `runTask`（あらすじのタスクは依頼が `ai/model.ts` の `plotRequestArg` の JSON。結果は `writePlotDraft` で、空いていればコアが書き、あれば案。骨格は `SkeletonTarget.preview` で書かずに候補として持つ）。案の採用は `adopt_plot_draft`、候補を足すのは `write_ai_skeleton` の `adopted`（採用しなかった候補へのジャンプはコアが除く）で、取り消し履歴に追加する。外部で変わったら `plotVersion`（変更の通知 `plot`）で読み直す。列はあらすじからも足す（`buildPlot` の `synopses`）。未配置は `unplacedIdeas`（採用で昇格先の無いメモ。保留は切り替え）で、挿入位置へ置くとコアの `promote_idea`（`place`・`route` つき）。置いた・取り消したら `onIdeasWritten`。プロットへの AI 支援2（T4-38）：同じ欄に、カード案（選んだカードの後ろ・前・差し替え。依頼は `plotCandidatesArg`、位置の読み戻しは `plotRequestAt`。前後の案は StubDialog の `candidate` で書く行を見せてから `add_stub` の `aiDraft`、差し替えは見せた今の要約と比べてから `edit_scene_card`。どれも取り消し履歴に追加する）、点検（`plot_review` の指摘を App の `aiFindings` から回で引き、シーンを押すと選ぶ）、ネタ出し（`IdeaBrainstorm` の `route`。依頼は `ideaRequestArg` の `route`、どちらの画面の結果かは `ideaRequestRoute` で見分ける。足すのは `add_ai_ideas` の `adopted` で採用、列のルートをタグに）。
