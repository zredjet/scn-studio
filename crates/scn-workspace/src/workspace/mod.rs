//! 開いている作品フォルダ（アプリ、T1-6、D045）：保存していない本文と、ディスクの内容を持つ。
//!
//! 責務別に 6 サブモジュールへ分割している（T8-14 / D107）：
//! - `mod.rs`: 公開データ型と [`ProjectBuffers`] 委譲入口
//! - `io.rs`: 低レベルファイル I/O・ロールバック・3-way マージ・一括復元
//! - `story.rs`: 本文保存・章管理・フロー図編集・一括リネーム・プロット移動／削除
//! - `ai_adopt.rs`: AI 提案・下書き・分岐案・骨格・項目案・履歴復元
//! - `bible.rs`: 設定 DB・変数・型定義・素材カタログ・企画書・アイデアメモ・あらすじ
//! - `production.rs`: 行コメント・多言語翻訳・出自連動単回 Undo

use std::collections::BTreeSet;
use std::fs;
use std::io as std_io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use scn_lang::layout::Point;
use scn_lang::line_id::AssignedLineId;
use scn_lang::project::{Project, ProjectError, SourceFile};
pub use scn_lang::project_buffers::Change;
use scn_lang::project_buffers::{DiskRead as Disk, ProjectBuffers, read_disk};
use scn_lang::provenance::PROVENANCE_FILE;

/// 開いている作品フォルダ。
///
/// メモリ内バッファ・ディスク基準値・外部変更取込は軽量な [`ProjectBuffers`] へ集約・委譲し、
/// 本構造体はディスク永続化・マージ・設定編集・AI 採用の責務を重ねる（T8-12 / D107）。
pub struct Workspace {
    buffers: ProjectBuffers,
    /// 企画書・エントリの項目の出自を書けなかった理由（書いた後に呼ぶ側が受け取る。T4-3）。
    field_provenance_problem: Option<String>,
}

/// 名前の変更の結果（T2-8、D059）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Renamed {
    /// 書いた本文のファイル（アプリはエディタの内容を差し替える）。
    pub story: Vec<StoryWritten>,
    /// 書いた設定ファイル（ファイル名を変えたものは新しいパス）。
    pub settings: Vec<String>,
    /// 本文の置き換えの数。
    pub story_edits: usize,
    /// 通知（変えないもの、変わってしまうもの）。
    pub notes: Vec<String>,
    /// 途中で書けなかったとき、その理由（それまでに書いたものは `story` と `settings` にある）。
    pub problem: Option<String>,
    /// 保存していない変更ごと書いた章で、人が直した AI の行として `ai-edited` を書き足した行ID（T3-4）。
    pub provenance: Vec<String>,
}

/// マージを適用した結果（T2-7、D058）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MergeApplied {
    /// マージした本文（保存していない変更として開く）。
    pub text: String,
    /// ディスクの内容（外部の内容）。
    pub disk: Option<String>,
}

/// 書いた本文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// 書いた本文（付けた行IDを含む）。
    pub text: String,
    /// 保存のときに付けた行ID（D045）。
    pub assigned: Vec<AssignedLineId>,
    /// 人が直した AI の行として、出自を `ai-edited` に書き足した行ID（T3-4、D065）。
    pub provenance: Vec<String>,
    /// 出自の記録を読めなかった・書けなかった理由（保存は済んでいる）。
    pub provenance_problem: Option<String>,
}

/// 提案を採用した結果（T3-8、D069）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adopted {
    /// 保存した（採用した行が1つ以上あった）。
    pub saved: Option<Saved>,
    /// まだ取り込んでいない外部の変更があったので、採用しなかった（`true` なら外部で消された）。
    pub conflict: Option<bool>,
    /// 置き換えた行ID。
    pub applied: Vec<String>,
    /// 採用しなかった行IDと理由。
    pub skipped: Vec<(String, String)>,
    /// 採用前の行出自スナップショット（シーン修正 Undo 時に `ai/provenance.jsonl` を正確に巻き戻す。T5-05）。
    pub prior_provenance: Vec<PriorLineProvenance>,
}

/// 下書きを書き込んだ結果（T3-9、D070）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftWritten {
    /// 保存した。
    pub saved: Option<Saved>,
    /// まだ取り込んでいない外部の変更があったので、書き込まなかった（`true` なら外部で消された）。
    pub conflict: Option<bool>,
    /// 書き込まなかった理由（スタブでない、差し込む行が無い、流れが変わる）。
    pub refused: Option<String>,
    /// 差し込んだ行に付けた行ID。
    pub ids: Vec<String>,
}

/// 提案ノードの採用とルートの骨格を書いた結果（T3-10、D071）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlotWritten {
    /// 書いた章（採用で章が決まらなければ空）。
    pub file: String,
    pub written: DraftWritten,
    /// 書いた後の検証（足したシーンと、選択肢を足したシーンの誤りと警告）。
    pub checks: Vec<String>,
    /// 書き換え前の章本文（1 手 Undo 用。T6-06、D103）。
    pub before_text: Option<String>,
    /// 追加行の直前出自スナップショット（1 手 Undo で `ai/provenance.jsonl` を正確に巻き戻す。T6-06、D103）。
    pub prior_provenance: Vec<PriorLineProvenance>,
}

/// スタブ下書きリファインの置換結果（T6-05、D103）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftReplaced {
    pub saved: Option<Saved>,
    pub conflict: Option<bool>,
    pub refused: Option<String>,
    pub ids: Vec<String>,
    pub changes: Vec<FileChange>,
    pub prior_provenance: Vec<PriorLineProvenance>,
}

/// AI の新規設定DBエントリ作成結果（既存衝突時は必ず拒否、Undo 情報付き。T6-05・T6-06、D103）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryCreated {
    pub path: String,
    pub text: String,
    pub written: Vec<String>,
    pub prior_provenance: Vec<PriorFieldProvenance>,
}

/// W406（全角記号誤入力）の確定的修正モード（T6-06、D103）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum W406QuickfixMode {
    /// 全角記号を半角の構文記号へ置き換える。
    Halfwidth,
    /// 先頭に `\` を付けて地の文のままエスケープする。
    Escape,
}

/// W406 クイックフィックスの適用結果（T6-06、D103）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuickfixApplied {
    pub file: String,
    pub text: String,
    pub changes: Vec<FileChange>,
}

/// 保存の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved(Saved),
    /// まだ取り込んでいない外部の変更がある（監視の通知が届く前、または選ぶ前）ので、書かなかった
    /// （`deleted` なら外部で消された）。外部の内容を退避し、「読み込み直す」か「自分の変更を残す」かを選ばせる。
    Conflict {
        deleted: bool,
    },
}

/// 設定DBと `variables.yaml` を書いた結果（T1-10、D049）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EntryEdit {
    /// 書いた。`text` は書いた内容。
    Saved { text: String },
    /// 外部で変わっていた（直した項目や本文も外部で変わっていた）ので、書かなかった。`text` は今のディスクの内容。
    Conflict { text: String },
    /// フォームでは書き換えられない書き方なので、書かなかった（ソース表示で直す）。
    Unsupported { message: String },
}

/// AI の項目案を採用するときの反映方法（T4-39、D095）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldAdoptMode {
    /// 今の値を案で置き換える（単値・既定）。
    #[default]
    Replace,
    /// 複数行の項目・本文の末尾に追記する。
    Append,
    /// リスト項目に、重複を除いて追加する。
    AddUnique,
}

/// AI の項目案の採用1件（[`Workspace::adopt_field_proposals`] に渡す。T4-39）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldAdoptItem {
    pub key: String,
    pub value: serde_json::Value,
    #[serde(default)]
    pub mode: FieldAdoptMode,
}

/// 本文の行採用前の出自スナップショット（Undo で `ai/provenance.jsonl` を正確に巻き戻す。T5-05）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriorLineProvenance {
    pub line: String,
    /// 変更前の出自（`None` は人手＝記録なし）。
    pub origin: Option<String>,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub model: String,
}

/// 項目採用前の出自スナップショット（一括 Undo で `ai/provenance.jsonl` を正確に巻き戻す。T4-40、D096）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriorFieldProvenance {
    pub file: String,
    pub key: String,
    /// 変更前の出自（`None` は人手＝記録なし）。
    pub origin: Option<String>,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub model: String,
    /// 実制作ファイルの変更前内容フィンガープリント（T6-11・T6-12）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_hash: Option<String>,
}

/// 翻訳の手動保存結果（`Workspace::set_translation_checked`、T6-11、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SetTranslationOutcome {
    pub file: scn_lang::i18n::TranslationFile,
    /// クリーンな章の有効行として `source_hash` を記録できたか。
    pub measured: bool,
    /// 対象章が未保存／競合中のため `source_hash` を付けずに保存したか。
    pub dirty_chapter: bool,
}

/// AI 翻訳案の採用リクエスト 1 行分（T6-11、D105）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationAdoptItem {
    pub line_id: String,
    pub text: String,
    /// 生成・プレビュー時に凍結した原文ハッシュ（不一致ならスキップ）。
    pub expected_source_hash: String,
    /// 生成・プレビュー時の既存訳文（`None` は未訳。現行と不一致ならスキップ）。
    #[serde(default)]
    pub expected_current_text: Option<String>,
    /// 生成・プレビュー時の既存出自（指定時は現行実効出自と照合する）。
    #[serde(default)]
    pub expected_origin: Option<String>,
    /// 人が採用前にインライン編集した案か（`true` なら `ai-edited` として記録し自動上書きから保護）。
    #[serde(default)]
    pub edited_by_user: bool,
    /// 人間訳・`ai-edited`・出自不明訳・`Fresh` 訳の上書きを明示許可するか（既定 `false`）。
    #[serde(default)]
    pub allow_replace_protected: bool,
}

/// AI 翻訳案の採用でスキップされた 1 行とその理由（T6-11、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationAdoptSkip {
    pub line_id: String,
    pub code: String,
    pub reason: String,
}

/// AI 翻訳案の一括採用結果（T6-11、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TranslationAdoptReport {
    pub lang: String,
    pub file: String,
    pub applied: Vec<String>,
    pub skipped: Vec<TranslationAdoptSkip>,
    pub change: Option<FileChange>,
    pub prior_provenance: Vec<PriorFieldProvenance>,
    pub translation_file: scn_lang::i18n::TranslationFile,
}

/// AI 収録演技メモ案の採用リクエスト 1 行分（T6-12、D105）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentAdoptItem {
    pub line_id: String,
    pub text: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub mode: scn_lang::comments::CommentAdoptMode,
    /// 生成・プレビュー時に凍結した原文ハッシュ（不一致ならスキップ）。
    pub expected_source_hash: String,
    /// プレビュー時点の既存メモ本文（`None` は未記入）。
    #[serde(default)]
    pub expected_existing_text: Option<String>,
    /// プレビュー時点の既存メモ種別。
    #[serde(default)]
    pub expected_existing_kind: Option<String>,
    /// 人が採用前にインライン編集した案か（`true` なら `ai-edited` として記録）。
    #[serde(default)]
    pub edited_by_user: bool,
}

/// AI 収録演技メモ案の採用でスキップされた 1 行とその理由（T6-12、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentAdoptSkip {
    pub line_id: String,
    pub code: String,
    pub reason: String,
}

/// AI 収録演技メモ案の一括採用結果（T6-12、D105）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommentAdoptReport {
    pub file: String,
    pub applied: Vec<String>,
    pub skipped: Vec<CommentAdoptSkip>,
    pub change: Option<FileChange>,
    pub prior_provenance: Vec<PriorFieldProvenance>,
    pub comments_data: scn_lang::comments::CommentsData,
}

/// AI の項目案を一括採用した結果（T4-39・T4-40、D095・D096）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AdoptEdit {
    /// 書いた（または無変更だった）。変更があれば `changes`・`diffs`・`prior_provenance` を返す。
    Saved {
        text: String,
        changes: Vec<FileChange>,
        diffs: Vec<crate::impact_scope::FieldDiffItem>,
        prior_provenance: Vec<PriorFieldProvenance>,
    },
    /// 外部で同じ項目が変わっていたため書かなかった。`text` は今のディスクの内容。
    Conflict { text: String },
    /// フォームでは書き換えられない書き方なので書かなかった。
    Unsupported { message: String },
}

/// 企画書・エントリに AI の下書きを書いた結果（T4-4・T4-5）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldsWritten {
    pub file: String,
    /// 書いた後の内容（何も書かなければ今の内容）。
    pub text: String,
    /// 書いた項目（キー。本文は `#body`）。
    pub written: Vec<String>,
    /// 値のある項目への案（人が採用する）。
    pub proposals: Vec<crate::field_edit::FieldProposal>,
    /// 書けなかった項目の理由。
    pub notes: Vec<String>,
    /// 出自を書けなかった理由。
    pub provenance_problem: Option<String>,
}

impl FieldsWritten {
    /// 書いたファイル（書いた項目があれば、そのファイルと出自の記録。自律のブランチにコミットする。T4-6）。
    pub fn written_paths(&self) -> Vec<String> {
        if self.written.is_empty() {
            Vec::new()
        } else {
            vec![self.file.clone(), PROVENANCE_FILE.to_owned()]
        }
    }
}

/// 設定の下書き（T4-5）を書いた結果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct EntriesWritten {
    /// 作ったエントリのパス。
    pub created: Vec<String>,
    /// 書いた（か案のある）エントリごとの結果。
    pub files: Vec<FieldsWritten>,
    /// 書かなかったエントリの理由。
    pub notes: Vec<String>,
    /// 出自を書けなかった理由。
    pub provenance_problem: Option<String>,
}

impl EntriesWritten {
    /// 書いたファイル（作ったエントリ、項目を書いたエントリと、出自の記録。自律のブランチにコミットする。T4-6）。
    pub fn written_paths(&self) -> Vec<String> {
        let mut paths: BTreeSet<String> = self.created.iter().cloned().collect();
        for file in &self.files {
            paths.extend(file.written_paths());
        }
        paths.into_iter().collect()
    }
}

/// アイデアメモを昇格した結果（T2-6、D057）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Promoted {
    /// 昇格先を作り、メモを書いた。`text` は書いたメモ、`target` は `promoted_to` の値。スタブのシーンを
    /// 足したら、その章の書いた内容（`scene`）。
    Saved {
        text: String,
        target: String,
        scene: Option<StoryWritten>,
    },
    /// 昇格先は作ったが、メモを書けなかった（書く直前に読み取り専用になった、ディスクがいっぱいなど）。
    /// アプリは作ったもの（`scene`）を画面に入れ、`message` を通知する。
    MemoUnwritten {
        target: String,
        scene: Option<StoryWritten>,
        message: String,
    },
    /// メモが外部で変わっていたので、何も作らなかった。`text` は今のメモの内容。
    Conflict { text: String },
    /// メモのフロントマターを書き換えられない書き方なので、何も作らなかった（ソースで直す）。
    Unsupported { message: String },
}

/// 書いた本文のファイル（アプリはエディタの内容を差し替える）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoryWritten {
    pub file: String,
    pub text: String,
}

/// 書き足す前に見せる、書き込む行（スタブを足す・辺を足す。T4-20）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WritePreview {
    pub file: String,
    /// 書き込む最初の行の番号（書き足した後の章で、1から）。
    pub line: usize,
    /// 書き込む行（区切りの空行を除く。改行は含めない）。
    pub lines: Vec<String>,
}

/// 書き換えたファイルの前と後（プロット表示の取り消し。T4-35）。`None` は無いファイル（作ったか消した）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// あらすじの下書き（T4-37）：空いていたので書いたか、本文があるので案にしたか。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlotDraft {
    Written {
        file: String,
        before: Option<String>,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        prior_provenance: Option<PriorFieldProvenance>,
    },
    Proposed {
        /// 今のあらすじ（無ければ `None`。採用すると作る）。
        file: Option<String>,
        route: Option<String>,
        current: String,
        proposed: String,
        /// 案を見せたときのあらすじの内容（採用のときに比べる）。
        seen: Option<String>,
    },
}

/// あらすじを書いた結果（T4-36）：書いた（ファイルと内容）か、画面が読んだ後に外部で変わっていたか（今の内容。
/// 無ければ `None`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SynopsisWritten {
    Saved {
        file: String,
        before: Option<String>,
        text: String,
        prior_provenance: Option<PriorFieldProvenance>,
    },
    Conflict {
        file: String,
        text: Option<String>,
    },
}

/// 動かすときに直すルート（前と後。`None` はルートの無い列）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteChange {
    pub from: Option<String>,
    pub to: Option<String>,
}

/// シーンを動かす前に見せるもの（T4-35）：抜き出す行（元の章で）と、書き込む行（行き先の章の、抜き出した後の
/// 行番号で）と、直すルート。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MovePreview {
    pub removed: WritePreview,
    pub inserted: WritePreview,
    pub route: Option<RouteChange>,
}

/// 消すスタブに入ってくるジャンプ（自動では消さない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Incoming {
    pub from: String,
    pub file: String,
    /// ジャンプを書いた行（1から）。
    pub line: usize,
}

/// スタブを消す前に見せるもの（T4-35）：抜き出す行、入ってくるジャンプ、残すメモのファイル。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeletePreview {
    pub removed: WritePreview,
    pub incoming: Vec<Incoming>,
    pub memo: Option<String>,
    /// 開始シーン（消すと開始シーンが無くなる）。
    pub start: bool,
}

/// プロット表示で動かした・消した結果（T4-35）：書いた章、取り消しに使う前と後、除いたフロー図の位置、書いた
/// メモ。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlotEdited {
    pub written: Vec<StoryWritten>,
    pub changes: Vec<FileChange>,
    pub layout_removed: Option<Point>,
    pub memo: Option<String>,
}

/// 消す内容（書く前）：消した後の章、見せるもの、残すメモ（ファイルと内容）。
pub(super) struct PlannedDelete {
    pub(super) file: String,
    pub(super) text: String,
    pub(super) preview: DeletePreview,
    pub(super) memo: Option<(String, String)>,
}

/// 動かす内容（書く前）。
pub(super) struct PlannedMove {
    /// 書く章と、書いた後の内容（同じ章なら1つ）。
    pub(super) texts: Vec<(String, String)>,
    pub(super) preview: MovePreview,
}

/// `text` の `start`（バイト位置）に `added` を入れたときの、書き込む行。前後の空行（区切り）は除く。
pub fn write_preview(file: &str, text: &str, start: usize, added: &str) -> WritePreview {
    let before = text.get(..start).unwrap_or(text);
    let mut line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    let mut lines: Vec<String> = added
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned())
        .collect();
    // 書き足した内容は改行で終わるので、最後の空の要素を除く。
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
        line += 1;
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    WritePreview {
        file: file.to_owned(),
        line,
        lines,
    }
}

/// 素材カタログを書いた結果（T2-3、D054）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CatalogEdit {
    /// 書いた。`text` は書いた内容。
    Saved { text: String },
    /// 変わらない（もうある、同じファイル）ので、書かなかった。
    Unchanged,
    /// 画面からは書き換えられない書き方なので、書かなかった（テキストで直す）。
    Unsupported { message: String },
}

/// 素材を指すもの（種類、立ち絵のキャラクターID、意味名）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct AssetKey {
    /// `background`・`expression`・`bgm`・`se`。
    pub kind: String,
    pub character: Option<String>,
    pub name: String,
}

/// 変数の宣言のファイル。
pub(super) const VARIABLES_FILE: &str = "variables.yaml";

/// `text` の改行を、`current`（今のファイル）の改行にそろえる。画面の入力欄は `\n` で返すため。
pub(super) fn same_newlines(current: &str, text: &str) -> String {
    let crlf = current
        .find('\n')
        .is_some_and(|at| at > 0 && current.as_bytes().get(at - 1) == Some(&b'\r'));
    if crlf {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text.to_owned()
    }
}

/// 章のファイル名（`story/` から）：前後の空白を除き、`.scn` が無ければ補う。`/` で区切ったどの部分も空でなく、
/// `.` で始まらず、`\` を含まない。合わなければ `None`。
pub(super) fn chapter_name(name: &str) -> Option<String> {
    let name = name.trim();
    let name = if name.ends_with(".scn") {
        name.to_owned()
    } else {
        format!("{name}.scn")
    };
    let ok = name
        .trim_end_matches(".scn")
        .split('/')
        .all(|part| !part.is_empty() && !part.starts_with('.') && !part.contains('\\'))
        && !name.trim_end_matches(".scn").is_empty();
    ok.then_some(name)
}

mod ai_adopt;
mod bible;
mod io;
mod production;
mod story;

use self::bible::is_entry_or_concept_path;
use self::io::error;

impl Workspace {
    /// 作品フォルダを開く。
    pub fn open(root: &Path) -> Result<Self, ProjectError> {
        Ok(Self {
            buffers: ProjectBuffers::open(root)?,
            field_provenance_problem: None,
        })
    }

    pub fn root(&self) -> &Path {
        self.buffers.root()
    }

    /// 今の内容（保存していない編集を含む）。
    pub fn project(&self) -> &Project {
        self.buffers.project()
    }

    /// 本文のファイルの今の内容。
    pub fn text(&self, file: &str) -> Option<&str> {
        self.buffers.text(file)
    }

    fn file(&self, file: &str) -> Option<&SourceFile> {
        self.buffers.project().files.iter().find(|f| f.path == file)
    }

    /// 保存していない編集を受け取る。知らないファイルなら `false`。
    pub fn set_buffer(&mut self, file: &str, text: &str) -> bool {
        self.buffers.set_buffer(file, text)
    }

    /// 知っているディスクの内容（外部で消されたか、開いていなければ `None`）。
    pub fn disk_text(&self, file: &str) -> Option<&str> {
        self.buffers.disk_text(file)
    }

    /// 保存していない変更があるか（今の内容がディスクの内容と違うか）。
    pub fn is_dirty(&self, file: &str) -> bool {
        self.buffers.is_dirty(file)
    }

    /// まだ取り込みを決めていない外部変更（衝突）が残っているか。
    pub fn has_pending_conflict(&self, file: &str) -> bool {
        self.buffers.has_pending_conflict(file)
    }

    /// 対象章に未保存編集・未解決の外部競合・ディスクとの不一致があるか判定する（T6-11・T6-12、D105）。
    pub fn has_unsaved_or_conflicted_chapter(&self, file: &str) -> bool {
        self.buffers.has_unsaved_or_conflicted_chapter(file)
    }

    /// 人が直し始めた元を覚え直す（アプリが覚えていた、通知の途中の競合の元。コアは読み込み直した後の
    /// 内容しか知らないので、そのまま比べると、外部で変わった行を人が直した行と数えてしまう。T3-4）。
    pub fn remember_base(&mut self, file: &str, base: &str) {
        self.buffers.remember_base(file, base);
    }

    /// ディスクと本文がそろった（読んだ、書いた、読み込み直した）。人が直し始める元も、その内容にする。
    fn synced(&mut self, file: &str, text: &str) {
        self.buffers.synced(file, text);
    }

    /// 作品フォルダの根からの相対パス（区切りは `/`）。作品フォルダの外なら `None`。
    pub fn relative(&self, path: &Path) -> Option<String> {
        self.buffers.relative(path)
    }

    /// 外部の変更（ファイルとフォルダの監視の通知）を取り込む（T2-10、D061）。
    pub fn external_changes(&mut self, path: &Path) -> Vec<Change> {
        self.buffers.external_changes(path)
    }

    /// 外部の変更（ファイルの監視の通知）を取り込む。
    pub fn external_change(&mut self, path: &Path) -> Change {
        self.buffers.external_change(path)
    }

    fn insert_file(&mut self, file: &str, text: &str) {
        self.buffers.insert_file(file, text);
    }

    /// 外部で消されたファイルを閉じる。
    fn remove_file(&mut self, file: &str) {
        self.buffers.remove_file(file);
    }

    /// 「読み込み直す」：外部の内容にする。外部で消されていれば、ファイルを閉じて `None` を返す。
    pub fn reload_from_disk(&mut self, file: &str) -> Result<Option<String>, ProjectError> {
        self.buffers.reload_from_disk(file)
    }

    /// 「自分の変更を残す」：`text`（保存していない変更）のままにする。
    pub fn keep_mine(&mut self, file: &str, text: &str) -> Result<Option<String>, ProjectError> {
        self.buffers.keep_mine(file, text)
    }

    pub fn reload_settings(&mut self) -> Result<(), ProjectError> {
        self.buffers.reload_settings()
    }

    /// 直前の書き換えで、企画書・エントリの項目の出自を書けなかった理由（T4-3）。
    pub fn take_field_provenance_problem(&mut self) -> Option<String> {
        self.field_provenance_problem.take()
    }

    /// 設定DBのエントリのファイル（読めたかどうかによらず、`bible/entries/<型>/*.md` のすべて）。
    /// パスの順。作品フォルダ外を指すシンボリックリンクは読み飛ばし、内容がUTF-8で読めなければ `None`。
    pub fn entry_files(&self) -> Vec<(String, Option<String>)> {
        let mut files = Vec::new();
        let entries_root = self.buffers.root().join("bible/entries");
        if self.ensure_inside_root(&entries_root).is_err() {
            return files;
        }
        let Ok(types) = fs::read_dir(&entries_root) else {
            return files;
        };
        for type_dir in types.flatten() {
            let type_path = type_dir.path();
            if !type_path.is_dir() || self.ensure_inside_root(&type_path).is_err() {
                continue;
            }
            let Some(type_id) = type_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
            else {
                continue;
            };
            let Ok(entries) = fs::read_dir(&type_path) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || !name.ends_with(".md") {
                    continue;
                }
                let entry_path = entry.path();
                if self.ensure_inside_root(&entry_path).is_err() {
                    continue;
                }
                let text = match read_disk(&entry_path) {
                    Disk::Text(text) => Some(text),
                    _ => None,
                };
                files.push((format!("bible/entries/{type_id}/{name}"), text));
            }
        }
        files.sort();
        files
    }

    /// 設定DBエントリまたは企画書の現在テキストを安全に読む（パス検証＋ルート封じ込め＋通常ファイル確認。T5-11）。
    pub fn read_entry_or_concept_text(&self, file: &str) -> Result<String, ProjectError> {
        if !is_entry_or_concept_path(file) {
            return Err(error(
                &self.buffers.root().join(file),
                std_io::ErrorKind::InvalidInput,
                "企画書か設定DBのエントリのパスではありません",
            ));
        }
        let path = self.entry_path(file)?;
        self.ensure_inside_root(&path)?;
        let meta = fs::metadata(&path).map_err(|source| ProjectError::Io {
            path: path.clone(),
            source,
        })?;
        if !meta.is_file() {
            return Err(error(
                &path,
                std_io::ErrorKind::InvalidInput,
                "通常ファイルではないため読めません",
            ));
        }
        self.read_settings_file(&path)
    }
}
